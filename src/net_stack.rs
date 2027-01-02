//! OpenWrt networking stack orchestrator:
//! - Compiles and atomically applies `nftables` (`table inet TachyonTable`) via `nft -f -`
//! - Manages Policy Routing (`ip rule` / `ip route` table 100 for TProxy `:1602`)
//! - Coordinates `dnsmasq` upstream forwarding to `127.0.0.42#53` without NAND flash wear.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::crypto_gen;
use crate::store::{EffectiveIpv6State, GlobalSettings, RouterStoreData};

pub const TPROXY_PORT: u16 = 1602;
/// LAN TProxy mark uses bit 29 (`0x20000000`), outside Keenetic NDMS policy
/// marks (`0x0ffffa00`..`0x0fffffff`, issue #770) and disjoint from
/// `ROUTER_TPROXY_FWMARK` (`0x10000000`) and `BYPASS_FWMARK` (`0x40000000`).
pub const TPROXY_FWMARK: &str = "0x20000000";
/// Conntrack mark bit (`ct mark` / `xt_connmark`) tagging connections accepted
/// into TProxy `:1602`. Uses bit 29 (`0x20000000`) in `nf_conn->mark` so it stays
/// outside Keenetic NDMS `0x0ffffa00`..`0x0fffffff` (`0x0fff_ffff`, where bit 27
/// `0x08000000` is occupied), `mwan3` (`0x3f00`), Tailscale (`0x003c0000`),
/// FPTN (`0x00ff0000`), and Broadcom MSB (`0x80000000`).
pub const CT_TPROXY_MARK: &str = "0x20000000";
pub const CT_TPROXY_MARK_MASKED: &str = "0x20000000/0x20000000";
pub const LEGACY_TPROXY_FWMARK: &str = "0x04000000";
pub const ROUTER_TPROXY_FWMARK: &str = "0x10000000";
pub const BYPASS_FWMARK: &str = "0x40000000";
#[cfg(any(target_os = "linux", feature = "full", test))]
pub const BYPASS_FWMARK_U32: u32 = 0x4000_0000;
pub const EBPF_FRAG_TPROXY_MARK: &str = "0x80000000";
pub const DIRECT_PROBE_SKGID: u32 = 65533;
pub const TPROXY_ROUTE_TABLE: &str = "100";
/// RPDB rule priorities for TProxy policy routing. Placed cleanly below 100/101 so
/// firmware rules sharing priorities 100/101 cannot collide with or evict them while
/// preserving `iif lo -> main` before LAN and router `table 100` lookups.
pub(crate) const TPROXY_RULE_PRIO_LO: &str = "97";
pub(crate) const TPROXY_RULE_PRIO_LAN: &str = "98";
pub(crate) const TPROXY_RULE_PRIO_ROUTER: &str = "99";
pub const TAILSCALE_TUNNEL_BYPASS_MARK_MASK: &str = "0x00340000";
pub const TAILSCALE_DAEMON_BYPASS_MARK: &str = "0x00080000";
pub const TPROXY_FWMARK_MASKED: &str = "0x20000000/0x20000000";
pub const LEGACY_TPROXY_FWMARK_MASKED: &str = "0x04000000/0x04000000";
pub const ROUTER_TPROXY_FWMARK_MASKED: &str = "0x10000000/0x10000000";
const TAILSCALE_MAGICDNS_SERVERS_FILE: &str = "/var/run/tachyon/dnsmasq-tailscale.servers";
const TAILSCALE_LEGACY_SERVERS_FILE: &str = "/etc/tachyon/dnsmasq-tailscale.servers";
const TAILSCALE_LEGACY_DNSMASQ_CONF: &str = "/tmp/dnsmasq.d/tachyon-tailscale.conf";
const TAILSCALE_MAGICDNS_IP: &str = "100.100.100.100";
pub const FPTN_TUNNEL_BYPASS_MARK: &str = "0x00300000";
pub const TPROXY6_LISTEN_ADDR: &str = "::1";
pub const KILL_SWITCH_TABLE: &str = "TachyonKillSwitch";
pub const KILL_SWITCH_GATE_SET: &str = "open";
/// Legacy runtime-only table that applied `notrack` to `BYPASS_FWMARK` sockets.
/// Untracked core connections get their replies dropped by fw4 as invalid, which
/// kills DNS, DoH, rule-set downloads and every proxy dial while WAN stays fine.
pub const LEGACY_BYPASS_NOTRACK_TABLE: &str = "tachyon_raw";
const DEFAULT_FW4_INCLUDE_ROOT: &str = "/usr/share/nftables.d";
const KILL_SWITCH_INCLUDE_FILE: &str = "90-tachyon-kill-switch.nft";
const FLOW_OFFLOAD_INCLUDE_FILE: &str = "10-tachyon-offload.nft";
const TPROXY_INPUT_INCLUDE_FILE: &str = "20-tachyon-tproxy-input.nft";
const TPROXY_INPUT_COMMENT: &str = "Tachyon: tproxy local delivery";
const DEFAULT_SYSCTL_BBR_CONF: &str = "/etc/sysctl.d/99-tachyon-bbr.conf";
const DEFAULT_PROC_TCP_AVAIL_CC: &str = "/proc/sys/net/ipv4/tcp_available_congestion_control";

static DNSMASQ_INIT_LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
static LAST_APPLIED_NFT_SKELETON: std::sync::OnceLock<tokio::sync::Mutex<Option<String>>> =
    std::sync::OnceLock::new();
static EBPF_RUNTIME_FALLBACK_ACTIVE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn ebpf_runtime_fallback_active() -> bool {
    EBPF_RUNTIME_FALLBACK_ACTIVE.load(std::sync::atomic::Ordering::Acquire)
}

pub fn set_ebpf_runtime_fallback_active(active: bool) {
    EBPF_RUNTIME_FALLBACK_ACTIVE.store(active, std::sync::atomic::Ordering::Release);
}

fn nft_skeleton_lock() -> &'static tokio::sync::Mutex<Option<String>> {
    LAST_APPLIED_NFT_SKELETON.get_or_init(|| tokio::sync::Mutex::new(None))
}

/// Apply `SO_MARK = BYPASS_FWMARK_U32` (`0x40000000`) to a Linux socket so router-originated
/// probes bypass `TachyonTable` `mangle_output` rules (`block_doh`, `dns_intercept_all`, TProxy).
#[cfg(target_os = "linux")]
pub fn set_bypass_fwmark<F: std::os::fd::AsRawFd>(fd: &F) -> std::io::Result<()> {
    #[cfg(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    ))]
    const SOL_SOCKET: i32 = 0xffff;
    #[cfg(not(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    )))]
    const SOL_SOCKET: i32 = 1;
    const SO_MARK: i32 = 36;

    unsafe extern "C" {
        fn setsockopt(
            sockfd: i32,
            level: i32,
            optname: i32,
            optval: *const core::ffi::c_void,
            optlen: u32,
        ) -> i32;
    }

    let mark: u32 = BYPASS_FWMARK_U32;
    let rc = unsafe {
        setsockopt(
            fd.as_raw_fd(),
            SOL_SOCKET,
            SO_MARK,
            (&raw const mark).cast::<core::ffi::c_void>(),
            core::mem::size_of::<u32>() as u32,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// No-op on non-Linux hosts where `SO_MARK` is unavailable.
#[cfg(not(target_os = "linux"))]
pub fn set_bypass_fwmark<F>(_fd: &F) -> std::io::Result<()> {
    Ok(())
}

/// Connect a TCP socket to `addr` after marking it with `BYPASS_FWMARK_U32` (`0x40000000`)
/// before `connect()` so the initial SYN packet bypasses `mangle_output` (`block_doh`, etc.).
/// Unprivileged environments returning `EPERM` on `SO_MARK` are tolerated gracefully.
pub async fn connect_tcp_bypass(
    addr: std::net::SocketAddr,
) -> std::io::Result<tokio::net::TcpStream> {
    let socket = if addr.is_ipv4() {
        tokio::net::TcpSocket::new_v4()?
    } else {
        tokio::net::TcpSocket::new_v6()?
    };
    let _ = set_bypass_fwmark(&socket);
    socket.connect(addr).await
}

/// Resolve `target` (`ip:port` or `host:port`) and connect with `connect_tcp_bypass`.
pub async fn connect_tcp_bypass_host(target: &str) -> std::io::Result<tokio::net::TcpStream> {
    if let Ok(sock) = target.parse::<std::net::SocketAddr>() {
        return connect_tcp_bypass(sock).await;
    }
    let addrs = tokio::net::lookup_host(target).await?;
    let mut last_err = None;
    for addr in addrs {
        match connect_tcp_bypass(addr).await {
            Ok(stream) => return Ok(stream),
            Err(err) => last_err = Some(err),
        }
    }
    Err(last_err.unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "could not resolve any socket address",
        )
    }))
}

#[derive(Default, Clone, Debug)]
pub(crate) struct NftCompileOpts {
    pub torrserver_cgroup: Option<(usize, String)>,
}

pub(crate) fn effective_disable_quic_global(store: &RouterStoreData) -> bool {
    let mode = store.settings.disable_quic_mode.trim().to_ascii_lowercase();
    mode == "all" || (store.settings.disable_quic && (mode.is_empty() || mode == "off"))
}

pub(crate) fn effective_disable_quic_tunneled(store: &RouterStoreData) -> bool {
    let mode = store.settings.disable_quic_mode.trim().to_ascii_lowercase();
    matches!(mode.as_str(), "tunneled" | "proxied")
        || (store.settings.disable_quic && !effective_disable_quic_global(store))
}

fn selective_tproxy_base_eligible(store: &RouterStoreData) -> bool {
    if !store.settings.selective_tproxy
        || !matches!(store.settings.proxy_mode.as_str(), "tproxy" | "ebpf")
        || !store.settings.fakeip_enabled
        || crate::config_gen::effective_routing_strategy(store).eq_ignore_ascii_case("full_tunnel")
    {
        return false;
    }
    !store.sections.iter().any(|sec| {
        sec.enabled
            && sec.match_all
            && !matches!(
                sec.action.trim().to_ascii_lowercase().as_str(),
                "direct" | "bypass" | "hosts"
            )
            && !matches!(
                sec.connection_type.trim().to_ascii_lowercase().as_str(),
                "direct" | "bypass" | "hosts"
            )
    })
}

/// Parse configured `p2p_ports` into deduplicated `(tcp_tokens, udp_tokens)` in nftables
/// syntax (`"51413"`, `"50000-50250"`) when BitTorrent / P2P traffic is configured for direct
/// bypass (`bittorrent_policy != "block"` and (`isolate_p2p` or `bittorrent_policy == "direct"`)).
pub(crate) fn parse_p2p_bypass_ports(store: &RouterStoreData) -> (Vec<String>, Vec<String>) {
    let bt_policy = store.settings.bittorrent_policy.trim().to_ascii_lowercase();
    if bt_policy == "block" || (!store.settings.isolate_p2p && bt_policy != "direct") {
        return (Vec::new(), Vec::new());
    }
    let raw = store.settings.p2p_ports.trim();
    if raw.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let parse_port_or_range = |spec: &str| -> Option<String> {
        let s = spec.trim();
        if let Some((a, b)) = s.split_once('-').or_else(|| s.split_once(':')) {
            let start = a.trim().parse::<u16>().ok()?;
            let end = b.trim().parse::<u16>().ok()?;
            if start == 0 || end == 0 || start > end {
                return None;
            }
            if start == end {
                Some(start.to_string())
            } else {
                Some(format!("{start}-{end}"))
            }
        } else {
            let p = s.parse::<u16>().ok()?;
            (p > 0).then(|| p.to_string())
        }
    };
    let mut tcp = Vec::new();
    let mut udp = Vec::new();
    for tok in raw
        .split([',', ';', ' '])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let (want_tcp, want_udp, spec) = if let Some(rest) = tok
            .strip_prefix("tcp:")
            .or_else(|| tok.strip_prefix("TCP:"))
        {
            (true, false, rest)
        } else if let Some(rest) = tok
            .strip_prefix("udp:")
            .or_else(|| tok.strip_prefix("UDP:"))
        {
            (false, true, rest)
        } else {
            (true, true, tok)
        };
        let Some(norm) = parse_port_or_range(spec) else {
            continue;
        };
        if want_tcp && !tcp.contains(&norm) {
            tcp.push(norm.clone());
        }
        if want_udp && !udp.contains(&norm) {
            udp.push(norm);
        }
    }
    (tcp, udp)
}

fn append_p2p_port_bypass_returns(
    out: &mut String,
    store: &RouterStoreData,
    ipv6_active: bool,
    fakeip_v4: &str,
    fakeip_v6: &str,
) {
    let (tcp_ports, udp_ports) = parse_p2p_bypass_ports(store);
    if tcp_ports.is_empty() && udp_ports.is_empty() {
        return;
    }
    for (proto, ports) in [("tcp", tcp_ports), ("udp", udp_ports)] {
        if ports.is_empty() {
            continue;
        }
        let expr = if ports.len() == 1 && !ports[0].contains('-') {
            ports[0].clone()
        } else {
            format!("{{ {} }}", ports.join(", "))
        };
        if store.settings.fakeip_enabled {
            let _ = writeln!(
                out,
                "        ip daddr != {fakeip_v4} {proto} dport {expr} return comment \"tachyon-p2p-ports-bypass\""
            );
            if ipv6_active {
                let _ = writeln!(
                    out,
                    "        ip6 daddr != {fakeip_v6} {proto} dport {expr} return comment \"tachyon-p2p-ports-bypass\""
                );
            }
        } else {
            let _ = writeln!(
                out,
                "        {proto} dport {expr} return comment \"tachyon-p2p-ports-bypass\""
            );
        }
    }
}

/// Explain why `selective_tproxy: true` fell back to full interception, if applicable.
pub(crate) fn selective_tproxy_fallback_reason(
    store: &RouterStoreData,
    ipv6_active: bool,
) -> Option<String> {
    if !store.settings.selective_tproxy
        || !matches!(store.settings.proxy_mode.as_str(), "tproxy" | "ebpf")
    {
        return None;
    }
    if !store.settings.fakeip_enabled {
        return Some("fakeip_disabled".to_string());
    }
    if crate::config_gen::effective_routing_strategy(store).eq_ignore_ascii_case("full_tunnel") {
        return Some("routing_strategy=full_tunnel".to_string());
    }
    if let Some(sec) = store.sections.iter().find(|sec| {
        sec.enabled
            && sec.match_all
            && !matches!(
                sec.action.trim().to_ascii_lowercase().as_str(),
                "direct" | "bypass" | "hosts"
            )
            && !matches!(
                sec.connection_type.trim().to_ascii_lowercase().as_str(),
                "direct" | "bypass" | "hosts"
            )
    }) {
        return Some(format!("section '{}' has match_all=true", sec.id));
    }
    let targets = collect_selective_tproxy_targets_with_ipv6(store, ipv6_active);
    if targets.has_unresolved_ip_targets {
        return Some(
            "unresolved_ip_targets (geoip/asn or uncached/binary .srs/over-budget IP ruleset)"
                .to_string(),
        );
    }
    None
}

/// True when selective TProxy bypass is active: only FakeIP destinations, embedded Tailscale,
/// explicit routed subnets, `fully_routed_ips`/MACs, and optional `smart_detect` `plus`-mode
/// `tcp dport { 80, 443 }` enter TProxy `:1602`; direct WAN connections (including UDP and
/// gaming TCP ports) traverse `inet fw4 forward` and keep Hardware/Software Flow Offloading.
/// Yields to full TProxy when `full_tunnel` is active, or when an enabled proxy/desync rule
/// relies on IP/CIDR rulesets that cannot be materialized into nftables/ipset.
pub fn selective_tproxy_active(store: &RouterStoreData) -> bool {
    if !selective_tproxy_base_eligible(store) {
        return false;
    }
    let targets = collect_selective_tproxy_targets_with_ipv6(store, store.settings.enable_ipv6);
    !targets.has_unresolved_ip_targets
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SelectiveScopedRule {
    pub src_v4: Vec<String>,
    pub src_v6: Vec<String>,
    pub src_macs: Vec<String>,
    pub dst_v4: Vec<String>,
    pub dst_v6: Vec<String>,
    pub exclude_src_v4: Vec<String>,
    pub exclude_src_v6: Vec<String>,
    pub exclude_src_macs: Vec<String>,
    pub exclude_dst_v4: Vec<String>,
    pub exclude_dst_v6: Vec<String>,
    pub l4_proto: String,
    pub ports: Vec<String>,
}

#[derive(Default)]
pub(crate) struct SelectiveTproxyTargets {
    pub dst_v4: Vec<String>,
    pub dst_v6: Vec<String>,
    pub src_v4: Vec<String>,
    pub src_v6: Vec<String>,
    pub src_macs: Vec<String>,
    pub scoped_rules: Vec<SelectiveScopedRule>,
    pub has_unresolved_ip_targets: bool,
}

fn format_ipv4_interval_or_cidr(start: u32, end: u32) -> String {
    let (lo, hi) = if start <= end {
        (start, end)
    } else {
        (end, start)
    };
    let ip_s = std::net::Ipv4Addr::from(lo);
    if lo == hi {
        return ip_s.to_string();
    }
    if lo == 0 && hi == u32::MAX {
        return "0.0.0.0/0".to_string();
    }
    let span = u64::from(hi) - u64::from(lo) + 1;
    if span.is_power_of_two() && (u64::from(lo) & (span - 1)) == 0 {
        let prefix = 32 - span.trailing_zeros();
        return format!("{ip_s}/{prefix}");
    }
    format!("{ip_s}-{}", std::net::Ipv4Addr::from(hi))
}

fn format_ipv6_interval_or_cidr(start: u128, end: u128) -> String {
    let (lo, hi) = if start <= end {
        (start, end)
    } else {
        (end, start)
    };
    let ip_s = std::net::Ipv6Addr::from(lo);
    if lo == hi {
        return ip_s.to_string();
    }
    if lo == 0 && hi == u128::MAX {
        return "::/0".to_string();
    }
    if let Some(span) = (hi - lo).checked_add(1)
        && span.is_power_of_two()
        && (lo & (span - 1)) == 0
    {
        let prefix = 128 - span.trailing_zeros();
        return format!("{ip_s}/{prefix}");
    }
    format!("{ip_s}-{}", std::net::Ipv6Addr::from(hi))
}

/// Decompose an inclusive IPv4 range `start..=end` into the minimal list of exact CIDR prefixes
/// accepted by `iptables-restore` (e.g. `57.141.2.0-57.141.6.255` -> `/23`, `/23`, `/24`).
/// Returns an empty vector for inverted ranges (`start > end`).
pub(crate) fn expand_ipv4_range_to_cidrs(
    start: std::net::Ipv4Addr,
    end: std::net::Ipv4Addr,
) -> Vec<String> {
    let mut cur = u64::from(u32::from(start));
    let hi = u64::from(u32::from(end));
    if cur > hi {
        return Vec::new();
    }
    let mut out = Vec::new();
    while cur <= hi {
        let max_align_bits = if cur == 0 {
            32
        } else {
            cur.trailing_zeros().min(32)
        };
        let remaining = hi - cur + 1;
        let max_rem_bits = 63 - remaining.leading_zeros();
        let host_bits = max_align_bits.min(max_rem_bits);
        let prefix = 32 - host_bits;
        let ip = std::net::Ipv4Addr::from(cur as u32);
        out.push(format!("{ip}/{prefix}"));
        cur += 1u64 << host_bits;
    }
    out
}

/// Decompose an inclusive IPv6 range `start..=end` into the minimal list of exact CIDR prefixes
/// accepted by `ip6tables-restore`. Returns an empty vector for inverted ranges (`start > end`).
pub(crate) fn expand_ipv6_range_to_cidrs(
    start: std::net::Ipv6Addr,
    end: std::net::Ipv6Addr,
) -> Vec<String> {
    let mut cur = u128::from(start);
    let hi = u128::from(end);
    if cur > hi {
        return Vec::new();
    }
    if cur == 0 && hi == u128::MAX {
        return vec!["::/0".to_string()];
    }
    let mut out = Vec::new();
    loop {
        let max_align_bits = if cur == 0 { 128 } else { cur.trailing_zeros() };
        let remaining = (hi - cur) + 1;
        let max_rem_bits = 127 - remaining.leading_zeros();
        let host_bits = max_align_bits.min(max_rem_bits);
        let prefix = 128 - host_bits;
        let ip = std::net::Ipv6Addr::from(cur);
        out.push(format!("{ip}/{prefix}"));
        let step = 1u128 << host_bits;
        match cur.checked_add(step) {
            Some(next) if next <= hi => cur = next,
            _ => break,
        }
    }
    out
}

/// Expand a single CIDR, bare IP, or inclusive `start-end` IPv4/IPv6 range token into exact
/// CIDR/IP tokens accepted by eBPF policy lists (e.g. `104.16.0.0-104.27.255.255` -> `/13`, `/14`).
fn expand_cidr_or_range_token(token: &str) -> Vec<String> {
    let trimmed = token.trim();
    if let Some((a_s, b_s)) = trimmed.split_once('-') {
        let a_s = a_s.trim();
        let b_s = b_s.trim();
        if let (Ok(a), Ok(b)) = (
            a_s.parse::<std::net::Ipv4Addr>(),
            b_s.parse::<std::net::Ipv4Addr>(),
        ) {
            return expand_ipv4_range_to_cidrs(a, b);
        }
        if let (Ok(a), Ok(b)) = (
            a_s.parse::<std::net::Ipv6Addr>(),
            b_s.parse::<std::net::Ipv6Addr>(),
        ) {
            return expand_ipv6_range_to_cidrs(a, b);
        }
        return Vec::new();
    }
    if trimmed.is_empty() {
        Vec::new()
    } else {
        vec![trimmed.to_string()]
    }
}

/// Extract IPv4 and optional IPv6 CIDR literals from a JSON source rule-set.
pub(crate) fn extract_json_ruleset_cidrs(
    bytes: &[u8],
    include_v6: bool,
    max_items: usize,
) -> Option<(Vec<String>, Vec<String>)> {
    if max_items == 0 {
        return Some((Vec::new(), Vec::new()));
    }
    let root: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let mut out_v4 = Vec::new();
    let mut out_v6 = Vec::new();

    fn walk_json_rules(
        val: &serde_json::Value,
        include_v6: bool,
        max_items: usize,
        out_v4: &mut Vec<String>,
        out_v6: &mut Vec<String>,
    ) {
        if out_v4.len() + out_v6.len() >= max_items {
            return;
        }
        let Some(obj) = val.as_object() else {
            return;
        };
        if let Some(ip_cidr) = obj.get("ip_cidr") {
            let mut push_tok = |tok: &str| {
                if out_v4.len() + out_v6.len() >= max_items {
                    return;
                }
                if let Some(cidr) = crate::config_gen::parse_valid_cidr_token(tok) {
                    if cidr.contains(':') {
                        if include_v6 {
                            out_v6.push(cidr);
                        }
                    } else {
                        out_v4.push(cidr);
                    }
                }
            };
            match ip_cidr {
                serde_json::Value::String(s) => push_tok(s),
                serde_json::Value::Array(arr) => {
                    for item in arr {
                        if let Some(s) = item.as_str() {
                            push_tok(s);
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(nested) = obj.get("rules").and_then(serde_json::Value::as_array) {
            for child in nested {
                walk_json_rules(child, include_v6, max_items, out_v4, out_v6);
                if out_v4.len() + out_v6.len() >= max_items {
                    break;
                }
            }
        }
    }

    walk_json_rules(&root, include_v6, max_items, &mut out_v4, &mut out_v6);
    Some((out_v4, out_v6))
}

/// Extract IPv4 and optional IPv6 CIDR/interval literals from a compiled `TSRS v2` (`.trs`) file.
pub(crate) fn extract_trs_cidrs(
    bytes: &[u8],
    include_v6: bool,
    max_intervals: usize,
) -> (Vec<String>, Vec<String>) {
    const HEADER_SIZE: usize = 96;
    const HEADER_FLAG_V6_64BIT: u32 = 0x04;
    if bytes.len() < HEADER_SIZE || &bytes[0..4] != b"TSRS" || max_intervals == 0 {
        return (Vec::new(), Vec::new());
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != 2 {
        return (Vec::new(), Vec::new());
    }
    let flags = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    let v4_off = u32::from_le_bytes([bytes[52], bytes[53], bytes[54], bytes[55]]) as usize;
    let v4_cnt = u32::from_le_bytes([bytes[56], bytes[57], bytes[58], bytes[59]]) as usize;
    let v6_off = u32::from_le_bytes([bytes[64], bytes[65], bytes[66], bytes[67]]) as usize;
    let v6_cnt = u32::from_le_bytes([bytes[68], bytes[69], bytes[70], bytes[71]]) as usize;

    let mut out_v4 = Vec::new();
    let mut out_v6 = Vec::new();
    let mut remaining = max_intervals;

    if v4_cnt > 0
        && v4_off >= HEADER_SIZE
        && let Some(byte_len) = v4_cnt.checked_mul(8)
        && v4_off.saturating_add(byte_len) <= bytes.len()
    {
        let take = v4_cnt.min(remaining);
        for i in 0..take {
            let p = v4_off + i * 8;
            let start = u32::from_le_bytes([bytes[p], bytes[p + 1], bytes[p + 2], bytes[p + 3]]);
            let end = u32::from_le_bytes([bytes[p + 4], bytes[p + 5], bytes[p + 6], bytes[p + 7]]);
            out_v4.push(format_ipv4_interval_or_cidr(start, end));
        }
        remaining = remaining.saturating_sub(take);
    }

    if include_v6 && remaining > 0 && v6_cnt > 0 && v6_off >= HEADER_SIZE {
        let v6_64bit = (flags & HEADER_FLAG_V6_64BIT) != 0;
        let stride = if v6_64bit { 16 } else { 32 };
        if let Some(byte_len) = v6_cnt.checked_mul(stride)
            && v6_off.saturating_add(byte_len) <= bytes.len()
        {
            let take = v6_cnt.min(remaining);
            for i in 0..take {
                let p = v6_off + i * stride;
                if v6_64bit {
                    let s_hi = u64::from_le_bytes(bytes[p..p + 8].try_into().unwrap_or([0; 8]));
                    let e_hi =
                        u64::from_le_bytes(bytes[p + 8..p + 16].try_into().unwrap_or([0; 8]));
                    let start = u128::from(s_hi) << 64;
                    let end = (u128::from(e_hi) << 64) | u128::from(u64::MAX);
                    out_v6.push(format_ipv6_interval_or_cidr(start, end));
                } else {
                    let start = u128::from_be_bytes(bytes[p..p + 16].try_into().unwrap_or([0; 16]));
                    let end =
                        u128::from_be_bytes(bytes[p + 16..p + 32].try_into().unwrap_or([0; 16]));
                    out_v6.push(format_ipv6_interval_or_cidr(start, end));
                }
            }
        }
    }

    (out_v4, out_v6)
}

fn normalize_nft_port_tokens(raw_ports: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for item in raw_ports {
        for tok in item.split([',', ';', ' ']) {
            let clean = tok.trim();
            if clean.is_empty() {
                continue;
            }
            if let Some((a, b)) = clean.split_once([':', '-']) {
                if let (Ok(p1), Ok(p2)) = (a.trim().parse::<u16>(), b.trim().parse::<u16>())
                    && p1 > 0
                    && p2 > 0
                {
                    let (lo, hi) = if p1 <= p2 { (p1, p2) } else { (p2, p1) };
                    let norm = if lo == hi {
                        lo.to_string()
                    } else {
                        format!("{lo}-{hi}")
                    };
                    if seen.insert(norm.clone()) {
                        out.push(norm);
                    }
                }
            } else if let Ok(p) = clean.parse::<u16>()
                && p > 0
            {
                let norm = p.to_string();
                if seen.insert(norm.clone()) {
                    out.push(norm);
                }
            }
        }
    }
    out
}

fn push_selective_ip_unique(
    v4: &mut Vec<String>,
    v6: &mut Vec<String>,
    mut macs: Option<&mut Vec<String>>,
    seen_v4: &mut std::collections::HashSet<String>,
    seen_v6: &mut std::collections::HashSet<String>,
    seen_macs: &mut std::collections::HashSet<String>,
    raw: &str,
) {
    let t = raw.trim();
    if t.is_empty() {
        return;
    }
    if let Some(low) = crate::store::normalize_lladdr(t) {
        if let Some(ref mut m) = macs
            && seen_macs.insert(low.clone())
        {
            m.push(low);
        }
        return;
    }
    if let Some((ip_part, _)) = t.split_once('/') {
        if ip_part.parse::<std::net::Ipv4Addr>().is_ok() {
            if seen_v4.insert(t.to_string()) {
                v4.push(t.to_string());
            }
        } else if ip_part.parse::<std::net::Ipv6Addr>().is_ok() && seen_v6.insert(t.to_string()) {
            v6.push(t.to_string());
        }
    } else if t.parse::<std::net::Ipv4Addr>().is_ok() {
        if seen_v4.insert(t.to_string()) {
            v4.push(t.to_string());
        }
    } else if t.parse::<std::net::Ipv6Addr>().is_ok() && seen_v6.insert(t.to_string()) {
        v6.push(t.to_string());
    } else if let Some((s, e)) = t.split_once('-') {
        if let (Ok(s_ip), Ok(e_ip)) = (
            s.trim().parse::<std::net::Ipv4Addr>(),
            e.trim().parse::<std::net::Ipv4Addr>(),
        ) && s_ip <= e_ip
        {
            let interval = format!("{s_ip}-{e_ip}");
            if seen_v4.insert(interval.clone()) {
                v4.push(interval);
            }
        } else if let (Ok(s_ip), Ok(e_ip)) = (
            s.trim().parse::<std::net::Ipv6Addr>(),
            e.trim().parse::<std::net::Ipv6Addr>(),
        ) && s_ip <= e_ip
        {
            let interval = format!("{s_ip}-{e_ip}");
            if seen_v6.insert(interval.clone()) {
                v6.push(interval);
            }
        }
    }
}

fn push_nft_cidr_str(
    v4: &mut Vec<String>,
    v6: &mut Vec<String>,
    seen_v4: &mut std::collections::HashSet<String>,
    seen_v6: &mut std::collections::HashSet<String>,
    include_v6: bool,
    cidr: &str,
) {
    let t = cidr.trim();
    if t.is_empty() {
        return;
    }
    let is_v6 = t.contains(':');
    if is_v6 && !include_v6 {
        return;
    }
    if is_v6 {
        if seen_v6.insert(t.to_string()) {
            v6.push(t.to_string());
        }
    } else if seen_v4.insert(t.to_string()) {
        v4.push(t.to_string());
    }
}

struct SelectiveCidrSink<'a> {
    v4: &'a mut Vec<String>,
    v6: &'a mut Vec<String>,
    seen_v4: &'a mut std::collections::HashSet<String>,
    seen_v6: &'a mut std::collections::HashSet<String>,
    include_v6: bool,
    budget: &'a mut usize,
}

impl SelectiveCidrSink<'_> {
    fn push(&mut self, cidr: &str) {
        push_nft_cidr_str(
            self.v4,
            self.v6,
            self.seen_v4,
            self.seen_v6,
            self.include_v6,
            cidr,
        );
    }
}

fn load_community_list_cidrs_for_selective(
    store: &RouterStoreData,
    list_name: &str,
    sink: &mut SelectiveCidrSink<'_>,
) {
    if *sink.budget == 0 {
        return;
    }
    let clean = list_name.trim().trim_start_matches("trs-");
    if clean.is_empty() {
        return;
    }
    let clean_lc = clean.to_ascii_lowercase();
    let canonical = crate::config_gen::resolve_tachyon_list_canonical_name(
        &clean_lc,
        crate::config_gen::is_low_ram_device(),
    );
    let canon_sub =
        crate::config_gen::canonical_community_subnet_service(&clean_lc).to_ascii_lowercase();

    let mut search_dirs: Vec<String> = Vec::new();
    let plat_paths = crate::platform::paths();
    let plat_rulesets = plat_paths.rulesets_dir.to_string_lossy().replace('\\', "/");
    let plat_share_rulesets = plat_paths
        .share_dir
        .join("rulesets")
        .to_string_lossy()
        .replace('\\', "/");
    for d in [
        store.settings.rulesets_dir.trim(),
        plat_rulesets.as_str(),
        plat_share_rulesets.as_str(),
        "/tmp/tachyon-core/rulesets",
        "/etc/tachyon/rulesets",
        "/usr/share/tachyon/rulesets",
    ] {
        if !d.is_empty() && !search_dirs.iter().any(|x| x == d) {
            search_dirs.push(d.to_string());
        }
    }

    let trs_candidates = [
        format!("{canonical}.trs"),
        format!("trs-{clean_lc}.trs"),
        format!("{clean_lc}.trs"),
        format!("trs-{canonical}.trs"),
    ];
    for dir in &search_dirs {
        for fname in &trs_candidates {
            let p = Path::new(dir).join(fname);
            if let Ok(bytes) = std::fs::read(&p) {
                let (v4s, v6s) = extract_trs_cidrs(&bytes, sink.include_v6, *sink.budget);
                let added = v4s.len() + v6s.len();
                for s in v4s {
                    sink.push(&s);
                }
                for s in v6s {
                    sink.push(&s);
                }
                if added > 0 {
                    *sink.budget = sink.budget.saturating_sub(added);
                    return;
                }
            }
        }
    }

    let lst_candidates = [
        format!("community-subnets-{canon_sub}.lst"),
        format!("community-subnets-{canonical}.lst"),
        format!("community-subnets-{clean_lc}.lst"),
    ];
    for dir in &search_dirs {
        for fname in &lst_candidates {
            let p = Path::new(dir).join(fname);
            if let Ok(raw) = std::fs::read_to_string(&p)
                && !raw.trim().is_empty()
            {
                let cidrs = crate::config_gen::parse_valid_cidr_list(&raw);
                if !cidrs.is_empty() {
                    let take = cidrs.len().min(*sink.budget);
                    for c in cidrs.into_iter().take(take) {
                        sink.push(&c);
                    }
                    *sink.budget = sink.budget.saturating_sub(take);
                    return;
                }
            }
        }
    }
}

fn collect_community_subnet_tokens_for_selective(
    store: &RouterStoreData,
    community_lists: &[String],
    _rule_set: &[String],
    rule_set_with_subnets: &[String],
    community_subnets: bool,
    sink: &mut SelectiveCidrSink<'_>,
    scoped_rules: &mut Vec<SelectiveScopedRule>,
) {
    let mut lists_with_subnets: Vec<String> = Vec::new();
    let mut push_list = |name: &str| {
        let t = name.trim();
        if !t.is_empty() && !lists_with_subnets.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            lists_with_subnets.push(t.to_string());
        }
    };
    if community_subnets {
        for l in community_lists {
            push_list(l);
        }
    }
    for l in rule_set_with_subnets {
        push_list(l);
    }
    if lists_with_subnets.is_empty() {
        return;
    }

    let include_v6 = sink.include_v6;
    let mut has_discord = false;
    for raw_name in &lists_with_subnets {
        if !crate::config_gen::is_community_list_token(raw_name) {
            continue;
        }
        let low = raw_name.to_ascii_lowercase();
        let canonical = crate::config_gen::resolve_tachyon_list_canonical_name(
            low.trim_start_matches("trs-"),
            crate::config_gen::is_low_ram_device(),
        );
        if canonical == "telegram" {
            for sub in crate::config_gen::DEFAULT_TELEGRAM_SUBNETS {
                sink.push(sub);
            }
        } else if canonical == "discord" {
            has_discord = true;
            for sub in crate::config_gen::DISCORD_DEDICATED_SUBNETS {
                sink.push(sub);
            }
        } else {
            load_community_list_cidrs_for_selective(store, &canonical, sink);
        }
    }

    if has_discord {
        let voice_v4: Vec<String> = crate::config_gen::DEFAULT_DISCORD_VOICE_SUBNETS_V4
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let voice_v6 = if include_v6 {
            vec![crate::config_gen::DISCORD_VOICE_SUBNET_V6.to_string()]
        } else {
            Vec::new()
        };
        let voice_ports: Vec<String> = crate::config_gen::DISCORD_VOICE_PORT_RANGES
            .iter()
            .map(|p| (*p).to_string())
            .collect();
        let udp_rule = SelectiveScopedRule {
            src_v4: Vec::new(),
            src_v6: Vec::new(),
            src_macs: Vec::new(),
            dst_v4: voice_v4,
            dst_v6: voice_v6,
            l4_proto: "udp".to_string(),
            ports: normalize_nft_port_tokens(&voice_ports),
            ..Default::default()
        };
        if !scoped_rules.contains(&udp_rule) {
            scoped_rules.push(udp_rule);
        }
    }
}

fn load_custom_ruleset_cidrs_for_selective(
    store: &RouterStoreData,
    raw_ref: &str,
    require_subnet_resolution: bool,
    sink: &mut SelectiveCidrSink<'_>,
) -> bool {
    let clean = raw_ref.trim();
    if clean.is_empty() || crate::config_gen::is_community_list_token(clean) {
        return true;
    }
    if clean.len() >= 7 && clean[..7].eq_ignore_ascii_case("inline:") {
        let Some(rules) = crate::config_gen::parse_inline_ruleset_spec(clean, sink.include_v6)
        else {
            return !require_subnet_resolution;
        };
        let doc = serde_json::json!({ "rules": rules });
        let Ok(bytes) = serde_json::to_vec(&doc) else {
            return !require_subnet_resolution;
        };
        let budget = *sink.budget;
        let Some((v4s, v6s)) =
            extract_json_ruleset_cidrs(&bytes, sink.include_v6, budget.saturating_add(1))
        else {
            return !require_subnet_resolution;
        };
        let total = v4s.len() + v6s.len();
        if total > budget {
            return false;
        }
        for s in v4s {
            sink.push(&s);
        }
        for s in v6s {
            sink.push(&s);
        }
        *sink.budget = budget.saturating_sub(total);
        return true;
    }
    let rulesets_dir = crate::diagnostics::effective_rulesets_dir(&store.settings);
    let rulesets_dir_str = rulesets_dir.to_string_lossy();
    let fmt = crate::config_gen::infer_ruleset_format(clean);

    let file_path = if crate::config_gen::is_local_ruleset_path(clean) {
        let p = Path::new(clean).to_path_buf();
        if p.is_file() {
            Some(p)
        } else if p.is_relative() {
            let joined = rulesets_dir.join(&p);
            joined.is_file().then_some(joined)
        } else {
            None
        }
    } else if crate::config_gen::is_remote_ruleset_url(clean) {
        if fmt == Some("plain") {
            crate::config_gen::find_remote_plain_cached_file(&rulesets_dir_str, clean)
        } else {
            crate::config_gen::find_remote_ruleset_cached_file(&rulesets_dir_str, clean).or_else(
                || {
                    let tag = crate::config_gen::custom_ruleset_tag("remote", clean);
                    crate::config_gen::find_local_initial_ruleset_path(
                        &rulesets_dir_str,
                        &tag,
                        clean,
                    )
                    .map(PathBuf::from)
                    .filter(|p| p.is_file())
                },
            )
        }
    } else {
        return !require_subnet_resolution;
    };

    let Some(path) = file_path else {
        return !require_subnet_resolution;
    };

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if matches!(ext.as_str(), "trs" | "tsr") {
        let Ok(bytes) = std::fs::read(&path) else {
            return !require_subnet_resolution;
        };
        if !crate::core_mgr::CoreManager::bytes_have_valid_trs_magic(&bytes) {
            return !require_subnet_resolution;
        }
        let budget = *sink.budget;
        let (v4s, v6s) = extract_trs_cidrs(&bytes, sink.include_v6, budget.saturating_add(1));
        let total = v4s.len() + v6s.len();
        if total > budget {
            return false;
        }
        for s in v4s {
            sink.push(&s);
        }
        for s in v6s {
            sink.push(&s);
        }
        *sink.budget = budget.saturating_sub(total);
        return true;
    }

    if ext == "json" || fmt == Some("source") {
        let Ok(bytes) = std::fs::read(&path) else {
            return !require_subnet_resolution;
        };
        let budget = *sink.budget;
        let Some((v4s, v6s)) =
            extract_json_ruleset_cidrs(&bytes, sink.include_v6, budget.saturating_add(1))
        else {
            return !require_subnet_resolution;
        };
        let total = v4s.len() + v6s.len();
        if total > budget {
            return false;
        }
        for s in v4s {
            sink.push(&s);
        }
        for s in v6s {
            sink.push(&s);
        }
        *sink.budget = budget.saturating_sub(total);
        return true;
    }

    if matches!(ext.as_str(), "lst" | "txt") || fmt == Some("plain") {
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return !require_subnet_resolution;
        };
        let cidrs = crate::config_gen::parse_valid_cidr_list(&raw);
        let budget = *sink.budget;
        let filtered: Vec<String> = cidrs
            .into_iter()
            .filter(|c| sink.include_v6 || !c.contains(':'))
            .collect();
        if filtered.len() > budget {
            return false;
        }
        let added = filtered.len();
        for c in filtered {
            sink.push(&c);
        }
        *sink.budget = budget.saturating_sub(added);
        return true;
    }

    // `.srs` and unknown binary formats cannot be expanded to static CIDRs on the Rust layer.
    !require_subnet_resolution
}

fn collect_unscoped_section_cidrs<'a>(
    sec: &'a crate::store::RoutingSection,
    cond_map: &HashMap<&str, &'a crate::store::TrafficCondition>,
) -> Vec<&'a str> {
    let mut tokens: Vec<&'a str> = sec.user_subnets.iter().map(String::as_str).collect();
    let mut stack_conds: Vec<&str> = sec.condition_refs.iter().map(String::as_str).collect();
    let mut visited_conds: std::collections::HashSet<&str> = std::collections::HashSet::new();
    while let Some(cid) = stack_conds.pop() {
        if !visited_conds.insert(cid) {
            continue;
        }
        let Some(cond) = cond_map.get(cid) else {
            continue;
        };
        if !cond.enabled {
            continue;
        }
        if cond.client_ips.is_empty()
            && cond.fully_routed_ips.is_empty()
            && cond.source_macs.is_empty()
            && cond.source_policies.is_empty()
            && cond.ports.is_empty()
            && cond.l4_proto.trim().is_empty()
        {
            for tok in &cond.user_subnets {
                tokens.push(tok.as_str());
            }
        }
        for child in &cond.children {
            stack_conds.push(child.as_str());
        }
    }
    tokens
}

pub(crate) fn collect_direct_bypass_dst_cidrs(
    store: &RouterStoreData,
    include_v6: bool,
) -> (Vec<String>, Vec<String>) {
    const MAX_DIRECT_BYPASS_CIDRS: usize = 512;
    let fakeip_v4 = if store.settings.fakeip_inet4_range.trim().is_empty() {
        "198.18.0.0/15"
    } else {
        store.settings.fakeip_inet4_range.trim()
    };
    let fakeip_v6 = if store.settings.fakeip_inet6_range.trim().is_empty() {
        crate::store::DEFAULT_FAKEIP_V6
    } else {
        store.settings.fakeip_inet6_range.trim()
    };
    let cond_map: HashMap<&str, &crate::store::TrafficCondition> = store
        .conditions
        .iter()
        .map(|c| (c.id.as_str(), c))
        .collect();

    let mut earlier_proxy_v4: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut earlier_proxy_v6: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut seen_v4: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut seen_v6: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut out_v4: Vec<String> = Vec::new();
    let mut out_v6: Vec<String> = Vec::new();

    for sec in store.sections.iter().filter(|s| s.enabled) {
        let act = sec.action.trim().to_ascii_lowercase();
        let ctype = sec.connection_type.trim().to_ascii_lowercase();
        let is_direct = matches!(act.as_str(), "direct" | "bypass") || ctype == "direct";
        let is_global_scope = sec.fully_routed_ips.is_empty()
            && sec.source_ip_cidr.is_empty()
            && sec.source_macs.is_empty()
            && sec.source_policies.is_empty();

        if !is_direct {
            if matches!(act.as_str(), "hosts" | "dns") || matches!(ctype.as_str(), "hosts" | "dns")
            {
                continue;
            }
            if sec.match_all && is_global_scope {
                break;
            }
            for tok in collect_unscoped_section_cidrs(sec, &cond_map) {
                for expanded in expand_cidr_or_range_token(tok) {
                    if let Some(norm) = crate::config_gen::parse_valid_cidr_token(&expanded) {
                        if norm.contains(':') {
                            earlier_proxy_v6.insert(norm);
                        } else {
                            earlier_proxy_v4.insert(norm);
                        }
                    }
                }
            }
            continue;
        }

        if !is_global_scope {
            continue;
        }

        for tok in collect_unscoped_section_cidrs(sec, &cond_map) {
            for expanded in expand_cidr_or_range_token(tok) {
                if out_v4.len() + out_v6.len() >= MAX_DIRECT_BYPASS_CIDRS {
                    break;
                }
                let Some(norm) = crate::config_gen::parse_valid_cidr_token(&expanded) else {
                    continue;
                };
                if norm.eq_ignore_ascii_case(fakeip_v4) || norm.eq_ignore_ascii_case(fakeip_v6) {
                    continue;
                }
                if norm.contains(':') {
                    if include_v6
                        && !earlier_proxy_v6.contains(&norm)
                        && seen_v6.insert(norm.clone())
                    {
                        out_v6.push(norm);
                    }
                } else if !earlier_proxy_v4.contains(&norm) && seen_v4.insert(norm.clone()) {
                    out_v4.push(norm);
                }
            }
            if out_v4.len() + out_v6.len() >= MAX_DIRECT_BYPASS_CIDRS {
                break;
            }
        }
        if out_v4.len() + out_v6.len() >= MAX_DIRECT_BYPASS_CIDRS {
            break;
        }
    }

    (out_v4, out_v6)
}

pub(crate) const SELECTIVE_CIDR_BUDGET: usize = 65536;

pub(crate) fn collect_selective_tproxy_targets_with_ipv6(
    store: &RouterStoreData,
    include_v6: bool,
) -> SelectiveTproxyTargets {
    let mut out = SelectiveTproxyTargets::default();
    if store.settings.smart_detect
        && store
            .settings
            .smart_detect_mode
            .trim()
            .eq_ignore_ascii_case("plus")
    {
        let (exclude_src_v4, exclude_src_v6, exclude_src_macs) =
            crate::net_stack_iptables::split_excluded_client_entries(
                &store.settings.smart_detect_exclude_clients,
            );
        let (exclude_dst_v4, exclude_dst_v6, _) =
            crate::net_stack_iptables::split_excluded_client_entries(
                &store.settings.smart_detect_exclude_ips,
            );
        let mut sd_ports = vec!["80".to_string(), "443".to_string()];
        if store.settings.smart_detect_tcp_ports_enabled {
            for p in crate::store::normalize_smart_detect_tcp_ports(
                &store.settings.smart_detect_tcp_ports,
            ) {
                sd_ports.push(p.to_string());
            }
        }
        out.scoped_rules.push(SelectiveScopedRule {
            exclude_src_v4,
            exclude_src_v6,
            exclude_src_macs,
            exclude_dst_v4,
            exclude_dst_v6,
            l4_proto: "tcp".to_string(),
            ports: sd_ports,
            ..Default::default()
        });
    }
    let excluded_norm: std::collections::HashSet<String> = store
        .settings
        .excluded_ips
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let cond_map: HashMap<&str, &crate::store::TrafficCondition> = store
        .conditions
        .iter()
        .map(|c| (c.id.as_str(), c))
        .collect();

    let mut seen_dst_v4 = std::collections::HashSet::new();
    let mut seen_dst_v6 = std::collections::HashSet::new();
    let mut seen_src_v4 = std::collections::HashSet::new();
    let mut seen_src_v6 = std::collections::HashSet::new();
    let mut seen_src_macs = std::collections::HashSet::new();
    let mut dummy_macs = std::collections::HashSet::new();
    let mut budget = SELECTIVE_CIDR_BUDGET;

    for raw in &store.settings.selective_full_intercept_clients {
        let tok = raw.trim();
        if tok.is_empty() || excluded_norm.contains(&tok.to_ascii_lowercase()) {
            continue;
        }
        push_selective_ip_unique(
            &mut out.src_v4,
            &mut out.src_v6,
            Some(&mut out.src_macs),
            &mut seen_src_v4,
            &mut seen_src_v6,
            &mut seen_src_macs,
            tok,
        );
    }

    let mut stack_conds: Vec<&str> = Vec::new();
    let mut seen_conds: std::collections::HashSet<&str> = std::collections::HashSet::new();

    for sec in store.sections.iter().filter(|s| s.enabled) {
        if sec.source_scope_failed_closed() {
            continue;
        }
        let act = sec.action.trim().to_ascii_lowercase();
        let ctype = sec.connection_type.trim().to_ascii_lowercase();
        if matches!(act.as_str(), "direct" | "bypass" | "hosts" | "dns")
            || matches!(ctype.as_str(), "direct" | "bypass" | "hosts" | "dns")
        {
            continue;
        }
        for tok in &sec.user_subnets {
            push_selective_ip_unique(
                &mut out.dst_v4,
                &mut out.dst_v6,
                None,
                &mut seen_dst_v4,
                &mut seen_dst_v6,
                &mut dummy_macs,
                tok,
            );
        }
        for raw_pr in &sec.user_port_rules {
            if let Some(parsed) = crate::config_gen::parse_user_port_rule(raw_pr)
                && let crate::config_gen::UserPortTarget::Cidr(cidr) = parsed.target
            {
                let mut rule = SelectiveScopedRule {
                    l4_proto: "tcp".to_string(),
                    ports: vec![parsed.port.to_string()],
                    ..Default::default()
                };
                let mut r_seen_v4 = std::collections::HashSet::new();
                let mut r_seen_v6 = std::collections::HashSet::new();
                let mut r_dummy_macs = std::collections::HashSet::new();
                push_selective_ip_unique(
                    &mut rule.dst_v4,
                    &mut rule.dst_v6,
                    None,
                    &mut r_seen_v4,
                    &mut r_seen_v6,
                    &mut r_dummy_macs,
                    &cidr,
                );
                if (!rule.dst_v4.is_empty() || (include_v6 && !rule.dst_v6.is_empty()))
                    && !out.scoped_rules.contains(&rule)
                {
                    out.scoped_rules.push(rule);
                }
            }
        }
        for raw in &sec.anycast_ip_overrides {
            if let Some((_dom, ip)) = crate::config_gen::parse_anycast_ip_override(raw) {
                push_selective_ip_unique(
                    &mut out.dst_v4,
                    &mut out.dst_v6,
                    None,
                    &mut seen_dst_v4,
                    &mut seen_dst_v6,
                    &mut dummy_macs,
                    &ip,
                );
            }
        }
        if !sec.geoip_codes.is_empty() || !sec.asn_list.is_empty() {
            out.has_unresolved_ip_targets = true;
        }
        {
            let mut sink = SelectiveCidrSink {
                v4: &mut out.dst_v4,
                v6: &mut out.dst_v6,
                seen_v4: &mut seen_dst_v4,
                seen_v6: &mut seen_dst_v6,
                include_v6,
                budget: &mut budget,
            };
            collect_community_subnet_tokens_for_selective(
                store,
                &sec.community_lists,
                &[],
                &sec.rule_set_with_subnets,
                sec.community_subnets,
                &mut sink,
                &mut out.scoped_rules,
            );
            for r in &sec.rule_set_with_subnets {
                if !load_custom_ruleset_cidrs_for_selective(store, r, true, &mut sink) {
                    out.has_unresolved_ip_targets = true;
                }
            }
            for r in &sec.domain_ip_lists {
                if !load_custom_ruleset_cidrs_for_selective(store, r, false, &mut sink) {
                    out.has_unresolved_ip_targets = true;
                }
            }
        }
        let sec_macs = sec.effective_source_macs();
        for tok in sec
            .fully_routed_ips
            .iter()
            .chain(sec.source_ip_cidr.iter())
            .chain(sec_macs.iter())
        {
            push_selective_ip_unique(
                &mut out.src_v4,
                &mut out.src_v6,
                Some(&mut out.src_macs),
                &mut seen_src_v4,
                &mut seen_src_v6,
                &mut seen_src_macs,
                tok,
            );
        }
        for cref in &sec.condition_refs {
            stack_conds.push(cref.as_str());
        }
    }

    while let Some(cid) = stack_conds.pop() {
        if !seen_conds.insert(cid) {
            continue;
        }
        let Some(cond) = cond_map.get(cid) else {
            continue;
        };
        if !cond.enabled {
            continue;
        }
        if cond.source_scope_failed_closed() {
            continue;
        }
        if !cond.geoip_codes.is_empty() || !cond.asn_list.is_empty() {
            out.has_unresolved_ip_targets = true;
        }
        let cond_ports = normalize_nft_port_tokens(&cond.ports);
        let cond_l4 = match cond.l4_proto.trim().to_ascii_lowercase().as_str() {
            "tcp" => "tcp".to_string(),
            "udp" => "udp".to_string(),
            _ => String::new(),
        };
        let is_port_or_proto_scoped = !cond_ports.is_empty() || !cond_l4.is_empty();

        if is_port_or_proto_scoped {
            let mut rule = SelectiveScopedRule {
                l4_proto: cond_l4,
                ports: cond_ports,
                ..Default::default()
            };
            let mut r_seen_dst_v4 = std::collections::HashSet::new();
            let mut r_seen_dst_v6 = std::collections::HashSet::new();
            let mut r_seen_src_v4 = std::collections::HashSet::new();
            let mut r_seen_src_v6 = std::collections::HashSet::new();
            let mut r_seen_macs = std::collections::HashSet::new();
            let mut r_dummy_macs = std::collections::HashSet::new();

            for tok in &cond.user_subnets {
                push_selective_ip_unique(
                    &mut rule.dst_v4,
                    &mut rule.dst_v6,
                    None,
                    &mut r_seen_dst_v4,
                    &mut r_seen_dst_v6,
                    &mut r_dummy_macs,
                    tok,
                );
            }
            {
                let mut sink = SelectiveCidrSink {
                    v4: &mut rule.dst_v4,
                    v6: &mut rule.dst_v6,
                    seen_v4: &mut r_seen_dst_v4,
                    seen_v6: &mut r_seen_dst_v6,
                    include_v6,
                    budget: &mut budget,
                };
                let mut with_sub_refs = cond.rule_set_with_subnets.clone();
                with_sub_refs.extend(cond.remote_subnet_lists.iter().cloned());
                collect_community_subnet_tokens_for_selective(
                    store,
                    &cond.community_lists,
                    &cond.rule_set,
                    &with_sub_refs,
                    cond.community_subnets,
                    &mut sink,
                    &mut out.scoped_rules,
                );
                for r in cond
                    .rule_set_with_subnets
                    .iter()
                    .chain(cond.remote_subnet_lists.iter())
                {
                    if !load_custom_ruleset_cidrs_for_selective(store, r, true, &mut sink) {
                        out.has_unresolved_ip_targets = true;
                    }
                }
                for r in &cond.domain_ip_lists {
                    if !load_custom_ruleset_cidrs_for_selective(store, r, false, &mut sink) {
                        out.has_unresolved_ip_targets = true;
                    }
                }
            }
            for tok in &cond.client_ips {
                push_selective_ip_unique(
                    &mut rule.src_v4,
                    &mut rule.src_v6,
                    Some(&mut rule.src_macs),
                    &mut r_seen_src_v4,
                    &mut r_seen_src_v6,
                    &mut r_seen_macs,
                    tok,
                );
            }
            for tok in &cond.fully_routed_ips {
                push_selective_ip_unique(
                    &mut rule.src_v4,
                    &mut rule.src_v6,
                    Some(&mut rule.src_macs),
                    &mut r_seen_src_v4,
                    &mut r_seen_src_v6,
                    &mut r_seen_macs,
                    tok,
                );
            }
            let cond_macs = cond.effective_source_macs();
            for tok in &cond_macs {
                push_selective_ip_unique(
                    &mut rule.src_v4,
                    &mut rule.src_v6,
                    Some(&mut rule.src_macs),
                    &mut r_seen_src_v4,
                    &mut r_seen_src_v6,
                    &mut r_seen_macs,
                    tok,
                );
            }
            if !out.scoped_rules.contains(&rule) {
                out.scoped_rules.push(rule);
            }
        } else {
            for tok in &cond.user_subnets {
                push_selective_ip_unique(
                    &mut out.dst_v4,
                    &mut out.dst_v6,
                    None,
                    &mut seen_dst_v4,
                    &mut seen_dst_v6,
                    &mut dummy_macs,
                    tok,
                );
            }
            {
                let mut sink = SelectiveCidrSink {
                    v4: &mut out.dst_v4,
                    v6: &mut out.dst_v6,
                    seen_v4: &mut seen_dst_v4,
                    seen_v6: &mut seen_dst_v6,
                    include_v6,
                    budget: &mut budget,
                };
                let mut with_sub_refs = cond.rule_set_with_subnets.clone();
                with_sub_refs.extend(cond.remote_subnet_lists.iter().cloned());
                collect_community_subnet_tokens_for_selective(
                    store,
                    &cond.community_lists,
                    &cond.rule_set,
                    &with_sub_refs,
                    cond.community_subnets,
                    &mut sink,
                    &mut out.scoped_rules,
                );
                for r in cond
                    .rule_set_with_subnets
                    .iter()
                    .chain(cond.remote_subnet_lists.iter())
                {
                    if !load_custom_ruleset_cidrs_for_selective(store, r, true, &mut sink) {
                        out.has_unresolved_ip_targets = true;
                    }
                }
                for r in &cond.domain_ip_lists {
                    if !load_custom_ruleset_cidrs_for_selective(store, r, false, &mut sink) {
                        out.has_unresolved_ip_targets = true;
                    }
                }
            }
            for tok in &cond.client_ips {
                push_selective_ip_unique(
                    &mut out.src_v4,
                    &mut out.src_v6,
                    Some(&mut out.src_macs),
                    &mut seen_src_v4,
                    &mut seen_src_v6,
                    &mut seen_src_macs,
                    tok,
                );
            }
            for tok in &cond.fully_routed_ips {
                push_selective_ip_unique(
                    &mut out.src_v4,
                    &mut out.src_v6,
                    Some(&mut out.src_macs),
                    &mut seen_src_v4,
                    &mut seen_src_v6,
                    &mut seen_src_macs,
                    tok,
                );
            }
            let cond_macs = cond.effective_source_macs();
            for tok in &cond_macs {
                push_selective_ip_unique(
                    &mut out.src_v4,
                    &mut out.src_v6,
                    Some(&mut out.src_macs),
                    &mut seen_src_v4,
                    &mut seen_src_v6,
                    &mut seen_src_macs,
                    tok,
                );
            }
        }
        for child in &cond.children {
            stack_conds.push(child.as_str());
        }
    }

    out
}

fn format_scoped_l4_expr(l4_proto: &str, ports: &[String]) -> String {
    if ports.is_empty() {
        return match l4_proto {
            "tcp" => "meta l4proto tcp".to_string(),
            "udp" => "meta l4proto udp".to_string(),
            _ => "meta l4proto { tcp, udp }".to_string(),
        };
    }
    let port_lit = ports.join(", ");
    match l4_proto {
        "tcp" => format!("tcp dport {{ {port_lit} }}"),
        "udp" => format!("udp dport {{ {port_lit} }}"),
        _ => format!("meta l4proto {{ tcp, udp }} th dport {{ {port_lit} }}"),
    }
}

fn append_selective_scoped_nft_rules(
    out: &mut String,
    rule: &SelectiveScopedRule,
    ipv6_active: bool,
) {
    let l4_expr = format_scoped_l4_expr(&rule.l4_proto, &rule.ports);
    let has_any_src =
        !rule.src_v4.is_empty() || !rule.src_v6.is_empty() || !rule.src_macs.is_empty();
    let has_any_dst = !rule.dst_v4.is_empty() || !rule.dst_v6.is_empty();

    let v4_excl_clause = {
        let mut parts = String::new();
        if !rule.exclude_src_v4.is_empty() {
            let _ = write!(
                parts,
                "ip saddr != {{ {} }} ",
                rule.exclude_src_v4.join(", ")
            );
        }
        for mac in &rule.exclude_src_macs {
            let _ = write!(parts, "ether saddr != {mac} ");
        }
        if !rule.exclude_dst_v4.is_empty() {
            let _ = write!(
                parts,
                "ip daddr != {{ {} }} ",
                rule.exclude_dst_v4.join(", ")
            );
        }
        parts
    };
    let v4_dst_clause = if !rule.dst_v4.is_empty() {
        Some(format!("ip daddr {{ {} }} ", rule.dst_v4.join(", ")))
    } else if has_any_dst {
        None
    } else {
        Some(String::new())
    };
    if let Some(ref d4) = v4_dst_clause {
        if !rule.src_v4.is_empty() {
            let _ = writeln!(
                out,
                "        {v4_excl_clause}ip saddr {{ {} }} {d4}{l4_expr} tproxy ip to 127.0.0.1:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept",
                rule.src_v4.join(", ")
            );
        }
        for mac in &rule.src_macs {
            let _ = writeln!(
                out,
                "        {v4_excl_clause}meta nfproto ipv4 ether saddr {mac} {d4}{l4_expr} tproxy ip to 127.0.0.1:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept"
            );
        }
        if !has_any_src {
            let _ = writeln!(
                out,
                "        {v4_excl_clause}{d4}{l4_expr} tproxy ip to 127.0.0.1:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept"
            );
        }
    }

    if ipv6_active && !TPROXY6_LISTEN_ADDR.trim().is_empty() {
        let v6_excl_clause = {
            let mut parts = String::new();
            if !rule.exclude_src_v6.is_empty() {
                let _ = write!(
                    parts,
                    "ip6 saddr != {{ {} }} ",
                    rule.exclude_src_v6.join(", ")
                );
            }
            for mac in &rule.exclude_src_macs {
                let _ = write!(parts, "ether saddr != {mac} ");
            }
            if !rule.exclude_dst_v6.is_empty() {
                let _ = write!(
                    parts,
                    "ip6 daddr != {{ {} }} ",
                    rule.exclude_dst_v6.join(", ")
                );
            }
            parts
        };
        let v6_dst_clause = if !rule.dst_v6.is_empty() {
            Some(format!("ip6 daddr {{ {} }} ", rule.dst_v6.join(", ")))
        } else if has_any_dst {
            None
        } else {
            Some(String::new())
        };
        if let Some(ref d6) = v6_dst_clause {
            if !rule.src_v6.is_empty() {
                let _ = writeln!(
                    out,
                    "        {v6_excl_clause}ip6 saddr {{ {} }} {d6}{l4_expr} tproxy ip6 to [{TPROXY6_LISTEN_ADDR}]:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept",
                    rule.src_v6.join(", ")
                );
            }
            for mac in &rule.src_macs {
                let _ = writeln!(
                    out,
                    "        {v6_excl_clause}meta nfproto ipv6 ether saddr {mac} {d6}{l4_expr} tproxy ip6 to [{TPROXY6_LISTEN_ADDR}]:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept"
                );
            }
            if !has_any_src {
                let _ = writeln!(
                    out,
                    "        {v6_excl_clause}{d6}{l4_expr} tproxy ip6 to [{TPROXY6_LISTEN_ADDR}]:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept"
                );
            }
        }
    }
}

fn append_ifname_match_return(out: &mut String, indent: &str, dir: &str, ifaces: &[String]) {
    let mut exact = Vec::new();
    let mut wildcards = Vec::new();
    for raw in ifaces {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.contains('*') {
            if !wildcards.iter().any(|w| w == trimmed) {
                wildcards.push(trimmed.to_string());
            }
        } else {
            let quoted = format!("\"{trimmed}\"");
            if !exact.contains(&quoted) {
                exact.push(quoted);
            }
        }
    }
    if !exact.is_empty() {
        let _ = writeln!(out, "{indent}{dir} {{ {} }} return", exact.join(", "));
    }
    for pat in wildcards {
        let _ = writeln!(out, "{indent}{dir} \"{pat}\" return");
    }
}

fn append_source_iface_guard(out: &mut String, store: &RouterStoreData) {
    append_source_iface_guard_with_extra(out, store, &[]);
}

fn append_source_iface_guard_with_extra(
    out: &mut String,
    store: &RouterStoreData,
    extra_ifaces: &[&str],
) {
    if !store.settings.source_network_interfaces.is_empty() {
        let mut exact_quoted: Vec<String> = Vec::new();
        let mut wildcards: Vec<String> = Vec::new();
        for raw in &store.settings.source_network_interfaces {
            let Some(clean) = sanitize_iface_pattern(raw) else {
                continue;
            };
            if clean == "lo" {
                continue;
            }
            if clean.contains('*') {
                if !wildcards.iter().any(|w| w == &clean) {
                    wildcards.push(clean);
                }
            } else {
                let token = format!("\"{clean}\"");
                if !exact_quoted.contains(&token) {
                    exact_quoted.push(token);
                }
            }
        }
        for extra in extra_ifaces {
            let Some(clean) = sanitize_iface_pattern(extra) else {
                continue;
            };
            if clean.contains('*') {
                if !wildcards.iter().any(|w| w == &clean) {
                    wildcards.push(clean);
                }
            } else {
                let token = format!("\"{clean}\"");
                if !exact_quoted.contains(&token) {
                    exact_quoted.push(token);
                }
            }
        }
        let lo_tok = "\"lo\"".to_string();
        if !exact_quoted.contains(&lo_tok) {
            exact_quoted.push(lo_tok);
        }
        let mut conds = Vec::new();
        if !exact_quoted.is_empty() {
            conds.push(format!("iifname != {{ {} }}", exact_quoted.join(", ")));
        }
        for pat in wildcards {
            conds.push(format!("iifname != \"{pat}\""));
        }
        if !conds.is_empty() {
            let _ = writeln!(out, "        {} return", conds.join(" "));
        }
    }
}

fn append_client_exclusion_returns(out: &mut String, excluded_ips: &[String]) {
    for raw_excl in excluded_ips {
        let tok = raw_excl.trim();
        if let Some((ip_part, prefix_part)) = tok.split_once('/') {
            if let (Ok(_v4), Ok(p)) = (
                ip_part.parse::<std::net::Ipv4Addr>(),
                prefix_part.parse::<u8>(),
            ) && p <= 32
            {
                let _ = writeln!(out, "        ip saddr {tok} return");
            } else if let (Ok(_v6), Ok(p)) = (
                ip_part.parse::<std::net::Ipv6Addr>(),
                prefix_part.parse::<u8>(),
            ) && p <= 128
            {
                let _ = writeln!(out, "        ip6 saddr {tok} return");
            }
        } else if tok.parse::<std::net::Ipv4Addr>().is_ok() {
            let _ = writeln!(out, "        ip saddr {tok} return");
        } else if tok.parse::<std::net::Ipv6Addr>().is_ok() {
            let _ = writeln!(out, "        ip6 saddr {tok} return");
        } else if let Some(lladdr) = crate::store::normalize_lladdr(tok) {
            let _ = writeln!(out, "        ether saddr {lladdr} return");
        }
    }
}

fn append_ebpf_frag_client_exclusion_returns(out: &mut String, excluded_ips: &[String]) {
    for raw_excl in excluded_ips {
        let tok = raw_excl.trim();
        if let Some((ip_part, prefix_part)) = tok.split_once('/') {
            if let (Ok(_v4), Ok(p)) = (
                ip_part.parse::<std::net::Ipv4Addr>(),
                prefix_part.parse::<u8>(),
            ) && p <= 32
            {
                let _ = writeln!(
                    out,
                    "        ip saddr {tok} meta mark set meta mark & 0x5fffffff return"
                );
            } else if let (Ok(_v6), Ok(p)) = (
                ip_part.parse::<std::net::Ipv6Addr>(),
                prefix_part.parse::<u8>(),
            ) && p <= 128
            {
                let _ = writeln!(
                    out,
                    "        ip6 saddr {tok} meta mark set meta mark & 0x5fffffff return"
                );
            }
        } else if tok.parse::<std::net::Ipv4Addr>().is_ok() {
            let _ = writeln!(
                out,
                "        ip saddr {tok} meta mark set meta mark & 0x5fffffff return"
            );
        } else if tok.parse::<std::net::Ipv6Addr>().is_ok() {
            let _ = writeln!(
                out,
                "        ip6 saddr {tok} meta mark set meta mark & 0x5fffffff return"
            );
        } else if let Some(lladdr) = crate::store::normalize_lladdr(tok) {
            let _ = writeln!(
                out,
                "        ether saddr {lladdr} meta mark set meta mark & 0x5fffffff return",
            );
        }
    }
}

fn append_excluded_dns_redirects(
    out: &mut String,
    excluded_ips: &[String],
    ipv6_active: bool,
    excl_port: u16,
) {
    for raw_excl in excluded_ips {
        let tok = raw_excl.trim();
        if let Some((ip_part, prefix_part)) = tok.split_once('/') {
            if let (Ok(_v4), Ok(p)) = (
                ip_part.parse::<std::net::Ipv4Addr>(),
                prefix_part.parse::<u8>(),
            ) && p <= 32
            {
                let _ = writeln!(
                    out,
                    "        ip saddr {tok} fib daddr type local tcp dport 53 redirect to :{excl_port} comment \"tachyon-excluded-dns-bypass\""
                );
                let _ = writeln!(
                    out,
                    "        ip saddr {tok} fib daddr type local udp dport 53 redirect to :{excl_port} comment \"tachyon-excluded-dns-bypass\""
                );
            } else if ipv6_active
                && let (Ok(_v6), Ok(p)) = (
                    ip_part.parse::<std::net::Ipv6Addr>(),
                    prefix_part.parse::<u8>(),
                )
                && p <= 128
            {
                let _ = writeln!(
                    out,
                    "        ip6 saddr {tok} fib daddr type local tcp dport 53 redirect to :{excl_port} comment \"tachyon-excluded-dns-bypass\""
                );
                let _ = writeln!(
                    out,
                    "        ip6 saddr {tok} fib daddr type local udp dport 53 redirect to :{excl_port} comment \"tachyon-excluded-dns-bypass\""
                );
            }
        } else if tok.parse::<std::net::Ipv4Addr>().is_ok() {
            let _ = writeln!(
                out,
                "        ip saddr {tok} fib daddr type local tcp dport 53 redirect to :{excl_port} comment \"tachyon-excluded-dns-bypass\""
            );
            let _ = writeln!(
                out,
                "        ip saddr {tok} fib daddr type local udp dport 53 redirect to :{excl_port} comment \"tachyon-excluded-dns-bypass\""
            );
        } else if ipv6_active && tok.parse::<std::net::Ipv6Addr>().is_ok() {
            let _ = writeln!(
                out,
                "        ip6 saddr {tok} fib daddr type local tcp dport 53 redirect to :{excl_port} comment \"tachyon-excluded-dns-bypass\""
            );
            let _ = writeln!(
                out,
                "        ip6 saddr {tok} fib daddr type local udp dport 53 redirect to :{excl_port} comment \"tachyon-excluded-dns-bypass\""
            );
        } else if let Some(lladdr) = crate::store::normalize_lladdr(tok) {
            let _ = writeln!(
                out,
                "        ether saddr {lladdr} fib daddr type local tcp dport 53 redirect to :{excl_port} comment \"tachyon-excluded-dns-bypass\""
            );
            let _ = writeln!(
                out,
                "        ether saddr {lladdr} fib daddr type local udp dport 53 redirect to :{excl_port} comment \"tachyon-excluded-dns-bypass\""
            );
        }
    }
}

fn store_has_enabled_discord_routing(store: &RouterStoreData) -> bool {
    let is_discord_token = |raw: &str| {
        let low = raw.trim().to_ascii_lowercase();
        let canonical = crate::config_gen::resolve_tachyon_list_canonical_name(
            low.trim_start_matches("trs-"),
            crate::config_gen::is_low_ram_device(),
        );
        canonical == "discord"
    };
    let cond_map: HashMap<&str, &crate::store::TrafficCondition> = store
        .conditions
        .iter()
        .map(|c| (c.id.as_str(), c))
        .collect();
    let mut stack: Vec<&str> = Vec::new();
    let mut visited = std::collections::HashSet::new();
    for sec in store.sections.iter().filter(|s| s.enabled) {
        let act = sec.action.trim().to_ascii_lowercase();
        let ctype = sec.connection_type.trim().to_ascii_lowercase();
        if matches!(
            act.as_str(),
            "direct" | "bypass" | "hosts" | "block" | "reject" | "dns"
        ) || matches!(
            ctype.as_str(),
            "direct" | "bypass" | "hosts" | "block" | "reject" | "dns"
        ) {
            continue;
        }
        if sec.community_lists.iter().any(|l| is_discord_token(l))
            || sec
                .rule_set_with_subnets
                .iter()
                .any(|l| is_discord_token(l))
        {
            return true;
        }
        for cref in &sec.condition_refs {
            stack.push(cref.as_str());
        }
    }
    while let Some(cid) = stack.pop() {
        if !visited.insert(cid) {
            continue;
        }
        let Some(cond) = cond_map.get(cid) else {
            continue;
        };
        if !cond.enabled {
            continue;
        }
        if cond.community_lists.iter().any(|l| is_discord_token(l))
            || cond
                .rule_set_with_subnets
                .iter()
                .any(|l| is_discord_token(l))
            || cond.rule_set.iter().any(|l| is_discord_token(l))
        {
            return true;
        }
        for child in &cond.children {
            stack.push(child.as_str());
        }
    }
    false
}

fn append_game_console_udp_returns(
    out: &mut String,
    store: &RouterStoreData,
    ipv6_active: bool,
    fakeip_v4: &str,
    fakeip_v6: &str,
) {
    if !store.settings.game_console_optimizer || store.settings.game_console_ips.is_empty() {
        return;
    }
    for raw_entry in &store.settings.game_console_ips {
        let tok = raw_entry.trim();
        let mut is_v4 = false;
        let mut is_v6 = false;
        if let Some((ip_part, prefix_part)) = tok.split_once('/') {
            if let (Ok(_v4), Ok(p)) = (
                ip_part.parse::<std::net::Ipv4Addr>(),
                prefix_part.parse::<u8>(),
            ) && p <= 32
            {
                is_v4 = true;
            } else if let (Ok(_v6), Ok(p)) = (
                ip_part.parse::<std::net::Ipv6Addr>(),
                prefix_part.parse::<u8>(),
            ) && p <= 128
            {
                is_v6 = true;
            }
        } else if tok.parse::<std::net::Ipv4Addr>().is_ok() {
            is_v4 = true;
        } else if tok.parse::<std::net::Ipv6Addr>().is_ok() {
            is_v6 = true;
        }

        if is_v4 {
            if store.settings.fakeip_enabled {
                let _ = writeln!(
                    out,
                    "        ip saddr {tok} ip daddr != {fakeip_v4} meta l4proto udp return comment \"tachyon-game-console-udp\""
                );
            } else {
                let _ = writeln!(
                    out,
                    "        ip saddr {tok} meta l4proto udp return comment \"tachyon-game-console-udp\""
                );
            }
        } else if is_v6 && ipv6_active {
            if store.settings.fakeip_enabled {
                let _ = writeln!(
                    out,
                    "        ip6 saddr {tok} ip6 daddr != {fakeip_v6} meta l4proto udp return comment \"tachyon-game-console-udp\""
                );
            } else {
                let _ = writeln!(
                    out,
                    "        ip6 saddr {tok} meta l4proto udp return comment \"tachyon-game-console-udp\""
                );
            }
        } else if let Some(lladdr) = crate::store::normalize_lladdr(tok) {
            if store.settings.fakeip_enabled {
                let _ = writeln!(
                    out,
                    "        ether saddr {lladdr} ip daddr != {fakeip_v4} meta l4proto udp return comment \"tachyon-game-console-udp\""
                );
                if ipv6_active {
                    let _ = writeln!(
                        out,
                        "        ether saddr {lladdr} ip6 daddr != {fakeip_v6} meta l4proto udp return comment \"tachyon-game-console-udp\""
                    );
                }
            } else {
                let _ = writeln!(
                    out,
                    "        ether saddr {lladdr} meta l4proto udp return comment \"tachyon-game-console-udp\""
                );
            }
        }
    }
}

fn append_corporate_vpn_returns(out: &mut String, store: &RouterStoreData, ipv6_active: bool) {
    if !store.settings.corporate_vpn_direct {
        return;
    }
    for raw_gw in &store.settings.corporate_vpn_gateways {
        for cidr in crate::config_gen::parse_valid_cidr_list(raw_gw) {
            if cidr.contains(':') {
                if ipv6_active {
                    let _ = writeln!(out, "        ip6 daddr {cidr} return");
                }
            } else {
                let _ = writeln!(out, "        ip daddr {cidr} return");
            }
        }
    }
}

fn append_mss_clamp_chain(out: &mut String) {
    let _ = writeln!(
        out,
        "    chain mss_clamp {{
        type filter hook forward priority mangle; policy accept;
        tcp flags syn / syn,rst tcp option maxseg size set rt mtu comment \"tachyon-mss-clamp\"
    }}"
    );
}

fn append_doh_reject_rules_with_prefix(out: &mut String, ipv6_active: bool, action_prefix: &str) {
    let v4_set = crate::config_gen::DOH_IPS_V4.join(", ");
    let _ = writeln!(
        out,
        "        ip daddr {{ {v4_set} }} meta l4proto {{ tcp, udp }} th dport {{ 443, 853 }} {action_prefix}reject"
    );
    if ipv6_active {
        let v6_set = crate::config_gen::DOH_IPS_V6.join(", ");
        let _ = writeln!(
            out,
            "        ip6 daddr {{ {v6_set} }} meta l4proto {{ tcp, udp }} th dport {{ 443, 853 }} {action_prefix}reject"
        );
    }
}

fn append_doh_reject_rules(out: &mut String, ipv6_active: bool) {
    append_doh_reject_rules_with_prefix(out, ipv6_active, "");
}

fn append_dns_redirect_chain(
    out: &mut String,
    store: &RouterStoreData,
    bypass_ifaces: &[String],
    ipv6_active: bool,
) {
    let (src_v4, src_v6) = crate::config_gen::collect_source_aware_dns_cidrs(store, ipv6_active);
    let has_source_dns = !src_v4.is_empty() || !src_v6.is_empty();
    let has_excluded_dns = crate::config_gen::has_excluded_dns_bypass(store);
    let eff_dns_intercept = crate::store::effective_dns_intercept_all(store);
    if !eff_dns_intercept && !has_source_dns && !has_excluded_dns {
        return;
    }
    let _ = writeln!(
        out,
        "    chain dns_redirect {{
        type nat hook prerouting priority -100; policy accept;"
    );
    append_ifname_match_return(out, "        ", "iifname", bypass_ifaces);
    let _ = writeln!(out, "        iifname \"lo\" return");
    append_source_iface_guard(out, store);
    if has_excluded_dns {
        append_excluded_dns_redirects(
            out,
            &store.settings.excluded_ips,
            ipv6_active,
            crate::config_gen::EXCLUDED_DNS_INBOUND_PORT,
        );
    }
    append_client_exclusion_returns(out, &store.settings.excluded_ips);
    let src_port = crate::config_gen::SOURCE_DNS_INBOUND_PORT;
    if !src_v4.is_empty() {
        let src_v4_lit = src_v4.join(", ");
        let _ = writeln!(
            out,
            "        ip saddr {{ {src_v4_lit} }} tcp dport 53 redirect to :{src_port} comment \"tachyon-source-dns-intercept\""
        );
        let _ = writeln!(
            out,
            "        ip saddr {{ {src_v4_lit} }} udp dport 53 redirect to :{src_port} comment \"tachyon-source-dns-intercept\""
        );
    }
    if ipv6_active && !src_v6.is_empty() {
        let src_v6_lit = src_v6.join(", ");
        let _ = writeln!(
            out,
            "        ip6 saddr {{ {src_v6_lit} }} tcp dport 53 redirect to :{src_port} comment \"tachyon-source-dns-intercept\""
        );
        let _ = writeln!(
            out,
            "        ip6 saddr {{ {src_v6_lit} }} udp dport 53 redirect to :{src_port} comment \"tachyon-source-dns-intercept\""
        );
    }
    if eff_dns_intercept {
        let _ = writeln!(
            out,
            "        tcp dport 53 redirect to :53 comment \"tachyon-dns-intercept\""
        );
        let _ = writeln!(
            out,
            "        udp dport 53 redirect to :53 comment \"tachyon-dns-intercept\""
        );
    }
    let _ = writeln!(out, "    }}");
}

fn parse_port_spec_tokens(spec: &str, out: &mut Vec<u16>) {
    for tok in spec.split([',', ' ', '\t']) {
        let t = tok.trim();
        if t.is_empty() {
            continue;
        }
        let norm = t.replace(':', "-");
        if let Some((a_s, b_s)) = norm.split_once('-') {
            if let (Ok(lo), Ok(hi)) = (a_s.trim().parse::<u16>(), b_s.trim().parse::<u16>())
                && lo > 0
                && hi >= lo
            {
                let capped_hi = hi.min(lo.saturating_add(64));
                for p in lo..=capped_hi {
                    out.push(p);
                }
            }
        } else if let Ok(p) = norm.parse::<u16>()
            && p > 0
        {
            out.push(p);
        }
    }
}

fn push_nz_port(ports: &mut Vec<u16>, p: u16) {
    if p > 0 {
        ports.push(p);
    }
}

pub(crate) fn collect_proxy_udp_ports(store: &RouterStoreData) -> Vec<u16> {
    let mut ports: Vec<u16> = Vec::new();

    for src in store.outbound_sources.iter().filter(|s| s.enabled) {
        push_nz_port(&mut ports, src.server_port);
        push_nz_port(&mut ports, src.warp_server_port);
        push_nz_port(&mut ports, src.csqtt_server_port);
        push_nz_port(&mut ports, src.csqtt_raw_port);
        push_nz_port(&mut ports, src.csqtt_wg_port);
        for node in &src.cached_nodes {
            push_nz_port(&mut ports, node.server_port);
            if let Some(p) = node
                .outbound_json
                .get("server_port")
                .and_then(|v| v.as_u64())
                .and_then(|v| u16::try_from(v).ok())
            {
                push_nz_port(&mut ports, p);
            }
            if let Some(p) = node
                .outbound_json
                .get("port")
                .and_then(|v| v.as_u64())
                .and_then(|v| u16::try_from(v).ok())
            {
                push_nz_port(&mut ports, p);
            }
            if let Some(peers) = node.outbound_json.get("peers").and_then(|v| v.as_array()) {
                for peer in peers {
                    if let Some(p) = peer
                        .get("server_port")
                        .and_then(|v| v.as_u64())
                        .and_then(|v| u16::try_from(v).ok())
                    {
                        push_nz_port(&mut ports, p);
                    }
                }
            }
            if let Some(sp) = node
                .outbound_json
                .get("server_ports")
                .and_then(|v| v.as_array())
            {
                for item in sp {
                    if let Some(s) = item.as_str() {
                        parse_port_spec_tokens(s, &mut ports);
                    }
                }
            }
        }
    }

    #[cfg(feature = "server-inbounds")]
    for srv in store.servers.iter().filter(|s| s.enabled) {
        push_nz_port(&mut ports, srv.listen_port);
        push_nz_port(&mut ports, srv.wdtt_raw_port);
        if !srv.listen_port_range.trim().is_empty() {
            parse_port_spec_tokens(&srv.listen_port_range, &mut ports);
        }
    }

    for sec in store.sections.iter().filter(|s| s.enabled) {
        push_nz_port(&mut ports, sec.csqtt_server_port);
        push_nz_port(&mut ports, sec.csqtt_raw_port);
        push_nz_port(&mut ports, sec.csqtt_wg_port);
    }

    ports.sort_unstable();
    ports.dedup();
    ports
}

fn format_localv6_elements(fakeip_v6: &str, extra_local_v6: &[String]) -> String {
    let mut elems = vec![
        "::1/128".to_string(),
        "64:ff9b::/96".to_string(),
        "100::/64".to_string(),
        "2001:db8::/32".to_string(),
        "fc00::/7".to_string(),
        "fe80::/10".to_string(),
        "ff00::/8".to_string(),
    ];
    for raw in extra_local_v6 {
        let p = raw.trim();
        if p.is_empty() || !p.contains(':') {
            continue;
        }
        let Some(masked) = crate::store::mask_cidr(p) else {
            continue;
        };
        if !masked.contains(':') {
            continue;
        }
        let overlaps_builtin = elems
            .iter()
            .any(|b| crate::store::cidr_v6_overlaps(&masked, b))
            || crate::store::cidr_v6_overlaps(&masked, fakeip_v6);
        if !overlaps_builtin && !elems.iter().any(|e| e == &masked) {
            elems.push(masked);
        }
    }
    elems.join(",\n            ")
}

fn collect_excluded_lan_ifaces_lower(store: &RouterStoreData) -> Vec<String> {
    let mut excluded: Vec<String> = collect_tailscale_bypass_ifaces(store)
        .into_iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    for static_excl in ["lo", "wan", "wan6"] {
        excluded.push(static_excl.to_string());
    }
    for opt in [
        &store.settings.output_network_interface,
        &store.settings.wan_failover_primary,
        &store.settings.wan_failover_backup,
        &store.settings.tun_interface,
    ] {
        if let Some(clean) = sanitize_iface_name(opt) {
            excluded.push(clean.to_ascii_lowercase());
        }
    }
    for opt in &store.settings.badwan_monitored_interfaces {
        if let Some(clean) = sanitize_iface_name(opt) {
            excluded.push(clean.to_ascii_lowercase());
        }
    }
    excluded
}

fn is_tunnel_or_wan_iface_lower(lower: &str) -> bool {
    lower.starts_with("tun")
        || lower.starts_with("tap")
        || lower.starts_with("tailscale")
        || lower.starts_with("fptn")
        || lower.starts_with("wg")
        || lower.starts_with("awg")
        || lower.starts_with("utun")
        || lower.starts_with("wan")
}

pub(crate) fn collect_managed_lan_ifaces(store: &RouterStoreData) -> Vec<String> {
    let excluded = collect_excluded_lan_ifaces_lower(store);

    let mut lan_ifaces = Vec::new();
    for raw in &store.settings.source_network_interfaces {
        let Some(clean) = sanitize_iface_name(raw) else {
            continue;
        };
        let lower = clean.to_ascii_lowercase();
        if excluded.iter().any(|e| e == &lower)
            || is_tunnel_or_wan_iface_lower(&lower)
            || lower.starts_with("podman")
            || lower.starts_with("docker")
            || lower.starts_with("veth")
            || lower.starts_with("cni")
            || lower.starts_with("virbr")
            || lower.starts_with("lxc")
        {
            continue;
        }
        if !lan_ifaces.iter().any(|x| x == &clean) {
            lan_ifaces.push(clean);
        }
    }
    if lan_ifaces.is_empty() {
        lan_ifaces.push(crate::platform::detect_default_lan_iface());
    }
    lan_ifaces
}

fn collect_ebpf_source_ifaces(store: &RouterStoreData) -> Vec<String> {
    let excluded = collect_excluded_lan_ifaces_lower(store);
    let mut ifaces = Vec::new();
    for raw in &store.settings.source_network_interfaces {
        let Some(clean) = sanitize_iface_name(raw) else {
            continue;
        };
        let lower = clean.to_ascii_lowercase();
        // Exclude WAN/tunnel and ephemeral veth interfaces, while keeping explicit
        // container/VM bridges (e.g. podman0, docker0, cni-*, virbr*, lxc*) that
        // the user selected in source_network_interfaces.
        if excluded.iter().any(|e| e == &lower)
            || is_tunnel_or_wan_iface_lower(&lower)
            || lower.starts_with("veth")
        {
            continue;
        }
        if !ifaces.iter().any(|x| x == &clean) {
            ifaces.push(clean);
        }
    }
    if ifaces.is_empty() {
        collect_managed_lan_ifaces(store)
    } else {
        ifaces
    }
}

pub const TAILSCALE_DERP_MAP_URL: &str = "https://controlplane.tailscale.com/derpmap/default";
pub const TAILSCALE_DERP_CACHE_PATH: &str = "/tmp/tachyon-core/tailscale-derp-stun.json";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TailscaleDerpCache {
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub ipv4: Vec<String>,
    #[serde(default)]
    pub ipv6: Vec<String>,
    #[serde(default)]
    pub stun_ports: Vec<u16>,
    #[serde(default)]
    pub last_error: String,
}

pub fn parse_tailscale_derpmap_json(
    raw: &str,
    now_unix: u64,
) -> anyhow::Result<TailscaleDerpCache> {
    let val: serde_json::Value = serde_json::from_str(raw)?;
    let regions = val
        .get("Regions")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| anyhow::anyhow!("tailscale derpmap missing Regions object"))?;
    let mut v4 = std::collections::BTreeSet::new();
    let mut v6 = std::collections::BTreeSet::new();
    let mut ports = std::collections::BTreeSet::new();
    for region in regions.values() {
        let Some(nodes) = region.get("Nodes").and_then(serde_json::Value::as_array) else {
            continue;
        };
        for node in nodes {
            if let Some(s) = node.get("IPv4").and_then(serde_json::Value::as_str)
                && let Ok(ip) = s.trim().parse::<std::net::Ipv4Addr>()
            {
                v4.insert(ip.to_string());
            }
            if let Some(s) = node.get("IPv6").and_then(serde_json::Value::as_str)
                && let Ok(ip) = s.trim().parse::<std::net::Ipv6Addr>()
            {
                v6.insert(ip.to_string());
            }
            let p = node
                .get("STUNPort")
                .and_then(serde_json::Value::as_u64)
                .filter(|&n| n > 0 && n <= u16::MAX as u64)
                .map(|n| n as u16)
                .unwrap_or(3478);
            ports.insert(p);
        }
    }
    if v4.is_empty() && v6.is_empty() {
        anyhow::bail!("tailscale derpmap contained no valid IPv4/IPv6 nodes");
    }
    Ok(TailscaleDerpCache {
        updated_at: now_unix,
        ipv4: v4.into_iter().collect(),
        ipv6: v6.into_iter().collect(),
        stun_ports: ports.into_iter().collect(),
        last_error: String::new(),
    })
}

pub fn load_tailscale_derp_cache(path: &std::path::Path) -> Option<TailscaleDerpCache> {
    let raw = std::fs::read_to_string(path).ok()?;
    let cache: TailscaleDerpCache = serde_json::from_str(&raw).ok()?;
    if cache.ipv4.is_empty() && cache.ipv6.is_empty() {
        return None;
    }
    Some(cache)
}

pub fn save_tailscale_derp_cache(
    path: &std::path::Path,
    cache: &TailscaleDerpCache,
) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let payload = serde_json::to_vec(cache)?;
    crate::crypto_gen::write_file_if_changed(path, &payload)?;
    Ok(())
}

pub fn parse_webrtc_stun_exception_counters(
    nft_output: &str,
) -> std::collections::HashMap<String, (u64, u64)> {
    let mut map: std::collections::HashMap<String, (u64, u64)> = std::collections::HashMap::new();
    const PREFIX: &str = "comment \"tachyon-webrtc-stun-exc:";
    for line in nft_output.lines() {
        let Some(c_pos) = line.find(PREFIX) else {
            continue;
        };
        let rest = &line[c_pos + PREFIX.len()..];
        let Some(end_q) = rest.find('"') else {
            continue;
        };
        let id = rest[..end_q].to_string();
        if id.is_empty() {
            continue;
        }
        let mut packets = 0u64;
        let mut bytes = 0u64;
        let tokens: Vec<&str> = line.split_whitespace().collect();
        for w in tokens.windows(2) {
            if w[0] == "packets"
                && let Ok(v) = w[1].parse::<u64>()
            {
                packets = v;
            } else if w[0] == "bytes"
                && let Ok(v) = w[1].parse::<u64>()
            {
                bytes = v;
            }
        }
        let entry = map.entry(id).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(packets);
        entry.1 = entry.1.saturating_add(bytes);
    }
    map
}

pub fn read_webrtc_stun_exception_counters() -> std::collections::HashMap<String, (u64, u64)> {
    let Ok(out) = std::process::Command::new("nft")
        .args(["list", "chain", "inet", "TachyonTable", "webrtc_filter"])
        .output()
    else {
        return std::collections::HashMap::new();
    };
    if !out.status.success() {
        return std::collections::HashMap::new();
    }
    parse_webrtc_stun_exception_counters(&String::from_utf8_lossy(&out.stdout))
}

fn is_ipv6_target(cidr_or_ip: &str) -> bool {
    cidr_or_ip.contains(':')
}

fn format_ports_expr(ports: &[u16]) -> Option<String> {
    let mut cleaned: Vec<u16> = ports.iter().copied().filter(|&p| p > 0).collect();
    cleaned.sort_unstable();
    cleaned.dedup();
    if cleaned.is_empty() {
        return None;
    }
    if cleaned.len() == 1 {
        Some(cleaned[0].to_string())
    } else {
        Some(format!(
            "{{ {} }}",
            cleaned
                .iter()
                .map(u16::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        ))
    }
}

fn append_webrtc_stun_exceptions(
    out: &mut String,
    exceptions: &[crate::store::WebrtcStunException],
    derp_cache: Option<&TailscaleDerpCache>,
    ipv6_active: bool,
) {
    for exc in exceptions {
        if !exc.enabled {
            continue;
        }
        if crate::store::validate_webrtc_stun_exception(exc).is_err() {
            continue;
        }
        let safe_id = crate::store::sanitize_stun_exception_id(&exc.id);
        if safe_id.is_empty() {
            continue;
        }
        let src = exc.source.trim().to_ascii_lowercase();
        let is_mac = src.split(':').count() == 6 && !src.contains('/') && src.len() == 17;
        let is_src_v6 = !is_mac && src.contains(':');

        let (dst_v4, dst_v6, ports_vec): (Vec<String>, Vec<String>, Vec<u16>) =
            if exc.target_mode.eq_ignore_ascii_case("tailscale_derp") {
                // Fail-closed: emit no return rule when DERP cache is missing or empty.
                let Some(cache) = derp_cache else {
                    continue;
                };
                if cache.ipv4.is_empty() && cache.ipv6.is_empty() {
                    continue;
                }
                let mut ports = exc.udp_ports.clone();
                ports.extend(cache.stun_ports.iter().copied());
                (cache.ipv4.clone(), cache.ipv6.clone(), ports)
            } else {
                let mut v4 = Vec::new();
                let mut v6 = Vec::new();
                for c in &exc.target_cidrs {
                    let t = c.trim();
                    if t.is_empty() {
                        continue;
                    }
                    if is_ipv6_target(t) {
                        v6.push(t.to_string());
                    } else {
                        v4.push(t.to_string());
                    }
                }
                (v4, v6, exc.udp_ports.clone())
            };

        let Some(ports_expr) = format_ports_expr(&ports_vec) else {
            continue;
        };

        if !dst_v4.is_empty() && !is_src_v6 {
            let src_match = if is_mac {
                format!("ether saddr {src}")
            } else {
                format!("ip saddr {src}")
            };
            let dst_expr = if dst_v4.len() == 1 {
                dst_v4[0].clone()
            } else {
                format!("{{ {} }}", dst_v4.join(", "))
            };
            let _ = writeln!(
                out,
                "        {src_match} ip daddr {dst_expr} udp dport {ports_expr} counter return comment \"tachyon-webrtc-stun-exc:{safe_id}\""
            );
        }
        if ipv6_active && !dst_v6.is_empty() && (is_mac || is_src_v6) {
            let src_match = if is_mac {
                format!("ether saddr {src}")
            } else {
                format!("ip6 saddr {src}")
            };
            let dst_expr = if dst_v6.len() == 1 {
                dst_v6[0].clone()
            } else {
                format!("{{ {} }}", dst_v6.join(", "))
            };
            let _ = writeln!(
                out,
                "        {src_match} ip6 daddr {dst_expr} udp dport {ports_expr} counter return comment \"tachyon-webrtc-stun-exc:{safe_id}\""
            );
        }
    }
}

fn append_webrtc_filter_chain(
    out: &mut String,
    bypass_ifaces: &[String],
    proxy_udp_ports_literal: &str,
    exceptions: &[crate::store::WebrtcStunException],
    derp_cache: Option<&TailscaleDerpCache>,
    ipv6_active: bool,
) {
    let _ = writeln!(out, "    chain webrtc_filter {{");
    append_ifname_match_return(out, "        ", "iifname", bypass_ifaces);
    let _ = writeln!(
        out,
        "        meta mark & {ROUTER_TPROXY_FWMARK} == {ROUTER_TPROXY_FWMARK} return"
    );
    let _ = writeln!(
        out,
        "        meta mark & {BYPASS_FWMARK} == {BYPASS_FWMARK} return"
    );
    let _ = writeln!(
        out,
        "        meta mark & {TAILSCALE_TUNNEL_BYPASS_MARK_MASK} != 0 return"
    );
    let _ = writeln!(
        out,
        "        meta mark & {TAILSCALE_DAEMON_BYPASS_MARK} != 0 return"
    );
    let _ = writeln!(
        out,
        "        meta mark & 0x00ff0000 == {FPTN_TUNNEL_BYPASS_MARK} return"
    );
    if !proxy_udp_ports_literal.is_empty() {
        let _ = writeln!(
            out,
            "        udp dport {{ {proxy_udp_ports_literal} }} return"
        );
        let _ = writeln!(
            out,
            "        udp sport {{ {proxy_udp_ports_literal} }} return"
        );
    }
    append_webrtc_stun_exceptions(out, exceptions, derp_cache, ipv6_active);
    let _ = writeln!(out, "        udp dport {{ 3478, 5349, 19302 }} reject");
    let _ = writeln!(out, "    }}");
}

fn append_lan_ipv6_isolation_chains(
    out: &mut String,
    lan_ifaces: &[String],
    ipv6_active: bool,
    forward_guard: bool,
) {
    let lan_ifaces_literal = lan_ifaces
        .iter()
        .map(|i| format!("\"{i}\""))
        .collect::<Vec<_>>()
        .join(", ");
    if !ipv6_active && !lan_ifaces_literal.is_empty() {
        let _ = writeln!(
            out,
            "    chain lan_ipv6_guard_in {{
        type filter hook input priority filter; policy accept;
        iifname {{ {lan_ifaces_literal} }} icmpv6 type nd-router-solicit drop
        iifname {{ {lan_ifaces_literal} }} udp sport 546 udp dport 547 drop
    }}"
        );
        let _ = writeln!(
            out,
            "    chain lan_ipv6_guard_out {{
        type filter hook output priority filter; policy accept;
        oifname {{ {lan_ifaces_literal} }} icmpv6 type nd-router-advert drop
        oifname {{ {lan_ifaces_literal} }} udp sport 547 udp dport 546 drop
    }}"
        );
    }
    if forward_guard {
        let _ = writeln!(out, "    chain ipv6_forward_guard {{");
        let _ = writeln!(
            out,
            "        type filter hook forward priority filter; policy accept;"
        );
        if !ipv6_active && !lan_ifaces_literal.is_empty() {
            let _ = writeln!(
                out,
                "        iifname {{ {lan_ifaces_literal} }} icmpv6 type nd-router-solicit drop"
            );
            let _ = writeln!(
                out,
                "        oifname {{ {lan_ifaces_literal} }} icmpv6 type nd-router-advert drop"
            );
            let _ = writeln!(
                out,
                "        iifname {{ {lan_ifaces_literal} }} udp sport 546 udp dport 547 drop"
            );
            let _ = writeln!(
                out,
                "        oifname {{ {lan_ifaces_literal} }} udp sport 547 udp dport 546 drop"
            );
        }
        let _ = writeln!(
            out,
            "        icmpv6 type {{ destination-unreachable, packet-too-big, time-exceeded, parameter-problem }} return"
        );
        let _ = writeln!(out, "        ip6 daddr @localv6 return");
        let _ = writeln!(
            out,
            "        meta nfproto ipv6 reject with icmpx type admin-prohibited"
        );
        let _ = writeln!(out, "    }}");
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FirewallDnatRedirect {
    protos: Vec<&'static str>,
    src_dip: Option<String>,
    src_dport: String,
    dest_ip: String,
    dest_port: Option<String>,
}

fn unquote_uci_value(raw: &str) -> String {
    let mut s = raw.trim();
    if let (Some(first), Some(last)) = (s.chars().next(), s.chars().last())
        && ((first == '\'' && last == '\'') || (first == '"' && last == '"'))
        && s.len() >= 2
    {
        s = &s[1..s.len() - 1];
        return s.trim().to_string();
    }
    // Strip unquoted trailing inline comment if present
    if let Some((before, _)) = s.split_once('#') {
        s = before.trim();
    }
    s.trim_matches('\'').trim_matches('"').trim().to_string()
}

fn normalize_nft_port_spec(raw: &str) -> Option<(String, bool)> {
    let mut items: Vec<String> = Vec::new();
    for tok in raw.split([',', ' ', '\t']) {
        let t = tok.trim();
        if t.is_empty() {
            continue;
        }
        let norm = t.replace(':', "-");
        if let Some((a_s, b_s)) = norm.split_once('-') {
            if let (Ok(lo), Ok(hi)) = (a_s.trim().parse::<u16>(), b_s.trim().parse::<u16>())
                && lo > 0
                && hi >= lo
            {
                let item = if lo == hi {
                    lo.to_string()
                } else {
                    format!("{lo}-{hi}")
                };
                if !items.contains(&item) {
                    items.push(item);
                }
            }
        } else if let Ok(p) = norm.parse::<u16>()
            && p > 0
        {
            let item = p.to_string();
            if !items.contains(&item) {
                items.push(item);
            }
        }
    }
    match items.len() {
        0 => None,
        1 => {
            let single = !items[0].contains('-');
            Some((items.into_iter().next()?, single))
        }
        _ => Some((format!("{{ {} }}", items.join(", ")), false)),
    }
}

fn parse_uci_dnat_protos(raw: &str) -> Vec<&'static str> {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() || lower == "all" {
        return vec!["tcp", "udp"];
    }
    let mut out = Vec::new();
    for tok in lower.split(|c: char| c.is_ascii_whitespace() || matches!(c, ',' | '+' | '/')) {
        match tok.trim() {
            "tcp" if !out.contains(&"tcp") => out.push("tcp"),
            "udp" if !out.contains(&"udp") => out.push("udp"),
            "tcpudp" => {
                if !out.contains(&"tcp") {
                    out.push("tcp");
                }
                if !out.contains(&"udp") {
                    out.push("udp");
                }
            }
            _ => {}
        }
    }
    out
}

fn parse_firewall_dnat_redirects(raw: &str) -> Vec<FirewallDnatRedirect> {
    #[derive(Default)]
    struct RawSection {
        is_redirect: bool,
        opts: HashMap<String, Vec<String>>,
    }

    let mut sections: Vec<RawSection> = Vec::new();
    let mut current: Option<RawSection> = None;

    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("config")
            && rest.chars().next().is_some_and(|c| c.is_ascii_whitespace())
        {
            if let Some(prev) = current.take()
                && prev.is_redirect
            {
                sections.push(prev);
            }
            let stype = rest
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_matches('\'')
                .trim_matches('"');
            current = Some(RawSection {
                is_redirect: stype == "redirect",
                opts: HashMap::new(),
            });
            continue;
        }
        let Some(sec) = current.as_mut() else {
            continue;
        };
        if !sec.is_redirect {
            continue;
        }
        let rest = if let Some(r) = line.strip_prefix("option")
            && r.chars().next().is_some_and(|c| c.is_ascii_whitespace())
        {
            r.trim_start()
        } else if let Some(r) = line.strip_prefix("list")
            && r.chars().next().is_some_and(|c| c.is_ascii_whitespace())
        {
            r.trim_start()
        } else {
            continue;
        };
        let Some((key, val_raw)) = rest.split_once(|c: char| c.is_ascii_whitespace()) else {
            continue;
        };
        let k = key.trim().trim_matches('\'').trim_matches('"');
        let v = unquote_uci_value(val_raw);
        if !k.is_empty() && !v.is_empty() {
            sec.opts.entry(k.to_string()).or_default().push(v);
        }
    }
    if let Some(prev) = current.take()
        && prev.is_redirect
    {
        sections.push(prev);
    }

    let mut redirects = Vec::new();
    for sec in sections {
        let first = |k: &str| {
            sec.opts
                .get(k)
                .and_then(|v| v.first())
                .map(String::as_str)
                .unwrap_or("")
                .trim()
        };
        let enabled = first("enabled").to_ascii_lowercase();
        if matches!(enabled.as_str(), "0" | "false" | "off" | "no") {
            continue;
        }
        let target = first("target").to_ascii_uppercase();
        if !target.is_empty() && target != "DNAT" {
            continue;
        }
        let reflection = first("reflection").to_ascii_lowercase();
        if matches!(reflection.as_str(), "0" | "false" | "off" | "no") {
            continue;
        }
        if first("family").eq_ignore_ascii_case("ipv6") {
            continue;
        }
        let src = first("src").to_ascii_lowercase();
        if !src.is_empty() && src != "wan" && src != "*" && !src.starts_with("wan") {
            continue;
        }
        let src_port = first("src_port");
        if !src_port.is_empty() && src_port != "*" {
            continue;
        }
        let src_ip = first("src_ip");
        if !src_ip.is_empty() && src_ip != "*" && src_ip != "0.0.0.0/0" {
            continue;
        }
        let dest_ip = first("dest_ip");
        if dest_ip.parse::<std::net::Ipv4Addr>().is_err() {
            continue;
        }
        let src_dip_raw = first("src_dip");
        let src_dip =
            if !src_dip_raw.is_empty() && src_dip_raw.parse::<std::net::Ipv4Addr>().is_ok() {
                Some(src_dip_raw.to_string())
            } else {
                None
            };
        let raw_src_dport = if !first("src_dport").is_empty() {
            sec.opts
                .get("src_dport")
                .map(|v| v.join(" "))
                .unwrap_or_default()
        } else if !first("dest_port").is_empty() {
            sec.opts
                .get("dest_port")
                .map(|v| v.join(" "))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let Some((src_dport, _)) = normalize_nft_port_spec(&raw_src_dport) else {
            continue;
        };
        let dest_port = sec
            .opts
            .get("dest_port")
            .and_then(|v| normalize_nft_port_spec(&v.join(" ")))
            .and_then(|(spec, is_single)| is_single.then_some(spec));
        let proto_raw = sec
            .opts
            .get("proto")
            .map(|v| v.join(" "))
            .unwrap_or_default();
        let protos = parse_uci_dnat_protos(&proto_raw);
        if protos.is_empty() {
            continue;
        }
        redirects.push(FirewallDnatRedirect {
            protos,
            src_dip,
            src_dport,
            dest_ip: dest_ip.to_string(),
            dest_port,
        });
    }
    redirects
}

fn collect_lan_router_ipv4s_from_network(raw: &str) -> Vec<String> {
    let mut ips = Vec::new();
    let mut in_lan_like = false;
    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("config")
            && rest.chars().next().is_some_and(|c| c.is_ascii_whitespace())
        {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            let stype = parts
                .first()
                .copied()
                .unwrap_or("")
                .trim_matches('\'')
                .trim_matches('"');
            let sname = parts
                .get(1)
                .copied()
                .unwrap_or("")
                .trim_matches('\'')
                .trim_matches('"')
                .to_ascii_lowercase();
            in_lan_like = stype == "interface"
                && !sname.is_empty()
                && sname != "loopback"
                && !sname.starts_with("wan")
                && !sname.starts_with("wg")
                && !sname.starts_with("awg")
                && !sname.starts_with("tailscale")
                && !sname.starts_with("fptn");
            continue;
        }
        if !in_lan_like {
            continue;
        }
        let rest = if let Some(r) = line.strip_prefix("option")
            && r.chars().next().is_some_and(|c| c.is_ascii_whitespace())
        {
            r.trim_start()
        } else if let Some(r) = line.strip_prefix("list")
            && r.chars().next().is_some_and(|c| c.is_ascii_whitespace())
        {
            r.trim_start()
        } else {
            continue;
        };
        let Some((key, val_raw)) = rest.split_once(|c: char| c.is_ascii_whitespace()) else {
            continue;
        };
        if key.trim().trim_matches('\'').trim_matches('"') != "ipaddr" {
            continue;
        }
        let val = unquote_uci_value(val_raw);
        for tok in val.split([',', ' ', '\t']) {
            let ip_only = tok.split('/').next().unwrap_or("").trim();
            if let Ok(v4) = ip_only.parse::<std::net::Ipv4Addr>()
                && !v4.is_loopback()
                && !v4.is_unspecified()
                && v4.is_private()
            {
                let s = v4.to_string();
                if !ips.contains(&s) {
                    ips.push(s);
                }
            }
        }
    }
    ips
}

fn read_runtime_dnat_context() -> (Vec<FirewallDnatRedirect>, Vec<String>) {
    let redirects = std::fs::read_to_string("/etc/config/firewall")
        .map(|raw| parse_firewall_dnat_redirects(&raw))
        .unwrap_or_default();
    let lan_v4_ips = std::fs::read_to_string("/etc/config/network")
        .map(|raw| collect_lan_router_ipv4s_from_network(&raw))
        .unwrap_or_default();
    (redirects, lan_v4_ips)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DhcpSplitDnsContext {
    pub local_domain_suffixes: Vec<String>,
    pub address_records: Vec<(String, String)>,
}

pub fn parse_dhcp_split_dns_context(raw: &str) -> DhcpSplitDnsContext {
    let mut ctx = DhcpSplitDnsContext::default();
    let mut current_section_type = "";
    let mut domain_name = String::new();
    let mut domain_ip = String::new();

    let flush_domain = |ctx: &mut DhcpSplitDnsContext, name: &mut String, ip: &mut String| {
        let clean_name = name
            .trim()
            .trim_matches('/')
            .trim_start_matches('.')
            .to_ascii_lowercase();
        let clean_ip = ip.trim();
        if !clean_name.is_empty()
            && (clean_ip.parse::<std::net::Ipv4Addr>().is_ok()
                || clean_ip.parse::<std::net::Ipv6Addr>().is_ok())
        {
            if !ctx
                .local_domain_suffixes
                .iter()
                .any(|d| d.eq_ignore_ascii_case(&clean_name))
            {
                ctx.local_domain_suffixes.push(clean_name.clone());
            }
            if !ctx
                .address_records
                .iter()
                .any(|(d, i)| d.eq_ignore_ascii_case(&clean_name) && i == clean_ip)
            {
                ctx.address_records.push((clean_name, clean_ip.to_string()));
            }
        }
        name.clear();
        ip.clear();
    };

    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("config")
            && rest.chars().next().is_some_and(|c| c.is_ascii_whitespace())
        {
            if current_section_type == "domain" {
                flush_domain(&mut ctx, &mut domain_name, &mut domain_ip);
            }
            let stype = rest
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_matches('\'')
                .trim_matches('"');
            current_section_type = stype;
            continue;
        }

        let rest = if let Some(r) = line.strip_prefix("option")
            && r.chars().next().is_some_and(|c| c.is_ascii_whitespace())
        {
            r.trim_start()
        } else if let Some(r) = line.strip_prefix("list")
            && r.chars().next().is_some_and(|c| c.is_ascii_whitespace())
        {
            r.trim_start()
        } else {
            continue;
        };

        let Some((key_raw, val_raw)) = rest.split_once(|c: char| c.is_ascii_whitespace()) else {
            continue;
        };
        let key = key_raw.trim().trim_matches('\'').trim_matches('"');
        let val = unquote_uci_value(val_raw);

        match current_section_type {
            "dnsmasq" => match key {
                "domain" | "local" => {
                    let dom = val
                        .trim()
                        .trim_matches('/')
                        .trim_start_matches('.')
                        .to_ascii_lowercase();
                    if !dom.is_empty()
                        && !ctx
                            .local_domain_suffixes
                            .iter()
                            .any(|d| d.eq_ignore_ascii_case(&dom))
                    {
                        ctx.local_domain_suffixes.push(dom);
                    }
                }
                "address" => {
                    let parts: Vec<&str> =
                        val.split('/').filter(|s| !s.trim().is_empty()).collect();
                    if parts.len() >= 2 {
                        let dom = parts[0].trim().trim_start_matches('.').to_ascii_lowercase();
                        if !dom.is_empty() {
                            if !ctx
                                .local_domain_suffixes
                                .iter()
                                .any(|d| d.eq_ignore_ascii_case(&dom))
                            {
                                ctx.local_domain_suffixes.push(dom.clone());
                            }
                            for ip_part in &parts[1..] {
                                let ip = ip_part.trim();
                                if (ip.parse::<std::net::Ipv4Addr>().is_ok()
                                    || ip.parse::<std::net::Ipv6Addr>().is_ok())
                                    && !ctx
                                        .address_records
                                        .iter()
                                        .any(|(d, i)| d.eq_ignore_ascii_case(&dom) && i == ip)
                                {
                                    ctx.address_records.push((dom.clone(), ip.to_string()));
                                }
                            }
                        }
                    }
                }
                _ => {}
            },
            "domain" => match key {
                "name" => domain_name = val,
                "ip" => domain_ip = val,
                _ => {}
            },
            _ => {}
        }
    }

    if current_section_type == "domain" {
        flush_domain(&mut ctx, &mut domain_name, &mut domain_ip);
    }

    ctx
}

pub fn read_runtime_dhcp_split_dns_context() -> DhcpSplitDnsContext {
    std::fs::read_to_string("/etc/config/dhcp")
        .map(|raw| parse_dhcp_split_dns_context(&raw))
        .unwrap_or_default()
}

pub fn build_dnsmasq_dropin_config(store: &RouterStoreData) -> String {
    use std::fmt::Write;
    let mut out = String::from("no-resolv\nserver=127.0.0.42#53\n");
    #[cfg(feature = "adguard-hosts")]
    let static_map = crate::adguard_hosts::collect_inline_rules(store).static_hosts;
    #[cfg(not(feature = "adguard-hosts"))]
    let static_map = crate::config_gen::collect_inline_static_hosts_map(store);
    let mut written = std::collections::HashSet::new();
    for (dom, ips) in &static_map {
        let clean_dom = dom.trim().trim_start_matches('.').to_ascii_lowercase();
        if clean_dom.is_empty() {
            continue;
        }
        for ip in ips {
            let clean_ip = ip.trim();
            if (clean_ip.parse::<std::net::Ipv4Addr>().is_ok()
                || clean_ip.parse::<std::net::Ipv6Addr>().is_ok())
                && written.insert(format!("{clean_dom}:{clean_ip}"))
            {
                let _ = writeln!(out, "address=/{clean_dom}/{clean_ip}");
            }
        }
    }
    out
}

fn append_dnat_output_chains(
    out: &mut String,
    redirects: &[FirewallDnatRedirect],
    lan_v4_ips: &[String],
    lan_ifaces_literal: &str,
    fakeip_v4: Option<&str>,
) {
    if redirects.is_empty() {
        return;
    }
    let _ = writeln!(
        out,
        "    chain dnat_output {{
        type nat hook output priority -100; policy accept;
        ip daddr 127.0.0.0/8 return"
    );
    if let Some(fip) = fakeip_v4 {
        let _ = writeln!(out, "        ip daddr {fip} return");
    }
    let emit_redirect = |out: &mut String, r: &FirewallDnatRedirect| {
        let dst_target = match &r.dest_port {
            Some(dp) => format!("{}:{dp}", r.dest_ip),
            None => r.dest_ip.clone(),
        };
        let daddr_match = match &r.src_dip {
            Some(ip) => format!("ip daddr {ip}"),
            None => "fib daddr type local".to_string(),
        };
        for proto in &r.protos {
            let _ = writeln!(
                out,
                "        {daddr_match} {proto} dport {} dnat ip to {dst_target} comment \"tachyon-dnat-reflection\"",
                r.src_dport
            );
        }
    };
    if !lan_v4_ips.is_empty() {
        let _ = writeln!(
            out,
            "        ip daddr {{ {} }} return",
            lan_v4_ips.join(", ")
        );
        for r in redirects {
            emit_redirect(out, r);
        }
    } else {
        for r in redirects.iter().filter(|r| r.src_dip.is_some()) {
            emit_redirect(out, r);
        }
        if redirects.iter().any(|r| r.src_dip.is_none()) {
            // When static LAN router IPs are unavailable, protect @localv4 destinations before
            // wildcard `fib daddr type local` so router-to-LAN admin traffic is not redirected.
            let _ = writeln!(out, "        ip daddr @localv4 return");
            for r in redirects.iter().filter(|r| r.src_dip.is_none()) {
                emit_redirect(out, r);
            }
        }
    }
    let _ = writeln!(out, "    }}");
    let mut dest_ips: Vec<String> = Vec::new();
    for r in redirects {
        if !dest_ips.contains(&r.dest_ip) {
            dest_ips.push(r.dest_ip.clone());
        }
    }
    let dest_ips_literal = dest_ips.join(", ");
    let _ = writeln!(
        out,
        "    chain postrouting_dnat_output {{
        type nat hook postrouting priority 100; policy accept;
        meta nfproto ipv4 fib saddr type local oifname {lan_ifaces_literal} ip daddr {{ {dest_ips_literal} }} ct status dnat masquerade comment \"tachyon-dnat-output-snat\"
    }}"
    );
}

/// Compile the complete `inet TachyonTable` nftables ruleset from `RouterStoreData`.
/// With native `tachyon-core` handling all protocols (`desync`, `wdtt`, `fptn`, `tailscale`, `proxy`),
/// there are zero `NFQUEUE` chains and zero local `ciadpi` redirects — a single clean TProxy contour.
pub fn compile_nftables_ruleset(store: &RouterStoreData) -> String {
    let wan6 = crate::store::detect_wan6_runtime_available();
    let cache = crate::store::load_cached_wan6_runtime_state();
    compile_nftables_ruleset_with_wan6(store, wan6, &cache.wan6_prefixes)
}

pub fn compile_nftables_ruleset_with_wan6(
    store: &RouterStoreData,
    wan6_available: bool,
    extra_local_v6: &[String],
) -> String {
    compile_nftables_ruleset_with_wan6_and_opts(
        store,
        wan6_available,
        extra_local_v6,
        &NftCompileOpts::default(),
    )
}

fn compile_nftables_ruleset_with_wan6_and_opts(
    store: &RouterStoreData,
    wan6_available: bool,
    extra_local_v6: &[String],
    opts: &NftCompileOpts,
) -> String {
    let (redirects, lan_v4_ips) = read_runtime_dnat_context();
    compile_nftables_ruleset_full_with_opts(
        store,
        wan6_available,
        extra_local_v6,
        &redirects,
        &lan_v4_ips,
        opts,
    )
}

fn append_localv4_set(out: &mut String) {
    let _ = writeln!(
        out,
        "    set localv4 {{
        type ipv4_addr
        flags interval
        elements = {{
            0.0.0.0/8,
            10.0.0.0/8,
            100.64.0.0/10,
            127.0.0.0/8,
            169.254.0.0/16,
            172.16.0.0/12,
            192.168.0.0/16,
            224.0.0.0/4,
            240.0.0.0/4
        }}
    }}"
    );
}

#[cfg(feature = "parental")]
pub(crate) fn parse_guest_device_buckets(
    items: &[String],
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut v4 = Vec::new();
    let mut v6 = Vec::new();
    let mut lladdrs = Vec::new();
    for raw in items {
        let g = raw.trim();
        if g.is_empty() {
            continue;
        }
        if let Some(lladdr) = crate::store::normalize_lladdr(g) {
            if !lladdrs.contains(&lladdr) {
                lladdrs.push(lladdr);
            }
        } else if let Some((ip_part, prefix_part)) = g.split_once('/') {
            if let (Ok(_), Ok(p)) = (
                ip_part.trim().parse::<std::net::Ipv4Addr>(),
                prefix_part.trim().parse::<u8>(),
            ) && p <= 32
            {
                let item = g.to_string();
                if !v4.contains(&item) {
                    v4.push(item);
                }
            } else if let (Ok(_), Ok(p)) = (
                ip_part.trim().parse::<std::net::Ipv6Addr>(),
                prefix_part.trim().parse::<u8>(),
            ) && p <= 128
            {
                let item = g.to_string();
                if !v6.contains(&item) {
                    v6.push(item);
                }
            }
        } else if g.parse::<std::net::Ipv4Addr>().is_ok() {
            let item = g.to_string();
            if !v4.contains(&item) {
                v4.push(item);
            }
        } else if g.parse::<std::net::Ipv6Addr>().is_ok() {
            let item = g.to_string();
            if !v6.contains(&item) {
                v6.push(item);
            }
        }
    }
    (v4, v6, lladdrs)
}

#[cfg(feature = "parental")]
pub(crate) fn collect_router_admin_ports(store: &RouterStoreData) -> String {
    let mut ports: Vec<u16> = vec![22, 80, 443, 1680, 9090];
    if store.settings.listen_port > 0 {
        ports.push(store.settings.listen_port);
    }
    if let Some((_, port_str)) = store.settings.clash_api_addr.trim().rsplit_once(':')
        && let Ok(port) = port_str.trim().parse::<u16>()
        && port > 0
    {
        ports.push(port);
    }
    ports.sort_unstable();
    ports.dedup();
    ports
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(feature = "parental")]
pub(crate) fn is_guest_mode_zero_trust(gm: &crate::store::GuestModeConfig) -> bool {
    matches!(
        gm.mode.trim().to_ascii_lowercase().as_str(),
        "inverted" | "all"
    )
}

#[cfg(feature = "parental")]
pub(crate) fn guest_mode_has_active_rules(gm: &crate::store::GuestModeConfig) -> bool {
    if !gm.enabled {
        return false;
    }
    let has_actions = gm.block_router_admin
        || gm.isolate_lan
        || !gm.allowed_ports.is_empty()
        || gm.bandwidth_limit_mbps > 0
        || !gm.allow_proxy;
    if !has_actions {
        return false;
    }
    if is_guest_mode_zero_trust(gm) {
        let (tv4, tv6, tmac) = parse_guest_device_buckets(&gm.trusted_devices);
        !tv4.is_empty() || !tv6.is_empty() || !tmac.is_empty()
    } else {
        let (gv4, gv6, gmac) = parse_guest_device_buckets(&gm.guest_devices);
        !gv4.is_empty() || !gv6.is_empty() || !gmac.is_empty()
    }
}

pub(crate) fn has_source_aware_dns(store: &RouterStoreData, ipv6_active: bool) -> bool {
    let (v4, v6) = crate::config_gen::collect_source_aware_dns_cidrs(store, ipv6_active);
    !v4.is_empty() || !v6.is_empty()
}

#[cfg(feature = "parental")]
pub(crate) fn format_guest_allowed_ports(
    gm: &crate::store::GuestModeConfig,
    include_source_dns_port: bool,
) -> Option<String> {
    if gm.allowed_ports.is_empty() {
        return None;
    }
    let mut ports: Vec<u16> = gm.allowed_ports.clone();
    if !ports.contains(&53) {
        ports.push(53);
    }
    if include_source_dns_port && !ports.contains(&crate::config_gen::SOURCE_DNS_INBOUND_PORT) {
        ports.push(crate::config_gen::SOURCE_DNS_INBOUND_PORT);
    }
    ports.sort_unstable();
    ports.dedup();
    Some(
        ports
            .iter()
            .map(u16::to_string)
            .collect::<Vec<_>>()
            .join(", "),
    )
}

#[cfg(feature = "parental")]
fn append_guest_zero_trust_chain(
    out: &mut String,
    store: &RouterStoreData,
    need_localv6: bool,
    ipv6_active: bool,
    fakeip_v6: &str,
    include_allow_proxy_accept: bool,
) {
    let (trusted_v4, trusted_v6, trusted_mac) =
        parse_guest_device_buckets(&store.guest_mode.trusted_devices);
    let admin_ports = collect_router_admin_ports(store);
    let source_dns_active = has_source_aware_dns(store, ipv6_active);
    let dns_ports_expr = if source_dns_active {
        format!("{{ 53, {} }}", crate::config_gen::SOURCE_DNS_INBOUND_PORT)
    } else {
        "53".to_string()
    };
    let guest_allowed_ports = format_guest_allowed_ports(&store.guest_mode, source_dns_active);
    let fakeip_v6_exempt_clause =
        if store.guest_mode.allow_proxy && ipv6_active && store.settings.fakeip_enabled {
            format!(" ip6 daddr != {fakeip_v6}")
        } else {
            String::new()
        };

    let _ = writeln!(out, "    chain guest_guard {{");
    if !trusted_v4.is_empty() {
        let _ = writeln!(
            out,
            "        ip saddr {{ {} }} return",
            trusted_v4.join(", ")
        );
    }
    if !trusted_v6.is_empty() {
        let _ = writeln!(
            out,
            "        ip6 saddr {{ {} }} return",
            trusted_v6.join(", ")
        );
    }
    if !trusted_mac.is_empty() {
        let _ = writeln!(
            out,
            "        ether saddr {{ {} }} return",
            trusted_mac.join(", ")
        );
    }
    let _ = writeln!(out, "        udp dport {{ 67, 68, 547 }} return");

    if store.guest_mode.block_router_admin {
        let _ = writeln!(
            out,
            "        ip daddr @localv4 meta l4proto {{ tcp, udp }} th dport {{ {admin_ports} }} drop"
        );
        if need_localv6 {
            let _ = writeln!(
                out,
                "        ip6 daddr @localv6{fakeip_v6_exempt_clause} meta l4proto {{ tcp, udp }} th dport {{ {admin_ports} }} drop"
            );
        }
        let _ = writeln!(
            out,
            "        fib daddr type local meta l4proto {{ tcp, udp }} th dport {{ {admin_ports} }} drop"
        );
    }
    if store.guest_mode.isolate_lan {
        let _ = writeln!(
            out,
            "        ip daddr @localv4 meta l4proto {{ tcp, udp }} th dport != {dns_ports_expr} drop"
        );
        if need_localv6 {
            let _ = writeln!(
                out,
                "        ip6 daddr @localv6{fakeip_v6_exempt_clause} meta l4proto {{ tcp, udp }} th dport != {dns_ports_expr} drop"
            );
        }
    }
    if let Some(ref port_list) = guest_allowed_ports {
        let _ = writeln!(
            out,
            "        ip daddr != @localv4 meta l4proto {{ tcp, udp }} th dport != {{ {port_list} }} drop"
        );
        if need_localv6 {
            let _ = writeln!(
                out,
                "        ip6 daddr != @localv6 meta l4proto {{ tcp, udp }} th dport != {{ {port_list} }} drop"
            );
        }
    }
    if store.guest_mode.bandwidth_limit_mbps > 0 {
        let rate_kbytes = (u64::from(store.guest_mode.bandwidth_limit_mbps) * 125).max(1);
        let _ = writeln!(
            out,
            "        limit rate over {rate_kbytes} kbytes/second drop"
        );
    }
    if include_allow_proxy_accept && !store.guest_mode.allow_proxy {
        let _ = writeln!(out, "        accept");
    }
    let _ = writeln!(out, "    }}");
}

#[cfg(feature = "parental")]
fn append_selected_guest_rules(
    out: &mut String,
    store: &RouterStoreData,
    need_localv6: bool,
    ipv6_active: bool,
    fakeip_v6: &str,
    include_allow_proxy_return: bool,
) {
    let (guests_v4, guests_v6, guests_mac) =
        parse_guest_device_buckets(&store.guest_mode.guest_devices);
    let admin_ports = collect_router_admin_ports(store);
    let source_dns_active = has_source_aware_dns(store, ipv6_active);
    let dns_ports_expr = if source_dns_active {
        format!("{{ 53, {} }}", crate::config_gen::SOURCE_DNS_INBOUND_PORT)
    } else {
        "53".to_string()
    };
    let guest_allowed_ports = format_guest_allowed_ports(&store.guest_mode, source_dns_active);
    let fakeip_v6_exempt_clause =
        if store.guest_mode.allow_proxy && ipv6_active && store.settings.fakeip_enabled {
            format!(" ip6 daddr != {fakeip_v6}")
        } else {
            String::new()
        };

    if !guests_v4.is_empty() {
        let guest_set = guests_v4.join(", ");
        if store.guest_mode.block_router_admin {
            let _ = writeln!(
                out,
                "        ip saddr {{ {guest_set} }} ip daddr @localv4 meta l4proto {{ tcp, udp }} th dport {{ {admin_ports} }} drop"
            );
            let _ = writeln!(
                out,
                "        ip saddr {{ {guest_set} }} fib daddr type local meta l4proto {{ tcp, udp }} th dport {{ {admin_ports} }} drop"
            );
        }
        if store.guest_mode.isolate_lan {
            let _ = writeln!(
                out,
                "        ip saddr {{ {guest_set} }} ip daddr @localv4 meta l4proto {{ tcp, udp }} th dport != {dns_ports_expr} drop"
            );
        }
        if let Some(ref port_list) = guest_allowed_ports {
            let _ = writeln!(
                out,
                "        ip saddr {{ {guest_set} }} ip daddr != @localv4 meta l4proto {{ tcp, udp }} th dport != {{ {port_list} }} drop"
            );
        }
        if store.guest_mode.bandwidth_limit_mbps > 0 {
            let rate_kbytes = (u64::from(store.guest_mode.bandwidth_limit_mbps) * 125).max(1);
            let _ = writeln!(
                out,
                "        ip saddr {{ {guest_set} }} limit rate over {rate_kbytes} kbytes/second drop"
            );
        }
        if include_allow_proxy_return && !store.guest_mode.allow_proxy {
            let _ = writeln!(out, "        ip saddr {{ {guest_set} }} return");
        }
    }
    if !guests_v6.is_empty() {
        let guest6_set = guests_v6.join(", ");
        if need_localv6 {
            if store.guest_mode.block_router_admin {
                let _ = writeln!(
                    out,
                    "        ip6 saddr {{ {guest6_set} }} ip6 daddr @localv6{fakeip_v6_exempt_clause} meta l4proto {{ tcp, udp }} th dport {{ {admin_ports} }} drop"
                );
                let _ = writeln!(
                    out,
                    "        ip6 saddr {{ {guest6_set} }} fib daddr type local meta l4proto {{ tcp, udp }} th dport {{ {admin_ports} }} drop"
                );
            }
            if store.guest_mode.isolate_lan {
                let _ = writeln!(
                    out,
                    "        ip6 saddr {{ {guest6_set} }} ip6 daddr @localv6{fakeip_v6_exempt_clause} meta l4proto {{ tcp, udp }} th dport != {dns_ports_expr} drop"
                );
            }
            if let Some(ref port_list) = guest_allowed_ports {
                let _ = writeln!(
                    out,
                    "        ip6 saddr {{ {guest6_set} }} ip6 daddr != @localv6 meta l4proto {{ tcp, udp }} th dport != {{ {port_list} }} drop"
                );
            }
            if store.guest_mode.bandwidth_limit_mbps > 0 {
                let rate_kbytes = (u64::from(store.guest_mode.bandwidth_limit_mbps) * 125).max(1);
                let _ = writeln!(
                    out,
                    "        ip6 saddr {{ {guest6_set} }} limit rate over {rate_kbytes} kbytes/second drop"
                );
            }
        }
        if include_allow_proxy_return && !store.guest_mode.allow_proxy {
            let _ = writeln!(out, "        ip6 saddr {{ {guest6_set} }} return");
        }
    }
    if !guests_mac.is_empty() {
        let mac_set = guests_mac.join(", ");
        if store.guest_mode.block_router_admin {
            let _ = writeln!(
                out,
                "        ether saddr {{ {mac_set} }} ip daddr @localv4 meta l4proto {{ tcp, udp }} th dport {{ {admin_ports} }} drop"
            );
            if need_localv6 {
                let _ = writeln!(
                    out,
                    "        ether saddr {{ {mac_set} }} ip6 daddr @localv6{fakeip_v6_exempt_clause} meta l4proto {{ tcp, udp }} th dport {{ {admin_ports} }} drop"
                );
            }
            let _ = writeln!(
                out,
                "        ether saddr {{ {mac_set} }} fib daddr type local meta l4proto {{ tcp, udp }} th dport {{ {admin_ports} }} drop"
            );
        }
        if store.guest_mode.isolate_lan {
            let _ = writeln!(
                out,
                "        ether saddr {{ {mac_set} }} ip daddr @localv4 meta l4proto {{ tcp, udp }} th dport != {dns_ports_expr} drop"
            );
            if need_localv6 {
                let _ = writeln!(
                    out,
                    "        ether saddr {{ {mac_set} }} ip6 daddr @localv6{fakeip_v6_exempt_clause} meta l4proto {{ tcp, udp }} th dport != {dns_ports_expr} drop"
                );
            }
        }
        if let Some(ref port_list) = guest_allowed_ports {
            let _ = writeln!(
                out,
                "        ether saddr {{ {mac_set} }} ip daddr != @localv4 meta l4proto {{ tcp, udp }} th dport != {{ {port_list} }} drop"
            );
        }
        if store.guest_mode.bandwidth_limit_mbps > 0 {
            let rate_kbytes = (u64::from(store.guest_mode.bandwidth_limit_mbps) * 125).max(1);
            let _ = writeln!(
                out,
                "        ether saddr {{ {mac_set} }} limit rate over {rate_kbytes} kbytes/second drop"
            );
        }
        if include_allow_proxy_return && !store.guest_mode.allow_proxy {
            let _ = writeln!(out, "        ether saddr {{ {mac_set} }} return");
        }
    }
}

#[cfg(feature = "parental")]
pub(crate) fn collect_parental_blocked_macs(store: &RouterStoreData) -> Vec<String> {
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let mut blocked_lladdrs: Vec<String> = Vec::new();
    for prof in store.profiles.iter().filter(|p| p.enabled) {
        let paused = prof.paused_until_unix > now_unix;
        let quota_exhausted =
            prof.daily_quota_minutes > 0 && prof.used_minutes_today >= prof.daily_quota_minutes;
        if paused || quota_exhausted {
            for dev in &prof.device_ips {
                if let Some(lladdr) = crate::store::normalize_lladdr(dev)
                    && !blocked_lladdrs.contains(&lladdr)
                {
                    blocked_lladdrs.push(lladdr);
                }
            }
        }
    }
    blocked_lladdrs
}

#[cfg(not(feature = "parental"))]
pub(crate) fn collect_parental_blocked_macs(_store: &RouterStoreData) -> Vec<String> {
    Vec::new()
}

pub(crate) fn collect_bypass_macs(
    store: &RouterStoreData,
    blocked_lladdrs: &[String],
) -> Vec<String> {
    let mut bypass_lladdrs: Vec<String> = Vec::new();
    for sec in store.sections.iter().filter(|s| {
        s.enabled
            && (matches!(s.action.as_str(), "direct" | "bypass") || s.connection_type == "direct")
    }) {
        for dev in &sec.fully_routed_ips {
            if let Some(lladdr) = crate::store::normalize_lladdr(dev)
                && !blocked_lladdrs.contains(&lladdr)
                && !bypass_lladdrs.contains(&lladdr)
            {
                bypass_lladdrs.push(lladdr);
            }
        }
    }
    bypass_lladdrs
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn is_torrserver_cmdline_bytes(raw: &[u8]) -> bool {
    let argv0_bytes = raw.split(|&b| b == 0).next().unwrap_or(&[]);
    let argv0_raw = String::from_utf8_lossy(argv0_bytes);
    let argv0 = argv0_raw.trim();
    if argv0.is_empty() {
        return false;
    }
    let first_tok = if raw.contains(&0) {
        argv0
    } else {
        argv0.split_whitespace().next().unwrap_or("")
    };
    let base = first_tok
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    base == "torrserver" || base.starts_with("torrserver-")
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn parse_cgroupv2_level_and_path(cgroup_raw: &str) -> Option<(usize, String)> {
    let is_valid_seg = |seg: &str| {
        !seg.is_empty()
            && seg
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'@' | b':' | b'-'))
    };
    for line in cgroup_raw.lines() {
        let Some(rest) = line.trim().strip_prefix("0::") else {
            continue;
        };
        let parts: Vec<&str> = rest
            .trim()
            .trim_start_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        if parts.is_empty() || !parts.iter().all(|s| is_valid_seg(s)) {
            return None;
        }
        if parts.len() == 1
            && (matches!(parts[0], "services" | "system.slice" | "user.slice")
                || !parts[0].to_ascii_lowercase().contains("torrserver"))
        {
            return None;
        }
        let level = parts.len().min(2);
        let path = parts[..level].join("/");
        return Some((level, path));
    }
    None
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn is_dedicated_cgroup_dir(
    cgroup_root: &Path,
    proc_root: &Path,
    matched_rel: &str,
) -> bool {
    let base = cgroup_root.join(matched_rel);
    if !base.join("cgroup.procs").is_file() {
        return false;
    }
    let mut stack = vec![base];
    let mut visited_dirs = 0usize;
    let mut found_pids = 0usize;
    while let Some(dir) = stack.pop() {
        visited_dirs += 1;
        if visited_dirs > 64 {
            return false;
        }
        if let Ok(procs_raw) = std::fs::read_to_string(dir.join("cgroup.procs")) {
            for line in procs_raw.lines() {
                let pid = line.trim();
                if pid.is_empty() {
                    continue;
                }
                if !pid.bytes().all(|b| b.is_ascii_digit()) {
                    return false;
                }
                let Ok(cmdline) = std::fs::read(proc_root.join(pid).join("cmdline")) else {
                    return false;
                };
                if !is_torrserver_cmdline_bytes(&cmdline) {
                    return false;
                }
                found_pids += 1;
            }
        }
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    stack.push(p);
                }
            }
        }
    }
    found_pids > 0
}

#[cfg(target_os = "linux")]
fn discover_torrserver_cgroupv2() -> Option<(usize, String)> {
    let cgroup_root = Path::new("/sys/fs/cgroup");
    let proc_root = Path::new("/proc");
    let entries = std::fs::read_dir(proc_root).ok()?;
    for entry in entries.flatten() {
        let fname = entry.file_name();
        let Some(pid_str) = fname.to_str() else {
            continue;
        };
        if pid_str.is_empty() || !pid_str.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let proc_dir = entry.path();
        let Ok(cmdline) = std::fs::read(proc_dir.join("cmdline")) else {
            continue;
        };
        if !is_torrserver_cmdline_bytes(&cmdline) {
            continue;
        }
        let Ok(cg_raw) = std::fs::read_to_string(proc_dir.join("cgroup")) else {
            continue;
        };
        if let Some((level, rel)) = parse_cgroupv2_level_and_path(&cg_raw)
            && is_dedicated_cgroup_dir(cgroup_root, proc_root, &rel)
        {
            return Some((level, rel));
        }
    }
    None
}

#[cfg(not(target_os = "linux"))]
fn discover_torrserver_cgroupv2() -> Option<(usize, String)> {
    None
}

#[cfg(test)]
fn compile_nftables_ruleset_full(
    store: &RouterStoreData,
    wan6_available: bool,
    extra_local_v6: &[String],
    dnat_redirects: &[FirewallDnatRedirect],
    lan_v4_ips: &[String],
) -> String {
    compile_nftables_ruleset_full_with_opts(
        store,
        wan6_available,
        extra_local_v6,
        dnat_redirects,
        lan_v4_ips,
        &NftCompileOpts::default(),
    )
}

fn compile_nftables_ruleset_full_with_opts(
    store: &RouterStoreData,
    wan6_available: bool,
    extra_local_v6: &[String],
    dnat_redirects: &[FirewallDnatRedirect],
    lan_v4_ips: &[String],
    opts: &NftCompileOpts,
) -> String {
    let ipv6_state = crate::store::resolve_effective_ipv6_state(&store.settings, wan6_available);
    let ipv6_active = ipv6_state.is_active();
    let ipv6_mode_off = crate::store::normalize_ipv6_mode(&store.settings.ipv6_mode) == "off";
    let forward_guard = ipv6_state.is_leak_guard() || ipv6_mode_off;
    let need_localv6 = ipv6_active || forward_guard;
    let lan_ifaces = collect_managed_lan_ifaces(store);

    let fakeip_v4 = if store.settings.fakeip_inet4_range.trim().is_empty() {
        "198.18.0.0/15"
    } else {
        store.settings.fakeip_inet4_range.trim()
    };
    let fakeip_v6 = if store.settings.fakeip_inet6_range.trim().is_empty() {
        crate::store::DEFAULT_FAKEIP_V6
    } else {
        store.settings.fakeip_inet6_range.trim()
    };

    let mut out = String::with_capacity(4096);
    let _ = writeln!(out, "table inet TachyonTable");
    let _ = writeln!(out, "delete table inet TachyonTable");
    let _ = writeln!(out, "table inet TachyonTable {{");

    // Local / RFC1918 / Loopback / Multicast bypass sets
    append_localv4_set(&mut out);

    if need_localv6 {
        let localv6_elems = format_localv6_elements(fakeip_v6, extra_local_v6);
        let _ = writeln!(
            out,
            "    set localv6 {{
        type ipv6_addr
        flags interval
        elements = {{
            {localv6_elems}
        }}
    }}"
        );
    }

    let selective_targets = if selective_tproxy_base_eligible(store) {
        let targets = collect_selective_tproxy_targets_with_ipv6(store, ipv6_active);
        (!targets.has_unresolved_ip_targets).then_some(targets)
    } else {
        None
    };
    if selective_targets.is_none()
        && let Some(reason) = selective_tproxy_fallback_reason(store, ipv6_active)
    {
        let _ = writeln!(
            out,
            "    # selective_tproxy fallback to full mode: {reason}"
        );
    }
    const INLINE_DST_LIMIT: usize = 8;
    if let Some(ref targets) = selective_targets {
        if targets.dst_v4.len() > INLINE_DST_LIMIT {
            let elems = targets.dst_v4.join(", ");
            let _ = writeln!(
                out,
                "    set selective_dst_v4 {{
        type ipv4_addr
        flags interval
        auto-merge
        elements = {{
            {elems}
        }}
    }}"
            );
        }
        if ipv6_active && targets.dst_v6.len() > INLINE_DST_LIMIT {
            let elems = targets.dst_v6.join(", ");
            let _ = writeln!(
                out,
                "    set selective_dst_v6 {{
        type ipv6_addr
        flags interval
        auto-merge
        elements = {{
            {elems}
        }}
    }}"
            );
        }
    }

    let is_tailscale_source = store
        .settings
        .source_network_interfaces
        .iter()
        .any(|i| i.trim() == "tailscale0");
    let allow_tailscale_fakeip = !is_tailscale_source && store.settings.fakeip_enabled;
    let tailscale_bypass_ifaces = collect_tailscale_bypass_ifaces(store);
    let prerouting_bypass_ifaces: Vec<String> = tailscale_bypass_ifaces
        .iter()
        .filter(|i| {
            !((is_tailscale_source || allow_tailscale_fakeip) && i.as_str() == "tailscale0")
        })
        .cloned()
        .collect();
    let proxy_udp_ports = collect_proxy_udp_ports(store);
    let proxy_udp_ports_literal = proxy_udp_ports
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(", ");

    let eff_webrtc = crate::store::effective_webrtc_leak_protect(store);
    let eff_dns_intercept = crate::store::effective_dns_intercept_all(store);
    let fail_closed = direct_fallback_veto(store).is_some();

    let lan_ifaces_literal = format_ifname_set_literal(&lan_ifaces);
    if eff_webrtc {
        let derp_cache = load_tailscale_derp_cache(std::path::Path::new(TAILSCALE_DERP_CACHE_PATH));
        append_webrtc_filter_chain(
            &mut out,
            &tailscale_bypass_ifaces,
            &proxy_udp_ports_literal,
            &store.settings.webrtc_stun_exceptions,
            derp_cache.as_ref(),
            ipv6_active,
        );
    }
    append_dns_redirect_chain(&mut out, store, &tailscale_bypass_ifaces, ipv6_active);
    append_dnat_output_chains(
        &mut out,
        dnat_redirects,
        lan_v4_ips,
        &lan_ifaces_literal,
        store.settings.fakeip_enabled.then_some(fakeip_v4),
    );
    #[cfg(feature = "parental")]
    if guest_mode_has_active_rules(&store.guest_mode) && is_guest_mode_zero_trust(&store.guest_mode)
    {
        append_guest_zero_trust_chain(&mut out, store, need_localv6, ipv6_active, fakeip_v6, true);
    }

    let emit_console_discord_voice_chain = store.settings.game_console_optimizer
        && !store.settings.game_console_ips.is_empty()
        && store_has_enabled_discord_routing(store);
    if emit_console_discord_voice_chain {
        let mut src_v4 = Vec::new();
        let mut src_v6 = Vec::new();
        let mut src_macs = Vec::new();
        for raw_console in &store.settings.game_console_ips {
            let tok = raw_console.trim();
            if let Some((ip_part, prefix_part)) = tok.split_once('/') {
                if let (Ok(_), Ok(p)) = (
                    ip_part.parse::<std::net::Ipv4Addr>(),
                    prefix_part.parse::<u8>(),
                ) && p <= 32
                {
                    src_v4.push(tok.to_string());
                } else if let (Ok(_), Ok(p)) = (
                    ip_part.parse::<std::net::Ipv6Addr>(),
                    prefix_part.parse::<u8>(),
                ) && p <= 128
                {
                    src_v6.push(tok.to_string());
                }
            } else if tok.parse::<std::net::Ipv4Addr>().is_ok() {
                src_v4.push(tok.to_string());
            } else if tok.parse::<std::net::Ipv6Addr>().is_ok() {
                src_v6.push(tok.to_string());
            } else if let Some(lladdr) = crate::store::normalize_lladdr(tok) {
                src_macs.push(lladdr);
            }
        }
        let mut voice_v4: Vec<String> = crate::config_gen::DEFAULT_DISCORD_VOICE_SUBNETS_V4
            .iter()
            .chain(crate::config_gen::DISCORD_DEDICATED_SUBNETS.iter())
            .map(|s| (*s).to_string())
            .collect();
        voice_v4.sort();
        voice_v4.dedup();
        let voice_ports = normalize_nft_port_tokens(
            &crate::config_gen::DISCORD_VOICE_PORT_RANGES
                .iter()
                .map(|p| (*p).to_string())
                .collect::<Vec<_>>(),
        );
        let console_discord_rule = SelectiveScopedRule {
            src_v4,
            src_v6,
            src_macs,
            dst_v4: voice_v4,
            dst_v6: if ipv6_active {
                vec![crate::config_gen::DISCORD_VOICE_SUBNET_V6.to_string()]
            } else {
                Vec::new()
            },
            l4_proto: "udp".to_string(),
            ports: voice_ports,
            ..Default::default()
        };
        let _ = writeln!(out, "    chain console_discord_voice_tproxy {{");
        append_selective_scoped_nft_rules(&mut out, &console_discord_rule, ipv6_active);
        let _ = writeln!(out, "    }}");
    }

    let _ = writeln!(
        out,
        "    chain prerouting {{
        type filter hook prerouting priority -90; policy accept;"
    );

    // Exclude virtual tunnel interfaces (Tailscale & FPTN) from self-interception
    append_ifname_match_return(&mut out, "        ", "iifname", &prerouting_bypass_ifaces);
    // Tailscale traffic not addressed to FakeIP must bypass TProxy unless `tailscale0` is explicitly a source iface
    if allow_tailscale_fakeip {
        let _ = writeln!(
            out,
            "        iifname \"tailscale0\" meta nfproto ipv4 ip daddr != {fakeip_v4} return"
        );
        if ipv6_active {
            let _ = writeln!(
                out,
                "        iifname \"tailscale0\" meta nfproto ipv6 ip6 daddr != {fakeip_v6} return"
            );
        } else {
            let _ = writeln!(
                out,
                "        iifname \"tailscale0\" meta nfproto ipv6 return"
            );
        }
    }

    // Loopback re-entry is only allowed for packets routed back via `mangle_output` (`ROUTER_TPROXY_FWMARK`)
    let _ = writeln!(
        out,
        "        iifname \"lo\" meta mark & {ROUTER_TPROXY_FWMARK} == 0 return"
    );

    // Restrict interception to configured LAN interfaces (`br-lan` by default), optional `tailscale0` FakeIP, plus `lo`
    append_source_iface_guard_with_extra(
        &mut out,
        store,
        if allow_tailscale_fakeip {
            &["tailscale0"]
        } else {
            &[]
        },
    );
    let _ = writeln!(
        out,
        "        iifname {lan_ifaces_literal} ct direction reply counter return comment \"tachyon-inbound-reply\""
    );

    // Bypass packets already marked with `BYPASS_FWMARK`, Tailscale marks, or FPTN tunnel mark
    let _ = writeln!(
        out,
        "        meta mark & {BYPASS_FWMARK} == {BYPASS_FWMARK} return"
    );
    if store.settings.fakeip_enabled {
        let _ = writeln!(
            out,
            "        meta nfproto ipv4 ip daddr != {fakeip_v4} meta mark & {TAILSCALE_TUNNEL_BYPASS_MARK_MASK} != 0 return"
        );
        if ipv6_active {
            let _ = writeln!(
                out,
                "        meta nfproto ipv6 ip6 daddr != {fakeip_v6} meta mark & {TAILSCALE_TUNNEL_BYPASS_MARK_MASK} != 0 return"
            );
        } else {
            let _ = writeln!(
                out,
                "        meta nfproto ipv6 meta mark & {TAILSCALE_TUNNEL_BYPASS_MARK_MASK} != 0 return"
            );
        }
    } else {
        let _ = writeln!(
            out,
            "        meta mark & {TAILSCALE_TUNNEL_BYPASS_MARK_MASK} != 0 return"
        );
    }
    let _ = writeln!(
        out,
        "        meta mark & {TAILSCALE_DAEMON_BYPASS_MARK} != 0 return"
    );
    let _ = writeln!(
        out,
        "        meta mark & 0x00ff0000 == {FPTN_TUNNEL_BYPASS_MARK} return"
    );

    // Globally excluded LAN hosts / subnets / MACs (bypass TProxy & interception entirely)
    append_client_exclusion_returns(&mut out, &store.settings.excluded_ips);

    // Paused / quota-exhausted parental control devices matched by L2 MAC address
    // must be dropped BEFORE guest_guard accept rules can permit traffic.
    let blocked_macs = collect_parental_blocked_macs(store);
    for mac in &blocked_macs {
        let _ = writeln!(out, "        ether saddr {mac} drop");
    }

    // Guest mode LAN isolation, router admin protection, port allowlist & rate shaping (IPv4 + IPv6 + MAC)
    #[cfg(feature = "parental")]
    if guest_mode_has_active_rules(&store.guest_mode) {
        if is_guest_mode_zero_trust(&store.guest_mode) {
            let _ = writeln!(out, "        jump guest_guard");
        } else {
            append_selected_guest_rules(
                &mut out,
                store,
                need_localv6,
                ipv6_active,
                fakeip_v6,
                true,
            );
        }
    }

    // Direct/bypass section `fully_routed_ips` devices specified by MAC bypass TProxy directly
    let bypass_macs = collect_bypass_macs(store, &blocked_macs);
    for mac in &bypass_macs {
        let _ = writeln!(out, "        ether saddr {mac} return");
    }

    // Preserve OpenWrt fw4 port-forwarding / NAT reflection (`priority -100` dstnat).
    let _ = writeln!(
        out,
        "        ct status dnat return comment \"tachyon-dnat-bypass\""
    );

    // Fast-path return for RFC1918/loopback/link-local/multicast/broadcast BEFORE `fib daddr type local`
    // so local LAN/multicast traffic never triggers FIB lookups (preserving 100.64.0.0/10 for Tailscale CGNAT).
    if store.settings.fakeip_enabled {
        let _ = writeln!(
            out,
            "        ip daddr != {fakeip_v4} ip daddr {{ 127.0.0.0/8, 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16, 224.0.0.0/4, 255.255.255.255 }} return comment \"tachyon-lan-bypass\""
        );
    } else {
        let _ = writeln!(
            out,
            "        ip daddr {{ 127.0.0.0/8, 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16, 224.0.0.0/4, 255.255.255.255 }} return comment \"tachyon-lan-bypass\""
        );
    }
    let _ = writeln!(
        out,
        "        fib daddr type local return comment \"tachyon-local-bypass\""
    );

    // Exclude FPTN upstream server IPs so FPTN tunnel packets never self-intercept
    let fptn_ips = crate::config_gen::extract_fptn_server_ips(store);
    let fptn_v4: Vec<String> = fptn_ips
        .iter()
        .filter(|s| s.parse::<std::net::Ipv4Addr>().is_ok())
        .cloned()
        .collect();
    let fptn_v6: Vec<String> = fptn_ips
        .iter()
        .filter(|s| s.parse::<std::net::Ipv6Addr>().is_ok())
        .cloned()
        .collect();
    if !fptn_v4.is_empty() {
        let _ = writeln!(out, "        ip daddr {{ {} }} return", fptn_v4.join(", "));
    }
    if !fptn_v6.is_empty() && ipv6_active {
        let _ = writeln!(out, "        ip6 daddr {{ {} }} return", fptn_v6.join(", "));
    }

    if store.settings.exclude_ntp {
        let _ = writeln!(out, "        udp dport 123 return");
    }

    if store.settings.torrserver_direct_enabled && !store.settings.torrserver_ports.is_empty() {
        let ports: Vec<String> = store
            .settings
            .torrserver_ports
            .iter()
            .map(u16::to_string)
            .collect();
        let _ = writeln!(
            out,
            "        meta l4proto {{ tcp, udp }} th dport {{ {} }} return",
            ports.join(", ")
        );
    }
    append_p2p_port_bypass_returns(&mut out, store, ipv6_active, fakeip_v4, fakeip_v6);

    let (direct_dst_v4, direct_dst_v6) = collect_direct_bypass_dst_cidrs(store, ipv6_active);
    if !direct_dst_v4.is_empty() {
        let fakeip_guard = if store.settings.fakeip_enabled {
            format!("ip daddr != {fakeip_v4} ")
        } else {
            String::new()
        };
        let _ = writeln!(
            out,
            "        {fakeip_guard}ip daddr {{ {} }} return comment \"tachyon-direct-dst-bypass\"",
            direct_dst_v4.join(", ")
        );
    }
    if ipv6_active && !direct_dst_v6.is_empty() {
        let fakeip_guard = if store.settings.fakeip_enabled {
            format!("ip6 daddr != {fakeip_v6} ")
        } else {
            String::new()
        };
        let _ = writeln!(
            out,
            "        {fakeip_guard}ip6 daddr {{ {} }} return comment \"tachyon-direct-dst-bypass-v6\"",
            direct_dst_v6.join(", ")
        );
    }

    if emit_console_discord_voice_chain {
        let _ = writeln!(out, "        jump console_discord_voice_tproxy");
    }

    append_game_console_udp_returns(&mut out, store, ipv6_active, fakeip_v4, fakeip_v6);

    if eff_webrtc {
        let _ = writeln!(out, "        jump webrtc_filter");
    }

    append_corporate_vpn_returns(&mut out, store, ipv6_active);

    if effective_disable_quic_global(store) {
        let _ = writeln!(out, "        udp dport 443 reject");
    }

    if eff_dns_intercept {
        let _ = writeln!(
            out,
            "        meta l4proto {{ tcp, udp }} th dport 853 reject with icmpx type port-unreachable comment \"tachyon-dns-intercept\""
        );
    }

    if store.settings.block_doh || eff_dns_intercept {
        append_doh_reject_rules(&mut out, ipv6_active);
    }

    if fail_closed
        && crate::config_gen::effective_routing_strategy(store).eq_ignore_ascii_case("full_tunnel")
    {
        let _ = writeln!(
            out,
            "        iifname {lan_ifaces_literal} ip daddr != @localv4 meta mark 0 meta l4proto != {{ tcp, udp }} ct state new counter drop comment \"tachyon-fail-closed-full-tunnel\""
        );
        if ipv6_active {
            let _ = writeln!(
                out,
                "        iifname {lan_ifaces_literal} ip6 daddr != @localv6 meta mark 0 meta l4proto != {{ tcp, udp }} ct state new counter drop comment \"tachyon-fail-closed-full-tunnel\""
            );
        }
    }

    let intercept_embedded_ts =
        embedded_tailscale_enabled(store) && !native_tailscale_enabled(store);
    if intercept_embedded_ts {
        let _ = writeln!(
            out,
            "        ip daddr 100.64.0.0/10 meta l4proto {{ tcp, udp }} tproxy ip to 127.0.0.1:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept"
        );
        if ipv6_active && !TPROXY6_LISTEN_ADDR.trim().is_empty() {
            let _ = writeln!(
                out,
                "        ip6 daddr fd7a:115c:a1e0::/48 meta l4proto {{ tcp, udp }} tproxy ip6 to [{TPROXY6_LISTEN_ADDR}]:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept"
            );
        }
    }

    if store.settings.fakeip_enabled {
        let _ = writeln!(
            out,
            "        ip daddr != {fakeip_v4} ip daddr @localv4 return"
        );
    } else {
        let _ = writeln!(out, "        ip daddr @localv4 return");
    }

    if ipv6_active {
        if store.settings.fakeip_enabled && !TPROXY6_LISTEN_ADDR.trim().is_empty() {
            let _ = writeln!(
                out,
                "        ip6 daddr {fakeip_v6} meta l4proto {{ tcp, udp }} tproxy ip6 to [{TPROXY6_LISTEN_ADDR}]:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept"
            );
        }
        let _ = writeln!(out, "        meta l4proto icmpv6 return");
        let _ = writeln!(
            out,
            "        ip6 daddr @localv6 ip6 daddr != {fakeip_v6} return"
        );
    } else if forward_guard {
        let _ = writeln!(
            out,
            "        icmpv6 type {{ destination-unreachable, packet-too-big, time-exceeded, parameter-problem }} return"
        );
        let _ = writeln!(out, "        ip6 daddr @localv6 return");
        let _ = writeln!(
            out,
            "        meta nfproto ipv6 meta l4proto {{ tcp, udp }} th dport {{ 53, 853 }} reject with icmpx type admin-prohibited"
        );
        let _ = writeln!(
            out,
            "        ip6 daddr {{ 2606:4700:4700::1111, 2606:4700:4700::1001, 2001:4860:4860::8888, 2001:4860:4860::8844, 2620:fe::fe, 2620:fe::9 }} tcp dport {{ 443, 853 }} reject with icmpx type admin-prohibited"
        );
        let _ = writeln!(
            out,
            "        meta nfproto ipv6 reject with icmpx type admin-prohibited"
        );
    } else {
        let _ = writeln!(out, "        meta nfproto ipv6 return");
    }

    if store.settings.fakeip_enabled {
        let _ = writeln!(
            out,
            "        ip daddr {fakeip_v4} meta l4proto {{ tcp, udp }} tproxy ip to 127.0.0.1:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept"
        );
    }

    // Never hijack already-established direct UDP/TCP flows or mid-stream non-SYN TCP
    // packets on service start: direct flows stay on their native kernel NAT port and
    // avoid TCP RST from the `:1602` listener, while FakeIP & embedded Tailscale above
    // always reach TProxy even across core restarts.
    let _ = writeln!(
        out,
        "        ct state established,related ct mark & {CT_TPROXY_MARK} == 0 return"
    );
    let _ = writeln!(
        out,
        "        meta l4proto tcp tcp flags & (syn | ack | fin | rst) != syn ct mark & {CT_TPROXY_MARK} == 0 return"
    );

    if let Some(ref targets) = selective_targets {
        if !targets.dst_v4.is_empty() {
            if targets.dst_v4.len() > INLINE_DST_LIMIT {
                let _ = writeln!(
                    out,
                    "        ip daddr @selective_dst_v4 meta l4proto {{ tcp, udp }} tproxy ip to 127.0.0.1:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept"
                );
            } else {
                let _ = writeln!(
                    out,
                    "        ip daddr {{ {} }} meta l4proto {{ tcp, udp }} tproxy ip to 127.0.0.1:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept",
                    targets.dst_v4.join(", ")
                );
            }
        }
        if !targets.src_v4.is_empty() {
            let _ = writeln!(
                out,
                "        ip saddr {{ {} }} meta l4proto {{ tcp, udp }} tproxy ip to 127.0.0.1:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept",
                targets.src_v4.join(", ")
            );
        }
        for mac in &targets.src_macs {
            let _ = writeln!(
                out,
                "        meta nfproto ipv4 ether saddr {mac} meta l4proto {{ tcp, udp }} tproxy ip to 127.0.0.1:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept"
            );
        }
        if ipv6_active && !TPROXY6_LISTEN_ADDR.trim().is_empty() {
            if !targets.dst_v6.is_empty() {
                if targets.dst_v6.len() > INLINE_DST_LIMIT {
                    let _ = writeln!(
                        out,
                        "        ip6 daddr @selective_dst_v6 meta l4proto {{ tcp, udp }} tproxy ip6 to [{TPROXY6_LISTEN_ADDR}]:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept"
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "        ip6 daddr {{ {} }} meta l4proto {{ tcp, udp }} tproxy ip6 to [{TPROXY6_LISTEN_ADDR}]:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept",
                        targets.dst_v6.join(", ")
                    );
                }
            }
            if !targets.src_v6.is_empty() {
                let _ = writeln!(
                    out,
                    "        ip6 saddr {{ {} }} meta l4proto {{ tcp, udp }} tproxy ip6 to [{TPROXY6_LISTEN_ADDR}]:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept",
                    targets.src_v6.join(", ")
                );
            }
            for mac in &targets.src_macs {
                let _ = writeln!(
                    out,
                    "        meta nfproto ipv6 ether saddr {mac} meta l4proto {{ tcp, udp }} tproxy ip6 to [{TPROXY6_LISTEN_ADDR}]:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept"
                );
            }
        }
        for scoped in &targets.scoped_rules {
            append_selective_scoped_nft_rules(&mut out, scoped, ipv6_active);
        }
        let _ = writeln!(
            out,
            "        iifname \"lo\" meta mark & {ROUTER_TPROXY_FWMARK} == {ROUTER_TPROXY_FWMARK} meta l4proto {{ tcp, udp }} tproxy ip to 127.0.0.1:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept comment \"tachyon-selective-router-tproxy\""
        );
        if ipv6_active && !TPROXY6_LISTEN_ADDR.trim().is_empty() {
            let _ = writeln!(
                out,
                "        iifname \"lo\" meta mark & {ROUTER_TPROXY_FWMARK} == {ROUTER_TPROXY_FWMARK} meta l4proto {{ tcp, udp }} tproxy ip6 to [{TPROXY6_LISTEN_ADDR}]:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept comment \"tachyon-selective-router-tproxy-v6\""
            );
        }
    } else {
        let _ = writeln!(
            out,
            "        meta l4proto {{ tcp, udp }} tproxy ip to 127.0.0.1:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept"
        );
        if ipv6_active && !TPROXY6_LISTEN_ADDR.trim().is_empty() {
            let _ = writeln!(
                out,
                "        meta l4proto {{ tcp, udp }} tproxy ip6 to [{TPROXY6_LISTEN_ADDR}]:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept"
            );
        }
    }

    let _ = writeln!(out, "    }}");

    append_router_mangle_output_chain(
        &mut out,
        RouterMangleOutputCtx {
            store,
            tailscale_bypass_ifaces: &tailscale_bypass_ifaces,
            fptn_v4: &fptn_v4,
            fptn_v6: &fptn_v6,
            opts,
            eff_webrtc,
            proxy_udp_ports_literal: &proxy_udp_ports_literal,
            eff_dns_intercept,
            intercept_embedded_ts,
            fakeip_v4,
            fakeip_v6,
            ipv6_active,
            forward_guard,
            selective_targets: selective_targets.as_ref(),
            inline_dst_limit: INLINE_DST_LIMIT,
        },
    );

    if eff_webrtc {
        let _ = writeln!(
            out,
            "    chain webrtc_forward {{
        type filter hook forward priority filter; policy accept;"
        );
        append_ifname_match_return(&mut out, "        ", "oifname", &tailscale_bypass_ifaces);
        let _ = writeln!(
            out,
            "        jump webrtc_filter
    }}"
        );
    }
    if fail_closed {
        let _ = writeln!(
            out,
            "    chain fail_closed_forward {{
        type filter hook forward priority -200; policy accept;
        iifname {lan_ifaces_literal} meta mark & {TPROXY_FWMARK} == {TPROXY_FWMARK} counter drop comment \"tachyon-fail-closed-forward\"
    }}"
        );
    }
    #[cfg(feature = "parental")]
    #[cfg(feature = "parental")]
    append_guest_download_postrouting_chain(&mut out, store, &lan_ifaces_literal, ipv6_active);
    append_lan_ipv6_isolation_chains(&mut out, &lan_ifaces, ipv6_active, forward_guard);
    append_mss_clamp_chain(&mut out);

    let _ = writeln!(out, "}}");
    out
}

#[cfg(feature = "parental")]
fn append_guest_download_postrouting_chain(
    out: &mut String,
    store: &RouterStoreData,
    lan_ifaces_literal: &str,
    ipv6_active: bool,
) {
    if !store.guest_mode.enabled || store.guest_mode.bandwidth_limit_mbps == 0 {
        return;
    }
    let (guests_v4, guests_v6, _) = parse_guest_device_buckets(&store.guest_mode.guest_devices);
    let zero_trust = is_guest_mode_zero_trust(&store.guest_mode);
    if !zero_trust && guests_v4.is_empty() && (!ipv6_active || guests_v6.is_empty()) {
        return;
    }
    let rate_kbytes = (u64::from(store.guest_mode.bandwidth_limit_mbps) * 125).max(1);
    let _ = writeln!(
        out,
        "    chain guest_download {{\n        type filter hook postrouting priority filter; policy accept;\n        oifname != {lan_ifaces_literal} return"
    );
    if zero_trust {
        let (trusted_v4, trusted_v6, _) =
            parse_guest_device_buckets(&store.guest_mode.trusted_devices);
        if trusted_v4.is_empty() {
            let _ = writeln!(
                out,
                "        meta nfproto ipv4 limit rate over {rate_kbytes} kbytes/second drop"
            );
        } else {
            let t4 = trusted_v4.join(", ");
            let _ = writeln!(
                out,
                "        ip daddr != {{ {t4} }} limit rate over {rate_kbytes} kbytes/second drop"
            );
        }
        if ipv6_active {
            if trusted_v6.is_empty() {
                let _ = writeln!(
                    out,
                    "        meta nfproto ipv6 limit rate over {rate_kbytes} kbytes/second drop"
                );
            } else {
                let t6 = trusted_v6.join(", ");
                let _ = writeln!(
                    out,
                    "        ip6 daddr != {{ {t6} }} limit rate over {rate_kbytes} kbytes/second drop"
                );
            }
        }
    } else {
        if !guests_v4.is_empty() {
            let guest_set = guests_v4.join(", ");
            let _ = writeln!(
                out,
                "        ip daddr {{ {guest_set} }} limit rate over {rate_kbytes} kbytes/second drop"
            );
        }
        if ipv6_active && !guests_v6.is_empty() {
            let guest6_set = guests_v6.join(", ");
            let _ = writeln!(
                out,
                "        ip6 daddr {{ {guest6_set} }} limit rate over {rate_kbytes} kbytes/second drop"
            );
        }
    }
    let _ = writeln!(out, "    }}");
}

#[cfg(test)]
mod p5_bug011_nft_tests {
    use super::*;
    use crate::store::RoutingSection;

    #[test]
    fn test_bug011_selective_tproxy_router_traffic_avoids_blackhole() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.proxy_mode = "tproxy".into();
        store.settings.route_router_traffic = true;
        store.settings.selective_tproxy = true;
        store.settings.fakeip_enabled = true;
        store.sections.push(RoutingSection {
            id: "sec_sel".into(),
            enabled: true,
            action: "connection".into(),
            connection_type: "proxy".into(),
            user_subnets: vec!["198.51.100.10/32".into()],
            ..Default::default()
        });

        let nft = compile_nftables_ruleset(&store);
        assert!(nft.contains("tachyon-selective-router-tproxy"));
        assert!(!nft.contains("tachyon-selective-router-bypass"));
        assert!(!nft.contains(&format!("meta mark xor {ROUTER_TPROXY_FWMARK}")));
        let mangle = nft
            .split("chain mangle_output")
            .nth(1)
            .expect("mangle_output");
        assert!(mangle.contains("198.51.100.10/32"));
        assert!(
            !mangle.contains("\n        meta l4proto { tcp, udp } meta mark set 0x10000000"),
            "selective_tproxy without catch-all scoped rules must not blindly mark all router traffic"
        );

        let mut store_v6 = store.clone();
        store_v6.settings.ipv6_mode = "tunnel_over_v4".into();
        let nft_v6 = compile_nftables_ruleset_with_wan6(&store_v6, false, &[]);
        assert!(nft_v6.contains("tachyon-selective-router-tproxy"));
        assert!(nft_v6.contains("tachyon-selective-router-tproxy-v6"));

        // Even with route_router_traffic = false, prerouting must still accept loopback packets
        // already marked with ROUTER_TPROXY_FWMARK (e.g. FakeIP or local router policy hooks).
        let mut store_router_off = store.clone();
        store_router_off.settings.route_router_traffic = false;
        let nft_off = compile_nftables_ruleset(&store_router_off);
        assert!(
            nft_off.contains("tachyon-selective-router-tproxy"),
            "prerouting must deliver lo packets with ROUTER_TPROXY_FWMARK even when route_router_traffic=false (issue #765)"
        );
    }

    #[test]
    fn test_dnsmasq_init_timeout_budget() {
        assert!(dnsmasq_init_timeout("restart") >= Duration::from_secs(20));
        assert!(dnsmasq_init_timeout("start") >= Duration::from_secs(20));
        assert!(dnsmasq_init_timeout("reload") >= Duration::from_secs(8));
    }
}

struct RouterMangleOutputCtx<'a> {
    store: &'a RouterStoreData,
    tailscale_bypass_ifaces: &'a [String],
    fptn_v4: &'a [String],
    fptn_v6: &'a [String],
    opts: &'a NftCompileOpts,
    eff_webrtc: bool,
    proxy_udp_ports_literal: &'a str,
    eff_dns_intercept: bool,
    intercept_embedded_ts: bool,
    fakeip_v4: &'a str,
    fakeip_v6: &'a str,
    ipv6_active: bool,
    forward_guard: bool,
    selective_targets: Option<&'a SelectiveTproxyTargets>,
    inline_dst_limit: usize,
}

fn append_router_mangle_output_chain(out: &mut String, ctx: RouterMangleOutputCtx<'_>) {
    let store = ctx.store;
    // Router-originated traffic (`OUTPUT` hook): prevent loops via `BYPASS_FWMARK`,
    // always intercept router FakeIP connections so local checks/tools work, and optionally
    // intercept all non-local router traffic when `route_router_traffic` is enabled.
    let _ = writeln!(
        out,
        "    chain mangle_output {{
        type route hook output priority mangle; policy accept;"
    );
    append_ifname_match_return(out, "        ", "oifname", ctx.tailscale_bypass_ifaces);
    let _ = writeln!(
        out,
        "        meta skgid {DIRECT_PROBE_SKGID} return
        meta mark & {BYPASS_FWMARK} == {BYPASS_FWMARK} return
        meta mark & 0x30000000 != 0 return
        meta mark & {TAILSCALE_TUNNEL_BYPASS_MARK_MASK} != 0 return
        meta mark & {TAILSCALE_DAEMON_BYPASS_MARK} != 0 return
        meta mark & 0x00ff0000 == {FPTN_TUNNEL_BYPASS_MARK} return
        meta mark != 0x00000000 return comment \"tachyon-preserve-foreign-fwmark\""
    );
    if !ctx.fptn_v4.is_empty() {
        let _ = writeln!(
            out,
            "        ip daddr {{ {} }} return",
            ctx.fptn_v4.join(", ")
        );
    }
    if !ctx.fptn_v6.is_empty() && ctx.ipv6_active {
        let _ = writeln!(
            out,
            "        ip6 daddr {{ {} }} return",
            ctx.fptn_v6.join(", ")
        );
    }
    if store.settings.exclude_ntp {
        let _ = writeln!(out, "        udp dport 123 return");
    }
    if store.settings.torrserver_direct_enabled && !store.settings.torrserver_ports.is_empty() {
        let ports: Vec<String> = store
            .settings
            .torrserver_ports
            .iter()
            .map(u16::to_string)
            .collect();
        let _ = writeln!(
            out,
            "        meta l4proto {{ tcp, udp }} th dport {{ {} }} return",
            ports.join(", ")
        );
    }
    append_p2p_port_bypass_returns(out, store, ctx.ipv6_active, ctx.fakeip_v4, ctx.fakeip_v6);
    if store.settings.torrserver_direct_enabled
        && let Some((level, ref cgroup_rel)) = ctx.opts.torrserver_cgroup
    {
        if store.settings.fakeip_enabled {
            let _ = writeln!(
                out,
                "        ip daddr != {} socket cgroupv2 level {level} \"{cgroup_rel}\" meta mark set {BYPASS_FWMARK} counter return comment \"tachyon-torrserver-direct\"",
                ctx.fakeip_v4
            );
            if ctx.ipv6_active {
                let _ = writeln!(
                    out,
                    "        ip6 daddr != {} socket cgroupv2 level {level} \"{cgroup_rel}\" meta mark set {BYPASS_FWMARK} counter return comment \"tachyon-torrserver-direct-v6\"",
                    ctx.fakeip_v6
                );
            }
        } else {
            let _ = writeln!(
                out,
                "        socket cgroupv2 level {level} \"{cgroup_rel}\" meta mark set {BYPASS_FWMARK} counter return comment \"tachyon-torrserver-direct\""
            );
        }
    }
    let _ = writeln!(out, "        ct direction reply return");
    let _ = writeln!(out, "        ct status dnat return");
    let _ = writeln!(out, "        fib daddr type local return");
    if ctx.eff_webrtc {
        if !ctx.proxy_udp_ports_literal.is_empty() {
            let _ = writeln!(
                out,
                "        udp dport {{ {} }} return",
                ctx.proxy_udp_ports_literal
            );
            let _ = writeln!(
                out,
                "        udp sport {{ {} }} return",
                ctx.proxy_udp_ports_literal
            );
        }
        let _ = writeln!(out, "        udp dport {{ 3478, 5349, 19302 }} reject");
    }
    append_corporate_vpn_returns(out, store, ctx.ipv6_active);
    if effective_disable_quic_global(store) {
        let _ = writeln!(out, "        udp dport 443 reject");
    }
    if ctx.eff_dns_intercept {
        let _ = writeln!(
            out,
            "        meta l4proto {{ tcp, udp }} th dport 853 reject with icmpx type port-unreachable comment \"tachyon-dns-intercept\""
        );
    }
    if store.settings.block_doh || ctx.eff_dns_intercept {
        append_doh_reject_rules(out, ctx.ipv6_active);
    }
    if ctx.intercept_embedded_ts {
        let _ = writeln!(
            out,
            "        ip daddr 100.64.0.0/10 meta l4proto {{ tcp, udp }} meta mark set {ROUTER_TPROXY_FWMARK} counter accept"
        );
        if ctx.ipv6_active {
            let _ = writeln!(
                out,
                "        ip6 daddr fd7a:115c:a1e0::/48 meta l4proto {{ tcp, udp }} meta mark set {ROUTER_TPROXY_FWMARK} counter accept"
            );
        }
    }
    if store.settings.fakeip_enabled {
        let _ = writeln!(
            out,
            "        ip daddr {} meta l4proto {{ tcp, udp }} meta mark set {ROUTER_TPROXY_FWMARK} counter accept",
            ctx.fakeip_v4
        );
        if ctx.ipv6_active {
            let _ = writeln!(
                out,
                "        ip6 daddr {} meta l4proto {{ tcp, udp }} meta mark set {ROUTER_TPROXY_FWMARK} counter accept",
                ctx.fakeip_v6
            );
        }
    }
    let _ = writeln!(out, "        oifname \"lo\" return");
    let _ = writeln!(out, "        ip daddr @localv4 return");
    if ctx.ipv6_active {
        let _ = writeln!(out, "        ip6 daddr @localv6 return");
    } else if ctx.forward_guard {
        let _ = writeln!(
            out,
            "        icmpv6 type {{ destination-unreachable, packet-too-big, time-exceeded, parameter-problem }} return"
        );
        let _ = writeln!(out, "        ip6 daddr @localv6 return");
        let _ = writeln!(
            out,
            "        meta nfproto ipv6 reject with icmpx type admin-prohibited"
        );
    }
    let (direct_dst_v4, direct_dst_v6) = collect_direct_bypass_dst_cidrs(store, ctx.ipv6_active);
    if !direct_dst_v4.is_empty() {
        let fakeip_guard = if store.settings.fakeip_enabled {
            format!("ip daddr != {} ", ctx.fakeip_v4)
        } else {
            String::new()
        };
        let _ = writeln!(
            out,
            "        {fakeip_guard}ip daddr {{ {} }} return comment \"tachyon-direct-dst-bypass\"",
            direct_dst_v4.join(", ")
        );
    }
    if ctx.ipv6_active && !direct_dst_v6.is_empty() {
        let fakeip_guard = if store.settings.fakeip_enabled {
            format!("ip6 daddr != {} ", ctx.fakeip_v6)
        } else {
            String::new()
        };
        let _ = writeln!(
            out,
            "        {fakeip_guard}ip6 daddr {{ {} }} return comment \"tachyon-direct-dst-bypass-v6\"",
            direct_dst_v6.join(", ")
        );
    }
    if store.settings.route_router_traffic {
        let _ = writeln!(
            out,
            "        ct state established,related ct mark & {CT_TPROXY_MARK} == 0 return"
        );
        let _ = writeln!(
            out,
            "        meta l4proto tcp tcp flags & (syn | ack | fin | rst) != syn ct mark & {CT_TPROXY_MARK} == 0 return"
        );
        if let Some(targets) = ctx.selective_targets {
            if !targets.dst_v4.is_empty() {
                if targets.dst_v4.len() > ctx.inline_dst_limit {
                    let _ = writeln!(
                        out,
                        "        ip daddr @selective_dst_v4 meta l4proto {{ tcp, udp }} meta mark set {ROUTER_TPROXY_FWMARK} counter accept"
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "        ip daddr {{ {} }} meta l4proto {{ tcp, udp }} meta mark set {ROUTER_TPROXY_FWMARK} counter accept",
                        targets.dst_v4.join(", ")
                    );
                }
            }
            if ctx.ipv6_active && !targets.dst_v6.is_empty() {
                if targets.dst_v6.len() > ctx.inline_dst_limit {
                    let _ = writeln!(
                        out,
                        "        ip6 daddr @selective_dst_v6 meta l4proto {{ tcp, udp }} meta mark set {ROUTER_TPROXY_FWMARK} counter accept"
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "        ip6 daddr {{ {} }} meta l4proto {{ tcp, udp }} meta mark set {ROUTER_TPROXY_FWMARK} counter accept",
                        targets.dst_v6.join(", ")
                    );
                }
            }
            if !targets.scoped_rules.is_empty() {
                let _ = writeln!(
                    out,
                    "        meta l4proto {{ tcp, udp }} meta mark set {ROUTER_TPROXY_FWMARK} counter accept"
                );
            }
        } else {
            let _ = writeln!(
                out,
                "        meta l4proto {{ tcp, udp }} meta mark set {ROUTER_TPROXY_FWMARK} counter accept"
            );
        }
    }
    let _ = writeln!(out, "    }}");
}

pub fn compile_tun_guard_ruleset_with_wan6(
    store: &RouterStoreData,
    wan6_available: bool,
    extra_local_v6: &[String],
) -> Option<String> {
    let (dnat_redirects, lan_v4_ips) = read_runtime_dnat_context();
    let opts = NftCompileOpts {
        torrserver_cgroup: if store.settings.proxy_mode == "ebpf"
            && store.settings.torrserver_direct_enabled
        {
            discover_torrserver_cgroupv2()
        } else {
            None
        },
    };
    compile_tun_guard_ruleset_full_with_opts(
        store,
        wan6_available,
        extra_local_v6,
        &dnat_redirects,
        &lan_v4_ips,
        &opts,
    )
}

#[cfg(test)]
fn compile_tun_guard_ruleset_full(
    store: &RouterStoreData,
    wan6_available: bool,
    extra_local_v6: &[String],
    dnat_redirects: &[FirewallDnatRedirect],
    lan_v4_ips: &[String],
) -> Option<String> {
    compile_tun_guard_ruleset_full_with_opts(
        store,
        wan6_available,
        extra_local_v6,
        dnat_redirects,
        lan_v4_ips,
        &NftCompileOpts::default(),
    )
}

fn compile_tun_guard_ruleset_full_with_opts(
    store: &RouterStoreData,
    wan6_available: bool,
    extra_local_v6: &[String],
    dnat_redirects: &[FirewallDnatRedirect],
    lan_v4_ips: &[String],
    opts: &NftCompileOpts,
) -> Option<String> {
    let is_ebpf = store.settings.proxy_mode == "ebpf";
    let is_tun = store.settings.proxy_mode == "tun";
    let ipv6_state = crate::store::resolve_effective_ipv6_state(&store.settings, wan6_available);
    let ipv6_active = ipv6_state.is_active();
    let ipv6_mode_off = crate::store::normalize_ipv6_mode(&store.settings.ipv6_mode) == "off";
    let forward_guard = ipv6_state.is_leak_guard() || ipv6_mode_off;
    let eff_webrtc = crate::store::effective_webrtc_leak_protect(store);
    let eff_dns_intercept = crate::store::effective_dns_intercept_all(store);
    let has_source_dns = has_source_aware_dns(store, ipv6_active);
    let has_excluded_dns = crate::config_gen::has_excluded_dns_bypass(store);
    let fail_closed = is_tun && direct_fallback_veto(store).is_some();
    #[cfg(feature = "parental")]
    let guest_active = guest_mode_has_active_rules(&store.guest_mode);
    #[cfg(not(feature = "parental"))]
    let guest_active = false;
    let blocked_macs = collect_parental_blocked_macs(store);
    let bypass_macs = collect_bypass_macs(store, &blocked_macs);
    if !is_ebpf
        && !is_tun
        && !eff_webrtc
        && !eff_dns_intercept
        && !has_source_dns
        && !has_excluded_dns
        && !store.settings.block_doh
        && !fail_closed
        && ipv6_active
        && !forward_guard
        && dnat_redirects.is_empty()
        && !guest_active
        && blocked_macs.is_empty()
    {
        return None;
    }
    let lan_ifaces = collect_managed_lan_ifaces(store);
    let lan_ifaces_literal = format_ifname_set_literal(&lan_ifaces);
    let fakeip_v4 = if store.settings.fakeip_inet4_range.trim().is_empty() {
        "198.18.0.0/15"
    } else {
        store.settings.fakeip_inet4_range.trim()
    };
    let fakeip_v6 = if store.settings.fakeip_inet6_range.trim().is_empty() {
        crate::store::DEFAULT_FAKEIP_V6
    } else {
        store.settings.fakeip_inet6_range.trim()
    };
    let tailscale_bypass_ifaces = collect_tailscale_bypass_ifaces(store);
    let mut bypass_ifaces = tailscale_bypass_ifaces.clone();
    let tun_if =
        sanitize_iface_name(&store.settings.tun_interface).unwrap_or_else(|| "tun0".to_string());
    if !bypass_ifaces.iter().any(|i| i == &tun_if) {
        bypass_ifaces.push(tun_if.clone());
    }
    let proxy_udp_ports = collect_proxy_udp_ports(store);
    let proxy_udp_ports_literal = proxy_udp_ports
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(", ");

    let mut out = String::with_capacity(2048);
    let _ = writeln!(out, "table inet TachyonTable");
    let _ = writeln!(out, "delete table inet TachyonTable");
    let _ = writeln!(out, "table inet TachyonTable {{");
    let need_localv4_for_dnat = !dnat_redirects.is_empty()
        && lan_v4_ips.is_empty()
        && dnat_redirects.iter().any(|r| r.src_dip.is_none());
    if is_ebpf || guest_active || need_localv4_for_dnat || fail_closed {
        append_localv4_set(&mut out);
    }
    let need_localv6 = ipv6_active || forward_guard;
    if forward_guard || ((is_ebpf || guest_active || fail_closed) && need_localv6) {
        let localv6_elems = format_localv6_elements(fakeip_v6, extra_local_v6);
        let _ = writeln!(
            out,
            "    set localv6 {{
        type ipv6_addr
        flags interval
        elements = {{
            {localv6_elems}
        }}
    }}"
        );
    }
    const INLINE_DST_LIMIT: usize = 8;
    let ebpf_selective_targets = if is_ebpf && selective_tproxy_base_eligible(store) {
        let targets = collect_selective_tproxy_targets_with_ipv6(store, ipv6_active);
        (!targets.has_unresolved_ip_targets).then_some(targets)
    } else {
        None
    };
    if is_ebpf
        && store.settings.route_router_traffic
        && let Some(ref targets) = ebpf_selective_targets
    {
        if targets.dst_v4.len() > INLINE_DST_LIMIT {
            let elems = targets.dst_v4.join(", ");
            let _ = writeln!(
                out,
                "    set selective_dst_v4 {{
        type ipv4_addr
        flags interval
        auto-merge
        elements = {{
            {elems}
        }}
    }}"
            );
        }
        if ipv6_active && targets.dst_v6.len() > INLINE_DST_LIMIT {
            let elems = targets.dst_v6.join(", ");
            let _ = writeln!(
                out,
                "    set selective_dst_v6 {{
        type ipv6_addr
        flags interval
        auto-merge
        elements = {{
            {elems}
        }}
    }}"
            );
        }
    }
    #[cfg(feature = "parental")]
    if guest_active {
        let zero_trust = is_guest_mode_zero_trust(&store.guest_mode);
        if zero_trust {
            append_guest_zero_trust_chain(
                &mut out,
                store,
                need_localv6,
                ipv6_active,
                fakeip_v6,
                false,
            );
        }
        let _ = writeln!(
            out,
            "    chain guest_guard_prerouting {{
        type filter hook prerouting priority -90; policy accept;"
        );
        append_ifname_match_return(&mut out, "        ", "iifname", &bypass_ifaces);
        let _ = writeln!(out, "        iifname \"lo\" return");
        append_source_iface_guard(&mut out, store);
        let _ = writeln!(
            out,
            "        iifname {lan_ifaces_literal} ct direction reply return"
        );
        append_client_exclusion_returns(&mut out, &store.settings.excluded_ips);
        if zero_trust {
            let _ = writeln!(out, "        jump guest_guard");
        } else {
            append_selected_guest_rules(
                &mut out,
                store,
                need_localv6,
                ipv6_active,
                fakeip_v6,
                false,
            );
        }
        let _ = writeln!(out, "    }}");
    }
    if eff_webrtc {
        let derp_cache = load_tailscale_derp_cache(std::path::Path::new(TAILSCALE_DERP_CACHE_PATH));
        append_webrtc_filter_chain(
            &mut out,
            &bypass_ifaces,
            &proxy_udp_ports_literal,
            &store.settings.webrtc_stun_exceptions,
            derp_cache.as_ref(),
            ipv6_active,
        );
        let _ = writeln!(
            out,
            "    chain webrtc_forward {{
        type filter hook forward priority filter; policy accept;"
        );
        append_ifname_match_return(&mut out, "        ", "oifname", &bypass_ifaces);
        let (direct_dst_v4, direct_dst_v6) = collect_direct_bypass_dst_cidrs(store, ipv6_active);
        if !direct_dst_v4.is_empty() {
            let fakeip_guard = if store.settings.fakeip_enabled {
                format!("ip daddr != {fakeip_v4} ")
            } else {
                String::new()
            };
            let _ = writeln!(
                out,
                "        {fakeip_guard}ip daddr {{ {} }} return comment \"tachyon-direct-dst-bypass\"",
                direct_dst_v4.join(", ")
            );
        }
        if ipv6_active && !direct_dst_v6.is_empty() {
            let fakeip_guard = if store.settings.fakeip_enabled {
                format!("ip6 daddr != {fakeip_v6} ")
            } else {
                String::new()
            };
            let _ = writeln!(
                out,
                "        {fakeip_guard}ip6 daddr {{ {} }} return comment \"tachyon-direct-dst-bypass-v6\"",
                direct_dst_v6.join(", ")
            );
        }

        append_game_console_udp_returns(&mut out, store, ipv6_active, fakeip_v4, fakeip_v6);
        let _ = writeln!(
            out,
            "        jump webrtc_filter
    }}"
        );
    }
    append_dns_redirect_chain(&mut out, store, &bypass_ifaces, ipv6_active);
    append_dnat_output_chains(
        &mut out,
        dnat_redirects,
        lan_v4_ips,
        &lan_ifaces_literal,
        store.settings.fakeip_enabled.then_some(fakeip_v4),
    );
    if eff_dns_intercept || store.settings.block_doh {
        let ebpf_clear_mark = if store.settings.proxy_mode == "ebpf" {
            "meta mark set meta mark & 0xdfffffff "
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "    chain dns_guard_prerouting {{
        type filter hook prerouting priority mangle; policy accept;"
        );
        append_ifname_match_return(&mut out, "        ", "iifname", &bypass_ifaces);
        let _ = writeln!(out, "        iifname \"lo\" return");
        append_source_iface_guard(&mut out, store);
        append_client_exclusion_returns(&mut out, &store.settings.excluded_ips);
        if eff_dns_intercept {
            let _ = writeln!(
                out,
                "        meta l4proto {{ tcp, udp }} th dport 853 {ebpf_clear_mark}reject with icmpx type port-unreachable comment \"tachyon-dns-intercept\""
            );
        }
        if store.settings.proxy_mode == "ebpf" {
            append_doh_reject_rules_with_prefix(
                &mut out,
                ipv6_active,
                "meta mark set meta mark & 0xdfffffff ",
            );
        } else {
            append_doh_reject_rules(&mut out, ipv6_active);
        }
        let _ = writeln!(out, "    }}");
    }
    if !blocked_macs.is_empty() {
        let _ = writeln!(
            out,
            "    chain parental_mac_guard {{
        type filter hook prerouting priority -95; policy accept;"
        );
        for mac in &blocked_macs {
            let _ = writeln!(out, "        ether saddr {mac} drop");
        }
        let _ = writeln!(out, "    }}");
    }
    if is_tun {
        let _ = writeln!(
            out,
            "    chain tun_mangle {{
        type filter hook prerouting priority mangle; policy accept;
        iifname {lan_ifaces_literal} ct direction reply meta mark set 0x00002022 counter return comment \"tachyon-inbound-reply\"
        iifname {lan_ifaces_literal} ct status dnat meta mark set 0x00002022 counter return comment \"tachyon-dnat-reply\"
    }}"
        );
    }
    if fail_closed {
        let _ = writeln!(
            out,
            "    chain fail_closed_forward {{
        type filter hook forward priority -200; policy accept;
        iifname != {lan_ifaces_literal} return"
        );
        append_ifname_match_return(&mut out, "        ", "oifname", &bypass_ifaces);
        let _ = writeln!(
            out,
            "        meta mark & 0x00002022 == 0x00002022 return
        ct status dnat return"
        );
        append_client_exclusion_returns(&mut out, &store.settings.excluded_ips);
        for mac in &bypass_macs {
            let _ = writeln!(out, "        ether saddr {mac} return");
        }
        if store.settings.exclude_ntp {
            let _ = writeln!(out, "        udp dport 123 return");
        }
        append_corporate_vpn_returns(&mut out, store, ipv6_active);
        if store.settings.torrserver_direct_enabled && !store.settings.torrserver_ports.is_empty() {
            let ports: Vec<String> = store
                .settings
                .torrserver_ports
                .iter()
                .map(u16::to_string)
                .collect();
            let _ = writeln!(
                out,
                "        meta l4proto {{ tcp, udp }} th dport {{ {} }} return",
                ports.join(", ")
            );
        }
        append_p2p_port_bypass_returns(&mut out, store, ipv6_active, fakeip_v4, fakeip_v6);
        let _ = writeln!(out, "        ip daddr @localv4 return");
        if need_localv6 {
            let _ = writeln!(
                out,
                "        ip6 daddr != {fakeip_v6} ip6 daddr @localv6 return"
            );
        }
        let _ = writeln!(
            out,
            "        oifname != \"{tun_if}\" counter drop comment \"tachyon-fail-closed-forward\"
    }}"
        );
    }
    if is_ebpf {
        // Loopback-only transparent delivery for router-originated traffic (FakeIP,
        // embedded Tailscale, and optional `route_router_traffic`), plus fragmented
        // UDP/TCP ingress packets marked by eBPF TC with `EBPF_FRAG_TPROXY_MARK`.
        let _ = writeln!(
            out,
            "    chain ebpf_local_prerouting {{
        type filter hook prerouting priority mangle; policy accept;
        meta mark & {BYPASS_FWMARK} == {BYPASS_FWMARK} return"
        );
        append_ebpf_frag_client_exclusion_returns(&mut out, &store.settings.excluded_ips);
        let _ = writeln!(
            out,
            "        meta mark & {EBPF_FRAG_TPROXY_MARK} == {EBPF_FRAG_TPROXY_MARK} meta l4proto {{ tcp, udp }} tproxy ip to 127.0.0.1:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} counter accept comment \"tachyon-ebpf-frag-tproxy\""
        );
        if ipv6_active && !TPROXY6_LISTEN_ADDR.trim().is_empty() {
            let _ = writeln!(
                out,
                "        meta mark & {EBPF_FRAG_TPROXY_MARK} == {EBPF_FRAG_TPROXY_MARK} meta l4proto {{ tcp, udp }} tproxy ip6 to [{TPROXY6_LISTEN_ADDR}]:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} counter accept comment \"tachyon-ebpf-frag-tproxy-v6\""
            );
        }
        let _ = writeln!(
            out,
            "        iifname != \"lo\" return
        iifname \"lo\" meta mark & {ROUTER_TPROXY_FWMARK} == {ROUTER_TPROXY_FWMARK} meta l4proto {{ tcp, udp }} tproxy ip to 127.0.0.1:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept comment \"tachyon-ebpf-router-tproxy\""
        );
        if ipv6_active && !TPROXY6_LISTEN_ADDR.trim().is_empty() {
            let _ = writeln!(
                out,
                "        iifname \"lo\" meta mark & {ROUTER_TPROXY_FWMARK} == {ROUTER_TPROXY_FWMARK} meta l4proto {{ tcp, udp }} tproxy ip6 to [{TPROXY6_LISTEN_ADDR}]:{TPROXY_PORT} meta mark set {TPROXY_FWMARK} ct mark set ct mark | {CT_TPROXY_MARK} counter accept comment \"tachyon-ebpf-router-tproxy-v6\""
            );
        }
        let _ = writeln!(out, "    }}");

        // In `ebpf` selective mode, eBPF TC maps match destination CIDRs, clients,
        // and single-port overrides, while multi-port/CIDR+port-range rules (such as
        // Discord voice UDP 50000-65535 on Cloudflare voice subnets or custom UDP/TCP
        // port-scoped conditions) live in `targets.scoped_rules`. Intercept those
        // unmarked LAN packets in prerouting so eBPF mode matches TProxy parity (#850).
        if let Some(ref targets) = ebpf_selective_targets {
            let scoped_for_nft: Vec<&SelectiveScopedRule> = targets
                .scoped_rules
                .iter()
                .filter(|r| {
                    !(r.src_v4.is_empty()
                        && r.src_v6.is_empty()
                        && r.src_macs.is_empty()
                        && r.dst_v4.is_empty()
                        && r.dst_v6.is_empty()
                        && r.l4_proto == "tcp"
                        && r.ports.len() == 2
                        && r.ports[0] == "80"
                        && r.ports[1] == "443")
                })
                .collect();
            if !scoped_for_nft.is_empty() {
                let _ = writeln!(
                    out,
                    "    chain ebpf_selective_scoped_prerouting {{
        type filter hook prerouting priority mangle; policy accept;
        meta mark & {BYPASS_FWMARK} == {BYPASS_FWMARK} return
        meta mark & {TPROXY_FWMARK} == {TPROXY_FWMARK} return
        iifname \"lo\" return"
                );
                append_ifname_match_return(&mut out, "        ", "iifname", &bypass_ifaces);
                append_source_iface_guard(&mut out, store);
                append_client_exclusion_returns(&mut out, &store.settings.excluded_ips);
                for mac in &bypass_macs {
                    let _ = writeln!(out, "        ether saddr {mac} return");
                }
                let _ = writeln!(out, "        ip daddr @localv4 return");
                if need_localv6 {
                    let _ = writeln!(
                        out,
                        "        ip6 daddr != {fakeip_v6} ip6 daddr @localv6 return"
                    );
                }
                append_p2p_port_bypass_returns(&mut out, store, ipv6_active, fakeip_v4, fakeip_v6);
                for scoped in scoped_for_nft {
                    append_selective_scoped_nft_rules(&mut out, scoped, ipv6_active);
                }
                let _ = writeln!(out, "    }}");
            }
        }

        let fptn_ips = crate::config_gen::extract_fptn_server_ips(store);
        let fptn_v4: Vec<String> = fptn_ips
            .iter()
            .filter(|s| s.parse::<std::net::Ipv4Addr>().is_ok())
            .cloned()
            .collect();
        let fptn_v6: Vec<String> = fptn_ips
            .iter()
            .filter(|s| s.parse::<std::net::Ipv6Addr>().is_ok())
            .cloned()
            .collect();
        let intercept_embedded_ts =
            embedded_tailscale_enabled(store) && !native_tailscale_enabled(store);
        append_router_mangle_output_chain(
            &mut out,
            RouterMangleOutputCtx {
                store,
                tailscale_bypass_ifaces: &tailscale_bypass_ifaces,
                fptn_v4: &fptn_v4,
                fptn_v6: &fptn_v6,
                opts,
                eff_webrtc,
                proxy_udp_ports_literal: &proxy_udp_ports_literal,
                eff_dns_intercept,
                intercept_embedded_ts,
                fakeip_v4,
                fakeip_v6,
                ipv6_active,
                forward_guard,
                selective_targets: ebpf_selective_targets.as_ref(),
                inline_dst_limit: INLINE_DST_LIMIT,
            },
        );
    }
    #[cfg(feature = "parental")]
    append_guest_download_postrouting_chain(&mut out, store, &lan_ifaces_literal, ipv6_active);
    append_lan_ipv6_isolation_chains(&mut out, &lan_ifaces, ipv6_active, forward_guard);
    append_mss_clamp_chain(&mut out);
    let _ = writeln!(out, "}}");
    Some(out)
}

pub(crate) const IP_FULL_CANDIDATES: &[&str] = &[
    "/usr/libexec/ip-full",
    "/usr/sbin/ip-full",
    "/sbin/ip-full",
    "/opt/sbin/ip-full",
    "/usr/libexec/ip-tiny",
];

pub(crate) const IP_FALLBACK_CANDIDATES: &[&str] =
    &["/opt/sbin/ip", "/usr/sbin/ip", "/sbin/ip", "/bin/ip"];

fn path_points_to_busybox(path: &str) -> bool {
    let p = Path::new(path);
    if let Ok(target) = std::fs::read_link(p)
        && target
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.to_ascii_lowercase().contains("busybox"))
    {
        return true;
    }
    if let Ok(canon) = std::fs::canonicalize(p)
        && canon
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.to_ascii_lowercase().contains("busybox"))
    {
        return true;
    }
    false
}

pub(crate) fn select_preferred_ip_bin<E, B>(mut exists: E, mut is_busybox: B) -> &'static str
where
    E: FnMut(&str) -> bool,
    B: FnMut(&str) -> bool,
{
    for &cand in IP_FULL_CANDIDATES {
        if exists(cand) && !is_busybox(cand) {
            return cand;
        }
    }
    for &cand in IP_FALLBACK_CANDIDATES {
        if exists(cand) && !is_busybox(cand) {
            return cand;
        }
    }
    "ip"
}

pub(crate) fn detect_busybox_clobbered_ip_symlink_with<E, B>(
    mut exists: E,
    mut is_busybox: B,
) -> Option<(&'static str, &'static str)>
where
    E: FnMut(&str) -> bool,
    B: FnMut(&str) -> bool,
{
    let real_bin = IP_FULL_CANDIDATES
        .iter()
        .copied()
        .find(|&p| exists(p) && !is_busybox(p))?;
    let clobbered = ["/sbin/ip", "/usr/sbin/ip"]
        .into_iter()
        .find(|&p| exists(p) && is_busybox(p))?;
    Some((clobbered, real_bin))
}

/// Detect when an OpenWrt `busybox` upgrade overwrote `/sbin/ip` back to BusyBox
/// while `ip-full` / `ip-tiny` is still installed at `/usr/libexec/ip-*`.
pub(crate) fn detect_busybox_clobbered_ip_symlink() -> Option<(&'static str, &'static str)> {
    detect_busybox_clobbered_ip_symlink_with(|p| Path::new(p).is_file(), path_points_to_busybox)
}

/// Resolve the real `iproute2` binary (`ip-full` / `ip-tiny`), bypassing BusyBox
/// even when `/sbin/ip` symlink was overwritten by a `busybox` package upgrade.
pub(crate) fn resolve_ip_bin() -> &'static str {
    select_preferred_ip_bin(|p| Path::new(p).is_file(), path_points_to_busybox)
}

pub(crate) fn tokio_ip_command() -> Command {
    Command::new(resolve_ip_bin())
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn std_ip_command() -> std::process::Command {
    std::process::Command::new(resolve_ip_bin())
}

pub(crate) async fn run_checked_ip(args: &[&str]) -> anyhow::Result<()> {
    let ip_bin = resolve_ip_bin();
    let out = Command::new(ip_bin).args(args).output().await?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!("{ip_bin} {} failed: {}", args.join(" "), err.trim());
    }
    Ok(())
}

async fn run_ip_stdout(args: &[&str]) -> Option<String> {
    let out = tokio_ip_command().args(args).output().await.ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub(crate) fn rule_output_has_suppress_prefixlen(output: &str, pref: u32) -> bool {
    let pref_prefix = format!("{pref}:");
    output.lines().any(|line| {
        let mut tokens = line.split_whitespace();
        let Some(first) = tokens.next() else {
            return false;
        };
        first == pref_prefix && tokens.any(|t| t.starts_with("suppress_prefix"))
    })
}

pub(crate) fn parse_main_non_default_cidrs(output: &str, is_v6: bool) -> Vec<String> {
    let mut cidrs = Vec::new();
    for line in output.lines() {
        let mut tokens = line.split_whitespace();
        let Some(mut first) = tokens.next() else {
            continue;
        };
        if first == "unicast"
            && let Some(next_tok) = tokens.next()
        {
            first = next_tok;
        }
        if matches!(
            first,
            "default"
                | "unreachable"
                | "blackhole"
                | "prohibit"
                | "throw"
                | "local"
                | "broadcast"
                | "multicast"
                | "anycast"
                | "nat"
        ) {
            continue;
        }
        let Some((ip_part, pfx_opt)) = (match first.split_once('/') {
            Some((addr_s, pfx_s)) => pfx_s.parse::<u8>().ok().map(|p| (addr_s, Some(p))),
            None => Some((first, None)),
        }) else {
            continue;
        };
        let Ok(ip) = ip_part.parse::<std::net::IpAddr>() else {
            continue;
        };
        let normalized = match (ip, is_v6) {
            (std::net::IpAddr::V4(v4), false) => {
                let pfx = pfx_opt.unwrap_or(32);
                if pfx == 0
                    || pfx > 32
                    || v4.is_loopback()
                    || v4.is_multicast()
                    || (v4.octets()[0] == 198 && matches!(v4.octets()[1], 18 | 19))
                {
                    continue;
                }
                format!("{v4}/{pfx}")
            }
            (std::net::IpAddr::V6(v6), true) => {
                let pfx = pfx_opt.unwrap_or(128);
                if pfx == 0 || pfx > 128 || v6.is_loopback() || v6.is_multicast() {
                    continue;
                }
                format!("{v6}/{pfx}")
            }
            _ => continue,
        };
        if !cidrs.contains(&normalized) {
            cidrs.push(normalized);
        }
    }
    cidrs
}

async fn del_ip_rule_all(ip6: bool, args: &[&str]) {
    // Firmware `rt_tables` aliasing (e.g. `100 wan0` on ASUSWRT-Merlin) used to hide
    // our own rules from the reconciler, causing duplicate rule accumulation over passes.
    // Prune with a generous bound so one cleanup pass can clear stale piles.
    for _ in 0..512 {
        let mut full_args: Vec<&str> = Vec::with_capacity(args.len() + 3);
        if ip6 {
            full_args.push("-6");
        }
        full_args.push("rule");
        full_args.push("del");
        full_args.extend_from_slice(args);
        let ok = tokio_ip_command()
            .args(&full_args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .is_ok_and(|s| s.success());
        if !ok {
            break;
        }
    }
}

pub fn collect_dnsmasq_conf_dirs_in(tmp_root: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(entries) = std::fs::read_dir(tmp_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let is_instance_dir = name == "dnsmasq.d"
                || (name.starts_with("dnsmasq.")
                    && name.ends_with(".d")
                    && name.len() > "dnsmasq..d".len());
            if is_instance_dir {
                dirs.push(path);
            }
        }
    }
    dirs.sort();
    if dirs.is_empty() {
        dirs.push(tmp_root.join("dnsmasq.d"));
    }
    dirs
}

fn json_contains_tailscale_type(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.to_ascii_lowercase().contains("tailscale") {
        return false;
    }
    let Ok(parsed) = serde_json::from_str::<serde_json::Value>(trimmed) else {
        return false;
    };
    fn value_has_tailscale_type(v: &serde_json::Value) -> bool {
        match v {
            serde_json::Value::Object(map) => {
                if map
                    .get("type")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|t| t.trim().eq_ignore_ascii_case("tailscale"))
                {
                    return true;
                }
                for key in ["endpoints", "outbounds"] {
                    if let Some(arr) = map.get(key).and_then(serde_json::Value::as_array)
                        && arr.iter().any(value_has_tailscale_type)
                    {
                        return true;
                    }
                }
                false
            }
            serde_json::Value::Array(arr) => arr.iter().any(value_has_tailscale_type),
            _ => false,
        }
    }
    value_has_tailscale_type(&parsed)
}

pub fn embedded_tailscale_enabled(store: &RouterStoreData) -> bool {
    #[cfg(feature = "server-inbounds")]
    if store.servers.iter().any(|s| {
        s.enabled && (s.is_embedded_tailscale() || json_contains_tailscale_type(&s.inbound_json))
    }) {
        return true;
    }
    if store
        .sections
        .iter()
        .any(|s| s.enabled && s.is_embedded_tailscale())
    {
        return true;
    }
    store.outbound_sources.iter().any(|src| {
        src.enabled
            && (src.is_embedded_tailscale()
                || src
                    .proxy_links
                    .iter()
                    .any(|u| u.trim().to_ascii_lowercase().starts_with("tailscale://"))
                || json_contains_tailscale_type(&src.custom_json))
    })
}

pub fn native_tailscale_enabled(store: &RouterStoreData) -> bool {
    #[cfg(feature = "server-inbounds")]
    if store
        .servers
        .iter()
        .any(|s| s.enabled && s.is_native_tailscale())
    {
        return true;
    }
    if store
        .sections
        .iter()
        .any(|s| s.enabled && s.is_native_tailscale())
        || store
            .outbound_sources
            .iter()
            .any(|s| s.enabled && s.is_native_tailscale())
    {
        return true;
    }
    store.settings.tailscale_enabled && !embedded_tailscale_enabled(store)
}

pub fn native_tailscale_magicdns_enabled(store: &RouterStoreData) -> bool {
    if !native_tailscale_enabled(store) {
        return false;
    }
    #[cfg(feature = "server-inbounds")]
    let srv_native_accept = store
        .servers
        .iter()
        .any(|s| s.enabled && s.is_native_tailscale() && s.tailscale_accept_dns);
    #[cfg(not(feature = "server-inbounds"))]
    let srv_native_accept = false;
    let any_native_accept = srv_native_accept
        || store
            .sections
            .iter()
            .any(|s| s.enabled && s.is_native_tailscale() && s.tailscale_accept_dns)
        || store
            .outbound_sources
            .iter()
            .any(|s| s.enabled && s.is_native_tailscale() && s.tailscale_accept_dns);
    if any_native_accept {
        return true;
    }
    #[cfg(feature = "server-inbounds")]
    let srv_native_node = store
        .servers
        .iter()
        .any(|s| s.enabled && s.is_native_tailscale());
    #[cfg(not(feature = "server-inbounds"))]
    let srv_native_node = false;
    let any_native_node = srv_native_node
        || store
            .sections
            .iter()
            .any(|s| s.enabled && s.is_native_tailscale())
        || store
            .outbound_sources
            .iter()
            .any(|s| s.enabled && s.is_native_tailscale());
    !any_native_node && store.settings.tailscale_enabled
}

pub fn is_tailscale_enabled(store: &RouterStoreData) -> bool {
    native_tailscale_enabled(store) || embedded_tailscale_enabled(store)
}

pub(crate) fn collect_tailscale_bypass_ifaces(store: &RouterStoreData) -> Vec<String> {
    let mut ifaces = vec![
        "tailscale0".to_string(),
        "fptn0".to_string(),
        "tun-fptn*".to_string(),
    ];
    let mut push_iface = |enabled: bool, sys_iface: bool, raw_name: &str| {
        if !enabled || !sys_iface {
            return;
        }
        if let Some(clean) = sanitize_iface_name(raw_name)
            && !ifaces.iter().any(|existing| existing == &clean)
        {
            ifaces.push(clean);
        }
    };
    #[cfg(feature = "server-inbounds")]
    for srv in &store.servers {
        push_iface(
            srv.enabled && srv.is_embedded_tailscale(),
            srv.tailscale_system_interface,
            &srv.tailscale_system_interface_name,
        );
    }
    for sec in &store.sections {
        push_iface(
            sec.enabled && sec.is_embedded_tailscale(),
            sec.tailscale_system_interface,
            &sec.tailscale_system_interface_name,
        );
    }
    for src in &store.outbound_sources {
        push_iface(
            src.enabled && src.is_embedded_tailscale(),
            src.tailscale_system_interface,
            &src.tailscale_system_interface_name,
        );
    }
    ifaces
}

async fn neutralize_standalone_tailscale_service() {
    if cfg!(not(target_os = "linux")) {
        return;
    }
    let _ = std::fs::remove_file("/tmp/resolv.conf.d/resolv.conf.tailscale");
    let init_script = Path::new("/etc/init.d/tailscale");
    if init_script.exists() {
        if crate::sys_info::find_running_process_by_name("tailscaled").is_some() {
            let _ = Command::new(init_script)
                .arg("stop")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await;
        }
        let is_enabled = Command::new(init_script)
            .arg("enabled")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .is_ok_and(|s| s.success());
        if is_enabled {
            let _ = Command::new(init_script)
                .arg("disable")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await;
        }
    }
}

pub fn render_tailscale_servers_file(enabled: bool) -> String {
    if enabled {
        format!("# Managed by Tachyon Tailscale runtime\nserver=/ts.net/{TAILSCALE_MAGICDNS_IP}\n")
    } else {
        String::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MagicDnsFileSync {
    pub file_changed: bool,
    pub legacy_removed: bool,
}

pub fn sync_tailscale_magicdns_files_at(
    servers_file: &Path,
    legacy_conf: &Path,
    enabled: bool,
    release: bool,
    servers_file_in_use: bool,
) -> anyhow::Result<MagicDnsFileSync> {
    let legacy_removed = std::fs::remove_file(legacy_conf).is_ok();
    let mut file_changed = false;

    if enabled {
        let content = render_tailscale_servers_file(true);
        file_changed = crypto_gen::write_file_with_mode_if_changed(servers_file, &content, 0o644)?;
    } else if release {
        if !servers_file_in_use
            && servers_file.exists()
            && std::fs::remove_file(servers_file).is_ok()
        {
            file_changed = true;
        }
    } else if servers_file.exists() {
        let existing = std::fs::read_to_string(servers_file).unwrap_or_default();
        if !existing.trim().is_empty() {
            file_changed = crypto_gen::write_file_with_mode_if_changed(servers_file, "", 0o644)?;
        }
    }

    Ok(MagicDnsFileSync {
        file_changed,
        legacy_removed,
    })
}

fn parse_dnsmasq_section_names(uci_show_dhcp: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in uci_show_dhcp.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("dhcp.")
            && let Some(name) = rest.strip_suffix("=dnsmasq")
            && !name.is_empty()
            && !names.iter().any(|existing| existing == name)
        {
            names.push(name.to_string());
        }
    }
    names
}

async fn uci_query(args: &[&str]) -> Option<String> {
    let out = Command::new("uci")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

async fn uci_run(args: &[&str]) -> bool {
    Command::new("uci")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .is_ok_and(|s| s.success())
}

async fn discover_dnsmasq_sections() -> Vec<String> {
    if let Some(show) = uci_query(&["-q", "show", "dhcp"]).await {
        let names = parse_dnsmasq_section_names(&show);
        if !names.is_empty() {
            return names;
        }
    }
    if uci_query(&["-q", "get", "dhcp.@dnsmasq[0]"])
        .await
        .is_some_and(|v| v.trim() == "dnsmasq")
    {
        return vec!["@dnsmasq[0]".to_string()];
    }
    Vec::new()
}

async fn dnsmasq_servers_file_in_use(names: &[String], servers_file: &str) -> bool {
    for name in names {
        let key = format!("dhcp.{name}.serversfile");
        if uci_query(&["-q", "get", &key])
            .await
            .is_some_and(|v| v.trim() == servers_file)
        {
            return true;
        }
    }
    false
}

async fn claim_dnsmasq_settings(names: &[String], servers_file: &str) -> Option<bool> {
    for name in names {
        let key = format!("dhcp.{name}.serversfile");
        if let Some(current) = uci_query(&["-q", "get", &key]).await {
            let trimmed = current.trim();
            if !trimmed.is_empty() && trimmed != servers_file {
                return None;
            }
        }
    }
    let mut changed = false;
    for name in names {
        let sf_key = format!("dhcp.{name}.serversfile");
        let sf_cur = uci_query(&["-q", "get", &sf_key]).await.unwrap_or_default();
        if sf_cur.trim() != servers_file {
            uci_run(&["set", &format!("{sf_key}={servers_file}")]).await;
            uci_run(&["set", &format!("dhcp.{name}.tachyon_serversfile=1")]).await;
            changed = true;
        }

        let ls_key = format!("dhcp.{name}.localservice");
        let ls_cur = uci_query(&["-q", "get", &ls_key])
            .await
            .map(|v| v.trim().to_string())
            .unwrap_or_default();
        if ls_cur != "0" {
            let marker_key = format!("dhcp.{name}.tachyon_localservice");
            let marker_cur = uci_query(&["-q", "get", &marker_key])
                .await
                .unwrap_or_default();
            if marker_cur.trim().is_empty() {
                let saved = if ls_cur.is_empty() {
                    "unset"
                } else {
                    ls_cur.as_str()
                };
                uci_run(&["set", &format!("{marker_key}={saved}")]).await;
            }
            uci_run(&["set", &format!("{ls_key}=0")]).await;
            changed = true;
        }
    }
    if changed {
        uci_run(&["commit", "dhcp"]).await;
    }
    Some(changed)
}

async fn release_dnsmasq_settings(names: &[String], servers_file: &str) -> bool {
    let mut changed = false;
    for name in names {
        let t_sf_key = format!("dhcp.{name}.tachyon_serversfile");
        let t_sf = uci_query(&["-q", "get", &t_sf_key])
            .await
            .unwrap_or_default();
        if !t_sf.trim().is_empty() {
            let sf_key = format!("dhcp.{name}.serversfile");
            if uci_query(&["-q", "get", &sf_key])
                .await
                .is_some_and(|v| v.trim() == servers_file)
            {
                uci_run(&["-q", "delete", &sf_key]).await;
            }
            uci_run(&["-q", "delete", &t_sf_key]).await;
            changed = true;
        }

        let marker_key = format!("dhcp.{name}.tachyon_localservice");
        let saved = uci_query(&["-q", "get", &marker_key])
            .await
            .map(|v| v.trim().to_string())
            .unwrap_or_default();
        if !saved.is_empty() {
            let ls_key = format!("dhcp.{name}.localservice");
            if uci_query(&["-q", "get", &ls_key])
                .await
                .is_some_and(|v| v.trim() == "0")
            {
                if saved == "unset" {
                    uci_run(&["-q", "delete", &ls_key]).await;
                } else {
                    uci_run(&["set", &format!("{ls_key}={saved}")]).await;
                }
            }
            uci_run(&["-q", "delete", &marker_key]).await;
            changed = true;
        }
    }
    if changed {
        uci_run(&["commit", "dhcp"]).await;
    }
    changed
}

fn dnsmasq_init_timeout(action: &str) -> Duration {
    match action {
        "restart" | "start" => Duration::from_secs(25),
        _ => Duration::from_secs(10),
    }
}

async fn run_init_script_no_kill(
    script: &str,
    action: &str,
    timeout: Duration,
) -> std::io::Result<bool> {
    let mut cmd = Command::new(script);
    cmd.arg(action).stdout(Stdio::null()).stderr(Stdio::null());
    // Never SIGKILL mid-restart: OpenWrt's `dhcp_check()` runs `udhcpc -t 1` per DHCP iface
    // (~3s each), so killing between `stop` and `start` leaves dnsmasq stopped.
    cmd.kill_on_drop(false);
    let mut child = cmd.spawn()?;
    match tokio::time::timeout(timeout, child.wait()).await {
        Ok(Ok(status)) => Ok(status.success()),
        Ok(Err(e)) => Err(e),
        Err(_) => {
            tokio::spawn(async move {
                let _ = tokio::time::timeout(Duration::from_secs(30), child.wait()).await;
            });
            Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!("{script} {action} timed out after {}s", timeout.as_secs()),
            ))
        }
    }
}

#[cfg(target_os = "linux")]
async fn is_dnsmasq_process_running() -> bool {
    let mut cmd = Command::new("pidof");
    cmd.arg("dnsmasq")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    matches!(
        run_status_with_timeout(&mut cmd, Duration::from_secs(2)).await,
        Ok(st) if st.success()
    )
}

#[cfg(not(target_os = "linux"))]
async fn is_dnsmasq_process_running() -> bool {
    true
}

pub(crate) async fn run_dnsmasq_init(action: &str) {
    let lock = DNSMASQ_INIT_LOCK.get_or_init(|| tokio::sync::Mutex::new(()));
    let _guard = lock.lock().await;
    let res =
        run_init_script_no_kill("/etc/init.d/dnsmasq", action, dnsmasq_init_timeout(action)).await;
    if action == "restart" {
        let failed = match res {
            Ok(true) => None,
            Ok(false) => Some("exit=false".to_string()),
            Err(err) => Some(err.to_string()),
        };
        if let Some(reason) = failed {
            eprintln!("[tachyon] dnsmasq restart did not finish cleanly: {reason}");
            if !is_dnsmasq_process_running().await {
                let _ = run_init_script_no_kill(
                    "/etc/init.d/dnsmasq",
                    "start",
                    dnsmasq_init_timeout("start"),
                )
                .await;
            }
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DnsmasqSnapshot {
    pub exists: bool,
    pub port: Option<String>,
    pub noresolv: Option<String>,
    pub rebind_protection: Option<String>,
    pub cachesize: Option<String>,
    pub servers: Vec<String>,
    pub backup_noresolv: Option<String>,
    pub backup_rebind_protection: Option<String>,
    pub backup_cachesize: Option<String>,
    pub backup_prev_servers: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DnsmasqSyncPlan {
    pub changed: bool,
    pub set_opts: Vec<(&'static str, String)>,
    pub del_opts: Vec<&'static str>,
    pub add_list_opts: Vec<(&'static str, Vec<String>)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DnsmasqRestorePlan {
    pub changed: bool,
    pub set_opts: Vec<(&'static str, String)>,
    pub del_opts: Vec<&'static str>,
    pub add_list_opts: Vec<(&'static str, Vec<String>)>,
}

pub fn parse_uci_dnsmasq_snapshot(uci_show_out: &str) -> DnsmasqSnapshot {
    let mut snap = DnsmasqSnapshot::default();
    for raw_line in uci_show_out.lines() {
        let line = raw_line.trim();
        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        let lhs = lhs.trim();
        let val = rhs.trim().trim_matches('\'').trim_matches('"').to_string();
        if lhs
            .strip_prefix("dhcp.")
            .is_some_and(|rest| !rest.contains('.'))
            && val == "dnsmasq"
        {
            snap.exists = true;
            continue;
        }
        match lhs.rsplit_once('.').map(|(_, k)| k) {
            Some("port") => snap.port = Some(val),
            Some("noresolv") => snap.noresolv = Some(val),
            Some("rebind_protection") => snap.rebind_protection = Some(val),
            Some("cachesize") => snap.cachesize = Some(val),
            Some("server") => snap.servers = parse_uci_quoted_tokens(rhs),
            Some("tachyon_noresolv") => snap.backup_noresolv = Some(val),
            Some("tachyon_rebind_protection") => snap.backup_rebind_protection = Some(val),
            Some("tachyon_cachesize") => snap.backup_cachesize = Some(val),
            Some("tachyon_prev_server") => snap.backup_prev_servers = Some(val),
            _ => {}
        }
    }
    snap
}

fn plan_restore_backup_option(
    cur_val: Option<&String>,
    backup_val: Option<&String>,
    key: &'static str,
    backup_key: &'static str,
    set_opts: &mut Vec<(&'static str, String)>,
    del_opts: &mut Vec<&'static str>,
) {
    let Some(orig) = backup_val else {
        return;
    };
    match decode_backup_scalar(orig) {
        Some(v) => {
            if cur_val.map(String::as_str) != Some(v.as_str()) {
                set_opts.push((key, v));
            }
        }
        None => {
            if cur_val.is_some() {
                del_opts.push(key);
            }
        }
    }
    del_opts.push(backup_key);
}

pub fn is_dnsmasq_adguard_mode(cur: &DnsmasqSnapshot) -> bool {
    cur.port.as_deref().is_some_and(|p| p.trim() == "0")
}

#[cfg(test)]
pub fn compute_dnsmasq_sync_plan(cur: &DnsmasqSnapshot, fakeip_enabled: bool) -> DnsmasqSyncPlan {
    compute_dnsmasq_sync_plan_detailed(cur, fakeip_enabled, true, 0, false)
}

pub fn compute_dnsmasq_sync_plan_with_settings(
    cur: &DnsmasqSnapshot,
    settings: &GlobalSettings,
) -> DnsmasqSyncPlan {
    compute_dnsmasq_sync_plan_detailed(
        cur,
        settings.fakeip_enabled,
        settings.dns_local_cache,
        settings.dns_cache_size,
        true,
    )
}

fn compute_dnsmasq_sync_plan_detailed(
    cur: &DnsmasqSnapshot,
    fakeip_enabled: bool,
    dns_local_cache: bool,
    dns_cache_size: u32,
    manage_servers: bool,
) -> DnsmasqSyncPlan {
    if !cur.exists || (manage_servers && is_dnsmasq_adguard_mode(cur)) {
        return DnsmasqSyncPlan::default();
    }
    let mut set_opts: Vec<(&'static str, String)> = Vec::new();
    let mut del_opts: Vec<&'static str> = Vec::new();
    if cur.rebind_protection.as_deref() != Some("0") {
        if cur.backup_rebind_protection.is_none() {
            let orig = cur
                .rebind_protection
                .clone()
                .unwrap_or_else(|| "1".to_string());
            set_opts.push(("tachyon_rebind_protection", orig));
        }
        set_opts.push(("rebind_protection", "0".to_string()));
    }
    if fakeip_enabled || !dns_local_cache {
        if cur.cachesize.as_deref() != Some("0") {
            if cur.backup_cachesize.is_none() {
                let orig = cur.cachesize.clone().unwrap_or_else(|| "150".to_string());
                set_opts.push(("tachyon_cachesize", orig));
            }
            set_opts.push(("cachesize", "0".to_string()));
        }
    } else if manage_servers && dns_cache_size > 0 {
        let target_cs = dns_cache_size.to_string();
        if cur.cachesize.as_deref() != Some(target_cs.as_str()) {
            if cur.backup_cachesize.is_none() {
                let orig = cur.cachesize.clone().unwrap_or_else(|| "150".to_string());
                set_opts.push(("tachyon_cachesize", orig));
            }
            set_opts.push(("cachesize", target_cs));
        }
    } else {
        plan_restore_backup_option(
            cur.cachesize.as_ref(),
            cur.backup_cachesize.as_ref(),
            "cachesize",
            "tachyon_cachesize",
            &mut set_opts,
            &mut del_opts,
        );
    }

    let mut add_list_opts: Vec<(&'static str, Vec<String>)> = Vec::new();
    if manage_servers {
        let mut plain_upstreams: Vec<String> = Vec::new();
        let mut domain_rules: Vec<String> = Vec::new();
        let mut has_legacy_tachyon_srv = false;
        for raw_srv in &cur.servers {
            let clean = raw_srv.trim();
            if clean.is_empty() {
                continue;
            }
            if clean == "127.0.0.42#53" || clean == "127.0.0.42" {
                has_legacy_tachyon_srv = true;
            } else if clean.starts_with('/') {
                if !domain_rules.iter().any(|existing| existing == clean) {
                    domain_rules.push(clean.to_string());
                }
            } else if !plain_upstreams.iter().any(|existing| existing == clean) {
                plain_upstreams.push(clean.to_string());
            }
        }
        if !plain_upstreams.is_empty() || has_legacy_tachyon_srv {
            if cur.backup_prev_servers.is_none() && !plain_upstreams.is_empty() {
                set_opts.push(("tachyon_prev_server", plain_upstreams.join(" ")));
            }
            if domain_rules.is_empty() {
                del_opts.push("server");
            } else {
                add_list_opts.push(("server", domain_rules));
            }
        }
    }

    DnsmasqSyncPlan {
        changed: !set_opts.is_empty() || !del_opts.is_empty() || !add_list_opts.is_empty(),
        set_opts,
        del_opts,
        add_list_opts,
    }
}

pub fn compute_dnsmasq_restore_plan(cur: &DnsmasqSnapshot) -> DnsmasqRestorePlan {
    if !cur.exists {
        return DnsmasqRestorePlan::default();
    }
    let mut set_opts: Vec<(&'static str, String)> = Vec::new();
    let mut del_opts: Vec<&'static str> = Vec::new();
    let mut add_list_opts: Vec<(&'static str, Vec<String>)> = Vec::new();
    plan_restore_backup_option(
        cur.rebind_protection.as_ref(),
        cur.backup_rebind_protection.as_ref(),
        "rebind_protection",
        "tachyon_rebind_protection",
        &mut set_opts,
        &mut del_opts,
    );
    plan_restore_backup_option(
        cur.cachesize.as_ref(),
        cur.backup_cachesize.as_ref(),
        "cachesize",
        "tachyon_cachesize",
        &mut set_opts,
        &mut del_opts,
    );
    let mut restored_servers: Vec<String> = cur
        .servers
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && *s != "127.0.0.42#53" && *s != "127.0.0.42")
        .map(String::from)
        .collect();
    if let Some(prev) = cur.backup_prev_servers.as_deref() {
        for tok in prev.split_whitespace().filter(|s| !s.is_empty()) {
            if !restored_servers.iter().any(|existing| existing == tok) {
                restored_servers.push(tok.to_string());
            }
        }
        if !restored_servers.is_empty() {
            add_list_opts.push(("server", restored_servers.clone()));
        }
        del_opts.push("tachyon_prev_server");
    }
    let has_plain_upstream = restored_servers
        .iter()
        .any(|s| !s.is_empty() && !s.starts_with('/'));
    if cur.backup_noresolv.is_some() {
        plan_restore_backup_option(
            cur.noresolv.as_ref(),
            cur.backup_noresolv.as_ref(),
            "noresolv",
            "tachyon_noresolv",
            &mut set_opts,
            &mut del_opts,
        );
    } else if !is_dnsmasq_adguard_mode(cur)
        && cur.noresolv.as_deref() == Some("1")
        && !has_plain_upstream
    {
        // Removing tachyon.conf while UCI still has `noresolv='1'` and no plain upstream
        // leaves dnsmasq answering REFUSED for every external domain.
        del_opts.push("noresolv");
    }
    DnsmasqRestorePlan {
        changed: !set_opts.is_empty() || !del_opts.is_empty() || !add_list_opts.is_empty(),
        set_opts,
        del_opts,
        add_list_opts,
    }
}

async fn apply_uci_dnsmasq_mutations(
    set_opts: &[(&'static str, String)],
    del_opts: &[&'static str],
    add_list_opts: &[(&'static str, Vec<String>)],
) {
    for (k, v) in set_opts {
        uci_run(&["set", &format!("dhcp.@dnsmasq[0].{k}={v}")]).await;
    }
    for k in del_opts {
        uci_run(&["-q", "delete", &format!("dhcp.@dnsmasq[0].{k}")]).await;
    }
    for (k, vals) in add_list_opts {
        uci_run(&["-q", "delete", &format!("dhcp.@dnsmasq[0].{k}")]).await;
        for v in vals {
            uci_run(&["add_list", &format!("dhcp.@dnsmasq[0].{k}={v}")]).await;
        }
    }
    uci_run(&["commit", "dhcp"]).await;
}

pub(crate) async fn is_adguard_home_dnsmasq_active() -> bool {
    if cfg!(not(target_os = "linux")) || crate::platform::is_entware() {
        return false;
    }
    uci_query(&["-q", "get", "dhcp.@dnsmasq[0].port"])
        .await
        .is_some_and(|v| v.trim() == "0")
}

pub(crate) async fn sync_dnsmasq_uci_for_settings(
    settings: &GlobalSettings,
) -> Option<(bool, bool)> {
    if cfg!(not(target_os = "linux")) {
        return Some((false, false));
    }
    let show_out = uci_query(&["-q", "show", "dhcp.@dnsmasq[0]"]).await?;
    let snap = parse_uci_dnsmasq_snapshot(&show_out);
    if is_dnsmasq_adguard_mode(&snap) {
        return Some((false, true));
    }
    let plan = compute_dnsmasq_sync_plan_with_settings(&snap, settings);
    if !plan.changed {
        return Some((false, false));
    }
    apply_uci_dnsmasq_mutations(&plan.set_opts, &plan.del_opts, &plan.add_list_opts).await;
    Some((true, false))
}

async fn restore_dnsmasq_uci() -> bool {
    if cfg!(not(target_os = "linux")) {
        return false;
    }
    let Some(show_out) = uci_query(&["-q", "show", "dhcp.@dnsmasq[0]"]).await else {
        return false;
    };
    let snap = parse_uci_dnsmasq_snapshot(&show_out);
    let plan = compute_dnsmasq_restore_plan(&snap);
    if !plan.changed {
        return false;
    }
    apply_uci_dnsmasq_mutations(&plan.set_opts, &plan.del_opts, &plan.add_list_opts).await;
    true
}

async fn run_odhcpd_reload() {
    let _ = Command::new("/etc/init.d/odhcpd")
        .arg("reload")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OdhcpdLanBackup {
    pub ra: Option<String>,
    pub dhcpv6: Option<String>,
    pub ndp: Option<String>,
    pub ra_dns: Option<String>,
    pub ra_default: Option<String>,
    pub dns: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OdhcpdLanSnapshot {
    pub exists: bool,
    pub ra: Option<String>,
    pub dhcpv6: Option<String>,
    pub ndp: Option<String>,
    pub ra_dns: Option<String>,
    pub ra_default: Option<String>,
    pub dns: Vec<String>,
    pub backup: Option<OdhcpdLanBackup>,
    pub marker_keys_present: Vec<&'static str>,
}

impl OdhcpdLanSnapshot {
    pub fn to_backup(&self) -> OdhcpdLanBackup {
        OdhcpdLanBackup {
            ra: self.ra.clone(),
            dhcpv6: self.dhcpv6.clone(),
            ndp: self.ndp.clone(),
            ra_dns: self.ra_dns.clone(),
            ra_default: self.ra_default.clone(),
            dns: self.dns.clone(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OdhcpdSyncPlan {
    pub changed: bool,
    pub write_backup: Option<OdhcpdLanBackup>,
    pub set_opts: Vec<(&'static str, String)>,
    pub del_opts: Vec<&'static str>,
    pub replace_dns: bool,
    pub target_dns: Vec<String>,
    pub flush_lan_v6: bool,
    pub check_renew_lan: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OdhcpdRestorePlan {
    pub changed: bool,
    pub set_opts: Vec<(&'static str, String)>,
    pub del_opts: Vec<&'static str>,
    pub replace_dns: bool,
    pub target_dns: Vec<String>,
    pub del_markers: Vec<&'static str>,
    pub check_renew_lan: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct OdhcpdLanRuntimeState {
    pub inactive_applied: bool,
}

fn parse_uci_quoted_tokens(rhs: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let s = rhs.trim();
    if s.is_empty() {
        return tokens;
    }
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i] == b'\'' || bytes[i] == b'"' {
            let quote = bytes[i];
            i += 1;
            let mut buf = String::new();
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    buf.push(bytes[i + 1] as char);
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                buf.push(bytes[i] as char);
                i += 1;
            }
            if !buf.is_empty() {
                tokens.push(buf);
            }
        } else {
            let start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let tok = &s[start..i];
            if !tok.is_empty() {
                tokens.push(tok.to_string());
            }
        }
    }
    tokens
}

fn decode_backup_scalar(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() || matches!(t, "unset" | "__absent__" | "__tachyon_unset__") {
        None
    } else {
        Some(t.to_string())
    }
}

pub fn parse_uci_dhcp_lan_snapshot(uci_show_out: &str) -> OdhcpdLanSnapshot {
    let mut snap = OdhcpdLanSnapshot::default();
    let mut backup = OdhcpdLanBackup::default();
    let mut has_backup = false;

    for raw_line in uci_show_out.lines() {
        let line = raw_line.trim();
        if line == "dhcp.lan=dhcp" {
            snap.exists = true;
            continue;
        }
        let Some(rest) = line.strip_prefix("dhcp.lan.") else {
            continue;
        };
        let Some((key, val)) = rest.split_once('=') else {
            continue;
        };
        snap.exists = true;
        let tokens = parse_uci_quoted_tokens(val);
        let first = tokens.first().cloned().filter(|v| !v.is_empty());
        match key {
            "ra" => snap.ra = first,
            "dhcpv6" => snap.dhcpv6 = first,
            "ndp" => snap.ndp = first,
            "ra_dns" => snap.ra_dns = first,
            "ra_default" => snap.ra_default = first,
            "dns" => snap.dns = tokens,
            "tachyon_lan_ra" => {
                has_backup = true;
                snap.marker_keys_present.push("tachyon_lan_ra");
                backup.ra = first.and_then(|v| decode_backup_scalar(&v));
            }
            "tachyon_lan_dhcpv6" => {
                has_backup = true;
                snap.marker_keys_present.push("tachyon_lan_dhcpv6");
                backup.dhcpv6 = first.and_then(|v| decode_backup_scalar(&v));
            }
            "tachyon_lan_ndp" => {
                has_backup = true;
                snap.marker_keys_present.push("tachyon_lan_ndp");
                backup.ndp = first.and_then(|v| decode_backup_scalar(&v));
            }
            "tachyon_lan_ra_dns" => {
                has_backup = true;
                snap.marker_keys_present.push("tachyon_lan_ra_dns");
                backup.ra_dns = first.and_then(|v| decode_backup_scalar(&v));
            }
            "tachyon_lan_ra_default" => {
                has_backup = true;
                snap.marker_keys_present.push("tachyon_lan_ra_default");
                backup.ra_default = first.and_then(|v| decode_backup_scalar(&v));
            }
            "tachyon_lan_dns" => {
                has_backup = true;
                snap.marker_keys_present.push("tachyon_lan_dns");
                if let Some(raw_dns) = first
                    && !matches!(
                        raw_dns.as_str(),
                        "unset" | "__absent__" | "__tachyon_unset__"
                    )
                {
                    backup.dns = raw_dns
                        .split([',', ' ', '\t'])
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToString::to_string)
                        .collect();
                } else {
                    backup.dns.clear();
                }
            }
            _ => {}
        }
    }

    if has_backup {
        snap.backup = Some(backup);
    }
    snap
}

fn diff_odhcpd_scalars(
    cur: &OdhcpdLanSnapshot,
    targets: [(&'static str, &Option<String>, &Option<String>); 5],
) -> (Vec<(&'static str, String)>, Vec<&'static str>) {
    let mut set_opts = Vec::new();
    let mut del_opts = Vec::new();
    for (key, cur_val, tgt_val) in targets {
        if cur_val != tgt_val {
            match tgt_val {
                Some(v) => set_opts.push((key, v.clone())),
                None => {
                    if cur_val.is_some() {
                        del_opts.push(key);
                    }
                }
            }
        }
    }
    let _ = cur;
    (set_opts, del_opts)
}

pub fn compute_odhcpd_sync_plan(
    cur: &OdhcpdLanSnapshot,
    ipv6_state: EffectiveIpv6State,
    ipv6_mode: &str,
    was_inactive: bool,
) -> OdhcpdSyncPlan {
    if !cur.exists {
        return OdhcpdSyncPlan::default();
    }
    let norm_mode = crate::store::normalize_ipv6_mode(ipv6_mode);
    let base = cur.backup.clone().unwrap_or_else(|| cur.to_backup());
    let (
        tgt_ra,
        tgt_dhcpv6,
        tgt_ndp,
        tgt_ra_dns,
        tgt_ra_default,
        tgt_dns,
        flush_lan_v6,
        check_renew_lan,
    ) = if !ipv6_state.is_active() {
        (
            Some("disabled".to_string()),
            Some("disabled".to_string()),
            Some("disabled".to_string()),
            Some("0".to_string()),
            Some("0".to_string()),
            Vec::new(),
            true,
            false,
        )
    } else if ipv6_state.is_tunnel_over_v4() {
        let ra = if matches!(base.ra.as_deref(), None | Some("") | Some("disabled")) {
            Some("server".to_string())
        } else {
            base.ra.clone()
        };
        (
            ra,
            base.dhcpv6.clone(),
            base.ndp.clone(),
            Some("1".to_string()),
            Some("2".to_string()),
            Vec::new(),
            false,
            was_inactive || cur.ra.as_deref() == Some("disabled"),
        )
    } else {
        let ra = if norm_mode == "dual_stack"
            && matches!(base.ra.as_deref(), None | Some("") | Some("disabled"))
        {
            Some("server".to_string())
        } else {
            base.ra.clone()
        };
        (
            ra,
            base.dhcpv6.clone(),
            base.ndp.clone(),
            Some("1".to_string()),
            base.ra_default.clone(),
            Vec::new(),
            false,
            was_inactive || cur.ra.as_deref() == Some("disabled"),
        )
    };

    let (set_opts, del_opts) = diff_odhcpd_scalars(
        cur,
        [
            ("ra", &cur.ra, &tgt_ra),
            ("dhcpv6", &cur.dhcpv6, &tgt_dhcpv6),
            ("ndp", &cur.ndp, &tgt_ndp),
            ("ra_dns", &cur.ra_dns, &tgt_ra_dns),
            ("ra_default", &cur.ra_default, &tgt_ra_default),
        ],
    );
    let replace_dns = cur.dns != tgt_dns;
    let changed = !set_opts.is_empty() || !del_opts.is_empty() || replace_dns;
    let write_backup = if cur.backup.is_none() && changed {
        Some(cur.to_backup())
    } else {
        None
    };

    OdhcpdSyncPlan {
        changed,
        write_backup,
        set_opts,
        del_opts,
        replace_dns,
        target_dns: tgt_dns,
        flush_lan_v6,
        check_renew_lan,
    }
}

pub fn compute_odhcpd_restore_plan(cur: &OdhcpdLanSnapshot) -> OdhcpdRestorePlan {
    if !cur.exists {
        return OdhcpdRestorePlan::default();
    }
    let Some(ref backup) = cur.backup else {
        return OdhcpdRestorePlan::default();
    };
    let (set_opts, del_opts) = diff_odhcpd_scalars(
        cur,
        [
            ("ra", &cur.ra, &backup.ra),
            ("dhcpv6", &cur.dhcpv6, &backup.dhcpv6),
            ("ndp", &cur.ndp, &backup.ndp),
            ("ra_dns", &cur.ra_dns, &backup.ra_dns),
            ("ra_default", &cur.ra_default, &backup.ra_default),
        ],
    );
    let replace_dns = cur.dns != backup.dns;
    let del_markers = cur.marker_keys_present.clone();
    let changed =
        !set_opts.is_empty() || !del_opts.is_empty() || replace_dns || !del_markers.is_empty();

    OdhcpdRestorePlan {
        changed,
        set_opts,
        del_opts,
        replace_dns,
        target_dns: backup.dns.clone(),
        del_markers,
        check_renew_lan: false,
    }
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub fn proc_if_inet6_has_global_v6(raw_if6: &str, ifname: &str) -> bool {
    for line in raw_if6.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 6 && parts[5] == ifname && u8::from_str_radix(parts[3], 16) == Ok(0) {
            return true;
        }
    }
    false
}

/// Collect only Global Unicast (`2000::/3`) IPv6 CIDR addresses assigned to `ifname`
/// from `/proc/net/if_inet6`, preserving ULA (`fc00::/7`, `fd00::/8`) and link-local (`fe80::/10`).
pub fn collect_proc_if_inet6_gua_addrs(raw_if6: &str, ifname: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in raw_if6.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 6 || parts[5] != ifname || parts[0].len() != 32 {
            continue;
        }
        let Ok(raw_u128) = u128::from_str_radix(parts[0], 16) else {
            continue;
        };
        let Ok(plen) = u8::from_str_radix(parts[2], 16) else {
            continue;
        };
        if plen > 128 {
            continue;
        }
        let addr = std::net::Ipv6Addr::from(raw_u128);
        if (addr.segments()[0] & 0xe000) == 0x2000 {
            let cidr = format!("{addr}/{plen}");
            if !out.contains(&cidr) {
                out.push(cidr);
            }
        }
    }
    out
}

async fn detect_iface_has_global_v6(ifname: &str) -> bool {
    #[cfg(all(target_os = "linux", not(test)))]
    {
        if let Ok(raw) = tokio::fs::read_to_string("/proc/net/if_inet6").await {
            return proc_if_inet6_has_global_v6(&raw, ifname);
        }
    }
    let _ = ifname;
    false
}

async fn apply_uci_dhcp_lan_dns(dns: &[String]) {
    uci_run(&["-q", "delete", "dhcp.lan.dns"]).await;
    for item in dns {
        if !item.trim().is_empty() {
            uci_run(&["add_list", &format!("dhcp.lan.dns={}", item.trim())]).await;
        }
    }
}

async fn write_uci_odhcpd_backup(backup: &OdhcpdLanBackup) {
    let pairs = [
        ("tachyon_lan_ra", backup.ra.as_deref().unwrap_or("unset")),
        (
            "tachyon_lan_dhcpv6",
            backup.dhcpv6.as_deref().unwrap_or("unset"),
        ),
        ("tachyon_lan_ndp", backup.ndp.as_deref().unwrap_or("unset")),
        (
            "tachyon_lan_ra_dns",
            backup.ra_dns.as_deref().unwrap_or("unset"),
        ),
        (
            "tachyon_lan_ra_default",
            backup.ra_default.as_deref().unwrap_or("unset"),
        ),
    ];
    for (k, v) in pairs {
        uci_run(&["set", &format!("dhcp.lan.{k}={v}")]).await;
    }
    let dns_val = if backup.dns.is_empty() {
        "unset".to_string()
    } else {
        backup.dns.join(",")
    };
    uci_run(&["set", &format!("dhcp.lan.tachyon_lan_dns={dns_val}")]).await;
    let backup_path = crate::store::runtime_state_dir().join("odhcpd-lan-backup.json");
    let backup_owned = backup.clone();
    let _ = tokio::task::spawn_blocking(move || {
        crypto_gen::write_json_if_changed(backup_path, &backup_owned)
    })
    .await;
}

pub async fn sync_odhcpd_lan_ipv6(store: &RouterStoreData, ipv6_state: EffectiveIpv6State) {
    if cfg!(not(target_os = "linux")) || store.settings.dont_touch_dhcp {
        return;
    }
    let state_path = crate::store::runtime_state_dir().join("odhcpd-lan-state.json");
    let prev_state: OdhcpdLanRuntimeState = tokio::fs::read_to_string(&state_path)
        .await
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let Some(show_out) = uci_query(&["-q", "show", "dhcp.lan"]).await else {
        return;
    };
    let snap = parse_uci_dhcp_lan_snapshot(&show_out);
    let plan = compute_odhcpd_sync_plan(
        &snap,
        ipv6_state,
        &store.settings.ipv6_mode,
        prev_state.inactive_applied,
    );

    if plan.changed {
        if let Some(ref backup) = plan.write_backup {
            write_uci_odhcpd_backup(backup).await;
        }
        for (k, v) in &plan.set_opts {
            uci_run(&["set", &format!("dhcp.lan.{k}={v}")]).await;
        }
        for k in &plan.del_opts {
            uci_run(&["-q", "delete", &format!("dhcp.lan.{k}")]).await;
        }
        if plan.replace_dns {
            apply_uci_dhcp_lan_dns(&plan.target_dns).await;
        }
        uci_run(&["commit", "dhcp"]).await;
        run_odhcpd_reload().await;
    }

    if plan.flush_lan_v6 {
        let raw_if6_opt = tokio::fs::read_to_string("/proc/net/if_inet6").await.ok();
        for iface in collect_managed_lan_ifaces(store) {
            if let Some(ref raw_if6) = raw_if6_opt {
                for gua_cidr in collect_proc_if_inet6_gua_addrs(raw_if6, &iface) {
                    let _ = tokio_ip_command()
                        .args(["-6", "addr", "del", &gua_cidr, "dev", &iface])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status()
                        .await;
                }
            } else {
                let _ = tokio_ip_command()
                    .args(["-6", "addr", "flush", "dev", &iface, "to", "2000::/3"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .await;
            }
        }
    } else if plan.check_renew_lan
        && !detect_iface_has_global_v6(&crate::platform::detect_default_lan_iface()).await
    {
        let _ = Command::new("ubus")
            .args(["call", "network.interface.lan", "renew"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }

    let next_state = OdhcpdLanRuntimeState {
        inactive_applied: !ipv6_state.is_active(),
    };
    let _ = tokio::task::spawn_blocking(move || {
        crypto_gen::write_json_if_changed(state_path, &next_state)
    })
    .await;
}

pub async fn restore_odhcpd_lan_ipv6() {
    if cfg!(not(target_os = "linux")) {
        return;
    }
    let Some(show_out) = uci_query(&["-q", "show", "dhcp.lan"]).await else {
        return;
    };
    let snap = parse_uci_dhcp_lan_snapshot(&show_out);
    let plan = compute_odhcpd_restore_plan(&snap);
    if plan.changed {
        for (k, v) in &plan.set_opts {
            uci_run(&["set", &format!("dhcp.lan.{k}={v}")]).await;
        }
        for k in &plan.del_opts {
            uci_run(&["-q", "delete", &format!("dhcp.lan.{k}")]).await;
        }
        if plan.replace_dns {
            apply_uci_dhcp_lan_dns(&plan.target_dns).await;
        }
        for marker in &plan.del_markers {
            uci_run(&["-q", "delete", &format!("dhcp.lan.{marker}")]).await;
        }
        uci_run(&["commit", "dhcp"]).await;
        run_odhcpd_reload().await;
    }
    let state_path = crate::store::runtime_state_dir().join("odhcpd-lan-state.json");
    let _ = tokio::fs::remove_file(state_path).await;
}

async fn sync_tailscale_magicdns_with_apply(
    enabled: bool,
    release: bool,
    apply_init: bool,
) -> Option<&'static str> {
    let sections = discover_dnsmasq_sections().await;
    let legacy_uci_released =
        release_dnsmasq_settings(&sections, TAILSCALE_LEGACY_SERVERS_FILE).await;
    let legacy_servers_removed = std::fs::remove_file(TAILSCALE_LEGACY_SERVERS_FILE).is_ok();

    let desired_action = if enabled {
        let file_sync = tokio::task::spawn_blocking(|| {
            sync_tailscale_magicdns_files_at(
                Path::new(TAILSCALE_MAGICDNS_SERVERS_FILE),
                Path::new(TAILSCALE_LEGACY_DNSMASQ_CONF),
                true,
                false,
                false,
            )
        })
        .await
        .ok()
        .and_then(|res| res.ok())
        .unwrap_or(MagicDnsFileSync {
            file_changed: false,
            legacy_removed: false,
        });
        match claim_dnsmasq_settings(&sections, TAILSCALE_MAGICDNS_SERVERS_FILE).await {
            Some(uci_changed) => {
                if file_sync.legacy_removed || legacy_servers_removed {
                    Some("restart")
                } else if file_sync.file_changed || uci_changed || legacy_uci_released {
                    Some("reload")
                } else {
                    None
                }
            }
            None => {
                eprintln!(
                    "MagicDNS for *.ts.net skipped: dnsmasq already uses a custom serversfile"
                );
                if !dnsmasq_servers_file_in_use(&sections, TAILSCALE_MAGICDNS_SERVERS_FILE).await {
                    let _ = tokio::fs::remove_file(TAILSCALE_MAGICDNS_SERVERS_FILE).await;
                }
                if file_sync.legacy_removed || legacy_servers_removed || legacy_uci_released {
                    Some("restart")
                } else {
                    None
                }
            }
        }
    } else {
        let uci_changed = if release {
            release_dnsmasq_settings(&sections, TAILSCALE_MAGICDNS_SERVERS_FILE).await
        } else {
            false
        };
        let in_use = if release {
            dnsmasq_servers_file_in_use(&sections, TAILSCALE_MAGICDNS_SERVERS_FILE).await
        } else {
            true
        };
        let file_sync = tokio::task::spawn_blocking(move || {
            sync_tailscale_magicdns_files_at(
                Path::new(TAILSCALE_MAGICDNS_SERVERS_FILE),
                Path::new(TAILSCALE_LEGACY_DNSMASQ_CONF),
                false,
                release,
                in_use,
            )
        })
        .await
        .ok()
        .and_then(|res| res.ok())
        .unwrap_or(MagicDnsFileSync {
            file_changed: false,
            legacy_removed: false,
        });

        if file_sync.legacy_removed || legacy_servers_removed {
            Some("restart")
        } else if uci_changed || legacy_uci_released || file_sync.file_changed {
            Some("reload")
        } else {
            None
        }
    };

    if apply_init && let Some(action) = desired_action {
        run_dnsmasq_init(action).await;
    }
    desired_action
}

pub fn legacy_policy_cleanup_specs() -> &'static [(bool, &'static [&'static str])] {
    &[
        (
            false,
            &["iif", "lo", "fwmark", TPROXY_FWMARK, "table", "main"],
        ),
        (
            false,
            &["iif", "lo", "fwmark", TPROXY_FWMARK_MASKED, "table", "main"],
        ),
        (
            false,
            &["iif", "lo", "fwmark", LEGACY_TPROXY_FWMARK, "table", "main"],
        ),
        (
            false,
            &[
                "iif",
                "lo",
                "fwmark",
                LEGACY_TPROXY_FWMARK_MASKED,
                "table",
                "main",
            ],
        ),
        (
            true,
            &["iif", "lo", "fwmark", TPROXY_FWMARK, "table", "main"],
        ),
        (
            true,
            &["iif", "lo", "fwmark", TPROXY_FWMARK_MASKED, "table", "main"],
        ),
        (
            true,
            &["iif", "lo", "fwmark", LEGACY_TPROXY_FWMARK, "table", "main"],
        ),
        (
            true,
            &[
                "iif",
                "lo",
                "fwmark",
                LEGACY_TPROXY_FWMARK_MASKED,
                "table",
                "main",
            ],
        ),
        (
            false,
            &["fwmark", TPROXY_FWMARK, "table", TPROXY_ROUTE_TABLE],
        ),
        (
            false,
            &["fwmark", TPROXY_FWMARK_MASKED, "table", TPROXY_ROUTE_TABLE],
        ),
        (
            false,
            &["fwmark", LEGACY_TPROXY_FWMARK, "table", TPROXY_ROUTE_TABLE],
        ),
        (
            false,
            &[
                "fwmark",
                LEGACY_TPROXY_FWMARK_MASKED,
                "table",
                TPROXY_ROUTE_TABLE,
            ],
        ),
        (
            false,
            &["fwmark", ROUTER_TPROXY_FWMARK, "table", TPROXY_ROUTE_TABLE],
        ),
        (
            false,
            &[
                "fwmark",
                ROUTER_TPROXY_FWMARK_MASKED,
                "table",
                TPROXY_ROUTE_TABLE,
            ],
        ),
        (false, &["fwmark", TPROXY_FWMARK, "table", "tachyon"]),
        (false, &["fwmark", TPROXY_FWMARK_MASKED, "table", "tachyon"]),
        (false, &["fwmark", LEGACY_TPROXY_FWMARK, "table", "tachyon"]),
        (
            false,
            &["fwmark", LEGACY_TPROXY_FWMARK_MASKED, "table", "tachyon"],
        ),
        (false, &["fwmark", ROUTER_TPROXY_FWMARK, "table", "tachyon"]),
        (
            false,
            &["fwmark", ROUTER_TPROXY_FWMARK_MASKED, "table", "tachyon"],
        ),
        (
            true,
            &["fwmark", TPROXY_FWMARK, "table", TPROXY_ROUTE_TABLE],
        ),
        (
            true,
            &["fwmark", TPROXY_FWMARK_MASKED, "table", TPROXY_ROUTE_TABLE],
        ),
        (
            true,
            &["fwmark", LEGACY_TPROXY_FWMARK, "table", TPROXY_ROUTE_TABLE],
        ),
        (
            true,
            &[
                "fwmark",
                LEGACY_TPROXY_FWMARK_MASKED,
                "table",
                TPROXY_ROUTE_TABLE,
            ],
        ),
        (
            true,
            &["fwmark", ROUTER_TPROXY_FWMARK, "table", TPROXY_ROUTE_TABLE],
        ),
        (
            true,
            &[
                "fwmark",
                ROUTER_TPROXY_FWMARK_MASKED,
                "table",
                TPROXY_ROUTE_TABLE,
            ],
        ),
        (true, &["fwmark", TPROXY_FWMARK, "table", "tachyon"]),
        (true, &["fwmark", TPROXY_FWMARK_MASKED, "table", "tachyon"]),
        (true, &["fwmark", LEGACY_TPROXY_FWMARK, "table", "tachyon"]),
        (
            true,
            &["fwmark", LEGACY_TPROXY_FWMARK_MASKED, "table", "tachyon"],
        ),
        (true, &["fwmark", ROUTER_TPROXY_FWMARK, "table", "tachyon"]),
        (
            true,
            &["fwmark", ROUTER_TPROXY_FWMARK_MASKED, "table", "tachyon"],
        ),
    ]
}

async fn flush_tproxy_route_table_family(ipv6: bool) {
    let mut r_100 = Vec::new();
    let mut r_tachyon = Vec::new();
    if ipv6 {
        r_100.push("-6");
        r_tachyon.push("-6");
    }
    r_100.extend(["route", "flush", "table", TPROXY_ROUTE_TABLE]);
    r_tachyon.extend(["route", "flush", "table", "tachyon"]);
    let _ = tokio_ip_command()
        .args(&r_100)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
    let _ = tokio_ip_command()
        .args(&r_tachyon)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
}

fn spec_is_legacy_tproxy_mark(args: &[&str]) -> bool {
    args.iter()
        .any(|&a| a == LEGACY_TPROXY_FWMARK || a == LEGACY_TPROXY_FWMARK_MASKED)
}

pub(crate) async fn read_ip_rules_stdout(ipv6: bool) -> Option<String> {
    let args: &[&str] = if ipv6 {
        &["-6", "rule", "show"]
    } else {
        &["rule", "show"]
    };
    run_ip_stdout_with_timeout(args, Duration::from_secs(3)).await
}

pub(crate) const FAKEIP_V6_ROUTES_STATE_FILE: &str = "fakeip-v6-routes.state";

pub(crate) fn default_fakeip_v6_state_path() -> std::path::PathBuf {
    crate::platform::paths()
        .runtime_tmpfs_dir
        .join(FAKEIP_V6_ROUTES_STATE_FILE)
}

fn canonical_ipv6_cidr(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some((addr_s, prefix_s)) = trimmed.split_once('/')
        && let Ok(addr) = addr_s.parse::<std::net::Ipv6Addr>()
        && let Ok(prefix) = prefix_s.parse::<u8>()
        && prefix <= 128
    {
        let mask = if prefix == 0 {
            0u128
        } else {
            u128::MAX << (128 - u32::from(prefix))
        };
        let masked = std::net::Ipv6Addr::from(u128::from(addr) & mask);
        return format!("{masked}/{prefix}");
    }
    if let Ok(addr) = trimmed.parse::<std::net::Ipv6Addr>() {
        return format!("{addr}/128");
    }
    trimmed.to_ascii_lowercase()
}

pub(crate) fn read_fakeip_v6_state_file(
    path: &std::path::Path,
) -> anyhow::Result<std::collections::BTreeSet<String>> {
    match std::fs::read_to_string(path) {
        Ok(content) => Ok(content
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(canonical_ipv6_cidr)
            .collect()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            Ok(std::collections::BTreeSet::new())
        }
        Err(err) => anyhow::bail!(
            "failed to read FakeIP IPv6 route state file {}: {err}",
            path.display()
        ),
    }
}

pub(crate) fn fakeip_v6_state_file_has_entries(path: &std::path::Path) -> bool {
    match read_fakeip_v6_state_file(path) {
        Ok(set) => !set.is_empty(),
        Err(_) => true,
    }
}

fn write_fakeip_v6_state_file(
    path: &std::path::Path,
    cidrs: &std::collections::BTreeSet<String>,
) -> anyhow::Result<()> {
    if cidrs.is_empty() {
        return match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => anyhow::bail!(
                "failed to remove FakeIP IPv6 route state file {}: {err}",
                path.display()
            ),
        };
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| {
            anyhow::anyhow!(
                "failed to create directory {} for FakeIP IPv6 route state file: {err}",
                parent.display()
            )
        })?;
    }
    let body: String = cidrs.iter().map(|c| format!("{c}\n")).collect();
    static TMP_SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(FAKEIP_V6_ROUTES_STATE_FILE);
    let tmp = path.with_file_name(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));
    std::fs::write(&tmp, &body).map_err(|err| {
        anyhow::anyhow!(
            "failed to write temp FakeIP IPv6 route state file {}: {err}",
            tmp.display()
        )
    })?;
    std::fs::rename(&tmp, path).map_err(|err| {
        let _ = std::fs::remove_file(&tmp);
        anyhow::anyhow!(
            "failed to atomically replace FakeIP IPv6 route state file {}: {err}",
            path.display()
        )
    })?;
    Ok(())
}

pub(crate) fn record_applied_fakeip_v6_cidr_at(
    state_path: &std::path::Path,
    cidr: &str,
) -> anyhow::Result<()> {
    let trimmed = cidr.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let mut set = read_fakeip_v6_state_file(state_path)?;
    set.insert(canonical_ipv6_cidr(trimmed));
    write_fakeip_v6_state_file(state_path, &set)
}

pub(crate) fn collect_stale_fakeip_v6_cidrs(
    current_cidr_opt: Option<&str>,
    tracked_cidrs: &[String],
    keep_cidr_opt: Option<&str>,
) -> Vec<String> {
    let mut cidrs = Vec::new();
    let keep_canon = keep_cidr_opt
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(canonical_ipv6_cidr);
    let mut push_unique = |raw: &str| {
        let t = raw.trim();
        if t.is_empty() {
            return;
        }
        let canon = canonical_ipv6_cidr(t);
        if keep_canon.as_deref() == Some(canon.as_str()) {
            return;
        }
        if !cidrs
            .iter()
            .any(|c: &String| canonical_ipv6_cidr(c) == canon)
        {
            cidrs.push(canon);
        }
    };
    push_unique(crate::store::DEFAULT_FAKEIP_V6);
    push_unique(crate::store::LEGACY_FAKEIP_V6);
    if let Some(cur) = current_cidr_opt {
        push_unique(cur);
    }
    for prev in tracked_cidrs {
        push_unique(prev);
    }
    cidrs
}

fn route_show_lo_contains_cidr(route_out: &str, cidr: &str) -> bool {
    let target = canonical_ipv6_cidr(cidr);
    route_out.lines().any(|raw| {
        let mut toks = raw.split_whitespace();
        let Some(first) = toks.next() else {
            return false;
        };
        let dst = if first.eq_ignore_ascii_case("unicast") {
            toks.next().unwrap_or("")
        } else {
            first
        };
        canonical_ipv6_cidr(dst) == target
    })
}

pub(crate) async fn cleanup_stale_fakeip_v6_routes_with_runner_at<D, DFut, S, SFut>(
    state_path: &std::path::Path,
    current_cidr_opt: Option<&str>,
    keep_cidr_opt: Option<&str>,
    mut del_route: D,
    read_lo_routes: S,
) -> anyhow::Result<()>
where
    D: FnMut(&str) -> DFut,
    DFut: std::future::Future<Output = ()>,
    S: FnOnce() -> SFut,
    SFut: std::future::Future<Output = Option<String>>,
{
    let tracked: Vec<String> = read_fakeip_v6_state_file(state_path)?.into_iter().collect();
    let cidrs = collect_stale_fakeip_v6_cidrs(current_cidr_opt, &tracked, keep_cidr_opt);
    if !cidrs.is_empty() {
        for cidr in &cidrs {
            del_route(cidr).await;
        }
        let Some(lo_routes) = read_lo_routes().await else {
            anyhow::bail!(
                "failed to verify `ip -6 route show dev lo` after stale FakeIP route cleanup"
            );
        };
        for cidr in &cidrs {
            if route_show_lo_contains_cidr(&lo_routes, cidr) {
                anyhow::bail!(
                    "stale IPv6 FakeIP route `{cidr} dev lo` still present after cleanup"
                );
            }
        }
    }
    let mut next_set = std::collections::BTreeSet::new();
    if let Some(keep) = keep_cidr_opt.map(str::trim).filter(|s| !s.is_empty()) {
        next_set.insert(canonical_ipv6_cidr(keep));
    }
    write_fakeip_v6_state_file(state_path, &next_set)
}

/// Remove stale IPv6 FakeIP `dev lo` routes (covering default `fc00::/18`, current config CIDR,
/// and any previously applied custom CIDRs persisted across processes in `state_path`) and
/// verify via `ip -6 route show dev lo` that none remain before pruning `state_path`.
pub(crate) async fn cleanup_stale_fakeip_v6_routes_checked_at(
    state_path: &std::path::Path,
    current_cidr_opt: Option<&str>,
    keep_cidr_opt: Option<&str>,
) -> anyhow::Result<()> {
    cleanup_stale_fakeip_v6_routes_with_runner_at(
        state_path,
        current_cidr_opt,
        keep_cidr_opt,
        |cidr| {
            let owned = cidr.to_string();
            async move {
                let _ = tokio_ip_command()
                    .args(["-6", "route", "del", &owned, "dev", "lo"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .await;
            }
        },
        || {
            run_ip_stdout_with_timeout(
                &["-6", "route", "show", "dev", "lo"],
                Duration::from_secs(3),
            )
        },
    )
    .await
}

pub(crate) async fn cleanup_stale_fakeip_v6_routes_best_effort_at(
    state_path: &std::path::Path,
    current_cidr_opt: Option<&str>,
) {
    let tracked: Vec<String> = read_fakeip_v6_state_file(state_path)
        .unwrap_or_default()
        .into_iter()
        .collect();
    let del_cidrs = collect_stale_fakeip_v6_cidrs(current_cidr_opt, &tracked, None);
    for cidr in &del_cidrs {
        let _ = tokio_ip_command()
            .args(["-6", "route", "del", cidr, "dev", "lo"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
    if let Some(lo_routes) = run_ip_stdout_with_timeout(
        &["-6", "route", "show", "dev", "lo"],
        Duration::from_secs(3),
    )
    .await
        && let Ok(mut on_disk) = read_fakeip_v6_state_file(state_path)
    {
        for cidr in &del_cidrs {
            if !route_show_lo_contains_cidr(&lo_routes, cidr) {
                on_disk.remove(&canonical_ipv6_cidr(cidr));
            }
        }
        let _ = write_fakeip_v6_state_file(state_path, &on_disk);
    }
}

pub(crate) async fn verify_no_legacy_tproxy_rpdb_conflict_with<S, SFut>(
    ipv6: bool,
    read_rules: S,
) -> anyhow::Result<()>
where
    S: FnOnce() -> SFut,
    SFut: std::future::Future<Output = Option<String>>,
{
    let fam = if ipv6 { "IPv6" } else { "IPv4" };
    let Some(out) = read_rules().await else {
        anyhow::bail!("failed to verify {fam} RPDB state after legacy 0x04000000 rule cleanup");
    };
    if has_legacy_tproxy_rpdb_conflict(&out) {
        anyhow::bail!(
            "legacy 0x04000000 {fam} TProxy RPDB rule still present after Phase-3 cleanup (issue #770)"
        );
    }
    Ok(())
}

/// Phase-3 cleanup: remove legacy `0x04000000` TProxy RPDB rules and any leftover TUN guard
/// for one address family AFTER `*mangle` has atomically flipped to `0x20000000`, then
/// verify that no legacy `0x04000000` rule remains in the kernel RPDB.
pub(crate) async fn cleanup_legacy_fwmark_policy_rules_checked(ipv6: bool) -> anyhow::Result<()> {
    for &(spec_v6, args) in legacy_policy_cleanup_specs() {
        if spec_v6 == ipv6 && spec_is_legacy_tproxy_mark(args) {
            del_ip_rule_all(ipv6, args).await;
        }
    }
    tun_guard_clear_family(ipv6).await;
    verify_no_legacy_tproxy_rpdb_conflict_with(ipv6, || read_ip_rules_stdout(ipv6)).await
}

pub(crate) async fn cleanup_policy_rules_v4() {
    for &(ipv6, args) in legacy_policy_cleanup_specs() {
        if !ipv6 {
            del_ip_rule_all(false, args).await;
        }
    }
    let _ = tokio_ip_command()
        .args([
            "route",
            "del",
            "local",
            "0.0.0.0/0",
            "dev",
            "lo",
            "table",
            TPROXY_ROUTE_TABLE,
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
    flush_tproxy_route_table_family(false).await;
    tun_guard_clear_family(false).await;
}

pub(crate) async fn cleanup_policy_rules_v6_without_fakeip_routes() {
    LAST_TPROXY_IPV6_APPLIED.store(false, std::sync::atomic::Ordering::Relaxed);
    for &(ipv6, args) in legacy_policy_cleanup_specs() {
        if ipv6 {
            del_ip_rule_all(true, args).await;
        }
    }
    let _ = tokio_ip_command()
        .args([
            "-6",
            "route",
            "del",
            "local",
            "::/0",
            "dev",
            "lo",
            "table",
            TPROXY_ROUTE_TABLE,
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
    flush_tproxy_route_table_family(true).await;
    tun_guard_clear_family(true).await;
}

pub(crate) async fn cleanup_policy_rules_v6(fakeip_v6_cidr_opt: Option<&str>) {
    cleanup_policy_rules_v6_without_fakeip_routes().await;
    let state_path = default_fakeip_v6_state_path();
    cleanup_stale_fakeip_v6_routes_best_effort_at(&state_path, fakeip_v6_cidr_opt).await;
}

pub(crate) async fn cleanup_policy_rules_for(fakeip_v6_cidr_opt: Option<&str>) {
    cleanup_policy_rules_v4().await;
    cleanup_policy_rules_v6(fakeip_v6_cidr_opt).await;
}

pub(crate) async fn cleanup_policy_rules() {
    cleanup_policy_rules_for(None).await;
}

pub(crate) async fn ensure_bridge_netfilter_disabled() {
    #[cfg(target_os = "linux")]
    {
        for sysctl_key in [
            "net.bridge.bridge-nf-call-iptables=0",
            "net.bridge.bridge-nf-call-ip6tables=0",
        ] {
            let _ = Command::new("sysctl")
                .args(["-w", sysctl_key])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await;
        }
    }
}

async fn apply_nft_stdin(ruleset: &str) -> anyhow::Result<()> {
    let mut child = Command::new("nft")
        .arg("-f")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take()
        && let Err(write_err) = stdin.write_all(ruleset.as_bytes()).await
    {
        drop(stdin);
        let _ = child.kill().await;
        let _ = child.wait().await;
        return Err(write_err.into());
    }
    let out = child.wait_with_output().await?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!("nft apply failed: {}", err.trim());
    }
    Ok(())
}

fn parse_ipv4_range_token(tok: &str) -> Option<(u32, u32)> {
    let s = tok.trim().trim_end_matches(',').trim();
    if s.is_empty() {
        return None;
    }
    if let Some((ip_str, pfx_str)) = s.split_once('/') {
        let ip: std::net::Ipv4Addr = ip_str.trim().parse().ok()?;
        let pfx: u32 = pfx_str.trim().parse().ok()?;
        if pfx > 32 {
            return None;
        }
        if pfx == 0 {
            return Some((0, u32::MAX));
        }
        let mask = !0u32 << (32 - pfx);
        let lo = u32::from(ip) & mask;
        let hi = lo | !mask;
        return Some((lo, hi));
    }
    if let Some((a_str, b_str)) = s.split_once('-') {
        let a: std::net::Ipv4Addr = a_str.trim().parse().ok()?;
        let b: std::net::Ipv4Addr = b_str.trim().parse().ok()?;
        let (au, bu) = (u32::from(a), u32::from(b));
        return Some(if au <= bu { (au, bu) } else { (bu, au) });
    }
    let ip: std::net::Ipv4Addr = s.parse().ok()?;
    let u = u32::from(ip);
    Some((u, u))
}

fn canonicalize_ipv4_intervals(items: &[String]) -> Vec<(u32, u32)> {
    let mut intervals: Vec<(u32, u32)> = items
        .iter()
        .filter_map(|t| parse_ipv4_range_token(t))
        .collect();
    if intervals.is_empty() {
        return intervals;
    }
    intervals.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::with_capacity(intervals.len());
    for (a, b) in intervals {
        if let Some(last) = merged.last_mut()
            && last.1.saturating_add(1) >= a
        {
            if b > last.1 {
                last.1 = b;
            }
            continue;
        }
        merged.push((a, b));
    }
    merged
}

pub(crate) fn compute_ipv4_set_delta(
    current: &[String],
    desired: &[String],
) -> (Vec<String>, Vec<String>) {
    let cur = canonicalize_ipv4_intervals(current);
    let des = canonicalize_ipv4_intervals(desired);
    let mut to_delete = Vec::new();
    let mut to_add = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < cur.len() && j < des.len() {
        match cur[i].cmp(&des[j]) {
            std::cmp::Ordering::Equal => {
                i += 1;
                j += 1;
            }
            std::cmp::Ordering::Less => {
                to_delete.push(format_ipv4_interval_or_cidr(cur[i].0, cur[i].1));
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                to_add.push(format_ipv4_interval_or_cidr(des[j].0, des[j].1));
                j += 1;
            }
        }
    }
    while i < cur.len() {
        to_delete.push(format_ipv4_interval_or_cidr(cur[i].0, cur[i].1));
        i += 1;
    }
    while j < des.len() {
        to_add.push(format_ipv4_interval_or_cidr(des[j].0, des[j].1));
        j += 1;
    }
    (to_delete, to_add)
}

pub(crate) fn compile_nft_set_delta_script(
    table: &str,
    set_name: &str,
    to_delete: &[String],
    to_add: &[String],
    chunk_size: usize,
) -> Option<String> {
    if to_delete.is_empty() && to_add.is_empty() {
        return None;
    }
    let step = chunk_size.max(1);
    let mut script = String::new();
    for chunk in to_delete.chunks(step) {
        let _ = writeln!(
            script,
            "delete element inet {table} {set_name} {{ {} }}",
            chunk.join(", ")
        );
    }
    for chunk in to_add.chunks(step) {
        let _ = writeln!(
            script,
            "add element inet {table} {set_name} {{ {} }}",
            chunk.join(", ")
        );
    }
    Some(script)
}

pub(crate) fn extract_nft_set_elements_from_listing(listing: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Some(elem_idx) = listing.find("elements") else {
        return out;
    };
    let rest = &listing[elem_idx..];
    let Some(open_rel) = rest.find('{') else {
        return out;
    };
    let after_open = &rest[open_rel + 1..];
    let Some(close_rel) = after_open.find('}') else {
        return out;
    };
    let inner = &after_open[..close_rel];
    for raw in inner.split(',') {
        let tok = raw.trim();
        if !tok.is_empty() {
            out.push(tok.to_string());
        }
    }
    out
}

fn find_selective_v4_elements_span(ruleset: &str) -> Option<(usize, usize)> {
    let set_start = ruleset.find("set selective_dst_v4 {")?;
    let set_body = &ruleset[set_start..];
    let elem_rel = set_body.find("elements = {")?;
    let open_brace = set_start + elem_rel + "elements = {".len();
    let close_rel = ruleset[open_brace..].find('}')?;
    Some((open_brace, open_brace + close_rel))
}

pub(crate) fn nft_ruleset_skeleton_without_selective_v4(ruleset: &str) -> String {
    if let Some((start, end)) = find_selective_v4_elements_span(ruleset) {
        format!(
            "{}__SELECTIVE_DST_V4_ELEMENTS__{}",
            &ruleset[..start],
            &ruleset[end..]
        )
    } else {
        ruleset.to_string()
    }
}

// A socket cgroupv2 expression resolves a path to a kernel cgroup ID when
// nft installs the rule. A recreated cgroup can have the same path and a new
// ID, so a textual skeleton match cannot justify a selective-set-only update.
fn nft_set_delta_eligible(cached: Option<&str>, desired_skeleton: &str) -> bool {
    cached == Some(desired_skeleton) && !desired_skeleton.contains("socket cgroupv2")
}

pub(crate) fn extract_selective_v4_elements_from_ruleset(ruleset: &str) -> Option<Vec<String>> {
    let (start, end) = find_selective_v4_elements_span(ruleset)?;
    let inner = &ruleset[start..end];
    Some(
        inner
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect(),
    )
}

async fn read_live_nft_set_elements(table: &str, set_name: &str) -> Option<Vec<String>> {
    let mut cmd = Command::new("nft");
    cmd.args(["list", "set", "inet", table, set_name])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let out = tokio::time::timeout(Duration::from_secs(5), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let listing = String::from_utf8_lossy(&out.stdout);
    Some(extract_nft_set_elements_from_listing(&listing))
}

fn format_ifname_set_literal(interfaces: &[String]) -> String {
    let quoted: Vec<String> = interfaces.iter().map(|i| format!("\"{i}\"")).collect();
    format!("{{ {} }}", quoted.join(", "))
}

pub fn kill_switch_source_interfaces(settings: &GlobalSettings) -> Vec<String> {
    let mut out = Vec::new();
    for raw in &settings.source_network_interfaces {
        let name = raw.trim();
        if !name.is_empty()
            && name.len() <= 15
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '@' | '-'))
            && !out.iter().any(|existing| existing == name)
        {
            out.push(name.to_string());
        }
    }
    if out.is_empty() {
        out.push(crate::platform::detect_default_lan_iface());
    }
    out
}

/// Explain why automatic direct WAN / direct DNS fallback is vetoed (`Some(reason)`),
/// or `None` when automatic direct fallback is permitted.
pub fn direct_fallback_veto(store: &RouterStoreData) -> Option<String> {
    if !store.settings.emergency_direct_bypass {
        return Some("emergency_direct_bypass=0".to_string());
    }
    let names: Vec<&str> = store
        .sections
        .iter()
        .filter(|s| crate::store::is_fail_closed_section(s))
        .map(|s| s.id.as_str())
        .collect();
    if names.is_empty() {
        None
    } else {
        Some(format!("fail_policy=block: {}", names.join(", ")))
    }
}

#[cfg(test)]
pub fn compile_kill_switch_ruleset(interfaces: &[String]) -> String {
    compile_kill_switch_ruleset_with_mode(interfaces, false)
}

pub fn compile_kill_switch_ruleset_with_mode(
    interfaces: &[String],
    allow_established_direct: bool,
) -> String {
    let owned;
    let effective = if interfaces.is_empty() {
        owned = vec![crate::platform::detect_default_lan_iface()];
        owned.as_slice()
    } else {
        interfaces
    };
    let set = format_ifname_set_literal(effective);
    let established_direct_accept = if allow_established_direct {
        format!(
            "add rule inet {KILL_SWITCH_TABLE} forward iifname {set} oifname != {set} ct state established,related ct mark & {CT_TPROXY_MARK} == 0 accept\n"
        )
    } else {
        String::new()
    };
    format!(
        "table inet {KILL_SWITCH_TABLE} {{\n\
\tset {KILL_SWITCH_GATE_SET} {{\n\
\t\ttype ifname\n\
\t}}\n\
\tchain forward {{\n\
\t\ttype filter hook forward priority -200; policy accept;\n\
\t}}\n\
\tchain input {{\n\
\t\ttype filter hook input priority -200; policy accept;\n\
\t}}\n\
}}\n\
flush chain inet {KILL_SWITCH_TABLE} forward\n\
{established_direct_accept}\
add rule inet {KILL_SWITCH_TABLE} forward iifname {set} oifname != {set} iifname != @{KILL_SWITCH_GATE_SET} counter drop comment \"tachyon fail-closed kill-switch\"\n\
flush chain inet {KILL_SWITCH_TABLE} input\n\
add rule inet {KILL_SWITCH_TABLE} input iifname {set} meta l4proto {{ tcp, udp }} th dport {{ 53, 853 }} iifname != @{KILL_SWITCH_GATE_SET} counter drop comment \"tachyon fail-closed kill-switch dns\"\n"
    )
}

fn fw4_include_root() -> PathBuf {
    std::env::var("TACHYON_FW4_INCLUDE_ROOT")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_FW4_INCLUDE_ROOT))
}

fn fw4_include_paths() -> (PathBuf, PathBuf) {
    let root = fw4_include_root();
    let file = root.join("ruleset-post").join(KILL_SWITCH_INCLUDE_FILE);
    (root, file)
}

pub fn fw4_flow_offload_include_path() -> PathBuf {
    fw4_include_root()
        .join("ruleset-post")
        .join(FLOW_OFFLOAD_INCLUDE_FILE)
}

pub fn fw4_flow_offload_legacy_include_path() -> PathBuf {
    fw4_include_root()
        .join("chain-pre")
        .join("forward")
        .join(FLOW_OFFLOAD_INCLUDE_FILE)
}

pub fn fw4_tproxy_input_include_path() -> PathBuf {
    fw4_include_root()
        .join("ruleset-post")
        .join(TPROXY_INPUT_INCLUDE_FILE)
}

fn compile_fw4_flow_offload_guard_rules(store: &RouterStoreData, ipv6_active: bool) -> Vec<String> {
    let comment = "\"Tachyon: skip flow offload\"";
    let mut rules = vec![
        format!(
            "meta mark & {TPROXY_FWMARK} != 0 ct state established,related accept comment {comment}"
        ),
        format!(
            "meta mark & {ROUTER_TPROXY_FWMARK} != 0 ct state established,related accept comment {comment}"
        ),
        format!(
            "meta mark & {BYPASS_FWMARK} != 0 ct state established,related accept comment {comment}"
        ),
    ];
    if store.settings.proxy_mode == "tun" {
        rules.push(format!(
            "meta mark & 0x00002022 != 0 ct state established,related accept comment {comment}"
        ));
    }

    if store.settings.fakeip_enabled {
        let fakeip4 = if store.settings.fakeip_inet4_range.trim().is_empty() {
            "198.18.0.0/15"
        } else {
            store.settings.fakeip_inet4_range.trim()
        };
        rules.push(format!(
            "ip daddr {fakeip4} ct state established,related accept comment {comment}"
        ));
        rules.push(format!(
            "ip saddr {fakeip4} ct state established,related accept comment {comment}"
        ));
        if ipv6_active {
            let fakeip6 = if store.settings.fakeip_inet6_range.trim().is_empty() {
                crate::store::DEFAULT_FAKEIP_V6
            } else {
                store.settings.fakeip_inet6_range.trim()
            };
            rules.push(format!(
                "ip6 daddr {fakeip6} ct state established,related accept comment {comment}"
            ));
            rules.push(format!(
                "ip6 saddr {fakeip6} ct state established,related accept comment {comment}"
            ));
        }
    }

    rules.push(format!(
        "meta l4proto {{ tcp, udp }} th dport 53 ct state established,related accept comment {comment}"
    ));
    rules.push(format!(
        "meta l4proto {{ tcp, udp }} th sport 53 ct state established,related accept comment {comment}"
    ));

    if store.settings.proxy_mode == "tun" {
        let tun_if = sanitize_iface_name(&store.settings.tun_interface)
            .unwrap_or_else(|| "tun0".to_string());
        rules.push(format!(
            "iifname \"{tun_if}\" ct state established,related accept comment {comment}"
        ));
        rules.push(format!(
            "oifname \"{tun_if}\" ct state established,related accept comment {comment}"
        ));
    }

    rules
}

pub fn compile_fw4_flow_offload_guard(store: &RouterStoreData, ipv6_active: bool) -> String {
    let rules = compile_fw4_flow_offload_guard_rules(store, ipv6_active);
    let mut out = String::from("# Managed by Tachyon - do not edit manually\n");
    // Reverse order because `ruleset-post` runs `insert rule` at chain index 0 sequentially.
    for rule in rules.into_iter().rev() {
        let _ = writeln!(out, "insert rule inet fw4 forward {rule}");
    }
    out
}

/// TPROXY keeps `TPROXY_FWMARK` on locally delivered packets, so they also traverse fw4's
/// `input` chain where `input_guest` / `input_iot` apply the zone `reject` policy and drop
/// the flow before the local tproxy listener sees it. An accept in our own table does not
/// help: `accept` in an earlier base chain does not stop later base chains at the same hook.
/// Inserting at index 0 of `inet fw4 input` runs before the zone jumps.
fn fw4_tproxy_input_guard_rule(store: &RouterStoreData) -> Option<String> {
    if !matches!(store.settings.proxy_mode.as_str(), "tproxy" | "ebpf") {
        return None;
    }
    Some(format!(
        "meta mark & {TPROXY_FWMARK} == {TPROXY_FWMARK} meta l4proto {{ tcp, udp }} counter accept comment \"{TPROXY_INPUT_COMMENT}\""
    ))
}

pub fn compile_fw4_tproxy_input_guard(store: &RouterStoreData) -> String {
    let mut out = String::from("# Managed by Tachyon - do not edit manually\n");
    if let Some(rule) = fw4_tproxy_input_guard_rule(store) {
        let _ = writeln!(out, "insert rule inet fw4 input {rule}");
    }
    out
}

fn fw4_tproxy_input_guard_line_matches_current(line: &str) -> bool {
    let guard = format!("comment \"{TPROXY_INPUT_COMMENT}\"");
    if !line.contains(&guard) {
        return false;
    }
    let expr = line
        .split(" # handle ")
        .next()
        .unwrap_or(line)
        .split(" comment ")
        .next()
        .unwrap_or(line)
        .trim()
        .trim_end_matches(';')
        .to_ascii_lowercase();
    let expected_mark = TPROXY_FWMARK
        .trim_start_matches("0x")
        .trim_start_matches('0');
    let words: Vec<&str> = expr.split_whitespace().collect();
    let has_mark_expr = words.windows(6).any(|w| {
        w[0] == "meta"
            && w[1] == "mark"
            && w[2] == "&"
            && w[4] == "=="
            && w[3].trim_start_matches("0x").trim_start_matches('0') == expected_mark
            && w[5].trim_start_matches("0x").trim_start_matches('0') == expected_mark
    });
    has_mark_expr && words.contains(&"accept")
}

pub fn fw4_tproxy_input_guard_leads_input_chain(listing: &str) -> bool {
    let mut in_chain = false;
    for line in listing.lines() {
        let line = line.trim();
        if line.starts_with("chain input {") {
            in_chain = true;
            continue;
        }
        if !in_chain || line.is_empty() || line.starts_with("type ") || line.starts_with('#') {
            continue;
        }
        if line == "}" {
            return false;
        }
        return fw4_tproxy_input_guard_line_matches_current(line);
    }
    false
}

pub fn fw4_forward_guard_ordered_before_offload(
    listing: &str,
    store: &RouterStoreData,
    ipv6_active: bool,
) -> bool {
    const GUARD_COMMENT: &str = "comment \"Tachyon: skip flow offload\"";

    // Handles, a trailing semicolon, and the spelling of the zero mark differ
    // between the generator and nft's canonical listing.
    fn rule_words(line: &str) -> impl Iterator<Item = &str> {
        line.trim()
            .trim_end_matches(';')
            .split_whitespace()
            .map(|word| if word == "0x00000000" { "0" } else { word })
    }

    let mut after_offload = false;
    let mut guards = listing
        .lines()
        .filter_map(|line| {
            let rule = line.split(" # handle ").next()?.trim();
            let expression = rule.split(" comment ").next()?;
            let mut words = expression.split_whitespace();
            if words.any(|word| word == "flow")
                && matches!(words.next(), Some("add" | "offload"))
                && words.next().is_some_and(|table| table.starts_with('@'))
            {
                after_offload = true;
            }
            rule.trim_end_matches(';')
                .ends_with(GUARD_COMMENT)
                .then_some((rule, after_offload))
        })
        .collect::<Vec<_>>();
    if !after_offload {
        return true;
    }

    let expected = compile_fw4_flow_offload_guard_rules(store, ipv6_active);
    for expected_rule in &expected {
        let Some(index) = guards.iter().position(|(rule, after)| {
            if *after {
                return false;
            }
            let mut actual = rule_words(rule);
            rule_words(expected_rule).all(|expected| {
                actual.next().is_some_and(|word| {
                    word == expected
                        || (expected.contains('/')
                            && crate::store::mask_cidr(expected).is_some_and(|net| {
                                crate::store::mask_cidr(word).as_deref() == Some(net.as_str())
                            }))
                })
            }) && actual.next().is_none()
        }) else {
            return false;
        };
        guards.swap_remove(index);
    }
    guards.is_empty()
}

fn collect_fw4_rule_handles(listing: &str, comment: &str) -> Vec<String> {
    let mut handles = Vec::new();
    for line in listing.lines() {
        if !line.contains(comment) {
            continue;
        }
        if let Some((_, rest)) = line.split_once("# handle ") {
            let digits: String = rest
                .trim_start()
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if !digits.is_empty() {
                handles.push(digits);
            }
        }
    }
    handles
}

fn collect_fw4_flow_offload_handles(listing: &str) -> Vec<String> {
    collect_fw4_rule_handles(listing, "Tachyon: skip flow offload")
}

async fn read_fw4_chain_listing(chain: &str) -> Option<String> {
    if cfg!(not(target_os = "linux")) {
        return None;
    }
    let out = tokio::time::timeout(
        Duration::from_secs(3),
        Command::new("nft")
            .args(["-a", "list", "chain", "inet", "fw4", chain])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if text.contains(&format!("chain {chain} {{")) {
        Some(text)
    } else {
        None
    }
}

pub(crate) async fn read_fw4_forward_chain_listing() -> Option<String> {
    read_fw4_chain_listing("forward").await
}

async fn read_fw4_input_chain_listing() -> Option<String> {
    read_fw4_chain_listing("input").await
}

pub(crate) fn build_fw4_flow_offload_guard_sync_batch(
    listing: &str,
    store: &RouterStoreData,
    ipv6_active: bool,
) -> Option<String> {
    if fw4_forward_guard_ordered_before_offload(listing, store, ipv6_active) {
        return None;
    }
    let mut batch = String::new();
    for h in collect_fw4_flow_offload_handles(listing) {
        let _ = writeln!(batch, "delete rule inet fw4 forward handle {h}");
    }
    for rule in compile_fw4_flow_offload_guard_rules(store, ipv6_active)
        .into_iter()
        .rev()
    {
        let _ = writeln!(batch, "insert rule inet fw4 forward {rule}");
    }
    (!batch.is_empty()).then_some(batch)
}

pub async fn sync_fw4_flow_offload_guard(store: &RouterStoreData) {
    let wan6_cache = tokio::task::spawn_blocking(crate::store::probe_wan6_runtime_state)
        .await
        .ok()
        .unwrap_or_default();
    let ipv6_state =
        crate::store::resolve_effective_ipv6_state(&store.settings, wan6_cache.wan6_available);
    let ipv6_active = ipv6_state.is_active();
    let include_path = fw4_flow_offload_include_path();
    let root_configured = std::env::var("TACHYON_FW4_INCLUDE_ROOT")
        .ok()
        .is_some_and(|s| !s.trim().is_empty());
    if root_configured || Path::new(DEFAULT_FW4_INCLUDE_ROOT).exists() {
        let _ = std::fs::remove_file(fw4_flow_offload_legacy_include_path());
        if let Some(parent) = include_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let content = compile_fw4_flow_offload_guard(store, ipv6_active);
        if let Err(e) = crypto_gen::write_file_if_changed(&include_path, content.as_bytes()) {
            eprintln!("[tachyon] failed to persist flow offload guard include: {e:#}");
        }
    }
    if let Some(listing) = read_fw4_forward_chain_listing().await
        && let Some(batch) = build_fw4_flow_offload_guard_sync_batch(&listing, store, ipv6_active)
    {
        let _ = run_nft_quiet(&["-f", "-"], Some(&batch)).await;
    }
}

pub async fn remove_fw4_flow_offload_guard() {
    let _ = std::fs::remove_file(fw4_flow_offload_include_path());
    let _ = std::fs::remove_file(fw4_flow_offload_legacy_include_path());
    if let Some(listing) = read_fw4_forward_chain_listing().await {
        let mut batch = String::new();
        for h in collect_fw4_flow_offload_handles(&listing) {
            let _ = writeln!(batch, "delete rule inet fw4 forward handle {h}");
        }
        if !batch.is_empty() {
            let _ = run_nft_quiet(&["-f", "-"], Some(&batch)).await;
        }
    }
}

pub async fn sync_fw4_tproxy_input_guard(store: &RouterStoreData) {
    if cfg!(not(target_os = "linux")) {
        return;
    }
    let rule = fw4_tproxy_input_guard_rule(store);
    let include_path = fw4_tproxy_input_include_path();
    let root_configured = std::env::var("TACHYON_FW4_INCLUDE_ROOT")
        .ok()
        .is_some_and(|s| !s.trim().is_empty());
    if root_configured || Path::new(DEFAULT_FW4_INCLUDE_ROOT).exists() {
        if rule.is_some() {
            if let Some(parent) = include_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let content = compile_fw4_tproxy_input_guard(store);
            if let Err(e) = crypto_gen::write_file_if_changed(&include_path, content.as_bytes()) {
                eprintln!("[tachyon] failed to persist tproxy input guard include: {e:#}");
            }
        } else {
            let _ = std::fs::remove_file(&include_path);
        }
    }
    let Some(listing) = read_fw4_input_chain_listing().await else {
        return;
    };
    let handles = collect_fw4_rule_handles(&listing, TPROXY_INPUT_COMMENT);
    if rule.is_some() && handles.len() == 1 && fw4_tproxy_input_guard_leads_input_chain(&listing) {
        return;
    }
    if rule.is_none() && handles.is_empty() {
        return;
    }
    let mut batch = String::new();
    for h in handles {
        let _ = writeln!(batch, "delete rule inet fw4 input handle {h}");
    }
    if let Some(rule) = rule {
        let _ = writeln!(batch, "insert rule inet fw4 input {rule}");
    }
    let _ = run_nft_quiet(&["-f", "-"], Some(&batch)).await;
}

pub async fn remove_fw4_tproxy_input_guard() {
    let _ = std::fs::remove_file(fw4_tproxy_input_include_path());
    if let Some(listing) = read_fw4_input_chain_listing().await {
        let mut batch = String::new();
        for h in collect_fw4_rule_handles(&listing, TPROXY_INPUT_COMMENT) {
            let _ = writeln!(batch, "delete rule inet fw4 input handle {h}");
        }
        if !batch.is_empty() {
            let _ = run_nft_quiet(&["-f", "-"], Some(&batch)).await;
        }
    }
}

async fn run_nft_quiet(args: &[&str], stdin_data: Option<&str>) -> bool {
    let mut cmd = Command::new("nft");
    cmd.args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .stdin(if stdin_data.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    let Ok(mut child) = cmd.spawn() else {
        return false;
    };
    if let Some(payload) = stdin_data
        && let Some(mut stdin) = child.stdin.take()
        && stdin.write_all(payload.as_bytes()).await.is_err()
    {
        drop(stdin);
        let _ = child.kill().await;
        let _ = child.wait().await;
        return false;
    }
    child.wait().await.is_ok_and(|s| s.success())
}

pub(crate) fn sync_kill_switch_fw4_include(
    fw4_root: &Path,
    fw4_file: &Path,
    ruleset_text: &str,
    autostart_enabled: bool,
) -> bool {
    if !autostart_enabled {
        let _ = std::fs::remove_file(fw4_file);
        return true;
    }
    if fw4_root.exists() {
        if let Some(parent) = fw4_file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = crypto_gen::write_file_if_changed(fw4_file, ruleset_text.as_bytes()) {
            eprintln!("[tachyon] failed to persist kill-switch fw4 include: {e:#}");
            return false;
        }
    }
    true
}

async fn install_kill_switch_ruleset(store: &RouterStoreData) -> bool {
    if cfg!(not(target_os = "linux")) {
        return false;
    }
    let ifaces = kill_switch_source_interfaces(&store.settings);
    let text =
        compile_kill_switch_ruleset_with_mode(&ifaces, store.settings.emergency_direct_bypass);
    let ok = run_nft_quiet(&["-c", "-f", "-"], Some(&text)).await
        && run_nft_quiet(&["-f", "-"], Some(&text)).await;
    if ok {
        let (fw4_root, fw4_file) = fw4_include_paths();
        let autostart = crate::core_mgr::CoreManager::service_autostart_enabled();
        return sync_kill_switch_fw4_include(&fw4_root, &fw4_file, &text, autostart);
    }
    ok
}

pub async fn remove_kill_switch() {
    if crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables {
        crate::net_stack_iptables::remove_iptables_kill_switch().await;
        return;
    }
    tun_guard_clear().await;
    let (_, fw4_file) = fw4_include_paths();
    let _ = std::fs::remove_file(fw4_file);
    if cfg!(target_os = "linux")
        && run_nft_quiet(&["list", "table", "inet", KILL_SWITCH_TABLE], None).await
    {
        let _ = run_nft_quiet(&["delete", "table", "inet", KILL_SWITCH_TABLE], None).await;
    }
}

/// `true` when the legacy table exists and untracks sockets carrying `BYPASS_FWMARK`.
pub(crate) fn nft_text_has_legacy_bypass_notrack(text: &str) -> bool {
    text.contains("notrack") && text.contains("40000000")
}

/// Detect the runtime-only `inet tachyon_raw` notrack table left by older builds.
pub async fn legacy_bypass_notrack_active() -> bool {
    if cfg!(not(target_os = "linux"))
        || crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables
    {
        return false;
    }
    let Ok(out) = Command::new("nft")
        .args(["list", "table", "inet", LEGACY_BYPASS_NOTRACK_TABLE])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .await
    else {
        return false;
    };
    out.status.success()
        && nft_text_has_legacy_bypass_notrack(&String::from_utf8_lossy(&out.stdout))
}

/// Remove the legacy notrack table. Returns `true` only when it was actually deleted.
pub async fn purge_legacy_bypass_notrack() -> bool {
    if !legacy_bypass_notrack_active().await {
        return false;
    }
    run_nft_quiet(
        &["delete", "table", "inet", LEGACY_BYPASS_NOTRACK_TABLE],
        None,
    )
    .await
}

async fn tun_guard_clear_family(ipv6: bool) {
    if cfg!(not(target_os = "linux")) {
        return;
    }
    for pref in ["9499", "9500", "9501"] {
        del_ip_rule_all(ipv6, &["pref", pref]).await;
    }
}

async fn tun_guard_clear() {
    tun_guard_clear_family(false).await;
    tun_guard_clear_family(true).await;
}

async fn probe_local_dns_once(addr: &str) -> bool {
    const ROOT_A_QUERY: [u8; 17] = [
        0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
        0x00, 0x01,
    ];
    let bind_addr = if addr.starts_with('[') {
        "[::1]:0"
    } else {
        "127.0.0.1:0"
    };
    if let Ok(sock) = tokio::net::UdpSocket::bind(bind_addr).await
        && sock.connect(addr).await.is_ok()
        && sock.send(&ROOT_A_QUERY).await.is_ok()
    {
        let mut buf = [0u8; 512];
        if let Ok(Ok(n)) =
            tokio::time::timeout(Duration::from_millis(150), sock.recv(&mut buf)).await
            && n >= 12
        {
            return true;
        }
    }
    matches!(
        tokio::time::timeout(
            Duration::from_millis(150),
            tokio::net::TcpStream::connect(addr)
        )
        .await,
        Ok(Ok(_))
    )
}

pub(crate) async fn wait_local_dns_ready_at(addr: &str, max_wait: Duration) -> bool {
    let capped = max_wait.min(Duration::from_millis(1200));
    let deadline = tokio::time::Instant::now() + capped;
    loop {
        if probe_local_dns_once(addr).await {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(60)).await;
    }
}

pub(crate) async fn wait_local_dns_ready(store: &RouterStoreData, max_wait: Duration) -> bool {
    if cfg!(not(target_os = "linux")) {
        return true;
    }
    let addr = if crate::platform::is_entware() {
        let port = if store
            .settings
            .entware_dns_mode
            .trim()
            .eq_ignore_ascii_case("override")
        {
            53
        } else if store.settings.entware_dns_port > 0 {
            store.settings.entware_dns_port
        } else {
            1053
        };
        format!("127.0.0.1:{port}")
    } else {
        "127.0.0.42:53".to_string()
    };
    wait_local_dns_ready_at(&addr, max_wait).await
}

/// DNS RCODE for REFUSED (RFC 1035 §4.1.1).
pub(crate) const DNS_RCODE_REFUSED: u8 = 5;

/// Send a single standard UDP DNS A query for `domain` to `addr` and return the DNS RCODE
/// (`0` = NOERROR, `2` = SERVFAIL, `3` = NXDOMAIN, `5` = REFUSED), or `None` on timeout/I/O error.
pub(crate) async fn probe_dns_udp_rcode(addr: &str, domain: &str, timeout: Duration) -> Option<u8> {
    let clean = domain.trim().trim_end_matches('.');
    if clean.is_empty() || clean.len() > 253 {
        return None;
    }
    let mut pkt = Vec::with_capacity(clean.len() + 18);
    pkt.extend_from_slice(&[
        0x54, 0x43, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ]);
    for label in clean.split('.') {
        let bytes = label.as_bytes();
        if bytes.is_empty() || bytes.len() > 63 {
            return None;
        }
        pkt.push(bytes.len() as u8);
        pkt.extend_from_slice(bytes);
    }
    pkt.push(0x00);
    pkt.extend_from_slice(&[0x00, 0x01, 0x00, 0x01]);

    let bind_addr = if addr.starts_with('[') {
        "[::1]:0"
    } else {
        "127.0.0.1:0"
    };
    let sock = tokio::net::UdpSocket::bind(bind_addr).await.ok()?;
    sock.connect(addr).await.ok()?;
    tokio::time::timeout(timeout, sock.send(&pkt))
        .await
        .ok()?
        .ok()?;
    let mut resp = [0u8; 512];
    let n = tokio::time::timeout(timeout, sock.recv(&mut resp))
        .await
        .ok()?
        .ok()?;
    if n < 12 || resp[0] != 0x54 || resp[1] != 0x43 || (resp[2] & 0x80) == 0 {
        return None;
    }
    Some(resp[3] & 0x0f)
}

/// Returns true when the running `dnsmasq` process started before `tachyon.conf` was last written
/// (allowing a 1-second rounding margin between `/proc/uptime` and filesystem mtime).
pub(crate) fn dnsmasq_conf_newer_than_process(
    conf_age_secs: Option<u64>,
    proc_uptime_secs: Option<u64>,
) -> bool {
    match (conf_age_secs, proc_uptime_secs) {
        (Some(conf_age), Some(proc_uptime)) => proc_uptime > conf_age.saturating_add(1),
        _ => false,
    }
}

/// Inspect `/tmp/dnsmasq*.d/tachyon.conf` presence and the newest drop-in age in seconds.
pub(crate) fn inspect_dnsmasq_dropins_in(tmp_root: &Path) -> (bool, Option<u64>) {
    let mut present = false;
    let mut newest_age: Option<u64> = None;
    let now = std::time::SystemTime::now();
    for dir in collect_dnsmasq_conf_dirs_in(tmp_root) {
        let p = dir.join("tachyon.conf");
        if let Ok(meta) = std::fs::metadata(&p) {
            present = true;
            if let Ok(mtime) = meta.modified()
                && let Ok(age) = now.duration_since(mtime)
            {
                let secs = age.as_secs();
                newest_age = Some(match newest_age {
                    Some(prev) => prev.min(secs),
                    None => secs,
                });
            }
        }
    }
    (present, newest_age)
}

/// Live health snapshot of the OpenWrt `dnsmasq -> 127.0.0.42#53` cascade.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DnsmasqCascadeStatus {
    pub dropin_present: bool,
    pub dnsmasq_running: bool,
    pub stale_process: bool,
    pub probe_executed: bool,
    pub probe_rcode: Option<u8>,
}

impl DnsmasqCascadeStatus {
    /// Evaluate whether the `dnsmasq` cascade is healthy and return an optional reason code:
    /// `"dropin_missing"`, `"dnsmasq_stopped"`, `"dns_refused"`, `"dns_timeout"`, `"dnsmasq_stale"`.
    pub(crate) fn evaluate(&self) -> (bool, Option<&'static str>) {
        if !self.dropin_present {
            return (false, Some("dropin_missing"));
        }
        if !self.dnsmasq_running {
            return (false, Some("dnsmasq_stopped"));
        }
        if self.probe_executed {
            match self.probe_rcode {
                Some(DNS_RCODE_REFUSED) => return (false, Some("dns_refused")),
                None => return (false, Some("dns_timeout")),
                Some(_) => {}
            }
        }
        if self.stale_process {
            return (false, Some("dnsmasq_stale"));
        }
        (true, None)
    }
}

/// Synchronous local-only check (filesystem drop-in + process uptime vs mtime, without UDP probe).
pub(crate) fn collect_dnsmasq_cascade_local_status(tmp_root: &Path) -> DnsmasqCascadeStatus {
    let (dropin_present, conf_age_secs) = inspect_dnsmasq_dropins_in(tmp_root);
    let proc_info = crate::sys_info::find_running_process_by_name("dnsmasq");
    let dnsmasq_running = proc_info.is_some();
    let stale_process = dnsmasq_conf_newer_than_process(conf_age_secs, proc_info.map(|(_, up)| up));
    DnsmasqCascadeStatus {
        dropin_present,
        dnsmasq_running,
        stale_process,
        probe_executed: false,
        probe_rcode: None,
    }
}

/// Full live cascade check: verifies drop-in file, `dnsmasq` process start time vs `tachyon.conf`
/// mtime, and sends a real UDP DNS query to `127.0.0.1:53` to catch `REFUSED` or silent timeouts.
pub(crate) async fn check_dnsmasq_cascade_live() -> DnsmasqCascadeStatus {
    if cfg!(not(target_os = "linux")) {
        return DnsmasqCascadeStatus {
            dropin_present: true,
            dnsmasq_running: true,
            stale_process: false,
            probe_executed: false,
            probe_rcode: Some(0),
        };
    }
    let mut status = collect_dnsmasq_cascade_local_status(Path::new("/tmp"));
    if status.dnsmasq_running {
        status.probe_executed = true;
        status.probe_rcode = probe_dns_udp_rcode(
            "127.0.0.1:53",
            "probe.example.com",
            Duration::from_millis(600),
        )
        .await;
    }
    status
}

pub(crate) fn should_flush_route_tables_in_tun_guard(proxy_mode: &str) -> bool {
    proxy_mode == "tun"
}

async fn tun_guard_sync_family_with_runner<C, CFut, R, RFut, S, SFut>(
    store: &RouterStoreData,
    ipv6: bool,
    clear_and_flush: C,
    mut run_ip: R,
    mut read_ip_stdout: S,
) -> anyhow::Result<()>
where
    C: FnOnce() -> CFut,
    CFut: std::future::Future<Output = ()>,
    R: FnMut(&[&str]) -> RFut,
    RFut: std::future::Future<Output = anyhow::Result<()>>,
    S: FnMut(&[&str]) -> SFut,
    SFut: std::future::Future<Output = Option<String>>,
{
    clear_and_flush().await;
    if !should_flush_route_tables_in_tun_guard(&store.settings.proxy_mode) {
        return Ok(());
    }
    if !store.settings.tun_kill_switch || direct_fallback_veto(store).is_none() {
        return Ok(());
    }
    for iface in kill_switch_source_interfaces(&store.settings) {
        let mut r1 = Vec::new();
        let mut r2 = Vec::new();
        let mut r3 = Vec::new();
        if ipv6 {
            r1.push("-6");
            r2.push("-6");
            r3.push("-6");
        }
        r1.extend([
            "rule", "add", "iif", &iface, "fwmark", "0x2022", "lookup", "main", "pref", "9499",
        ]);
        r2.extend([
            "rule",
            "add",
            "iif",
            &iface,
            "lookup",
            "main",
            "suppress_prefixlength",
            "0",
            "pref",
            "9500",
        ]);
        r3.extend(["rule", "add", "iif", &iface, "unreachable", "pref", "9501"]);
        run_ip(&r1).await?;
        run_ip(&r2).await?;
        let rule_show_args: &[&str] = if ipv6 {
            &["-6", "rule", "show"]
        } else {
            &["rule", "show"]
        };
        if read_ip_stdout(rule_show_args)
            .await
            .is_some_and(|out| !rule_output_has_suppress_prefixlen(&out, 9500))
        {
            // Linux < 3.12 drops FRA_SUPPRESS_PREFIXLEN and leaves a bare `lookup main` rule.
            del_ip_rule_all(ipv6, &["pref", "9500"]).await;
            let route_show_args: &[&str] = if ipv6 {
                &["-6", "route", "show", "table", "main"]
            } else {
                &["route", "show", "table", "main"]
            };
            if let Some(rt_out) = read_ip_stdout(route_show_args).await {
                for cidr in parse_main_non_default_cidrs(&rt_out, ipv6) {
                    let mut bypass_rule = Vec::new();
                    if ipv6 {
                        bypass_rule.push("-6");
                    }
                    bypass_rule.extend([
                        "rule", "add", "iif", &iface, "to", &cidr, "lookup", "main", "pref", "9500",
                    ]);
                    run_ip(&bypass_rule).await?;
                }
            }
        }
        run_ip(&r3).await?;
    }
    Ok(())
}

pub(crate) async fn tun_guard_sync_family(
    store: &RouterStoreData,
    ipv6: bool,
) -> anyhow::Result<()> {
    if cfg!(not(target_os = "linux")) {
        return Ok(());
    }
    let do_flush = should_flush_route_tables_in_tun_guard(&store.settings.proxy_mode);
    tun_guard_sync_family_with_runner(
        store,
        ipv6,
        || async move {
            tun_guard_clear_family(ipv6).await;
            if do_flush {
                flush_tproxy_route_table_family(ipv6).await;
            }
        },
        |args| {
            let owned: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
            async move {
                let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
                run_checked_ip(&refs).await
            }
        },
        |args| {
            let owned: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
            async move {
                let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
                run_ip_stdout(&refs).await
            }
        },
    )
    .await
}

pub(crate) async fn tun_guard_sync(store: &RouterStoreData) {
    if let Err(err) = tun_guard_sync_family(store, false).await {
        eprintln!("[tachyon] tun_guard IPv4 sync failed: {err:#}");
    }
    if let Err(err) = tun_guard_sync_family(store, true).await {
        eprintln!("[tachyon] tun_guard IPv6 sync failed: {err:#}");
    }
}

pub async fn hold_kill_switch(store: &RouterStoreData) -> Option<String> {
    if crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables {
        return crate::net_stack_iptables::hold_iptables_kill_switch(store).await;
    }
    let Some(veto) = direct_fallback_veto(store) else {
        remove_kill_switch().await;
        return None;
    };
    if cfg!(target_os = "linux") && install_kill_switch_ruleset(store).await {
        let _ = run_nft_quiet(
            &[
                "flush",
                "set",
                "inet",
                KILL_SWITCH_TABLE,
                KILL_SWITCH_GATE_SET,
            ],
            None,
        )
        .await;
    }
    Some(veto)
}

pub async fn release_kill_switch(store: &RouterStoreData) {
    if cfg!(not(target_os = "linux")) {
        return;
    }
    let _ = wait_local_dns_ready(store, Duration::from_secs(2)).await;
    if crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables {
        crate::net_stack_iptables::release_iptables_kill_switch(store).await;
        return;
    }
    if !run_nft_quiet(&["list", "table", "inet", KILL_SWITCH_TABLE], None).await {
        return;
    }
    let set = format_ifname_set_literal(&kill_switch_source_interfaces(&store.settings));
    let _ = run_nft_quiet(
        &[
            "add",
            "element",
            "inet",
            KILL_SWITCH_TABLE,
            KILL_SWITCH_GATE_SET,
            &set,
        ],
        None,
    )
    .await;
}

fn strip_nft_lines_containing(ruleset: &str, needle: &str) -> String {
    ruleset
        .lines()
        .filter(|line| !line.contains(needle))
        .map(|line| format!("{line}\n"))
        .collect()
}

const NFT_CREATE_DELETE_PREAMBLE: &str =
    "table inet TachyonTable\ndelete table inet TachyonTable\n";
const NFT_DELETE_PREAMBLE: &str = "delete table inet TachyonTable\n";

fn prepare_nft_table_reset_preamble(ruleset: &str, table_exists: bool) -> String {
    if let Some(rest) = ruleset.strip_prefix(NFT_CREATE_DELETE_PREAMBLE) {
        if table_exists {
            format!("{NFT_DELETE_PREAMBLE}{rest}")
        } else {
            rest.to_string()
        }
    } else {
        ruleset.to_string()
    }
}

fn strip_nft_table_delete_preamble(ruleset: &str) -> String {
    if let Some(rest) = ruleset.strip_prefix(NFT_CREATE_DELETE_PREAMBLE) {
        rest.to_string()
    } else if let Some(rest) = ruleset.strip_prefix(NFT_DELETE_PREAMBLE) {
        rest.to_string()
    } else {
        ruleset.to_string()
    }
}

fn required_nft_kernel_modules(ruleset: &str) -> Vec<&'static str> {
    let mut modules = Vec::new();
    if ruleset.contains("tproxy ") {
        modules.extend(["nf_tproxy_ipv4", "nf_tproxy_ipv6", "nft_tproxy"]);
    }
    if ruleset.contains("socket ") {
        modules.extend(["nf_socket_ipv4", "nf_socket_ipv6", "nft_socket"]);
    }
    if ruleset.contains("fib ") {
        modules.extend(["nft_fib", "nft_fib_ipv4", "nft_fib_ipv6", "nft_fib_inet"]);
    }
    if ruleset.contains("reject") {
        modules.extend([
            "nf_reject_ipv4",
            "nf_reject_ipv6",
            "nft_reject",
            "nft_reject_inet",
        ]);
    }
    modules
}

async fn apply_nft_stdin_with_table_reset_fallback(
    script: &str,
    has_delete_preamble: bool,
) -> anyhow::Result<()> {
    match apply_nft_stdin(script).await {
        Ok(()) => Ok(()),
        Err(err) if has_delete_preamble => {
            let msg = format!("{err:#}");
            if msg.contains("No such file or directory") || msg.contains("TachyonTable") {
                let _ = run_nft_quiet(&["delete", "table", "inet", "TachyonTable"], None).await;
                let clean = strip_nft_table_delete_preamble(script);
                apply_nft_stdin(&clean).await
            } else {
                Err(err)
            }
        }
        Err(err) => Err(err),
    }
}

async fn apply_nft_stdin_with_fib_fallback(ruleset: &str) -> anyhow::Result<()> {
    for module in required_nft_kernel_modules(ruleset) {
        try_modprobe_quiet(module).await;
    }
    let table_exists = check_nft_table_active().await;
    let prepared = prepare_nft_table_reset_preamble(ruleset, table_exists);
    let has_delete_preamble = prepared.starts_with(NFT_DELETE_PREAMBLE);

    match apply_nft_stdin_with_table_reset_fallback(&prepared, has_delete_preamble).await {
        Ok(()) => Ok(()),
        Err(first_err) if prepared.contains("socket cgroupv2") => {
            eprintln!(
                "[tachyon] nft apply with socket cgroupv2 failed ({first_err:#}); retrying without cgroupv2 rules"
            );
            let without_cg = strip_nft_lines_containing(&prepared, "socket cgroupv2");
            match apply_nft_stdin_with_table_reset_fallback(&without_cg, has_delete_preamble).await
            {
                Ok(()) => Ok(()),
                Err(second_err) if without_cg.contains("fib ") => {
                    eprintln!(
                        "[tachyon] nft apply with fib expressions failed ({second_err:#}); retrying without fib rules"
                    );
                    let without_fib = strip_nft_lines_containing(&without_cg, "fib ");
                    apply_nft_stdin_with_table_reset_fallback(&without_fib, has_delete_preamble)
                        .await
                }
                Err(err) => Err(err),
            }
        }
        Err(first_err) if prepared.contains("fib ") => {
            eprintln!(
                "[tachyon] nft apply with fib expressions failed ({first_err:#}); retrying without fib rules"
            );
            let stripped = strip_nft_lines_containing(&prepared, "fib ");
            apply_nft_stdin_with_table_reset_fallback(&stripped, has_delete_preamble).await
        }
        Err(err) => Err(err),
    }
}

pub(crate) async fn prepare_tproxy_policy_rules_for_family_with_runner<S, SFut, R, RFut>(
    ip6: bool,
    read_rules: S,
    mut run_ip: R,
) -> anyhow::Result<()>
where
    S: FnOnce() -> SFut,
    SFut: std::future::Future<Output = Option<String>>,
    R: FnMut(&[&str]) -> RFut,
    RFut: std::future::Future<Output = anyhow::Result<()>>,
{
    let existing = read_rules().await.unwrap_or_default();
    let prio_lo: u32 = TPROXY_RULE_PRIO_LO.parse().unwrap_or(97);
    let prio_lan: u32 = TPROXY_RULE_PRIO_LAN.parse().unwrap_or(98);
    let prio_router: u32 = TPROXY_RULE_PRIO_ROUTER.parse().unwrap_or(99);
    let local_cidr = if ip6 { "::/0" } else { "0.0.0.0/0" };

    let mut rt = Vec::with_capacity(9);
    if ip6 {
        rt.push("-6");
    }
    rt.extend([
        "route",
        "replace",
        "local",
        local_cidr,
        "dev",
        "lo",
        "table",
        TPROXY_ROUTE_TABLE,
    ]);
    run_ip(&rt).await?;

    // Rule PRIO_LO answers reverse-path `iif lo` checks for LAN packets (`0x20000000`)
    // from `main` when `net.ipv4.conf.all.src_valid_mark=1` (e.g. Tailscale netfilter mode).
    if !has_strict_tproxy_iif_lo_rule(&existing, prio_lo, TPROXY_FWMARK) {
        let mut r97 = Vec::with_capacity(11);
        if ip6 {
            r97.push("-6");
        }
        r97.extend([
            "rule",
            "add",
            "iif",
            "lo",
            "fwmark",
            TPROXY_FWMARK_MASKED,
            "table",
            "main",
            "pref",
            TPROXY_RULE_PRIO_LO,
        ]);
        run_ip(&r97).await?;
    }
    if !has_strict_tproxy_rpdb_rule(&existing, prio_lan, TPROXY_FWMARK) {
        let mut r98 = Vec::with_capacity(9);
        if ip6 {
            r98.push("-6");
        }
        r98.extend([
            "rule",
            "add",
            "fwmark",
            TPROXY_FWMARK_MASKED,
            "table",
            TPROXY_ROUTE_TABLE,
            "pref",
            TPROXY_RULE_PRIO_LAN,
        ]);
        run_ip(&r98).await?;
    }
    if !has_strict_tproxy_rpdb_rule(&existing, prio_router, ROUTER_TPROXY_FWMARK) {
        let mut r99 = Vec::with_capacity(9);
        if ip6 {
            r99.push("-6");
        }
        r99.extend([
            "rule",
            "add",
            "fwmark",
            ROUTER_TPROXY_FWMARK_MASKED,
            "table",
            TPROXY_ROUTE_TABLE,
            "pref",
            TPROXY_RULE_PRIO_ROUTER,
        ]);
        run_ip(&r99).await?;
    }
    Ok(())
}

async fn prepare_tproxy_policy_rules_for_family(ip6: bool) -> anyhow::Result<()> {
    prepare_tproxy_policy_rules_for_family_with_runner(
        ip6,
        || read_ip_rules_stdout(ip6),
        |args| {
            let owned: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
            async move {
                let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
                run_checked_ip(&refs).await
            }
        },
    )
    .await
}

async fn cleanup_post_apply_obsolete_policy_rules_family(ipv6: bool) -> anyhow::Result<()> {
    for &(spec_v6, args) in legacy_policy_cleanup_specs() {
        if spec_v6 == ipv6 && (spec_is_legacy_tproxy_mark(args) || args.contains(&"tachyon")) {
            del_ip_rule_all(ipv6, args).await;
        }
    }
    let mut r_tachyon = Vec::with_capacity(5);
    if ipv6 {
        r_tachyon.push("-6");
    }
    r_tachyon.extend(["route", "flush", "table", "tachyon"]);
    let _ = tokio_ip_command()
        .args(&r_tachyon)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
    tun_guard_clear_family(ipv6).await;
    verify_no_legacy_tproxy_rpdb_conflict_with(ipv6, || read_ip_rules_stdout(ipv6)).await
}

pub(crate) async fn execute_seamless_tproxy_rpdb_and_nft_sequence<P, PFut, A, AFut, C, CFut>(
    prepare_rpdb: P,
    apply_nft: A,
    cleanup_legacy_rpdb: C,
) -> anyhow::Result<()>
where
    P: FnOnce() -> PFut,
    PFut: std::future::Future<Output = anyhow::Result<()>>,
    A: FnOnce() -> AFut,
    AFut: std::future::Future<Output = anyhow::Result<()>>,
    C: FnOnce() -> CFut,
    CFut: std::future::Future<Output = anyhow::Result<()>>,
{
    prepare_rpdb().await?;
    apply_nft().await?;
    cleanup_legacy_rpdb().await
}

/// Apply the active firewall backend (`nftables` on OpenWrt, `iptables` on Entware) and policy routing.
pub async fn apply_network_stack(store: &RouterStoreData) -> anyhow::Result<()> {
    apply_network_stack_inner(store, false).await
}

/// Apply classic TProxy nftables + policy routing when `tachyon-core` eBPF TC
/// runtime fell back to `fallback_tproxy` at startup.
pub async fn apply_tproxy_fallback_network_stack(store: &RouterStoreData) -> anyhow::Result<()> {
    set_ebpf_runtime_fallback_active(true);
    let mut fallback = store.clone();
    fallback.settings.proxy_mode = "tproxy".to_string();
    apply_network_stack_inner(&fallback, false).await
}

/// Idempotently reconcile the active firewall and routing stack (used by netfilter hooks and watchdog).
pub async fn reconcile_network_stack(store: &RouterStoreData) -> anyhow::Result<()> {
    match crate::platform::firewall_kind() {
        crate::platform::FirewallKind::Iptables => {
            crate::net_stack_iptables::reconcile_iptables_network_stack(store).await
        }
        crate::platform::FirewallKind::Nftables => apply_network_stack(store).await,
    }
}

pub async fn apply_network_stack_safe_minimal(store: &RouterStoreData) -> anyhow::Result<()> {
    apply_network_stack_inner(store, true).await
}

async fn apply_network_stack_inner(
    store: &RouterStoreData,
    keep_kill_switch_held: bool,
) -> anyhow::Result<()> {
    crate::keenetic_policy::validate(store)?;
    if cfg!(not(target_os = "linux")) {
        return Ok(());
    }
    if crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables {
        if store.settings.proxy_mode == "socks" {
            if let Err(err) = crate::net_stack_iptables::apply_iptables_network_stack(store).await {
                if direct_fallback_veto(store).is_none() {
                    remove_kill_switch().await;
                }
                return Err(err);
            }
            if direct_fallback_veto(store).is_none() {
                remove_kill_switch().await;
            } else if keep_kill_switch_held {
                let _ = hold_kill_switch(store).await;
            } else {
                release_kill_switch(store).await;
            }
            apply_device_qos_stack(store).await;
            return Ok(());
        }
        let _ = hold_kill_switch(store).await;
        if let Err(err) = crate::net_stack_iptables::apply_iptables_network_stack(store).await {
            if direct_fallback_veto(store).is_none() {
                remove_kill_switch().await;
            }
            return Err(err);
        }
        if direct_fallback_veto(store).is_none() {
            remove_kill_switch().await;
        } else if keep_kill_switch_held {
            let _ = hold_kill_switch(store).await;
        } else {
            release_kill_switch(store).await;
        }
        apply_tcp_tuning(&store.settings).await;
        apply_device_qos_stack(store).await;
        return Ok(());
    }
    // A legacy notrack table (from older builds) silently breaks every core dial,
    // so it must never survive a network stack apply.
    let _ = purge_legacy_bypass_notrack().await;
    if store.settings.proxy_mode == "socks" {
        teardown_network_stack_with_mode(false).await;
        sync_openwrt_firewall_rules(store).await;
        if direct_fallback_veto(store).is_none() {
            remove_kill_switch().await;
        } else if keep_kill_switch_held {
            let _ = hold_kill_switch(store).await;
        } else {
            release_kill_switch(store).await;
        }
        apply_device_qos_stack(store).await;
        return Ok(());
    }

    ensure_bridge_netfilter_disabled().await;
    let _ = hold_kill_switch(store).await;
    let apply_res: anyhow::Result<()> = async {
        let wan6_cache =
            tokio::task::spawn_blocking(crate::store::probe_wan6_runtime_state).await?;
        let ipv6_state =
            crate::store::resolve_effective_ipv6_state(&store.settings, wan6_cache.wan6_available);
        let intercept_embedded_ts =
            embedded_tailscale_enabled(store) && !native_tailscale_enabled(store);

        let fakeip_v6 = if store.settings.fakeip_inet6_range.trim().is_empty() {
            crate::store::DEFAULT_FAKEIP_V6
        } else {
            store.settings.fakeip_inet6_range.trim()
        };
        let effective_mode = effective_proxy_mode_for_runtime(store);
        if effective_mode == "tproxy" {
            if intercept_embedded_ts {
                neutralize_standalone_tailscale_service().await;
            }
            let store_for_compile = store.clone();
            let wan6_available_for_compile = wan6_cache.wan6_available;
            let wan6_prefixes_for_compile = wan6_cache.wan6_prefixes.clone();
            let ruleset = tokio::task::spawn_blocking(move || {
                let torrserver_cgroup = if store_for_compile.settings.torrserver_direct_enabled {
                    discover_torrserver_cgroupv2()
                } else {
                    None
                };
                compile_nftables_ruleset_with_wan6_and_opts(
                    &store_for_compile,
                    wan6_available_for_compile,
                    &wan6_prefixes_for_compile,
                    &NftCompileOpts { torrserver_cgroup },
                )
            })
            .await?;
            let applied_ipv6 = ipv6_state.is_active();
            let fakeip_v6_state_path = default_fakeip_v6_state_path();

            execute_seamless_tproxy_rpdb_and_nft_sequence(
                || async {
                    prepare_tproxy_policy_rules_for_family(false).await?;
                    if applied_ipv6 {
                        prepare_tproxy_policy_rules_for_family(true).await?;
                        if store.settings.fakeip_enabled {
                            let _ =
                                record_applied_fakeip_v6_cidr_at(&fakeip_v6_state_path, fakeip_v6);
                            let _ =
                                run_checked_ip(&["-6", "route", "replace", fakeip_v6, "dev", "lo"])
                                    .await;
                        }
                    }
                    Ok(())
                },
                || async {
                    let new_skeleton = nft_ruleset_skeleton_without_selective_v4(&ruleset);
                    let mut applied_via_delta = false;
                    let skeleton_matches = {
                        let guard = nft_skeleton_lock().lock().await;
                        nft_set_delta_eligible(guard.as_deref(), &new_skeleton)
                    };
                    if skeleton_matches
                        && let Some(desired_v4) =
                            extract_selective_v4_elements_from_ruleset(&ruleset)
                        && check_nft_table_active().await
                        && let Some(current_v4) =
                            read_live_nft_set_elements("TachyonTable", "selective_dst_v4").await
                    {
                        let (to_delete, to_add) = compute_ipv4_set_delta(&current_v4, &desired_v4);
                        match compile_nft_set_delta_script(
                            "TachyonTable",
                            "selective_dst_v4",
                            &to_delete,
                            &to_add,
                            512,
                        ) {
                            None => {
                                applied_via_delta = true;
                            }
                            Some(delta_script) => {
                                if apply_nft_stdin(&delta_script).await.is_ok() {
                                    applied_via_delta = true;
                                }
                            }
                        }
                    }
                    if !applied_via_delta {
                        apply_nft_stdin_with_fib_fallback(&ruleset).await?;
                        *nft_skeleton_lock().lock().await = Some(new_skeleton);
                    }
                    Ok(())
                },
                || async {
                    let _ = cleanup_post_apply_obsolete_policy_rules_family(false).await;
                    if applied_ipv6 {
                        let _ = cleanup_post_apply_obsolete_policy_rules_family(true).await;
                        let keep = store.settings.fakeip_enabled.then_some(fakeip_v6);
                        let _ = cleanup_stale_fakeip_v6_routes_checked_at(
                            &fakeip_v6_state_path,
                            Some(fakeip_v6),
                            keep,
                        )
                        .await;
                    } else {
                        cleanup_policy_rules_v6(Some(fakeip_v6)).await;
                    }
                    LAST_TPROXY_IPV6_APPLIED
                        .store(applied_ipv6, std::sync::atomic::Ordering::Relaxed);
                    Ok(())
                },
            )
            .await?;
        } else if effective_mode == "ebpf" {
            if intercept_embedded_ts {
                neutralize_standalone_tailscale_service().await;
            }
            let applied_ipv6 = ipv6_state.is_active();
            let fakeip_v6_state_path = default_fakeip_v6_state_path();
            let guard_nft_opt = compile_tun_guard_ruleset_with_wan6(
                store,
                wan6_cache.wan6_available,
                &wan6_cache.wan6_prefixes,
            );

            // eBPF TC handles packet interception & DSCP inside the kernel without
            // nftables tproxy chains or fw4 offload conflicts; keep optional non-tproxy
            // guards (DNS intercept, guest, parental, WebRTC) only when configured.
            execute_seamless_tproxy_rpdb_and_nft_sequence(
                || async {
                    prepare_tproxy_policy_rules_for_family(false).await?;
                    if applied_ipv6 {
                        prepare_tproxy_policy_rules_for_family(true).await?;
                        if store.settings.fakeip_enabled {
                            let _ =
                                record_applied_fakeip_v6_cidr_at(&fakeip_v6_state_path, fakeip_v6);
                            let _ =
                                run_checked_ip(&["-6", "route", "replace", fakeip_v6, "dev", "lo"])
                                    .await;
                        }
                    }
                    Ok(())
                },
                || async {
                    if let Some(ref guard_nft) = guard_nft_opt {
                        apply_nft_stdin_with_fib_fallback(guard_nft).await?;
                    } else {
                        let _ = Command::new("nft")
                            .args(["delete", "table", "inet", "TachyonTable"])
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .status()
                            .await;
                    }
                    Ok(())
                },
                || async {
                    let _ = cleanup_post_apply_obsolete_policy_rules_family(false).await;
                    if applied_ipv6 {
                        let _ = cleanup_post_apply_obsolete_policy_rules_family(true).await;
                        let keep = store.settings.fakeip_enabled.then_some(fakeip_v6);
                        let _ = cleanup_stale_fakeip_v6_routes_checked_at(
                            &fakeip_v6_state_path,
                            Some(fakeip_v6),
                            keep,
                        )
                        .await;
                    } else {
                        cleanup_policy_rules_v6(Some(fakeip_v6)).await;
                    }
                    LAST_TPROXY_IPV6_APPLIED
                        .store(applied_ipv6, std::sync::atomic::Ordering::Relaxed);
                    Ok(())
                },
            )
            .await?;
        } else if effective_mode == "tun" {
            cleanup_policy_rules_for(Some(fakeip_v6)).await;
            ensure_tun_rp_filter_relaxed(store).await;
            if let Some(guard_nft) = compile_tun_guard_ruleset_with_wan6(
                store,
                wan6_cache.wan6_available,
                &wan6_cache.wan6_prefixes,
            ) {
                apply_nft_stdin_with_fib_fallback(&guard_nft).await?;
            } else {
                let _ = Command::new("nft")
                    .args(["delete", "table", "inet", "TachyonTable"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .await;
            }
        }

        if !store.settings.dont_touch_dhcp {
            let mut need_dnsmasq_restart = false;
            let (dnsmasq_uci_changed, is_adguard_mode) =
                sync_dnsmasq_uci_for_settings(&store.settings)
                    .await
                    .unwrap_or((false, false));
            if !is_adguard_mode {
                let dnsmasq_conf = build_dnsmasq_dropin_config(store);
                let mut dnsmasq_changed = false;
                for dir in collect_dnsmasq_conf_dirs_in(Path::new("/tmp")) {
                    let conf_path = dir.join("tachyon.conf");
                    if crypto_gen::write_file_with_mode_if_changed(&conf_path, &dnsmasq_conf, 0o644)
                        .unwrap_or(false)
                    {
                        dnsmasq_changed = true;
                    }
                }
                if dnsmasq_changed || dnsmasq_uci_changed {
                    need_dnsmasq_restart = true;
                } else {
                    // Even when tachyon.conf and UCI are unchanged on disk (e.g. self-update restart race),
                    // verify live dnsmasq is running, newer than tachyon.conf, and not answering REFUSED/timeout.
                    let cascade = check_dnsmasq_cascade_live().await;
                    if !cascade.evaluate().0 {
                        need_dnsmasq_restart = true;
                    }
                }
            } else {
                for dir in collect_dnsmasq_conf_dirs_in(Path::new("/tmp")) {
                    let _ = std::fs::remove_file(dir.join("tachyon.conf"));
                }
            }
            let ts_dns_action = if intercept_embedded_ts {
                let _ = std::fs::remove_file("/tmp/resolv.conf.d/resolv.conf.tailscale");
                sync_tailscale_magicdns_with_apply(false, true, false).await
            } else {
                let ts_dns = native_tailscale_magicdns_enabled(store);
                sync_tailscale_magicdns_with_apply(ts_dns, !ts_dns, false).await
            };
            if need_dnsmasq_restart || ts_dns_action == Some("restart") {
                if need_dnsmasq_restart {
                    let _ = wait_local_dns_ready(store, Duration::from_millis(1200)).await;
                }
                run_dnsmasq_init("restart").await;
                if !is_adguard_mode && cfg!(target_os = "linux") {
                    let post_rcode = probe_dns_udp_rcode(
                        "127.0.0.1:53",
                        "probe.example.com",
                        Duration::from_millis(500),
                    )
                    .await;
                    if post_rcode.is_none() || post_rcode == Some(DNS_RCODE_REFUSED) {
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        run_dnsmasq_init("restart").await;
                    }
                }
            } else if ts_dns_action == Some("reload") && !is_adguard_mode {
                run_dnsmasq_init("reload").await;
            }
            sync_odhcpd_lan_ipv6(store, ipv6_state).await;
        } else {
            let mut removed_hook = false;
            for dir in collect_dnsmasq_conf_dirs_in(Path::new("/tmp")) {
                let conf_path = dir.join("tachyon.conf");
                if conf_path.exists() && std::fs::remove_file(&conf_path).is_ok() {
                    removed_hook = true;
                }
            }
            let restored_uci = restore_dnsmasq_uci().await;
            if removed_hook || restored_uci {
                run_dnsmasq_init("restart").await;
            }
        }

        #[cfg(unix)]
        if store.settings.enable_yacd
            && std::path::Path::new("/etc/tachyon-core/ui").exists()
            && !std::path::Path::new("/www/yacd").exists()
        {
            let _ = std::os::unix::fs::symlink("/etc/tachyon-core/ui", "/www/yacd");
        } else if !store.settings.enable_yacd
            && std::fs::symlink_metadata("/www/yacd").is_ok_and(|m| m.file_type().is_symlink())
        {
            let _ = std::fs::remove_file("/www/yacd");
        }

        sync_openwrt_firewall_rules_and_guard(store).await;
        #[cfg(feature = "server-inbounds")]
        let _ = crate::sub_wan::sync_openwrt_sub_wan_uhttpd(store).await;
        Ok(())
    }
    .await;

    if let Err(err) = apply_res {
        if direct_fallback_veto(store).is_none() {
            remove_kill_switch().await;
        }
        return Err(err);
    }

    if direct_fallback_veto(store).is_none() {
        remove_kill_switch().await;
    } else {
        tun_guard_sync(store).await;
        if keep_kill_switch_held {
            let _ = hold_kill_switch(store).await;
        } else {
            release_kill_switch(store).await;
        }
    }
    apply_tcp_tuning(&store.settings).await;
    apply_device_qos_stack(store).await;

    Ok(())
}

type FirewallSectionMap = HashMap<String, (String, HashMap<String, String>)>;

fn parse_uci_firewall_show(raw: &str) -> FirewallSectionMap {
    let mut out: FirewallSectionMap = HashMap::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("firewall.") else {
            continue;
        };
        let Some((lhs, rhs)) = rest.split_once('=') else {
            continue;
        };
        let tokens = parse_uci_quoted_tokens(rhs);
        let clean_rhs = if tokens.is_empty() {
            rhs.trim().trim_matches('\'').trim_matches('"').to_string()
        } else {
            tokens.join(" ")
        };
        if let Some((sec, opt)) = lhs.split_once('.') {
            let entry = out
                .entry(sec.to_string())
                .or_insert_with(|| (String::new(), HashMap::new()));
            entry.1.insert(opt.to_string(), clean_rhs);
        } else {
            let entry = out
                .entry(lhs.to_string())
                .or_insert_with(|| (clean_rhs.clone(), HashMap::new()));
            entry.0 = clean_rhs;
        }
    }
    out
}

fn uci_space_tokens_match(actual: Option<&str>, expected: &str) -> bool {
    let Some(actual) = actual else {
        return false;
    };
    let mut a: Vec<&str> = actual.split_whitespace().collect();
    let mut b: Vec<&str> = expected.split_whitespace().collect();
    a.sort_unstable();
    b.sort_unstable();
    a == b
}

#[cfg(feature = "server-inbounds")]
fn sanitize_firewall_section_id(raw: &str) -> String {
    let clean: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        "srv".to_string()
    } else {
        clean
    }
}

fn build_firewall_sync_commands(store: &RouterStoreData, uci_show: &str) -> Vec<Vec<String>> {
    let existing = parse_uci_firewall_show(uci_show);
    let mut cmds: Vec<Vec<String>> = Vec::new();
    #[cfg_attr(not(feature = "server-inbounds"), allow(unused_mut))]
    let mut desired_rules: HashMap<String, (String, String, String)> = HashMap::new();

    #[cfg(feature = "server-inbounds")]
    for srv in store.servers.iter().filter(|s| s.enabled) {
        let (eff_listen, eff_port, eff_proto) = srv.effective_firewall_listen_port_proto();
        if srv.is_tailscale()
            || !srv.open_firewall_port
            || eff_port == 0
            || srv.is_loopback_listen()
            || (srv.protocol.trim().eq_ignore_ascii_case("json_inbound")
                && crate::store::InboundServer::is_non_wan_listen_addr(&eff_listen))
        {
            continue;
        }
        let sec_name = format!("tachyon_srv_{}", sanitize_firewall_section_id(&srv.id));
        let proto_lower = eff_proto.trim().to_ascii_lowercase();
        let transport_lower = srv.transport.trim().to_ascii_lowercase();
        let proto = if matches!(
            proto_lower.as_str(),
            "awg" | "wireguard" | "hysteria2" | "tuic" | "masque" | "wdtt"
        ) || (proto_lower == "trusttunnel" && srv.trusttunnel_quic)
            || (proto_lower == "mieru" && srv.mieru_transport.trim().eq_ignore_ascii_case("udp"))
            || (matches!(
                proto_lower.as_str(),
                "vless" | "vmess" | "trojan" | "shadowsocks" | "ss"
            ) && matches!(transport_lower.as_str(), "kcp" | "mkcp" | "quic"))
        {
            "udp"
        } else if matches!(
            proto_lower.as_str(),
            "shadowsocks" | "ss" | "socks" | "mixed" | "tewfai" | "json_inbound"
        ) {
            "tcp udp"
        } else {
            "tcp"
        }
        .to_string();

        let range_clean = srv.listen_port_range.trim();
        let mut port_spec = if !srv.protocol.trim().eq_ignore_ascii_case("json_inbound")
            && !range_clean.is_empty()
            && range_clean != eff_port.to_string()
            && range_clean
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '-' | ' '))
        {
            format!("{eff_port} {range_clean}")
        } else {
            eff_port.to_string()
        };
        if srv.protocol == "wdtt" && srv.wdtt_raw_port > 0 && srv.wdtt_raw_port != srv.listen_port {
            let raw_s = srv.wdtt_raw_port.to_string();
            if !port_spec.split_whitespace().any(|t| t == raw_s) {
                port_spec.push(' ');
                port_spec.push_str(&raw_s);
            }
        }
        let display_name = format!("Tachyon server {}", srv.id);
        desired_rules.insert(sec_name, (display_name, port_spec, proto));
    }

    let mut desired_keys: Vec<String> = desired_rules.keys().cloned().collect();
    desired_keys.sort();
    for sec_name in desired_keys {
        let (disp_name, port_spec, proto) = &desired_rules[&sec_name];
        let matches = existing.get(&sec_name).is_some_and(|(sec_type, opts)| {
            sec_type == "rule"
                && opts.get("target").map(String::as_str) == Some("ACCEPT")
                && uci_space_tokens_match(opts.get("dest_port").map(String::as_str), port_spec)
                && uci_space_tokens_match(opts.get("proto").map(String::as_str), proto)
                && opts.get("src").map(String::as_str) == Some("wan")
                && opts.get("enabled").map(String::as_str) == Some("1")
        });
        if !matches {
            cmds.push(vec!["set".into(), format!("firewall.{sec_name}=rule")]);
            cmds.push(vec![
                "set".into(),
                format!("firewall.{sec_name}.name={disp_name}"),
            ]);
            cmds.push(vec!["set".into(), format!("firewall.{sec_name}.src=wan")]);
            cmds.push(vec![
                "set".into(),
                format!("firewall.{sec_name}.dest_port={port_spec}"),
            ]);
            cmds.push(vec![
                "set".into(),
                format!("firewall.{sec_name}.proto={proto}"),
            ]);
            cmds.push(vec![
                "set".into(),
                format!("firewall.{sec_name}.target=ACCEPT"),
            ]);
            cmds.push(vec!["set".into(), format!("firewall.{sec_name}.enabled=1")]);
        }
    }

    let mut stale_keys: Vec<String> = existing
        .keys()
        .filter(|k| k.starts_with("tachyon_srv_") && !desired_rules.contains_key(*k))
        .cloned()
        .collect();
    stale_keys.sort();
    for stale in stale_keys {
        cmds.push(vec!["delete".into(), format!("firewall.{stale}")]);
    }

    if store.settings.proxy_mode == "tun" {
        let tun_if = if store.settings.tun_interface.trim().is_empty() {
            "tun0"
        } else {
            store.settings.tun_interface.trim()
        };
        let zone_matches = existing.get("tachyon_tun").is_some_and(|(sec_type, opts)| {
            sec_type == "zone"
                && opts.get("name").map(String::as_str) == Some("tachyon")
                && opts.get("device").map(String::as_str) == Some(tun_if)
                && opts.get("input").map(String::as_str) == Some("ACCEPT")
                && opts.get("output").map(String::as_str) == Some("ACCEPT")
                && opts.get("forward").map(String::as_str) == Some("ACCEPT")
                && opts.get("masq").is_none_or(|v| v != "1")
        });
        if !zone_matches {
            cmds.push(vec!["set".into(), "firewall.tachyon_tun=zone".into()]);
            cmds.push(vec![
                "set".into(),
                "firewall.tachyon_tun.name=tachyon".into(),
            ]);
            cmds.push(vec![
                "set".into(),
                format!("firewall.tachyon_tun.device={tun_if}"),
            ]);
            cmds.push(vec![
                "set".into(),
                "firewall.tachyon_tun.input=ACCEPT".into(),
            ]);
            cmds.push(vec![
                "set".into(),
                "firewall.tachyon_tun.output=ACCEPT".into(),
            ]);
            cmds.push(vec![
                "set".into(),
                "firewall.tachyon_tun.forward=ACCEPT".into(),
            ]);
            // Do not masquerade LAN -> TUN traffic: TUN is a local userspace proxy
            // that preserves client source IPs and relies on conntrack established/related.
            cmds.push(vec!["set".into(), "firewall.tachyon_tun.masq=0".into()]);
            cmds.push(vec!["set".into(), "firewall.tachyon_tun.mtu_fix=1".into()]);
        }
        let fwd_matches = existing
            .get("tachyon_lan_tun")
            .is_some_and(|(sec_type, opts)| {
                sec_type == "forwarding"
                    && opts.get("src").map(String::as_str) == Some("lan")
                    && opts.get("dest").map(String::as_str) == Some("tachyon")
            });
        if !fwd_matches {
            cmds.push(vec![
                "set".into(),
                "firewall.tachyon_lan_tun=forwarding".into(),
            ]);
            cmds.push(vec![
                "set".into(),
                "firewall.tachyon_lan_tun.src=lan".into(),
            ]);
            cmds.push(vec![
                "set".into(),
                "firewall.tachyon_lan_tun.dest=tachyon".into(),
            ]);
        }

        // Also forward any extra OpenWrt firewall zones matching `source_network_interfaces`
        // (e.g. WireGuard `wg0` / guest bridges) into the `tachyon` TUN zone so packets from
        // those interfaces are not dropped by fw4 before reaching `tun0`.
        let mut desired_extra_tun_fwds: std::collections::BTreeMap<String, String> =
            std::collections::BTreeMap::new();
        if !store.settings.source_network_interfaces.is_empty() {
            let src_ifaces_lc: Vec<String> = store
                .settings
                .source_network_interfaces
                .iter()
                .filter_map(|raw| sanitize_iface_pattern(raw))
                .map(|s| s.to_ascii_lowercase())
                .filter(|s| s != "lo" && s != "br-lan" && s != "lan")
                .collect();
            if !src_ifaces_lc.is_empty() {
                let mut zkeys: Vec<&String> = existing.keys().collect();
                zkeys.sort();
                for key in zkeys {
                    let (sec_type, opts) = &existing[key];
                    if sec_type != "zone" {
                        continue;
                    }
                    let zname = opts.get("name").map(String::as_str).unwrap_or("").trim();
                    if zname.is_empty()
                        || zname.eq_ignore_ascii_case("lan")
                        || zname.eq_ignore_ascii_case("wan")
                        || zname.eq_ignore_ascii_case("tachyon")
                    {
                        continue;
                    }
                    let zone_matches_src = opts
                        .get("network")
                        .into_iter()
                        .chain(opts.get("device"))
                        .flat_map(|v| v.split_whitespace())
                        .any(|tok| {
                            let t = tok.to_ascii_lowercase();
                            src_ifaces_lc.iter().any(|pat| {
                                if let Some(prefix) = pat.strip_suffix('*') {
                                    t.starts_with(prefix)
                                } else {
                                    t == *pat || t.strip_prefix("br-") == Some(pat.as_str())
                                }
                            })
                        });
                    if zone_matches_src {
                        let safe_id: String = zname
                            .chars()
                            .map(|c| {
                                if c.is_ascii_alphanumeric() {
                                    c.to_ascii_lowercase()
                                } else {
                                    '_'
                                }
                            })
                            .collect();
                        let fwd_key = format!("tachyon_src_{safe_id}_tun");
                        desired_extra_tun_fwds.insert(fwd_key, zname.to_string());
                    }
                }
            }
        }
        for (fwd_key, zname) in &desired_extra_tun_fwds {
            let extra_matches = existing.get(fwd_key).is_some_and(|(sec_type, opts)| {
                sec_type == "forwarding"
                    && opts.get("src").map(String::as_str) == Some(zname.as_str())
                    && opts.get("dest").map(String::as_str) == Some("tachyon")
            });
            if !extra_matches {
                cmds.push(vec!["set".into(), format!("firewall.{fwd_key}=forwarding")]);
                cmds.push(vec![
                    "set".into(),
                    format!("firewall.{fwd_key}.src={zname}"),
                ]);
                cmds.push(vec![
                    "set".into(),
                    format!("firewall.{fwd_key}.dest=tachyon"),
                ]);
            }
        }
        let mut stale_src_tun_keys: Vec<String> = existing
            .keys()
            .filter(|k| {
                k.starts_with("tachyon_src_")
                    && k.ends_with("_tun")
                    && !desired_extra_tun_fwds.contains_key(*k)
            })
            .cloned()
            .collect();
        stale_src_tun_keys.sort();
        for stale in stale_src_tun_keys {
            cmds.push(vec!["delete".into(), format!("firewall.{stale}")]);
        }
    } else {
        if existing.contains_key("tachyon_tun") {
            cmds.push(vec!["delete".into(), "firewall.tachyon_tun".into()]);
        }
        if existing.contains_key("tachyon_lan_tun") {
            cmds.push(vec!["delete".into(), "firewall.tachyon_lan_tun".into()]);
        }
        let mut stale_src_tun_keys: Vec<String> = existing
            .keys()
            .filter(|k| k.starts_with("tachyon_src_") && k.ends_with("_tun"))
            .cloned()
            .collect();
        stale_src_tun_keys.sort();
        for stale in stale_src_tun_keys {
            cmds.push(vec!["delete".into(), format!("firewall.{stale}")]);
        }
    }

    let mut ts_zone_name: Option<String> = None;
    let mut zone_keys: Vec<&String> = existing.keys().collect();
    zone_keys.sort();
    for key in zone_keys {
        let (sec_type, opts) = &existing[key];
        if sec_type != "zone" {
            continue;
        }
        let name_opt = opts.get("name").map(String::as_str).unwrap_or("").trim();
        let has_ts_dev = opts
            .get("device")
            .is_some_and(|v| v.split_whitespace().any(|t| t == "tailscale0"));
        let has_ts_net = opts.get("network").is_some_and(|v| {
            v.split_whitespace()
                .any(|t| t.eq_ignore_ascii_case("tailscale"))
        });
        if !(has_ts_dev || has_ts_net || name_opt.eq_ignore_ascii_case("tailscale")) {
            continue;
        }
        let input_accept = opts
            .get("input")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("ACCEPT"));
        if !input_accept {
            ts_zone_name = Some(if name_opt.is_empty() {
                "tailscale".to_string()
            } else {
                name_opt.to_string()
            });
            break;
        }
    }

    if store.settings.tailscale_web_access.trim() != "0"
        && store.settings.listen_port > 0
        && let Some(zone_name) = ts_zone_name
    {
        let port_str = store.settings.listen_port.to_string();
        let panel_matches = existing
            .get("tachyon_ts_panel")
            .is_some_and(|(sec_type, opts)| {
                sec_type == "rule"
                    && opts.get("target").map(String::as_str) == Some("ACCEPT")
                    && opts.get("dest_port").map(String::as_str) == Some(port_str.as_str())
                    && opts.get("proto").map(String::as_str) == Some("tcp")
                    && opts.get("src").map(String::as_str) == Some(zone_name.as_str())
                    && opts.get("enabled").map(String::as_str) == Some("1")
            });
        if !panel_matches {
            cmds.push(vec!["set".into(), "firewall.tachyon_ts_panel=rule".into()]);
            cmds.push(vec![
                "set".into(),
                "firewall.tachyon_ts_panel.name=Tachyon panel via Tailscale".into(),
            ]);
            cmds.push(vec![
                "set".into(),
                format!("firewall.tachyon_ts_panel.src={zone_name}"),
            ]);
            cmds.push(vec![
                "set".into(),
                format!("firewall.tachyon_ts_panel.dest_port={port_str}"),
            ]);
            cmds.push(vec![
                "set".into(),
                "firewall.tachyon_ts_panel.proto=tcp".into(),
            ]);
            cmds.push(vec![
                "set".into(),
                "firewall.tachyon_ts_panel.target=ACCEPT".into(),
            ]);
            cmds.push(vec![
                "set".into(),
                "firewall.tachyon_ts_panel.enabled=1".into(),
            ]);
        }
    } else if existing.contains_key("tachyon_ts_panel") {
        cmds.push(vec!["delete".into(), "firewall.tachyon_ts_panel".into()]);
    }

    #[cfg(feature = "server-inbounds")]
    {
        let sub_wan_port = crate::sub_wan::effective_sub_wan_port(store);
        let allow_sub_wan = store.settings.server_sub_wan_enabled
            && store.settings.server_subscription_enabled
            && crate::sub_wan::find_sub_wan_port_conflict(store, sub_wan_port).is_none();
        if allow_sub_wan {
            let port_str = sub_wan_port.to_string();
            let sub_matches = existing
                .get("tachyon_sub_wan")
                .is_some_and(|(sec_type, opts)| {
                    sec_type == "rule"
                        && opts.get("target").map(String::as_str) == Some("ACCEPT")
                        && opts.get("dest_port").map(String::as_str) == Some(port_str.as_str())
                        && opts.get("proto").map(String::as_str) == Some("tcp")
                        && opts.get("src").map(String::as_str) == Some("wan")
                        && opts.get("enabled").map(String::as_str) == Some("1")
                });
            if !sub_matches {
                cmds.push(vec!["set".into(), "firewall.tachyon_sub_wan=rule".into()]);
                cmds.push(vec![
                    "set".into(),
                    "firewall.tachyon_sub_wan.name=Tachyon Subscriptions HTTPS".into(),
                ]);
                cmds.push(vec![
                    "set".into(),
                    "firewall.tachyon_sub_wan.src=wan".into(),
                ]);
                cmds.push(vec![
                    "set".into(),
                    format!("firewall.tachyon_sub_wan.dest_port={port_str}"),
                ]);
                cmds.push(vec![
                    "set".into(),
                    "firewall.tachyon_sub_wan.proto=tcp".into(),
                ]);
                cmds.push(vec![
                    "set".into(),
                    "firewall.tachyon_sub_wan.target=ACCEPT".into(),
                ]);
                cmds.push(vec![
                    "set".into(),
                    "firewall.tachyon_sub_wan.enabled=1".into(),
                ]);
            }
        } else if existing.contains_key("tachyon_sub_wan") {
            cmds.push(vec!["delete".into(), "firewall.tachyon_sub_wan".into()]);
        }
    }

    cmds
}

const FW4_REPEAT_SYNC_COOLDOWN_SECS: u64 = 60;

fn should_skip_repeated_fw4_sync(
    prev: &mut Option<(String, u64)>,
    cmds_key: &str,
    now_secs: u64,
) -> bool {
    if let Some((last_key, last_ts)) = prev.as_ref()
        && last_key == cmds_key
        && now_secs.saturating_sub(*last_ts) < FW4_REPEAT_SYNC_COOLDOWN_SECS
    {
        return true;
    }
    *prev = Some((cmds_key.to_string(), now_secs));
    false
}

fn fw4_sync_cmds_fingerprint(cmds: &[Vec<String>]) -> String {
    cmds.iter()
        .map(|args| args.join("\x1f"))
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) async fn sync_openwrt_firewall_rules(store: &RouterStoreData) {
    use std::sync::{Mutex, OnceLock};
    static LAST_FW4_SYNC: OnceLock<Mutex<Option<(String, u64)>>> = OnceLock::new();

    if cfg!(not(target_os = "linux")) || !Path::new("/etc/config/firewall").is_file() {
        return;
    }
    let uci_show = match tokio::time::timeout(
        Duration::from_secs(3),
        Command::new("uci")
            .args(["-q", "show", "firewall"])
            .output(),
    )
    .await
    {
        Ok(Ok(out)) if out.status.success() => String::from_utf8_lossy(&out.stdout).into_owned(),
        Ok(Ok(out)) => {
            let code = out
                .status
                .code()
                .map_or_else(|| "signal".to_string(), |c| c.to_string());
            eprintln!("[tachyon] skip firewall sync: uci show firewall exited with {code}");
            return;
        }
        Ok(Err(err)) => {
            eprintln!("[tachyon] skip firewall sync: uci show firewall failed: {err}");
            return;
        }
        Err(_) => {
            eprintln!("[tachyon] skip firewall sync: uci show firewall timed out");
            return;
        }
    };
    let cmds = build_firewall_sync_commands(store, &uci_show);
    if cmds.is_empty() {
        return;
    }
    let cmds_key = fw4_sync_cmds_fingerprint(&cmds);
    let now_secs = crate::store::unix_now_u64();
    {
        let lock = LAST_FW4_SYNC.get_or_init(|| Mutex::new(None));
        if let Ok(mut guard) = lock.lock()
            && should_skip_repeated_fw4_sync(&mut guard, &cmds_key, now_secs)
        {
            return;
        }
    }
    for args in &cmds {
        let mut cmd = Command::new("uci");
        cmd.arg("-q")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for arg in args {
            cmd.arg(arg);
        }
        let _ = tokio::time::timeout(Duration::from_secs(3), cmd.status()).await;
    }
    let committed = matches!(
        tokio::time::timeout(
            Duration::from_secs(4),
            Command::new("uci")
                .args(["-q", "commit", "firewall"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status(),
        )
        .await,
        Ok(Ok(st)) if st.success()
    );
    if committed && Path::new("/etc/init.d/firewall").exists() {
        let _ = tokio::time::timeout(
            Duration::from_secs(8),
            Command::new("/etc/init.d/firewall").arg("reload").status(),
        )
        .await;
        // Re-apply fw4 guards after firewall reload flushes runtime chains
        sync_fw4_flow_offload_guard(store).await;
        sync_fw4_tproxy_input_guard(store).await;
    }
}

async fn sync_openwrt_firewall_rules_and_guard(store: &RouterStoreData) {
    sync_openwrt_firewall_rules(store).await;
    sync_fw4_flow_offload_guard(store).await;
    sync_fw4_tproxy_input_guard(store).await;
}

fn tcp_available_cc_has(content: &str, algo: &str) -> bool {
    content.split_whitespace().any(|tok| tok == algo)
}

async fn apply_sysctl_kv(key: &str, val: &str) -> bool {
    Command::new("sysctl")
        .args(["-w", &format!("{key}={val}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .is_ok_and(|s| s.success())
}

async fn read_sysctl_fast(key: &str) -> String {
    let proc_path = format!("/proc/sys/{}", key.replace('.', "/"));
    tokio::fs::read_to_string(&proc_path)
        .await
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

async fn ensure_tun_rp_filter_relaxed(store: &RouterStoreData) {
    if cfg!(not(target_os = "linux")) {
        return;
    }
    let tun_if =
        sanitize_iface_name(&store.settings.tun_interface).unwrap_or_else(|| "tun0".to_string());
    let tun_key = format!("net.ipv4.conf.{tun_if}.rp_filter");
    if read_sysctl_fast(&tun_key).await == "1" {
        let _ = apply_sysctl_kv(&tun_key, "0").await;
    }
    if read_sysctl_fast("net.ipv4.conf.all.rp_filter").await == "1" {
        let _ = apply_sysctl_kv("net.ipv4.conf.all.rp_filter", "2").await;
    }
}

fn normalize_module_name(module: &str) -> String {
    module.trim().replace('-', "_")
}

fn find_kernel_module_file(base_dir: &Path, module: &str, depth: usize) -> Option<PathBuf> {
    if depth > 4 {
        return None;
    }
    let target_norm = normalize_module_name(module);
    if target_norm.is_empty() {
        return None;
    }
    let rd = std::fs::read_dir(base_dir).ok()?;
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_kernel_module_file(&path, module, depth + 1) {
                return Some(found);
            }
        } else if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
            for ext in [".ko", ".ko.gz", ".ko.xz", ".ko.zst"] {
                if let Some(stem) = fname.strip_suffix(ext)
                    && normalize_module_name(stem) == target_norm
                {
                    return Some(path);
                }
            }
        }
    }
    None
}

#[derive(Debug, PartialEq, Eq)]
enum KernelModuleProbePlan {
    Skip,
    RunModprobe { fallback_ko: Option<PathBuf> },
}

fn modules_builtin_contains(base_dir: &Path, target_norm: &str) -> bool {
    let Ok(content) = std::fs::read_to_string(base_dir.join("modules.builtin")) else {
        return false;
    };
    let suffix = format!("{target_norm}.ko");
    let slash_suffix = format!("/{suffix}");
    content.lines().any(|line| {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return false;
        }
        let file_norm = trimmed
            .rsplit('/')
            .next()
            .map(normalize_module_name)
            .unwrap_or_default();
        file_norm == suffix || normalize_module_name(trimmed).ends_with(&slash_suffix)
    })
}

fn modules_alias_contains(base_dir: &Path, target_norm: &str) -> bool {
    let Ok(content) = std::fs::read_to_string(base_dir.join("modules.alias")) else {
        return false;
    };
    content.lines().any(|line| {
        let mut parts = line.split_whitespace();
        matches!(parts.next(), Some("alias"))
            && parts
                .next()
                .is_some_and(|alias_name| normalize_module_name(alias_name) == target_norm)
    })
}

fn resolve_kernel_module_probe_plan(
    module: &str,
    module_bases: &[PathBuf],
) -> KernelModuleProbePlan {
    let target_norm = normalize_module_name(module);
    if target_norm.is_empty() {
        return KernelModuleProbePlan::Skip;
    }
    let existing_bases: Vec<&PathBuf> = module_bases.iter().filter(|b| b.is_dir()).collect();
    if existing_bases.is_empty() {
        return KernelModuleProbePlan::RunModprobe { fallback_ko: None };
    }
    for base in &existing_bases {
        if let Some(ko_path) = find_kernel_module_file(base, module, 0) {
            return KernelModuleProbePlan::RunModprobe {
                fallback_ko: Some(ko_path),
            };
        }
    }
    for base in &existing_bases {
        if modules_builtin_contains(base, &target_norm) {
            return KernelModuleProbePlan::Skip;
        }
        if modules_alias_contains(base, &target_norm) {
            return KernelModuleProbePlan::RunModprobe { fallback_ko: None };
        }
    }
    KernelModuleProbePlan::Skip
}

pub(crate) async fn try_modprobe_quiet(module: &str) {
    let sys_name = normalize_module_name(module);
    if sys_name.is_empty() || std::path::Path::new("/sys/module").join(&sys_name).exists() {
        return;
    }
    let mod_name = module.to_string();
    let plan = tokio::task::spawn_blocking(move || {
        let mut bases = Vec::new();
        if let Ok(osrel) = std::fs::read_to_string("/proc/sys/kernel/osrelease") {
            let rel = osrel.trim();
            if !rel.is_empty() {
                let rel_dir = PathBuf::from("/lib/modules").join(rel);
                if rel_dir.is_dir() {
                    bases.push(rel_dir);
                }
            }
        }
        let root_mods = PathBuf::from("/lib/modules");
        if root_mods.is_dir() {
            bases.push(root_mods);
        }
        resolve_kernel_module_probe_plan(&mod_name, &bases)
    })
    .await
    .unwrap_or(KernelModuleProbePlan::RunModprobe { fallback_ko: None });

    let fallback_ko = match plan {
        KernelModuleProbePlan::Skip => return,
        KernelModuleProbePlan::RunModprobe { fallback_ko } => fallback_ko,
    };

    let ok = Command::new("modprobe")
        .arg(module)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .is_ok_and(|s| s.success());
    if ok {
        return;
    }
    if let Some(ko_path) = fallback_ko {
        let _ = Command::new("insmod")
            .arg(ko_path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
}

async fn apply_tcp_tuning_with_paths(
    settings: &GlobalSettings,
    conf_path: &Path,
    avail_cc_path: &Path,
) {
    let is_linux = cfg!(target_os = "linux");

    if !settings.tcp_bbr {
        if conf_path.exists() {
            let _ = std::fs::remove_file(conf_path);
        }
        if is_linux {
            if std::path::Path::new("/proc/sys/net/ipv4/tcp_congestion_control").exists()
                && read_sysctl_fast("net.ipv4.tcp_congestion_control").await != "cubic"
            {
                let _ = apply_sysctl_kv("net.ipv4.tcp_congestion_control", "cubic").await;
            }
            if std::path::Path::new("/proc/sys/net/core/default_qdisc").exists()
                && read_sysctl_fast("net.core.default_qdisc").await != "fq_codel"
            {
                let _ = apply_sysctl_kv("net.core.default_qdisc", "fq_codel").await;
            }
        }
    } else {
        let mut has_bbr = tokio::fs::read_to_string(avail_cc_path)
            .await
            .is_ok_and(|content| tcp_available_cc_has(&content, "bbr"));
        if !has_bbr && is_linux {
            try_modprobe_quiet("tcp_bbr").await;
            has_bbr = tokio::fs::read_to_string(avail_cc_path)
                .await
                .is_ok_and(|content| tcp_available_cc_has(&content, "bbr"));
        }
        if !has_bbr {
            if conf_path.exists() {
                let _ = std::fs::remove_file(conf_path);
            }
        } else {
            let mut chosen_qdisc = "fq_codel";
            if is_linux {
                let mut cur_qdisc = read_sysctl_fast("net.core.default_qdisc").await;
                if cur_qdisc != "fq" {
                    try_modprobe_quiet("sch_fq").await;
                    cur_qdisc = read_sysctl_fast("net.core.default_qdisc").await;
                }
                if cur_qdisc == "fq" || apply_sysctl_kv("net.core.default_qdisc", "fq").await {
                    chosen_qdisc = "fq";
                } else if cur_qdisc != "fq_codel" {
                    let _ = apply_sysctl_kv("net.core.default_qdisc", "fq_codel").await;
                }
                if read_sysctl_fast("net.ipv4.tcp_congestion_control").await != "bbr" {
                    let _ = apply_sysctl_kv("net.ipv4.tcp_congestion_control", "bbr").await;
                }
            }
            let conf_body = format!(
                "net.core.default_qdisc={chosen_qdisc}\nnet.ipv4.tcp_congestion_control=bbr\n"
            );
            if let Some(parent) = conf_path.parent()
                && !parent.as_os_str().is_empty()
            {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = crypto_gen::write_file_if_changed(conf_path, conf_body.as_bytes());
        }
    }

    if !is_linux {
        return;
    }

    let normalized = settings.tcp_profile.trim().to_ascii_lowercase();
    if (settings.tcp_bbr || normalized == "bbr")
        && read_sysctl_fast("net.ipv4.tcp_fastopen").await != "3"
    {
        let _ = apply_sysctl_kv("net.ipv4.tcp_fastopen", "3").await;
    }
    let buf_max = if system_total_ram_mb().is_some_and(|mb| mb < 256) {
        "2097152"
    } else {
        "4194304"
    };
    let pairs: &[(&str, &str)] = match normalized.as_str() {
        "low_latency" => &[
            ("net.ipv4.tcp_fastopen", "3"),
            ("net.ipv4.tcp_slow_start_after_idle", "0"),
            ("net.ipv4.tcp_notsent_lowat", "16384"),
        ],
        "throughput" | "default" | "" | "auto" | "windows" | "macos" | "ios" | "android"
        | "linux" => &[
            ("net.core.rmem_max", buf_max),
            ("net.core.wmem_max", buf_max),
            ("net.ipv4.tcp_fastopen", "3"),
        ],
        _ => return,
    };
    for (k, v) in pairs {
        if read_sysctl_fast(k).await != *v {
            let _ = apply_sysctl_kv(k, v).await;
        }
    }
}

pub async fn apply_tcp_tuning(settings: &GlobalSettings) {
    let conf_path = std::env::var("TACHYON_SYSCTL_BBR_CONF")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_SYSCTL_BBR_CONF));
    let avail_cc_path = std::env::var("TACHYON_PROC_TCP_AVAIL_CC")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_PROC_TCP_AVAIL_CC));
    apply_tcp_tuning_with_paths(settings, &conf_path, &avail_cc_path).await;
}

const SQM_MARKER_PATH: &str = "/tmp/tachyon-sqm-iface";

pub(crate) fn sanitize_iface_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 15 || matches!(trimmed, "." | "..") {
        return None;
    }
    if trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '@' | '+' | '-'))
    {
        Some(trimmed.to_string())
    } else {
        None
    }
}

pub(crate) fn sanitize_iface_pattern(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if let Some(prefix) = trimmed.strip_suffix('*') {
        if !prefix.is_empty()
            && !trimmed.contains("**")
            && trimmed.len() <= 15
            && let Some(clean_prefix) = sanitize_iface_name(prefix)
        {
            return Some(format!("{clean_prefix}*"));
        }
        return None;
    }
    sanitize_iface_name(trimmed)
}

fn system_total_ram_mb() -> Option<u64> {
    let raw = std::fs::read_to_string("/proc/meminfo").ok()?;
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb / 1024);
        }
    }
    None
}

async fn resolve_sqm_netdev(raw_iface: &str) -> Option<String> {
    let iface = sanitize_iface_name(raw_iface)?;
    if Path::new("/sys/class/net").join(&iface).exists() {
        return Some(iface);
    }
    if (Path::new("/sbin/ubus").exists() || Path::new("/bin/ubus").exists())
        && let Ok(Ok(out)) = tokio::time::timeout(
            Duration::from_secs(2),
            Command::new("ubus")
                .args(["call", &format!("network.interface.{iface}"), "status"])
                .output(),
        )
        .await
        && out.status.success()
        && let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout)
    {
        for key in ["l3_device", "device"] {
            if let Some(dev) = val.get(key).and_then(|v| v.as_str())
                && let Some(clean) = sanitize_iface_name(dev)
                && Path::new("/sys/class/net").join(&clean).exists()
            {
                return Some(clean);
            }
        }
    }
    if iface == "wan"
        && let Ok(route_txt) = std::fs::read_to_string("/proc/net/route")
    {
        for line in route_txt.lines().skip(1) {
            let mut cols = line.split_whitespace();
            let dev = cols.next().unwrap_or("");
            let dest = cols.next().unwrap_or("");
            if dest == "00000000"
                && let Some(clean) = sanitize_iface_name(dev)
                && Path::new("/sys/class/net").join(&clean).exists()
            {
                return Some(clean);
            }
        }
    }
    Some(iface)
}

pub(crate) fn resolve_sqm_cake_mode(diffserv_enabled: bool, has_device_qos: bool) -> &'static str {
    if diffserv_enabled || has_device_qos {
        "diffserv4"
    } else {
        "besteffort"
    }
}

pub(crate) fn build_cake_qdisc_args(iface: &str, upload_kbps: u32, mode: &str) -> Vec<String> {
    vec![
        "qdisc".to_string(),
        "replace".to_string(),
        "dev".to_string(),
        iface.to_string(),
        "root".to_string(),
        "cake".to_string(),
        "bandwidth".to_string(),
        format!("{upload_kbps}kbit"),
        mode.to_string(),
        "nat".to_string(),
    ]
}

pub(crate) fn effective_sqm_download_kbps(settings: &crate::store::GlobalSettings) -> u32 {
    if settings.qos_inbound_limit_kbps > 0 {
        settings.qos_inbound_limit_kbps
    } else {
        settings.sqm_download_kbps
    }
}

fn device_qos_dscp_for_profile(profile: &str) -> Option<&'static str> {
    match profile.trim().to_ascii_lowercase().as_str() {
        "gaming" => Some("cs4"),
        "bulk" => Some("cs1"),
        _ => None,
    }
}

fn device_qos_dscp_for_meta(
    meta: &crate::store::DeviceMeta,
    now_unix: i64,
) -> Option<&'static str> {
    let profile = meta.qos_profile.trim().to_ascii_lowercase();
    match profile.as_str() {
        "boost" => {
            if meta.qos_boost_until == 0 || meta.qos_boost_until > now_unix {
                Some("ef")
            } else {
                device_qos_dscp_for_profile(&meta.qos_base_profile)
            }
        }
        other => device_qos_dscp_for_profile(other),
    }
}

pub(crate) fn has_active_device_qos_rules(store: &RouterStoreData, now_unix: i64) -> bool {
    store.device_registry.iter().any(|(ip_raw, meta)| {
        ip_raw.trim().parse::<std::net::IpAddr>().is_ok()
            && device_qos_dscp_for_meta(meta, now_unix).is_some()
    })
}

pub(crate) fn build_device_qos_nft_rules(store: &RouterStoreData, now_unix: i64) -> Option<String> {
    let mut entries: Vec<(&String, &crate::store::DeviceMeta)> =
        store.device_registry.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));

    let mut rules = Vec::new();
    for (ip_raw, meta) in entries {
        let Ok(ip) = ip_raw.trim().parse::<std::net::IpAddr>() else {
            continue;
        };
        let Some(dscp) = device_qos_dscp_for_meta(meta, now_unix) else {
            continue;
        };
        match ip {
            std::net::IpAddr::V4(v4) => {
                rules.push(format!("        ip saddr {v4} ip dscp set {dscp}"));
                rules.push(format!("        ip daddr {v4} ip dscp set {dscp}"));
            }
            std::net::IpAddr::V6(v6) => {
                rules.push(format!("        ip6 saddr {v6} ip6 dscp set {dscp}"));
                rules.push(format!("        ip6 daddr {v6} ip6 dscp set {dscp}"));
            }
        }
    }
    if rules.is_empty() {
        return None;
    }
    Some(format!(
        "table inet tachyon_qos {{\n    chain mangle_forward {{\n        type filter hook forward priority mangle; policy accept;\n{}\n    }}\n}}\n",
        rules.join("\n")
    ))
}

async fn teardown_device_qos_nft() {
    if cfg!(not(target_os = "linux")) {
        return;
    }
    let _ = Command::new("nft")
        .args(["delete", "table", "inet", "tachyon_qos"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
}

pub async fn apply_device_qos_nft(store: &RouterStoreData) {
    if cfg!(not(target_os = "linux")) {
        return;
    }
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    match build_device_qos_nft_rules(store, now_unix) {
        Some(rules) => {
            teardown_device_qos_nft().await;
            let _ = apply_nft_stdin(&rules).await;
        }
        None => teardown_device_qos_nft().await,
    }
}

pub async fn apply_device_qos_stack(store: &RouterStoreData) {
    apply_device_qos_nft(store).await;
    apply_sqm_qdisc(store).await;
}

pub fn qos_tc_binary_available() -> bool {
    if cfg!(not(target_os = "linux")) {
        return false;
    }
    ["/sbin/tc", "/usr/sbin/tc", "/bin/tc", "/usr/bin/tc"]
        .iter()
        .any(|p| std::path::Path::new(p).exists())
}

pub fn probe_qos_runtime_status(store: &RouterStoreData) -> serde_json::Value {
    let tc_available = qos_tc_binary_available();
    let sqm_download_kbps = effective_sqm_download_kbps(&store.settings);
    let sqm_upload_kbps = store.settings.sqm_upload_kbps;
    let has_sqm_rates = sqm_upload_kbps > 0 || sqm_download_kbps > 0;
    let sqm_active = store.settings.smart_queue && tc_available && has_sqm_rates;
    let mode = if sqm_active {
        if store.settings.qos_cake_diffserv {
            "sqm_cake"
        } else {
            "sqm_fq_codel"
        }
    } else {
        "dscp_only"
    };
    serde_json::json!({
        "tc_available": tc_available,
        "smart_queue": store.settings.smart_queue,
        "cake_diffserv": store.settings.qos_cake_diffserv,
        "sqm_upload_kbps": sqm_upload_kbps,
        "sqm_download_kbps": sqm_download_kbps,
        "sqm_active": sqm_active,
        "dscp_only": !sqm_active,
        "mode": mode,
    })
}

async fn apply_sqm_qdisc(store: &RouterStoreData) {
    if cfg!(not(target_os = "linux")) {
        return;
    }
    if !store.settings.smart_queue {
        teardown_sqm_qdisc().await;
        return;
    }
    let Some(iface) = resolve_sqm_netdev(&store.settings.sqm_interface).await else {
        return;
    };
    if let Ok(prev) = std::fs::read_to_string(SQM_MARKER_PATH)
        && let Some(prev_iface) = sanitize_iface_name(&prev)
        && prev_iface != iface
    {
        let _ = Command::new("tc")
            .args(["qdisc", "del", "dev", &prev_iface, "root"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
        let _ = Command::new("tc")
            .args(["qdisc", "del", "dev", &prev_iface, "ingress"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }

    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let cake_mode = resolve_sqm_cake_mode(
        store.settings.qos_cake_diffserv,
        has_active_device_qos_rules(store, now_unix),
    );
    let mut applied = false;
    if store.settings.sqm_upload_kbps > 0 {
        let args = build_cake_qdisc_args(&iface, store.settings.sqm_upload_kbps, cake_mode);
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        applied = Command::new("tc")
            .args(&arg_refs)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .is_ok_and(|s| s.success());
    }
    if !applied {
        applied = Command::new("tc")
            .args(["qdisc", "replace", "dev", &iface, "root", "fq_codel"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .is_ok_and(|s| s.success());
    }
    let effective_dl_kbps = effective_sqm_download_kbps(&store.settings);
    if effective_dl_kbps > 0 {
        let dl_rate = format!("{}kbit", effective_dl_kbps);
        let burst_bytes = (u64::from(effective_dl_kbps) * 16).max(16384);
        let burst = format!("{burst_bytes}");
        let ingress_ok = Command::new("tc")
            .args([
                "qdisc", "replace", "dev", &iface, "handle", "ffff:", "ingress",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .is_ok_and(|s| s.success());
        if ingress_ok {
            let _ = Command::new("tc")
                .args([
                    "filter", "replace", "dev", &iface, "parent", "ffff:", "protocol", "all",
                    "u32", "match", "u32", "0", "0", "police", "rate", &dl_rate, "burst", &burst,
                    "drop",
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await;
        }
    } else {
        let _ = Command::new("tc")
            .args(["qdisc", "del", "dev", &iface, "ingress"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
    if applied {
        let _ = crypto_gen::write_file_if_changed(SQM_MARKER_PATH, iface.as_bytes());
    }
}

async fn teardown_sqm_qdisc() {
    if cfg!(not(target_os = "linux")) {
        return;
    }
    if let Ok(prev) = std::fs::read_to_string(SQM_MARKER_PATH) {
        if let Some(iface) = sanitize_iface_name(&prev) {
            let _ = Command::new("tc")
                .args(["qdisc", "del", "dev", &iface, "root"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await;
            let _ = Command::new("tc")
                .args(["qdisc", "del", "dev", &iface, "ingress"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await;
        }
        let _ = std::fs::remove_file(SQM_MARKER_PATH);
    }
}

#[inline]
const fn magicdns_release_on_teardown(preserve_fail_closed_dns: bool) -> bool {
    !preserve_fail_closed_dns
}

/// Remove `inet TachyonTable`, policy rules, dnsmasq overrides, Tailscale MagicDNS, and fail-closed kill-switch tables.
pub async fn restore_native_network_stack() -> anyhow::Result<()> {
    teardown_network_stack_with_mode_checked(false).await?;
    remove_kill_switch().await;
    Ok(())
}

/// Remove `inet TachyonTable` (or iptables `TACHYON_*` chains on Entware), policy routing rules and dnsmasq drop-in cleanly,
/// propagating lock-timeout or IPv6 FakeIP teardown errors on iptables platforms.
pub async fn teardown_network_stack_with_mode_checked(
    preserve_fail_closed_dns: bool,
) -> anyhow::Result<()> {
    if cfg!(not(target_os = "linux")) {
        return Ok(());
    }
    if crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables {
        crate::net_stack_iptables::teardown_iptables_network_stack_checked().await?;
        teardown_device_qos_nft().await;
        teardown_sqm_qdisc().await;
        return Ok(());
    }
    teardown_nftables_network_stack_with_mode(preserve_fail_closed_dns).await;
    Ok(())
}

/// Best-effort wrapper around `teardown_network_stack_with_mode_checked` for fire-and-forget callers.
pub async fn teardown_network_stack_with_mode(preserve_fail_closed_dns: bool) {
    if let Err(err) = teardown_network_stack_with_mode_checked(preserve_fail_closed_dns).await {
        eprintln!("[tachyon] network stack teardown incomplete: {err:#}");
    }
}

async fn teardown_nftables_network_stack_with_mode(preserve_fail_closed_dns: bool) {
    *nft_skeleton_lock().lock().await = None;
    let _ = Command::new("nft")
        .args(["delete", "table", "inet", "TachyonTable"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
    cleanup_policy_rules().await;
    let mut need_dnsmasq_restart = false;
    if preserve_fail_closed_dns {
        let _ = run_nft_quiet(
            &[
                "flush",
                "set",
                "inet",
                KILL_SWITCH_TABLE,
                KILL_SWITCH_GATE_SET,
            ],
            None,
        )
        .await;
    } else {
        let mut dnsmasq_changed = false;
        for dir in collect_dnsmasq_conf_dirs_in(Path::new("/tmp")) {
            if std::fs::remove_file(dir.join("tachyon.conf")).is_ok() {
                dnsmasq_changed = true;
            }
        }
        let dnsmasq_uci_restored = restore_dnsmasq_uci().await;
        if dnsmasq_changed || dnsmasq_uci_restored {
            need_dnsmasq_restart = true;
        }
    }
    let ts_dns_action = sync_tailscale_magicdns_with_apply(
        false,
        magicdns_release_on_teardown(preserve_fail_closed_dns),
        false,
    )
    .await;
    if need_dnsmasq_restart || ts_dns_action == Some("restart") {
        run_dnsmasq_init("restart").await;
    } else if ts_dns_action == Some("reload") {
        run_dnsmasq_init("reload").await;
    }
    remove_fw4_flow_offload_guard().await;
    remove_fw4_tproxy_input_guard().await;
    restore_odhcpd_lan_ipv6().await;
    teardown_device_qos_nft().await;
    teardown_sqm_qdisc().await;
}

pub(crate) async fn run_status_with_timeout(
    cmd: &mut Command,
    timeout: std::time::Duration,
) -> std::io::Result<std::process::ExitStatus> {
    cmd.kill_on_drop(true);
    match tokio::time::timeout(timeout, cmd.status()).await {
        Ok(res) => res,
        Err(_) => Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!("command timed out after {}ms", timeout.as_millis()),
        )),
    }
}

async fn run_ip_stdout_with_timeout(args: &[&str], timeout: std::time::Duration) -> Option<String> {
    let mut cmd = tokio_ip_command();
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::null());
    cmd.kill_on_drop(true);
    let out = tokio::time::timeout(timeout, cmd.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

static LAST_TPROXY_IPV6_APPLIED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn parse_fwmark_val_and_mask(tok: &str) -> Option<(String, Option<String>)> {
    let mut parts = tok.split('/');
    let val = parts
        .next()?
        .trim_start_matches("0x")
        .trim_start_matches('0');
    let mask_opt = match parts.next() {
        Some(m) => {
            if parts.next().is_some() {
                return None;
            }
            Some(
                m.trim_start_matches("0x")
                    .trim_start_matches('0')
                    .to_string(),
            )
        }
        None => None,
    };
    Some((val.to_string(), mask_opt))
}

fn rule_line_has_fwmark(line: &str, hex_no_prefix: &str) -> bool {
    let trimmed = hex_no_prefix.trim_start_matches('0');
    let tokens: Vec<&str> = line.split_whitespace().collect();
    for pair in tokens.windows(2) {
        if pair[0] != "fwmark" {
            continue;
        }
        let Some((norm_val, mask_opt)) = parse_fwmark_val_and_mask(pair[1]) else {
            continue;
        };
        if norm_val != trimmed {
            continue;
        }
        if let Some(norm_mask) = mask_opt
            && norm_mask != trimmed
        {
            continue;
        }
        return true;
    }
    false
}

/// Parse `rt_tables` content and return unique lowercase aliases mapped to `table_number`.
/// Format per iproute2: `<number> <name> [# comment]`, e.g. ASUSWRT-Merlin ships `100 wan0`.
fn parse_rt_tables_aliases(content: &str, table_number: &str) -> Vec<String> {
    let mut names = Vec::new();
    for raw_line in content.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let (Some(number), Some(name)) = (parts.next(), parts.next()) else {
            continue;
        };
        if number.eq_ignore_ascii_case(table_number) {
            let alias = name.to_ascii_lowercase();
            if !names.contains(&alias) {
                names.push(alias);
            }
        }
    }
    names
}

fn push_rt_tables_aliases_from_str(names: &mut Vec<String>, content: &str) {
    for alias in parse_rt_tables_aliases(content, TPROXY_ROUTE_TABLE) {
        if !names.contains(&alias) {
            names.push(alias);
        }
    }
}

/// Firmware `rt_tables` aliases (e.g. `wan0`) that resolve to the numeric TPROXY
/// route table (`100`). Read once per process from standard iproute2 locations.
pub(crate) fn tproxy_route_table_aliases() -> &'static [String] {
    static ALIASES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    ALIASES.get_or_init(|| {
        let mut names = Vec::new();
        for path in [
            "/etc/iproute2/rt_tables",
            "/opt/etc/iproute2/rt_tables",
            "/usr/share/iproute2/rt_tables",
        ] {
            if let Ok(raw) = std::fs::read_to_string(path) {
                push_rt_tables_aliases_from_str(&mut names, &raw);
            }
        }
        for dir in ["/etc/iproute2/rt_tables.d", "/opt/etc/iproute2/rt_tables.d"] {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|ext| ext.to_str()) == Some("conf")
                        && let Ok(raw) = std::fs::read_to_string(&path)
                    {
                        push_rt_tables_aliases_from_str(&mut names, &raw);
                    }
                }
            }
        }
        names
    })
}

/// True when a rule/route table token refers to the TPROXY route table: the numeric id,
/// the `tachyon` alias, or a firmware alias from `rt_tables`.
fn is_tproxy_route_table_token(token: &str, aliases: &[String]) -> bool {
    let token = token.trim().to_ascii_lowercase();
    !token.is_empty()
        && (token == TPROXY_ROUTE_TABLE
            || token == "tachyon"
            || aliases.iter().any(|a| a == &token))
}

fn rule_line_table_is_tproxy_with_aliases(line: &str, aliases: &[String]) -> bool {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    tokens.windows(2).any(|pair| {
        (pair[0] == "lookup" || pair[0] == "table") && is_tproxy_route_table_token(pair[1], aliases)
    })
}

fn rule_line_has_iif_lo(line: &str) -> bool {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    tokens
        .windows(2)
        .any(|pair| pair[0] == "iif" && pair[1] == "lo")
}

/// Parse priority prefix `<pref>:` at index 0.
fn parse_rule_priority(tok: &str) -> Option<u32> {
    let digits = tok.strip_suffix(':')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u32>().ok()
}

/// Detect an unconditional `<pref>: from all (lookup|table) main [proto <p>]` rule
/// and return its priority. Conditional `lookup main` rules (e.g. Keenetic `10: from all
/// fwmark 0xffffa00 lookup main` or `97: from all iif lo fwmark ... lookup main`) return `None`.
fn parse_unconditional_main_rule_pref(line: &str) -> Option<u32> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let pref = parse_rule_priority(tokens.first().copied()?)?;
    let mut i = 1usize;
    let mut saw_from_all = false;
    let mut saw_main = false;
    let mut saw_proto = false;
    while i < tokens.len() {
        match tokens[i] {
            "from" => {
                if saw_from_all || tokens.get(i + 1).copied() != Some("all") {
                    return None;
                }
                saw_from_all = true;
                i += 2;
            }
            "lookup" | "table" => {
                if saw_main || tokens.get(i + 1).copied() != Some("main") {
                    return None;
                }
                saw_main = true;
                i += 2;
            }
            "proto" => {
                if saw_proto || tokens.get(i + 1).is_none() {
                    return None;
                }
                saw_proto = true;
                i += 2;
            }
            _ => return None,
        }
    }
    if saw_from_all && saw_main {
        Some(pref)
    } else {
        None
    }
}

/// Strict allowlist parser for global unscoped TProxy RPDB rules (`pref 98`/`99`):
/// `<pref>: from all fwmark <val>/<mask> (lookup|table) (100|tachyon|<rt_tables alias>) [proto <p>]`
/// Requires an explicit numeric priority and an explicit single-bit mask (`mask == val`) so
/// exact-match rules without a mask and any scoping/suppressing modifiers (`iif`, `oif`,
/// `not`, `from <cidr>`, `suppress_prefixlength`, `tun_id`, etc.) are rejected.
fn parse_strict_global_tproxy_rule(line: &str) -> Option<(u32, String)> {
    parse_strict_global_tproxy_rule_with_aliases(line, tproxy_route_table_aliases())
}

fn parse_strict_global_tproxy_rule_with_aliases(
    line: &str,
    aliases: &[String],
) -> Option<(u32, String)> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let pref = parse_rule_priority(tokens.first().copied()?)?;
    let mut i = 1usize;
    let mut saw_from_all = false;
    let mut saw_tproxy_tbl = false;
    let mut saw_proto = false;
    let mut fwmark_val: Option<String> = None;
    while i < tokens.len() {
        match tokens[i] {
            "from" => {
                if saw_from_all || tokens.get(i + 1).copied() != Some("all") {
                    return None;
                }
                saw_from_all = true;
                i += 2;
            }
            "fwmark" => {
                if fwmark_val.is_some() {
                    return None;
                }
                let tok = *tokens.get(i + 1)?;
                let (val, mask_opt) = parse_fwmark_val_and_mask(tok)?;
                let mask = mask_opt?;
                if val.is_empty() || mask != val {
                    return None;
                }
                fwmark_val = Some(val);
                i += 2;
            }
            "lookup" | "table" => {
                if saw_tproxy_tbl {
                    return None;
                }
                let tbl = *tokens.get(i + 1)?;
                if !is_tproxy_route_table_token(tbl, aliases) {
                    return None;
                }
                saw_tproxy_tbl = true;
                i += 2;
            }
            "proto" => {
                if saw_proto || tokens.get(i + 1).is_none() {
                    return None;
                }
                saw_proto = true;
                i += 2;
            }
            _ => return None,
        }
    }
    if saw_from_all && saw_tproxy_tbl {
        fwmark_val.map(|v| (pref, v))
    } else {
        None
    }
}

pub(crate) fn has_legacy_tproxy_rpdb_conflict(rules_output: &str) -> bool {
    has_legacy_tproxy_rpdb_conflict_with_aliases(rules_output, tproxy_route_table_aliases())
}

fn has_legacy_tproxy_rpdb_conflict_with_aliases(rules_output: &str, aliases: &[String]) -> bool {
    rules_output.lines().any(|raw| {
        let line = raw.trim().to_ascii_lowercase();
        let is_legacy_mark = rule_line_has_fwmark(&line, "4000000");
        if !is_legacy_mark {
            return false;
        }
        let is_iif_lo = rule_line_has_iif_lo(&line);
        let is_main_tbl = line
            .split_whitespace()
            .collect::<Vec<_>>()
            .windows(2)
            .any(|p| (p[0] == "lookup" || p[0] == "table") && p[1] == "main");
        (rule_line_table_is_tproxy_with_aliases(&line, aliases) && !is_iif_lo)
            || (is_main_tbl && is_iif_lo)
    })
}

pub(crate) fn has_strict_tproxy_rpdb_rule(
    rules_output: &str,
    expected_pref: u32,
    expected_mark_hex: &str,
) -> bool {
    let want = expected_mark_hex
        .trim_start_matches("0x")
        .trim_start_matches('0')
        .to_ascii_lowercase();
    rules_output.lines().any(|raw| {
        let line = raw.trim().to_ascii_lowercase();
        parse_strict_global_tproxy_rule(&line)
            .is_some_and(|(pref, mark)| pref == expected_pref && mark == want)
    })
}

pub(crate) fn has_strict_tproxy_iif_lo_rule(
    rules_output: &str,
    expected_pref: u32,
    expected_mark_hex: &str,
) -> bool {
    let want = expected_mark_hex
        .trim_start_matches("0x")
        .trim_start_matches('0')
        .to_ascii_lowercase();
    rules_output.lines().any(|raw| {
        let line = raw.trim().to_ascii_lowercase();
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let Some(pref) = tokens.first().copied().and_then(parse_rule_priority) else {
            return false;
        };
        if pref != expected_pref {
            return false;
        }
        let mut i = 1usize;
        let mut saw_from = false;
        let mut saw_iif_lo = false;
        let mut saw_main = false;
        let mut saw_proto = false;
        let mut saw_mark = false;
        while i < tokens.len() {
            match tokens[i] {
                "from" => {
                    if saw_from || tokens.get(i + 1).copied() != Some("all") {
                        return false;
                    }
                    saw_from = true;
                    i += 2;
                }
                "iif" => {
                    if saw_iif_lo || tokens.get(i + 1).copied() != Some("lo") {
                        return false;
                    }
                    saw_iif_lo = true;
                    i += 2;
                }
                "fwmark" => {
                    if saw_mark {
                        return false;
                    }
                    let Some(tok) = tokens.get(i + 1).copied() else {
                        return false;
                    };
                    let Some((val, Some(mask))) = parse_fwmark_val_and_mask(tok) else {
                        return false;
                    };
                    if val != want || mask != want {
                        return false;
                    }
                    saw_mark = true;
                    i += 2;
                }
                "lookup" | "table" => {
                    if saw_main || tokens.get(i + 1).copied() != Some("main") {
                        return false;
                    }
                    saw_main = true;
                    i += 2;
                }
                "proto" => {
                    if saw_proto || tokens.get(i + 1).is_none() {
                        return false;
                    }
                    saw_proto = true;
                    i += 2;
                }
                _ => return false,
            }
        }
        saw_from && saw_iif_lo && saw_main && saw_mark
    })
}

pub(crate) fn has_tproxy_rpdb_rules(rules_output: &str) -> bool {
    has_tproxy_rpdb_rules_with_aliases(rules_output, tproxy_route_table_aliases())
}

fn has_tproxy_rpdb_rules_with_aliases(rules_output: &str, aliases: &[String]) -> bool {
    let expected_lo_pref: u32 = TPROXY_RULE_PRIO_LO.parse().unwrap_or(97);
    let expected_lan_pref: u32 = TPROXY_RULE_PRIO_LAN.parse().unwrap_or(98);
    let expected_router_pref: u32 = TPROXY_RULE_PRIO_ROUTER.parse().unwrap_or(99);
    let mut min_main_pref: u32 = 32766;
    let mut lan_pref: Option<u32> = None;
    let mut router_pref: Option<u32> = None;
    let has_lo_rule = has_strict_tproxy_iif_lo_rule(rules_output, expected_lo_pref, TPROXY_FWMARK);
    let has_legacy_conflict = has_legacy_tproxy_rpdb_conflict_with_aliases(rules_output, aliases);
    for raw in rules_output.lines() {
        let line = raw.trim().to_ascii_lowercase();
        if let Some(main_pref) = parse_unconditional_main_rule_pref(&line) {
            min_main_pref = min_main_pref.min(main_pref);
        }
        if let Some((pref, mark)) = parse_strict_global_tproxy_rule_with_aliases(&line, aliases) {
            if mark == "20000000" && pref == expected_lan_pref {
                lan_pref = Some(pref);
            } else if mark == "10000000" && pref == expected_router_pref {
                router_pref = Some(pref);
            }
        }
    }
    has_lo_rule
        && expected_lo_pref < min_main_pref
        && lan_pref.is_some_and(|p| p < min_main_pref)
        && router_pref.is_some_and(|p| p < min_main_pref)
        && !has_legacy_conflict
}

pub(crate) fn has_tproxy_local_route(route_output: &str, ipv6: bool) -> bool {
    let any_cidr = if ipv6 { "::/0" } else { "0.0.0.0/0" };
    route_output.lines().any(|raw| {
        let line = raw.trim().to_ascii_lowercase();
        line.starts_with("local ")
            && line.contains("dev lo")
            && line
                .split_whitespace()
                .any(|w| w == "default" || w == any_cidr || (ipv6 && w == "any"))
    })
}

pub(crate) async fn inspect_tproxy_policy_routing_active(check_ipv6: bool) -> bool {
    if cfg!(not(target_os = "linux")) {
        return true;
    }
    let to = std::time::Duration::from_secs(3);
    let Some(v4_rules) = run_ip_stdout_with_timeout(&["rule", "show"], to).await else {
        return false;
    };
    if !has_tproxy_rpdb_rules(&v4_rules) {
        return false;
    }
    let Some(v4_routes) =
        run_ip_stdout_with_timeout(&["route", "show", "table", TPROXY_ROUTE_TABLE], to).await
    else {
        return false;
    };
    if !has_tproxy_local_route(&v4_routes, false) {
        return false;
    }
    if check_ipv6 {
        let Some(v6_rules) = run_ip_stdout_with_timeout(&["-6", "rule", "show"], to).await else {
            return false;
        };
        if !has_tproxy_rpdb_rules(&v6_rules) {
            return false;
        }
        let Some(v6_routes) =
            run_ip_stdout_with_timeout(&["-6", "route", "show", "table", TPROXY_ROUTE_TABLE], to)
                .await
        else {
            return false;
        };
        if !has_tproxy_local_route(&v6_routes, true) {
            return false;
        }
    }
    true
}

/// Check if `table inet TachyonTable` (or iptables `TACHYON_*` hooks on Entware) is currently loaded in the kernel.
pub async fn check_nft_table_active() -> bool {
    check_nft_table_active_for_mode("").await
}

/// Kernel capability probe result for native eBPF TC (`bpf_sk_assign`) mode.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EbpfKernelSupport {
    pub supported: bool,
    pub tcx_supported: bool,
    pub kernel_release: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Probe Linux kernel eBPF TC (`LPM_TRIE` + `SCHED_CLS` + `bpf_sk_assign`) once and cache.
pub fn probe_ebpf_tc_support() -> EbpfKernelSupport {
    static CACHED: std::sync::OnceLock<EbpfKernelSupport> = std::sync::OnceLock::new();
    CACHED.get_or_init(probe_ebpf_tc_support_uncached).clone()
}

#[cfg(target_os = "linux")]
fn probe_ebpf_tc_support_uncached() -> EbpfKernelSupport {
    let release = std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();

    #[cfg(target_arch = "x86_64")]
    const SYS_BPF: core::ffi::c_long = 321;
    #[cfg(target_arch = "x86")]
    const SYS_BPF: core::ffi::c_long = 357;
    #[cfg(any(target_arch = "aarch64", target_arch = "riscv64"))]
    const SYS_BPF: core::ffi::c_long = 280;
    #[cfg(target_arch = "arm")]
    const SYS_BPF: core::ffi::c_long = 386;
    #[cfg(target_arch = "mips")]
    const SYS_BPF: core::ffi::c_long = 4355;
    #[cfg(target_arch = "mips64")]
    const SYS_BPF: core::ffi::c_long = 5315;
    #[cfg(not(any(
        target_arch = "x86_64",
        target_arch = "x86",
        target_arch = "aarch64",
        target_arch = "riscv64",
        target_arch = "arm",
        target_arch = "mips",
        target_arch = "mips64"
    )))]
    return EbpfKernelSupport {
        supported: false,
        tcx_supported: false,
        kernel_release: release,
        reason: Some("unsupported architecture for SYS_bpf probe".to_string()),
    };

    unsafe extern "C" {
        fn syscall(num: core::ffi::c_long, ...) -> core::ffi::c_long;
        fn close(fd: i32) -> i32;
    }

    const BPF_MAP_CREATE: core::ffi::c_long = 0;
    const BPF_PROG_LOAD: core::ffi::c_long = 5;
    const BPF_LINK_CREATE: core::ffi::c_long = 28;
    const BPF_MAP_TYPE_LPM_TRIE: u32 = 11;
    const BPF_F_NO_PREALLOC: u32 = 1;
    const BPF_PROG_TYPE_SCHED_CLS: u32 = 3;
    const BPF_TCX_INGRESS: u32 = 46;

    let mut map_attr = [0u8; 128];
    map_attr[0..4].copy_from_slice(&BPF_MAP_TYPE_LPM_TRIE.to_ne_bytes());
    map_attr[4..8].copy_from_slice(&8u32.to_ne_bytes());
    map_attr[8..12].copy_from_slice(&8u32.to_ne_bytes());
    map_attr[12..16].copy_from_slice(&16u32.to_ne_bytes());
    map_attr[16..20].copy_from_slice(&BPF_F_NO_PREALLOC.to_ne_bytes());
    let map_fd = unsafe {
        syscall(
            SYS_BPF,
            BPF_MAP_CREATE,
            map_attr.as_mut_ptr(),
            map_attr.len(),
        )
    };
    if map_fd < 0 {
        let err = std::io::Error::last_os_error();
        return EbpfKernelSupport {
            supported: false,
            tcx_supported: false,
            kernel_release: release,
            reason: Some(format!("BPF_MAP_CREATE(LPM_TRIE) failed: {err}")),
        };
    }
    unsafe {
        close(map_fd as i32);
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Insn {
        code: u8,
        regs: u8,
        off: i16,
        imm: i32,
    }
    const fn insn(code: u8, dst: u8, src: u8, off: i16, imm: i32) -> Insn {
        #[cfg(target_endian = "little")]
        let regs = (dst & 0x0f) | ((src & 0x0f) << 4);
        #[cfg(target_endian = "big")]
        let regs = (src & 0x0f) | ((dst & 0x0f) << 4);
        Insn {
            code,
            regs,
            off,
            imm,
        }
    }
    // Minimal SCHED_CLS probe touching bpf_sk_lookup_tcp(84) + bpf_sk_assign(124) + bpf_sk_release(86)
    let prog = [
        insn(0xbf, 6, 1, 0, 0),                                            // r6 = skb
        insn(0x62, 10, 0, -16, 0),                                         // saddr = 0
        insn(0x62, 10, 0, -12, u32::from_ne_bytes([127, 0, 0, 1]) as i32), // daddr = 127.0.0.1
        insn(0x6a, 10, 0, -8, 0),                                          // sport = 0
        insn(0x6a, 10, 0, -6, 1602u16.to_be() as i32),
        insn(0xbf, 1, 6, 0, 0),
        insn(0xbf, 2, 10, 0, 0),
        insn(0x07, 2, 0, 0, -16),
        insn(0xb7, 3, 0, 0, 12),
        insn(0xb7, 4, 0, 0, -1),
        insn(0xb7, 5, 0, 0, 0),
        insn(0x85, 0, 0, 0, 84), // bpf_sk_lookup_tcp
        insn(0x15, 0, 0, 7, 0),  // if r0 == 0 goto exit
        insn(0xbf, 7, 0, 0, 0),
        insn(0xbf, 1, 6, 0, 0),
        insn(0xbf, 2, 7, 0, 0),
        insn(0xb7, 3, 0, 0, 0),
        insn(0x85, 0, 0, 0, 124), // bpf_sk_assign
        insn(0xbf, 1, 7, 0, 0),
        insn(0x85, 0, 0, 0, 86), // bpf_sk_release
        insn(0xb7, 0, 0, 0, 0),
        insn(0x95, 0, 0, 0, 0),
    ];
    let lic = c"GPL";
    let mut prog_attr = [0u8; 160];
    prog_attr[0..4].copy_from_slice(&BPF_PROG_TYPE_SCHED_CLS.to_ne_bytes());
    prog_attr[4..8].copy_from_slice(&(prog.len() as u32).to_ne_bytes());
    prog_attr[8..16].copy_from_slice(&(prog.as_ptr() as usize as u64).to_ne_bytes());
    prog_attr[16..24].copy_from_slice(&(lic.as_ptr() as usize as u64).to_ne_bytes());
    let prog_fd = unsafe {
        syscall(
            SYS_BPF,
            BPF_PROG_LOAD,
            prog_attr.as_mut_ptr(),
            prog_attr.len(),
        )
    };
    if prog_fd < 0 {
        let err = std::io::Error::last_os_error();
        return EbpfKernelSupport {
            supported: false,
            tcx_supported: false,
            kernel_release: release,
            reason: Some(format!("SCHED_CLS bpf_sk_assign unsupported: {err}")),
        };
    }

    let mut link_attr = [0u8; 64];
    link_attr[0..4].copy_from_slice(&(prog_fd as u32).to_ne_bytes());
    link_attr[4..8].copy_from_slice(&1u32.to_ne_bytes()); // lo ifindex
    link_attr[8..12].copy_from_slice(&BPF_TCX_INGRESS.to_ne_bytes());
    let link_fd = unsafe {
        syscall(
            SYS_BPF,
            BPF_LINK_CREATE,
            link_attr.as_mut_ptr(),
            link_attr.len(),
        )
    };
    let tcx_supported = if link_fd >= 0 {
        unsafe {
            close(link_fd as i32);
        }
        true
    } else {
        false
    };
    unsafe {
        close(prog_fd as i32);
    }

    let cls_bpf_available = tcx_supported
        || Path::new("/sys/module/cls_bpf").exists()
        || std::fs::read_to_string("/proc/modules")
            .map(|m| m.lines().any(|l| l.starts_with("cls_bpf ")))
            .unwrap_or(false);
    let supported = tcx_supported || cls_bpf_available;

    EbpfKernelSupport {
        supported,
        tcx_supported,
        kernel_release: release,
        reason: if supported {
            None
        } else {
            Some("neither TCX (Linux 6.6+) nor cls_bpf (kmod-sched-bpf) is available".to_string())
        },
    }
}

#[cfg(not(target_os = "linux"))]
fn probe_ebpf_tc_support_uncached() -> EbpfKernelSupport {
    EbpfKernelSupport {
        supported: false,
        tcx_supported: false,
        kernel_release: std::env::consts::OS.to_string(),
        reason: Some("eBPF TC requires Linux >= 5.7".to_string()),
    }
}

/// Resolve the effective runtime interception mode (`"ebpf"` falls back to `"tproxy"`
/// on kernels without eBPF TC support when `ebpf_auto_fallback_tproxy` is enabled).
pub fn effective_proxy_mode_for_runtime(store: &RouterStoreData) -> &'static str {
    match store
        .settings
        .proxy_mode
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "tun" => "tun",
        "socks" => "socks",
        "ebpf"
            if !store.settings.ebpf_auto_fallback_tproxy
                || (probe_ebpf_tc_support().supported && !ebpf_runtime_fallback_active()) =>
        {
            "ebpf"
        }
        _ => "tproxy",
    }
}

/// LAN interfaces to attach the eBPF TC ingress program onto.
pub(crate) fn effective_ebpf_interfaces(store: &RouterStoreData) -> Vec<String> {
    let mut explicit = Vec::new();
    for raw in &store.settings.ebpf_interfaces {
        if let Some(clean) = sanitize_iface_name(raw)
            && !explicit.iter().any(|x| x == &clean)
        {
            explicit.push(clean);
        }
    }
    if !explicit.is_empty() {
        return explicit;
    }
    let candidates = collect_ebpf_source_ifaces(store);
    #[cfg(all(target_os = "linux", not(test)))]
    {
        let live: Vec<String> = candidates
            .iter()
            .filter(|iface| Path::new("/sys/class/net").join(iface).exists())
            .cloned()
            .collect();
        if !live.is_empty() {
            return live;
        }
    }
    candidates
}

fn collect_ebpf_src_targets(store: &RouterStoreData) -> (Vec<String>, Vec<String>, Vec<String>) {
    let cond_map: HashMap<&str, &crate::store::TrafficCondition> = store
        .conditions
        .iter()
        .map(|c| (c.id.as_str(), c))
        .collect();
    let mut src_v4 = Vec::new();
    let mut src_v6 = Vec::new();
    let mut src_macs = Vec::new();
    let mut seen_src_v4 = std::collections::HashSet::new();
    let mut seen_src_v6 = std::collections::HashSet::new();
    let mut seen_src_macs = std::collections::HashSet::new();
    let mut stack_conds: Vec<&str> = Vec::new();
    let mut seen_conds: std::collections::HashSet<&str> = std::collections::HashSet::new();

    for sec in store.sections.iter().filter(|s| s.enabled) {
        if sec.source_scope_failed_closed() {
            continue;
        }
        let act = sec.action.trim().to_ascii_lowercase();
        let ctype = sec.connection_type.trim().to_ascii_lowercase();
        if matches!(act.as_str(), "direct" | "bypass" | "hosts" | "dns")
            || matches!(ctype.as_str(), "direct" | "bypass" | "hosts" | "dns")
        {
            continue;
        }
        let sec_macs = sec.effective_source_macs();
        for tok in sec
            .fully_routed_ips
            .iter()
            .chain(sec.source_ip_cidr.iter())
            .chain(sec_macs.iter())
        {
            push_selective_ip_unique(
                &mut src_v4,
                &mut src_v6,
                Some(&mut src_macs),
                &mut seen_src_v4,
                &mut seen_src_v6,
                &mut seen_src_macs,
                tok,
            );
        }
        for cref in &sec.condition_refs {
            stack_conds.push(cref.as_str());
        }
    }

    while let Some(cid) = stack_conds.pop() {
        if !seen_conds.insert(cid) {
            continue;
        }
        let Some(cond) = cond_map.get(cid) else {
            continue;
        };
        if !cond.enabled || cond.source_scope_failed_closed() {
            continue;
        }
        let cond_ports = normalize_nft_port_tokens(&cond.ports);
        let cond_l4 = match cond.l4_proto.trim().to_ascii_lowercase().as_str() {
            "tcp" => "tcp",
            "udp" => "udp",
            _ => "",
        };
        if cond_ports.is_empty() && cond_l4.is_empty() {
            let cond_macs = cond.effective_source_macs();
            for tok in cond
                .client_ips
                .iter()
                .chain(cond.fully_routed_ips.iter())
                .chain(cond_macs.iter())
            {
                push_selective_ip_unique(
                    &mut src_v4,
                    &mut src_v6,
                    Some(&mut src_macs),
                    &mut seen_src_v4,
                    &mut seen_src_v6,
                    &mut seen_src_macs,
                    tok,
                );
            }
        }
        for child in &cond.children {
            stack_conds.push(child.as_str());
        }
    }

    (src_v4, src_v6, src_macs)
}

/// True if the store has any MAC address targets that affect eBPF policy clients
/// (`excluded_ips`, `fully_routed_ips`, `source_ip_cidr`, `source_macs`, or linked conditions).
pub(crate) fn store_has_ebpf_mac_targets(store: &RouterStoreData) -> bool {
    if store
        .settings
        .excluded_ips
        .iter()
        .chain(store.settings.selective_full_intercept_clients.iter())
        .any(|s| crate::store::is_mac_address(s))
    {
        return true;
    }
    let (_, _, src_macs) = collect_ebpf_src_targets(store);
    !src_macs.is_empty()
}

/// Build the live `EbpfPolicy` JSON payload synced into `tachyon-core` config and `/tachyon/ebpf/policy`.
pub(crate) fn build_ebpf_policy_json(
    store: &RouterStoreData,
    ipv6_active: bool,
) -> serde_json::Value {
    build_ebpf_policy_json_with_tables(store, ipv6_active, None)
}

pub(crate) fn build_ebpf_policy_json_with_tables(
    store: &RouterStoreData,
    ipv6_active: bool,
    tables: Option<(&str, &str)>,
) -> serde_json::Value {
    let (selective, dst_v4, dst_v6, src_v4, src_v6, src_macs) =
        if selective_tproxy_base_eligible(store) {
            let targets = collect_selective_tproxy_targets_with_ipv6(store, ipv6_active);
            let selective = !targets.has_unresolved_ip_targets;
            (
                selective,
                targets.dst_v4,
                targets.dst_v6,
                targets.src_v4,
                targets.src_v6,
                targets.src_macs,
            )
        } else {
            let (src_v4, src_v6, src_macs) = collect_ebpf_src_targets(store);
            (false, Vec::new(), Vec::new(), src_v4, src_v6, src_macs)
        };

    // In `full` mode all external traffic is proxied except `direct_cidrs` and `direct` clients,
    // so `proxy_cidrs` stays empty instead of serializing 60k+ selective destination CIDRs.
    let mut proxy_cidrs = Vec::new();
    if selective {
        let mut seen_proxy_cidrs = std::collections::HashSet::new();
        if store.settings.fakeip_enabled {
            let f4 = store.settings.fakeip_inet4_range.trim();
            let f4_cidr = if f4.is_empty() {
                "198.18.0.0/15".to_string()
            } else {
                f4.to_string()
            };
            if seen_proxy_cidrs.insert(f4_cidr.clone()) {
                proxy_cidrs.push(f4_cidr);
            }
            if ipv6_active {
                let f6 = store.settings.fakeip_inet6_range.trim();
                let f6_cidr = if f6.is_empty() {
                    crate::store::DEFAULT_FAKEIP_V6.to_string()
                } else {
                    f6.to_string()
                };
                if seen_proxy_cidrs.insert(f6_cidr.clone()) {
                    proxy_cidrs.push(f6_cidr);
                }
            }
        }
        if embedded_tailscale_enabled(store) && !native_tailscale_enabled(store) {
            let ts_v4 = "100.64.0.0/10".to_string();
            if seen_proxy_cidrs.insert(ts_v4.clone()) {
                proxy_cidrs.push(ts_v4);
            }
            if ipv6_active {
                let ts_v6 = "fd7a:115c:a1e0::/48".to_string();
                if seen_proxy_cidrs.insert(ts_v6.clone()) {
                    proxy_cidrs.push(ts_v6);
                }
            }
        }
        for raw in dst_v4.into_iter().chain(dst_v6) {
            for cidr in expand_cidr_or_range_token(&raw) {
                if seen_proxy_cidrs.insert(cidr.clone()) {
                    proxy_cidrs.push(cidr);
                }
            }
        }
    }

    let resolve_targets = |items: &[String]| -> Vec<String> {
        match tables {
            Some((arp, leases)) => {
                crate::config_gen::resolve_device_targets_with_tables(items, arp, leases)
            }
            None => crate::config_gen::resolve_device_targets_to_cidrs(items),
        }
    };

    let mut clients = Vec::new();
    let mut seen_clients = std::collections::HashSet::new();
    for cidr in resolve_targets(&store.settings.excluded_ips) {
        if let Some(norm) = crate::config_gen::parse_valid_cidr_token(&cidr)
            && (ipv6_active || !norm.contains(':'))
            && seen_clients.insert(norm.clone())
        {
            clients.push(serde_json::json!({
                "cidr": norm,
                "action": "direct"
            }));
        }
    }
    for ip in src_v4.iter().chain(src_v6.iter()) {
        for expanded in expand_cidr_or_range_token(ip) {
            if let Some(norm) = crate::config_gen::parse_valid_cidr_token(&expanded)
                && (ipv6_active || !norm.contains(':'))
                && seen_clients.insert(norm.clone())
            {
                clients.push(serde_json::json!({
                    "cidr": norm,
                    "action": "proxy"
                }));
            }
        }
    }
    if !src_macs.is_empty() {
        for cidr in resolve_targets(&src_macs) {
            if let Some(norm) = crate::config_gen::parse_valid_cidr_token(&cidr)
                && (ipv6_active || !norm.contains(':'))
                && seen_clients.insert(norm.clone())
            {
                clients.push(serde_json::json!({
                    "cidr": norm,
                    "action": "proxy"
                }));
            }
        }
    }

    let (direct_dst_v4, direct_dst_v6) = collect_direct_bypass_dst_cidrs(store, ipv6_active);
    let mut direct_cidrs = Vec::new();
    let mut seen_direct_cidrs = std::collections::HashSet::new();
    for raw in direct_dst_v4.into_iter().chain(direct_dst_v6) {
        for cidr in expand_cidr_or_range_token(&raw) {
            if seen_direct_cidrs.insert(cidr.clone()) {
                direct_cidrs.push(cidr);
            }
        }
    }

    // Keep DNS port 53 (for dns_redirect -> dnsmasq) and DoT port 853 (for dns_guard_prerouting)
    // out of bpf_sk_assign so TC ingress never intercepts DNS ahead of nftables nat/reject hooks.
    let mut dscp_rules = store.settings.ebpf_dscp_rules.clone();
    let eff_dns_intercept = crate::store::effective_dns_intercept_all(store);
    let ensure_direct_port = |rules: &mut Vec<crate::store::EbpfDscpRule>, port: u16| {
        let mut covers_tcp = false;
        let mut covers_udp = false;
        for r in rules.iter_mut() {
            if r.port != Some(port) {
                continue;
            }
            if r.action.as_deref().unwrap_or("").trim().is_empty() {
                r.action = Some("direct".to_string());
            }
            let p = r.protocol.trim().to_ascii_lowercase();
            if p.is_empty() || p.contains("both") || p.contains("all") || p.contains("any") {
                covers_tcp = true;
                covers_udp = true;
            } else {
                if p.contains("tcp") {
                    covers_tcp = true;
                }
                if p.contains("udp") {
                    covers_udp = true;
                }
            }
        }
        let missing = match (covers_tcp, covers_udp) {
            (true, true) => None,
            (false, false) => Some("tcp,udp"),
            (false, true) => Some("tcp"),
            (true, false) => Some("udp"),
        };
        if let Some(proto) = missing {
            rules.push(crate::store::EbpfDscpRule {
                protocol: proto.to_string(),
                port: Some(port),
                port_range: None,
                cidr: None,
                action: Some("direct".to_string()),
                dscp: None,
            });
        }
    };
    if eff_dns_intercept
        || !store.settings.dont_touch_dhcp
        || has_source_aware_dns(store, ipv6_active)
        || crate::config_gen::has_excluded_dns_bypass(store)
    {
        ensure_direct_port(&mut dscp_rules, 53);
    }
    if eff_dns_intercept || store.settings.block_doh {
        ensure_direct_port(&mut dscp_rules, 853);
    }
    if selective
        && store.settings.smart_detect
        && store
            .settings
            .smart_detect_mode
            .trim()
            .eq_ignore_ascii_case("plus")
    {
        let mut sd_ebpf_ports = vec![80u16, 443u16];
        if store.settings.smart_detect_tcp_ports_enabled {
            sd_ebpf_ports.extend(crate::store::normalize_smart_detect_tcp_ports(
                &store.settings.smart_detect_tcp_ports,
            ));
        }
        for web_port in sd_ebpf_ports {
            let mut covered = false;
            for r in dscp_rules.iter_mut() {
                if r.port != Some(web_port) || !r.cidr.as_deref().unwrap_or("").trim().is_empty() {
                    continue;
                }
                let p = r.protocol.trim().to_ascii_lowercase();
                if p.is_empty()
                    || p.contains("tcp")
                    || p.contains("both")
                    || p.contains("all")
                    || p.contains("any")
                {
                    if r.action.as_deref().unwrap_or("").trim().is_empty() {
                        r.action = Some("proxy".to_string());
                    }
                    covered = true;
                }
            }
            if !covered {
                dscp_rules.push(crate::store::EbpfDscpRule {
                    protocol: "tcp".to_string(),
                    port: Some(web_port),
                    port_range: None,
                    cidr: None,
                    action: Some("proxy".to_string()),
                    dscp: None,
                });
            }
        }
    }

    let default_dscp = store.settings.ebpf_default_dscp.trim();
    let mut obj = serde_json::json!({
        "mode": if selective { "selective" } else { "full" },
        "stats_enabled": store.settings.ebpf_stats_enabled,
        "dscp_enabled": store.settings.ebpf_dscp_enabled,
        "bypass_private": true,
        "auto_sync_fakeip": true,
        "direct_cidrs": direct_cidrs,
        "proxy_cidrs": proxy_cidrs,
        "clients": clients,
        "dscp_rules": dscp_rules,
    });
    if !default_dscp.is_empty() {
        obj["default_dscp"] = serde_json::json!(default_dscp);
    }
    obj
}

/// Best-effort conntrack table flush used when switching proxy modes (`ebpf -> tproxy`)
/// so established TCP flows with `ct mark == 0` do not bypass the new TProxy rules.
pub(crate) async fn flush_conntrack_best_effort() -> bool {
    #[cfg(windows)]
    {
        false
    }
    #[cfg(not(windows))]
    {
        match tokio::process::Command::new("conntrack")
            .arg("-F")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .await
        {
            Ok(st) => st.success(),
            Err(_) => false,
        }
    }
}

/// Mode-aware variant of `check_nft_table_active` used by watchdog/reconciler on iptables platforms.
pub(crate) fn nft_table_output_has_tproxy_chain(text: &str) -> bool {
    text.contains("chain prerouting") && text.contains("tproxy ")
}

pub(crate) fn nft_tables_list_has_tachyon_table(text: &str) -> bool {
    text.lines().any(|l| l.trim() == "table inet TachyonTable")
}

pub(crate) async fn diagnose_nft_tproxy_inactive_reason(proxy_mode: &str) -> &'static str {
    if cfg!(not(target_os = "linux")) {
        return "not_linux";
    }
    let mode_lc = proxy_mode.trim().to_ascii_lowercase();
    let require_tproxy_chain =
        mode_lc == "tproxy" || (mode_lc == "ebpf" && ebpf_runtime_fallback_active());
    let mut cmd = Command::new("nft");
    cmd.args(["-t", "list", "table", "inet", "TachyonTable"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let table_ok = match tokio::time::timeout(std::time::Duration::from_secs(5), cmd.output()).await
    {
        Ok(Ok(o)) if o.status.success() => {
            if require_tproxy_chain {
                let text = String::from_utf8_lossy(&o.stdout);
                if !nft_table_output_has_tproxy_chain(&text) {
                    return "missing_tproxy_chain";
                }
            }
            true
        }
        _ => false,
    };
    if !table_ok {
        return "missing_table_or_nft_timeout";
    }
    if mode_lc == "tproxy" || mode_lc == "ebpf" {
        let ipv6_active = LAST_TPROXY_IPV6_APPLIED.load(std::sync::atomic::Ordering::Relaxed);
        if !inspect_tproxy_policy_routing_active(ipv6_active).await {
            return "missing_ip_rule_or_route_100";
        }
    }
    "unknown"
}

pub async fn check_nft_table_active_for_mode(proxy_mode: &str) -> bool {
    if crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables {
        return crate::net_stack_iptables::check_iptables_active(proxy_mode).await;
    }
    if cfg!(not(target_os = "linux")) {
        return true;
    }
    let mode_lc = proxy_mode.trim().to_ascii_lowercase();
    let require_tproxy_chain =
        mode_lc == "tproxy" || (mode_lc == "ebpf" && ebpf_runtime_fallback_active());

    let mut terse_cmd = Command::new("nft");
    terse_cmd
        .args(["-t", "list", "table", "inet", "TachyonTable"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    match tokio::time::timeout(std::time::Duration::from_secs(5), terse_cmd.output()).await {
        Ok(Ok(o)) if o.status.success() => {
            if require_tproxy_chain {
                let text = String::from_utf8_lossy(&o.stdout);
                if !nft_table_output_has_tproxy_chain(&text) {
                    return false;
                }
            }
        }
        _ => {
            let mut fb_cmd = Command::new("nft");
            if require_tproxy_chain {
                fb_cmd.args(["list", "chain", "inet", "TachyonTable", "prerouting"]);
            } else {
                fb_cmd.args(["list", "tables"]);
            }
            fb_cmd.stdout(Stdio::piped()).stderr(Stdio::null());
            let out = match tokio::time::timeout(std::time::Duration::from_secs(5), fb_cmd.output())
                .await
            {
                Ok(Ok(o)) if o.status.success() => o,
                _ => return false,
            };
            let text = String::from_utf8_lossy(&out.stdout);
            let ok = if require_tproxy_chain {
                nft_table_output_has_tproxy_chain(&text)
            } else {
                nft_tables_list_has_tachyon_table(&text)
            };
            if !ok {
                return false;
            }
        }
    }
    if mode_lc == "tproxy" || mode_lc == "ebpf" {
        let ipv6_active = LAST_TPROXY_IPV6_APPLIED.load(std::sync::atomic::Ordering::Relaxed);
        return inspect_tproxy_policy_routing_active(ipv6_active).await;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_legacy_bypass_notrack_detection() {
        let bad = "table inet tachyon_raw {\n chain output {\n  meta mark & 0x40000000 == 0x40000000 notrack\n }\n}";
        assert!(nft_text_has_legacy_bypass_notrack(bad));
        assert!(!nft_text_has_legacy_bypass_notrack(
            "table inet tachyon_raw {\n meta mark & 0x60000000 == 0x60000000 notrack\n}"
        ));
        assert!(!nft_text_has_legacy_bypass_notrack(
            "table inet TachyonTable {\n meta mark & 0x20000000 == 0x20000000 accept\n}"
        ));
        assert!(!nft_text_has_legacy_bypass_notrack(""));
    }

    #[test]
    fn test_nft_terse_and_tables_active_detection() {
        let terse = "table inet TachyonTable {\n\tset selective_dst_v4 {\n\t\ttype ipv4_addr\n\t\tflags interval\n\t}\n\tchain prerouting {\n\t\tmeta l4proto tcp tproxy to :1602 accept\n\t}\n}\n";
        assert!(nft_table_output_has_tproxy_chain(terse));

        let chain_only = "table inet TachyonTable {\n\tchain prerouting {\n\t\tmeta l4proto udp tproxy to :1602 accept\n\t}\n}\n";
        assert!(nft_table_output_has_tproxy_chain(chain_only));

        let missing_tproxy =
            "table inet TachyonTable {\n\tchain prerouting {\n\t\taccept\n\t}\n}\n";
        assert!(!nft_table_output_has_tproxy_chain(missing_tproxy));

        let tables = "table inet fw4\ntable inet TachyonTable\n";
        assert!(nft_tables_list_has_tachyon_table(tables));
        assert!(!nft_tables_list_has_tachyon_table(
            "table inet fw4\ntable ip nat\n"
        ));
    }

    #[test]
    fn test_collect_dnsmasq_conf_dirs_includes_instance_dirs_and_fallback() {
        let base = std::env::temp_dir().join(format!(
            "tachyon_dnsmasq_dirs_{}",
            crate::store::unix_now_secs()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("create base");

        let fallback = collect_dnsmasq_conf_dirs_in(&base);
        assert_eq!(fallback, vec![base.join("dnsmasq.d")]);

        std::fs::create_dir_all(base.join("dnsmasq.d")).expect("default dir");
        std::fs::create_dir_all(base.join("dnsmasq.cfg01411c.d")).expect("instance dir");
        std::fs::create_dir_all(base.join("dnsmasq..d")).expect("invalid empty dir");
        std::fs::create_dir_all(base.join("other.d")).expect("unrelated dir");

        let discovered = collect_dnsmasq_conf_dirs_in(&base);
        assert_eq!(
            discovered,
            vec![base.join("dnsmasq.cfg01411c.d"), base.join("dnsmasq.d")]
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_legacy_policy_cleanup_specs_cover_masked_and_tachyon_table() {
        let specs = legacy_policy_cleanup_specs();
        assert!(specs.iter().any(|(v6, args)| !v6
            && args.contains(&TPROXY_FWMARK_MASKED)
            && args.contains(&TPROXY_ROUTE_TABLE)));
        assert!(specs.iter().any(|(v6, args)| !v6
            && args.contains(&ROUTER_TPROXY_FWMARK_MASKED)
            && args.contains(&"tachyon")));
        assert!(specs.iter().any(|(v6, args)| *v6
            && args.contains(&TPROXY_FWMARK_MASKED)
            && args.contains(&"tachyon")));
        assert!(specs.iter().any(|(v6, args)| !v6
            && args.contains(&"iif")
            && args.contains(&"lo")
            && args.contains(&TPROXY_FWMARK_MASKED)
            && args.contains(&"main")));
        assert!(specs.iter().any(|(v6, args)| *v6
            && args.contains(&"iif")
            && args.contains(&"lo")
            && args.contains(&TPROXY_FWMARK_MASKED)
            && args.contains(&"main")));
    }

    #[test]
    fn test_tailscale_magicdns_servers_file_lifecycle() {
        let base =
            std::env::temp_dir().join(format!("tachyon_ts_dns_{}", crate::store::unix_now_secs()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("create base");

        let servers_file = base.join("dnsmasq-tailscale.servers");
        let legacy_conf = base.join("tachyon-tailscale.conf");
        std::fs::write(&legacy_conf, "server=/ts.net/100.100.100.100\n").expect("legacy");

        let on = sync_tailscale_magicdns_files_at(&servers_file, &legacy_conf, true, false, false)
            .expect("enable");
        assert!(on.file_changed);
        assert!(on.legacy_removed);
        assert!(!legacy_conf.exists());
        let text = std::fs::read_to_string(&servers_file).expect("read servers file");
        assert!(text.contains("server=/ts.net/100.100.100.100"));

        // Stop (release=false) empties file without deleting it so SIGHUP suffices
        let stop =
            sync_tailscale_magicdns_files_at(&servers_file, &legacy_conf, false, false, true)
                .expect("stop");
        assert!(stop.file_changed);
        assert!(servers_file.exists());
        assert_eq!(std::fs::read_to_string(&servers_file).unwrap(), "");

        // Second stop is a no-op
        let stop_again =
            sync_tailscale_magicdns_files_at(&servers_file, &legacy_conf, false, false, true)
                .expect("stop again");
        assert!(!stop_again.file_changed);

        // Full release deletes the file when no longer referenced
        let rel = sync_tailscale_magicdns_files_at(&servers_file, &legacy_conf, false, true, false)
            .expect("release");
        assert!(rel.file_changed);
        assert!(!servers_file.exists());

        let sections = parse_dnsmasq_section_names(
            "dhcp.cfg01411c=dnsmasq\ndhcp.lan=dhcp\ndhcp.cfg02411c=dnsmasq\n",
        );
        assert_eq!(sections, vec!["cfg01411c", "cfg02411c"]);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_compile_nftables_ruleset_clean_tproxy() {
        let mut store = RouterStoreData::default();
        store.settings.disable_quic = true;
        store.settings.torrserver_direct_enabled = true;
        let nft = compile_nftables_ruleset(&store);
        assert!(nft.contains("table inet TachyonTable"));
        assert!(
            nft.contains("tproxy ip to 127.0.0.1:1602 meta mark set 0x20000000 ct mark set ct mark | 0x20000000 counter accept")
        );
        assert!(nft.contains("udp dport 443 reject"));
        assert!(nft.contains("th dport { 8090 } return"));
        assert!(nft.contains("chain mangle_output"));
        assert!(nft.contains("iifname \"lo\" meta mark & 0x10000000 == 0 return"));
        assert!(nft.contains("meta mark & 0x30000000 != 0 return"));
        assert!(nft.contains(
            "ip daddr 198.18.0.0/15 meta l4proto { tcp, udp } meta mark set 0x10000000 counter accept"
        ));
        assert!(!nft.contains("socket transparent"));
        assert!(!nft.contains("queue num"));
    }

    #[test]
    fn test_compile_nftables_router_traffic_and_ipv6_marks() {
        let mut store = RouterStoreData::default();
        store.settings.selective_tproxy = false;
        store.settings.route_router_traffic = true;
        store.settings.enable_ipv6 = true;
        let nft = compile_nftables_ruleset(&store);
        assert!(nft.contains("iifname \"lo\" meta mark & 0x10000000 == 0 return"));
        assert!(nft.contains("meta mark & 0x30000000 != 0 return"));
        assert!(nft.contains("tproxy ip6 to [::1]:1602 meta mark set 0x20000000 ct mark set ct mark | 0x20000000 counter accept"));
        assert!(nft.contains(
            "ip6 daddr 2001:2::/48 meta l4proto { tcp, udp } meta mark set 0x10000000 counter accept"
        ));
        assert!(nft.contains(
            "\n        meta l4proto { tcp, udp } meta mark set 0x10000000 counter accept\n"
        ));
    }

    #[cfg(feature = "parental")]
    #[test]
    fn test_compile_nftables_guest_isolation_and_shaping() {
        let mut store = RouterStoreData::default();
        #[cfg(feature = "parental")]
        {
            store.guest_mode.enabled = true;
            store.guest_mode.guest_devices = vec!["192.168.4.10".to_string()];
        }
        store.guest_mode.isolate_lan = true;
        store.guest_mode.block_router_admin = true;
        store.guest_mode.allowed_ports = vec![80, 443];
        store.guest_mode.bandwidth_limit_mbps = 8;
        let nft = compile_nftables_ruleset(&store);
        assert!(nft.contains("th dport { 22, 80, 443, 1680, 9090 } drop"));
        assert!(nft.contains("th dport != 53 drop"));
        assert!(nft.contains("th dport != { 53, 80, 443 } drop"));
        assert!(nft.contains("limit rate over 1000 kbytes/second drop"));
    }

    #[test]
    fn test_fw4_tproxy_input_guard_precedes_guest_iot_zone_reject() {
        let mut store = RouterStoreData::default();
        #[cfg(feature = "parental")]
        {
            store.guest_mode.enabled = true;
        }
        store.settings.source_network_interfaces = vec![
            "br-lan".to_string(),
            "br-guest".to_string(),
            "br-iot".to_string(),
        ];

        assert_eq!(
            compile_fw4_tproxy_input_guard(&store),
            "# Managed by Tachyon - do not edit manually\n\
             insert rule inet fw4 input meta mark & 0x20000000 == 0x20000000 \
             meta l4proto { tcp, udp } counter accept comment \"Tachyon: tproxy local delivery\"\n"
        );

        // fw4's zone policies reject the redirected, locally delivered flow unless the
        // accept is the first rule of `inet fw4 input`, before the zone jumps.
        let rejected = "table inet fw4 {\n\
             \tchain input { # handle 2\n\
             \t\ttype filter hook input priority filter; policy accept;\n\
             \t\tiifname \"br-guest\" jump input_guest\n\
             \t\tiifname \"br-iot\" jump input_iot\n\
             \t}\n\
             \tchain input_guest {\n\
             \t\ttype filter hook input priority filter; policy accept;\n\
             \t\tmeta nfproto ipv4 reject\n\
             \t}\n\
             }\n";
        assert!(!fw4_tproxy_input_guard_leads_input_chain(rejected));
        assert!(!fw4_tproxy_input_guard_leads_input_chain(
            "table inet fw4 {\n\tchain input {\n\
             \t\ttype filter hook input priority filter; policy accept;\n\t}\n}\n"
        ));

        let accepted = rejected.replacen(
            "type filter hook input priority filter; policy accept;\n\t\t",
            "type filter hook input priority filter; policy accept;\n\t\t\
             meta mark & 0x20000000 == 0x20000000 meta l4proto { tcp, udp } counter packets 0 bytes 0 accept \
             comment \"Tachyon: tproxy local delivery\" # handle 42\n\t\t",
            1,
        );
        assert!(fw4_tproxy_input_guard_leads_input_chain(&accepted));

        // Hot-upgrade regression (#770): a leading v2.0.2 rule carrying legacy 0x04000000
        // with the same comment MUST fail the leading-guard check so sync replaces it.
        for legacy_mark in ["0x04000000", "0x4000000"] {
            let stale_v202 = rejected.replacen(
                "type filter hook input priority filter; policy accept;\n\t\t",
                &format!(
                    "type filter hook input priority filter; policy accept;\n\t\t\
                     meta mark & {legacy_mark} == {legacy_mark} meta l4proto {{ tcp, udp }} counter packets 12 bytes 960 accept \
                     comment \"Tachyon: tproxy local delivery\" # handle 19\n\t\t"
                ),
                1,
            );
            assert!(
                !fw4_tproxy_input_guard_leads_input_chain(&stale_v202),
                "stale fw4 input guard with {legacy_mark} must trigger replacement"
            );
            assert_eq!(
                collect_fw4_rule_handles(&stale_v202, TPROXY_INPUT_COMMENT),
                vec!["19".to_string()]
            );
        }
        assert_eq!(
            collect_fw4_rule_handles(
                "add rule inet fw4 input meta mark & 0x20000000 != 0 accept \
                 comment \"Tachyon: tproxy local delivery\" # handle 42",
                TPROXY_INPUT_COMMENT
            ),
            vec!["42".to_string()]
        );

        for mode in ["tun", "socks"] {
            let mut other = RouterStoreData::default();
            other.settings.proxy_mode = mode.to_string();
            assert!(
                !compile_fw4_tproxy_input_guard(&other).contains("insert rule"),
                "{mode} mode must not install the tproxy input guard"
            );
        }
    }

    #[test]
    fn test_compile_nftables_fptn_and_tailscale_loop_protection() {
        let mut store = RouterStoreData::default();
        store.sections[0].fptn_preferred_server = "198.51.100.77".to_string();
        let nft = compile_nftables_ruleset(&store);
        assert!(nft.contains("oifname { \"tailscale0\", \"fptn0\" } return"));
        assert!(nft.contains("oifname \"tun-fptn*\" return"));
        assert!(nft.contains("iifname { \"fptn0\" } return"));
        assert!(nft.contains("iifname \"tun-fptn*\" return"));
        assert!(
            nft.contains(
                "iifname \"tailscale0\" meta nfproto ipv4 ip daddr != 198.18.0.0/15 return"
            )
        );
        assert!(nft.contains("meta mark & 0x00340000 != 0 return"));
        assert!(nft.contains("meta mark & 0x00080000 != 0 return"));
        assert!(nft.contains("meta mark & 0x00ff0000 == 0x00300000 return"));
        assert!(nft.contains("ip daddr { 198.51.100.77 } return"));
    }

    #[test]
    fn test_compile_nftables_tailscale_cgnat_ula_before_local_returns() {
        let mut store = RouterStoreData::default();
        store.settings.enable_ipv6 = true;
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "ts1".to_string(),
            enabled: true,
            source_type: "tailscale".to_string(),
            tailscale_mode: "singbox".to_string(),
            ..Default::default()
        });

        let nft = compile_nftables_ruleset(&store);
        let pre_start = nft
            .find("chain prerouting")
            .expect("chain prerouting must exist");
        let out_start = nft
            .find("chain mangle_output")
            .expect("chain mangle_output must exist");
        let prerouting = &nft[pre_start..out_start];
        let mangle_output = &nft[out_start..];

        let pre_cgnat = prerouting
            .find("ip daddr 100.64.0.0/10 meta l4proto")
            .expect("prerouting CGNAT intercept rule");
        let pre_localv4 = prerouting
            .find("ip daddr @localv4 return")
            .expect("prerouting @localv4 return");
        assert!(pre_cgnat < pre_localv4);

        let pre_ula = prerouting
            .find("ip6 daddr fd7a:115c:a1e0::/48 meta l4proto")
            .expect("prerouting ULA intercept rule");
        let pre_localv6 = prerouting
            .find("ip6 daddr @localv6")
            .expect("prerouting @localv6 return");
        assert!(pre_ula < pre_localv6);

        let out_cgnat = mangle_output
            .find("ip daddr 100.64.0.0/10 meta l4proto")
            .expect("mangle_output CGNAT intercept rule");
        let out_localv4 = mangle_output
            .find("ip daddr @localv4 return")
            .expect("mangle_output @localv4 return");
        assert!(out_cgnat < out_localv4);
        assert!(
            mangle_output.contains(&format!(
                "ip daddr 100.64.0.0/10 meta l4proto {{ tcp, udp }} meta mark set {ROUTER_TPROXY_FWMARK} counter accept"
            ))
        );

        let out_ula = mangle_output
            .find("ip6 daddr fd7a:115c:a1e0::/48 meta l4proto")
            .expect("mangle_output ULA intercept rule");
        let out_localv6 = mangle_output
            .find("ip6 daddr @localv6 return")
            .expect("mangle_output @localv6 return");
        assert!(out_ula < out_localv6);

        store
            .outbound_sources
            .last_mut()
            .expect("ts1 source")
            .tailscale_mode = "native".to_string();
        let native_nft = compile_nftables_ruleset(&store);
        assert!(!native_nft.contains("ip daddr 100.64.0.0/10 meta l4proto"));
        assert!(!native_nft.contains("ip6 daddr fd7a:115c:a1e0::/48 meta l4proto"));
        assert!(native_nft.contains("\"tailscale0\""));
    }

    #[cfg(feature = "parental")]
    #[test]
    fn test_ipv6_stack_fakeip6_leak_guard_webrtc_exemptions_and_guest() {
        // 1) Auto IPv6 with wan6=false and ipv6_leak_guard=true enables LeakGuard
        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "auto".to_string();
        store.settings.ipv6_leak_guard = true;
        store.settings.webrtc_leak_protect = true;
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "hy2".to_string(),
            enabled: true,
            source_type: "hysteria2".to_string(),
            server_port: 4433,
            ..Default::default()
        });
        let guard_nft = compile_nftables_ruleset_with_wan6(&store, false, &[]);
        assert!(
            guard_nft.contains("chain ipv6_forward_guard")
                && guard_nft.contains("admin-prohibited")
        );
        // WebRTC STUN filter with mandatory exemptions (fwmark 0x10000000 + proxy UDP port 4433)
        assert!(guard_nft.contains("chain webrtc_filter"));
        assert!(guard_nft.contains("meta mark & 0x10000000 == 0x10000000 return"));
        assert!(guard_nft.contains("meta mark & 0x40000000 == 0x40000000 return"));
        assert!(guard_nft.contains("udp dport {") && guard_nft.contains("4433"));
        assert!(guard_nft.contains("\"tailscale0\"") && guard_nft.contains("\"fptn0\""));

        // 2) Dual-stack with FakeIPv6 enabled: fc00::/18 precedes @localv6 return, extra WAN6 prefix in @localv6
        store.settings.ipv6_mode = "dual_stack".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.fakeip_inet6_range = "fc00::/18".to_string();
        let extra = vec![
            "2606:4700:4700::/64".to_string(),
            "2001:db8:42::/64".to_string(),
        ];
        let dual_nft = compile_nftables_ruleset_with_wan6(&store, true, &extra);
        assert!(dual_nft.contains("2606:4700:4700::/64"));
        // 2001:db8:42::/64 overlaps builtin 2001:db8::/32 so it is deduplicated cleanly
        assert!(!dual_nft.contains("2001:db8:42::/64"));
        let pre_start = dual_nft.find("chain prerouting").expect("prerouting");
        let out_start = dual_nft.find("chain mangle_output").expect("mangle_output");
        let prerouting = &dual_nft[pre_start..out_start];
        let mangle_output = &dual_nft[out_start..];
        assert!(
            prerouting.find("ip6 daddr fc00::/18").expect("pre fakeip6")
                < prerouting.find("ip6 daddr @localv6").expect("pre localv6")
        );
        assert!(
            mangle_output
                .find("ip6 daddr fc00::/18")
                .expect("out fakeip6")
                < mangle_output
                    .find("ip6 daddr @localv6")
                    .expect("out localv6")
        );

        // 3) Guest isolation supports IPv4, IPv6, and MAC separately without syntax collision
        #[cfg(feature = "parental")]
        {
            store.guest_mode.enabled = true;
            store.guest_mode.guest_devices = vec![
                "192.168.4.10".to_string(),
                "2001:db8:4::10".to_string(),
                "aa:bb:cc:dd:ee:ff".to_string(),
            ];
            store.guest_mode.isolate_lan = true;
            let guest_nft = compile_nftables_ruleset_with_wan6(&store, true, &[]);
            assert!(guest_nft.contains("ip saddr { 192.168.4.10 }"));
            assert!(guest_nft.contains("ip6 saddr { 2001:db8:4::10 }"));
            assert!(guest_nft.contains("ether saddr { aa:bb:cc:dd:ee:ff }"));
        }
    }

    #[test]
    fn test_ipv6_off_and_auto_inactive_lan_isolation_rules() {
        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "off".to_string();
        store.settings.ipv6_leak_guard = false;
        store.settings.source_network_interfaces = vec![
            "br-lan".to_string(),
            "br-guest".to_string(),
            "wan".to_string(),
            "wan6".to_string(),
            "lo".to_string(),
        ];

        let tproxy_nft = compile_nftables_ruleset_with_wan6(&store, true, &[]);
        let tun_nft = compile_tun_guard_ruleset_with_wan6(&store, true, &[])
            .expect("tun guard must emit IPv6 isolation rules when ipv6_mode=off");

        for nft in [&tproxy_nft, &tun_nft] {
            let guard_in_start = nft
                .find("chain lan_ipv6_guard_in")
                .expect("lan_ipv6_guard_in");
            let guard_out_start = nft
                .find("chain lan_ipv6_guard_out")
                .expect("lan_ipv6_guard_out");
            let fwd_start = nft
                .find("chain ipv6_forward_guard")
                .expect("ipv6_forward_guard");
            let guard_in = &nft[guard_in_start..guard_out_start];
            let guard_out = &nft[guard_out_start..fwd_start];
            let fwd = &nft[fwd_start..];

            assert!(guard_in.contains(
                "iifname { \"br-lan\", \"br-guest\" } icmpv6 type nd-router-solicit drop"
            ));
            assert!(
                guard_in.contains(
                    "iifname { \"br-lan\", \"br-guest\" } udp sport 546 udp dport 547 drop"
                )
            );
            assert!(guard_out.contains(
                "oifname { \"br-lan\", \"br-guest\" } icmpv6 type nd-router-advert drop"
            ));
            assert!(
                guard_out.contains(
                    "oifname { \"br-lan\", \"br-guest\" } udp sport 547 udp dport 546 drop"
                )
            );
            for ch in [guard_in, guard_out, fwd] {
                assert!(!ch.contains("\"wan\""));
                assert!(!ch.contains("\"wan6\""));
                assert!(!ch.contains("\"lo\""));
            }
            assert!(!nft.contains("meta l4proto icmpv6 return"));
            assert!(!nft.contains("udp sport 546 udp dport 547 return"));
            assert!(fwd.contains(
                "icmpv6 type { destination-unreachable, packet-too-big, time-exceeded, parameter-problem } return"
            ));
            assert!(fwd.contains("meta nfproto ipv6 reject with icmpx type admin-prohibited"));
        }

        // Verify alias ipv4_only produces identical off isolation
        store.settings.ipv6_mode = "ipv4_only".to_string();
        let alias_nft = compile_nftables_ruleset_with_wan6(&store, true, &[]);
        assert_eq!(alias_nft, tproxy_nft);

        // Auto without WAN6 and leak_guard=false drops LAN RA/DHCPv6 without forcing ipv6_forward_guard
        store.settings.ipv6_mode = "auto".to_string();
        store.settings.ipv6_leak_guard = false;
        let auto_tproxy = compile_nftables_ruleset_with_wan6(&store, false, &[]);
        let auto_tun = compile_tun_guard_ruleset_with_wan6(&store, false, &[])
            .expect("tun guard must drop LAN RA/DHCPv6 when auto lacks wan6");
        for nft in [&auto_tproxy, &auto_tun] {
            assert!(nft.contains("chain lan_ipv6_guard_in"));
            assert!(nft.contains("chain lan_ipv6_guard_out"));
            assert!(!nft.contains("chain ipv6_forward_guard"));
        }
    }

    #[test]
    fn test_odhcpd_lan_snapshot_sync_and_restore_plans() {
        let raw_initial = "\
dhcp.lan=dhcp
dhcp.lan.interface='lan'
dhcp.lan.start='100'
dhcp.lan.limit='150'
dhcp.lan.leasetime='12h'
dhcp.lan.dhcpv6='server'
dhcp.lan.ra='server'
dhcp.lan.ndp='relay'
dhcp.lan.ra_dns='1'
dhcp.lan.ra_default='1'
dhcp.lan.dns='fd00::1' '2001:4860:4860::8888'
";
        let initial = parse_uci_dhcp_lan_snapshot(raw_initial);
        assert!(initial.exists);
        assert_eq!(initial.ra.as_deref(), Some("server"));
        assert_eq!(initial.dhcpv6.as_deref(), Some("server"));
        assert_eq!(initial.ndp.as_deref(), Some("relay"));
        assert_eq!(initial.ra_dns.as_deref(), Some("1"));
        assert_eq!(initial.ra_default.as_deref(), Some("1"));
        assert_eq!(
            initial.dns,
            vec!["fd00::1".to_string(), "2001:4860:4860::8888".to_string()]
        );
        assert!(initial.backup.is_none());

        // Switching to off writes backup once and disables RA/DHCPv6/NDP/ra_dns/ra_default + clears dns
        let off_plan = compute_odhcpd_sync_plan(
            &initial,
            crate::store::EffectiveIpv6State::Disabled,
            "off",
            false,
        );
        assert!(off_plan.changed);
        assert!(off_plan.flush_lan_v6);
        assert!(!off_plan.check_renew_lan);
        assert!(off_plan.replace_dns && off_plan.target_dns.is_empty());
        let written_backup = off_plan
            .write_backup
            .clone()
            .expect("backup written on first change");
        assert_eq!(written_backup.ra.as_deref(), Some("server"));
        assert_eq!(written_backup.dns, vec!["fd00::1", "2001:4860:4860::8888"]);
        assert!(off_plan.set_opts.contains(&("ra", "disabled".to_string())));
        assert!(
            off_plan
                .set_opts
                .contains(&("dhcpv6", "disabled".to_string()))
        );
        assert!(off_plan.set_opts.contains(&("ndp", "disabled".to_string())));
        assert!(off_plan.set_opts.contains(&("ra_dns", "0".to_string())));
        assert!(off_plan.set_opts.contains(&("ra_default", "0".to_string())));

        // Re-applying off when already applied is idempotent (changed == false)
        let raw_after_off = "\
dhcp.lan=dhcp
dhcp.lan.interface='lan'
dhcp.lan.ra='disabled'
dhcp.lan.dhcpv6='disabled'
dhcp.lan.ndp='disabled'
dhcp.lan.ra_dns='0'
dhcp.lan.ra_default='0'
dhcp.lan.tachyon_lan_ra='server'
dhcp.lan.tachyon_lan_dhcpv6='server'
dhcp.lan.tachyon_lan_ndp='relay'
dhcp.lan.tachyon_lan_ra_dns='1'
dhcp.lan.tachyon_lan_ra_default='1'
dhcp.lan.tachyon_lan_dns='fd00::1,2001:4860:4860::8888'
";
        let after_off = parse_uci_dhcp_lan_snapshot(raw_after_off);
        assert!(after_off.backup.is_some());
        let off_idem = compute_odhcpd_sync_plan(
            &after_off,
            crate::store::EffectiveIpv6State::Disabled,
            "off",
            true,
        );
        assert!(!off_idem.changed);
        assert!(off_idem.write_backup.is_none());
        assert!(off_idem.flush_lan_v6);

        // Switching from off -> tunnel_over_v4 enables RA + ra_default=2 + ra_dns=1 and triggers LAN renew check
        let tun_v4_plan = compute_odhcpd_sync_plan(
            &after_off,
            crate::store::EffectiveIpv6State::TunnelOverV4,
            "tunnel_over_v4",
            true,
        );
        assert!(tun_v4_plan.changed);
        assert!(!tun_v4_plan.flush_lan_v6);
        assert!(tun_v4_plan.check_renew_lan);
        assert!(tun_v4_plan.set_opts.contains(&("ra", "server".to_string())));
        assert!(tun_v4_plan.set_opts.contains(&("ra_dns", "1".to_string())));
        assert!(
            tun_v4_plan
                .set_opts
                .contains(&("ra_default", "2".to_string()))
        );
        assert!(
            tun_v4_plan
                .set_opts
                .contains(&("dhcpv6", "server".to_string()))
        );
        assert!(tun_v4_plan.set_opts.contains(&("ndp", "relay".to_string())));

        // Switching from off -> dual_stack restores backup ra/dhcpv6/ndp/ra_default, sets ra_dns=1, triggers renew
        let dual_plan = compute_odhcpd_sync_plan(
            &after_off,
            crate::store::EffectiveIpv6State::Full,
            "dual_stack",
            true,
        );
        assert!(dual_plan.changed);
        assert!(dual_plan.check_renew_lan);
        assert!(dual_plan.set_opts.contains(&("ra", "server".to_string())));
        assert!(dual_plan.set_opts.contains(&("ra_dns", "1".to_string())));
        assert!(
            dual_plan
                .set_opts
                .contains(&("ra_default", "1".to_string()))
        );

        // Dual-stack forces ra='server' even when original router backup had ra='disabled'
        let mut disabled_orig_snap = after_off.clone();
        if let Some(ref mut b) = disabled_orig_snap.backup {
            b.ra = Some("disabled".to_string());
        }
        let dual_force_ra = compute_odhcpd_sync_plan(
            &disabled_orig_snap,
            crate::store::EffectiveIpv6State::Full,
            "dual_stack",
            true,
        );
        assert!(
            dual_force_ra
                .set_opts
                .contains(&("ra", "server".to_string()))
        );

        // Teardown restore restores exact original values & dns list, cleans markers,
        // and never triggers `ubus call network.interface.lan renew` on stop.
        let restore = compute_odhcpd_restore_plan(&after_off);
        assert!(restore.changed);
        assert!(!restore.check_renew_lan);
        assert!(restore.set_opts.contains(&("ra", "server".to_string())));
        assert!(restore.set_opts.contains(&("ra_dns", "1".to_string())));
        assert!(restore.set_opts.contains(&("ra_default", "1".to_string())));
        assert!(restore.replace_dns);
        assert_eq!(restore.target_dns, vec!["fd00::1", "2001:4860:4860::8888"]);
        assert!(restore.del_markers.contains(&"tachyon_lan_ra"));
        assert!(restore.del_markers.contains(&"tachyon_lan_dns"));
    }

    #[test]
    fn test_proc_if_inet6_has_global_v6() {
        let only_ll = "\
fe80000000000000021122fffe334455 05 40 20 80   br-lan
00000000000000000000000000000001 01 80 10 80       lo
";
        assert!(!proc_if_inet6_has_global_v6(only_ll, "br-lan"));
        assert!(!proc_if_inet6_has_global_v6(only_ll, "lo"));

        let with_ula_and_gua = "\
fe80000000000000021122fffe334455 05 40 20 80   br-lan
fd001122334455660000000000000001 05 40 00 80   br-lan
20010db8000100000000000000000001 02 40 00 80     eth0
";
        assert!(proc_if_inet6_has_global_v6(with_ula_and_gua, "br-lan"));
        assert!(proc_if_inet6_has_global_v6(with_ula_and_gua, "eth0"));
        assert!(!proc_if_inet6_has_global_v6(with_ula_and_gua, "wan6"));
    }

    #[test]
    fn test_format_localv6_elements_masks_host_bits_via_mask_cidr() {
        let extra = vec![
            "2606:4700:4700::1234/64".to_string(),
            "2606:4700:4700::abcd/64".to_string(),
            "2001:4860:4860::8888".to_string(),
            "fc00::99/18".to_string(),
            "192.168.1.1/24".to_string(),
            "not-a-cidr".to_string(),
        ];
        let elems = format_localv6_elements("fc00::/18", &extra);
        assert!(elems.contains("2606:4700:4700::/64"));
        assert!(!elems.contains("2606:4700:4700::1234/64"));
        assert!(!elems.contains("2606:4700:4700::abcd/64"));
        assert_eq!(elems.matches("2606:4700:4700::/64").count(), 1);
        assert!(elems.contains("2001:4860:4860::8888/128"));
        assert!(!elems.contains("192.168.1.0/24"));
        assert!(!elems.contains("fc00::99/18"));
    }

    #[cfg(feature = "parental")]
    #[test]
    fn test_guest_mode_allow_proxy_emits_fakeip_v6_exemption_or_early_return() {
        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "dual_stack".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.fakeip_inet6_range = "fc00::/18".to_string();
        store.guest_mode.enabled = true;
        store.guest_mode.isolate_lan = true;
        store.guest_mode.block_router_admin = true;
        store.guest_mode.guest_devices = vec![
            "192.168.4.10".to_string(),
            "2001:4860::10".to_string(),
            "aa:bb:cc:dd:ee:ff".to_string(),
        ];

        // allow_proxy = true -> exempt FakeIPv6 on @localv6 drops, no early return before TProxy
        store.guest_mode.allow_proxy = true;
        let nft_allow = compile_nftables_ruleset_with_wan6(&store, true, &[]);
        assert!(nft_allow.contains(
            "ip6 saddr { 2001:4860::10 } ip6 daddr @localv6 ip6 daddr != fc00::/18 meta l4proto { tcp, udp } th dport != 53 drop"
        ));
        assert!(nft_allow.contains(
            "ether saddr { aa:bb:cc:dd:ee:ff } ip6 daddr @localv6 ip6 daddr != fc00::/18 meta l4proto { tcp, udp } th dport { 22, 80, 443, 1680, 9090 } drop"
        ));
        assert!(!nft_allow.contains("ip saddr { 192.168.4.10 } return"));
        assert!(!nft_allow.contains("ip6 saddr { 2001:4860::10 } return"));
        assert!(!nft_allow.contains("ether saddr { aa:bb:cc:dd:ee:ff } return"));

        // allow_proxy = false -> no FakeIPv6 exemption and early return skips TProxy
        store.guest_mode.allow_proxy = false;
        let nft_deny = compile_nftables_ruleset_with_wan6(&store, true, &[]);
        assert!(
            !nft_deny
                .contains("ip6 saddr { 2001:4860::10 } ip6 daddr @localv6 ip6 daddr != fc00::/18")
        );
        assert!(nft_deny.contains("ip saddr { 192.168.4.10 } return"));
        assert!(nft_deny.contains("ip6 saddr { 2001:4860::10 } return"));
        assert!(nft_deny.contains("ether saddr { aa:bb:cc:dd:ee:ff } return"));
        // Isolation drop still precedes early return in prerouting
        let pre_start = nft_deny.find("chain prerouting").expect("prerouting");
        let prerouting = &nft_deny[pre_start..];
        assert!(
            prerouting
                .find("ip saddr { 192.168.4.10 } ip daddr @localv4")
                .expect("guest isolate drop")
                < prerouting
                    .find("ip saddr { 192.168.4.10 } return")
                    .expect("guest early return")
        );
        assert!(
            prerouting
                .find("ip saddr { 192.168.4.10 } return")
                .expect("guest early return")
                < prerouting
                    .find("tproxy ip to 127.0.0.1:")
                    .expect("tproxy intercept")
        );
    }

    #[tokio::test]
    async fn test_run_status_with_timeout_terminates_hung_subprocess() {
        #[cfg(windows)]
        let mut cmd = {
            let mut c = Command::new("ping");
            c.args(["-n", "30", "127.0.0.1"]);
            c
        };
        #[cfg(not(windows))]
        let mut cmd = {
            let mut c = Command::new("sleep");
            c.arg("30");
            c
        };
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
        let started = std::time::Instant::now();
        let err = run_status_with_timeout(&mut cmd, std::time::Duration::from_millis(150))
            .await
            .expect_err("expected command timeout");
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert!(started.elapsed() < std::time::Duration::from_secs(3));
    }

    #[test]
    fn test_tcp_available_cc_has_token_matching() {
        assert!(tcp_available_cc_has("reno cubic bbr\n", "bbr"));
        assert!(!tcp_available_cc_has("reno cubic bbr2\n", "bbr"));
        assert!(!tcp_available_cc_has("", "bbr"));
        assert!(tcp_available_cc_has("bbr", "bbr"));
    }

    #[tokio::test]
    async fn test_apply_tcp_tuning_persists_and_cleans_bbr_conf() {
        let mut settings = GlobalSettings::default();
        apply_tcp_tuning(&settings).await;
        settings.tcp_profile = "unknown_profile".to_string();
        settings.tcp_bbr = false;
        apply_tcp_tuning(&settings).await;

        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let tmp_dir = std::env::temp_dir().join(format!("tachyon_bbr_test_{uniq}"));
        std::fs::create_dir_all(&tmp_dir).expect("mkdir");
        let avail = tmp_dir.join("tcp_available_congestion_control");
        let conf = tmp_dir.join("sysctl.d/99-tachyon-bbr.conf");

        // No BBR in kernel -> conf must not be written
        std::fs::write(&avail, "reno cubic\n").expect("write avail");
        let on = GlobalSettings {
            tcp_bbr: true,
            ..GlobalSettings::default()
        };
        apply_tcp_tuning_with_paths(&on, &conf, &avail).await;
        assert!(!conf.exists());

        // Kernel has BBR -> conf written
        std::fs::write(&avail, "reno cubic bbr\n").expect("write avail bbr");
        apply_tcp_tuning_with_paths(&on, &conf, &avail).await;
        let written = std::fs::read_to_string(&conf).expect("bbr conf exists");
        assert!(written.contains("net.ipv4.tcp_congestion_control=bbr"));

        // Disable tcp_bbr -> conf removed
        let off = GlobalSettings {
            tcp_bbr: false,
            ..GlobalSettings::default()
        };
        apply_tcp_tuning_with_paths(&off, &conf, &avail).await;
        assert!(!conf.exists());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_dns_intercept_all_tproxy_and_tun_rulesets() {
        let mut store = RouterStoreData::default();
        store.settings.dns_intercept_all = true;
        store.settings.block_doh = false;
        store.settings.excluded_ips =
            vec!["192.168.1.44".to_string(), "aa:bb:cc:dd:ee:ff".to_string()];

        let tproxy_nft = compile_nftables_ruleset_with_wan6(&store, false, &[]);
        assert!(tproxy_nft.contains("chain dns_redirect"));
        assert!(
            tproxy_nft.contains("tcp dport 53 redirect to :53 comment \"tachyon-dns-intercept\"")
        );
        assert!(
            tproxy_nft.contains("udp dport 53 redirect to :53 comment \"tachyon-dns-intercept\"")
        );
        assert!(tproxy_nft.contains("ip saddr 192.168.1.44 return"));
        assert!(tproxy_nft.contains("ether saddr aa:bb:cc:dd:ee:ff return"));
        assert!(tproxy_nft.contains(
            "th dport 853 reject with icmpx type port-unreachable comment \"tachyon-dns-intercept\""
        ));
        assert!(tproxy_nft.contains("104.16.248.249"));
        assert!(tproxy_nft.contains("meta l4proto { tcp, udp } th dport { 443, 853 } reject"));

        let tun_nft = compile_tun_guard_ruleset_with_wan6(&store, true, &[])
            .expect("tun guard must emit when dns_intercept_all is enabled");
        assert!(tun_nft.contains("chain dns_redirect"));
        assert!(tun_nft.contains("chain dns_guard_prerouting"));
        assert!(tun_nft.contains("th dport 853 reject with icmpx type port-unreachable"));
        assert!(tun_nft.contains("104.16.248.249"));
        assert!(tun_nft.contains("meta l4proto { tcp, udp } th dport { 443, 853 } reject"));
    }

    #[test]
    fn test_direct_fallback_veto_and_kill_switch_ruleset() {
        let mut store = RouterStoreData::default();
        store.settings.emergency_direct_bypass = true;
        assert_eq!(direct_fallback_veto(&store), None);

        store.sections[0].enabled = true;
        store.sections[0].action = "bypass".to_string();
        store.sections[0].fail_policy = "block".to_string();
        assert_eq!(direct_fallback_veto(&store), None);

        store.sections[0].action = "proxy".to_string();
        let veto = direct_fallback_veto(&store).expect("fail_policy=block vetoes direct fallback");
        assert!(veto.contains("fail_policy=block:"));
        assert!(crate::store::effective_dns_intercept_all(&store));
        assert!(crate::store::effective_webrtc_leak_protect(&store));

        let tproxy_fc = compile_nftables_ruleset_with_wan6(&store, false, &[]);
        assert!(tproxy_fc.contains("chain fail_closed_forward"));
        assert!(tproxy_fc.contains("tachyon-fail-closed-forward"));
        assert!(tproxy_fc.contains("chain dns_redirect"));

        store.sections[0].fail_policy = "direct".to_string();
        store.settings.emergency_direct_bypass = false;
        assert_eq!(
            direct_fallback_veto(&store).as_deref(),
            Some("emergency_direct_bypass=0")
        );

        let settings = GlobalSettings {
            source_network_interfaces: vec![
                "br-lan".to_string(),
                "bad;iface".to_string(),
                "br-guest".to_string(),
                "br-lan".to_string(),
            ],
            ..GlobalSettings::default()
        };
        let ifaces = kill_switch_source_interfaces(&settings);
        assert_eq!(ifaces, vec!["br-lan", "br-guest"]);
        let ks = compile_kill_switch_ruleset(&ifaces);
        assert!(ks.contains("table inet TachyonKillSwitch"));
        assert!(ks.contains("set open"));
        assert!(!ks.contains("flush set inet TachyonKillSwitch open"));
        assert!(
            ks.contains(
                "iifname != @open counter drop comment \"tachyon fail-closed kill-switch\""
            )
        );
        assert!(ks.contains("th dport { 53, 853 } iifname != @open counter drop comment \"tachyon fail-closed kill-switch dns\""));
    }

    #[test]
    fn test_sync_kill_switch_fw4_include_respects_autostart() {
        let dir = std::env::temp_dir().join(format!("tachyon-ks-fw4-{}", std::process::id()));
        let fw4_root = dir.join("nftables.d");
        let fw4_file = fw4_root.join("ruleset-post").join(KILL_SWITCH_INCLUDE_FILE);
        std::fs::create_dir_all(fw4_root.clone()).unwrap();

        assert!(sync_kill_switch_fw4_include(
            &fw4_root,
            &fw4_file,
            "table inet TachyonKillSwitch {}\n",
            true
        ));
        assert!(fw4_file.exists());

        assert!(sync_kill_switch_fw4_include(
            &fw4_root,
            &fw4_file,
            "table inet TachyonKillSwitch {}\n",
            false
        ));
        assert!(
            !fw4_file.exists(),
            "disabled autostart must remove persistent kill-switch include"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "parental")]
    #[test]
    fn test_rule_ordering_and_explicit_lan_ifaces() {
        let mut store = RouterStoreData::default();
        store.settings.source_network_interfaces = vec!["br-guest".to_string()];
        assert_eq!(collect_managed_lan_ifaces(&store), vec!["br-guest"]);

        store.settings.enable_ipv6 = true;
        store.settings.ipv6_mode = "tunnel_over_v4".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.exclude_ntp = true;
        store.settings.torrserver_direct_enabled = true;
        store.settings.webrtc_leak_protect = true;
        store.settings.disable_quic = true;
        store.settings.dns_intercept_all = true;
        store.settings.block_doh = true;
        store.settings.route_router_traffic = true;
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "ts1".to_string(),
            enabled: true,
            source_type: "tailscale".to_string(),
            tailscale_mode: "singbox".to_string(),
            ..Default::default()
        });
        #[cfg(feature = "parental")]
        store.profiles.push(crate::store::ParentalProfile {
            id: "p1".to_string(),
            enabled: true,
            paused_until_unix: i64::MAX,
            device_ips: vec!["AA:BB:CC:DD:EE:01".to_string()],
            ..Default::default()
        });

        let nft = compile_nftables_ruleset(&store);
        let pre_start = nft.find("chain prerouting").expect("prerouting");
        let out_start = nft.find("chain mangle_output").expect("mangle_output");
        let pre = &nft[pre_start..out_start];
        let out = &nft[out_start..];

        #[cfg(feature = "parental")]
        let pre_block_mac = pre
            .find("ether saddr aa:bb:cc:dd:ee:01 drop")
            .expect("pre block mac");
        let pre_doh = pre.find("ip daddr { 1.1.1.1").expect("pre doh");
        let pre_ts = pre.find("ip daddr 100.64.0.0/10").expect("pre ts");
        let pre_fake6 = pre.find("ip6 daddr 2001:2::/48").expect("pre fake6");
        #[cfg(feature = "parental")]
        assert!(pre_block_mac < pre_ts);
        assert!(pre_doh < pre_ts);
        assert!(pre_doh < pre_fake6);

        let out_ntp = out.find("udp dport 123 return").expect("out ntp");
        let out_doh = out.find("ip daddr { 1.1.1.1").expect("out doh");
        let out_ts = out.find("ip daddr 100.64.0.0/10").expect("out ts");
        let out_fake6 = out.find("ip6 daddr 2001:2::/48").expect("out fake6");
        assert!(out_ntp < out_ts);
        assert!(out_doh < out_ts);
        assert!(out_doh < out_fake6);
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_build_firewall_sync_commands_opens_enabled_ports_and_skips_unchanged() {
        let mut store = RouterStoreData::default();
        store.servers.push(crate::store::InboundServer {
            id: "VlessReality".to_string(),
            enabled: true,
            protocol: "vless".to_string(),
            listen_port: 8445,
            open_firewall_port: true,
            ..Default::default()
        });
        store.servers.push(crate::store::InboundServer {
            id: "DisabledSrv".to_string(),
            enabled: false,
            protocol: "vless".to_string(),
            listen_port: 8449,
            open_firewall_port: true,
            ..Default::default()
        });

        let cmds = build_firewall_sync_commands(&store, "");
        assert!(!cmds.is_empty());
        assert!(
            cmds.iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_srv_VlessReality.dest_port=8445"])
        );
        assert!(
            cmds.iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_srv_VlessReality.proto=tcp"])
        );

        let matching_uci = "\
firewall.tachyon_srv_VlessReality=rule
firewall.tachyon_srv_VlessReality.name='Tachyon server VlessReality'
firewall.tachyon_srv_VlessReality.src='wan'
firewall.tachyon_srv_VlessReality.dest_port='8445'
firewall.tachyon_srv_VlessReality.proto='tcp'
firewall.tachyon_srv_VlessReality.target='ACCEPT'
firewall.tachyon_srv_VlessReality.enabled='1'
firewall.tachyon_srv_StaleOld=rule
firewall.tachyon_srv_StaleOld.target='ACCEPT'
";
        let sync_cmds = build_firewall_sync_commands(&store, matching_uci);
        assert_eq!(
            sync_cmds,
            vec![vec![
                "delete".to_string(),
                "firewall.tachyon_srv_StaleOld".to_string()
            ]]
        );

        let clean_uci = "\
firewall.tachyon_srv_VlessReality=rule
firewall.tachyon_srv_VlessReality.src='wan'
firewall.tachyon_srv_VlessReality.dest_port='8445'
firewall.tachyon_srv_VlessReality.proto='tcp'
firewall.tachyon_srv_VlessReality.target='ACCEPT'
firewall.tachyon_srv_VlessReality.enabled='1'
";
        assert!(build_firewall_sync_commands(&store, clean_uci).is_empty());

        // Verify per-protocol transport precision: mtproto/http -> tcp, ss -> tcp udp, hysteria2 -> udp
        let mut store2 = RouterStoreData::default();
        store2.servers.push(crate::store::InboundServer {
            id: "Mtproto".to_string(),
            enabled: true,
            protocol: "mtproto".to_string(),
            listen_port: 8446,
            open_firewall_port: true,
            ..Default::default()
        });
        store2.servers.push(crate::store::InboundServer {
            id: "HttpTls".to_string(),
            enabled: true,
            protocol: "http".to_string(),
            listen_port: 8080,
            open_firewall_port: true,
            ..Default::default()
        });
        store2.servers.push(crate::store::InboundServer {
            id: "SsMix".to_string(),
            enabled: true,
            protocol: "shadowsocks".to_string(),
            listen_port: 8388,
            open_firewall_port: true,
            ..Default::default()
        });
        store2.servers.push(crate::store::InboundServer {
            id: "Hy2".to_string(),
            enabled: true,
            protocol: "hysteria2".to_string(),
            listen_port: 8443,
            open_firewall_port: true,
            ..Default::default()
        });
        let cmds2 = build_firewall_sync_commands(&store2, "");
        assert!(
            cmds2
                .iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_srv_Mtproto.proto=tcp"])
        );
        assert!(
            cmds2
                .iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_srv_HttpTls.proto=tcp"])
        );
        assert!(
            cmds2
                .iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_srv_SsMix.proto=tcp udp"])
        );
        assert!(
            cmds2
                .iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_srv_Hy2.proto=udp"])
        );

        let mut store3 = RouterStoreData::default();
        store3.servers.push(crate::store::InboundServer {
            id: "MieruTcp".to_string(),
            enabled: true,
            protocol: "mieru".to_string(),
            listen_port: 8447,
            mieru_transport: "TCP".to_string(),
            open_firewall_port: true,
            ..Default::default()
        });
        store3.servers.push(crate::store::InboundServer {
            id: "MieruUdp".to_string(),
            enabled: true,
            protocol: "mieru".to_string(),
            listen_port: 9000,
            listen_port_range: "9000-9005".to_string(),
            mieru_transport: "UDP".to_string(),
            open_firewall_port: true,
            ..Default::default()
        });
        let cmds3 = build_firewall_sync_commands(&store3, "");
        assert!(
            cmds3
                .iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_srv_MieruTcp.dest_port=8447"])
        );
        assert!(
            cmds3
                .iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_srv_MieruTcp.proto=tcp"])
        );
        assert!(cmds3.iter().any(|c| c
            == &vec![
                "set",
                "firewall.tachyon_srv_MieruUdp.dest_port=9000 9000-9005"
            ]));
        assert!(
            cmds3
                .iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_srv_MieruUdp.proto=udp"])
        );
    }

    #[test]
    fn test_parse_uci_dhcp_lan_snapshot_v1_8_markers_and_space_dns() {
        let raw = "\
dhcp.lan=dhcp
dhcp.lan.ra='disabled'
dhcp.lan.tachyon_lan_ra='__absent__'
dhcp.lan.tachyon_lan_dhcpv6='__tachyon_unset__'
dhcp.lan.tachyon_lan_ndp='relay'
dhcp.lan.tachyon_lan_dns='2001:4860:4860::8888 2606:4700:4700::1111'
";
        let snap = parse_uci_dhcp_lan_snapshot(raw);
        assert!(snap.exists);
        let backup = snap.backup.expect("backup must be parsed");
        assert_eq!(backup.ra, None);
        assert_eq!(backup.dhcpv6, None);
        assert_eq!(backup.ndp.as_deref(), Some("relay"));
        assert_eq!(
            backup.dns,
            vec![
                "2001:4860:4860::8888".to_string(),
                "2606:4700:4700::1111".to_string()
            ]
        );

        let raw_absent_dns = "\
dhcp.lan=dhcp
dhcp.lan.tachyon_lan_dns='__absent__'
";
        let snap_absent = parse_uci_dhcp_lan_snapshot(raw_absent_dns);
        assert!(snap_absent.backup.unwrap().dns.is_empty());
    }

    #[test]
    fn test_dnsmasq_snapshot_sync_and_restore_plans() {
        let raw = "\
dhcp.cfg01411c=dnsmasq
dhcp.cfg01411c.rebind_protection='1'
dhcp.cfg01411c.cachesize='1000'
";
        let snap = parse_uci_dnsmasq_snapshot(raw);
        assert!(snap.exists);
        assert_eq!(snap.rebind_protection.as_deref(), Some("1"));
        assert_eq!(snap.cachesize.as_deref(), Some("1000"));
        assert_eq!(snap.backup_rebind_protection, None);
        assert_eq!(snap.backup_cachesize, None);

        let plan = compute_dnsmasq_sync_plan(&snap, true);
        assert!(plan.changed);
        assert_eq!(
            plan.set_opts,
            vec![
                ("tachyon_rebind_protection", "1".to_string()),
                ("rebind_protection", "0".to_string()),
                ("tachyon_cachesize", "1000".to_string()),
                ("cachesize", "0".to_string()),
            ]
        );

        let updated = parse_uci_dnsmasq_snapshot(
            "\
dhcp.cfg01411c=dnsmasq
dhcp.cfg01411c.rebind_protection='0'
dhcp.cfg01411c.cachesize='0'
dhcp.cfg01411c.tachyon_rebind_protection='1'
dhcp.cfg01411c.tachyon_cachesize='1000'
",
        );
        let idempotent = compute_dnsmasq_sync_plan(&updated, true);
        assert!(!idempotent.changed);
        assert!(idempotent.set_opts.is_empty());
        assert!(idempotent.del_opts.is_empty());

        // Turning FakeIP off while running restores original cachesize without touching rebind_protection.
        let fakeip_off = compute_dnsmasq_sync_plan(&updated, false);
        assert!(fakeip_off.changed);
        assert_eq!(fakeip_off.set_opts, vec![("cachesize", "1000".to_string())]);
        assert_eq!(fakeip_off.del_opts, vec!["tachyon_cachesize"]);

        let after_fakeip_off = parse_uci_dnsmasq_snapshot(
            "\
dhcp.cfg01411c=dnsmasq
dhcp.cfg01411c.rebind_protection='0'
dhcp.cfg01411c.cachesize='1000'
dhcp.cfg01411c.tachyon_rebind_protection='1'
",
        );
        let fakeip_off_idempotent = compute_dnsmasq_sync_plan(&after_fakeip_off, false);
        assert!(!fakeip_off_idempotent.changed);

        let unset_backup = parse_uci_dnsmasq_snapshot(
            "\
dhcp.cfg01411c=dnsmasq
dhcp.cfg01411c.rebind_protection='0'
dhcp.cfg01411c.cachesize='0'
dhcp.cfg01411c.tachyon_rebind_protection='1'
dhcp.cfg01411c.tachyon_cachesize='unset'
",
        );
        let unset_plan = compute_dnsmasq_sync_plan(&unset_backup, false);
        assert!(unset_plan.changed);
        assert!(unset_plan.set_opts.is_empty());
        assert_eq!(unset_plan.del_opts, vec!["cachesize", "tachyon_cachesize"]);

        let restore = compute_dnsmasq_restore_plan(&updated);
        assert!(restore.changed);
        assert_eq!(
            restore.set_opts,
            vec![
                ("rebind_protection", "1".to_string()),
                ("cachesize", "1000".to_string()),
            ]
        );
        assert_eq!(
            restore.del_opts,
            vec!["tachyon_rebind_protection", "tachyon_cachesize"]
        );

        // AdGuard Home mode (`port='0'`) skips dnsmasq mutation altogether.
        let adg = parse_uci_dnsmasq_snapshot(
            "\
dhcp.cfg01411c=dnsmasq
dhcp.cfg01411c.port='0'
dhcp.cfg01411c.server='1.1.1.1' '8.8.8.8'
",
        );
        assert!(is_dnsmasq_adguard_mode(&adg));
        let mut settings = GlobalSettings::default();
        assert!(!compute_dnsmasq_sync_plan_with_settings(&adg, &settings).changed);

        // Normal mode backs up and removes `dhcp.@dnsmasq[0].server` so dnsmasq does not query ISP DNS in parallel.
        let with_srv = parse_uci_dnsmasq_snapshot(
            "\
dhcp.cfg01411c=dnsmasq
dhcp.cfg01411c.server='1.1.1.1' '8.8.8.8'
dhcp.cfg01411c.cachesize='150'
",
        );
        settings.fakeip_enabled = false;
        settings.dns_local_cache = true;
        settings.dns_cache_size = 500;
        let srv_plan = compute_dnsmasq_sync_plan_with_settings(&with_srv, &settings);
        assert!(srv_plan.changed);
        assert!(
            srv_plan
                .set_opts
                .contains(&("tachyon_prev_server", "1.1.1.1 8.8.8.8".to_string()))
        );
        assert!(srv_plan.del_opts.contains(&"server"));
        assert!(
            srv_plan
                .set_opts
                .contains(&("cachesize", "500".to_string()))
        );

        let backed_up = parse_uci_dnsmasq_snapshot(
            "\
dhcp.cfg01411c=dnsmasq
dhcp.cfg01411c.rebind_protection='0'
dhcp.cfg01411c.cachesize='500'
dhcp.cfg01411c.tachyon_rebind_protection='1'
dhcp.cfg01411c.tachyon_cachesize='150'
dhcp.cfg01411c.tachyon_prev_server='1.1.1.1 8.8.8.8'
",
        );
        let srv_restore = compute_dnsmasq_restore_plan(&backed_up);
        assert_eq!(
            srv_restore.add_list_opts,
            vec![("server", vec!["1.1.1.1".to_string(), "8.8.8.8".to_string()])]
        );
        assert!(srv_restore.del_opts.contains(&"tachyon_prev_server"));
    }

    #[test]
    fn test_dnat_port_forwarding_nat_reflection_and_local_router_bypass() {
        let fw_raw = "\
config redirect 'jellyfin_https'
\toption name 'Jellyfin HTTPS'
\toption src 'wan'
\toption src_dport '443'
\toption dest 'lan'
\toption dest_ip '192.168.1.50'
\toption dest_port '443'
\toption proto 'tcp'

config redirect 'alt_web'
\toption src 'wan'
\toption src_dport '8443'
\toption dest_ip '192.168.1.50'
\toption dest_port '8096'
\toption proto 'tcp udp'

config redirect 'no_reflect'
\toption src 'wan'
\toption src_dport '9000'
\toption dest_ip '192.168.1.50'
\toption reflection '0'

config redirect 'disabled_rule'
\toption enabled '0'
\toption src 'wan'
\toption src_dport '8080'
\toption dest_ip '192.168.1.50'
";
        let net_raw = "\
config interface 'loopback'
\toption ipaddr '127.0.0.1'

config interface 'lan'
\toption device 'br-lan'
\toption ipaddr '192.168.1.1'

config interface 'wan'
\toption ipaddr '198.51.100.25'
";
        let redirects = parse_firewall_dnat_redirects(fw_raw);
        assert_eq!(redirects.len(), 2);
        assert_eq!(redirects[0].src_dport, "443");
        assert_eq!(redirects[0].dest_ip, "192.168.1.50");
        assert_eq!(redirects[0].dest_port.as_deref(), Some("443"));
        assert_eq!(redirects[0].protos, vec!["tcp"]);
        assert_eq!(redirects[1].src_dport, "8443");
        assert_eq!(redirects[1].dest_port.as_deref(), Some("8096"));
        assert_eq!(redirects[1].protos, vec!["tcp", "udp"]);

        let lan_ips = collect_lan_router_ipv4s_from_network(net_raw);
        assert_eq!(lan_ips, vec!["192.168.1.1".to_string()]);

        let mut store = RouterStoreData::default();
        store.settings.disable_quic = true;
        let nft = compile_nftables_ruleset_full(&store, false, &[], &redirects, &lan_ips);

        // 1. Prerouting must run after fw4 dstnat (-100) so NAT reflection executes first
        let pre_start = nft.find("chain prerouting {").expect("chain prerouting");
        let out_start = nft
            .find("chain mangle_output {")
            .expect("chain mangle_output");
        let pre = &nft[pre_start..out_start];
        let out = &nft[out_start..];
        assert!(
            pre.contains("type filter hook prerouting priority -90; policy accept;"),
            "prerouting must run after fw4 dstnat (-100): {pre}"
        );
        let idx_dnat = pre
            .find("ct status dnat return")
            .expect("prerouting ct status dnat return");
        let idx_fib = pre
            .find("fib daddr type local return")
            .expect("prerouting fib daddr type local return");
        let idx_quic = pre.find("udp dport 443 reject").expect("disable_quic");
        let idx_tproxy = pre
            .find("tproxy ip to 127.0.0.1:1602")
            .expect("tproxy rule");
        assert!(idx_dnat < idx_quic && idx_fib < idx_quic && idx_fib < idx_tproxy);

        // 2. mangle_output also skips ct status dnat & router local IPs
        assert!(out.contains("fib daddr type local return"));
        assert!(out.contains("ct status dnat return"));

        // 3. Router OUTPUT DNAT reflection uses numeric priority -100 (and postrouting 100) so
        //    nftables <= 1.0.8 (OpenWrt 23.05) never rejects symbolic `dstnat` on `hook output`.
        assert!(nft.contains("chain dnat_output {"));
        assert!(nft.contains("type nat hook output priority -100; policy accept;"));
        assert!(!nft.contains("priority dstnat"));
        assert!(nft.contains("type nat hook postrouting priority 100; policy accept;"));
        assert!(nft.contains("ip daddr 127.0.0.0/8 return"));
        assert!(nft.contains("ip daddr { 192.168.1.1 } return"));
        assert!(nft.contains(
            "fib daddr type local tcp dport 443 dnat ip to 192.168.1.50:443 comment \"tachyon-dnat-reflection\""
        ));
        assert!(nft.contains(
            "fib daddr type local udp dport 8443 dnat ip to 192.168.1.50:8096 comment \"tachyon-dnat-reflection\""
        ));
        assert!(!nft.contains("192.168.1.50:9000") && !nft.contains("dport 9000"));
        assert!(!nft.contains("dport 8080"));
        assert!(nft.contains("chain postrouting_dnat_output {"));
        assert!(nft.contains(
            "meta nfproto ipv4 fib saddr type local oifname { \"br-lan\" } ip daddr { 192.168.1.50 } ct status dnat masquerade comment \"tachyon-dnat-output-snat\""
        ));

        // 4. TUN mode guard ruleset also emits dnat_output when port forwards exist
        let tun_nft = compile_tun_guard_ruleset_full(&store, true, &[], &redirects, &lan_ips)
            .expect("tun guard must emit when dnat redirects exist");
        assert!(tun_nft.contains("chain dnat_output {"));
        assert!(tun_nft.contains("type nat hook output priority -100; policy accept;"));
        assert!(!tun_nft.contains("priority dstnat"));
        assert!(tun_nft.contains("chain postrouting_dnat_output {"));
    }

    #[cfg(feature = "parental")]
    #[test]
    fn test_guest_mode_zero_trust_emits_guest_guard_and_custom_panel_port() {
        let mut store = RouterStoreData::default();
        store.settings.listen_port = 1688;
        store.settings.ipv6_mode = "dual_stack".to_string();
        store.guest_mode.enabled = true;
        store.guest_mode.mode = "inverted".to_string();
        store.guest_mode.block_router_admin = true;
        store.guest_mode.isolate_lan = true;
        store.guest_mode.allow_proxy = false;

        // Empty trusted_devices must not trigger self-lockout
        let empty_nft = compile_nftables_ruleset_with_wan6(&store, true, &[]);
        assert!(!empty_nft.contains("chain guest_guard"));
        assert!(!empty_nft.contains("jump guest_guard"));

        store.guest_mode.trusted_devices = vec![
            "192.168.1.50".to_string(),
            "fd00::50".to_string(),
            "AA:BB:CC:DD:EE:11".to_string(),
        ];

        for mode in ["inverted", "all"] {
            store.guest_mode.mode = mode.to_string();
            let nft = compile_nftables_ruleset_with_wan6(&store, true, &[]);
            assert!(nft.contains("chain guest_guard {"));
            assert!(nft.contains("ip saddr { 192.168.1.50 } return"));
            assert!(nft.contains("ip6 saddr { fd00::50 } return"));
            assert!(nft.contains("ether saddr { aa:bb:cc:dd:ee:11 } return"));
            assert!(nft.contains("udp dport { 67, 68, 547 } return"));
            assert!(
                nft.contains(
                    "ip daddr @localv4 meta l4proto { tcp, udp } th dport { 22, 80, 443, 1680, 1688, 9090 } drop"
                )
            );
            assert!(
                nft.contains(
                    "ip6 daddr @localv6 meta l4proto { tcp, udp } th dport { 22, 80, 443, 1680, 1688, 9090 } drop"
                )
            );
            assert!(
                nft.contains(
                    "fib daddr type local meta l4proto { tcp, udp } th dport { 22, 80, 443, 1680, 1688, 9090 } drop"
                )
            );
            assert!(nft.contains("\n        accept\n"));
            assert!(nft.contains("        jump guest_guard"));

            store.settings.proxy_mode = "tun".to_string();
            let tun_nft = compile_tun_guard_ruleset_with_wan6(&store, true, &[])
                .expect("tun guard must emit guest_guard_prerouting in zero-trust mode");
            assert!(tun_nft.contains("set localv4 {"));
            assert!(tun_nft.contains("set localv6 {"));
            assert!(tun_nft.contains("chain guest_guard {"));
            assert!(tun_nft.contains("chain guest_guard_prerouting {"));
            assert!(tun_nft.contains("        jump guest_guard"));
            // In TUN mode include_allow_proxy_accept is false
            let guard_start = tun_nft.find("chain guest_guard {").unwrap();
            let guard_end = tun_nft[guard_start..].find("\n    }\n").unwrap() + guard_start;
            assert!(!tun_nft[guard_start..guard_end].contains("\n        accept\n"));
            store.settings.proxy_mode = "tproxy".to_string();
        }
    }

    #[test]
    fn test_tailscale_bitwise_marks_fakeip_and_source_iface() {
        let mut store = RouterStoreData::default();
        store.settings.fakeip_enabled = true;
        store.settings.enable_ipv6 = true;
        let nft = compile_nftables_ruleset_with_wan6(&store, true, &[]);

        let pre_start = nft.find("chain prerouting").expect("chain prerouting");
        let out_start = nft
            .find("chain mangle_output")
            .expect("chain mangle_output");
        let pre = &nft[pre_start..out_start];
        let mangle_out = &nft[out_start..];

        assert!(pre.contains("iifname { \"fptn0\" } return"));
        assert!(pre.contains("iifname \"tun-fptn*\" return"));
        assert!(
            pre.contains(
                "iifname \"tailscale0\" meta nfproto ipv4 ip daddr != 198.18.0.0/15 return"
            )
        );
        assert!(
            pre.contains(
                "iifname \"tailscale0\" meta nfproto ipv6 ip6 daddr != 2001:2::/48 return"
            )
        );
        assert!(pre.contains("\"tailscale0\", \"lo\""));
        assert!(pre.contains(
            "meta nfproto ipv4 ip daddr != 198.18.0.0/15 meta mark & 0x00340000 != 0 return"
        ));
        assert!(pre.contains(
            "meta nfproto ipv6 ip6 daddr != 2001:2::/48 meta mark & 0x00340000 != 0 return"
        ));
        assert!(pre.contains("meta mark & 0x00080000 != 0 return"));
        assert!(mangle_out.contains("meta mark & 0x00340000 != 0 return"));
        assert!(mangle_out.contains("meta mark & 0x00080000 != 0 return"));

        // When tailscale0 is configured in source_network_interfaces, prerouting intercepts all tailscale0 traffic
        store
            .settings
            .source_network_interfaces
            .push("tailscale0".to_string());
        let src_nft = compile_nftables_ruleset_with_wan6(&store, true, &[]);
        let src_pre_start = src_nft.find("chain prerouting").expect("chain prerouting");
        let src_out_start = src_nft
            .find("chain mangle_output")
            .expect("chain mangle_output");
        let src_pre = &src_nft[src_pre_start..src_out_start];
        assert!(src_pre.contains("iifname { \"fptn0\" } return"));
        assert!(src_pre.contains("iifname \"tun-fptn*\" return"));
        assert!(!src_pre.contains("iifname \"tailscale0\" meta nfproto ipv4 ip daddr !="));
        assert!(src_pre.contains("iifname != { \"br-lan\", \"tailscale0\", \"lo\" } return"));

        // With fakeip_enabled = false and tailscale0 not a source iface, tailscale0 returns unconditionally
        let mut no_fakeip = RouterStoreData::default();
        no_fakeip.settings.fakeip_enabled = false;
        let no_fakeip_nft = compile_nftables_ruleset(&no_fakeip);
        let nf_pre_start = no_fakeip_nft
            .find("chain prerouting")
            .expect("chain prerouting");
        let nf_out_start = no_fakeip_nft
            .find("chain mangle_output")
            .expect("chain mangle_output");
        let nf_pre = &no_fakeip_nft[nf_pre_start..nf_out_start];
        assert!(nf_pre.contains("iifname { \"tailscale0\", \"fptn0\" } return"));
        assert!(nf_pre.contains("iifname \"tun-fptn*\" return"));
    }

    #[test]
    fn test_firewall_sync_opens_panel_port_for_restrictive_tailscale_zone() {
        let mut store = RouterStoreData::default();
        store.settings.listen_port = 1680;
        store.settings.tailscale_web_access = "auto".to_string();

        let restrictive_uci = "\
firewall.ts_zone=zone
firewall.ts_zone.name='tailscale'
firewall.ts_zone.device='tailscale0'
firewall.ts_zone.input='REJECT'
firewall.ts_zone.output='ACCEPT'
firewall.ts_zone.forward='REJECT'
";
        let cmds = build_firewall_sync_commands(&store, restrictive_uci);
        assert!(
            cmds.iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_ts_panel=rule"])
        );
        assert!(
            cmds.iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_ts_panel.src=tailscale"])
        );
        assert!(
            cmds.iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_ts_panel.dest_port=1680"])
        );
        assert!(
            cmds.iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_ts_panel.proto=tcp"])
        );
        assert!(
            cmds.iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_ts_panel.target=ACCEPT"])
        );

        let matching_uci = format!(
            "{restrictive_uci}\
firewall.tachyon_ts_panel=rule
firewall.tachyon_ts_panel.name='Tachyon panel via Tailscale'
firewall.tachyon_ts_panel.src='tailscale'
firewall.tachyon_ts_panel.dest_port='1680'
firewall.tachyon_ts_panel.proto='tcp'
firewall.tachyon_ts_panel.target='ACCEPT'
firewall.tachyon_ts_panel.enabled='1'
"
        );
        assert!(build_firewall_sync_commands(&store, &matching_uci).is_empty());

        // Zone with input=ACCEPT removes redundant rule
        let open_zone_uci = "\
firewall.ts_zone=zone
firewall.ts_zone.name='tailscale'
firewall.ts_zone.device='tailscale0'
firewall.ts_zone.input='ACCEPT'
firewall.tachyon_ts_panel=rule
firewall.tachyon_ts_panel.src='tailscale'
firewall.tachyon_ts_panel.dest_port='1680'
firewall.tachyon_ts_panel.proto='tcp'
firewall.tachyon_ts_panel.target='ACCEPT'
firewall.tachyon_ts_panel.enabled='1'
";
        let del_open = build_firewall_sync_commands(&store, open_zone_uci);
        assert_eq!(
            del_open,
            vec![vec![
                "delete".to_string(),
                "firewall.tachyon_ts_panel".to_string()
            ]]
        );

        // tailscale_web_access = "0" deletes the rule even on restrictive zone
        store.settings.tailscale_web_access = "0".to_string();
        let del_disabled = build_firewall_sync_commands(&store, &matching_uci);
        assert_eq!(
            del_disabled,
            vec![vec![
                "delete".to_string(),
                "firewall.tachyon_ts_panel".to_string()
            ]]
        );
    }

    #[test]
    fn test_dnat_output_empty_lan_v4_ips_protects_localv4_and_preserves_src_dip() {
        let fw_raw = "\
config redirect 'explicit_wan_http'
\toption src 'wan'
\toption src_dip '198.51.100.25'
\toption src_dport '80'
\toption dest_ip '192.168.1.60'
\toption dest_port '8080'
\toption proto 'tcp'

config redirect 'wildcard_wan_https'
\toption src 'wan'
\toption src_dport '443'
\toption dest_ip '192.168.1.50'
\toption dest_port '443'
\toption proto 'tcp'

config redirect 'restricted_src_ip'
\toption src 'wan'
\toption src_ip '203.0.113.10'
\toption src_dport '2222'
\toption dest_ip '192.168.1.50'
\toption dest_port '22'
\toption proto 'tcp'
";
        let redirects = parse_firewall_dnat_redirects(fw_raw);
        assert_eq!(
            redirects.len(),
            2,
            "src_ip-restricted redirect must be skipped"
        );

        let mut store = RouterStoreData::default();
        store.settings.fakeip_enabled = true;
        store.settings.fakeip_inet4_range = "198.18.0.0/15".to_string();

        // Empty lan_v4_ips in TProxy mode: explicit src_dip comes first, @localv4 return guards fib daddr type local
        let nft = compile_nftables_ruleset_full(&store, false, &[], &redirects, &[]);
        let dnat_start = nft.find("chain dnat_output {").expect("dnat_output");
        let post_start = nft
            .find("chain postrouting_dnat_output {")
            .expect("postrouting_dnat_output");
        let dnat = &nft[dnat_start..post_start];
        let post = &nft[post_start..];

        let idx_lo = dnat.find("ip daddr 127.0.0.0/8 return").expect("lo return");
        let idx_fakeip = dnat
            .find("ip daddr 198.18.0.0/15 return")
            .expect("fakeip return");
        let idx_explicit = dnat
            .find("ip daddr 198.51.100.25 tcp dport 80 dnat ip to 192.168.1.60:8080")
            .expect("explicit src_dip dnat");
        let idx_localv4 = dnat
            .find("ip daddr @localv4 return")
            .expect("localv4 guard when lan_v4_ips empty");
        let idx_fib = dnat
            .find("fib daddr type local tcp dport 443 dnat ip to 192.168.1.50:443")
            .expect("wildcard fib dnat");

        assert!(idx_lo < idx_explicit);
        assert!(idx_fakeip < idx_explicit);
        assert!(idx_explicit < idx_localv4);
        assert!(idx_localv4 < idx_fib);
        assert!(!nft.contains("dport 2222"));

        assert!(post.contains(
            "meta nfproto ipv4 fib saddr type local oifname { \"br-lan\" } ip daddr { 192.168.1.60, 192.168.1.50 } ct status dnat masquerade"
        ));

        // TUN guard mode with empty lan_v4_ips must also emit `set localv4` so `@localv4` resolves
        let tun_nft = compile_tun_guard_ruleset_full(&store, true, &[], &redirects, &[])
            .expect("tun guard emits when dnat_redirects present");
        assert!(tun_nft.contains("set localv4 {"));
        assert!(tun_nft.contains("ip daddr @localv4 return"));
    }

    #[test]
    fn test_router_originated_fakeip_vs_wan_dnat_reflection_and_reply_safety() {
        let redirects = vec![FirewallDnatRedirect {
            protos: vec!["tcp", "udp"],
            src_dip: None,
            src_dport: "443".to_string(),
            dest_ip: "192.168.1.50".to_string(),
            dest_port: Some("443".to_string()),
        }];
        let lan_ips = vec!["192.168.1.1".to_string()];

        let mut store = RouterStoreData::default();
        store.settings.selective_tproxy = false;
        store.settings.fakeip_enabled = true;
        store.settings.fakeip_inet4_range = "198.18.0.0/15".to_string();
        store.settings.route_router_traffic = true;
        store.settings.disable_quic = true;
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "ts_emb".to_string(),
            enabled: true,
            source_type: "tailscale".to_string(),
            tailscale_mode: "singbox".to_string(),
            ..Default::default()
        });

        let nft = compile_nftables_ruleset_full(&store, false, &[], &redirects, &lan_ips);
        let dnat_start = nft.find("chain dnat_output {").expect("dnat_output");
        let out_start = nft.find("chain mangle_output {").expect("mangle_output");
        let dnat = &nft[dnat_start..out_start];
        let out = &nft[out_start..];

        // dnat_output exempts FakeIPv4 and LAN router IPs before WAN DNAT reflection
        let dnat_fakeip = dnat
            .find("ip daddr 198.18.0.0/15 return")
            .expect("dnat_output fakeip return");
        let dnat_lan = dnat
            .find("ip daddr { 192.168.1.1 } return")
            .expect("dnat_output lan return");
        let dnat_rule = dnat
            .find("fib daddr type local tcp dport 443 dnat ip to 192.168.1.50:443")
            .expect("dnat_output reflection rule");
        assert!(dnat_fakeip < dnat_rule);
        assert!(dnat_lan < dnat_rule);

        // mangle_output skips reply traffic, DNATed traffic, and local router IPs BEFORE QUIC reject / Tailscale / FakeIP / route_router_traffic
        let out_reply = out
            .find("ct direction reply return")
            .expect("mangle_output ct direction reply return");
        let out_dnat = out
            .find("ct status dnat return")
            .expect("mangle_output ct status dnat return");
        let out_fib = out
            .find("fib daddr type local return")
            .expect("mangle_output fib daddr type local return");
        let out_quic = out
            .find("udp dport 443 reject")
            .expect("mangle_output disable_quic");
        let out_ts = out
            .find("ip daddr 100.64.0.0/10")
            .expect("mangle_output tailscale");
        let out_fakeip = out
            .find("ip daddr 198.18.0.0/15 meta l4proto { tcp, udp } meta mark set 0x10000000")
            .expect("mangle_output fakeip mark");
        let out_lo = out
            .find("oifname \"lo\" return")
            .expect("mangle_output lo return");
        let out_localv4 = out
            .find("ip daddr @localv4 return")
            .expect("mangle_output localv4 return");
        let out_router_all = out
            .rfind("\n        meta l4proto { tcp, udp } meta mark set 0x10000000")
            .expect("mangle_output route_router_traffic");

        assert!(out_reply < out_quic);
        assert!(out_dnat < out_quic);
        assert!(out_fib < out_quic);
        assert!(out_fib < out_ts);
        assert!(out_ts < out_fakeip);
        assert!(out_fakeip < out_lo);
        assert!(out_lo < out_localv4);
        assert!(out_localv4 < out_router_all);

        // In tunnel_over_v4 (wan6_available = false), FakeIPv6 mark rule MUST precede `oifname "lo" return`.
        store.settings.ipv6_mode = "tunnel_over_v4".to_string();
        let nft_v6 = compile_nftables_ruleset_full(&store, false, &[], &redirects, &lan_ips);
        let out_v6_start = nft_v6.find("chain mangle_output {").expect("mangle_output");
        let out_v6 = &nft_v6[out_v6_start..];
        let v6_fakeip = out_v6
            .find("ip6 daddr 2001:2::/48 meta l4proto { tcp, udp } meta mark set 0x10000000")
            .expect("mangle_output fakeip6 mark");
        let v6_lo = out_v6
            .find("oifname \"lo\" return")
            .expect("mangle_output lo return");
        assert!(v6_fakeip < v6_lo);
    }

    #[test]
    fn test_tls_handshake_packets_not_hitting_ct_direction_reply() {
        let mut store = RouterStoreData::default();
        store.settings.source_network_interfaces =
            vec!["br-lan".to_string(), "tailscale0".to_string()];
        store.settings.fakeip_enabled = true;
        store.settings.disable_quic = true;
        store.settings.block_doh = true;
        store.settings.proxy_mode = "tproxy".to_string();

        let nft = compile_nftables_ruleset_full(&store, false, &[], &[], &[]);
        let pre_start = nft.find("chain prerouting {").expect("prerouting");
        let out_start = nft.find("chain mangle_output {").expect("mangle_output");
        let pre = &nft[pre_start..out_start];

        // 1. Reply bypass in prerouting is strictly scoped to `ct direction reply` on managed LAN interfaces
        //    (never matching `ct direction original` TLS SYN/ClientHello packets or `lo`/`tailscale0` interfaces).
        assert!(pre.contains("type filter hook prerouting priority -90; policy accept;"));
        let idx_lo_guard = pre
            .find("iifname \"lo\" meta mark & 0x10000000 == 0 return")
            .expect("lo mark guard");
        let idx_reply = pre
            .find("iifname { \"br-lan\" } ct direction reply counter return comment \"tachyon-inbound-reply\"")
            .expect("lan ct direction reply return");
        assert!(!pre.contains("\"tailscale0\" } ct direction reply"));
        assert!(!pre.contains("\"lo\" } ct direction reply"));
        let idx_dnat = pre.find("ct status dnat return").expect("dnat bypass");
        let idx_local = pre
            .find("fib daddr type local return")
            .expect("local bypass");
        let idx_tproxy = pre
            .find("tproxy ip to 127.0.0.1:1602")
            .expect("tproxy target");

        assert!(idx_lo_guard < idx_reply);
        assert!(idx_reply < idx_dnat);
        assert!(idx_dnat < idx_local);
        assert!(idx_local < idx_tproxy);

        // 2. TUN mode (both fail-closed and regular) scopes mark 0x2022 to `ct direction reply`
        //    and `ct status dnat` on LAN ifaces so WAN->LAN port forwarding returns via WAN while
        //    client-originated outbound packets continue through the tunnel.
        store.settings.proxy_mode = "tun".to_string();
        store.settings.emergency_direct_bypass = true;
        let tun_normal_nft = compile_tun_guard_ruleset_full(&store, true, &[], &[], &[])
            .expect("normal tun guard ruleset must emit tun_mangle for DNAT/inbound replies");
        assert!(tun_normal_nft.contains(
            "iifname { \"br-lan\" } ct direction reply meta mark set 0x00002022 counter return comment \"tachyon-inbound-reply\""
        ));
        assert!(tun_normal_nft.contains(
            "iifname { \"br-lan\" } ct status dnat meta mark set 0x00002022 counter return comment \"tachyon-dnat-reply\""
        ));
        assert!(!tun_normal_nft.contains("chain fail_closed_forward"));

        store.settings.emergency_direct_bypass = false;
        let tun_nft = compile_tun_guard_ruleset_full(&store, false, &[], &[], &[])
            .expect("tun guard ruleset");
        assert!(tun_nft.contains(
            "iifname { \"br-lan\" } ct direction reply meta mark set 0x00002022 counter return comment \"tachyon-inbound-reply\""
        ));
        assert!(tun_nft.contains(
            "iifname { \"br-lan\" } ct status dnat meta mark set 0x00002022 counter return comment \"tachyon-dnat-reply\""
        ));
    }

    #[test]
    fn test_fw4_flow_offload_guard_tproxy_tun_and_no_ct_state_new() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.fakeip_inet4_range = "198.18.0.0/15".to_string();
        store.settings.fakeip_inet6_range = "fc00::/18".to_string();

        let tproxy_guard = compile_fw4_flow_offload_guard(&store, true);
        assert!(tproxy_guard.contains(
            "insert rule inet fw4 forward meta mark & 0x20000000 != 0 ct state established,related accept comment \"Tachyon: skip flow offload\""
        ));
        assert!(tproxy_guard.contains(
            "insert rule inet fw4 forward meta mark & 0x10000000 != 0 ct state established,related accept comment \"Tachyon: skip flow offload\""
        ));
        assert!(tproxy_guard.contains(
            "insert rule inet fw4 forward meta mark & 0x40000000 != 0 ct state established,related accept comment \"Tachyon: skip flow offload\""
        ));
        assert!(tproxy_guard.contains(
            "insert rule inet fw4 forward ip daddr 198.18.0.0/15 ct state established,related accept comment \"Tachyon: skip flow offload\""
        ));
        assert!(tproxy_guard.contains(
            "insert rule inet fw4 forward ip6 daddr fc00::/18 ct state established,related accept comment \"Tachyon: skip flow offload\""
        ));
        assert!(tproxy_guard.contains(
            "insert rule inet fw4 forward meta l4proto { tcp, udp } th dport 53 ct state established,related accept comment \"Tachyon: skip flow offload\""
        ));
        // `sport 53` must appear BEFORE `0x20000000` in file so sequential `insert rule` puts `0x20000000` first in chain.
        let pos_20 = tproxy_guard
            .find("0x20000000")
            .expect("0x20000000 insert rule");
        let pos_sport53 = tproxy_guard
            .find("th sport 53")
            .expect("th sport 53 insert rule");
        assert!(
            pos_sport53 < pos_20,
            "reverse insert ordering required so 0x20000000 ends up first in chain"
        );
        assert!(!tproxy_guard.contains("ct state new"));
        assert!(!tproxy_guard.contains("iifname \"tun0\""));

        store.settings.proxy_mode = "tun".to_string();
        store.settings.tun_interface = "tun0".to_string();
        let tun_guard = compile_fw4_flow_offload_guard(&store, false);
        assert!(tun_guard.contains(
            "insert rule inet fw4 forward iifname \"tun0\" ct state established,related accept comment \"Tachyon: skip flow offload\""
        ));
        assert!(tun_guard.contains(
            "insert rule inet fw4 forward oifname \"tun0\" ct state established,related accept comment \"Tachyon: skip flow offload\""
        ));
        assert!(tun_guard.contains(
            "insert rule inet fw4 forward meta mark & 0x00002022 != 0 ct state established,related accept comment \"Tachyon: skip flow offload\""
        ));
        assert!(!tun_guard.contains("ip6 daddr fc00::/18"));
        assert!(!tun_guard.contains("ct state new"));

        let sample_listing = "\
table inet fw4 {
\tchain forward { # handle 1
\t\tmeta mark & 0x20000000 != 0 ct state established,related accept comment \"Tachyon: skip flow offload\" # handle 17
\t\tmeta l4proto { tcp, udp } flow offload @ft; # handle 21
\t}
}";
        assert_eq!(
            collect_fw4_flow_offload_handles(sample_listing),
            vec!["17".to_string()]
        );
        assert!(!fw4_forward_guard_ordered_before_offload(
            sample_listing,
            &store,
            false
        ));

        let broken_listing = "\
table inet fw4 {
\tchain forward {
\t\tmeta l4proto { tcp, udp } flow add @ft
\t\tmeta mark & 0x20000000 != 0x00000000 ct state established,related accept comment \"Tachyon: skip flow offload\"
\t}
}";
        assert!(!fw4_forward_guard_ordered_before_offload(
            broken_listing,
            &store,
            false
        ));

        let split_listing = "\
table inet fw4 {
\tchain forward {
\t\tmeta mark & 0x20000000 != 0 ct state established,related accept comment \"Tachyon: skip flow offload\"
\t\tmeta l4proto { tcp, udp } flow add @ft
\t\tmeta l4proto { tcp, udp } th dport 53 ct state established,related accept comment \"Tachyon: skip flow offload\"
\t}
}";
        assert!(!fw4_forward_guard_ordered_before_offload(
            split_listing,
            &store,
            false
        ));

        let no_offload_listing = "\
table inet fw4 {
\tchain forward {
\t\tct state vmap { established : accept, related : accept }
\t}
}";
        assert!(fw4_forward_guard_ordered_before_offload(
            no_offload_listing,
            &store,
            false
        ));
    }

    #[cfg(feature = "parental")]
    #[test]
    fn test_tun_fail_closed_forward_parental_mac_and_wdtt_raw_port() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tun".to_string();
        store.settings.emergency_direct_bypass = false;
        store.settings.fakeip_enabled = true;
        store.settings.fakeip_inet6_range = "fc00::/18".to_string();
        store.profiles.push(crate::store::ParentalProfile {
            id: "kid".to_string(),
            enabled: true,
            paused_until_unix: i64::MAX / 2,
            device_ips: vec!["AA:BB:CC:11:22:33".to_string()],
            ..Default::default()
        });
        let tun_nft =
            compile_tun_guard_ruleset_full(&store, true, &[], &[], &[]).expect("tun guard ruleset");
        assert!(tun_nft.contains("chain parental_mac_guard"));
        assert!(tun_nft.contains("ether saddr aa:bb:cc:11:22:33 drop"));
        assert!(!tun_nft.contains("meta mark & 0x20000000"));
        assert!(tun_nft.contains("ip daddr @localv4 return"));
        assert!(tun_nft.contains("ip6 daddr != fc00::/18 ip6 daddr @localv6 return"));
        assert!(
            tun_nft.contains(
                "oifname != \"tun0\" counter drop comment \"tachyon-fail-closed-forward\""
            )
        );

        #[cfg(feature = "server-inbounds")]
        {
            store.servers.push(crate::store::InboundServer {
                id: "wdtt_srv".to_string(),
                enabled: true,
                protocol: "wdtt".to_string(),
                listen_port: 46000,
                wdtt_raw_port: 46001,
                open_firewall_port: true,
                ..Default::default()
            });
            let cmds = build_firewall_sync_commands(&store, "");
            assert!(
                cmds.iter()
                    .any(|c| c.iter().any(|a| a.contains("dest_port=46000 46001"))),
                "wdtt raw port must be opened alongside listen_port: {cmds:?}"
            );

            // Reverse-proxy / loopback / disabled open_firewall_port servers must not open WAN ports.
            let mut rp_store = RouterStoreData::default();
            rp_store.servers.push(crate::store::InboundServer {
                id: "rp_loopback".to_string(),
                enabled: true,
                protocol: "vless".to_string(),
                listen: "127.0.0.1".to_string(),
                listen_port: 9443,
                public_port: 443,
                open_firewall_port: true,
                behind_reverse_proxy: true,
                ..Default::default()
            });
            rp_store.servers.push(crate::store::InboundServer {
                id: "fw_disabled".to_string(),
                enabled: true,
                protocol: "trojan".to_string(),
                listen: "0.0.0.0".to_string(),
                listen_port: 8443,
                open_firewall_port: false,
                ..Default::default()
            });
            rp_store.servers.push(crate::store::InboundServer {
                id: "direct_wan".to_string(),
                enabled: true,
                protocol: "vless".to_string(),
                listen: "0.0.0.0".to_string(),
                listen_port: 10443,
                open_firewall_port: true,
                ..Default::default()
            });
            let rp_cmds = build_firewall_sync_commands(&rp_store, "");
            assert!(
                !rp_cmds.iter().any(|c| c
                    .iter()
                    .any(|a| a.contains("rp_loopback") || a.contains("9443"))),
                "loopback reverse proxy must never open WAN firewall port: {rp_cmds:?}"
            );
            assert!(
                !rp_cmds.iter().any(|c| c
                    .iter()
                    .any(|a| a.contains("fw_disabled") || a.contains("8443"))),
                "open_firewall_port=false must never open WAN firewall port: {rp_cmds:?}"
            );

            // LAN-only json_inbound must never open a WAN port even if open_firewall_port=true;
            // explicit 0.0.0.0 json_inbound only opens the JSON listen_port when open_firewall_port=true.
            let mut json_store = RouterStoreData::default();
            json_store.servers.push(crate::store::InboundServer {
                id: "json_lan_only".to_string(),
                enabled: true,
                protocol: "json_inbound".to_string(),
                listen: "0.0.0.0".to_string(),
                listen_port: 443,
                open_firewall_port: true,
                inbound_json:
                    r#"{"type":"http","tag":"lan-http","listen":"192.168.10.1","listen_port":8443}"#
                        .to_string(),
                ..Default::default()
            });
            json_store.servers.push(crate::store::InboundServer {
                id: "json_wan_closed".to_string(),
                enabled: true,
                protocol: "json_inbound".to_string(),
                listen: "0.0.0.0".to_string(),
                listen_port: 443,
                open_firewall_port: false,
                inbound_json:
                    r#"{"type":"vless","tag":"wan-closed","listen":"0.0.0.0","listen_port":14443}"#
                        .to_string(),
                ..Default::default()
            });
            json_store.servers.push(crate::store::InboundServer {
                id: "json_wan_open".to_string(),
                enabled: true,
                protocol: "json_inbound".to_string(),
                listen: "0.0.0.0".to_string(),
                listen_port: 443,
                open_firewall_port: true,
                inbound_json: r#"{"type":"hysteria2","tag":"wan-open","listen":"0.0.0.0","listen_port":15443}"#.to_string(),
                ..Default::default()
            });
            let json_cmds = build_firewall_sync_commands(&json_store, "");
            assert!(
                !json_cmds.iter().any(|c| c
                    .iter()
                    .any(|a| a.contains("json_lan_only") || a.contains("8443"))),
                "LAN-only json_inbound must never open WAN firewall port: {json_cmds:?}"
            );
            assert!(
                !json_cmds.iter().any(|c| c
                    .iter()
                    .any(|a| a.contains("json_wan_closed") || a.contains("14443"))),
                "json_inbound with open_firewall_port=false must not open WAN port: {json_cmds:?}"
            );
            assert!(
                json_cmds
                    .iter()
                    .any(|c| c.iter().any(|a| a.contains("dest_port=15443"))),
                "json_inbound with 0.0.0.0 and open_firewall_port=true must open JSON listen_port: {json_cmds:?}"
            );
            assert!(
                json_cmds
                    .iter()
                    .any(|c| c.iter().any(|a| a.contains("proto=udp"))),
                "json_inbound with type=hysteria2 must infer udp protocol: {json_cmds:?}"
            );
            assert!(
                rp_cmds
                    .iter()
                    .any(|c| c.iter().any(|a| a.contains("dest_port=10443"))),
                "direct server with open_firewall_port=true must still open WAN port: {rp_cmds:?}"
            );
        }
    }

    #[test]
    fn fw4_guard_checks_every_rule_for_active_configuration() {
        let mut store = RouterStoreData::default();
        let flow = "meta l4proto { tcp, udp } flow add @ft # handle 90";
        store.settings.fakeip_inet6_range = "FC00:0:0:0:0:0:0:1/18".to_owned();
        for mode in ["tun", "tproxy"] {
            store.settings.proxy_mode = mode.to_owned();
            for fakeip in [false, true] {
                store.settings.fakeip_enabled = fakeip;
                for ipv6 in [false, true] {
                    let rules = compile_fw4_flow_offload_guard_rules(&store, ipv6);
                    let valid = |lines: &[String], before: usize| {
                        let text = lines[..before]
                            .iter()
                            .map(|rule| {
                                rule.replace("!= 0 ", "!= 0x00000000 ")
                                    .replace("FC00:0:0:0:0:0:0:1/18", "fc00::/18")
                            })
                            .chain([flow.to_owned(), "jump forward_lan # handle 91".to_owned()])
                            .chain(lines[before..].iter().cloned())
                            .collect::<Vec<_>>()
                            .join("\n");
                        fw4_forward_guard_ordered_before_offload(&text, &store, ipv6)
                    };

                    assert!(valid(&rules, rules.len()));
                    for index in 0..rules.len() {
                        let mut missing = rules.clone();
                        missing.remove(index);
                        assert!(!valid(&missing, missing.len()));
                    }
                    let mut duplicate = rules.clone();
                    duplicate[0] = rules[1].clone();
                    assert!(!valid(&duplicate, duplicate.len()));
                    let mut changed = rules.clone();
                    changed[0] = changed[0].replace(" accept ", " drop ");
                    assert!(!valid(&changed, changed.len()));
                    assert!(!valid(&rules, rules.len() - 1));
                }
            }
        }
    }

    #[test]
    fn test_source_aware_dns_redirect_for_bypass_routed_dns_client() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.dns_intercept_all = false;
        store.settings.dns_intercept_all_mode = "off".to_string();
        store.sections = vec![crate::store::RoutingSection {
            id: "bypass_lan".to_string(),
            enabled: true,
            label: "Bypass LAN DoH".to_string(),
            action: "bypass".to_string(),
            connection_type: "bypass".to_string(),
            source_ip_cidr: vec!["192.168.1.50".to_string()],
            routed_dns_enabled: true,
            routed_dns_type: "doh".to_string(),
            routed_dns_servers: vec!["https://dns.google/dns-query".to_string()],
            ..Default::default()
        }];

        let tproxy_nft = compile_nftables_ruleset_with_wan6(&store, false, &[]);
        assert!(tproxy_nft.contains("chain dns_redirect"));
        assert!(
            tproxy_nft.contains(
                "ip saddr { 192.168.1.50/32 } tcp dport 53 redirect to :1603 comment \"tachyon-source-dns-intercept\""
            ),
            "missing TCP 1603 redirect: {tproxy_nft}"
        );
        assert!(
            tproxy_nft.contains(
                "ip saddr { 192.168.1.50/32 } udp dport 53 redirect to :1603 comment \"tachyon-source-dns-intercept\""
            ),
            "missing UDP 1603 redirect: {tproxy_nft}"
        );
        assert!(
            !tproxy_nft.contains("comment \"tachyon-dns-intercept\""),
            "global intercept must remain off when dns_intercept_all=false"
        );

        store.settings.proxy_mode = "tun".to_string();
        let tun_nft = compile_tun_guard_ruleset_with_wan6(&store, false, &[])
            .expect("tun guard ruleset with source-aware dns");
        assert!(tun_nft.contains("chain dns_redirect"));
        assert!(tun_nft.contains("redirect to :1603 comment \"tachyon-source-dns-intercept\""));

        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.dns_intercept_all = true;
        store.settings.dns_intercept_all_mode = "on".to_string();
        let both_nft = compile_nftables_ruleset_with_wan6(&store, false, &[]);
        let pos_src = both_nft
            .find("redirect to :1603 comment \"tachyon-source-dns-intercept\"")
            .expect("source redirect");
        let pos_global = both_nft
            .find("tcp dport 53 redirect to :53 comment \"tachyon-dns-intercept\"")
            .expect("global redirect");
        assert!(pos_src < pos_global);
    }

    #[test]
    fn test_parse_dhcp_split_dns_context() {
        let dhcp_raw = "\
# DHCP configuration
config dnsmasq
\toption domain 'lan'
\toption local '/lan/'
\tlist address '/example.org/192.168.1.100'
\tlist address '/multi.local/10.0.0.10/10.0.0.11'
\toption cachesize '150'

config domain
\toption name 'nas.lan'
\toption ip '192.168.1.200'

config domain
\toption name 'router.home'
\toption ip '192.168.1.1'

config host
\toption name 'test-pc'
\toption ip '192.168.1.55'
";
        let ctx = parse_dhcp_split_dns_context(dhcp_raw);
        assert!(ctx.local_domain_suffixes.contains(&"lan".to_string()));
        assert!(
            ctx.local_domain_suffixes
                .contains(&"example.org".to_string())
        );
        assert!(
            ctx.local_domain_suffixes
                .contains(&"multi.local".to_string())
        );
        assert!(ctx.local_domain_suffixes.contains(&"nas.lan".to_string()));
        assert!(
            ctx.local_domain_suffixes
                .contains(&"router.home".to_string())
        );

        assert!(
            ctx.address_records
                .contains(&("example.org".to_string(), "192.168.1.100".to_string()))
        );
        assert!(
            ctx.address_records
                .contains(&("multi.local".to_string(), "10.0.0.10".to_string()))
        );
        assert!(
            ctx.address_records
                .contains(&("multi.local".to_string(), "10.0.0.11".to_string()))
        );
        assert!(
            ctx.address_records
                .contains(&("nas.lan".to_string(), "192.168.1.200".to_string()))
        );
        assert!(
            ctx.address_records
                .contains(&("router.home".to_string(), "192.168.1.1".to_string()))
        );
    }

    #[test]
    fn test_build_dnsmasq_dropin_config() {
        let mut store = RouterStoreData::default();
        store.settings.hosts_enabled = true;
        store.settings.static_hosts = vec![
            "192.168.1.50 nas.example.com".to_string(),
            "||home.local^$dnsrewrite=192.168.1.60".to_string(),
        ];
        let conf = build_dnsmasq_dropin_config(&store);
        assert!(conf.contains("no-resolv"));
        assert!(conf.contains("server=127.0.0.42#53"));
        assert!(conf.contains("address=/nas.example.com/192.168.1.50"));
        assert!(conf.contains("address=/home.local/192.168.1.60"));

        store.settings.hosts_enabled = false;
        let conf_off = build_dnsmasq_dropin_config(&store);
        assert!(!conf_off.contains("nas.example.com"));
        assert!(!conf_off.contains("home.local"));
    }

    #[test]
    fn test_selective_tproxy_hotpath_and_guest_download_postrouting() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.routing_strategy = "split".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.fakeip_inet4_range = "10.99.0.0/16".to_string();
        store.settings.selective_tproxy = true;
        store.sections.clear();
        store.sections.push(crate::store::RoutingSection {
            id: "Proxy".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            user_subnets: vec!["203.0.113.0/24".to_string()],
            fully_routed_ips: vec!["192.168.1.77".to_string()],
            ..Default::default()
        });
        #[cfg(feature = "parental")]
        {
            store.guest_mode.enabled = true;
            store.guest_mode.guest_devices = vec!["192.168.4.10".to_string()];
            store.guest_mode.bandwidth_limit_mbps = 8;
        }

        assert!(selective_tproxy_active(&store));
        let nft = compile_nftables_ruleset(&store);
        let pre_start = nft.find("chain prerouting {").expect("prerouting");
        let out_start = nft.find("chain mangle_output {").expect("mangle_output");
        let pre = &nft[pre_start..out_start];

        let idx_lan_fast = pre
            .find("tachyon-lan-bypass")
            .expect("LAN fastpath return before FIB");
        let idx_fib = pre
            .find("fib daddr type local return")
            .expect("fib daddr type local return");
        assert!(
            idx_lan_fast < idx_fib,
            "LAN fastpath must precede fib daddr type local"
        );
        assert!(pre.contains(
            "ip daddr 10.99.0.0/16 meta l4proto { tcp, udp } tproxy ip to 127.0.0.1:1602"
        ));
        assert!(pre.contains(
            "ip daddr { 203.0.113.0/24 } meta l4proto { tcp, udp } tproxy ip to 127.0.0.1:1602"
        ));
        assert!(pre.contains(
            "ip saddr { 192.168.1.77 } meta l4proto { tcp, udp } tproxy ip to 127.0.0.1:1602"
        ));
        assert!(
            !pre.contains("\n        meta l4proto { tcp, udp } tproxy ip to 127.0.0.1:1602"),
            "selective_tproxy must not emit catch-all tproxy rule"
        );

        #[cfg(feature = "parental")]
        {
            let guest_dl_start = nft
                .find("chain guest_download {")
                .expect("guest_download chain");
            let guest_dl = &nft[guest_dl_start..];
            assert!(
                guest_dl.contains("type filter hook postrouting priority filter; policy accept;")
            );
            assert!(
                guest_dl
                    .contains("ip daddr { 192.168.4.10 } limit rate over 1000 kbytes/second drop")
            );
        }
    }

    #[test]
    fn test_dnsmasq_preserves_domain_forward_rules_on_sync_and_restore() {
        let settings = GlobalSettings {
            fakeip_enabled: true,
            ..GlobalSettings::default()
        };

        // 1. Only conditional domain-forward rules -> do not mutate `server` at all.
        let domain_only = parse_uci_dnsmasq_snapshot(
            "\
dhcp.cfg01411c=dnsmasq
dhcp.cfg01411c.rebind_protection='0'
dhcp.cfg01411c.cachesize='0'
dhcp.cfg01411c.server='/corp.local/10.0.0.1' '/lan/'
",
        );
        let plan_only = compute_dnsmasq_sync_plan_with_settings(&domain_only, &settings);
        assert!(!plan_only.changed);
        assert!(plan_only.del_opts.is_empty());
        assert!(plan_only.add_list_opts.is_empty());

        // 2. Mixed plain upstreams + domain-forward rules -> back up ONLY plain upstreams, keep domain rules.
        let mixed = parse_uci_dnsmasq_snapshot(
            "\
dhcp.cfg01411c=dnsmasq
dhcp.cfg01411c.rebind_protection='0'
dhcp.cfg01411c.cachesize='0'
dhcp.cfg01411c.server='/corp.local/10.0.0.1' '1.1.1.1' '8.8.8.8'
",
        );
        let plan_mixed = compute_dnsmasq_sync_plan_with_settings(&mixed, &settings);
        assert!(plan_mixed.changed);
        assert!(
            plan_mixed
                .set_opts
                .contains(&("tachyon_prev_server", "1.1.1.1 8.8.8.8".to_string()))
        );
        assert!(!plan_mixed.del_opts.contains(&"server"));
        assert_eq!(
            plan_mixed.add_list_opts,
            vec![("server", vec!["/corp.local/10.0.0.1".to_string()])]
        );

        // 3. Restore merges preserved domain-forward rules with backed-up plain upstreams.
        let synced_mixed = parse_uci_dnsmasq_snapshot(
            "\
dhcp.cfg01411c=dnsmasq
dhcp.cfg01411c.rebind_protection='0'
dhcp.cfg01411c.cachesize='0'
dhcp.cfg01411c.server='/corp.local/10.0.0.1'
dhcp.cfg01411c.tachyon_prev_server='1.1.1.1 8.8.8.8'
",
        );
        let restore_mixed = compute_dnsmasq_restore_plan(&synced_mixed);
        assert_eq!(
            restore_mixed.add_list_opts,
            vec![(
                "server",
                vec![
                    "/corp.local/10.0.0.1".to_string(),
                    "1.1.1.1".to_string(),
                    "8.8.8.8".to_string(),
                ]
            )]
        );
        assert!(restore_mixed.del_opts.contains(&"tachyon_prev_server"));
    }

    #[test]
    fn test_selective_tproxy_mac_targets_ipv4_and_ipv6() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.routing_strategy = "split".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.selective_tproxy = true;
        store.settings.ipv6_mode = "tunnel_over_v4".to_string();
        store.sections = vec![crate::store::RoutingSection {
            id: "Proxy".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            fully_routed_ips: vec!["AA:BB:CC:11:22:33".to_string()],
            ..Default::default()
        }];

        let nft_v6 = compile_nftables_ruleset_full(&store, false, &[], &[], &[]);
        assert!(nft_v6.contains(
            "meta nfproto ipv4 ether saddr aa:bb:cc:11:22:33 meta l4proto { tcp, udp } tproxy ip to 127.0.0.1:1602"
        ));
        assert!(nft_v6.contains(
            "meta nfproto ipv6 ether saddr aa:bb:cc:11:22:33 meta l4proto { tcp, udp } tproxy ip6 to [::1]:1602"
        ));

        store.settings.ipv6_mode = "off".to_string();
        let nft_v4 = compile_nftables_ruleset_full(&store, false, &[], &[], &[]);
        assert!(nft_v4.contains(
            "meta nfproto ipv4 ether saddr aa:bb:cc:11:22:33 meta l4proto { tcp, udp } tproxy ip to 127.0.0.1:1602"
        ));
        assert!(!nft_v4.contains("tproxy ip6 to [::1]:1602"));
    }

    #[test]
    fn test_torrserver_cgroupv2_cmdline_and_fakeip_exemption() {
        assert!(is_torrserver_cmdline_bytes(
            b"/opt/torrserver/torrserver\0-p\08090\0-d\0/mnt/data\0"
        ));
        assert!(is_torrserver_cmdline_bytes(
            b"TorrServer-linux-arm64\0--port\08090\0"
        ));
        assert!(!is_torrserver_cmdline_bytes(
            b"/bin/sh\0-c\0pgrep -f torrserver\0"
        ));
        assert!(!is_torrserver_cmdline_bytes(b""));

        assert_eq!(
            parse_cgroupv2_level_and_path("0::/services/torrserver/sub\n"),
            Some((2, "services/torrserver".to_string()))
        );
        assert_eq!(
            parse_cgroupv2_level_and_path("1:name=systemd:/\n0::/torrserver.service\n"),
            Some((1, "torrserver.service".to_string()))
        );
        assert_eq!(parse_cgroupv2_level_and_path("0::/\n"), None);
        assert_eq!(parse_cgroupv2_level_and_path("0::/services\n"), None);
        assert_eq!(parse_cgroupv2_level_and_path("0::/system.slice\n"), None);
        assert_eq!(parse_cgroupv2_level_and_path("0::/user.slice\n"), None);
        assert_eq!(parse_cgroupv2_level_and_path("0::/init.scope\n"), None);

        // Dedicated cgroup verification: reject shared cgroups with non-TorrServer PIDs.
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let cg_tmp = std::env::temp_dir().join(format!("tachyon_ts_cg_{uniq}"));
        let cg_root = cg_tmp.join("cgroup");
        let proc_root = cg_tmp.join("proc");
        let ts_cg = cg_root.join("services/torrserver");
        std::fs::create_dir_all(&ts_cg).expect("mkdir cg");
        std::fs::create_dir_all(proc_root.join("101")).expect("mkdir p101");
        std::fs::create_dir_all(proc_root.join("102")).expect("mkdir p102");
        std::fs::write(
            proc_root.join("101/cmdline"),
            b"/usr/bin/torrserver\0-p\08090\0",
        )
        .expect("write 101");
        std::fs::write(proc_root.join("102/cmdline"), b"/usr/sbin/dropbear\0-F\0")
            .expect("write 102");
        std::fs::write(ts_cg.join("cgroup.procs"), "101\n").expect("write procs");
        assert!(is_dedicated_cgroup_dir(
            &cg_root,
            &proc_root,
            "services/torrserver"
        ));
        std::fs::write(ts_cg.join("cgroup.procs"), "101\n102\n").expect("write mixed procs");
        assert!(!is_dedicated_cgroup_dir(
            &cg_root,
            &proc_root,
            "services/torrserver"
        ));
        let _ = std::fs::remove_dir_all(&cg_tmp);

        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.ipv6_mode = "tunnel_over_v4".to_string();
        store.settings.torrserver_direct_enabled = true;
        let opts = NftCompileOpts {
            torrserver_cgroup: Some((2, "services/torrserver".to_string())),
        };
        let nft = compile_nftables_ruleset_full_with_opts(&store, false, &[], &[], &[], &opts);
        assert!(nft.contains(
            "ip daddr != 198.18.0.0/15 socket cgroupv2 level 2 \"services/torrserver\" meta mark set 0x40000000 counter return comment \"tachyon-torrserver-direct\""
        ));
        assert!(nft.contains(
            "ip6 daddr != 2001:2::/48 socket cgroupv2 level 2 \"services/torrserver\" meta mark set 0x40000000 counter return comment \"tachyon-torrserver-direct-v6\""
        ));

        let stripped = strip_nft_lines_containing(&nft, "socket cgroupv2");
        assert!(!stripped.contains("socket cgroupv2"));
        assert!(stripped.contains("chain mangle_output"));

        store.settings.fakeip_enabled = false;
        let nft_no_fakeip =
            compile_nftables_ruleset_full_with_opts(&store, false, &[], &[], &[], &opts);
        assert!(nft_no_fakeip.contains(
            "        socket cgroupv2 level 2 \"services/torrserver\" meta mark set 0x40000000 counter return comment \"tachyon-torrserver-direct\""
        ));
    }

    #[tokio::test]
    async fn test_tun_guard_route_table_guard_and_wait_local_dns_ready_udp_tcp() {
        assert!(!should_flush_route_tables_in_tun_guard("tproxy"));
        assert!(!should_flush_route_tables_in_tun_guard("socks"));
        assert!(should_flush_route_tables_in_tun_guard("tun"));

        // 1. UDP-only listener should succeed immediately.
        let udp_srv = tokio::net::UdpSocket::bind("127.0.0.1:0")
            .await
            .expect("bind udp");
        let udp_addr = udp_srv.local_addr().expect("udp addr").to_string();
        let udp_task = tokio::spawn(async move {
            let mut buf = [0u8; 64];
            if let Ok((n, peer)) = udp_srv.recv_from(&mut buf).await {
                let _ = udp_srv.send_to(&buf[..n.max(12)], peer).await;
            }
        });
        assert!(wait_local_dns_ready_at(&udp_addr, Duration::from_secs(2)).await);
        let _ = udp_task.await;

        // 2. TCP-only listener should also succeed immediately after UDP ECONNREFUSED.
        let tcp_srv = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind tcp");
        let tcp_addr = tcp_srv.local_addr().expect("tcp addr").to_string();
        let tcp_task = tokio::spawn(async move {
            let _ = tcp_srv.accept().await;
        });
        assert!(wait_local_dns_ready_at(&tcp_addr, Duration::from_secs(2)).await);
        let _ = tcp_task.await;

        // 3. Closed port respects 1200ms cap even if caller passes 5s.
        let closed_sock = tokio::net::UdpSocket::bind("127.0.0.1:0")
            .await
            .expect("bind temp");
        let closed_addr = closed_sock.local_addr().expect("addr").to_string();
        drop(closed_sock);
        let started = std::time::Instant::now();
        assert!(!wait_local_dns_ready_at(&closed_addr, Duration::from_secs(5)).await);
        assert!(started.elapsed() < Duration::from_millis(2500));
    }

    #[test]
    fn test_selective_tproxy_community_lists_telegram_discord_and_trs_cidrs() {
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tachyon_sel_trs_{uniq}"));
        std::fs::create_dir_all(&dir).expect("mkdir");

        // Build minimal synthetic TSRS v2 file with 1 IPv4 interval (198.51.100.0/24).
        let mut trs = vec![0u8; 104];
        trs[0..4].copy_from_slice(b"TSRS");
        trs[4..8].copy_from_slice(&2u32.to_le_bytes());
        trs[52..56].copy_from_slice(&96u32.to_le_bytes()); // v4_intervals_offset
        trs[56..60].copy_from_slice(&1u32.to_le_bytes()); // v4_count
        let s_v4 = u32::from(std::net::Ipv4Addr::new(198, 51, 100, 0));
        let e_v4 = u32::from(std::net::Ipv4Addr::new(198, 51, 100, 255));
        trs[96..100].copy_from_slice(&s_v4.to_le_bytes());
        trs[100..104].copy_from_slice(&e_v4.to_le_bytes());
        std::fs::write(dir.join("refilter.trs"), &trs).expect("write trs");

        let (v4s, _) = extract_trs_cidrs(&trs, false, 16);
        assert_eq!(v4s, vec!["198.51.100.0/24".to_string()]);

        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.routing_strategy = "split".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.selective_tproxy = true;
        store.settings.rulesets_dir = dir.to_string_lossy().into_owned();
        store.sections = vec![crate::store::RoutingSection {
            id: "Messengers".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            community_lists: vec![
                "telegram".to_string(),
                "discord".to_string(),
                "refilter".to_string(),
            ],
            community_subnets: true,
            ..Default::default()
        }];

        let nft = compile_nftables_ruleset(&store);
        assert!(nft.contains("set selective_dst_v4"));
        assert!(nft.contains("149.154.160.0/20"));
        assert!(nft.contains("162.159.128.0/20"));
        assert!(nft.contains("198.51.100.0/24"));
        assert!(nft.contains("ip daddr @selective_dst_v4 meta l4proto { tcp, udp } tproxy"));
        let voice_v4_lit = crate::config_gen::DEFAULT_DISCORD_VOICE_SUBNETS_V4.join(", ");
        assert!(nft.contains(&format!(
            "ip daddr {{ {voice_v4_lit} }} udp dport {{ 5000-5020, 3478, 19294-19344, 50000-65535 }} tproxy"
        )));
        assert!(!nft.contains(&format!("ip daddr {{ {voice_v4_lit} }} tcp dport")));
        assert!(!nft.contains(&format!("ip daddr {{ {voice_v4_lit} }} udp dport {{ 443")));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_selective_tproxy_telegram_respects_community_subnets() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.routing_strategy = "split".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.selective_tproxy = true;
        store.sections = vec![crate::store::RoutingSection {
            id: "Telegram".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            community_lists: vec!["telegram".to_string()],
            community_subnets: false,
            ..Default::default()
        }];

        let dc_cidrs = [
            "91.108.4.0/22",
            "91.108.8.0/21",
            "91.108.16.0/21",
            "91.108.56.0/22",
            "149.154.160.0/20",
            "185.76.151.0/24",
        ];

        let nft_off = compile_nftables_ruleset(&store);
        for cidr in dc_cidrs {
            assert!(
                !nft_off.contains(cidr),
                "{cidr} must NOT be emitted when community_subnets is false"
            );
        }

        store.sections[0].community_subnets = true;
        let nft_on = compile_nftables_ruleset(&store);
        assert!(nft_on.contains("set selective_dst_v4"));
        for cidr in dc_cidrs {
            assert!(nft_on.contains(cidr), "missing {cidr} in selective_dst_v4");
        }

        store.sections[0].community_lists.clear();
        store.sections[0].community_subnets = false;
        store.sections[0].rule_set_with_subnets = vec!["telegram".to_string()];
        let nft_rset_sub = compile_nftables_ruleset(&store);
        for cidr in dc_cidrs {
            assert!(
                nft_rset_sub.contains(cidr),
                "missing {cidr} when telegram is in rule_set_with_subnets"
            );
        }
    }

    #[test]
    fn test_selective_tproxy_ports_only_and_client_scoped_udp_rules() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.routing_strategy = "split".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.selective_tproxy = true;
        store.conditions = vec![
            crate::store::TrafficCondition {
                id: "cond_game".to_string(),
                enabled: true,
                client_ips: vec!["192.168.1.5".to_string()],
                l4_proto: "udp".to_string(),
                ports: vec!["3074".to_string(), "27015:27030".to_string()],
                ..Default::default()
            },
            crate::store::TrafficCondition {
                id: "cond_voice".to_string(),
                enabled: true,
                l4_proto: "udp".to_string(),
                ports: vec!["19294-19344".to_string(), "50000-50100".to_string()],
                ..Default::default()
            },
        ];
        store.sections = vec![
            crate::store::RoutingSection {
                id: "Gaming".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                condition_refs: vec!["cond_game".to_string()],
                ..Default::default()
            },
            crate::store::RoutingSection {
                id: "Voice".to_string(),
                enabled: true,
                action: "desync".to_string(),
                connection_type: "desync".to_string(),
                condition_refs: vec!["cond_voice".to_string()],
                ..Default::default()
            },
        ];

        let nft = compile_nftables_ruleset(&store);
        let pre_start = nft.find("chain prerouting {").expect("prerouting");
        let out_start = nft.find("chain mangle_output {").expect("mangle_output");
        let pre = &nft[pre_start..out_start];

        assert!(
            !pre.contains("ip saddr { 192.168.1.5 } meta l4proto { tcp, udp }"),
            "client IP in a port/proto-scoped condition must not intercept all TCP/UDP client traffic"
        );
        assert!(pre.contains(
            "ip saddr { 192.168.1.5 } udp dport { 3074, 27015-27030 } tproxy ip to 127.0.0.1:1602"
        ));
        assert!(pre.contains("udp dport { 19294-19344, 50000-50100 } tproxy ip to 127.0.0.1:1602"));
    }

    #[test]
    fn test_nft_set_delta_requires_full_apply_for_cgroup_rules() {
        let ordinary = "chain output { meta mark set 0x40000000 }";
        let cgroup = "chain output { socket cgroupv2 level 2 \"services/torrserver\" counter }";

        assert!(nft_set_delta_eligible(Some(ordinary), ordinary));
        assert!(!nft_set_delta_eligible(None, ordinary));
        assert!(!nft_set_delta_eligible(Some(ordinary), cgroup));
        // Identical path text does not prove that the kernel cgroup ID is
        // unchanged. Also retry a prior apply that fell back without cgroup.
        assert!(!nft_set_delta_eligible(Some(cgroup), cgroup));
        assert!(!nft_set_delta_eligible(Some(cgroup), ordinary));
    }

    #[test]
    fn test_ipv4_set_delta_and_skeleton_helpers() {
        let cur = vec![
            "1.1.1.0/24".to_string(),
            "8.8.8.8".to_string(),
            "10.0.0.0/8".to_string(),
        ];
        let des = vec![
            "1.1.1.0/24".to_string(),
            "9.9.9.9".to_string(),
            "10.0.0.0/8".to_string(),
        ];
        let (to_del, to_add) = compute_ipv4_set_delta(&cur, &des);
        assert_eq!(to_del, vec!["8.8.8.8".to_string()]);
        assert_eq!(to_add, vec!["9.9.9.9".to_string()]);

        let (no_del, no_add) = compute_ipv4_set_delta(&cur, &cur);
        assert!(
            compile_nft_set_delta_script("TachyonTable", "selective_dst_v4", &no_del, &no_add, 512)
                .is_none()
        );

        let script =
            compile_nft_set_delta_script("TachyonTable", "selective_dst_v4", &to_del, &to_add, 1)
                .expect("delta script");
        assert!(script.contains("delete element inet TachyonTable selective_dst_v4 { 8.8.8.8 }"));
        assert!(script.contains("add element inet TachyonTable selective_dst_v4 { 9.9.9.9 }"));

        let listing = r#"
table inet TachyonTable {
    set selective_dst_v4 {
        type ipv4_addr
        flags interval
        auto-merge
        elements = { 1.1.1.0/24, 8.8.8.8,
                     10.0.0.0/8 }
    }
}
"#;
        assert_eq!(
            extract_nft_set_elements_from_listing(listing),
            vec!["1.1.1.0/24", "8.8.8.8", "10.0.0.0/8"]
        );

        let rs_a = "table inet TachyonTable {\n    set selective_dst_v4 {\n        type ipv4_addr\n        elements = {\n            1.1.1.0/24, 8.8.8.8\n        }\n    }\n    chain prerouting {}\n}\n";
        let rs_b = "table inet TachyonTable {\n    set selective_dst_v4 {\n        type ipv4_addr\n        elements = {\n            1.1.1.0/24, 9.9.9.9\n        }\n    }\n    chain prerouting {}\n}\n";
        assert_eq!(
            nft_ruleset_skeleton_without_selective_v4(rs_a),
            nft_ruleset_skeleton_without_selective_v4(rs_b)
        );
        assert_eq!(
            extract_selective_v4_elements_from_ruleset(rs_a).unwrap(),
            vec!["1.1.1.0/24", "8.8.8.8"]
        );
    }

    #[test]
    fn test_compiled_nftables_never_places_wildcard_inside_anonymous_set() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.webrtc_leak_protect = true;
        store.settings.webrtc_leak_protect_mode = "always".to_string();
        store.settings.dns_intercept_all = true;
        store.settings.block_doh = true;
        store.settings.fakeip_enabled = true;
        store.settings.enable_ipv6 = true;
        #[cfg(feature = "parental")]
        {
            store.guest_mode.enabled = true;
            store.guest_mode.guest_devices = vec!["192.168.4.10".to_string()];
        }

        let tproxy_nft = compile_nftables_ruleset_full(&store, true, &[], &[], &[]);
        store.settings.proxy_mode = "tun".to_string();
        store.settings.emergency_direct_bypass = false;
        let tun_nft =
            compile_tun_guard_ruleset_full(&store, true, &[], &[], &[]).expect("tun guard ruleset");

        for ruleset in [&tproxy_nft, &tun_nft] {
            assert!(ruleset.contains("tun-fptn*"));
            for line in ruleset.lines() {
                if let (Some(lbrace), Some(rbrace)) = (line.find('{'), line.find('}'))
                    && (line.contains("iifname") || line.contains("oifname"))
                {
                    let inside = &line[lbrace + 1..rbrace];
                    assert!(
                        !inside.contains('*'),
                        "wildcard interface name inside nft anonymous set: {line}"
                    );
                }
            }
        }
    }

    #[test]
    fn test_bypass_fwmark_u32_matches_hex_constant() {
        let parsed = u32::from_str_radix(BYPASS_FWMARK.trim_start_matches("0x"), 16)
            .expect("BYPASS_FWMARK must be valid hex");
        assert_eq!(BYPASS_FWMARK_U32, parsed);
        assert_eq!(BYPASS_FWMARK_U32, 0x4000_0000);
    }

    #[tokio::test]
    async fn test_connect_tcp_bypass_connects_to_loopback_and_tolerates_unprivileged_so_mark() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback listener");
        let addr = listener.local_addr().expect("listener local_addr");

        let accept_task = tokio::spawn(async move { listener.accept().await });
        let client = connect_tcp_bypass(addr)
            .await
            .expect("connect_tcp_bypass should succeed even without CAP_NET_ADMIN");
        assert_eq!(client.peer_addr().expect("peer_addr"), addr);
        let (_srv_stream, _) = accept_task.await.expect("accept task").expect("accept");

        let listener2 = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind second loopback listener");
        let addr2 = listener2.local_addr().expect("listener2 local_addr");
        let accept_task2 = tokio::spawn(async move { listener2.accept().await });
        let client2 = connect_tcp_bypass_host(&addr2.to_string())
            .await
            .expect("connect_tcp_bypass_host should connect to ip:port");
        assert_eq!(client2.peer_addr().expect("peer_addr2"), addr2);
        let _ = accept_task2.await.expect("accept task2").expect("accept2");
    }

    #[test]
    fn test_selective_tproxy_collects_anycast_ip_overrides() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".to_string();
        store.sections.push(crate::store::RoutingSection {
            id: "discord_desync".to_string(),
            enabled: true,
            label: "Discord".to_string(),
            action: "desync".to_string(),
            connection_type: "desync".to_string(),
            anycast_ip_overrides: vec![
                "media.discordapp.net=162.159.135.232".to_string(),
                "162.159.135.233 cdn.discordapp.com".to_string(),
            ],
            ..Default::default()
        });
        let targets = collect_selective_tproxy_targets_with_ipv6(&store, false);
        assert!(
            targets.dst_v4.contains(&"162.159.135.232".to_string()),
            "missing override IPv4 162.159.135.232 in {:?}",
            targets.dst_v4
        );
        assert!(
            targets.dst_v4.contains(&"162.159.135.233".to_string()),
            "missing override IPv4 162.159.135.233 in {:?}",
            targets.dst_v4
        );
    }

    #[cfg(feature = "parental")]
    #[test]
    fn test_bug004_iface_sanitizer_and_blocked_mac_before_guest_guard() {
        assert_eq!(sanitize_iface_name("eth0.100").as_deref(), Some("eth0.100"));
        assert_eq!(sanitize_iface_name("br-lan:1").as_deref(), Some("br-lan:1"));
        assert_eq!(sanitize_iface_name("tun@if2").as_deref(), Some("tun@if2"));
        assert_eq!(sanitize_iface_name("ppp+").as_deref(), Some("ppp+"));
        assert_eq!(sanitize_iface_name("a234567890123456"), None);
        assert_eq!(sanitize_iface_name("."), None);
        assert_eq!(sanitize_iface_name(".."), None);

        let mut store = RouterStoreData::default();
        store.settings.source_network_interfaces = vec![
            "br-lan".to_string(),
            "eth0;drop table".to_string(),
            "br-lan\" }\n chain injected {".to_string(),
            "a234567890123456".to_string(),
            "wg*".to_string(),
        ];
        #[cfg(feature = "parental")]
        {
            store.guest_mode.enabled = true;
            store.guest_mode.mode = "inverted".to_string();
            store.guest_mode.block_router_admin = true;
            store.guest_mode.isolate_lan = true;
            store.guest_mode.trusted_devices = vec!["192.168.1.50".to_string()];
            store.profiles.push(crate::store::ParentalProfile {
                id: "paused".to_string(),
                enabled: true,
                paused_until_unix: i64::MAX,
                device_ips: vec!["AA:BB:CC:DD:EE:11".to_string()],
                ..Default::default()
            });
        }

        let nft = compile_nftables_ruleset(&store);
        assert!(!nft.contains("drop table"));
        assert!(!nft.contains("chain injected"));
        assert!(!nft.contains("a234567890123456"));
        assert!(nft.contains("\"wg*\""));
        #[cfg(feature = "parental")]
        {
            let pre_start = nft.find("chain prerouting").expect("prerouting");
            let pre = &nft[pre_start..];
            let blocked_pos = pre
                .find("ether saddr aa:bb:cc:dd:ee:11 drop")
                .expect("blocked mac drop");
            let guest_pos = pre.find("jump guest_guard").expect("jump guest_guard");
            assert!(
                blocked_pos < guest_pos,
                "blocked MAC drop must execute before guest_guard"
            );
        }
        assert!(magicdns_release_on_teardown(false));
        assert!(!magicdns_release_on_teardown(true));
    }

    #[test]
    fn test_mss_clamp_and_corporate_vpn_gateways_before_disable_quic() {
        let mut store = RouterStoreData::default();
        store.settings.disable_quic_mode = "all".to_string();
        store.settings.corporate_vpn_direct = true;
        store.settings.corporate_vpn_gateways = vec!["198.51.100.10/32".to_string()];

        let tproxy_nft = compile_nftables_ruleset(&store);
        assert!(tproxy_nft.contains("chain mss_clamp {"));
        assert!(tproxy_nft.contains("tcp option maxseg size set rt mtu"));
        let idx_gw = tproxy_nft
            .find("ip daddr 198.51.100.10/32 return")
            .expect("corporate gateway return in prerouting");
        let idx_quic = tproxy_nft
            .find("udp dport 443 reject")
            .expect("disable_quic reject in prerouting");
        assert!(
            idx_gw < idx_quic,
            "corporate gateway return must precede udp dport 443 reject"
        );

        let mut tun_store = RouterStoreData::default();
        tun_store.settings.proxy_mode = "tun".to_string();
        tun_store.settings.corporate_vpn_direct = true;
        tun_store.settings.corporate_vpn_gateways = vec!["203.0.113.5".to_string()];
        let tun_nft = compile_nftables_ruleset(&tun_store);
        assert!(tun_nft.contains("chain mss_clamp {"));
        assert!(tun_nft.contains("tcp option maxseg size set rt mtu"));
        assert!(tun_nft.contains("ip daddr 203.0.113.5/32 return"));
    }

    #[test]
    fn test_prepare_nft_table_reset_preamble_avoids_create_delete_in_same_batch() {
        let store = RouterStoreData::default();
        let raw = compile_nftables_ruleset(&store);
        assert!(raw.starts_with(NFT_CREATE_DELETE_PREAMBLE));

        let fresh = prepare_nft_table_reset_preamble(&raw, false);
        assert!(
            fresh.starts_with("table inet TachyonTable {"),
            "when table does not exist, ruleset must start directly with table definition"
        );
        assert!(
            !fresh.contains("delete table inet TachyonTable"),
            "fresh table creation must not emit delete table"
        );

        let existing = prepare_nft_table_reset_preamble(&raw, true);
        assert!(
            existing.starts_with("delete table inet TachyonTable\ntable inet TachyonTable {"),
            "when table exists, ruleset must atomically replace via single delete + table definition"
        );

        assert_eq!(strip_nft_table_delete_preamble(&raw), fresh);
        assert_eq!(strip_nft_table_delete_preamble(&existing), fresh);
    }

    #[test]
    fn test_required_nft_kernel_modules_orders_dependencies_before_nft_exprs() {
        let mut store = RouterStoreData::default();
        store.settings.fakeip_enabled = true;
        store.settings.ipv6_leak_guard = true;
        let ruleset = compile_nftables_ruleset(&store);
        let modules = required_nft_kernel_modules(&ruleset);

        let idx_v4 = modules
            .iter()
            .position(|m| *m == "nf_tproxy_ipv4")
            .expect("nf_tproxy_ipv4");
        let idx_v6 = modules
            .iter()
            .position(|m| *m == "nf_tproxy_ipv6")
            .expect("nf_tproxy_ipv6");
        let idx_tproxy = modules
            .iter()
            .position(|m| *m == "nft_tproxy")
            .expect("nft_tproxy");
        assert!(idx_v4 < idx_tproxy && idx_v6 < idx_tproxy);
        assert!(modules.contains(&"nft_fib_inet"));
        assert!(modules.contains(&"nft_reject_inet"));
    }

    #[test]
    fn test_game_console_optimizer_emits_kernel_udp_bypass_before_webrtc_and_tproxy() {
        let mut store = RouterStoreData::default();
        store.settings.selective_tproxy = false;
        store.settings.webrtc_leak_protect = true;
        store.settings.game_console_optimizer = true;
        store.settings.game_console_ips = vec![
            "192.168.1.55".to_string(),
            "192.168.2.0/24".to_string(),
            "AA:BB:CC:DD:EE:FF".to_string(),
        ];

        let nft = compile_nftables_ruleset(&store);
        let pre_start = nft.find("chain prerouting {").expect("prerouting");
        let pre = &nft[pre_start..];
        let console_ip_pos = pre
            .find("ip saddr 192.168.1.55 ip daddr != 198.18.0.0/15 meta l4proto udp return comment \"tachyon-game-console-udp\"")
            .expect("console ipv4 udp bypass");
        let console_cidr_pos = pre
            .find("ip saddr 192.168.2.0/24 ip daddr != 198.18.0.0/15 meta l4proto udp return comment \"tachyon-game-console-udp\"")
            .expect("console cidr udp bypass");
        let console_mac_pos = pre
            .find("ether saddr aa:bb:cc:dd:ee:ff ip daddr != 198.18.0.0/15 meta l4proto udp return comment \"tachyon-game-console-udp\"")
            .expect("console mac udp bypass");
        let webrtc_pos = pre.find("jump webrtc_filter").expect("jump webrtc_filter");
        let tproxy_pos = pre
            .find("tproxy ip to 127.0.0.1:1602")
            .expect("tproxy intercept");
        assert!(console_ip_pos < webrtc_pos);
        assert!(console_cidr_pos < webrtc_pos);
        assert!(console_mac_pos < webrtc_pos);
        assert!(webrtc_pos < tproxy_pos);

        let mut tun_store = store.clone();
        tun_store.settings.proxy_mode = "tun".to_string();
        let tun_nft =
            compile_tun_guard_ruleset_with_wan6(&tun_store, true, &[]).expect("tun guard ruleset");
        let wf_start = tun_nft
            .find("chain webrtc_forward {")
            .expect("webrtc_forward");
        let wf = &tun_nft[wf_start..];
        let tun_console_pos = wf
            .find("ip saddr 192.168.1.55 ip daddr != 198.18.0.0/15 meta l4proto udp return comment \"tachyon-game-console-udp\"")
            .expect("tun console udp bypass");
        let tun_webrtc_pos = wf.find("jump webrtc_filter").expect("tun webrtc_filter");
        assert!(tun_console_pos < tun_webrtc_pos);
    }

    #[test]
    fn test_selective_tproxy_default_enabled_and_smart_detect_modes() {
        assert!(GlobalSettings::default().selective_tproxy);
        let mut store = RouterStoreData::default();
        assert!(selective_tproxy_active(&store));

        // smart_detect in default mode keeps selective_tproxy active without intercepting direct TCP/UDP
        store.settings.smart_detect = true;
        store.settings.smart_detect_mode = "default".to_string();
        assert!(selective_tproxy_active(&store));
        let nft_default = compile_nftables_ruleset(&store);
        assert!(!nft_default.contains("tcp dport { 80, 443 } tproxy"));
        assert!(
            !nft_default
                .contains("\n        meta l4proto { tcp, udp } tproxy ip to 127.0.0.1:1602")
        );

        // smart_detect in plus mode keeps selective_tproxy active and scopes direct probe interception
        // strictly to TCP { 80, 443 }, leaving UDP and gaming TCP ports untouched
        store.settings.smart_detect_mode = "plus".to_string();
        assert!(selective_tproxy_active(&store));
        let nft_plus = compile_nftables_ruleset_with_wan6(&store, true, &[]);
        assert!(nft_plus.contains(
            "tcp dport { 80, 443 } tproxy ip to 127.0.0.1:1602 meta mark set 0x20000000 ct mark set ct mark | 0x20000000 counter accept"
        ));
        assert!(
            !nft_plus.contains("\n        meta l4proto { tcp, udp } tproxy ip to 127.0.0.1:1602")
        );

        // smart_detect_exclude_clients and smart_detect_exclude_ips skip only smart_detect plus capture
        // without adding those clients/destinations to global excluded_clients
        store.settings.smart_detect_exclude_clients = vec![
            "10.100.100.185".to_string(),
            "aa:bb:cc:dd:ee:ff".to_string(),
            "2001:db8::10".to_string(),
        ];
        store.settings.smart_detect_exclude_ips =
            vec!["194.221.250.50".to_string(), "2001:ac8:8:1::2".to_string()];
        let nft_plus_excl = compile_nftables_ruleset_with_wan6(&store, true, &[]);
        assert!(nft_plus_excl.contains(
            "ip saddr != { 10.100.100.185 } ether saddr != aa:bb:cc:dd:ee:ff ip daddr != { 194.221.250.50 } tcp dport { 80, 443 } tproxy ip to 127.0.0.1:1602"
        ));
        assert!(nft_plus_excl.contains(
            "ip6 saddr != { 2001:db8::10 } ether saddr != aa:bb:cc:dd:ee:ff ip6 daddr != { 2001:ac8:8:1::2 } tcp dport { 80, 443 } tproxy ip6 to"
        ));
        assert!(!nft_plus_excl.contains("ip saddr { 10.100.100.185 } counter return"));

        let ebpf_plus = build_ebpf_policy_json(&store, false);
        assert_eq!(ebpf_plus["mode"], "selective");
        let rules = ebpf_plus["dscp_rules"].as_array().expect("dscp_rules");
        for p in [80u64, 443u64] {
            assert!(
                rules
                    .iter()
                    .any(|r| r["protocol"] == "tcp" && r["port"] == p && r["action"] == "proxy"),
                "ebpf plus mode must proxy tcp port {p}: {rules:?}"
            );
        }
    }

    #[test]
    fn test_ebpf_selective_plus_dscp_rules_action_and_cidr() {
        let mut store = RouterStoreData::empty_base();
        store.settings.proxy_mode = "ebpf".to_string();
        store.settings.routing_strategy = "split".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.selective_tproxy = true;
        store.settings.smart_detect = true;
        store.settings.smart_detect_mode = "plus".to_string();
        store.settings.ebpf_dscp_rules = vec![
            // Global DSCP-only rule on 80 must gain action="proxy" while preserving dscp.
            crate::store::EbpfDscpRule {
                protocol: "tcp".to_string(),
                port: Some(80),
                port_range: None,
                cidr: None,
                action: None,
                dscp: Some("af21".to_string()),
            },
            // CIDR-scoped rule on 443 must not suppress global proxy rule on 443.
            crate::store::EbpfDscpRule {
                protocol: "tcp".to_string(),
                port: Some(443),
                port_range: None,
                cidr: Some("203.0.113.0/24".to_string()),
                action: Some("direct".to_string()),
                dscp: None,
            },
        ];

        let pol = build_ebpf_policy_json(&store, false);
        let rules = pol["dscp_rules"].as_array().expect("dscp_rules");
        let port80: Vec<_> = rules
            .iter()
            .filter(|r| r["port"] == 80 && r["cidr"].is_null())
            .collect();
        assert_eq!(
            port80.len(),
            1,
            "expected single global tcp/80 rule: {rules:?}"
        );
        assert_eq!(port80[0]["action"], "proxy");
        assert_eq!(port80[0]["dscp"], "af21");
        assert!(
            rules.iter().any(|r| r["protocol"] == "tcp"
                && r["port"] == 443
                && r["cidr"].is_null()
                && r["action"] == "proxy"),
            "cidr-scoped 443 rule must not suppress global proxy rule: {rules:?}"
        );

        // Explicit global action="direct" on 443 must be preserved without overwriting.
        store
            .settings
            .ebpf_dscp_rules
            .push(crate::store::EbpfDscpRule {
                protocol: "tcp".to_string(),
                port: Some(443),
                port_range: None,
                cidr: None,
                action: Some("direct".to_string()),
                dscp: None,
            });
        let pol_direct = build_ebpf_policy_json(&store, false);
        let rules_direct = pol_direct["dscp_rules"].as_array().expect("dscp_rules");
        let global443: Vec<_> = rules_direct
            .iter()
            .filter(|r| r["port"] == 443 && r["cidr"].is_null())
            .collect();
        assert_eq!(
            global443.len(),
            1,
            "must not duplicate explicit global 443 rule: {rules_direct:?}"
        );
        assert_eq!(global443[0]["action"], "direct");
    }

    #[test]
    fn test_selective_tproxy_remote_subnet_lists_issue_704() {
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tachyon_issue704_{uniq}"));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let dir_str = dir.to_string_lossy().into_owned();

        // 1. Exact scenario from #704: remote .srs in rule_set_with_subnets cannot be expanded into
        // static nftables CIDRs -> selective_tproxy must yield to full TProxy instead of leaking direct.
        let mut store_srs = RouterStoreData::empty_base();
        store_srs.settings.proxy_mode = "tproxy".to_string();
        store_srs.settings.routing_strategy = "split".to_string();
        store_srs.settings.fakeip_enabled = true;
        store_srs.settings.selective_tproxy = true;
        store_srs.settings.rulesets_dir = dir_str.clone();
        store_srs.conditions.push(crate::store::TrafficCondition {
            id: "ip_tg_01".to_string(),
            enabled: true,
            condition_type: "atomic".to_string(),
            rule_set_with_subnets: vec![
                "https://github.com/MetaCubeX/meta-rules-dat/raw/refs/heads/sing/geo/geoip/telegram.srs"
                    .to_string(),
            ],
            ..Default::default()
        });
        store_srs.sections.push(crate::store::RoutingSection {
            id: "sec_tg_ip_01".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            condition_refs: vec!["ip_tg_01".to_string()],
            ..Default::default()
        });
        assert!(
            !selective_tproxy_active(&store_srs),
            "remote .srs subnet ruleset must fall back to full TProxy"
        );
        let nft_full = compile_nftables_ruleset(&store_srs);
        assert!(
            nft_full.contains("tproxy ip to 127.0.0.1:1602"),
            "fallback ruleset must intercept via TProxy"
        );
        assert!(!nft_full.contains("set selective_dst_v4"));

        // 2. Uncached remote .lst/.json in remote_subnet_lists -> yields to full TProxy.
        let remote_lst_url = "https://example.test/subnets-704.lst";
        let remote_json_url = "https://example.test/subnets-704.json";
        let mut store_uncached = RouterStoreData::empty_base();
        store_uncached.settings.proxy_mode = "tproxy".to_string();
        store_uncached.settings.fakeip_enabled = true;
        store_uncached.settings.selective_tproxy = true;
        store_uncached.settings.rulesets_dir = dir_str.clone();
        store_uncached
            .conditions
            .push(crate::store::TrafficCondition {
                id: "cond_sub".to_string(),
                enabled: true,
                condition_type: "atomic".to_string(),
                remote_subnet_lists: vec![remote_lst_url.to_string()],
                ..Default::default()
            });
        store_uncached.sections.push(crate::store::RoutingSection {
            id: "sec_sub".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            condition_refs: vec!["cond_sub".to_string()],
            ..Default::default()
        });
        assert!(!selective_tproxy_active(&store_uncached));

        // 3. Cached remote .lst and .json and local .trs -> stay in selective TProxy with CIDRs materialized!
        let cached_lst_path =
            crate::config_gen::remote_plain_ruleset_cache_path(&dir_str, remote_lst_url);
        std::fs::write(&cached_lst_path, "203.0.113.0/24\n198.51.100.42\n").expect("write lst");
        let cached_json_path =
            crate::config_gen::remote_ruleset_cache_path(&dir_str, remote_json_url)
                .expect("json cache path");
        std::fs::write(
            &cached_json_path,
            r#"{"version":3,"rules":[{"ip_cidr":["192.0.2.0/24"]}]}"#,
        )
        .expect("write json");

        let mut trs = vec![0u8; 104];
        trs[0..4].copy_from_slice(b"TSRS");
        trs[4..8].copy_from_slice(&2u32.to_le_bytes());
        trs[52..56].copy_from_slice(&96u32.to_le_bytes());
        trs[56..60].copy_from_slice(&1u32.to_le_bytes());
        let s_v4 = u32::from(std::net::Ipv4Addr::new(100, 64, 0, 0));
        let e_v4 = u32::from(std::net::Ipv4Addr::new(100, 64, 0, 255));
        trs[96..100].copy_from_slice(&s_v4.to_le_bytes());
        trs[100..104].copy_from_slice(&e_v4.to_le_bytes());
        let local_trs = dir.join("local-sub.trs");
        std::fs::write(&local_trs, &trs).expect("write trs");

        store_uncached.conditions[0]
            .remote_subnet_lists
            .push(remote_json_url.to_string());
        store_uncached.conditions[0]
            .rule_set_with_subnets
            .push(local_trs.to_string_lossy().into_owned());
        assert!(
            selective_tproxy_active(&store_uncached),
            "cached .lst/.json and local .trs must keep selective TProxy active"
        );
        let nft_sel = compile_nftables_ruleset(&store_uncached);
        for cidr in [
            "203.0.113.0/24",
            "198.51.100.42",
            "192.0.2.0/24",
            "100.64.0.0/24",
        ] {
            assert!(
                nft_sel.contains(cidr),
                "missing materialized CIDR {cidr} in selective nftables:\n{nft_sel}"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_resolve_kernel_module_probe_plan_skips_missing_and_finds_ko_or_alias() {
        let tmp = std::env::temp_dir().join(format!(
            "tachyon-kmod-probe-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let extra = tmp.join("extra");
        std::fs::create_dir_all(&extra).expect("create temp module dir");
        std::fs::write(
            tmp.join("modules.builtin"),
            "kernel/net/ipv4/tcp_cubic.ko\n",
        )
        .expect("write modules.builtin");
        std::fs::write(tmp.join("modules.alias"), "alias tcp_alias tcp_real\n")
            .expect("write modules.alias");
        let ko_path = extra.join("nft_tproxy.ko");
        std::fs::write(&ko_path, b"").expect("write nft_tproxy.ko");

        let bases = [tmp.clone()];
        assert_eq!(
            resolve_kernel_module_probe_plan("tcp_bbr", &bases),
            KernelModuleProbePlan::Skip
        );
        assert_eq!(
            resolve_kernel_module_probe_plan("tcp_cubic", &bases),
            KernelModuleProbePlan::Skip
        );
        assert_eq!(
            resolve_kernel_module_probe_plan("nft_tproxy", &bases),
            KernelModuleProbePlan::RunModprobe {
                fallback_ko: Some(ko_path.clone()),
            }
        );
        assert_eq!(
            resolve_kernel_module_probe_plan("nft-tproxy", &bases),
            KernelModuleProbePlan::RunModprobe {
                fallback_ko: Some(ko_path),
            }
        );
        assert_eq!(
            resolve_kernel_module_probe_plan("tcp_alias", &bases),
            KernelModuleProbePlan::RunModprobe { fallback_ko: None }
        );
        assert_eq!(
            resolve_kernel_module_probe_plan("tcp_bbr", &[]),
            KernelModuleProbePlan::RunModprobe { fallback_ko: None }
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_expand_ipv4_and_ipv6_range_to_cidrs() {
        let v4 = |s: &str| s.parse::<std::net::Ipv4Addr>().expect("valid ipv4");
        let v6 = |s: &str| s.parse::<std::net::Ipv6Addr>().expect("valid ipv6");

        assert_eq!(
            expand_ipv4_range_to_cidrs(v4("57.141.2.0"), v4("57.141.6.255")),
            vec!["57.141.2.0/23", "57.141.4.0/23", "57.141.6.0/24"]
        );
        assert_eq!(
            expand_ipv4_range_to_cidrs(v4("10.20.30.40"), v4("10.20.30.40")),
            vec!["10.20.30.40/32"]
        );
        assert_eq!(
            expand_ipv4_range_to_cidrs(v4("255.255.255.255"), v4("255.255.255.255")),
            vec!["255.255.255.255/32"]
        );
        assert_eq!(
            expand_ipv4_range_to_cidrs(v4("0.0.0.0"), v4("255.255.255.255")),
            vec!["0.0.0.0/0"]
        );
        assert!(expand_ipv4_range_to_cidrs(v4("57.141.6.255"), v4("57.141.2.0")).is_empty());

        assert_eq!(
            expand_ipv6_range_to_cidrs(v6("2001:db8::"), v6("2001:db8::3")),
            vec!["2001:db8::/126"]
        );
        assert_eq!(
            expand_ipv6_range_to_cidrs(v6("2001:db8::1"), v6("2001:db8::1")),
            vec!["2001:db8::1/128"]
        );
        assert_eq!(
            expand_ipv6_range_to_cidrs(v6("::"), v6("ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff")),
            vec!["::/0"]
        );
        assert!(expand_ipv6_range_to_cidrs(v6("2001:db8::5"), v6("2001:db8::1")).is_empty());

        let cf_token = format_ipv4_interval_or_cidr(
            u32::from(v4("104.16.0.0")),
            u32::from(v4("104.27.255.255")),
        );
        assert_eq!(cf_token, "104.16.0.0-104.27.255.255");
        assert_eq!(
            expand_cidr_or_range_token(&cf_token),
            vec!["104.16.0.0/13", "104.24.0.0/14"]
        );
        let v6_token = format_ipv6_interval_or_cidr(
            u128::from(v6("2001:db8::")),
            u128::from(v6("2001:db8::2")),
        );
        assert_eq!(
            expand_cidr_or_range_token(&v6_token),
            vec!["2001:db8::/127", "2001:db8::2/128"]
        );
        assert_eq!(
            expand_cidr_or_range_token("172.64.0.0/13"),
            vec!["172.64.0.0/13"]
        );
        assert_eq!(expand_cidr_or_range_token("1.1.1.1"), vec!["1.1.1.1"]);
        assert!(expand_cidr_or_range_token("").is_empty());
        assert!(expand_cidr_or_range_token("not-an-ip-range").is_empty());
        assert!(expand_cidr_or_range_token("104.27.255.255-104.16.0.0").is_empty());
    }

    #[test]
    fn test_dnsmasq_restore_clears_orphan_noresolv_without_plain_upstream() {
        // Case 1: noresolv='1' with only a domain-scoped forward rule (no plain upstream)
        // must clear `noresolv` on teardown so dnsmasq does not reply REFUSED.
        let orphan = parse_uci_dnsmasq_snapshot(
            "\
dhcp.cfg01411c=dnsmasq
dhcp.cfg01411c.noresolv='1'
dhcp.cfg01411c.cachesize='10000'
dhcp.cfg01411c.tachyon_cachesize='150'
dhcp.cfg01411c.server='/onion/127.0.0.1#9053'
",
        );
        let plan = compute_dnsmasq_restore_plan(&orphan);
        assert!(plan.changed);
        assert!(
            plan.del_opts.contains(&"noresolv"),
            "expected noresolv to be cleared when no plain upstream remains: {:?}",
            plan
        );

        // Case 2: user had a plain upstream backed up -> keep user's noresolv='1'.
        let with_upstream = parse_uci_dnsmasq_snapshot(
            "\
dhcp.cfg01411c=dnsmasq
dhcp.cfg01411c.noresolv='1'
dhcp.cfg01411c.server='/onion/127.0.0.1#9053'
dhcp.cfg01411c.tachyon_prev_server='1.1.1.1'
",
        );
        let keep_plan = compute_dnsmasq_restore_plan(&with_upstream);
        assert!(
            !keep_plan.del_opts.contains(&"noresolv"),
            "noresolv should stay set when a plain upstream is restored: {:?}",
            keep_plan
        );
    }

    #[tokio::test]
    async fn test_dnsmasq_cascade_probe_detects_refused_and_stale_process() {
        async fn spawn_mock_dns_rcode(rcode: u8) -> (String, tokio::task::JoinHandle<()>) {
            let sock = tokio::net::UdpSocket::bind("127.0.0.1:0")
                .await
                .expect("bind mock dns");
            let addr = sock.local_addr().expect("mock dns addr").to_string();
            let handle = tokio::spawn(async move {
                let mut buf = [0u8; 512];
                if let Ok((n, peer)) = sock.recv_from(&mut buf).await
                    && n >= 12
                {
                    let mut resp = buf[..n].to_vec();
                    resp[2] = 0x81; // QR=1, RD=1
                    resp[3] = 0x80 | (rcode & 0x0f);
                    let _ = sock.send_to(&resp, peer).await;
                }
            });
            (addr, handle)
        }

        let (refused_addr, h1) = spawn_mock_dns_rcode(DNS_RCODE_REFUSED).await;
        let rc_refused = probe_dns_udp_rcode(
            &refused_addr,
            "probe.example.com",
            Duration::from_millis(500),
        )
        .await;
        let _ = h1.await;
        assert_eq!(rc_refused, Some(DNS_RCODE_REFUSED));

        let (ok_addr, h2) = spawn_mock_dns_rcode(0).await;
        let rc_ok =
            probe_dns_udp_rcode(&ok_addr, "probe.example.com", Duration::from_millis(500)).await;
        let _ = h2.await;
        assert_eq!(rc_ok, Some(0));

        assert!(dnsmasq_conf_newer_than_process(Some(2), Some(5)));
        assert!(!dnsmasq_conf_newer_than_process(Some(5), Some(5)));
        assert!(!dnsmasq_conf_newer_than_process(Some(5), Some(6)));

        let refused_status = DnsmasqCascadeStatus {
            dropin_present: true,
            dnsmasq_running: true,
            stale_process: false,
            probe_executed: true,
            probe_rcode: rc_refused,
        };
        assert_eq!(refused_status.evaluate(), (false, Some("dns_refused")));

        let stale_status = DnsmasqCascadeStatus {
            dropin_present: true,
            dnsmasq_running: true,
            stale_process: true,
            probe_executed: true,
            probe_rcode: rc_ok,
        };
        assert_eq!(stale_status.evaluate(), (false, Some("dnsmasq_stale")));

        let healthy_status = DnsmasqCascadeStatus {
            dropin_present: true,
            dnsmasq_running: true,
            stale_process: false,
            probe_executed: true,
            probe_rcode: rc_ok,
        };
        assert_eq!(healthy_status.evaluate(), (true, None));
    }

    #[test]
    fn test_build_firewall_sync_commands_tun_zone_disables_masq() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tun".to_string();
        store.settings.tun_interface = "tun0".to_string();

        let legacy_uci = "\
firewall.tachyon_tun=zone
firewall.tachyon_tun.name='tachyon'
firewall.tachyon_tun.device='tun0'
firewall.tachyon_tun.input='ACCEPT'
firewall.tachyon_tun.output='ACCEPT'
firewall.tachyon_tun.forward='ACCEPT'
firewall.tachyon_tun.masq='1'
firewall.tachyon_lan_tun=forwarding
firewall.tachyon_lan_tun.src='lan'
firewall.tachyon_lan_tun.dest='tachyon'
";
        let cmds = build_firewall_sync_commands(&store, legacy_uci);
        assert!(
            cmds.iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_tun.masq=0"]),
            "legacy masq=1 on tun zone must be cleared: {cmds:?}"
        );
        assert!(
            cmds.iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_tun.device=tun0"])
        );

        let clean_uci = legacy_uci.replace("masq='1'", "masq='0'");
        let cmds_clean = build_firewall_sync_commands(&store, &clean_uci);
        assert!(
            !cmds_clean
                .iter()
                .any(|c| c.iter().any(|arg| arg.contains("tachyon_tun"))),
            "clean tun zone must be idempotent: {cmds_clean:?}"
        );
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_build_firewall_sync_commands_uci_list_quotes_idempotent() {
        let mut store = RouterStoreData::default();
        store.servers.push(crate::store::InboundServer {
            id: "wdtt-main".to_string(),
            enabled: true,
            protocol: "wdtt".to_string(),
            listen_port: 443,
            wdtt_raw_port: 51820,
            open_firewall_port: true,
            ..Default::default()
        });
        store.servers.push(crate::store::InboundServer {
            id: "ss-main".to_string(),
            enabled: true,
            protocol: "shadowsocks".to_string(),
            listen_port: 8388,
            open_firewall_port: true,
            ..Default::default()
        });

        let uci_list_style = "\
firewall.tachyon_srv_wdtt_main=rule
firewall.tachyon_srv_wdtt_main.name='Tachyon server wdtt-main'
firewall.tachyon_srv_wdtt_main.src='wan'
firewall.tachyon_srv_wdtt_main.dest_port='443' '51820'
firewall.tachyon_srv_wdtt_main.proto='udp'
firewall.tachyon_srv_wdtt_main.target='ACCEPT'
firewall.tachyon_srv_wdtt_main.enabled='1'
firewall.tachyon_srv_ss_main=rule
firewall.tachyon_srv_ss_main.name='Tachyon server ss-main'
firewall.tachyon_srv_ss_main.src='wan'
firewall.tachyon_srv_ss_main.dest_port='8388'
firewall.tachyon_srv_ss_main.proto='udp' 'tcp'
firewall.tachyon_srv_ss_main.target='ACCEPT'
firewall.tachyon_srv_ss_main.enabled='1'
";
        let cmds = build_firewall_sync_commands(&store, uci_list_style);
        assert!(
            cmds.is_empty(),
            "quoted UCI lists must match existing firewall rules without triggering reload: {cmds:?}"
        );
    }

    #[test]
    fn test_should_skip_repeated_fw4_sync_cooldown() {
        let mut prev = None;
        assert!(!should_skip_repeated_fw4_sync(&mut prev, "fp1", 1000));
        assert!(should_skip_repeated_fw4_sync(&mut prev, "fp1", 1010));
        assert!(!should_skip_repeated_fw4_sync(&mut prev, "fp2", 1012));
        assert!(should_skip_repeated_fw4_sync(&mut prev, "fp2", 1071));
        assert!(!should_skip_repeated_fw4_sync(&mut prev, "fp2", 1072));
    }

    #[test]
    fn test_sqm_cake_mode_and_device_qos_nft_rules() {
        assert_eq!(resolve_sqm_cake_mode(false, false), "besteffort");
        assert_eq!(resolve_sqm_cake_mode(true, false), "diffserv4");
        assert_eq!(resolve_sqm_cake_mode(false, true), "diffserv4");

        let args = build_cake_qdisc_args("eth0", 25000, "diffserv4");
        assert_eq!(
            args,
            vec![
                "qdisc",
                "replace",
                "dev",
                "eth0",
                "root",
                "cake",
                "bandwidth",
                "25000kbit",
                "diffserv4",
                "nat"
            ]
        );

        let mut store = RouterStoreData::default();
        store.settings.sqm_download_kbps = 50000;
        assert_eq!(effective_sqm_download_kbps(&store.settings), 50000);
        store.settings.qos_inbound_limit_kbps = 35000;
        assert_eq!(effective_sqm_download_kbps(&store.settings), 35000);

        store.device_registry.insert(
            "192.168.1.10".to_string(),
            crate::store::DeviceMeta {
                qos_profile: "boost".to_string(),
                qos_boost_until: 2000,
                ..Default::default()
            },
        );
        store.device_registry.insert(
            "192.168.1.20".to_string(),
            crate::store::DeviceMeta {
                qos_profile: "gaming".to_string(),
                ..Default::default()
            },
        );
        store.device_registry.insert(
            "192.168.1.30".to_string(),
            crate::store::DeviceMeta {
                qos_profile: "bulk".to_string(),
                ..Default::default()
            },
        );
        store.device_registry.insert(
            "192.168.1.40".to_string(),
            crate::store::DeviceMeta {
                qos_profile: "normal".to_string(),
                ..Default::default()
            },
        );
        store.device_registry.insert(
            "fd00::50".to_string(),
            crate::store::DeviceMeta {
                qos_profile: "gaming".to_string(),
                ..Default::default()
            },
        );

        let active_rules = build_device_qos_nft_rules(&store, 1500).expect("active rules expected");
        assert!(active_rules.contains("table inet tachyon_qos"));
        assert!(active_rules.contains("ip saddr 192.168.1.10 ip dscp set ef"));
        assert!(active_rules.contains("ip daddr 192.168.1.10 ip dscp set ef"));
        assert!(active_rules.contains("ip saddr 192.168.1.20 ip dscp set cs4"));
        assert!(active_rules.contains("ip saddr 192.168.1.30 ip dscp set cs1"));
        assert!(active_rules.contains("ip6 saddr fd00::50 ip6 dscp set cs4"));
        assert!(!active_rules.contains("192.168.1.40"));

        let after_expiry =
            build_device_qos_nft_rules(&store, 2000).expect("non-boost rules remain");
        assert!(!after_expiry.contains("192.168.1.10"));
        assert!(after_expiry.contains("192.168.1.20"));

        // Permanent boost (until == 0) never expires, and timed boost restores base_profile DSCP immediately upon expiry.
        let mut perm_boost = crate::store::DeviceMeta {
            qos_profile: "boost".to_string(),
            qos_base_profile: "bulk".to_string(),
            qos_boost_until: 0,
            ..Default::default()
        };
        assert_eq!(device_qos_dscp_for_meta(&perm_boost, 999_999), Some("ef"));
        perm_boost.qos_boost_until = 1800;
        assert_eq!(device_qos_dscp_for_meta(&perm_boost, 1500), Some("ef"));
        assert_eq!(device_qos_dscp_for_meta(&perm_boost, 1800), Some("cs1"));

        let runtime = probe_qos_runtime_status(&store);
        assert_eq!(
            runtime.get("dscp_only").and_then(|v| v.as_bool()),
            Some(true)
        );
        assert_eq!(
            runtime.get("mode").and_then(|v| v.as_str()),
            Some("dscp_only")
        );
    }

    #[test]
    fn test_tun_guard_suppress_prefixlen_detection_and_main_route_cidrs() {
        let modern_rules = "0:\tfrom all lookup local\n9500:\tfrom all iif br-lan lookup main suppress_prefixlength 0\n9501:\tfrom all iif br-lan unreachable\n";
        assert!(rule_output_has_suppress_prefixlen(modern_rules, 9500));

        let legacy_rules = "0:\tfrom all lookup local\n9500:\tfrom all iif br-lan lookup main\n9501:\tfrom all iif br-lan unreachable\n";
        assert!(!rule_output_has_suppress_prefixlen(legacy_rules, 9500));

        let main_v4 = "\
default via 100.64.0.1 dev eth2.2 metric 10
192.168.0.0/24 dev br0 proto kernel scope link src 192.168.0.76
10.8.0.1 dev wg0 scope link
198.18.0.0/15 dev tun0 scope link
127.0.0.0/8 dev lo scope link
unreachable 172.16.0.0/12
";
        assert_eq!(
            parse_main_non_default_cidrs(main_v4, false),
            vec!["192.168.0.0/24".to_string(), "10.8.0.1/32".to_string()]
        );

        let main_v6 = "\
default via fe80::1 dev eth2.2 metric 1024
fd12:3456::/64 dev br0 proto kernel metric 256
fe80::/64 dev br0 proto kernel metric 256
::1 dev lo proto kernel metric 256
";
        assert_eq!(
            parse_main_non_default_cidrs(main_v6, true),
            vec!["fd12:3456::/64".to_string(), "fe80::/64".to_string()]
        );
    }

    #[test]
    fn test_tproxy_rpdb_and_local_route_detection() {
        // Firmware rules at 100/101 alone must FAIL TProxy RPDB detection (#729).
        let ndm_only = "\
0:\tfrom all lookup local
97:\tfrom all iif lo fwmark 0x20000000/0x20000000 lookup main
100:\tfrom all fwmark 0xffffaab lookup 4098
101:\tfrom all fwmark 0xffffaab lookup unspec blackhole
32766:\tfrom all lookup main
";
        assert!(!has_tproxy_rpdb_rules(ndm_only));

        let valid_rules = "\
0:\tfrom all lookup local
97:\tfrom all iif lo fwmark 0x20000000/0x20000000 lookup main
98:\tfrom all fwmark 0x20000000/0x20000000 lookup 100
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
100:\tfrom all fwmark 0xffffaab lookup 4098
";
        assert!(has_tproxy_rpdb_rules(valid_rules));

        let busybox_rules = "\
0:\tfrom all lookup local
97:\tfrom all iif lo fwmark 20000000/20000000 table main
98:\tfrom all fwmark 20000000/20000000 table 100
99:\tfrom all fwmark 10000000/10000000 table 100
";
        assert!(has_tproxy_rpdb_rules(busybox_rules));

        // Legacy 0x04000000 mark must NOT satisfy current TProxy RPDB check (#770).
        let legacy_only = "\
98:\tfrom all fwmark 0x4000000/0x4000000 lookup 100
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
";
        assert!(!has_tproxy_rpdb_rules(legacy_only));

        // Mixed state (new 0x20000000 present alongside leftover legacy 0x4000000) must FAIL
        // so reconciler deletes the conflicting legacy rule.
        let mixed_legacy_and_new = "\
97:\tfrom all iif lo fwmark 0x20000000/0x20000000 lookup main
98:\tfrom all fwmark 0x4000000/0x4000000 lookup 100
98:\tfrom all fwmark 0x20000000/0x20000000 lookup 100
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
";
        assert!(!has_tproxy_rpdb_rules(mixed_legacy_and_new));

        // Wrong table prefix (lookup 1000) or wrong mask must NOT match table 100.
        let wrong_table = "\
98:\tfrom all fwmark 0x20000000/0x20000000 lookup 1000
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
";
        assert!(!has_tproxy_rpdb_rules(wrong_table));

        let wrong_mask = "\
98:\tfrom all fwmark 0x20000000/0xf0000000 lookup 100
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
";
        assert!(!has_tproxy_rpdb_rules(wrong_mask));

        let zero_mask = "\
98:\tfrom all fwmark 0x20000000/0x0 lookup 100
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
";
        assert!(!has_tproxy_rpdb_rules(zero_mask));

        let lan_only_missing_router = "\
97:\tfrom all iif lo fwmark 0x20000000/0x20000000 lookup main
98:\tfrom all fwmark 0x20000000/0x20000000 lookup 100
";
        assert!(!has_tproxy_rpdb_rules(lan_only_missing_router));

        // Scoped rules (iif guest0, oif, from <cidr>, inverted `not`) do not satisfy global LAN/router RPDB.
        let scoped_iif_guest = "\
98:\tfrom all iif guest0 fwmark 0x20000000/0x20000000 lookup 100
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
";
        assert!(!has_tproxy_rpdb_rules(scoped_iif_guest));

        let scoped_from_subnet = "\
98:\tfrom 192.168.1.0/24 fwmark 0x20000000/0x20000000 lookup 100
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
";
        assert!(!has_tproxy_rpdb_rules(scoped_from_subnet));

        let inverted_rule = "\
98:\tnot from all fwmark 0x20000000/0x20000000 lookup 100
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
";
        assert!(!has_tproxy_rpdb_rules(inverted_rule));

        // Route suppression modifiers (`suppress_prefixlength 0`, `tun_id`, etc.) and unmasked
        // exact-match fwmark rules must be rejected.
        let suppressed_default = "\
98:\tfrom all fwmark 0x20000000/0x20000000 lookup 100 suppress_prefixlength 0
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
";
        assert!(!has_tproxy_rpdb_rules(suppressed_default));

        let scoped_tun_id = "\
98:\tfrom all fwmark 0x20000000/0x20000000 tun_id 10 lookup 100
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
";
        assert!(!has_tproxy_rpdb_rules(scoped_tun_id));

        let unmasked_exact_match = "\
98:\tfrom all fwmark 0x20000000 lookup 100
99:\tfrom all fwmark 0x10000000 lookup 100
";
        assert!(!has_tproxy_rpdb_rules(unmasked_exact_match));

        // Priority checks: LAN rule after `lookup main` (pref 32767) or unconditional `main`
        // preceding pref 98/99 must be rejected, while conditional Keenetic `10: fwmark 0xffffa00 lookup main`
        // must be allowed.
        let late_lan_rule = "\
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
32766:\tfrom all lookup main
32767:\tfrom all fwmark 0x20000000/0x20000000 lookup 100
";
        assert!(!has_tproxy_rpdb_rules(late_lan_rule));

        let early_unconditional_main = "\
50:\tfrom all lookup main
97:\tfrom all iif lo fwmark 0x20000000/0x20000000 lookup main
98:\tfrom all fwmark 0x20000000/0x20000000 lookup 100
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
";
        assert!(!has_tproxy_rpdb_rules(early_unconditional_main));

        // Missing pref 97 (`iif lo ... lookup main`) must FAIL health check.
        let missing_pref_97 = "\
0:\tfrom all lookup local
98:\tfrom all fwmark 0x20000000/0x20000000 lookup 100
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
32766:\tfrom all lookup main
";
        assert!(!has_tproxy_rpdb_rules(missing_pref_97));

        // Leftover legacy pref 97 (`iif lo fwmark 0x04000000 ... lookup main`) must be flagged as legacy conflict.
        let leftover_legacy_pref_97 = "\
0:\tfrom all lookup local
97:\tfrom all iif lo fwmark 0x4000000/0x4000000 lookup main
97:\tfrom all iif lo fwmark 0x20000000/0x20000000 lookup main
98:\tfrom all fwmark 0x20000000/0x20000000 lookup 100
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
32766:\tfrom all lookup main
";
        assert!(has_legacy_tproxy_rpdb_conflict(leftover_legacy_pref_97));
        assert!(!has_tproxy_rpdb_rules(leftover_legacy_pref_97));

        let keenetic_conditional_main_valid = concat!(
            "0:\tfrom all lookup local \n",
            "10:\tfrom all fwmark 0xffffa00 lookup main \n",
            "97:\tfrom all fwmark 0x20000000/0x20000000 iif lo lookup main \n",
            "98:\tfrom all fwmark 0x20000000/0x20000000 lookup 100 \n",
            "99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100 \n",
            "100:\tfrom all fwmark 0xffffaaa lookup 4096 \n",
            "102:\tfrom all fwmark 0xffffaab lookup 4098 \n",
            "32766:\tfrom all lookup main \n",
        );
        assert!(has_tproxy_rpdb_rules(keenetic_conditional_main_valid));

        // 0x40000000 is BYPASS_FWMARK, not TProxy LAN mark 0x20000000.
        let bypass_only = "\
98:\tfrom all fwmark 0x40000000/0x40000000 lookup 100
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
";
        assert!(!has_tproxy_rpdb_rules(bypass_only));

        // Regression test for issue #770: TPROXY_FWMARK must not collide with
        // Keenetic NDMS policy marks (0x0ffffa00..0x0fffffff) or other Tachyon marks.
        let tproxy_u32 = u32::from_str_radix(TPROXY_FWMARK.trim_start_matches("0x"), 16)
            .expect("TPROXY_FWMARK hex");
        let router_u32 = u32::from_str_radix(ROUTER_TPROXY_FWMARK.trim_start_matches("0x"), 16)
            .expect("ROUTER_TPROXY_FWMARK hex");
        assert_eq!(
            tproxy_u32 & 0x0fff_ffff,
            0,
            "TPROXY_FWMARK collides with Keenetic 0x0ffff*** marks"
        );
        assert_eq!(tproxy_u32 & 0x0fff_faaa, 0);
        assert_eq!(tproxy_u32 & 0x0fff_faab, 0);
        assert_eq!(tproxy_u32 & 0x0fff_faac, 0);
        let ct_u32 = u32::from_str_radix(CT_TPROXY_MARK.trim_start_matches("0x"), 16)
            .expect("CT_TPROXY_MARK hex");
        assert_eq!(
            ct_u32 & 0x0fff_ffff,
            0,
            "CT_TPROXY_MARK must stay outside Keenetic NDMS 0x0ffff*** connmarks"
        );
        assert_eq!(tproxy_u32 & router_u32, 0);
        assert_eq!(tproxy_u32 & BYPASS_FWMARK_U32, 0);
        let cleanup_specs = legacy_policy_cleanup_specs();
        assert!(cleanup_specs.iter().any(|(v6, args)| !v6
            && args.contains(&LEGACY_TPROXY_FWMARK_MASKED)
            && args.contains(&TPROXY_ROUTE_TABLE)));

        assert!(has_tproxy_local_route(
            "local default dev lo scope host\n",
            false
        ));
        assert!(has_tproxy_local_route(
            "local 0.0.0.0/0 dev lo proto kernel scope host\n",
            false
        ));
        assert!(!has_tproxy_local_route("", false));
        assert!(has_tproxy_local_route(
            "local ::/0 dev lo metric 1024\n",
            true
        ));
        assert!(has_tproxy_local_route(
            "local any dev lo table 100 proto static\n",
            true
        ));
    }

    #[test]
    fn test_rt_tables_alias_parsing() {
        let asus_rt_tables = "\
#
# reserved values
#
255\tlocal
254\tmain
253\tdefault
0\tunspec
#
# local
#
100\twan0
100\twan0#comment
100\twan0_alt # trailing comment
111\tovpnc1
116\twgc1
200\twan1
";
        let aliases = parse_rt_tables_aliases(asus_rt_tables, TPROXY_ROUTE_TABLE);
        assert_eq!(aliases, vec!["wan0".to_string(), "wan0_alt".to_string()]);

        assert!(is_tproxy_route_table_token("100", &aliases));
        assert!(is_tproxy_route_table_token("tachyon", &aliases));
        assert!(is_tproxy_route_table_token("wan0", &aliases));
        assert!(is_tproxy_route_table_token("WAN0", &aliases));
        assert!(is_tproxy_route_table_token("wan0_alt", &aliases));
        assert!(!is_tproxy_route_table_token("1000", &aliases));
        assert!(!is_tproxy_route_table_token("main", &aliases));
        assert!(!is_tproxy_route_table_token("wan1", &aliases));
        assert!(!is_tproxy_route_table_token("", &aliases));
    }

    #[test]
    fn test_strict_tproxy_rule_accepts_rt_tables_alias() {
        let aliases = parse_rt_tables_aliases("100\twan0\n200\twan1\n", TPROXY_ROUTE_TABLE);
        assert_eq!(
            parse_strict_global_tproxy_rule_with_aliases(
                "98:\tfrom all fwmark 0x20000000/0x20000000 lookup wan0",
                &aliases
            ),
            Some((98, "20000000".to_string()))
        );
        assert_eq!(
            parse_strict_global_tproxy_rule_with_aliases(
                "99:\tfrom all fwmark 0x10000000/0x10000000 table wan0",
                &aliases
            ),
            Some((99, "10000000".to_string()))
        );
        assert_eq!(
            parse_strict_global_tproxy_rule_with_aliases(
                "98:\tfrom all fwmark 0x20000000/0x20000000 lookup wan1",
                &aliases
            ),
            None
        );
        assert!(rule_line_table_is_tproxy_with_aliases(
            "98: from all fwmark 0x20000000/0x20000000 lookup wan0",
            &aliases
        ));
        assert!(!rule_line_table_is_tproxy_with_aliases(
            "96: from all fwmark 0x10000000/0x10000000 lookup wan1",
            &aliases
        ));
    }

    #[test]
    fn test_merlin_rt_tables_alias_rpdb_rules() {
        let aliases = parse_rt_tables_aliases("100\twan0\n200\twan1\n", TPROXY_ROUTE_TABLE);
        let merlin_rules = "\
0:\tfrom all lookup local
95:\tfrom all fwmark 0x4000000/0x4000000 iif br0 lookup 1000
96:\tfrom all fwmark 0x10000000/0x10000000 lookup 1000
97:\tfrom all fwmark 0x20000000/0x20000000 iif lo lookup main
98:\tfrom all fwmark 0x20000000/0x20000000 lookup wan0
99:\tfrom all fwmark 0x10000000/0x10000000 lookup wan0
32766:\tfrom all lookup main
32767:\tfrom all lookup default
";
        assert!(has_tproxy_rpdb_rules_with_aliases(merlin_rules, &aliases));
        assert!(!has_legacy_tproxy_rpdb_conflict_with_aliases(
            merlin_rules,
            &aliases
        ));
        assert!(!has_tproxy_rpdb_rules_with_aliases(merlin_rules, &[]));

        let legacy_conflict_rules =
            format!("{merlin_rules}98:\tfrom all fwmark 0x4000000/0x4000000 lookup wan0\n");
        assert!(has_legacy_tproxy_rpdb_conflict_with_aliases(
            &legacy_conflict_rules,
            &aliases
        ));
        assert!(!has_tproxy_rpdb_rules_with_aliases(
            &legacy_conflict_rules,
            &aliases
        ));
    }

    #[tokio::test]
    async fn test_tun_guard_sync_family_propagates_unreachable_rule_error() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.proxy_mode = "tun".into();
        store.settings.tun_kill_switch = true;
        store.settings.emergency_direct_bypass = false;

        let res = tun_guard_sync_family_with_runner(
            &store,
            true,
            || async {},
            |args| {
                let is_unreachable_9501 = args.contains(&"unreachable") && args.contains(&"9501");
                async move {
                    if is_unreachable_9501 {
                        anyhow::bail!("simulated ip -6 rule add unreachable pref 9501 failure");
                    }
                    Ok(())
                }
            },
            |_| async {
                Some("9500:\tfrom all iif br0 lookup main suppress_prefixlength 0\n".into())
            },
        )
        .await;
        assert!(
            res.is_err(),
            "TUN kill switch must return Err when pref 9501 unreachable rule fails"
        );
    }

    #[tokio::test]
    async fn test_cleanup_stale_fakeip_v6_routes_tracks_previous_prefix_and_verifies_removal() {
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tachyon_fakeip_v6_state_{uniq}"));
        let state_file = dir.join(FAKEIP_V6_ROUTES_STATE_FILE);

        // 1. Cross-process prefix change (Run 1 installs fd10::/48; fresh Run 2 switches to fd20::/48):
        //    No in-memory tracker exists — Run 2 reads only `state_file` and shared mock route table.
        record_applied_fakeip_v6_cidr_at(&state_file, "FD10:0000::/48").unwrap();
        let mock_routes = std::sync::Arc::new(std::sync::Mutex::new(vec![
            "fd10::/48 dev lo metric 1024 pref medium".to_string(),
            "fd20::/48 dev lo metric 1024 pref medium".to_string(),
            "local ::1 dev lo proto kernel metric 256".to_string(),
        ]));
        record_applied_fakeip_v6_cidr_at(&state_file, "fd20::/48").unwrap();

        // 1a. If delete fails to remove fd10::/48, Run 2 MUST return Err AND keep fd10::/48 in state_file.
        let r_stuck = mock_routes.clone();
        let err_stuck = cleanup_stale_fakeip_v6_routes_with_runner_at(
            &state_file,
            Some("fd20::/48"),
            Some("FD20:0::/48"),
            |_| async {},
            move || {
                let out = r_stuck.lock().unwrap().join("\n");
                async move { Some(out) }
            },
        )
        .await;
        assert!(
            err_stuck.is_err(),
            "remaining stale fd10::/48 route on dev lo must fail cleanup verification"
        );
        assert!(
            read_fakeip_v6_state_file(&state_file)
                .unwrap()
                .contains("fd10::/48"),
            "failed cleanup must NOT prune fd10::/48 from persistent state file"
        );

        // 1b. When Run 2 deletes stale routes from shared route table, fd10::/48 is removed,
        //     fd20::/48 is preserved, and state_file is updated to keep only fd20::/48.
        let r_del = mock_routes.clone();
        let r_read = mock_routes.clone();
        let ok_rename = cleanup_stale_fakeip_v6_routes_with_runner_at(
            &state_file,
            Some("fd20::/48"),
            Some("fd20::/48"),
            move |cidr| {
                let target = canonical_ipv6_cidr(cidr);
                let routes = r_del.clone();
                async move {
                    routes
                        .lock()
                        .unwrap()
                        .retain(|line| !route_show_lo_contains_cidr(line, &target));
                }
            },
            move || {
                let out = r_read.lock().unwrap().join("\n");
                async move { Some(out) }
            },
        )
        .await;
        assert!(
            ok_rename.is_ok(),
            "rename cleanup should succeed: {ok_rename:?}"
        );
        let remaining_routes = mock_routes.lock().unwrap().join("\n");
        assert!(!route_show_lo_contains_cidr(&remaining_routes, "fd10::/48"));
        assert!(route_show_lo_contains_cidr(&remaining_routes, "fd20::/48"));
        let state_after_rename = read_fakeip_v6_state_file(&state_file).unwrap();
        assert_eq!(state_after_rename.len(), 1);
        assert!(state_after_rename.contains("fd20::/48"));

        // 2. Host `/128` route printed by `ip -6 route show dev lo` WITHOUT `/128` suffix (`fd10::1 dev lo ...`):
        //    must be detected as still present and return Err without clearing state_file;
        //    once removed, verification succeeds and clears state_file.
        record_applied_fakeip_v6_cidr_at(&state_file, "fd10::1/128").unwrap();
        let err_host128 = cleanup_stale_fakeip_v6_routes_with_runner_at(
            &state_file,
            Some("fd10::1/128"),
            None,
            |_| async {},
            || async { Some("fd10::1 dev lo metric 1024 pref medium\n".to_string()) },
        )
        .await;
        assert!(
            err_host128.is_err(),
            "bare `fd10::1 dev lo` route without /128 suffix must fail cleanup verification"
        );
        assert!(
            read_fakeip_v6_state_file(&state_file)
                .unwrap()
                .contains("fd10::1/128"),
            "failed /128 cleanup must preserve fd10::1/128 in persistent state file"
        );
        let ok_host128 = cleanup_stale_fakeip_v6_routes_with_runner_at(
            &state_file,
            Some("fd10::1/128"),
            None,
            |_| async {},
            || async { Some("local ::1 dev lo proto kernel metric 256\n".to_string()) },
        )
        .await;
        assert!(ok_host128.is_ok());
        assert!(read_fakeip_v6_state_file(&state_file).unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_direct_section_user_subnets_bypass_tproxy_before_webrtc_and_tproxy() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.proxy_mode = "tproxy".into();
        store.settings.selective_tproxy = false;
        store.settings.webrtc_leak_protect = true;
        store.settings.webrtc_leak_protect_mode = "1".into();
        store.sections.clear();
        store.conditions.clear();
        store.sections.push(crate::store::RoutingSection {
            id: "direct_p2p".into(),
            label: "Direct P2P".into(),
            enabled: true,
            action: "direct".into(),
            user_subnets: vec!["203.0.113.55".into(), "198.51.100.0/24".into()],
            ..Default::default()
        });

        let nft = compile_nftables_ruleset(&store);
        let idx_bypass = nft
            .find("ip daddr != 198.18.0.0/15 ip daddr { 203.0.113.55/32, 198.51.100.0/24 } return comment \"tachyon-direct-dst-bypass\"")
            .expect("direct dst bypass rule in nftables");
        let idx_webrtc = nft.find("jump webrtc_filter").expect("webrtc_filter jump");
        let idx_tproxy = nft
            .find("meta l4proto { tcp, udp } tproxy ip to 127.0.0.1:1602")
            .expect("catchall tproxy");
        assert!(idx_bypass < idx_webrtc);
        assert!(idx_bypass < idx_tproxy);

        // Higher-priority match_all proxy section stops lower-priority direct bypass from leaking out of tunnel.
        store.sections.insert(
            0,
            crate::store::RoutingSection {
                id: "full_tunnel_sec".into(),
                label: "All Proxy".into(),
                enabled: true,
                action: "proxy".into(),
                match_all: true,
                ..Default::default()
            },
        );
        let nft_blocked = compile_nftables_ruleset(&store);
        assert!(!nft_blocked.contains("tachyon-direct-dst-bypass"));
    }

    #[test]
    fn test_ebpf_policy_and_nft_guards_avoid_dns_doh_and_fw4_conflicts() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.proxy_mode = "ebpf".into();
        store.settings.dns_intercept_all = true;
        store.settings.block_doh = true;
        store.settings.emergency_direct_bypass = false;
        store.settings.ebpf_dscp_rules = vec![crate::store::EbpfDscpRule {
            protocol: "udp".into(),
            port: Some(53),
            port_range: None,
            cidr: None,
            action: None,
            dscp: Some("EF".into()),
        }];
        store.sections.clear();
        store.conditions.clear();
        store.sections.push(crate::store::RoutingSection {
            id: "corp_direct".into(),
            label: "Corp Direct".into(),
            enabled: true,
            action: "direct".into(),
            user_subnets: vec!["192.168.2.0/24".into()],
            ..Default::default()
        });

        let pol = build_ebpf_policy_json(&store, true);
        let direct_cidrs = pol["direct_cidrs"].as_array().expect("direct_cidrs array");
        assert!(
            direct_cidrs.iter().any(|v| v == "192.168.2.0/24"),
            "direct section CIDRs must be synced into eBPF direct_cidrs: {pol}"
        );
        let dscp_rules = pol["dscp_rules"].as_array().expect("dscp_rules array");
        assert!(
            dscp_rules.iter().any(|r| r["port"] == 53
                && r["protocol"] == "udp"
                && r["action"] == "direct"
                && r["dscp"] == "EF"),
            "existing UDP 53 rule must inherit direct action while keeping DSCP: {dscp_rules:?}"
        );
        assert!(
            dscp_rules
                .iter()
                .any(|r| r["port"] == 53 && r["protocol"] == "tcp" && r["action"] == "direct"),
            "missing TCP 53 protocol must be added as direct: {dscp_rules:?}"
        );
        assert!(
            dscp_rules
                .iter()
                .any(|r| r["port"] == 853 && r["action"] == "direct"),
            "port 853 must be bypassed from eBPF TC when DNS/DoH guard is active: {dscp_rules:?}"
        );

        let guard = compile_tun_guard_ruleset_with_wan6(&store, true, &[])
            .expect("ebpf guard ruleset must be emitted when dns_intercept_all is enabled");
        assert!(
            guard.contains("meta mark set meta mark & 0xdfffffff reject"),
            "ebpf dns_guard_prerouting must clear TPROXY_FWMARK before reject to prevent local-route ICMP loops:\n{guard}"
        );
        assert!(
            !guard.contains("chain fail_closed_forward"),
            "ebpf mode must never emit TUN fail_closed_forward (oifname != tun0 drop):\n{guard}"
        );
        assert!(
            guard.contains("chain ebpf_local_prerouting")
                && guard.contains("iifname != \"lo\" return")
                && guard.contains("tachyon-ebpf-router-tproxy")
                && guard.contains("chain mangle_output")
                && guard.contains("ip daddr 198.18.0.0/15"),
            "ebpf mode must include loopback-only router tproxy + mangle_output for router FakeIP/OUTPUT:\n{guard}"
        );
        assert!(
            !guard.contains("chain prerouting {"),
            "ebpf mode must not emit LAN prerouting tproxy chain:\n{guard}"
        );

        assert!(
            fw4_tproxy_input_guard_rule(&store).is_some(),
            "fw4 input guard must remain active in ebpf mode to bypass syn_flood and zone rejects"
        );
        store.settings.proxy_mode = "tproxy".into();
        assert!(fw4_tproxy_input_guard_rule(&store).is_some());
        store.settings.proxy_mode = "tun".into();
        assert!(fw4_tproxy_input_guard_rule(&store).is_none());
    }

    #[test]
    fn test_ebpf_frag_tproxy_and_mac_exclusion_in_ebpf_local_prerouting() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "ebpf".into();
        store.settings.enable_ipv6 = true;
        store.settings.ipv6_mode = "on".into();
        store.settings.excluded_ips = vec!["192.168.1.50".into(), "AA:BB:CC:DD:EE:01".into()];
        let guard =
            compile_tun_guard_ruleset_with_wan6(&store, true, &[]).expect("ebpf guard ruleset");
        let ebpf_pre = guard
            .split("chain ebpf_local_prerouting {")
            .nth(1)
            .and_then(|s| s.split("\n    }").next())
            .expect("ebpf_local_prerouting body");

        let pos_mac_excl = ebpf_pre
            .find("ether saddr aa:bb:cc:dd:ee:01 meta mark set meta mark & 0x5fffffff return")
            .expect("excluded MAC must clear 0x80000000 and 0x20000000 before return");
        let pos_frag_v4 = ebpf_pre
            .find("meta mark & 0x80000000 == 0x80000000 meta l4proto { tcp, udp } tproxy ip to 127.0.0.1:1602 meta mark set 0x20000000 counter accept comment \"tachyon-ebpf-frag-tproxy\"")
            .expect("IPv4 frag tproxy rule");
        let pos_frag_v6 = ebpf_pre
            .find("meta mark & 0x80000000 == 0x80000000 meta l4proto { tcp, udp } tproxy ip6 to [::1]:1602 meta mark set 0x20000000 counter accept comment \"tachyon-ebpf-frag-tproxy-v6\"")
            .expect("IPv6 frag tproxy rule");
        let pos_lo_ret = ebpf_pre
            .find("iifname != \"lo\" return")
            .expect("iifname != lo return");

        assert!(pos_mac_excl < pos_frag_v4);
        assert!(pos_frag_v4 < pos_frag_v6);
        assert!(pos_frag_v6 < pos_lo_ret);
    }

    #[test]
    fn test_ebpf_runtime_fallback_flag_switches_effective_mode_to_tproxy() {
        struct ResetFallback;
        impl Drop for ResetFallback {
            fn drop(&mut self) {
                set_ebpf_runtime_fallback_active(false);
            }
        }
        let _reset = ResetFallback;
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "ebpf".into();
        store.settings.ebpf_auto_fallback_tproxy = true;

        set_ebpf_runtime_fallback_active(true);
        assert_eq!(effective_proxy_mode_for_runtime(&store), "tproxy");

        store.settings.ebpf_auto_fallback_tproxy = false;
        assert_eq!(effective_proxy_mode_for_runtime(&store), "ebpf");

        set_ebpf_runtime_fallback_active(false);
    }

    #[test]
    fn test_collect_managed_lan_ifaces_filters_virtual_container_ifaces() {
        let mut store = RouterStoreData::default();
        store.settings.source_network_interfaces = vec![
            "br-lan".into(),
            "br-guest".into(),
            "podman0".into(),
            "docker0".into(),
            "veth1234abcd".into(),
            "cni-podman0".into(),
            "virbr0".into(),
            "lxcbr0".into(),
        ];
        store.settings.ebpf_interfaces.clear();
        let ifaces = collect_managed_lan_ifaces(&store);
        assert_eq!(ifaces, vec!["br-lan", "br-guest"]);
        assert_eq!(
            effective_ebpf_interfaces(&store),
            vec![
                "br-lan",
                "br-guest",
                "podman0",
                "docker0",
                "cni-podman0",
                "virbr0",
                "lxcbr0"
            ]
        );
    }

    #[test]
    fn test_effective_ebpf_interfaces_explicit_override_and_fallback() {
        let mut store = RouterStoreData::default();
        store.settings.source_network_interfaces = vec!["br-lan".into(), "podman0".into()];
        store.settings.ebpf_interfaces = vec!["br-lan".into()];
        assert_eq!(effective_ebpf_interfaces(&store), vec!["br-lan"]);

        store.settings.ebpf_interfaces.clear();
        assert_eq!(effective_ebpf_interfaces(&store), vec!["br-lan", "podman0"]);

        store.settings.source_network_interfaces = vec!["veth1234abcd".into()];
        assert_eq!(
            effective_ebpf_interfaces(&store),
            vec![crate::platform::detect_default_lan_iface()]
        );
    }

    #[test]
    fn test_mangle_output_preserves_foreign_fwmark_and_direct_dst_bypass() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "ebpf".into();
        store.settings.selective_tproxy = false;
        store.settings.route_router_traffic = true;
        store.settings.enable_ipv6 = true;
        store.settings.ipv6_mode = "on".into();
        store.sections.clear();
        store.sections.push(crate::store::RoutingSection {
            id: "direct_target".into(),
            label: "Direct Target".into(),
            enabled: true,
            action: "direct".into(),
            user_subnets: vec!["203.0.113.10/32".into(), "2001:db8:100::10/128".into()],
            ..Default::default()
        });

        let guard =
            compile_tun_guard_ruleset_with_wan6(&store, true, &[]).expect("ebpf guard ruleset");
        let out_body = guard
            .split("chain mangle_output {")
            .nth(1)
            .and_then(|s| s.split("\n    }").next())
            .expect("mangle_output body");

        let pos_foreign = out_body
            .find("meta mark != 0x00000000 return comment \"tachyon-preserve-foreign-fwmark\"")
            .expect("foreign fwmark return");
        let pos_direct_v4 = out_body
            .find("ip daddr != 198.18.0.0/15 ip daddr { 203.0.113.10/32 } return comment \"tachyon-direct-dst-bypass\"")
            .expect("direct v4 bypass in mangle_output");
        let pos_direct_v6 = out_body
            .find("ip6 daddr != 2001:2::/48 ip6 daddr { 2001:db8:100::10/128 } return comment \"tachyon-direct-dst-bypass-v6\"")
            .expect("direct v6 bypass in mangle_output");
        let pos_router_mark = out_body
            .rfind("\n        meta l4proto { tcp, udp } meta mark set 0x10000000 counter accept")
            .expect("route_router_traffic catch-all mark");

        assert!(pos_foreign < pos_direct_v4);
        assert!(pos_direct_v4 < pos_router_mark);
        assert!(pos_direct_v6 < pos_router_mark);
    }

    #[test]
    fn test_excluded_ips_emits_local_dns_redirect_to_1604_even_without_dns_intercept_all() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".into();
        store.settings.fakeip_enabled = true;
        store.settings.dns_intercept_all = false;
        store.settings.dns_intercept_all_mode = "off".into();
        store.settings.enable_ipv6 = true;
        store.settings.ipv6_mode = "on".into();
        store.settings.excluded_ips = vec!["192.168.1.50".into(), "aa:bb:cc:dd:ee:01".into()];

        let nft = compile_nftables_ruleset_with_wan6(&store, true, &[]);
        let dns_body = nft
            .split("chain dns_redirect {")
            .nth(1)
            .and_then(|s| s.split("\n    }").next())
            .expect("dns_redirect chain");

        let pos_ip_redir = dns_body
            .find("ip saddr 192.168.1.50 fib daddr type local udp dport 53 redirect to :1604 comment \"tachyon-excluded-dns-bypass\"")
            .expect("IPv4 excluded DNS local redirect");
        let pos_mac_redir = dns_body
            .find("ether saddr aa:bb:cc:dd:ee:01 fib daddr type local tcp dport 53 redirect to :1604 comment \"tachyon-excluded-dns-bypass\"")
            .expect("MAC excluded DNS local redirect");
        let pos_excl_ret = dns_body
            .find("ip saddr 192.168.1.50 return")
            .expect("excluded client return for external DNS");
        assert!(pos_ip_redir < pos_excl_ret);
        assert!(pos_mac_redir < pos_excl_ret);

        store.settings.proxy_mode = "tun".into();
        let tun_guard = compile_tun_guard_ruleset_with_wan6(&store, true, &[])
            .expect("tun guard must be emitted when excluded_ips + fakeip are active");
        assert!(tun_guard.contains("redirect to :1604 comment \"tachyon-excluded-dns-bypass\""));
    }

    #[test]
    fn test_selective_tproxy_and_direct_scope_honor_section_source_macs() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".into();
        store.settings.routing_strategy = "split".into();
        store.settings.selective_tproxy = true;
        store.settings.fakeip_enabled = true;
        store.sections.clear();
        store.sections.push(crate::store::RoutingSection {
            id: "DirectMac".into(),
            enabled: true,
            action: "direct".into(),
            connection_type: "direct".into(),
            user_subnets: vec!["203.0.113.44/32".into()],
            source_macs: vec!["11:22:33:44:55:66".into()],
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "ProxyMac".into(),
            enabled: true,
            action: "proxy".into(),
            connection_type: "proxy".into(),
            user_domains: vec!["scoped.example".into()],
            source_macs: vec!["AA-BB-CC-DD-EE-FF".into()],
            ..Default::default()
        });

        let nft = compile_nftables_ruleset(&store);
        assert!(
            nft.contains("ether saddr aa:bb:cc:dd:ee:ff"),
            "selective TProxy must match normalized section source_macs: {nft}"
        );
        assert!(
            !nft.contains("203.0.113.44"),
            "MAC-scoped direct section must not promote dst CIDRs to global bypass: {nft}"
        );

        store.settings.excluded_ips = vec!["AA-BB-CC-11-22-33".into()];
        let nft_excl = compile_nftables_ruleset(&store);
        assert!(
            nft_excl.contains("ether saddr aa:bb:cc:11:22:33 return"),
            "hyphenated MAC in excluded_ips must normalize to colons for nftables: {nft_excl}"
        );
        assert!(
            !nft_excl.contains("aa-bb-cc-11-22-33"),
            "hyphenated MAC must never reach nftables output: {nft_excl}"
        );
    }

    #[test]
    fn test_ct_mark_protects_established_direct_sessions_after_fakeip_and_tailscale() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".into();
        store.settings.selective_tproxy = false;
        store.settings.fakeip_enabled = true;
        store.settings.enable_ipv6 = true;
        store.settings.ipv6_mode = "dual_stack".into();
        store.settings.route_router_traffic = true;
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "ts_emb".into(),
            enabled: true,
            source_type: "tailscale".into(),
            tailscale_mode: "singbox".into(),
            ..Default::default()
        });

        let nft = compile_nftables_ruleset_with_wan6(&store, true, &[]);
        let pre_start = nft.find("chain prerouting {").expect("prerouting");
        let out_start = nft.find("chain mangle_output {").expect("mangle_output");
        let pre = &nft[pre_start..out_start];
        let mangle_out = &nft[out_start..];

        let idx_ts_v4 = pre
            .find("ip daddr 100.64.0.0/10 meta l4proto { tcp, udp } tproxy ip to 127.0.0.1:1602")
            .expect("embedded tailscale v4 tproxy");
        let idx_fake_v6 = pre
            .find("ip6 daddr 2001:2::/48 meta l4proto { tcp, udp } tproxy ip6 to [::1]:1602")
            .expect("fakeip v6 tproxy");
        let idx_fake_v4 = pre
            .find("ip daddr 198.18.0.0/15 meta l4proto { tcp, udp } tproxy ip to 127.0.0.1:1602")
            .expect("fakeip v4 tproxy");
        let idx_est_ret = pre
            .find("ct state established,related ct mark & 0x20000000 == 0 return")
            .expect("established direct ct mark return");
        let idx_nonsyn_ret = pre
            .find("meta l4proto tcp tcp flags & (syn | ack | fin | rst) != syn ct mark & 0x20000000 == 0 return")
            .expect("mid-stream non-SYN TCP ct mark return");
        let idx_catchall = pre
            .find("\n        meta l4proto { tcp, udp } tproxy ip to 127.0.0.1:1602")
            .expect("catch-all tproxy");

        assert!(idx_ts_v4 < idx_est_ret);
        assert!(idx_fake_v6 < idx_est_ret);
        assert!(idx_fake_v4 < idx_est_ret);
        assert!(idx_est_ret < idx_nonsyn_ret);
        assert!(idx_nonsyn_ret < idx_catchall);

        for line in pre.lines() {
            if line.contains("tproxy ip") {
                assert!(
                    line.contains("ct mark set ct mark | 0x20000000"),
                    "every prerouting tproxy rule must tag ct mark: {line}"
                );
            }
        }

        // Router mangle_output must also protect established direct router sessions after FakeIP/Tailscale.
        let out_fake_v4 = mangle_out
            .find("ip daddr 198.18.0.0/15 meta l4proto { tcp, udp } meta mark set 0x10000000")
            .expect("mangle_output fakeip v4");
        let out_est_ret = mangle_out
            .find("ct state established,related ct mark & 0x20000000 == 0 return")
            .expect("mangle_output established direct return");
        let out_catchall = mangle_out
            .find("\n        meta l4proto { tcp, udp } meta mark set 0x10000000 counter accept")
            .expect("mangle_output catchall");
        assert!(out_fake_v4 < out_est_ret);
        assert!(out_est_ret < out_catchall);
    }

    #[test]
    fn test_selective_tproxy_65k_budget_and_inline_cidrs() {
        assert_eq!(SELECTIVE_CIDR_BUDGET, 65536);
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tachyon_sel65k_{uniq}"));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let lst_path = dir.join("large-ru.lst");
        let mut raw_cidrs = String::with_capacity(96 * 1024);
        for i in 0..5000u32 {
            let b1 = ((i >> 8) & 0xff) as u8;
            let b2 = (i & 0xff) as u8;
            let _ = writeln!(raw_cidrs, "10.{b1}.{b2}.0/24");
        }
        std::fs::write(&lst_path, &raw_cidrs).expect("write 5000 cidrs");

        let mut store = RouterStoreData::empty_base();
        store.settings.proxy_mode = "tproxy".into();
        store.settings.routing_strategy = "split".into();
        store.settings.fakeip_enabled = true;
        store.settings.selective_tproxy = true;
        store.settings.rulesets_dir = dir.to_string_lossy().into_owned();
        store.sections.push(crate::store::RoutingSection {
            id: "sec_large".into(),
            enabled: true,
            action: "proxy".into(),
            connection_type: "proxy".into(),
            rule_set_with_subnets: vec![
                "large-ru.lst".into(),
                "inline:203.0.113.0/24,198.51.100.0/24".into(),
            ],
            ..Default::default()
        });

        assert!(
            selective_tproxy_active(&store),
            "5000 CIDRs + inline ruleset must stay within 65536 budget and keep selective_tproxy active"
        );
        let targets = collect_selective_tproxy_targets_with_ipv6(&store, false);
        assert!(!targets.has_unresolved_ip_targets);
        assert_eq!(targets.dst_v4.len(), 5002);
        assert!(targets.dst_v4.contains(&"203.0.113.0/24".to_string()));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_seamless_rpdb_order_prepares_before_nft_and_never_flushes_table_100() {
        let events = std::sync::Mutex::new(Vec::<String>::new());
        execute_seamless_tproxy_rpdb_and_nft_sequence(
            || {
                events.lock().unwrap().push("1:prepare_rpdb".into());
                async { Ok(()) }
            },
            || {
                events.lock().unwrap().push("2:apply_nft".into());
                async { Ok(()) }
            },
            || {
                events.lock().unwrap().push("3:cleanup_legacy_rpdb".into());
                async { Ok(()) }
            },
        )
        .await
        .expect("seamless sequence ok");
        assert_eq!(
            events.into_inner().unwrap(),
            vec!["1:prepare_rpdb", "2:apply_nft", "3:cleanup_legacy_rpdb"]
        );

        // Fresh state: replaces local route in table 100 and adds pref 97/98/99 without flushing table 100.
        let mut fresh_cmds: Vec<Vec<String>> = Vec::new();
        prepare_tproxy_policy_rules_for_family_with_runner(
            false,
            || async { Some("0:\tfrom all lookup local\n32766:\tfrom all lookup main\n".into()) },
            |args| {
                fresh_cmds.push(args.iter().map(|s| (*s).to_string()).collect());
                async { Ok(()) }
            },
        )
        .await
        .expect("fresh rpdb prepare");
        assert_eq!(fresh_cmds.len(), 4);
        assert_eq!(
            fresh_cmds[0],
            vec![
                "route",
                "replace",
                "local",
                "0.0.0.0/0",
                "dev",
                "lo",
                "table",
                "100"
            ]
        );
        assert!(
            !fresh_cmds
                .iter()
                .any(|c| c.iter().any(|a| a == "flush" || a == "del"))
        );

        // Already-installed RPDB state: idempotent, replaces route and adds 0 duplicate ip rules.
        let existing_rules = "\
0:\tfrom all lookup local
97:\tfrom all iif lo fwmark 0x20000000/0x20000000 lookup main
98:\tfrom all fwmark 0x20000000/0x20000000 lookup 100
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
32766:\tfrom all lookup main
";
        let mut idem_cmds: Vec<Vec<String>> = Vec::new();
        prepare_tproxy_policy_rules_for_family_with_runner(
            false,
            || async { Some(existing_rules.into()) },
            |args| {
                idem_cmds.push(args.iter().map(|s| (*s).to_string()).collect());
                async { Ok(()) }
            },
        )
        .await
        .expect("idempotent rpdb prepare");
        assert_eq!(
            idem_cmds,
            vec![vec![
                "route",
                "replace",
                "local",
                "0.0.0.0/0",
                "dev",
                "lo",
                "table",
                "100"
            ]],
            "idempotent RPDB prepare must not duplicate existing pref 97/98/99 rules"
        );
    }

    #[test]
    fn test_collect_proc_if_inet6_gua_addrs_preserves_ula_and_link_local() {
        let raw_if6 = "\
fe80000000000000021122fffe334455 05 40 20 80   br-lan
fd123456789a00000000000000000001 05 3c 00 80   br-lan
fc000000000000000000000000000001 05 40 00 80   br-lan
20010db8000100000000000000000001 05 40 00 80   br-lan
2a0014504010c0100000000000000001 05 38 00 80   br-lan
20010db8000200000000000000000001 02 40 00 80     eth0
";
        let gua = collect_proc_if_inet6_gua_addrs(raw_if6, "br-lan");
        assert_eq!(
            gua,
            vec![
                "2001:db8:1::1/64".to_string(),
                "2a00:1450:4010:c010::1/56".to_string()
            ]
        );
    }

    #[test]
    fn test_build_fw4_flow_offload_guard_sync_batch_is_idempotent() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".into();
        store.settings.fakeip_enabled = true;
        let rules = compile_fw4_flow_offload_guard_rules(&store, false);
        let mut ordered_listing = String::from("table inet fw4 {\n\tchain forward {\n");
        for (idx, r) in rules.iter().enumerate() {
            let _ = writeln!(ordered_listing, "\t\t{r}; # handle {}", 10 + idx);
        }
        ordered_listing
            .push_str("\t\tmeta l4proto { tcp, udp } flow add @ft; # handle 99\n\t}\n}\n");
        assert!(
            build_fw4_flow_offload_guard_sync_batch(&ordered_listing, &store, false).is_none(),
            "already-ordered flow offload guard must early-return None"
        );

        let missing_listing = "table inet fw4 {\n\tchain forward {\n\t\tmeta l4proto { tcp, udp } flow add @ft; # handle 99\n\t}\n}\n";
        let batch = build_fw4_flow_offload_guard_sync_batch(missing_listing, &store, false)
            .expect("missing guard before flow add @ft must produce batch");
        assert!(batch.contains("insert rule inet fw4 forward"));
    }

    #[test]
    fn test_kill_switch_allows_established_direct_only_when_emergency_direct_bypass_enabled() {
        let ifaces = vec!["br-lan".to_string()];
        let section_ks = compile_kill_switch_ruleset_with_mode(&ifaces, true);
        let idx_accept = section_ks
            .find("add rule inet TachyonKillSwitch forward iifname { \"br-lan\" } oifname != { \"br-lan\" } ct state established,related ct mark & 0x20000000 == 0 accept")
            .expect("section fail_policy=block with emergency_direct_bypass=true must preserve active direct flows");
        let idx_drop = section_ks
            .find("add rule inet TachyonKillSwitch forward iifname { \"br-lan\" } oifname != { \"br-lan\" } iifname != @open counter drop")
            .expect("forward drop rule");
        assert!(idx_accept < idx_drop);

        let strict_ks = compile_kill_switch_ruleset_with_mode(&ifaces, false);
        assert!(
            !strict_ks.contains("ct state established,related"),
            "global fail-closed (emergency_direct_bypass=false) must drop all traffic strictly"
        );
    }

    #[test]
    fn test_fakeip_v6_default_2001_2_and_legacy_fc00_nftables_ebpf_and_cleanup() {
        // 1. New default config uses 2001:2::/48 in nftables and eBPF policy
        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "full".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.selective_tproxy = true;
        assert_eq!(
            store.settings.fakeip_inet6_range,
            crate::store::DEFAULT_FAKEIP_V6
        );

        let nft_default = compile_nftables_ruleset_with_wan6(&store, true, &[]);
        let pre_start = nft_default.find("chain prerouting {").expect("prerouting");
        let pre = &nft_default[pre_start..];
        let pos_fake6 = pre
            .find("ip6 daddr 2001:2::/48 meta l4proto { tcp, udp } tproxy ip6 to [::1]:1602")
            .expect("default 2001:2::/48 tproxy rule");
        let pos_localv6 = pre
            .find("ip6 daddr @localv6 ip6 daddr != 2001:2::/48 return")
            .expect("localv6 return with 2001:2::/48 exemption");
        assert!(pos_fake6 < pos_localv6);
        assert!(
            nft_default.contains("ip6 daddr 2001:2::/48 meta l4proto { tcp, udp } meta mark set")
        );

        let ebpf_default = build_ebpf_policy_json(&store, true);
        let cidrs_default: Vec<&str> = ebpf_default["proxy_cidrs"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        assert!(cidrs_default.contains(&"2001:2::/48"));
        assert!(!cidrs_default.contains(&"fc00::/18"));

        // 2. Existing config with explicit legacy fc00::/18 preserves fc00::/18
        let mut legacy = store.clone();
        legacy.settings.fakeip_inet6_range = crate::store::LEGACY_FAKEIP_V6.to_string();
        let nft_legacy = compile_nftables_ruleset_with_wan6(&legacy, true, &[]);
        assert!(
            nft_legacy
                .contains("ip6 daddr fc00::/18 meta l4proto { tcp, udp } tproxy ip6 to [::1]:1602")
        );
        assert!(nft_legacy.contains("ip6 daddr @localv6 ip6 daddr != fc00::/18 return"));

        let ebpf_legacy = build_ebpf_policy_json(&legacy, true);
        let cidrs_legacy: Vec<&str> = ebpf_legacy["proxy_cidrs"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        assert!(cidrs_legacy.contains(&"fc00::/18"));
        assert!(!cidrs_legacy.contains(&"2001:2::/48"));

        // 3. Stale route cleanup covers BOTH 2001:2::/48 and legacy fc00::/18
        let all_stale = collect_stale_fakeip_v6_cidrs(None, &[], None);
        assert!(all_stale.contains(&"2001:2::/48".to_string()));
        assert!(all_stale.contains(&"fc00::/18".to_string()));

        let keep_new = collect_stale_fakeip_v6_cidrs(Some("2001:2::/48"), &[], Some("2001:2::/48"));
        assert!(!keep_new.contains(&"2001:2::/48".to_string()));
        assert!(keep_new.contains(&"fc00::/18".to_string()));

        let keep_legacy = collect_stale_fakeip_v6_cidrs(Some("fc00::/18"), &[], Some("fc00::/18"));
        assert!(keep_legacy.contains(&"2001:2::/48".to_string()));
        assert!(!keep_legacy.contains(&"fc00::/18".to_string()));
    }

    #[test]
    fn test_ebpf_policy_full_mode_omits_proxy_cidrs_and_keeps_direct_and_clients() {
        let mut store = RouterStoreData::empty_base();
        store.settings.proxy_mode = "ebpf".into();
        store.settings.selective_tproxy = false;
        store.settings.fakeip_enabled = true;
        store.settings.excluded_ips = vec!["10.200.1.50".into()];

        let big_subnets: Vec<String> = (0..2000u32)
            .map(|i| format!("198.51.{}.{}/32", (i >> 8) & 0xff, i & 0xff))
            .collect();
        store.sections.push(crate::store::RoutingSection {
            id: "big_proxy".into(),
            label: "Big Proxy".into(),
            enabled: true,
            action: "proxy".into(),
            user_subnets: big_subnets,
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "corp_direct".into(),
            label: "Corp Direct".into(),
            enabled: true,
            action: "direct".into(),
            user_subnets: vec!["192.168.50.0/24".into()],
            ..Default::default()
        });

        let pol = build_ebpf_policy_json(&store, true);
        assert_eq!(pol["mode"], "full");
        assert_eq!(
            pol["proxy_cidrs"]
                .as_array()
                .expect("proxy_cidrs array")
                .len(),
            0,
            "full mode must not populate proxy_cidrs with large destination CIDR lists"
        );
        let direct_cidrs = pol["direct_cidrs"].as_array().expect("direct_cidrs array");
        assert!(
            direct_cidrs.iter().any(|v| v == "192.168.50.0/24"),
            "direct_cidrs must remain intact in full mode: {pol}"
        );
        let clients = pol["clients"].as_array().expect("clients array");
        assert!(
            clients
                .iter()
                .any(|c| c["cidr"] == "10.200.1.50/32" && c["action"] == "direct"),
            "excluded_ips must remain in clients as direct in full mode: {pol}"
        );
    }

    #[test]
    fn test_ebpf_policy_excluded_ips_mac_resolution_and_ipv6_issue_813() {
        let mut store = RouterStoreData::empty_base();
        store.settings.proxy_mode = "ebpf".into();
        store.settings.selective_tproxy = true;
        store.settings.fakeip_enabled = true;
        store.settings.routing_strategy = "split".into();
        store.settings.excluded_ips = vec![
            "10.200.1.50".into(),
            "02:aa:bb:cc:dd:ee".into(),
            "02:ff:ff:ff:ff:ff".into(),
            "2001:db8::10".into(),
            "not-an-ip".into(),
        ];
        store.sections.push(crate::store::RoutingSection {
            id: "main".into(),
            label: "Main".into(),
            enabled: true,
            action: "proxy".into(),
            user_subnets: vec!["203.0.113.0/24".into()],
            ..Default::default()
        });

        let arp = "IP address       HW type     Flags       HW address            Mask     Device\n\
                   10.200.1.77      0x1         0x2         02:aa:bb:cc:dd:ee     *        br-lan\n";
        let leases = "";

        for ipv6_active in [true, false] {
            let pol = build_ebpf_policy_json_with_tables(&store, ipv6_active, Some((arp, leases)));
            assert_eq!(pol["mode"], "selective");
            let clients = pol["clients"].as_array().expect("clients array");
            assert!(
                clients
                    .iter()
                    .all(|c| !crate::store::is_mac_address(c["cidr"].as_str().unwrap_or(""))),
                "raw MAC must never appear in eBPF clients (ipv6_active={ipv6_active}): {clients:?}"
            );
            assert!(
                clients
                    .iter()
                    .any(|c| c["cidr"] == "10.200.1.50/32" && c["action"] == "direct"),
                "direct IPv4 exclusion missing (ipv6_active={ipv6_active}): {clients:?}"
            );
            assert!(
                clients
                    .iter()
                    .any(|c| c["cidr"] == "10.200.1.77/32" && c["action"] == "direct"),
                "resolved MAC IPv4 must be emitted as direct (ipv6_active={ipv6_active}): {clients:?}"
            );
            let has_v6 = clients
                .iter()
                .any(|c| c["cidr"] == "2001:db8::10/128" && c["action"] == "direct");
            assert_eq!(
                has_v6, ipv6_active,
                "IPv6 excluded client must respect ipv6_active={ipv6_active}: {clients:?}"
            );
            let proxy_cidrs = pol["proxy_cidrs"].as_array().expect("proxy_cidrs array");
            assert!(
                proxy_cidrs.iter().any(|v| v == "198.18.0.0/15")
                    && proxy_cidrs.iter().any(|v| v == "203.0.113.0/24"),
                "proxy_cidrs must be preserved (ipv6_active={ipv6_active}): {proxy_cidrs:?}"
            );
        }
        assert!(store_has_ebpf_mac_targets(&store));
    }

    #[test]
    fn test_ebpf_policy_clients_dedup_direct_overrides_proxy() {
        let mut store = RouterStoreData::empty_base();
        store.settings.proxy_mode = "ebpf".into();
        store.settings.selective_tproxy = false;
        store.settings.excluded_ips = vec![
            "10.200.1.50".into(),
            "10.200.1.50/32".into(),
            "02:aa:bb:cc:dd:ee".into(),
        ];
        store.sections.push(crate::store::RoutingSection {
            id: "lan_proxy".into(),
            label: "LAN Proxy".into(),
            enabled: true,
            action: "proxy".into(),
            fully_routed_ips: vec!["10.200.1.50/32".into(), "10.200.1.88".into()],
            source_macs: vec!["02:aa:bb:cc:dd:ee".into(), "02:11:22:33:44:55".into()],
            ..Default::default()
        });

        let leases = "1700000000 02:aa:bb:cc:dd:ee 10.200.1.77 phone *\n\
                      1700000000 02:11:22:33:44:55 10.200.1.99 laptop *\n";
        let pol = build_ebpf_policy_json_with_tables(&store, false, Some(("", leases)));
        let clients = pol["clients"].as_array().expect("clients array");

        let count_for = |cidr: &str| {
            clients
                .iter()
                .filter(|c| c["cidr"] == cidr)
                .collect::<Vec<_>>()
        };
        assert_eq!(count_for("10.200.1.50/32").len(), 1);
        assert_eq!(count_for("10.200.1.50/32")[0]["action"], "direct");
        assert_eq!(count_for("10.200.1.77/32").len(), 1);
        assert_eq!(count_for("10.200.1.77/32")[0]["action"], "direct");
        assert_eq!(count_for("10.200.1.88/32").len(), 1);
        assert_eq!(count_for("10.200.1.88/32")[0]["action"], "proxy");
        assert_eq!(count_for("10.200.1.99/32").len(), 1);
        assert_eq!(count_for("10.200.1.99/32")[0]["action"], "proxy");
    }

    #[test]
    fn test_ebpf_policy_expands_non_cidr_ranges_issue_864() {
        let mut store = RouterStoreData::empty_base();
        store.settings.proxy_mode = "ebpf".into();
        store.settings.selective_tproxy = true;
        store.settings.fakeip_enabled = true;

        store.sections.push(crate::store::RoutingSection {
            id: "cf_proxy".into(),
            label: "CF Proxy".into(),
            enabled: true,
            action: "proxy".into(),
            user_subnets: vec![
                "104.16.0.0-104.27.255.255".into(),
                "172.64.0.0/13".into(),
                "2001:db8::-2001:db8::2".into(),
            ],
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "cf_direct".into(),
            label: "CF Direct".into(),
            enabled: true,
            action: "direct".into(),
            user_subnets: vec!["192.168.50.0-192.168.52.255".into()],
            ..Default::default()
        });

        let pol = build_ebpf_policy_json(&store, true);
        assert_eq!(pol["mode"], "selective");
        let proxy_cidrs = pol["proxy_cidrs"].as_array().expect("proxy_cidrs array");
        assert!(
            proxy_cidrs
                .iter()
                .all(|v| !v.as_str().unwrap_or("").contains('-')),
            "proxy_cidrs must not contain raw start-end ranges: {proxy_cidrs:?}"
        );
        assert!(
            proxy_cidrs.iter().any(|v| v == "104.16.0.0/13"),
            "{proxy_cidrs:?}"
        );
        assert!(
            proxy_cidrs.iter().any(|v| v == "104.24.0.0/14"),
            "{proxy_cidrs:?}"
        );
        assert!(
            proxy_cidrs.iter().any(|v| v == "172.64.0.0/13"),
            "{proxy_cidrs:?}"
        );
        assert!(
            proxy_cidrs.iter().any(|v| v == "2001:db8::/127"),
            "{proxy_cidrs:?}"
        );
        assert!(
            proxy_cidrs.iter().any(|v| v == "2001:db8::2/128"),
            "{proxy_cidrs:?}"
        );

        let direct_cidrs = pol["direct_cidrs"].as_array().expect("direct_cidrs array");
        assert!(
            direct_cidrs
                .iter()
                .all(|v| !v.as_str().unwrap_or("").contains('-')),
            "direct_cidrs must not contain raw start-end ranges: {direct_cidrs:?}"
        );
        assert!(
            direct_cidrs.iter().any(|v| v == "192.168.50.0/23"),
            "{direct_cidrs:?}"
        );
        assert!(
            direct_cidrs.iter().any(|v| v == "192.168.52.0/24"),
            "{direct_cidrs:?}"
        );
    }

    #[test]
    fn p2p_ports_bypass_in_nftables_respects_fakeip_and_block_policy() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.proxy_mode = "tproxy".into();
        store.settings.fakeip_enabled = true;
        store.settings.isolate_p2p = true;
        store.settings.bittorrent_policy = "direct".into();
        store.settings.p2p_ports = "tcp:51413,udp:51413,tcp:50000-50250,udp:50000-50250".into();

        let nft = compile_nftables_ruleset_with_wan6(&store, false, &[]);
        assert!(
            nft.contains(
                "ip daddr != 198.18.0.0/15 tcp dport { 51413, 50000-50250 } return comment \"tachyon-p2p-ports-bypass\""
            ),
            "expected TCP p2p_ports bypass rule in nftables:\n{nft}"
        );
        assert!(
            nft.contains(
                "ip daddr != 198.18.0.0/15 udp dport { 51413, 50000-50250 } return comment \"tachyon-p2p-ports-bypass\""
            ),
            "expected UDP p2p_ports bypass rule in nftables:\n{nft}"
        );

        // When BitTorrent policy is `block`, traffic must reach core to be rejected, not bypass.
        store.settings.bittorrent_policy = "block".into();
        let nft_block = compile_nftables_ruleset_with_wan6(&store, false, &[]);
        assert!(
            !nft_block.contains("tachyon-p2p-ports-bypass"),
            "bittorrent_policy=block must not bypass p2p_ports in nftables"
        );

        // Fallback reason must clearly report why selective_tproxy yielded to full mode.
        store.settings.selective_tproxy = true;
        store.sections.push(crate::store::RoutingSection {
            id: "all_vpn".into(),
            enabled: true,
            action: "proxy".into(),
            match_all: true,
            ..Default::default()
        });
        let reason = selective_tproxy_fallback_reason(&store, false)
            .expect("match_all proxy section must explain selective_tproxy fallback");
        assert!(reason.contains("all_vpn"));
    }

    #[test]
    fn tun_firewall_sync_forwards_extra_source_network_zones_and_cleans_up() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.proxy_mode = "tun".into();
        store.settings.tun_interface = "tun0".into();
        store.settings.source_network_interfaces = vec!["br-lan".into(), "wg0".into()];

        let uci_with_wg = "\
firewall.cfg01=zone
firewall.cfg01.name='lan'
firewall.cfg01.network='lan'
firewall.cfg02=zone
firewall.cfg02.name='wg'
firewall.cfg02.network='wg0'
firewall.cfg03=zone
firewall.cfg03.name='wan'
firewall.cfg03.network='wan'
";
        let cmds = build_firewall_sync_commands(&store, uci_with_wg);
        assert!(
            cmds.iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_src_wg_tun=forwarding"])
        );
        assert!(
            cmds.iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_src_wg_tun.src=wg"])
        );
        assert!(
            cmds.iter()
                .any(|c| c == &vec!["set", "firewall.tachyon_src_wg_tun.dest=tachyon"])
        );

        // Leaving TUN mode cleans up extra source zone forwarding too.
        store.settings.proxy_mode = "tproxy".into();
        let uci_existing_fwd = format!(
            "{uci_with_wg}firewall.tachyon_src_wg_tun=forwarding\nfirewall.tachyon_src_wg_tun.src='wg'\nfirewall.tachyon_src_wg_tun.dest='tachyon'\n"
        );
        let cleanup_cmds = build_firewall_sync_commands(&store, &uci_existing_fwd);
        assert!(
            cleanup_cmds
                .iter()
                .any(|c| c == &vec!["delete", "firewall.tachyon_src_wg_tun"])
        );
    }

    #[test]
    fn test_collect_unscoped_section_cidrs_ignores_policy_scoped() {
        let mut store = RouterStoreData::empty_base();
        store.conditions.push(crate::store::TrafficCondition {
            id: "cond_policy".into(),
            enabled: true,
            source_policies: vec!["Policy1".into()],
            user_subnets: vec!["203.0.113.0/24".into()],
            ..Default::default()
        });
        let sec = crate::store::RoutingSection {
            id: "sec".into(),
            enabled: true,
            condition_refs: vec!["cond_policy".into()],
            ..Default::default()
        };
        let cond_map: HashMap<&str, &crate::store::TrafficCondition> = store
            .conditions
            .iter()
            .map(|c| (c.id.as_str(), c))
            .collect();

        let cidrs = collect_unscoped_section_cidrs(&sec, &cond_map);
        assert!(
            !cidrs.contains(&"203.0.113.0/24"),
            "policy-scoped condition must not promote user_subnets to unscoped CIDRs: {cidrs:?}"
        );
    }

    #[test]
    fn test_selective_tproxy_skips_fail_closed_policy_condition() {
        let mut store = RouterStoreData::empty_base();
        store.sections = vec![crate::store::RoutingSection {
            id: "Proxy".into(),
            enabled: true,
            action: "proxy".into(),
            connection_type: "proxy".into(),
            condition_refs: vec!["cond_policy".into()],
            ..Default::default()
        }];
        store.conditions = vec![crate::store::TrafficCondition {
            id: "cond_policy".into(),
            enabled: true,
            source_policies: vec!["Ghost".into()],
            unresolved_source_policies: vec!["Ghost".into()],
            source_macs: vec!["AA:BB:CC:DD:EE:FF".into()],
            user_subnets: vec!["203.0.113.0/24".into()],
            ..Default::default()
        }];

        let targets = collect_selective_tproxy_targets_with_ipv6(&store, false);
        assert!(
            !targets.src_macs.iter().any(|m| m == "aa:bb:cc:dd:ee:ff"),
            "fail-closed policy condition must not emit src_macs: {:?}",
            targets.src_macs
        );
        assert!(
            !targets.dst_v4.iter().any(|d| d == "203.0.113.0/24"),
            "fail-closed policy condition must not emit dst CIDRs: {:?}",
            targets.dst_v4
        );
    }

    #[test]
    fn test_ebpf_selective_emits_discord_voice_scoped_prerouting_issue_850() {
        let mut store = RouterStoreData::empty_base();
        store.settings.proxy_mode = "ebpf".into();
        store.settings.selective_tproxy = true;
        store.settings.fakeip_enabled = true;
        store.settings.enable_ipv6 = true;
        store.settings.ipv6_mode = "on".into();
        store.sections.push(crate::store::RoutingSection {
            id: "sec_discord".into(),
            enabled: true,
            action: "proxy".into(),
            connection_type: "proxy".into(),
            community_lists: vec!["discord".into()],
            community_subnets: true,
            ..Default::default()
        });

        let guard =
            compile_tun_guard_ruleset_with_wan6(&store, true, &[]).expect("ebpf guard ruleset");
        assert!(
            guard.contains("chain ebpf_selective_scoped_prerouting {"),
            "ebpf selective mode must emit scoped prerouting chain for Discord voice UDP:\n{guard}"
        );
        assert!(
            guard.contains("meta mark & 0x20000000 == 0x20000000 return"),
            "already eBPF-marked packets must bypass scoped prerouting:\n{guard}"
        );
        let voice_v4_lit = crate::config_gen::DEFAULT_DISCORD_VOICE_SUBNETS_V4.join(", ");
        assert!(
            guard.contains(&format!(
                "ip daddr {{ {voice_v4_lit} }} udp dport {{ 5000-5020, 3478, 19294-19344, 50000-65535 }} tproxy ip to 127.0.0.1:1602"
            )),
            "Discord voice UDP rule must be emitted in ebpf selective mode:\n{guard}"
        );
        assert!(
            guard.contains("ip6 daddr { 2606:4700::/32 } udp dport { 5000-5020, 3478, 19294-19344, 50000-65535 } tproxy ip6 to [::1]:1602"),
            "IPv6 Discord voice UDP rule must be emitted in ebpf selective mode:\n{guard}"
        );
    }

    #[test]
    fn test_tproxy_game_console_optimizer_keeps_discord_voice_proxied() {
        let mut store = RouterStoreData::empty_base();
        store.settings.proxy_mode = "tproxy".into();
        store.settings.fakeip_enabled = true;
        store.settings.game_console_optimizer = true;
        store.settings.game_console_ips = vec!["192.168.1.55".into()];
        store.sections.push(crate::store::RoutingSection {
            id: "sec_discord".into(),
            enabled: true,
            action: "proxy".into(),
            connection_type: "proxy".into(),
            community_lists: vec!["discord".into()],
            community_subnets: true,
            ..Default::default()
        });

        let nft = compile_nftables_ruleset_with_wan6(&store, false, &[]);
        assert!(
            nft.contains("chain console_discord_voice_tproxy {"),
            "expected dedicated console Discord voice chain:\n{nft}"
        );
        let mut expected_console_v4: Vec<&str> =
            crate::config_gen::DEFAULT_DISCORD_VOICE_SUBNETS_V4
                .iter()
                .chain(crate::config_gen::DISCORD_DEDICATED_SUBNETS.iter())
                .copied()
                .collect();
        expected_console_v4.sort();
        expected_console_v4.dedup();
        let expected_console_lit = expected_console_v4.join(", ");
        assert!(
            nft.contains(&format!(
                "ip saddr {{ 192.168.1.55 }} ip daddr {{ {expected_console_lit} }} udp dport {{ 5000-5020, 3478, 19294-19344, 50000-65535 }} tproxy ip to 127.0.0.1:1602"
            )),
            "expected console-scoped Discord voice tproxy rule:\n{nft}"
        );
        let pre_start = nft.find("chain prerouting {").expect("prerouting");
        let pre = &nft[pre_start..];
        let discord_pos = pre
            .find("jump console_discord_voice_tproxy")
            .expect("jump console_discord_voice_tproxy");
        let console_pos = pre
            .find("ip saddr 192.168.1.55 ip daddr != 198.18.0.0/15 meta l4proto udp return comment \"tachyon-game-console-udp\"")
            .expect("console udp bypass rule");
        assert!(
            discord_pos < console_pos,
            "Discord voice UDP jump must precede game console UDP direct bypass:\n{pre}"
        );
    }

    #[test]
    fn test_select_preferred_ip_bin_bypasses_busybox_clobbered_sbin_ip() {
        // OpenWrt 25.12 + busybox 1.37.0-r8: /sbin/ip points to busybox while /usr/libexec/ip-full exists.
        let picked = select_preferred_ip_bin(
            |p| matches!(p, "/sbin/ip" | "/usr/libexec/ip-full"),
            |p| p == "/sbin/ip",
        );
        assert_eq!(picked, "/usr/libexec/ip-full");

        // Detection flags the clobbered /sbin/ip symlink with the exact real binary path.
        assert_eq!(
            detect_busybox_clobbered_ip_symlink_with(
                |p| matches!(p, "/sbin/ip" | "/usr/libexec/ip-full"),
                |p| p == "/sbin/ip",
            ),
            Some(("/sbin/ip", "/usr/libexec/ip-full"))
        );

        // Healthy /sbin/ip -> /usr/libexec/ip-full does not trigger the clobbered warning.
        assert_eq!(
            detect_busybox_clobbered_ip_symlink_with(
                |p| matches!(p, "/sbin/ip" | "/usr/libexec/ip-full"),
                |_| false,
            ),
            None
        );

        // Falls back to ip-tiny when ip-full is absent.
        assert_eq!(
            select_preferred_ip_bin(
                |p| matches!(p, "/sbin/ip" | "/usr/libexec/ip-tiny"),
                |p| p == "/sbin/ip",
            ),
            "/usr/libexec/ip-tiny"
        );

        // Falls back to non-busybox /opt/sbin/ip on Entware.
        assert_eq!(
            select_preferred_ip_bin(
                |p| matches!(p, "/sbin/ip" | "/opt/sbin/ip"),
                |p| p == "/sbin/ip",
            ),
            "/opt/sbin/ip"
        );

        // Falls back to PATH "ip" when only BusyBox or nothing is present.
        assert_eq!(
            select_preferred_ip_bin(|p| p == "/sbin/ip", |p| p == "/sbin/ip"),
            "ip"
        );
    }

    #[test]
    fn test_webrtc_stun_exceptions_derpmap_and_counters() {
        let derp_json = r#"{
            "Regions": {
                "1": {
                    "Nodes": [
                        {"Name": "1a", "IPv4": "198.51.100.1", "IPv6": "2001:db8::1", "STUNPort": 3478},
                        {"Name": "1b", "IPv4": "198.51.100.2", "STUNOnly": true, "STUNPort": 3479}
                    ]
                }
            }
        }"#;
        let cache = parse_tailscale_derpmap_json(derp_json, 1700000000).expect("parse derpmap");
        assert_eq!(cache.ipv4, vec!["198.51.100.1", "198.51.100.2"]);
        assert_eq!(cache.ipv6, vec!["2001:db8::1"]);
        assert_eq!(cache.stun_ports, vec![3478, 3479]);

        let excs = vec![
            crate::store::WebrtcStunException {
                id: "ts_pc".into(),
                enabled: true,
                label: "PC Tailscale".into(),
                source: "192.168.1.50".into(),
                target_mode: "tailscale_derp".into(),
                target_cidrs: Vec::new(),
                udp_ports: vec![3478],
            },
            crate::store::WebrtcStunException {
                id: "mac_game".into(),
                enabled: true,
                label: "Console".into(),
                source: "aa:bb:cc:dd:ee:ff".into(),
                target_mode: "cidr".into(),
                target_cidrs: vec!["203.0.113.10".into(), "2001:db8:2::/48".into()],
                udp_ports: vec![3478, 19302],
            },
        ];

        // With DERP cache present, rules appear BEFORE reject.
        let mut out = String::new();
        append_webrtc_filter_chain(&mut out, &[], "", &excs, Some(&cache), true);
        let exc_pos = out
            .find("tachyon-webrtc-stun-exc:ts_pc")
            .expect("ts_pc rule");
        let rej_pos = out
            .find("udp dport { 3478, 5349, 19302 } reject")
            .expect("reject rule");
        assert!(exc_pos < rej_pos, "exception must precede reject:\n{out}");
        assert!(out.contains("ip saddr 192.168.1.50 ip daddr { 198.51.100.1, 198.51.100.2 } udp dport { 3478, 3479 } counter return comment \"tachyon-webrtc-stun-exc:ts_pc\""));
        assert!(out.contains("ether saddr aa:bb:cc:dd:ee:ff ip daddr 203.0.113.10 udp dport { 3478, 19302 } counter return comment \"tachyon-webrtc-stun-exc:mac_game\""));
        assert!(out.contains("ether saddr aa:bb:cc:dd:ee:ff ip6 daddr 2001:db8:2::/48 udp dport { 3478, 19302 } counter return comment \"tachyon-webrtc-stun-exc:mac_game\""));

        // Fail-closed: missing DERP cache emits no ts_pc rule.
        let mut out_closed = String::new();
        append_webrtc_filter_chain(&mut out_closed, &[], "", &excs, None, true);
        assert!(!out_closed.contains("tachyon-webrtc-stun-exc:ts_pc"));
        assert!(out_closed.contains("tachyon-webrtc-stun-exc:mac_game"));

        // Counter parser
        let nft_sample = "        ip saddr 192.168.1.50 ip daddr { 198.51.100.1 } udp dport 3478 counter packets 42 bytes 3612 return comment \"tachyon-webrtc-stun-exc:ts_pc\"\n";
        let counters = parse_webrtc_stun_exception_counters(nft_sample);
        assert_eq!(counters.get("ts_pc"), Some(&(42, 3612)));
    }

    #[test]
    fn test_issue_907_block_section_client_ip_and_subnets_intercepted_in_selective_tproxy_ebpf_and_source_dns()
     {
        let mut store = RouterStoreData::empty_base();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.selective_tproxy = true;
        store.settings.fakeip_enabled = true;
        store.settings.dns_intercept_all = false;
        store.settings.dns_intercept_all_mode = "auto".to_string();
        store.conditions.push(crate::store::TrafficCondition {
            id: "cond_ps5_block".to_string(),
            enabled: true,
            client_ips: vec!["192.168.1.200/32".to_string()],
            user_domains: vec!["ps5.update.playstation.net".to_string()],
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "sec_block_ps5".to_string(),
            enabled: true,
            action: "block".to_string(),
            connection_type: "block".to_string(),
            condition_refs: vec!["cond_ps5_block".to_string()],
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "sec_block_subnet".to_string(),
            enabled: true,
            action: "block".to_string(),
            connection_type: "block".to_string(),
            user_subnets: vec!["203.0.113.0/24".to_string()],
            ..Default::default()
        });

        assert!(
            selective_tproxy_active(&store),
            "per-client/subnet block sections must preserve selective_tproxy for the rest of LAN"
        );
        let targets = collect_selective_tproxy_targets_with_ipv6(&store, false);
        assert!(
            targets.src_v4.iter().any(|s| s == "192.168.1.200/32"),
            "block condition client IP must enter selective src_v4: {:?}",
            targets.src_v4
        );
        assert!(
            targets.dst_v4.iter().any(|s| s == "203.0.113.0/24"),
            "block user_subnets must enter selective dst_v4: {:?}",
            targets.dst_v4
        );

        let nft = compile_nftables_ruleset_with_wan6(&store, false, &[]);
        assert!(
            nft.contains("ip saddr { 192.168.1.200/32 } meta l4proto { tcp, udp } tproxy ip to 127.0.0.1:1602"),
            "selective TProxy must intercept blocked client IP: {nft}"
        );
        assert!(
            nft.contains(
                "ip daddr { 203.0.113.0/24 } meta l4proto { tcp, udp } tproxy ip to 127.0.0.1:1602"
            ),
            "selective TProxy must intercept blocked destination subnet: {nft}"
        );
        assert!(
            nft.contains("ip saddr { 192.168.1.200/32 } tcp dport 53 redirect to :1603 comment \"tachyon-source-dns-intercept\""),
            "client-scoped FakeIP block section must redirect TCP DNS to source-dns-in: {nft}"
        );
        assert!(
            nft.contains("ip saddr { 192.168.1.200/32 } udp dport 53 redirect to :1603 comment \"tachyon-source-dns-intercept\""),
            "client-scoped FakeIP block section must redirect UDP DNS to source-dns-in: {nft}"
        );

        store.settings.proxy_mode = "ebpf".to_string();
        store.settings.dont_touch_dhcp = true;
        let ebpf_policy = build_ebpf_policy_json(&store, false);
        let clients = ebpf_policy["clients"]
            .as_array()
            .expect("ebpf policy clients");
        assert!(
            clients
                .iter()
                .any(|c| c["cidr"] == "192.168.1.200/32" && c["action"] == "proxy"),
            "eBPF policy must intercept blocked client IP: {ebpf_policy}"
        );
        let dscp = ebpf_policy["dscp_rules"]
            .as_array()
            .expect("ebpf policy dscp_rules");
        assert!(
            dscp.iter()
                .any(|r| r["port"] == 53 && r["action"] == "direct"),
            "eBPF policy must keep port 53 direct when source-dns-in is active: {ebpf_policy}"
        );

        // Domain-only block section (e.g. AdBlock) must stay FakeIP-only without extra src/dst rules.
        let mut adblock_store = RouterStoreData::empty_base();
        adblock_store.settings.proxy_mode = "tproxy".to_string();
        adblock_store.settings.selective_tproxy = true;
        adblock_store.settings.fakeip_enabled = true;
        adblock_store.settings.dns_intercept_all = false;
        adblock_store.settings.dns_intercept_all_mode = "auto".to_string();
        adblock_store.sections.push(crate::store::RoutingSection {
            id: "sec_adblock".to_string(),
            enabled: true,
            action: "block".to_string(),
            connection_type: "block".to_string(),
            user_domains: vec!["ads.example.com".to_string()],
            ..Default::default()
        });
        assert!(selective_tproxy_active(&adblock_store));
        let ad_targets = collect_selective_tproxy_targets_with_ipv6(&adblock_store, false);
        assert!(ad_targets.src_v4.is_empty());
        assert!(ad_targets.dst_v4.is_empty());
        let ad_nft = compile_nftables_ruleset_with_wan6(&adblock_store, false, &[]);
        assert!(
            !ad_nft.contains("tachyon-source-dns-intercept"),
            "domain-only block section must not emit source-dns redirect: {ad_nft}"
        );
    }

    #[test]
    fn test_selective_full_intercept_clients_and_excluded_precedence() {
        let mut store = RouterStoreData::empty_base();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.selective_tproxy = true;
        store.settings.excluded_ips = vec!["192.168.1.99".to_string()];
        store.settings.selective_full_intercept_clients = vec![
            "192.168.1.50".to_string(),
            "192.168.1.99".to_string(),
            "aa:bb:cc:dd:ee:11".to_string(),
        ];

        assert!(selective_tproxy_active(&store));
        assert!(store_has_ebpf_mac_targets(&store));

        let targets = collect_selective_tproxy_targets_with_ipv6(&store, false);
        assert!(targets.src_v4.iter().any(|s| s == "192.168.1.50"));
        assert!(!targets.src_v4.iter().any(|s| s == "192.168.1.99"));
        assert!(
            targets
                .src_macs
                .iter()
                .any(|m| m.eq_ignore_ascii_case("aa:bb:cc:dd:ee:11"))
        );

        let nft = compile_nftables_ruleset_with_wan6(&store, false, &[]);
        assert!(nft.contains("192.168.1.50"));
        assert!(nft.contains("aa:bb:cc:dd:ee:11"));

        store.settings.proxy_mode = "ebpf".to_string();
        let ebpf = build_ebpf_policy_json(&store, false);
        let clients = ebpf["clients"].as_array().expect("ebpf clients");
        assert!(
            clients
                .iter()
                .any(|c| c["cidr"] == "192.168.1.50/32" && c["action"] == "proxy")
        );
        assert!(
            clients
                .iter()
                .any(|c| c["cidr"] == "192.168.1.99/32" && c["action"] == "direct")
        );
    }

    #[test]
    fn test_smart_detect_plus_tcp_ports_and_user_port_rules_scoping() {
        let mut store = RouterStoreData::empty_base();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.selective_tproxy = true;
        store.settings.smart_detect = true;
        store.settings.smart_detect_mode = "plus".to_string();
        store.settings.smart_detect_tcp_ports_enabled = true;
        store.settings.smart_detect_tcp_ports = vec![22, 80, 443, 53, 853, 2222];
        store.sections.push(crate::store::RoutingSection {
            id: "main".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            user_port_rules: vec!["203.0.113.10:22".to_string()],
            ..Default::default()
        });

        let nft = compile_nftables_ruleset_with_wan6(&store, false, &[]);
        assert!(nft.contains("tcp dport { 80, 443, 22, 2222 }"));
        assert!(nft.contains("ip daddr { 203.0.113.10/32 } tcp dport { 22 }"));

        store.settings.proxy_mode = "ebpf".to_string();
        let ebpf = build_ebpf_policy_json(&store, false);
        let rules = ebpf["dscp_rules"].as_array().expect("dscp_rules");
        assert!(
            rules
                .iter()
                .any(|r| r["protocol"] == "tcp" && r["port"] == 22 && r["action"] == "proxy")
        );
        assert!(
            rules
                .iter()
                .any(|r| r["protocol"] == "tcp" && r["port"] == 2222 && r["action"] == "proxy")
        );
    }
}
