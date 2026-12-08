//! Universal `iptables` + `ipset` network stack driver for Entware targets
//! (Keenetic NDMS, Asuswrt-Merlin, Padavan, and generic Linux/Entware routers).
//!
//! - Uses atomic `ipset restore -!` staging (`<set>_tmp` -> `swap` -> `destroy`) to prevent
//!   traffic gaps and memory spikes on 128-256 MiB routers.
//! - Uses `iptables-restore --noflush` / `ip6tables-restore --noflush` with dedicated
//!   `TACHYON_*` chains so firmware-owned chains (NDM / Merlin / Padavan) remain untouched.
//! - Manages jump hooks idempotently (`-C ... || -I ... 1`) and cleans all chains, sets,
//!   and policy routing rules cleanly on teardown.

use std::fmt::Write as _;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::net_stack::{
    BYPASS_FWMARK, DIRECT_PROBE_SKGID, FPTN_TUNNEL_BYPASS_MARK, ROUTER_TPROXY_FWMARK,
    ROUTER_TPROXY_FWMARK_MASKED, TAILSCALE_DAEMON_BYPASS_MARK, TPROXY_FWMARK, TPROXY_FWMARK_MASKED,
    TPROXY_PORT, TPROXY_ROUTE_TABLE, TPROXY_RULE_PRIO_LAN, TPROXY_RULE_PRIO_LO,
    TPROXY_RULE_PRIO_ROUTER, TPROXY6_LISTEN_ADDR, cleanup_policy_rules, cleanup_policy_rules_for,
    collect_bypass_macs, collect_managed_lan_ifaces, collect_parental_blocked_macs,
    collect_proxy_udp_ports, collect_tailscale_bypass_ifaces, direct_fallback_veto,
    embedded_tailscale_enabled, ensure_bridge_netfilter_disabled, has_source_aware_dns,
    kill_switch_source_interfaces, native_tailscale_enabled, run_checked_ip,
    run_status_with_timeout, sanitize_iface_name, try_modprobe_quiet,
};
#[cfg(feature = "parental")]
use crate::net_stack::{
    collect_router_admin_ports, format_guest_allowed_ports, guest_mode_has_active_rules,
    is_guest_mode_zero_trust, parse_guest_device_buckets,
};
use crate::store::RouterStoreData;

pub const IPSET_LOCAL_V4: &str = "tachyon_local_v4";
pub const IPSET_EXCL_SRC_V4: &str = "tachyon_excl_src_v4";
pub const IPSET_EXCL_MAC: &str = "tachyon_excl_mac";
pub const IPSET_LOCAL_V6: &str = "tachyon_local_v6";
pub const IPSET_EXCL_SRC_V6: &str = "tachyon_excl_src_v6";

const IPTABLES_BIN_CANDIDATES: &[&str] = &[
    "/usr/sbin/iptables",
    "/sbin/iptables",
    "/opt/sbin/iptables-legacy",
    "/opt/sbin/iptables",
    "/opt/bin/iptables",
];
const IP6TABLES_BIN_CANDIDATES: &[&str] = &[
    "/usr/sbin/ip6tables",
    "/sbin/ip6tables",
    "/opt/sbin/ip6tables-legacy",
    "/opt/sbin/ip6tables",
    "/opt/bin/ip6tables",
];
const IPTABLES_RESTORE_CANDIDATES: &[&str] = &[
    "/usr/sbin/iptables-restore",
    "/sbin/iptables-restore",
    "/opt/sbin/iptables-legacy-restore",
    "/opt/sbin/iptables-restore",
    "/opt/bin/iptables-restore",
];
const IP6TABLES_RESTORE_CANDIDATES: &[&str] = &[
    "/usr/sbin/ip6tables-restore",
    "/sbin/ip6tables-restore",
    "/opt/sbin/ip6tables-legacy-restore",
    "/opt/sbin/ip6tables-restore",
    "/opt/bin/ip6tables-restore",
];
const IPSET_BIN_CANDIDATES: &[&str] = &[
    "/usr/sbin/ipset",
    "/sbin/ipset",
    "/opt/sbin/ipset",
    "/opt/bin/ipset",
];

const LOCAL_CIDRS_V4: &[&str] = &[
    "0.0.0.0/8",
    "10.0.0.0/8",
    "100.64.0.0/10",
    "127.0.0.0/8",
    "169.254.0.0/16",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "224.0.0.0/4",
    "240.0.0.0/4",
];
const LOCAL_CIDRS_V6: &[&str] = &[
    "::1/128",
    "64:ff9b::/96",
    "100::/64",
    "2001:db8::/32",
    "fc00::/7",
    "fe80::/10",
    "ff00::/8",
];

const DOH_IPS_V4: &[&str] = &["1.1.1.1", "1.0.0.1", "8.8.8.8", "8.8.4.4", "9.9.9.9"];
const DOH_IPS_V6: &[&str] = &[
    "2606:4700:4700::1111",
    "2606:4700:4700::1001",
    "2001:4860:4860::8888",
    "2001:4860:4860::8844",
    "2620:fe::fe",
    "2620:fe::9",
];

const CMD_TIMEOUT: Duration = Duration::from_secs(8);

/// Detected kernel and userspace networking capabilities on Entware routers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntwareNetCaps {
    pub has_iptables: bool,
    pub has_ip6tables: bool,
    pub has_iptables_restore: bool,
    pub has_ipset: bool,
    pub has_tproxy: bool,
    pub has_socket_match: bool,
    pub has_tun: bool,
    pub has_owner: bool,
    pub has_addrtype: bool,
    pub has_conntrack: bool,
    pub has_multiport: bool,
    pub has_mac: bool,
    pub has_set: bool,
    pub has_limit: bool,
    pub has_reject: bool,
    pub has_redirect: bool,
    pub has_masquerade: bool,
    pub iptables_bin: Option<String>,
    pub ip6tables_bin: Option<String>,
    pub iptables_restore_bin: Option<String>,
    pub ip6tables_restore_bin: Option<String>,
}

impl EntwareNetCaps {
    /// Full capability set used for deterministic preview rendering and legacy helpers.
    pub fn full_for_preview() -> Self {
        Self {
            has_iptables: true,
            has_ip6tables: true,
            has_iptables_restore: true,
            has_ipset: true,
            has_tproxy: true,
            has_socket_match: true,
            has_tun: true,
            has_owner: true,
            has_addrtype: true,
            has_conntrack: true,
            has_multiport: true,
            has_mac: true,
            has_set: true,
            has_limit: true,
            has_reject: true,
            has_redirect: true,
            has_masquerade: true,
            iptables_bin: None,
            ip6tables_bin: None,
            iptables_restore_bin: None,
            ip6tables_restore_bin: None,
        }
    }
}

/// Select the first existing binary from `candidates` in strict preference order.
pub fn select_preferred_bin(candidates: &[&str], exists: impl Fn(&str) -> bool) -> Option<String> {
    candidates
        .iter()
        .find(|&&p| exists(p))
        .map(|&p| p.to_string())
}

/// Select a matched `(iptables, iptables-restore)` binary pair from the same backend/directory
/// so system firmware `iptables` is never mixed with Entware `iptables-restore`.
pub fn select_preferred_bin_pair(
    pairs: &[(&str, &str)],
    exists: impl Fn(&str) -> bool,
) -> Option<(String, String)> {
    pairs
        .iter()
        .find(|(bin, restore)| exists(bin) && exists(restore))
        .map(|(bin, restore)| ((*bin).to_string(), (*restore).to_string()))
}

const IPTABLES_PAIR_CANDIDATES: &[(&str, &str)] = &[
    (
        "/opt/sbin/iptables-legacy",
        "/opt/sbin/iptables-legacy-restore",
    ),
    (
        "/usr/sbin/iptables-legacy",
        "/usr/sbin/iptables-legacy-restore",
    ),
    ("/sbin/iptables-legacy", "/sbin/iptables-legacy-restore"),
    ("/usr/sbin/iptables", "/usr/sbin/iptables-restore"),
    ("/sbin/iptables", "/sbin/iptables-restore"),
    ("/opt/sbin/iptables", "/opt/sbin/iptables-restore"),
    ("/opt/bin/iptables", "/opt/bin/iptables-restore"),
];
const IP6TABLES_PAIR_CANDIDATES: &[(&str, &str)] = &[
    (
        "/opt/sbin/ip6tables-legacy",
        "/opt/sbin/ip6tables-legacy-restore",
    ),
    (
        "/usr/sbin/ip6tables-legacy",
        "/usr/sbin/ip6tables-legacy-restore",
    ),
    ("/sbin/ip6tables-legacy", "/sbin/ip6tables-legacy-restore"),
    ("/usr/sbin/ip6tables", "/usr/sbin/ip6tables-restore"),
    ("/sbin/ip6tables", "/sbin/ip6tables-restore"),
    ("/opt/sbin/ip6tables", "/opt/sbin/ip6tables-restore"),
    ("/opt/bin/ip6tables", "/opt/bin/ip6tables-restore"),
];

fn find_bin_with_path_fallback(candidates: &[&str], fallback_name: &str) -> Option<String> {
    if let Some(found) = select_preferred_bin(candidates, |p| Path::new(p).is_file()) {
        return Some(found);
    }
    if let Ok(path_env) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_env) {
            let full = dir.join(fallback_name);
            if full.is_file() {
                return Some(full.to_string_lossy().into_owned());
            }
        }
    }
    None
}

fn select_iptables_pair(is_v6: bool) -> (Option<String>, Option<String>) {
    let pairs = if is_v6 {
        IP6TABLES_PAIR_CANDIDATES
    } else {
        IPTABLES_PAIR_CANDIDATES
    };
    if let Some((b, r)) = select_preferred_bin_pair(pairs, |p| Path::new(p).is_file()) {
        return (Some(b), Some(r));
    }
    let (bin_cands, res_cands, bin_fb, res_fb) = if is_v6 {
        (
            IP6TABLES_BIN_CANDIDATES,
            IP6TABLES_RESTORE_CANDIDATES,
            "ip6tables",
            "ip6tables-restore",
        )
    } else {
        (
            IPTABLES_BIN_CANDIDATES,
            IPTABLES_RESTORE_CANDIDATES,
            "iptables",
            "iptables-restore",
        )
    };
    (
        find_bin_with_path_fallback(bin_cands, bin_fb),
        find_bin_with_path_fallback(res_cands, res_fb),
    )
}

fn proc_table_contains_token(raw: &str, token: &str) -> bool {
    raw.lines().any(|line| line.trim() == token)
}

/// Pure capability parser over explicit filesystem/proc probe inputs.
#[allow(clippy::too_many_arguments)]
pub fn parse_entware_net_caps_from_signals(
    iptables_bin: Option<String>,
    ip6tables_bin: Option<String>,
    has_iptables_restore: bool,
    has_ipset: bool,
    targets_raw: &str,
    matches_raw: &str,
    has_tun: bool,
) -> EntwareNetCaps {
    let has_matches_data = !matches_raw.trim().is_empty();
    let has_targets_data = !targets_raw.trim().is_empty();
    let match_or = |tok: &str, default_if_empty: bool| -> bool {
        if has_matches_data {
            proc_table_contains_token(matches_raw, tok)
        } else {
            default_if_empty
        }
    };
    let target_or = |tok: &str, default_if_empty: bool| -> bool {
        if has_targets_data {
            proc_table_contains_token(targets_raw, tok)
        } else {
            default_if_empty
        }
    };
    EntwareNetCaps {
        has_iptables: iptables_bin.is_some(),
        has_ip6tables: ip6tables_bin.is_some(),
        has_iptables_restore,
        has_ipset,
        has_tproxy: proc_table_contains_token(targets_raw, "TPROXY"),
        has_socket_match: proc_table_contains_token(matches_raw, "socket"),
        has_tun,
        has_owner: match_or("owner", false),
        has_addrtype: match_or("addrtype", false),
        has_conntrack: match_or("conntrack", false),
        has_multiport: match_or("multiport", false),
        has_mac: match_or("mac", false),
        has_set: match_or("set", has_ipset),
        has_limit: match_or("limit", false),
        has_reject: target_or("REJECT", false),
        has_redirect: target_or("REDIRECT", false),
        has_masquerade: target_or("MASQUERADE", false),
        iptables_bin,
        ip6tables_bin,
        iptables_restore_bin: None,
        ip6tables_restore_bin: None,
    }
}

#[cfg(target_os = "linux")]
fn probe_xtables_feature(bin: &str, table: &str, rule_args: &[&str]) -> bool {
    let chain = "__TACHYON_CAP_PROBE";
    let _ = std::process::Command::new(bin)
        .args(["-t", table, "-N", chain])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let ok = std::process::Command::new(bin)
        .args(["-t", table, "-A", chain])
        .args(rule_args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    let _ = std::process::Command::new(bin)
        .args(["-t", table, "-F", chain])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = std::process::Command::new(bin)
        .args(["-t", table, "-X", chain])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    ok
}

/// Probe kernel netfilter modules, `/dev/net/tun`, and `iptables`/`ipset` binaries.
pub fn probe_entware_net_caps() -> EntwareNetCaps {
    #[cfg(target_os = "linux")]
    {
        let (iptables_bin, iptables_restore_bin) = select_iptables_pair(false);
        let (ip6tables_bin, ip6tables_restore_bin) = select_iptables_pair(true);
        let has_iptables_restore = iptables_restore_bin.is_some();
        let has_ipset = find_bin_with_path_fallback(IPSET_BIN_CANDIDATES, "ipset").is_some();
        let targets_raw =
            std::fs::read_to_string("/proc/net/ip_tables_targets").unwrap_or_default();
        let matches_raw =
            std::fs::read_to_string("/proc/net/ip_tables_matches").unwrap_or_default();
        let has_tun = Path::new("/dev/net/tun").exists();
        let mut caps = parse_entware_net_caps_from_signals(
            iptables_bin,
            ip6tables_bin,
            has_iptables_restore,
            has_ipset,
            &targets_raw,
            &matches_raw,
            has_tun,
        );
        // When `iptables` uses the nft backend (`xtables-nft-multi`) or modules load lazily on first
        // rule insertion, `/proc/net/ip_tables_{targets,matches}` omits `TPROXY`/`REDIRECT`/`socket`.
        if let Some(ref ipt_bin) = caps.iptables_bin {
            if !caps.has_tproxy {
                caps.has_tproxy = probe_xtables_feature(
                    ipt_bin,
                    "mangle",
                    &[
                        "-p",
                        "tcp",
                        "-j",
                        "TPROXY",
                        "--on-port",
                        "1602",
                        "--tproxy-mark",
                        "0x4000000",
                    ],
                );
            }
            if !caps.has_socket_match {
                caps.has_socket_match = probe_xtables_feature(
                    ipt_bin,
                    "mangle",
                    &["-p", "tcp", "-m", "socket", "-j", "RETURN"],
                );
            }
            if !caps.has_redirect {
                caps.has_redirect = probe_xtables_feature(
                    ipt_bin,
                    "nat",
                    &[
                        "-p",
                        "udp",
                        "--dport",
                        "53",
                        "-j",
                        "REDIRECT",
                        "--to-ports",
                        "1053",
                    ],
                );
            }
        }
        caps.iptables_restore_bin = iptables_restore_bin;
        caps.ip6tables_restore_bin = ip6tables_restore_bin;
        caps
    }
    #[cfg(not(target_os = "linux"))]
    {
        parse_entware_net_caps_from_signals(None, None, false, false, "", "", false)
    }
}

fn to_iptables_iface_pattern(raw: &str) -> String {
    if let Some(prefix) = raw.strip_suffix('*') {
        format!("{prefix}+")
    } else {
        raw.to_string()
    }
}

fn effective_entware_dns_port(store: &RouterStoreData) -> u16 {
    if store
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
    }
}

fn split_excluded_client_entries(items: &[String]) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut v4 = Vec::new();
    let mut v6 = Vec::new();
    let mut macs = Vec::new();
    for raw in items {
        let tok = raw.trim();
        if tok.is_empty() {
            continue;
        }
        if crate::store::is_mac_address(tok) {
            let mac = tok.to_ascii_lowercase();
            if !macs.contains(&mac) {
                macs.push(mac);
            }
        } else if let Some((ip_part, prefix_part)) = tok.split_once('/') {
            if let (Ok(_), Ok(p)) = (
                ip_part.trim().parse::<std::net::Ipv4Addr>(),
                prefix_part.trim().parse::<u8>(),
            ) && p <= 32
            {
                let item = tok.to_string();
                if !v4.contains(&item) {
                    v4.push(item);
                }
            } else if let (Ok(_), Ok(p)) = (
                ip_part.trim().parse::<std::net::Ipv6Addr>(),
                prefix_part.trim().parse::<u8>(),
            ) && p <= 128
            {
                let item = tok.to_string();
                if !v6.contains(&item) {
                    v6.push(item);
                }
            }
        } else if tok.parse::<std::net::Ipv4Addr>().is_ok() {
            let item = tok.to_string();
            if !v4.contains(&item) {
                v4.push(item);
            }
        } else if tok.parse::<std::net::Ipv6Addr>().is_ok() {
            let item = tok.to_string();
            if !v6.contains(&item) {
                v6.push(item);
            }
        }
    }
    (v4, v6, macs)
}

fn append_atomic_ipset(out: &mut String, name: &str, set_type_spec: &str, entries: &[String]) {
    let tmp = format!("{name}_tmp");
    let _ = writeln!(out, "create {tmp} {set_type_spec} -exist");
    let _ = writeln!(out, "flush {tmp}");
    for entry in entries {
        let _ = writeln!(out, "add {tmp} {entry} -exist");
    }
    let _ = writeln!(out, "create {name} {set_type_spec} -exist");
    let _ = writeln!(out, "swap {tmp} {name}");
    let _ = writeln!(out, "destroy {tmp}");
}

/// Compile a streaming `ipset restore -!` script with atomic `<set>_tmp` swap/destroy.
pub fn compile_ipset_restore_script(store: &RouterStoreData, ipv6_active: bool) -> String {
    let (excl_v4, excl_v6, excl_mac) = split_excluded_client_entries(&store.settings.excluded_ips);
    let mut out = String::with_capacity(1024);

    let local_v4: Vec<String> = [
        "0.0.0.0/8",
        "10.0.0.0/8",
        "100.64.0.0/10",
        "127.0.0.0/8",
        "169.254.0.0/16",
        "172.16.0.0/12",
        "192.168.0.0/16",
        "224.0.0.0/4",
        "240.0.0.0/4",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    append_atomic_ipset(&mut out, IPSET_LOCAL_V4, "hash:net family inet", &local_v4);
    append_atomic_ipset(
        &mut out,
        IPSET_EXCL_SRC_V4,
        "hash:net family inet",
        &excl_v4,
    );
    if !excl_mac.is_empty() {
        append_atomic_ipset(&mut out, IPSET_EXCL_MAC, "hash:mac", &excl_mac);
    }

    if ipv6_active {
        let local_v6: Vec<String> = [
            "::1/128",
            "64:ff9b::/96",
            "100::/64",
            "2001:db8::/32",
            "fc00::/7",
            "fe80::/10",
            "ff00::/8",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        append_atomic_ipset(&mut out, IPSET_LOCAL_V6, "hash:net family inet6", &local_v6);
        append_atomic_ipset(
            &mut out,
            IPSET_EXCL_SRC_V6,
            "hash:net family inet6",
            &excl_v6,
        );
    }

    out
}

fn format_multiport_chunks(ports: &[u16]) -> Vec<String> {
    let mut chunks = Vec::new();
    for chunk in ports.chunks(15) {
        let joined = chunk
            .iter()
            .map(u16::to_string)
            .collect::<Vec<_>>()
            .join(",");
        if !joined.is_empty() {
            chunks.push(joined);
        }
    }
    chunks
}

#[cfg(feature = "parental")]
fn parse_port_csv_to_vec(csv: &str) -> Vec<u16> {
    let mut ports = Vec::new();
    for tok in csv.split(',') {
        if let Ok(p) = tok.trim().parse::<u16>()
            && p > 0
            && !ports.contains(&p)
        {
            ports.push(p);
        }
    }
    ports
}

fn append_tailscale_tunnel_mark_returns(out: &mut String, chain: &str, cond: &str) {
    let prefix = if cond.is_empty() {
        String::new()
    } else {
        format!(" {cond}")
    };
    let _ = writeln!(
        out,
        "-A {chain}{prefix} -m mark --mark 0x00200000/0x00200000 -j RETURN"
    );
    let _ = writeln!(
        out,
        "-A {chain}{prefix} -m mark --mark 0x00040000/0x00040000 -j RETURN"
    );
}

fn append_local_dst_returns(out: &mut String, chain: &str, ipv6: bool, caps: &EntwareNetCaps) {
    if caps.has_set {
        let local_set = if ipv6 { IPSET_LOCAL_V6 } else { IPSET_LOCAL_V4 };
        let _ = writeln!(
            out,
            "-A {chain} -m set --match-set {local_set} dst -j RETURN"
        );
    } else {
        let cidrs = if ipv6 { LOCAL_CIDRS_V6 } else { LOCAL_CIDRS_V4 };
        for cidr in cidrs {
            let _ = writeln!(out, "-A {chain} -d {cidr} -j RETURN");
        }
    }
}

fn append_excl_src_returns(
    out: &mut String,
    chain: &str,
    ipv6: bool,
    has_excl_mac: bool,
    store: &RouterStoreData,
    caps: &EntwareNetCaps,
) {
    if caps.has_set {
        let excl_set = if ipv6 {
            IPSET_EXCL_SRC_V6
        } else {
            IPSET_EXCL_SRC_V4
        };
        let _ = writeln!(
            out,
            "-A {chain} -m set --match-set {excl_set} src -j RETURN"
        );
        if has_excl_mac {
            let _ = writeln!(
                out,
                "-A {chain} -m set --match-set {IPSET_EXCL_MAC} src -j RETURN"
            );
        }
    } else {
        let (excl_v4, excl_v6, excl_mac) =
            split_excluded_client_entries(&store.settings.excluded_ips);
        let ips = if ipv6 { &excl_v6 } else { &excl_v4 };
        for ip in ips {
            let _ = writeln!(out, "-A {chain} -s {ip} -j RETURN");
        }
        if caps.has_mac {
            for mac in &excl_mac {
                let _ = writeln!(out, "-A {chain} -m mac --mac-source {mac} -j RETURN");
            }
        }
    }
}

fn append_proto_ports_rule(
    out: &mut String,
    chain: &str,
    extra: &str,
    proto: &str,
    ports: &[u16],
    target: &str,
    caps: &EntwareNetCaps,
) {
    if ports.is_empty() {
        return;
    }
    let extra_s = if extra.is_empty() {
        String::new()
    } else {
        format!(" {extra}")
    };
    if ports.len() == 1 {
        let _ = writeln!(
            out,
            "-A {chain}{extra_s} -p {proto} --dport {} -j {target}",
            ports[0]
        );
        return;
    }
    if caps.has_multiport {
        for chunk in format_multiport_chunks(ports) {
            let _ = writeln!(
                out,
                "-A {chain}{extra_s} -p {proto} -m multiport --dports {chunk} -j {target}"
            );
        }
    } else {
        for p in ports {
            let _ = writeln!(
                out,
                "-A {chain}{extra_s} -p {proto} --dport {p} -j {target}"
            );
        }
    }
}

fn append_sport_ports_rule(
    out: &mut String,
    chain: &str,
    extra: &str,
    proto: &str,
    ports: &[u16],
    target: &str,
    caps: &EntwareNetCaps,
) {
    if ports.is_empty() {
        return;
    }
    let extra_s = if extra.is_empty() {
        String::new()
    } else {
        format!(" {extra}")
    };
    if ports.len() == 1 {
        let _ = writeln!(
            out,
            "-A {chain}{extra_s} -p {proto} --sport {} -j {target}",
            ports[0]
        );
        return;
    }
    if caps.has_multiport {
        for chunk in format_multiport_chunks(ports) {
            let _ = writeln!(
                out,
                "-A {chain}{extra_s} -p {proto} -m multiport --sports {chunk} -j {target}"
            );
        }
    } else {
        for p in ports {
            let _ = writeln!(
                out,
                "-A {chain}{extra_s} -p {proto} --sport {p} -j {target}"
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn append_dns_nat_chain(
    out: &mut String,
    store: &RouterStoreData,
    lan_ifaces: &[String],
    bypass_ifaces: &[String],
    ipv6: bool,
    ipv6_active: bool,
    dns_port: u16,
    has_excl_mac: bool,
    caps: &EntwareNetCaps,
) {
    let override_mode = store
        .settings
        .entware_dns_mode
        .trim()
        .eq_ignore_ascii_case("override");
    if store.settings.dont_touch_dhcp || override_mode || dns_port == 0 || !caps.has_redirect {
        return;
    }

    let _ = writeln!(out, "-A TACHYON_DNS_NAT -i lo -j RETURN");
    for bif in bypass_ifaces {
        let pat = to_iptables_iface_pattern(bif);
        let _ = writeln!(out, "-A TACHYON_DNS_NAT -i {pat} -j RETURN");
    }

    append_excl_src_returns(out, "TACHYON_DNS_NAT", ipv6, has_excl_mac, store, caps);

    let (src_v4, src_v6) = crate::config_gen::collect_source_aware_dns_cidrs(store, ipv6_active);
    let src_cidrs = if ipv6 { &src_v6 } else { &src_v4 };
    let src_port = crate::config_gen::SOURCE_DNS_INBOUND_PORT;
    for cidr in src_cidrs {
        let _ = writeln!(
            out,
            "-A TACHYON_DNS_NAT -s {cidr} -p udp --dport 53 -j REDIRECT --to-ports {src_port}"
        );
        let _ = writeln!(
            out,
            "-A TACHYON_DNS_NAT -s {cidr} -p tcp --dport 53 -j REDIRECT --to-ports {src_port}"
        );
    }

    for lan in lan_ifaces {
        let _ = writeln!(
            out,
            "-A TACHYON_DNS_NAT -i {lan} -p udp --dport 53 -j REDIRECT --to-ports {dns_port}"
        );
        let _ = writeln!(
            out,
            "-A TACHYON_DNS_NAT -i {lan} -p tcp --dport 53 -j REDIRECT --to-ports {dns_port}"
        );
    }
}

fn append_filter_input_chain(
    out: &mut String,
    store: &RouterStoreData,
    lan_ifaces: &[String],
    ipv6_active: bool,
    dns_port: u16,
) {
    let _ = writeln!(out, "-A TACHYON_INPUT -i lo -j RETURN");
    for lan in lan_ifaces {
        let _ = writeln!(out, "-A TACHYON_INPUT -i {lan} -j RETURN");
    }

    let mut protected_ports: Vec<u16> = Vec::new();
    if dns_port > 0 {
        protected_ports.push(dns_port);
    }
    if store.settings.proxy_mode == "tproxy" {
        protected_ports.push(TPROXY_PORT);
    } else if store.settings.proxy_mode == "socks" {
        protected_ports.push(1080);
    }
    if has_source_aware_dns(store, ipv6_active) {
        protected_ports.push(crate::config_gen::SOURCE_DNS_INBOUND_PORT);
    }
    protected_ports.sort_unstable();
    protected_ports.dedup();

    for port in protected_ports {
        let _ = writeln!(out, "-A TACHYON_INPUT -p tcp --dport {port} -j DROP");
        let _ = writeln!(out, "-A TACHYON_INPUT -p udp --dport {port} -j DROP");
    }
}

#[cfg(feature = "parental")]
#[allow(clippy::too_many_arguments)]
fn append_guest_forward_rules(
    out: &mut String,
    store: &RouterStoreData,
    ipv6: bool,
    ipv6_active: bool,
    local_set: &str,
    caps: &EntwareNetCaps,
) {
    if !guest_mode_has_active_rules(&store.guest_mode) {
        return;
    }
    let gm = &store.guest_mode;
    let admin_ports = parse_port_csv_to_vec(&collect_router_admin_ports(store));
    let source_dns_active = has_source_aware_dns(store, ipv6_active);
    let allowed_ports =
        format_guest_allowed_ports(gm, source_dns_active).map(|s| parse_port_csv_to_vec(&s));
    let rate_pps = if gm.bandwidth_limit_mbps > 0 && caps.has_limit {
        Some((u64::from(gm.bandwidth_limit_mbps) * 85).max(1))
    } else {
        None
    };

    if is_guest_mode_zero_trust(gm) {
        let (tv4, tv6, tmac) = parse_guest_device_buckets(&gm.trusted_devices);
        let trusted_ips = if ipv6 { &tv6 } else { &tv4 };
        for ip in trusted_ips {
            let _ = writeln!(out, "-A TACHYON_GUEST -s {ip} -j RETURN");
        }
        if caps.has_mac {
            for mac in &tmac {
                let _ = writeln!(out, "-A TACHYON_GUEST -m mac --mac-source {mac} -j RETURN");
            }
        }
        if caps.has_multiport {
            let _ = writeln!(
                out,
                "-A TACHYON_GUEST -p udp -m multiport --dports 67,68,547 -j RETURN"
            );
        } else {
            for p in [67u16, 68, 547] {
                let _ = writeln!(out, "-A TACHYON_GUEST -p udp --dport {p} -j RETURN");
            }
        }
        if gm.block_router_admin && caps.has_set {
            for proto in ["tcp", "udp"] {
                append_proto_ports_rule(
                    out,
                    "TACHYON_GUEST",
                    &format!("-m set --match-set {local_set} dst"),
                    proto,
                    &admin_ports,
                    "DROP",
                    caps,
                );
            }
        }
        if gm.isolate_lan && caps.has_set {
            if source_dns_active && caps.has_multiport {
                let dns_ports = format!("53,{}", crate::config_gen::SOURCE_DNS_INBOUND_PORT);
                let _ = writeln!(
                    out,
                    "-A TACHYON_GUEST -m set --match-set {local_set} dst -p tcp -m multiport ! --dports {dns_ports} -j DROP"
                );
                let _ = writeln!(
                    out,
                    "-A TACHYON_GUEST -m set --match-set {local_set} dst -p udp -m multiport ! --dports {dns_ports} -j DROP"
                );
            } else {
                let _ = writeln!(
                    out,
                    "-A TACHYON_GUEST -m set --match-set {local_set} dst -p tcp ! --dport 53 -j DROP"
                );
                let _ = writeln!(
                    out,
                    "-A TACHYON_GUEST -m set --match-set {local_set} dst -p udp ! --dport 53 -j DROP"
                );
            }
        }
        if let Some(ref ports) = allowed_ports
            && !ports.is_empty()
            && caps.has_set
            && caps.has_multiport
        {
            for chunk in format_multiport_chunks(ports) {
                let _ = writeln!(
                    out,
                    "-A TACHYON_GUEST -m set ! --match-set {local_set} dst -p tcp -m multiport ! --dports {chunk} -j DROP"
                );
                let _ = writeln!(
                    out,
                    "-A TACHYON_GUEST -m set ! --match-set {local_set} dst -p udp -m multiport ! --dports {chunk} -j DROP"
                );
            }
        }
        if let Some(pps) = rate_pps {
            let _ = writeln!(
                out,
                "-A TACHYON_GUEST -m limit --limit {pps}/sec --limit-burst {} -j RETURN",
                (pps / 2).max(10)
            );
            let _ = writeln!(out, "-A TACHYON_GUEST -j DROP");
        }
        let _ = writeln!(out, "-A TACHYON_FORWARD -j TACHYON_GUEST");
        return;
    }

    let (gv4, gv6, gmac) = parse_guest_device_buckets(&gm.guest_devices);
    let guest_ips = if ipv6 { &gv6 } else { &gv4 };
    let mut selectors: Vec<String> = Vec::new();
    for ip in guest_ips {
        selectors.push(format!("-s {ip}"));
    }
    if caps.has_mac {
        for mac in &gmac {
            selectors.push(format!("-m mac --mac-source {mac}"));
        }
    }
    for sel in &selectors {
        if gm.block_router_admin && caps.has_set {
            for proto in ["tcp", "udp"] {
                append_proto_ports_rule(
                    out,
                    "TACHYON_FORWARD",
                    &format!("{sel} -m set --match-set {local_set} dst"),
                    proto,
                    &admin_ports,
                    "DROP",
                    caps,
                );
            }
        }
        if gm.isolate_lan && caps.has_set {
            if source_dns_active && caps.has_multiport {
                let dns_ports = format!("53,{}", crate::config_gen::SOURCE_DNS_INBOUND_PORT);
                let _ = writeln!(
                    out,
                    "-A TACHYON_FORWARD {sel} -m set --match-set {local_set} dst -p tcp -m multiport ! --dports {dns_ports} -j DROP"
                );
                let _ = writeln!(
                    out,
                    "-A TACHYON_FORWARD {sel} -m set --match-set {local_set} dst -p udp -m multiport ! --dports {dns_ports} -j DROP"
                );
            } else {
                let _ = writeln!(
                    out,
                    "-A TACHYON_FORWARD {sel} -m set --match-set {local_set} dst -p tcp ! --dport 53 -j DROP"
                );
                let _ = writeln!(
                    out,
                    "-A TACHYON_FORWARD {sel} -m set --match-set {local_set} dst -p udp ! --dport 53 -j DROP"
                );
            }
        }
        if let Some(ref ports) = allowed_ports
            && !ports.is_empty()
            && caps.has_set
            && caps.has_multiport
        {
            for chunk in format_multiport_chunks(ports) {
                let _ = writeln!(
                    out,
                    "-A TACHYON_FORWARD {sel} -m set ! --match-set {local_set} dst -p tcp -m multiport ! --dports {chunk} -j DROP"
                );
                let _ = writeln!(
                    out,
                    "-A TACHYON_FORWARD {sel} -m set ! --match-set {local_set} dst -p udp -m multiport ! --dports {chunk} -j DROP"
                );
            }
        }
        if let Some(pps) = rate_pps {
            let _ = writeln!(
                out,
                "-A TACHYON_FORWARD {sel} -m limit --limit {pps}/sec --limit-burst {} -j RETURN",
                (pps / 2).max(10)
            );
            let _ = writeln!(out, "-A TACHYON_FORWARD {sel} -j DROP");
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[cfg_attr(not(feature = "parental"), allow(unused_variables))]
fn append_filter_forward_policy_rules(
    out: &mut String,
    store: &RouterStoreData,
    bypass_ifaces: &[String],
    ipv6: bool,
    ipv6_active: bool,
    local_set: &str,
    caps: &EntwareNetCaps,
) {
    let reject_target = if caps.has_reject { "REJECT" } else { "DROP" };
    for bif in bypass_ifaces {
        let pat = to_iptables_iface_pattern(bif);
        let _ = writeln!(out, "-A TACHYON_FORWARD -i {pat} -j RETURN");
        let _ = writeln!(out, "-A TACHYON_FORWARD -o {pat} -j RETURN");
    }

    #[cfg(feature = "parental")]
    if caps.has_mac {
        for mac in collect_parental_blocked_macs(store) {
            let _ = writeln!(out, "-A TACHYON_FORWARD -m mac --mac-source {mac} -j DROP");
        }
    }

    #[cfg(feature = "parental")]
    append_guest_forward_rules(out, store, ipv6, ipv6_active, local_set, caps);

    let eff_dns_intercept = crate::store::effective_dns_intercept_all(store);
    if crate::net_stack::effective_disable_quic_global(store) {
        let _ = writeln!(
            out,
            "-A TACHYON_FORWARD -p udp --dport 443 -j {reject_target}"
        );
    }
    if eff_dns_intercept {
        let _ = writeln!(
            out,
            "-A TACHYON_FORWARD -p tcp --dport 853 -j {reject_target}"
        );
        let _ = writeln!(
            out,
            "-A TACHYON_FORWARD -p udp --dport 853 -j {reject_target}"
        );
    }
    if store.settings.block_doh || eff_dns_intercept {
        let doh_ips = if ipv6 { DOH_IPS_V6 } else { DOH_IPS_V4 };
        for ip in doh_ips {
            append_proto_ports_rule(
                out,
                "TACHYON_FORWARD",
                &format!("-d {ip}"),
                "tcp",
                &[443, 853],
                reject_target,
                caps,
            );
        }
    }

    if crate::store::effective_webrtc_leak_protect(store) {
        let proxy_udp_ports = collect_proxy_udp_ports(store);
        let _ = writeln!(
            out,
            "-A TACHYON_WEBRTC -m mark --mark {ROUTER_TPROXY_FWMARK}/{ROUTER_TPROXY_FWMARK} -j RETURN"
        );
        let _ = writeln!(
            out,
            "-A TACHYON_WEBRTC -m mark --mark {BYPASS_FWMARK}/{BYPASS_FWMARK} -j RETURN"
        );
        append_tailscale_tunnel_mark_returns(out, "TACHYON_WEBRTC", "");
        let _ = writeln!(
            out,
            "-A TACHYON_WEBRTC -m mark --mark {TAILSCALE_DAEMON_BYPASS_MARK}/{TAILSCALE_DAEMON_BYPASS_MARK} -j RETURN"
        );
        let _ = writeln!(
            out,
            "-A TACHYON_WEBRTC -m mark --mark {FPTN_TUNNEL_BYPASS_MARK}/0x00ff0000 -j RETURN"
        );
        append_proto_ports_rule(
            out,
            "TACHYON_WEBRTC",
            "",
            "udp",
            &proxy_udp_ports,
            "RETURN",
            caps,
        );
        append_sport_ports_rule(
            out,
            "TACHYON_WEBRTC",
            "",
            "udp",
            &proxy_udp_ports,
            "RETURN",
            caps,
        );
        append_proto_ports_rule(
            out,
            "TACHYON_WEBRTC",
            "",
            "udp",
            &[3478, 5349, 19302],
            reject_target,
            caps,
        );
        let _ = writeln!(out, "-A TACHYON_FORWARD -j TACHYON_WEBRTC");
    }
}

fn compile_tproxy_family_ruleset(
    store: &RouterStoreData,
    ipv6: bool,
    ipv6_active: bool,
    dns_port: u16,
    caps: &EntwareNetCaps,
) -> String {
    let (_, _, excl_mac) = split_excluded_client_entries(&store.settings.excluded_ips);
    let has_excl_mac = !excl_mac.is_empty();
    let lan_ifaces = collect_managed_lan_ifaces(store);
    let tailscale_bypass_ifaces = collect_tailscale_bypass_ifaces(store);
    let is_tailscale_source = store
        .settings
        .source_network_interfaces
        .iter()
        .any(|i| i.trim() == "tailscale0");
    let allow_tailscale_fakeip = !is_tailscale_source && store.settings.fakeip_enabled;
    let intercept_embedded_ts =
        embedded_tailscale_enabled(store) && !native_tailscale_enabled(store);

    let fakeip_cidr = if ipv6 {
        if store.settings.fakeip_inet6_range.trim().is_empty() {
            "fc00::/18"
        } else {
            store.settings.fakeip_inet6_range.trim()
        }
    } else if store.settings.fakeip_inet4_range.trim().is_empty() {
        "198.18.0.0/15"
    } else {
        store.settings.fakeip_inet4_range.trim()
    };

    let local_set = if ipv6 { IPSET_LOCAL_V6 } else { IPSET_LOCAL_V4 };
    let tproxy_on_ip = if ipv6 {
        TPROXY6_LISTEN_ADDR
    } else {
        "127.0.0.1"
    };

    let source_ifaces: Vec<String> = store
        .settings
        .source_network_interfaces
        .iter()
        .filter_map(|i| sanitize_iface_name(i))
        .filter(|i| i != "lo")
        .collect();
    let mut allowed_src_ifaces = source_ifaces.clone();
    if allow_tailscale_fakeip && !allowed_src_ifaces.iter().any(|i| i == "tailscale0") {
        allowed_src_ifaces.push("tailscale0".to_string());
    }

    let blocked_macs = collect_parental_blocked_macs(store);
    let bypass_macs = collect_bypass_macs(store, &blocked_macs);
    let fptn_ips: Vec<String> = crate::config_gen::extract_fptn_server_ips(store)
        .into_iter()
        .filter(|ip| {
            if ipv6 {
                ip.parse::<std::net::Ipv6Addr>().is_ok()
            } else {
                ip.parse::<std::net::Ipv4Addr>().is_ok()
            }
        })
        .collect();

    let mut out = String::with_capacity(4096);

    // 1. *mangle
    let _ = writeln!(out, "*mangle");
    let _ = writeln!(out, ":TACHYON_DIVERT - [0:0]");
    let _ = writeln!(out, ":TACHYON_PREROUTING - [0:0]");
    let _ = writeln!(out, ":TACHYON_OUTPUT - [0:0]");
    let use_multi_src_chain = !source_ifaces.is_empty() && allowed_src_ifaces.len() > 1;
    if use_multi_src_chain {
        let _ = writeln!(out, ":TACHYON_TPROXY - [0:0]");
    }
    let _ = writeln!(out, "-F TACHYON_DIVERT");
    let _ = writeln!(out, "-F TACHYON_PREROUTING");
    let _ = writeln!(out, "-F TACHYON_OUTPUT");
    if use_multi_src_chain {
        let _ = writeln!(out, "-F TACHYON_TPROXY");
    }

    // TACHYON_DIVERT for already-established local transparent sockets (`-m socket`)
    let _ = writeln!(out, "-A TACHYON_DIVERT -j MARK --set-mark {TPROXY_FWMARK}");
    let _ = writeln!(out, "-A TACHYON_DIVERT -j ACCEPT");

    let target_pre_chain = if use_multi_src_chain {
        for iface in &allowed_src_ifaces {
            let _ = writeln!(out, "-A TACHYON_PREROUTING -i {iface} -j TACHYON_TPROXY");
        }
        let _ = writeln!(
            out,
            "-A TACHYON_PREROUTING -i lo -m mark --mark {ROUTER_TPROXY_FWMARK_MASKED} -j TACHYON_TPROXY"
        );
        let _ = writeln!(out, "-A TACHYON_PREROUTING -j RETURN");
        "TACHYON_TPROXY"
    } else {
        "TACHYON_PREROUTING"
    };

    // Bypass virtual tunnel interfaces
    for bif in &tailscale_bypass_ifaces {
        if (is_tailscale_source || allow_tailscale_fakeip) && bif == "tailscale0" {
            continue;
        }
        let pat = to_iptables_iface_pattern(bif);
        let _ = writeln!(out, "-A {target_pre_chain} -i {pat} -j RETURN");
    }
    if allow_tailscale_fakeip {
        let _ = writeln!(
            out,
            "-A {target_pre_chain} -i tailscale0 ! -d {fakeip_cidr} -j RETURN"
        );
    }

    // Loopback re-entry only for router-marked traffic
    let _ = writeln!(
        out,
        "-A {target_pre_chain} -i lo -m mark ! --mark {ROUTER_TPROXY_FWMARK_MASKED} -j RETURN"
    );

    // Single configured source interface guard (non-source LAN interfaces return)
    if !use_multi_src_chain && allowed_src_ifaces.len() == 1 {
        let only = &allowed_src_ifaces[0];
        let _ = writeln!(
            out,
            "-A {target_pre_chain} ! -i {only} -m mark ! --mark {ROUTER_TPROXY_FWMARK_MASKED} -j RETURN"
        );
    }

    // Bypass marks (tachyon-core default_mark, Tailscale, FPTN)
    let _ = writeln!(
        out,
        "-A {target_pre_chain} -m mark --mark {BYPASS_FWMARK}/{BYPASS_FWMARK} -j RETURN"
    );
    let _ = writeln!(
        out,
        "-A {target_pre_chain} -m mark --mark {TAILSCALE_DAEMON_BYPASS_MARK}/{TAILSCALE_DAEMON_BYPASS_MARK} -j RETURN"
    );
    let _ = writeln!(
        out,
        "-A {target_pre_chain} -m mark --mark {FPTN_TUNNEL_BYPASS_MARK}/0x00ff0000 -j RETURN"
    );
    if store.settings.fakeip_enabled {
        append_tailscale_tunnel_mark_returns(
            &mut out,
            target_pre_chain,
            &format!("! -d {fakeip_cidr}"),
        );
    } else {
        append_tailscale_tunnel_mark_returns(&mut out, target_pre_chain, "");
    }

    // Client exclusions (IP/CIDR + MAC)
    append_excl_src_returns(&mut out, target_pre_chain, ipv6, has_excl_mac, store, caps);
    if caps.has_mac {
        for mac in &bypass_macs {
            let _ = writeln!(
                out,
                "-A {target_pre_chain} -m mac --mac-source {mac} -j RETURN"
            );
        }
    }

    // Guest devices with allow_proxy=false bypass TPROXY
    #[cfg(feature = "parental")]
    if guest_mode_has_active_rules(&store.guest_mode)
        && !store.guest_mode.allow_proxy
        && !is_guest_mode_zero_trust(&store.guest_mode)
    {
        let (gv4, gv6, gmac) = parse_guest_device_buckets(&store.guest_mode.guest_devices);
        let gips = if ipv6 { &gv6 } else { &gv4 };
        for ip in gips {
            let _ = writeln!(out, "-A {target_pre_chain} -s {ip} -j RETURN");
        }
        if caps.has_mac {
            for mac in &gmac {
                let _ = writeln!(
                    out,
                    "-A {target_pre_chain} -m mac --mac-source {mac} -j RETURN"
                );
            }
        }
    }

    // Preserve local router addresses and DNAT reflection (only when kernel modules exist)
    if caps.has_conntrack {
        let _ = writeln!(
            out,
            "-A {target_pre_chain} -m conntrack --ctstate DNAT -j RETURN"
        );
    }
    if caps.has_addrtype {
        let _ = writeln!(
            out,
            "-A {target_pre_chain} -m addrtype --dst-type LOCAL -j RETURN"
        );
    }

    // FPTN server endpoints, NTP, TorrServer ports
    for fip in &fptn_ips {
        let _ = writeln!(out, "-A {target_pre_chain} -d {fip} -j RETURN");
    }
    if store.settings.exclude_ntp {
        let _ = writeln!(out, "-A {target_pre_chain} -p udp --dport 123 -j RETURN");
    }
    if store.settings.torrserver_direct_enabled && !store.settings.torrserver_ports.is_empty() {
        for proto in ["tcp", "udp"] {
            append_proto_ports_rule(
                &mut out,
                target_pre_chain,
                "",
                proto,
                &store.settings.torrserver_ports,
                "RETURN",
                caps,
            );
        }
    }

    // FakeIP & embedded Tailscale CGNAT/ULA MUST enter TPROXY BEFORE tachyon_local_v4/v6 return!
    if store.settings.fakeip_enabled {
        let _ = writeln!(
            out,
            "-A {target_pre_chain} -p tcp -d {fakeip_cidr} -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
        );
        let _ = writeln!(
            out,
            "-A {target_pre_chain} -p udp -d {fakeip_cidr} -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
        );
    }
    if intercept_embedded_ts {
        let ts_cidr = if ipv6 {
            "fd7a:115c:a1e0::/48"
        } else {
            "100.64.0.0/10"
        };
        let _ = writeln!(
            out,
            "-A {target_pre_chain} -p tcp -d {ts_cidr} -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
        );
        let _ = writeln!(
            out,
            "-A {target_pre_chain} -p udp -d {ts_cidr} -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
        );
    }

    // Return for local / RFC1918 / loopback / multicast / CGNAT destinations
    if ipv6 {
        let _ = writeln!(out, "-A {target_pre_chain} -p ipv6-icmp -j RETURN");
    }
    append_local_dst_returns(&mut out, target_pre_chain, ipv6, caps);

    // TPROXY interception: selective (FakeIP + explicit subnets/sources) or catch-all
    if !ipv6 && crate::net_stack::selective_tproxy_active(store) {
        let targets = crate::net_stack::collect_selective_tproxy_targets(store);
        for dst in expand_iptables_ip_spec_list(&targets.dst_v4, false) {
            let _ = writeln!(
                out,
                "-A {target_pre_chain} -p tcp -d {dst} -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
            );
            let _ = writeln!(
                out,
                "-A {target_pre_chain} -p udp -d {dst} -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
            );
        }
        for src in expand_iptables_ip_spec_list(&targets.src_v4, false) {
            let _ = writeln!(
                out,
                "-A {target_pre_chain} -p tcp -s {src} -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
            );
            let _ = writeln!(
                out,
                "-A {target_pre_chain} -p udp -s {src} -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
            );
        }
        if caps.has_mac {
            for mac in &targets.src_macs {
                let _ = writeln!(
                    out,
                    "-A {target_pre_chain} -m mac --mac-source {mac} -p tcp -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
                );
                let _ = writeln!(
                    out,
                    "-A {target_pre_chain} -m mac --mac-source {mac} -p udp -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
                );
            }
        }
        if store.settings.route_router_traffic {
            let _ = writeln!(
                out,
                "-A {target_pre_chain} -i lo -m mark --mark {ROUTER_TPROXY_FWMARK_MASKED} -p tcp -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
            );
            let _ = writeln!(
                out,
                "-A {target_pre_chain} -i lo -m mark --mark {ROUTER_TPROXY_FWMARK_MASKED} -p udp -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
            );
        }
    } else if ipv6 && crate::net_stack::selective_tproxy_active(store) {
        let targets = crate::net_stack::collect_selective_tproxy_targets(store);
        for dst in expand_iptables_ip_spec_list(&targets.dst_v6, true) {
            let _ = writeln!(
                out,
                "-A {target_pre_chain} -p tcp -d {dst} -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
            );
            let _ = writeln!(
                out,
                "-A {target_pre_chain} -p udp -d {dst} -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
            );
        }
        for src in expand_iptables_ip_spec_list(&targets.src_v6, true) {
            let _ = writeln!(
                out,
                "-A {target_pre_chain} -p tcp -s {src} -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
            );
            let _ = writeln!(
                out,
                "-A {target_pre_chain} -p udp -s {src} -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
            );
        }
        if store.settings.route_router_traffic {
            let _ = writeln!(
                out,
                "-A {target_pre_chain} -i lo -m mark --mark {ROUTER_TPROXY_FWMARK_MASKED} -p tcp -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
            );
            let _ = writeln!(
                out,
                "-A {target_pre_chain} -i lo -m mark --mark {ROUTER_TPROXY_FWMARK_MASKED} -p udp -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
            );
        }
    } else {
        let _ = writeln!(
            out,
            "-A {target_pre_chain} -p tcp -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
        );
        let _ = writeln!(
            out,
            "-A {target_pre_chain} -p udp -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
        );
    }

    // TACHYON_OUTPUT (router-originated traffic)
    for bif in &tailscale_bypass_ifaces {
        let pat = to_iptables_iface_pattern(bif);
        let _ = writeln!(out, "-A TACHYON_OUTPUT -o {pat} -j RETURN");
    }
    if caps.has_owner {
        let _ = writeln!(
            out,
            "-A TACHYON_OUTPUT -m owner --gid-owner {DIRECT_PROBE_SKGID} -j RETURN"
        );
    }
    let _ = writeln!(
        out,
        "-A TACHYON_OUTPUT -m mark --mark {BYPASS_FWMARK}/{BYPASS_FWMARK} -j RETURN"
    );
    let _ = writeln!(
        out,
        "-A TACHYON_OUTPUT -m mark --mark {ROUTER_TPROXY_FWMARK_MASKED} -j RETURN"
    );
    let _ = writeln!(
        out,
        "-A TACHYON_OUTPUT -m mark --mark {TPROXY_FWMARK_MASKED} -j RETURN"
    );
    append_tailscale_tunnel_mark_returns(&mut out, "TACHYON_OUTPUT", "");
    let _ = writeln!(
        out,
        "-A TACHYON_OUTPUT -m mark --mark {TAILSCALE_DAEMON_BYPASS_MARK}/{TAILSCALE_DAEMON_BYPASS_MARK} -j RETURN"
    );
    let _ = writeln!(
        out,
        "-A TACHYON_OUTPUT -m mark --mark {FPTN_TUNNEL_BYPASS_MARK}/0x00ff0000 -j RETURN"
    );
    for fip in &fptn_ips {
        let _ = writeln!(out, "-A TACHYON_OUTPUT -d {fip} -j RETURN");
    }
    if store.settings.exclude_ntp {
        let _ = writeln!(out, "-A TACHYON_OUTPUT -p udp --dport 123 -j RETURN");
    }
    if store.settings.torrserver_direct_enabled && !store.settings.torrserver_ports.is_empty() {
        for proto in ["tcp", "udp"] {
            append_proto_ports_rule(
                &mut out,
                "TACHYON_OUTPUT",
                "",
                proto,
                &store.settings.torrserver_ports,
                "RETURN",
                caps,
            );
        }
    }
    if caps.has_conntrack {
        let _ = writeln!(
            out,
            "-A TACHYON_OUTPUT -m conntrack --ctstate DNAT -j RETURN"
        );
    }
    if caps.has_addrtype {
        let _ = writeln!(
            out,
            "-A TACHYON_OUTPUT -m addrtype --dst-type LOCAL -j RETURN"
        );
    }

    // Router FakeIP and embedded Tailscale before tachyon_local return
    if store.settings.fakeip_enabled {
        let _ = writeln!(
            out,
            "-A TACHYON_OUTPUT -p tcp -d {fakeip_cidr} -j MARK --set-mark {ROUTER_TPROXY_FWMARK}"
        );
        let _ = writeln!(out, "-A TACHYON_OUTPUT -p tcp -d {fakeip_cidr} -j RETURN");
        let _ = writeln!(
            out,
            "-A TACHYON_OUTPUT -p udp -d {fakeip_cidr} -j MARK --set-mark {ROUTER_TPROXY_FWMARK}"
        );
        let _ = writeln!(out, "-A TACHYON_OUTPUT -p udp -d {fakeip_cidr} -j RETURN");
    }
    if intercept_embedded_ts {
        let ts_cidr = if ipv6 {
            "fd7a:115c:a1e0::/48"
        } else {
            "100.64.0.0/10"
        };
        let _ = writeln!(
            out,
            "-A TACHYON_OUTPUT -p tcp -d {ts_cidr} -j MARK --set-mark {ROUTER_TPROXY_FWMARK}"
        );
        let _ = writeln!(out, "-A TACHYON_OUTPUT -p tcp -d {ts_cidr} -j RETURN");
        let _ = writeln!(
            out,
            "-A TACHYON_OUTPUT -p udp -d {ts_cidr} -j MARK --set-mark {ROUTER_TPROXY_FWMARK}"
        );
        let _ = writeln!(out, "-A TACHYON_OUTPUT -p udp -d {ts_cidr} -j RETURN");
    }
    append_local_dst_returns(&mut out, "TACHYON_OUTPUT", ipv6, caps);
    if store.settings.route_router_traffic {
        if crate::net_stack::selective_tproxy_active(store) {
            let targets = crate::net_stack::collect_selective_tproxy_targets(store);
            let dsts = if ipv6 {
                expand_iptables_ip_spec_list(&targets.dst_v6, true)
            } else {
                expand_iptables_ip_spec_list(&targets.dst_v4, false)
            };
            for dst in dsts {
                let _ = writeln!(
                    out,
                    "-A TACHYON_OUTPUT -p tcp -d {dst} -j MARK --set-mark {ROUTER_TPROXY_FWMARK}"
                );
                let _ = writeln!(
                    out,
                    "-A TACHYON_OUTPUT -p udp -d {dst} -j MARK --set-mark {ROUTER_TPROXY_FWMARK}"
                );
            }
            if !targets.scoped_rules.is_empty() {
                let _ = writeln!(
                    out,
                    "-A TACHYON_OUTPUT -p tcp -j MARK --set-mark {ROUTER_TPROXY_FWMARK}"
                );
                let _ = writeln!(
                    out,
                    "-A TACHYON_OUTPUT -p udp -j MARK --set-mark {ROUTER_TPROXY_FWMARK}"
                );
            }
        } else {
            let _ = writeln!(
                out,
                "-A TACHYON_OUTPUT -p tcp -j MARK --set-mark {ROUTER_TPROXY_FWMARK}"
            );
            let _ = writeln!(
                out,
                "-A TACHYON_OUTPUT -p udp -j MARK --set-mark {ROUTER_TPROXY_FWMARK}"
            );
        }
    }
    let _ = writeln!(out, "COMMIT");

    // 2. *nat (DNS redirect on LAN)
    let _ = writeln!(out, "*nat");
    let _ = writeln!(out, ":TACHYON_DNS_NAT - [0:0]");
    let _ = writeln!(out, "-F TACHYON_DNS_NAT");
    append_dns_nat_chain(
        &mut out,
        store,
        &lan_ifaces,
        &tailscale_bypass_ifaces,
        ipv6,
        ipv6_active,
        dns_port,
        has_excl_mac,
        caps,
    );
    let _ = writeln!(out, "COMMIT");

    // 3. *filter (open-resolver guard + DoH/QUIC/WebRTC/parental/guest)
    // Declare and flush ALL custom chains at the top of *filter BEFORE any -A rules.
    #[cfg(feature = "parental")]
    let zero_trust_guest = guest_mode_has_active_rules(&store.guest_mode)
        && is_guest_mode_zero_trust(&store.guest_mode);
    #[cfg(not(feature = "parental"))]
    let zero_trust_guest = false;
    let webrtc_enabled = crate::store::effective_webrtc_leak_protect(store);
    let _ = writeln!(out, "*filter");
    let _ = writeln!(out, ":TACHYON_INPUT - [0:0]");
    let _ = writeln!(out, ":TACHYON_FORWARD - [0:0]");
    if zero_trust_guest {
        let _ = writeln!(out, ":TACHYON_GUEST - [0:0]");
    }
    if webrtc_enabled {
        let _ = writeln!(out, ":TACHYON_WEBRTC - [0:0]");
    }
    let _ = writeln!(out, "-F TACHYON_INPUT");
    let _ = writeln!(out, "-F TACHYON_FORWARD");
    if zero_trust_guest {
        let _ = writeln!(out, "-F TACHYON_GUEST");
    }
    if webrtc_enabled {
        let _ = writeln!(out, "-F TACHYON_WEBRTC");
    }
    append_filter_input_chain(&mut out, store, &lan_ifaces, ipv6_active, dns_port);
    append_filter_forward_policy_rules(
        &mut out,
        store,
        &tailscale_bypass_ifaces,
        ipv6,
        ipv6_active,
        local_set,
        caps,
    );
    let _ = writeln!(out, "COMMIT");

    out
}

/// Compile IPv4 (and optional IPv6) `iptables-restore --noflush` rulesets for TProxy mode
/// using explicit probed kernel capabilities.
pub fn compile_iptables_tproxy_ruleset_with_caps(
    store: &RouterStoreData,
    ipv6_active: bool,
    dns_port: u16,
    caps: &EntwareNetCaps,
) -> (String, Option<String>) {
    let v4 = compile_tproxy_family_ruleset(store, false, ipv6_active, dns_port, caps);
    let v6 = ipv6_active
        .then(|| compile_tproxy_family_ruleset(store, true, ipv6_active, dns_port, caps));
    (v4, v6)
}

/// Compile IPv4 (and optional IPv6) `iptables-restore --noflush` rulesets for TProxy mode.
pub fn compile_iptables_tproxy_ruleset(
    store: &RouterStoreData,
    ipv6_active: bool,
    dns_port: u16,
) -> (String, Option<String>) {
    compile_iptables_tproxy_ruleset_with_caps(
        store,
        ipv6_active,
        dns_port,
        &EntwareNetCaps::full_for_preview(),
    )
}

#[cfg(test)]
mod p5_bug011_iptables_tests {
    use super::*;
    use crate::store::RoutingSection;

    #[test]
    fn test_bug011_iptables_selective_tproxy_routes_marked_lo_traffic() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.proxy_mode = "tproxy".into();
        store.settings.route_router_traffic = true;
        store.settings.selective_tproxy = true;
        store.sections.push(RoutingSection {
            id: "sec_ipt".into(),
            enabled: true,
            action: "connection".into(),
            connection_type: "proxy".into(),
            user_subnets: vec!["203.0.113.5/32".into()],
            ..Default::default()
        });
        let (v4, _) = compile_iptables_tproxy_ruleset(&store, false, 1053);
        assert!(v4.contains("-i lo -m mark --mark 0x10000000/0x10000000 -p tcp -j TPROXY"));
        assert!(v4.contains("-i lo -m mark --mark 0x10000000/0x10000000 -p udp -j TPROXY"));
        assert!(!v4.contains("--set-xmark 0x0/0x10000000"));
        assert!(!v4.contains("\n-A TACHYON_OUTPUT -p tcp -j MARK --set-mark 0x10000000"));
    }
}

fn compile_tun_family_ruleset(
    store: &RouterStoreData,
    ipv6: bool,
    ipv6_active: bool,
    dns_port: u16,
    caps: &EntwareNetCaps,
) -> String {
    let (_, _, excl_mac) = split_excluded_client_entries(&store.settings.excluded_ips);
    let has_excl_mac = !excl_mac.is_empty();
    let lan_ifaces = collect_managed_lan_ifaces(store);
    let mut bypass_ifaces = collect_tailscale_bypass_ifaces(store);
    let tun_if =
        sanitize_iface_name(&store.settings.tun_interface).unwrap_or_else(|| "tun0".to_string());
    if !bypass_ifaces.iter().any(|i| i == &tun_if) {
        bypass_ifaces.push(tun_if.clone());
    }
    let local_set = if ipv6 { IPSET_LOCAL_V6 } else { IPSET_LOCAL_V4 };
    #[cfg(feature = "parental")]
    let zero_trust_guest = guest_mode_has_active_rules(&store.guest_mode)
        && is_guest_mode_zero_trust(&store.guest_mode);
    #[cfg(not(feature = "parental"))]
    let zero_trust_guest = false;
    let webrtc_enabled = crate::store::effective_webrtc_leak_protect(store);

    let mut out = String::with_capacity(2048);

    // 1. *filter (all chain declarations + flushes BEFORE any -A rules)
    let _ = writeln!(out, "*filter");
    let _ = writeln!(out, ":TACHYON_INPUT - [0:0]");
    let _ = writeln!(out, ":TACHYON_FORWARD - [0:0]");
    if zero_trust_guest {
        let _ = writeln!(out, ":TACHYON_GUEST - [0:0]");
    }
    if webrtc_enabled {
        let _ = writeln!(out, ":TACHYON_WEBRTC - [0:0]");
    }
    let _ = writeln!(out, "-F TACHYON_INPUT");
    let _ = writeln!(out, "-F TACHYON_FORWARD");
    if zero_trust_guest {
        let _ = writeln!(out, "-F TACHYON_GUEST");
    }
    if webrtc_enabled {
        let _ = writeln!(out, "-F TACHYON_WEBRTC");
    }
    append_filter_input_chain(&mut out, store, &lan_ifaces, ipv6_active, dns_port);
    let policy_bypass: Vec<String> = bypass_ifaces
        .iter()
        .filter(|i| i.as_str() != tun_if.as_str())
        .cloned()
        .collect();
    append_filter_forward_policy_rules(
        &mut out,
        store,
        &policy_bypass,
        ipv6,
        ipv6_active,
        local_set,
        caps,
    );
    let _ = writeln!(out, "-A TACHYON_FORWARD -i {tun_if} -j ACCEPT");
    let _ = writeln!(out, "-A TACHYON_FORWARD -o {tun_if} -j ACCEPT");
    let _ = writeln!(out, "COMMIT");

    // 2. *nat (all chain declarations + flushes BEFORE any -A rules)
    let _ = writeln!(out, "*nat");
    let _ = writeln!(out, ":TACHYON_POSTROUTING - [0:0]");
    let _ = writeln!(out, ":TACHYON_DNS_NAT - [0:0]");
    let _ = writeln!(out, "-F TACHYON_POSTROUTING");
    let _ = writeln!(out, "-F TACHYON_DNS_NAT");
    if caps.has_masquerade {
        let _ = writeln!(out, "-A TACHYON_POSTROUTING -o {tun_if} -j MASQUERADE");
    }
    append_dns_nat_chain(
        &mut out,
        store,
        &lan_ifaces,
        &bypass_ifaces,
        ipv6,
        ipv6_active,
        dns_port,
        has_excl_mac,
        caps,
    );
    let _ = writeln!(out, "COMMIT");

    out
}

/// Compile IPv4 (and optional IPv6) `iptables-restore --noflush` rulesets for TUN mode
/// using explicit probed kernel capabilities.
pub fn compile_iptables_tun_ruleset_with_caps(
    store: &RouterStoreData,
    ipv6_active: bool,
    dns_port: u16,
    caps: &EntwareNetCaps,
) -> (String, Option<String>) {
    let v4 = compile_tun_family_ruleset(store, false, ipv6_active, dns_port, caps);
    let v6 =
        ipv6_active.then(|| compile_tun_family_ruleset(store, true, ipv6_active, dns_port, caps));
    (v4, v6)
}

/// Compile IPv4 (and optional IPv6) `iptables-restore --noflush` rulesets for TUN mode.
pub fn compile_iptables_tun_ruleset(
    store: &RouterStoreData,
    ipv6_active: bool,
    dns_port: u16,
) -> (String, Option<String>) {
    compile_iptables_tun_ruleset_with_caps(
        store,
        ipv6_active,
        dns_port,
        &EntwareNetCaps::full_for_preview(),
    )
}

/// Compile IPv6 leak-guard rules for `ip6tables-restore --noflush` when IPv6 is disabled or guarded.
pub fn compile_iptables_v6_leak_guard_ruleset(
    store: &RouterStoreData,
    caps: &EntwareNetCaps,
) -> String {
    let reject_target = if caps.has_reject { "REJECT" } else { "DROP" };
    let lan_ifaces = collect_managed_lan_ifaces(store);
    let mut out = String::with_capacity(512);
    let _ = writeln!(out, "*filter");
    let _ = writeln!(out, ":TACHYON_INPUT - [0:0]");
    let _ = writeln!(out, ":TACHYON_FORWARD - [0:0]");
    let _ = writeln!(out, "-F TACHYON_INPUT");
    let _ = writeln!(out, "-F TACHYON_FORWARD");
    let _ = writeln!(out, "-A TACHYON_INPUT -i lo -j RETURN");
    for lan in &lan_ifaces {
        let _ = writeln!(out, "-A TACHYON_INPUT -i {lan} -j RETURN");
    }
    let _ = writeln!(out, "-A TACHYON_FORWARD -p ipv6-icmp -j RETURN");
    for cidr in LOCAL_CIDRS_V6 {
        let _ = writeln!(out, "-A TACHYON_FORWARD -d {cidr} -j RETURN");
    }
    let _ = writeln!(out, "-A TACHYON_FORWARD -j {reject_target}");
    let _ = writeln!(out, "COMMIT");
    out
}

/// Compile fail-closed `*filter` `TACHYON_KILLSWITCH` chain for `iptables-restore --noflush`.
pub fn compile_iptables_kill_switch(interfaces: &[String]) -> String {
    let owned;
    let effective = if interfaces.is_empty() {
        owned = vec![crate::platform::detect_default_lan_iface()];
        owned.as_slice()
    } else {
        interfaces
    };

    let mut out = String::with_capacity(512);
    let _ = writeln!(out, "*filter");
    let _ = writeln!(out, ":TACHYON_KILLSWITCH - [0:0]");
    let _ = writeln!(out, ":TACHYON_KILLSWITCH_IN - [0:0]");
    let _ = writeln!(out, "-F TACHYON_KILLSWITCH");
    let _ = writeln!(out, "-F TACHYON_KILLSWITCH_IN");
    for src in effective {
        for dst in effective {
            let _ = writeln!(out, "-A TACHYON_KILLSWITCH -i {src} -o {dst} -j RETURN");
        }
        let _ = writeln!(out, "-A TACHYON_KILLSWITCH -i {src} -j DROP");
        let _ = writeln!(
            out,
            "-A TACHYON_KILLSWITCH_IN -i {src} -p udp --dport 53 -j DROP"
        );
        let _ = writeln!(
            out,
            "-A TACHYON_KILLSWITCH_IN -i {src} -p tcp --dport 53 -j DROP"
        );
        let _ = writeln!(
            out,
            "-A TACHYON_KILLSWITCH_IN -i {src} -p udp --dport 853 -j DROP"
        );
        let _ = writeln!(
            out,
            "-A TACHYON_KILLSWITCH_IN -i {src} -p tcp --dport 853 -j DROP"
        );
    }
    let _ = writeln!(out, "COMMIT");
    out
}

/// Render a human-readable preview of the compiled `ipset` + `iptables` rules for CLI `compile_iptables`.
pub fn compile_iptables_preview(store: &RouterStoreData) -> String {
    let wan6 = crate::store::detect_wan6_runtime_available();
    let ipv6_state = crate::store::resolve_effective_ipv6_state(&store.settings, wan6);
    let ipv6_active = ipv6_state.is_active();
    let dns_port = effective_entware_dns_port(store);

    let mut out = String::with_capacity(4096);
    let _ = writeln!(
        out,
        "# tachyon iptables preview (platform={}, firewall={}, mode={}, ipv6_active={}, entware_dns_mode={}, entware_dns_port={})",
        crate::platform::detect_platform().as_str(),
        crate::platform::firewall_kind().as_str(),
        store.settings.proxy_mode,
        ipv6_active,
        store.settings.entware_dns_mode,
        dns_port,
    );
    if store.settings.proxy_mode == "socks" {
        let _ = writeln!(out, "# proxy_mode=socks: no iptables interception rules");
        return out;
    }

    let _ = writeln!(out, "\n# === ipset restore -! ===");
    out.push_str(&compile_ipset_restore_script(store, ipv6_active));

    let (v4, v6) = if store.settings.proxy_mode == "tun" {
        compile_iptables_tun_ruleset(store, ipv6_active, dns_port)
    } else {
        compile_iptables_tproxy_ruleset(store, ipv6_active, dns_port)
    };
    let _ = writeln!(out, "\n# === iptables-restore --noflush (IPv4) ===");
    out.push_str(&v4);
    if let Some(v6_rules) = v6 {
        let _ = writeln!(out, "\n# === ip6tables-restore --noflush (IPv6) ===");
        out.push_str(&v6_rules);
    }
    out
}

async fn run_stdin_command(bin: &str, args: &[&str], stdin_data: &str) -> anyhow::Result<()> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|e| anyhow::anyhow!("failed to spawn `{bin} {}`: {e}", args.join(" ")))?;
    let mut write_err_opt = None;
    if let Some(mut stdin) = child.stdin.take() {
        if let Err(write_err) = stdin.write_all(stdin_data.as_bytes()).await {
            write_err_opt = Some(write_err);
        }
        // Close stdin so the child finishes and flushes stderr instead of getting killed early.
        drop(stdin);
    }
    let out = match tokio::time::timeout(CMD_TIMEOUT, child.wait_with_output()).await {
        Ok(res) => {
            res.map_err(|e| anyhow::anyhow!("`{bin} {}` wait failed: {e}", args.join(" ")))?
        }
        Err(_) => anyhow::bail!(
            "`{bin} {}` timed out after {}ms",
            args.join(" "),
            CMD_TIMEOUT.as_millis()
        ),
    };
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let detail = err.trim();
        if detail.is_empty() {
            if let Some(we) = write_err_opt {
                anyhow::bail!("`{bin} {}` failed ({we})", args.join(" "));
            }
            anyhow::bail!(
                "`{bin} {}` failed with status {}",
                args.join(" "),
                out.status
            );
        }
        anyhow::bail!("`{bin} {}` failed: {detail}", args.join(" "));
    }
    if let Some(we) = write_err_opt {
        anyhow::bail!("`{bin} {}` stdin write failed: {we}", args.join(" "));
    }
    Ok(())
}

fn expand_iptables_ip_spec(spec: &str, ipv6: bool) -> Vec<String> {
    let clean = spec.trim();
    if clean.is_empty() {
        return Vec::new();
    }
    if let Some((start_raw, end_raw)) = clean.split_once('-') {
        if ipv6 {
            if let (Ok(s), Ok(e)) = (
                start_raw.trim().parse::<std::net::Ipv6Addr>(),
                end_raw.trim().parse::<std::net::Ipv6Addr>(),
            ) {
                return crate::net_stack::expand_ipv6_range_to_cidrs(s, e);
            }
        } else if let (Ok(s), Ok(e)) = (
            start_raw.trim().parse::<std::net::Ipv4Addr>(),
            end_raw.trim().parse::<std::net::Ipv4Addr>(),
        ) {
            return crate::net_stack::expand_ipv4_range_to_cidrs(s, e);
        }
        return Vec::new();
    }
    if let Some((ip_part, prefix_part)) = clean.split_once('/') {
        let Ok(prefix) = prefix_part.trim().parse::<u8>() else {
            return Vec::new();
        };
        if ipv6 {
            if ip_part.trim().parse::<std::net::Ipv6Addr>().is_ok() && prefix <= 128 {
                return vec![format!("{}/{prefix}", ip_part.trim())];
            }
        } else if ip_part.trim().parse::<std::net::Ipv4Addr>().is_ok() && prefix <= 32 {
            return vec![format!("{}/{prefix}", ip_part.trim())];
        }
        return Vec::new();
    }
    if ipv6 {
        if clean.parse::<std::net::Ipv6Addr>().is_ok() {
            return vec![clean.to_string()];
        }
    } else if clean.parse::<std::net::Ipv4Addr>().is_ok() {
        return vec![clean.to_string()];
    }
    Vec::new()
}

fn expand_iptables_ip_spec_list(items: &[String], ipv6: bool) -> Vec<String> {
    let mut out = Vec::with_capacity(items.len());
    let mut seen = std::collections::HashSet::with_capacity(items.len());
    for item in items {
        for cidr in expand_iptables_ip_spec(item, ipv6) {
            if seen.insert(cidr.clone()) {
                out.push(cidr);
            }
        }
    }
    out
}

async fn run_iptables_status(bin: &str, args: &[&str]) -> bool {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    run_status_with_timeout(&mut cmd, CMD_TIMEOUT)
        .await
        .is_ok_and(|s| s.success())
}

fn is_xtables_lock_error(stderr: &str) -> bool {
    let lc = stderr.to_ascii_lowercase();
    lc.contains("xtables lock") || lc.contains("another app is currently holding")
}

fn is_missing_table_error(stderr: &str) -> bool {
    let lc = stderr.to_ascii_lowercase();
    lc.contains("table does not exist")
        || lc.contains("can't initialize")
        || lc.contains("no chain/target/match")
}

async fn run_iptables_output(bin: &str, args: &[&str]) -> Result<String, String> {
    for attempt in 0..4u32 {
        let mut cmd = Command::new(bin);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let out = match tokio::time::timeout(CMD_TIMEOUT, cmd.output()).await {
            Ok(Ok(o)) => o,
            Ok(Err(e)) => return Err(format!("{bin} {}: {e}", args.join(" "))),
            Err(_) => {
                return Err(format!(
                    "{bin} {} timed out after {}ms",
                    args.join(" "),
                    CMD_TIMEOUT.as_millis()
                ));
            }
        };
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if attempt < 3 && is_xtables_lock_error(&err) {
            tokio::time::sleep(Duration::from_millis(50 * u64::from(attempt + 1))).await;
            continue;
        }
        let detail = if err.is_empty() {
            format!("exit code {}", out.status.code().unwrap_or(-1))
        } else {
            err
        };
        return Err(format!("{bin} {}: {detail}", args.join(" ")));
    }
    Err(format!("{bin} {}: retry exhausted", args.join(" ")))
}

static LAST_CAPS_INITIALIZED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static LAST_CAPS_SOCKET_MATCH: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(true);
static LAST_CAPS_REDIRECT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static LAST_CAPS_ADDRTYPE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static IPTABLES_CHECK_LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> =
    std::sync::OnceLock::new();

const TPROXY_MANGLE_INPUT_ACCEPT_ARGS: [&str; 11] = [
    "-m",
    "mark",
    "--mark",
    TPROXY_FWMARK_MASKED,
    "-m",
    "addrtype",
    "!",
    "--dst-type",
    "LOCAL",
    "-j",
    "ACCEPT",
];

fn iptables_check_lock() -> &'static tokio::sync::Mutex<()> {
    IPTABLES_CHECK_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn line_matches_tproxy_mangle_input_accept(line: &str) -> bool {
    let trimmed = line.trim();
    if !trimmed.starts_with("-A INPUT ") || !trimmed.ends_with(" -j ACCEPT") {
        return false;
    }
    let has_mark = trimmed.contains("--mark 0x04000000/0x04000000")
        || trimmed.contains("--mark 0x4000000/0x4000000");
    let has_non_local = trimmed.contains("-m addrtype ! --dst-type LOCAL")
        || (trimmed.contains("-m addrtype") && trimmed.contains("! --dst-type LOCAL"));
    has_mark && has_non_local
}

pub(crate) fn mangle_input_accept_is_first(mangle_s: &str) -> bool {
    let first_input = mangle_s
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("-A INPUT "));
    first_input.is_some_and(line_matches_tproxy_mangle_input_accept)
}

async fn ensure_tproxy_mangle_input_accept_first(bin: &str) -> bool {
    if let Ok(existing) = run_iptables_output(bin, &["-t", "mangle", "-S", "INPUT"]).await {
        let count = existing
            .lines()
            .filter(|l| line_matches_tproxy_mangle_input_accept(l))
            .count();
        if count == 1 && mangle_input_accept_is_first(&existing) {
            return true;
        }
    }
    remove_iptables_jump_all(bin, "mangle", "INPUT", &TPROXY_MANGLE_INPUT_ACCEPT_ARGS).await;
    let mut insert_args = Vec::with_capacity(TPROXY_MANGLE_INPUT_ACCEPT_ARGS.len() + 5);
    insert_args.extend(["-t", "mangle", "-I", "INPUT", "1"]);
    insert_args.extend_from_slice(&TPROXY_MANGLE_INPUT_ACCEPT_ARGS);
    run_iptables_status(bin, &insert_args).await
}

async fn remove_tproxy_mangle_input_accept(bin: &str) {
    remove_iptables_jump_all(bin, "mangle", "INPUT", &TPROXY_MANGLE_INPUT_ACCEPT_ARGS).await;
}

async fn ensure_iptables_jump(bin: &str, table: &str, chain: &str, rule_args: &[&str]) -> bool {
    let mut check_args = Vec::with_capacity(rule_args.len() + 4);
    check_args.extend(["-t", table, "-C", chain]);
    check_args.extend_from_slice(rule_args);
    if run_iptables_status(bin, &check_args).await {
        return true;
    }
    let mut insert_args = Vec::with_capacity(rule_args.len() + 5);
    insert_args.extend(["-t", table, "-I", chain, "1"]);
    insert_args.extend_from_slice(rule_args);
    run_iptables_status(bin, &insert_args).await
}

async fn remove_iptables_jump_all(bin: &str, table: &str, chain: &str, rule_args: &[&str]) {
    let mut del_args = Vec::with_capacity(rule_args.len() + 4);
    del_args.extend(["-t", table, "-D", chain]);
    del_args.extend_from_slice(rule_args);
    for _ in 0..8 {
        if !run_iptables_status(bin, &del_args).await {
            break;
        }
    }
}

async fn flush_and_delete_chain(bin: &str, table: &str, chain: &str) {
    let _ = run_iptables_status(bin, &["-t", table, "-F", chain]).await;
    let _ = run_iptables_status(bin, &["-t", table, "-X", chain]).await;
}

fn strip_nat_section_from_restore(script: &str) -> String {
    let mut out = String::with_capacity(script.len());
    let mut skip_nat = false;
    for line in script.lines() {
        let trimmed = line.trim();
        if trimmed == "*nat" {
            skip_nat = true;
            continue;
        }
        if skip_nat {
            if trimmed == "COMMIT" {
                skip_nat = false;
            }
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

async fn apply_tproxy_policy_routes(
    store: &RouterStoreData,
    ipv6_active: bool,
) -> anyhow::Result<()> {
    let fakeip_v6 = if store.settings.fakeip_inet6_range.trim().is_empty() {
        "fc00::/18"
    } else {
        store.settings.fakeip_inet6_range.trim()
    };
    cleanup_policy_rules_for(Some(fakeip_v6)).await;

    run_checked_ip(&[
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
    ])
    .await?;
    run_checked_ip(&[
        "rule",
        "add",
        "fwmark",
        TPROXY_FWMARK_MASKED,
        "table",
        TPROXY_ROUTE_TABLE,
        "pref",
        TPROXY_RULE_PRIO_LAN,
    ])
    .await?;
    run_checked_ip(&[
        "rule",
        "add",
        "fwmark",
        ROUTER_TPROXY_FWMARK_MASKED,
        "table",
        TPROXY_ROUTE_TABLE,
        "pref",
        TPROXY_RULE_PRIO_ROUTER,
    ])
    .await?;
    run_checked_ip(&[
        "route",
        "replace",
        "local",
        "0.0.0.0/0",
        "dev",
        "lo",
        "table",
        TPROXY_ROUTE_TABLE,
    ])
    .await?;

    if ipv6_active {
        let _ = run_checked_ip(&[
            "-6",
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
        ])
        .await;
        let _ = run_checked_ip(&[
            "-6",
            "rule",
            "add",
            "fwmark",
            TPROXY_FWMARK_MASKED,
            "table",
            TPROXY_ROUTE_TABLE,
            "pref",
            TPROXY_RULE_PRIO_LAN,
        ])
        .await;
        let _ = run_checked_ip(&[
            "-6",
            "rule",
            "add",
            "fwmark",
            ROUTER_TPROXY_FWMARK_MASKED,
            "table",
            TPROXY_ROUTE_TABLE,
            "pref",
            TPROXY_RULE_PRIO_ROUTER,
        ])
        .await;
        let _ = run_checked_ip(&[
            "-6",
            "route",
            "replace",
            "local",
            "::/0",
            "dev",
            "lo",
            "table",
            TPROXY_ROUTE_TABLE,
        ])
        .await;
        if store.settings.fakeip_enabled {
            let _ = run_checked_ip(&["-6", "route", "replace", fakeip_v6, "dev", "lo"]).await;
        }
    }
    Ok(())
}

fn resolve_required_ipset_bin(
    caps: &EntwareNetCaps,
    finder: impl FnOnce() -> Option<String>,
) -> anyhow::Result<Option<String>> {
    if !caps.has_set {
        return Ok(None);
    }
    match finder() {
        Some(bin) => Ok(Some(bin)),
        None => anyhow::bail!(
            "ipset binary not found (checked /usr/sbin, /sbin, /opt/sbin, /opt/bin; install via: opkg install ipset)"
        ),
    }
}

#[cfg(target_os = "linux")]
async fn acquire_iptables_apply_lock() -> Option<std::fs::File> {
    use std::os::fd::AsRawFd as _;
    const LOCK_EX: i32 = 2;
    const LOCK_NB: i32 = 4;
    unsafe extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }
    let lock_path = crate::store::runtime_state_dir().join("net_stack.lock");
    let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
    else {
        return None;
    };
    for _ in 0..400u16 {
        let rc = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) };
        if rc == 0 {
            return Some(file);
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    None
}

async fn ensure_required_iptables_jump(
    bin: &str,
    table: &str,
    chain: &str,
    rule_args: &[&str],
) -> anyhow::Result<()> {
    if ensure_iptables_jump(bin, table, chain, rule_args).await {
        return Ok(());
    }
    anyhow::bail!(
        "`{bin} -t {table} -I {chain} 1 {}` failed to install required jump rule",
        rule_args.join(" ")
    );
}

/// Apply `ipset`, `iptables-restore --noflush`, idempotent jump hooks, and policy routing.
pub async fn apply_iptables_network_stack(store: &RouterStoreData) -> anyhow::Result<()> {
    if cfg!(not(target_os = "linux")) {
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    let _net_stack_lock = acquire_iptables_apply_lock().await;
    if store.settings.proxy_mode == "socks" {
        teardown_iptables_network_stack().await;
        return Ok(());
    }

    ensure_bridge_netfilter_disabled().await;

    for module in [
        "ip_set",
        "ip_set_hash_net",
        "ip_set_hash_mac",
        "xt_set",
        "xt_TPROXY",
        "xt_socket",
        "xt_mark",
        "xt_owner",
        "xt_addrtype",
        "xt_conntrack",
        "xt_multiport",
        "xt_mac",
        "xt_limit",
        "ipt_REJECT",
        "ipt_REDIRECT",
        "ipt_MASQUERADE",
    ] {
        try_modprobe_quiet(module).await;
    }

    let caps = tokio::task::spawn_blocking(probe_entware_net_caps).await?;
    let Some(ipt_bin) = caps.iptables_bin.as_deref() else {
        anyhow::bail!("iptables binary not found (checked /usr/sbin, /sbin, /opt/sbin, /opt/bin)");
    };
    let Some(ipt_restore_bin) = caps.iptables_restore_bin.as_deref() else {
        anyhow::bail!("iptables-restore binary not found (install via: opkg install iptables)");
    };

    if store.settings.proxy_mode == "tproxy" && !caps.has_tproxy {
        let hint = if caps.has_tun {
            "Kernel module xt_TPROXY is unavailable (/proc/net/ip_tables_targets has no TPROXY). Switch proxy_mode to 'tun' (available via /dev/net/tun) or install the router's xt_TPROXY kernel package."
        } else {
            "Kernel module xt_TPROXY is unavailable (/proc/net/ip_tables_targets has no TPROXY) and /dev/net/tun is missing. Install kernel netfilter TPROXY/TUN modules or switch proxy_mode to 'socks'."
        };
        anyhow::bail!("{hint}");
    }
    if store.settings.proxy_mode == "tun" && !caps.has_tun {
        anyhow::bail!(
            "/dev/net/tun is unavailable for TUN mode. Load the tun kernel module or switch proxy_mode."
        );
    }

    let wan6_cache = tokio::task::spawn_blocking(crate::store::probe_wan6_runtime_state).await?;
    let ipv6_state =
        crate::store::resolve_effective_ipv6_state(&store.settings, wan6_cache.wan6_available);
    let ipv6_active = ipv6_state.is_active() && caps.has_ip6tables;
    let ipv6_mode_off = crate::store::normalize_ipv6_mode(&store.settings.ipv6_mode) == "off";
    let forward_guard = (ipv6_state.is_leak_guard() || ipv6_mode_off) && caps.has_ip6tables;
    let dns_port = effective_entware_dns_port(store);

    // 1. Atomic ipset restore (if kernel xt_set is active; fail clearly if ipset binary is absent)
    LAST_CAPS_SOCKET_MATCH.store(caps.has_socket_match, std::sync::atomic::Ordering::Relaxed);
    LAST_CAPS_REDIRECT.store(caps.has_redirect, std::sync::atomic::Ordering::Relaxed);
    LAST_CAPS_ADDRTYPE.store(caps.has_addrtype, std::sync::atomic::Ordering::Relaxed);
    LAST_CAPS_INITIALIZED.store(true, std::sync::atomic::Ordering::Relaxed);
    if let Some(ipset_bin) = resolve_required_ipset_bin(&caps, || {
        find_bin_with_path_fallback(IPSET_BIN_CANDIDATES, "ipset")
    })? {
        let ipset_script = compile_ipset_restore_script(store, ipv6_active);
        run_stdin_command(&ipset_bin, &["restore", "-!"], &ipset_script).await?;
    }

    // 2. Compile & atomically restore TACHYON_* chains without flushing firmware rules
    let is_tun = store.settings.proxy_mode == "tun";
    let (v4_rules, v6_rules_opt) = if is_tun {
        compile_iptables_tun_ruleset_with_caps(store, ipv6_active, dns_port, &caps)
    } else {
        compile_iptables_tproxy_ruleset_with_caps(store, ipv6_active, dns_port, &caps)
    };
    run_stdin_command(ipt_restore_bin, &["--noflush"], &v4_rules).await?;

    // 3. Idempotent jump rules in built-in chains
    if is_tun {
        remove_iptables_jump_all(
            ipt_bin,
            "mangle",
            "PREROUTING",
            &["-j", "TACHYON_PREROUTING"],
        )
        .await;
        remove_iptables_jump_all(
            ipt_bin,
            "mangle",
            "PREROUTING",
            &["-p", "tcp", "-m", "socket", "-j", "TACHYON_DIVERT"],
        )
        .await;
        remove_iptables_jump_all(ipt_bin, "mangle", "OUTPUT", &["-j", "TACHYON_OUTPUT"]).await;
        remove_tproxy_mangle_input_accept(ipt_bin).await;
        if let Some(ip6_bin) = caps.ip6tables_bin.as_deref() {
            remove_tproxy_mangle_input_accept(ip6_bin).await;
        }
        ensure_required_iptables_jump(ipt_bin, "filter", "INPUT", &["-j", "TACHYON_INPUT"]).await?;
        ensure_required_iptables_jump(ipt_bin, "filter", "FORWARD", &["-j", "TACHYON_FORWARD"])
            .await?;
        ensure_required_iptables_jump(
            ipt_bin,
            "nat",
            "POSTROUTING",
            &["-j", "TACHYON_POSTROUTING"],
        )
        .await?;
        if caps.has_redirect {
            ensure_required_iptables_jump(ipt_bin, "nat", "PREROUTING", &["-j", "TACHYON_DNS_NAT"])
                .await?;
        }
        cleanup_policy_rules().await;
        crate::net_stack::tun_guard_sync(store).await;
    } else {
        remove_iptables_jump_all(
            ipt_bin,
            "nat",
            "POSTROUTING",
            &["-j", "TACHYON_POSTROUTING"],
        )
        .await;
        ensure_required_iptables_jump(
            ipt_bin,
            "mangle",
            "PREROUTING",
            &["-j", "TACHYON_PREROUTING"],
        )
        .await?;
        if caps.has_addrtype {
            ensure_tproxy_mangle_input_accept_first(ipt_bin).await;
        } else {
            remove_tproxy_mangle_input_accept(ipt_bin).await;
        }
        if caps.has_socket_match {
            ensure_required_iptables_jump(
                ipt_bin,
                "mangle",
                "PREROUTING",
                &["-p", "tcp", "-m", "socket", "-j", "TACHYON_DIVERT"],
            )
            .await?;
        }
        ensure_required_iptables_jump(ipt_bin, "mangle", "OUTPUT", &["-j", "TACHYON_OUTPUT"])
            .await?;
        if caps.has_redirect {
            ensure_required_iptables_jump(ipt_bin, "nat", "PREROUTING", &["-j", "TACHYON_DNS_NAT"])
                .await?;
        }
        ensure_required_iptables_jump(ipt_bin, "filter", "INPUT", &["-j", "TACHYON_INPUT"]).await?;
        ensure_required_iptables_jump(ipt_bin, "filter", "FORWARD", &["-j", "TACHYON_FORWARD"])
            .await?;
        apply_tproxy_policy_routes(store, ipv6_active).await?;
    }

    // 4. Optional IPv6 restore (or IPv6 leak guard when IPv6 is disabled/guarded)
    if let (Some(v6_rules), Some(ip6_bin), Some(ip6_restore_bin)) = (
        v6_rules_opt,
        caps.ip6tables_bin.as_deref(),
        caps.ip6tables_restore_bin.as_deref(),
    ) {
        let mut ip6_nat_ok = true;
        if let Err(err) = run_stdin_command(ip6_restore_bin, &["--noflush"], &v6_rules).await {
            let without_nat = strip_nat_section_from_restore(&v6_rules);
            if run_stdin_command(ip6_restore_bin, &["--noflush"], &without_nat)
                .await
                .is_ok()
            {
                ip6_nat_ok = false;
                eprintln!(
                    "[tachyon] ip6tables *nat unsupported on this kernel ({err:#}); applied IPv6 mangle+filter only"
                );
            } else {
                eprintln!("[tachyon] ip6tables-restore skipped: {err:#}");
                ip6_nat_ok = false;
            }
        }
        if is_tun {
            ensure_iptables_jump(ip6_bin, "filter", "INPUT", &["-j", "TACHYON_INPUT"]).await;
            ensure_iptables_jump(ip6_bin, "filter", "FORWARD", &["-j", "TACHYON_FORWARD"]).await;
            if ip6_nat_ok && caps.has_redirect {
                ensure_iptables_jump(
                    ip6_bin,
                    "nat",
                    "POSTROUTING",
                    &["-j", "TACHYON_POSTROUTING"],
                )
                .await;
                ensure_iptables_jump(ip6_bin, "nat", "PREROUTING", &["-j", "TACHYON_DNS_NAT"])
                    .await;
            }
        } else {
            ensure_iptables_jump(
                ip6_bin,
                "mangle",
                "PREROUTING",
                &["-j", "TACHYON_PREROUTING"],
            )
            .await;
            if caps.has_addrtype {
                ensure_tproxy_mangle_input_accept_first(ip6_bin).await;
            } else {
                remove_tproxy_mangle_input_accept(ip6_bin).await;
            }
            if caps.has_socket_match {
                ensure_iptables_jump(
                    ip6_bin,
                    "mangle",
                    "PREROUTING",
                    &["-p", "tcp", "-m", "socket", "-j", "TACHYON_DIVERT"],
                )
                .await;
            }
            ensure_iptables_jump(ip6_bin, "mangle", "OUTPUT", &["-j", "TACHYON_OUTPUT"]).await;
            if ip6_nat_ok && caps.has_redirect {
                ensure_iptables_jump(ip6_bin, "nat", "PREROUTING", &["-j", "TACHYON_DNS_NAT"])
                    .await;
            }
            ensure_iptables_jump(ip6_bin, "filter", "INPUT", &["-j", "TACHYON_INPUT"]).await;
            ensure_iptables_jump(ip6_bin, "filter", "FORWARD", &["-j", "TACHYON_FORWARD"]).await;
        }
    } else if forward_guard
        && let (Some(ip6_bin), Some(ip6_restore_bin)) = (
            caps.ip6tables_bin.as_deref(),
            caps.ip6tables_restore_bin.as_deref(),
        )
    {
        let guard_rules = compile_iptables_v6_leak_guard_ruleset(store, &caps);
        if run_stdin_command(ip6_restore_bin, &["--noflush"], &guard_rules)
            .await
            .is_ok()
        {
            ensure_iptables_jump(ip6_bin, "filter", "INPUT", &["-j", "TACHYON_INPUT"]).await;
            ensure_iptables_jump(ip6_bin, "filter", "FORWARD", &["-j", "TACHYON_FORWARD"]).await;
        }
    }

    Ok(())
}

/// Idempotently reconcile iptables/ipset/policy-routing state (invoked by NDM/Merlin hooks).
pub async fn reconcile_iptables_network_stack(store: &RouterStoreData) -> anyhow::Result<()> {
    apply_iptables_network_stack(store).await
}

async fn teardown_family_iptables(bin: &str) {
    remove_tproxy_mangle_input_accept(bin).await;
    remove_iptables_jump_all(
        bin,
        "mangle",
        "PREROUTING",
        &["-p", "tcp", "-m", "socket", "-j", "TACHYON_DIVERT"],
    )
    .await;
    remove_iptables_jump_all(bin, "mangle", "PREROUTING", &["-j", "TACHYON_PREROUTING"]).await;
    remove_iptables_jump_all(bin, "mangle", "OUTPUT", &["-j", "TACHYON_OUTPUT"]).await;
    remove_iptables_jump_all(bin, "nat", "PREROUTING", &["-j", "TACHYON_DNS_NAT"]).await;
    remove_iptables_jump_all(bin, "nat", "POSTROUTING", &["-j", "TACHYON_POSTROUTING"]).await;
    remove_iptables_jump_all(bin, "filter", "INPUT", &["-j", "TACHYON_INPUT"]).await;
    remove_iptables_jump_all(bin, "filter", "FORWARD", &["-j", "TACHYON_FORWARD"]).await;

    for (table, chain) in [
        ("mangle", "TACHYON_DIVERT"),
        ("mangle", "TACHYON_PREROUTING"),
        ("mangle", "TACHYON_TPROXY"),
        ("mangle", "TACHYON_OUTPUT"),
        ("nat", "TACHYON_DNS_NAT"),
        ("nat", "TACHYON_POSTROUTING"),
        ("filter", "TACHYON_INPUT"),
        ("filter", "TACHYON_FORWARD"),
        ("filter", "TACHYON_GUEST"),
        ("filter", "TACHYON_WEBRTC"),
    ] {
        flush_and_delete_chain(bin, table, chain).await;
    }
}

/// Remove all `TACHYON_*` jumps, chains, ipsets, and TProxy policy routing rules.
pub async fn teardown_iptables_network_stack() {
    if cfg!(not(target_os = "linux")) {
        return;
    }
    if let (Some(ipt_bin), _) = select_iptables_pair(false) {
        teardown_family_iptables(&ipt_bin).await;
    }
    if let (Some(ip6_bin), _) = select_iptables_pair(true) {
        teardown_family_iptables(&ip6_bin).await;
    }
    if let Some(ipset_bin) = find_bin_with_path_fallback(IPSET_BIN_CANDIDATES, "ipset") {
        for set_name in [
            IPSET_LOCAL_V4,
            IPSET_EXCL_SRC_V4,
            IPSET_EXCL_MAC,
            IPSET_LOCAL_V6,
            IPSET_EXCL_SRC_V6,
        ] {
            let mut cmd = Command::new(&ipset_bin);
            cmd.args(["destroy", set_name])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let _ = run_status_with_timeout(&mut cmd, CMD_TIMEOUT).await;
        }
    }
    cleanup_policy_rules().await;
}

/// Activate fail-closed `TACHYON_KILLSWITCH` chain when direct fallback is vetoed.
pub async fn hold_iptables_kill_switch(store: &RouterStoreData) -> Option<String> {
    let Some(veto) = direct_fallback_veto(store) else {
        remove_iptables_kill_switch().await;
        return None;
    };
    if cfg!(target_os = "linux") {
        let ifaces = kill_switch_source_interfaces(&store.settings);
        let rules = compile_iptables_kill_switch(&ifaces);
        if let (Some(ipt_bin), Some(ipt_restore)) = select_iptables_pair(false)
            && run_stdin_command(&ipt_restore, &["--noflush"], &rules)
                .await
                .is_ok()
        {
            ensure_iptables_jump(&ipt_bin, "filter", "FORWARD", &["-j", "TACHYON_KILLSWITCH"])
                .await;
            ensure_iptables_jump(
                &ipt_bin,
                "filter",
                "INPUT",
                &["-j", "TACHYON_KILLSWITCH_IN"],
            )
            .await;
        }
        if let (Some(ip6_bin), Some(ip6_restore)) = select_iptables_pair(true)
            && run_stdin_command(&ip6_restore, &["--noflush"], &rules)
                .await
                .is_ok()
        {
            ensure_iptables_jump(&ip6_bin, "filter", "FORWARD", &["-j", "TACHYON_KILLSWITCH"])
                .await;
            ensure_iptables_jump(
                &ip6_bin,
                "filter",
                "INPUT",
                &["-j", "TACHYON_KILLSWITCH_IN"],
            )
            .await;
        }
    }
    Some(veto)
}

/// Open the kill-switch gate after the network stack and core are healthy.
pub async fn release_iptables_kill_switch(_store: &RouterStoreData) {
    if cfg!(not(target_os = "linux")) {
        return;
    }
    for bin in [select_iptables_pair(false).0, select_iptables_pair(true).0]
        .into_iter()
        .flatten()
    {
        remove_iptables_jump_all(&bin, "filter", "FORWARD", &["-j", "TACHYON_KILLSWITCH"]).await;
        remove_iptables_jump_all(&bin, "filter", "INPUT", &["-j", "TACHYON_KILLSWITCH_IN"]).await;
    }
}

/// Completely remove `TACHYON_KILLSWITCH` jump and chain.
pub async fn remove_iptables_kill_switch() {
    if cfg!(not(target_os = "linux")) {
        return;
    }
    for bin in [select_iptables_pair(false).0, select_iptables_pair(true).0]
        .into_iter()
        .flatten()
    {
        remove_iptables_jump_all(&bin, "filter", "FORWARD", &["-j", "TACHYON_KILLSWITCH"]).await;
        remove_iptables_jump_all(&bin, "filter", "INPUT", &["-j", "TACHYON_KILLSWITCH_IN"]).await;
        flush_and_delete_chain(&bin, "filter", "TACHYON_KILLSWITCH").await;
        flush_and_delete_chain(&bin, "filter", "TACHYON_KILLSWITCH_IN").await;
    }
}

fn iptables_s_has_chain(table_s: &str, chain: &str) -> bool {
    table_s.lines().any(|line| {
        let mut parts = line.split_whitespace();
        parts.next() == Some("-N") && parts.next() == Some(chain)
    })
}

fn iptables_s_has_jump(table_s: &str, chain: &str, target: &str) -> bool {
    table_s.lines().any(|line| {
        let mut parts = line.split_whitespace();
        if parts.next() != Some("-A") || parts.next() != Some(chain) {
            return false;
        }
        let mut prev = "";
        for tok in parts {
            if prev == "-j" && tok == target {
                return true;
            }
            prev = tok;
        }
        false
    })
}

/// Detailed result of `iptables` / `ip6tables` chain and jump inspection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IptablesActiveCheck {
    pub active: bool,
    pub ipv4_ok: bool,
    pub ipv6_ok: bool,
    pub ipv6_checked: bool,
    pub iptables_bin: Option<String>,
    pub ip6tables_bin: Option<String>,
    pub missing: Vec<String>,
    pub errors: Vec<String>,
}

fn check_required_jump(
    family: &str,
    table: &str,
    table_s: &str,
    chain: &str,
    target: &str,
    missing: &mut Vec<String>,
) {
    if !iptables_s_has_jump(table_s, chain, target) {
        if iptables_s_has_chain(table_s, target) {
            missing.push(format!("{family} {table}: {chain} -> {target}"));
        } else {
            missing.push(format!(
                "{family} {table}: {chain} -> {target} (chain {target} missing)"
            ));
        }
    }
}

/// Pure evaluator of `iptables -t mangle|filter|nat -S` listings for a single IP family.
/// Returns `(ok, missing_jumps)` with human-readable descriptions of every missing jump/chain.
#[allow(clippy::too_many_arguments)]
pub(crate) fn evaluate_iptables_s_family(
    family: &str,
    proxy_mode: &str,
    mangle_s: &str,
    filter_s: &str,
    nat_s: Option<&str>,
    require_divert: bool,
    require_dns_nat: bool,
) -> (bool, Vec<String>) {
    evaluate_iptables_s_family_ext(
        family,
        proxy_mode,
        mangle_s,
        filter_s,
        nat_s,
        require_divert,
        require_dns_nat,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn evaluate_iptables_s_family_ext(
    family: &str,
    proxy_mode: &str,
    mangle_s: &str,
    filter_s: &str,
    nat_s: Option<&str>,
    require_divert: bool,
    require_dns_nat: bool,
    require_mangle_input_accept: bool,
) -> (bool, Vec<String>) {
    let mut missing = Vec::new();
    let mode = proxy_mode.trim().to_ascii_lowercase();
    if mode == "socks" {
        return (true, missing);
    }

    let is_tun = match mode.as_str() {
        "tproxy" | "redirect" => false,
        "tun" => true,
        _ => {
            nat_s.is_some_and(|n| iptables_s_has_jump(n, "POSTROUTING", "TACHYON_POSTROUTING"))
                && !iptables_s_has_chain(mangle_s, "TACHYON_PREROUTING")
        }
    };

    if is_tun {
        check_required_jump(
            family,
            "filter",
            filter_s,
            "FORWARD",
            "TACHYON_FORWARD",
            &mut missing,
        );
        if let Some(nat) = nat_s {
            check_required_jump(
                family,
                "nat",
                nat,
                "POSTROUTING",
                "TACHYON_POSTROUTING",
                &mut missing,
            );
            if require_dns_nat {
                check_required_jump(
                    family,
                    "nat",
                    nat,
                    "PREROUTING",
                    "TACHYON_DNS_NAT",
                    &mut missing,
                );
            }
        }
    } else {
        check_required_jump(
            family,
            "mangle",
            mangle_s,
            "PREROUTING",
            "TACHYON_PREROUTING",
            &mut missing,
        );
        if require_divert {
            check_required_jump(
                family,
                "mangle",
                mangle_s,
                "PREROUTING",
                "TACHYON_DIVERT",
                &mut missing,
            );
        }
        check_required_jump(
            family,
            "mangle",
            mangle_s,
            "OUTPUT",
            "TACHYON_OUTPUT",
            &mut missing,
        );
        if require_mangle_input_accept && !mangle_input_accept_is_first(mangle_s) {
            missing.push(format!(
                "{family} mangle: INPUT[1] non-LOCAL TProxy mark ACCEPT"
            ));
        }
        check_required_jump(
            family,
            "filter",
            filter_s,
            "FORWARD",
            "TACHYON_FORWARD",
            &mut missing,
        );
        if require_dns_nat && let Some(nat) = nat_s {
            check_required_jump(
                family,
                "nat",
                nat,
                "PREROUTING",
                "TACHYON_DNS_NAT",
                &mut missing,
            );
        }
    }

    (missing.is_empty(), missing)
}

/// Pure evaluator of `iptables -t mangle|filter|nat -S` listings.
/// In `tproxy`/`redirect` mode ALL required jumps (`mangle/PREROUTING` -> `TACHYON_PREROUTING`
/// and `TACHYON_DIVERT` when socket match is supported, `mangle/OUTPUT` -> `TACHYON_OUTPUT`,
/// `filter/FORWARD` -> `TACHYON_FORWARD`, `nat/PREROUTING` -> `TACHYON_DNS_NAT` when REDIRECT
/// is supported) must be present simultaneously (`&&`, never `||`).
#[allow(dead_code)]
pub(crate) fn parse_iptables_s_active(
    proxy_mode: &str,
    mangle_s: &str,
    filter_s: &str,
    nat_s: &str,
    require_divert: bool,
    require_dns_nat: bool,
) -> bool {
    evaluate_iptables_s_family(
        "IPv4",
        proxy_mode,
        mangle_s,
        filter_s,
        Some(nat_s),
        require_divert,
        require_dns_nat,
    )
    .0
}

fn collect_bin_candidates(primary: Option<String>, list: &[&str], fallback: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(p) = primary {
        out.push(p);
    }
    for &c in list {
        if Path::new(c).is_file() && !out.iter().any(|x| x == c) {
            out.push(c.to_string());
        }
    }
    if let Some(fb) = find_bin_with_path_fallback(&[], fallback)
        && !out.iter().any(|x| x == &fb)
    {
        out.push(fb);
    }
    out
}

async fn read_family_tables_s(
    family: &str,
    candidates: &[String],
    nat_optional: bool,
) -> (
    Option<String>,
    Option<(String, String, Option<String>)>,
    Vec<String>,
) {
    if candidates.is_empty() {
        return (
            None,
            None,
            vec![format!("{family}: iptables binary not found")],
        );
    }
    let mut first_errors = Vec::new();
    for (idx, bin) in candidates.iter().enumerate() {
        // Sequential queries prevent concurrent /run/xtables.lock contention on Entware/iptables.
        let mangle_res = run_iptables_output(bin, &["-t", "mangle", "-S"]).await;
        let mangle_s = match mangle_res {
            Ok(s) => s,
            Err(e) => {
                if idx == 0 {
                    first_errors.push(format!("{family} mangle: {e}"));
                }
                continue;
            }
        };
        let filter_s = match run_iptables_output(bin, &["-t", "filter", "-S"]).await {
            Ok(s) => s,
            Err(e) => {
                return (
                    Some(bin.clone()),
                    None,
                    vec![format!("{family} filter: {e}")],
                );
            }
        };
        let nat_s = match run_iptables_output(bin, &["-t", "nat", "-S"]).await {
            Ok(s) => Some(s),
            Err(e) if nat_optional && is_missing_table_error(&e) => None,
            Err(e) => {
                return (Some(bin.clone()), None, vec![format!("{family} nat: {e}")]);
            }
        };
        return (
            Some(bin.clone()),
            Some((mangle_s, filter_s, nat_s)),
            Vec::new(),
        );
    }
    (candidates.first().cloned(), None, first_errors)
}

fn effective_require_divert_and_dns_nat(mangle_s: &str) -> (bool, bool) {
    if LAST_CAPS_INITIALIZED.load(std::sync::atomic::Ordering::Relaxed) {
        return (
            LAST_CAPS_SOCKET_MATCH.load(std::sync::atomic::Ordering::Relaxed),
            LAST_CAPS_REDIRECT.load(std::sync::atomic::Ordering::Relaxed),
        );
    }
    let matches_raw = std::fs::read_to_string("/proc/net/ip_tables_matches").unwrap_or_default();
    let targets_raw = std::fs::read_to_string("/proc/net/ip_tables_targets").unwrap_or_default();
    let socket_ok = iptables_s_has_chain(mangle_s, "TACHYON_DIVERT")
        || matches_raw.trim().is_empty()
        || proc_table_contains_token(&matches_raw, "socket");
    let redirect_ok =
        targets_raw.trim().is_empty() || proc_table_contains_token(&targets_raw, "REDIRECT");
    (socket_ok, redirect_ok)
}

fn effective_require_mangle_input_accept() -> bool {
    if LAST_CAPS_INITIALIZED.load(std::sync::atomic::Ordering::Relaxed) {
        return LAST_CAPS_ADDRTYPE.load(std::sync::atomic::Ordering::Relaxed);
    }
    let matches_raw = std::fs::read_to_string("/proc/net/ip_tables_matches").unwrap_or_default();
    !matches_raw.trim().is_empty() && proc_table_contains_token(&matches_raw, "addrtype")
}

/// Inspect active `TACHYON_*` iptables/ip6tables chains and jumps with detailed failure context.
pub async fn inspect_iptables_active(proxy_mode: &str, check_ipv6: bool) -> IptablesActiveCheck {
    if cfg!(not(target_os = "linux")) || proxy_mode.trim().eq_ignore_ascii_case("socks") {
        return IptablesActiveCheck {
            active: true,
            ipv4_ok: true,
            ipv6_ok: true,
            ipv6_checked: check_ipv6,
            iptables_bin: None,
            ip6tables_bin: None,
            missing: Vec::new(),
            errors: Vec::new(),
        };
    }

    let _guard = iptables_check_lock().lock().await;
    let v4_cands = collect_bin_candidates(
        select_iptables_pair(false).0,
        IPTABLES_BIN_CANDIDATES,
        "iptables",
    );
    let (v4_bin, v4_tables, mut errors) = read_family_tables_s("IPv4", &v4_cands, false).await;

    let mut missing = Vec::new();
    let req_mangle_input = effective_require_mangle_input_accept();
    let ipv4_ok = if let Some((ref mangle_s, ref filter_s, ref nat_s)) = v4_tables {
        let (req_divert, req_dns_nat) = effective_require_divert_and_dns_nat(mangle_s);
        let (ok, fam_missing) = evaluate_iptables_s_family_ext(
            "IPv4",
            proxy_mode,
            mangle_s,
            filter_s,
            nat_s.as_deref(),
            req_divert,
            req_dns_nat,
            req_mangle_input,
        );
        missing.extend(fam_missing);
        ok
    } else {
        false
    };

    let mut ip6_bin_used = None;
    let mut ipv6_checked = false;
    let mut ipv6_ok = true;

    if check_ipv6 {
        let v6_cands = collect_bin_candidates(
            select_iptables_pair(true).0,
            IP6TABLES_BIN_CANDIDATES,
            "ip6tables",
        );
        if !v6_cands.is_empty() {
            ipv6_checked = true;
            let (v6_bin, v6_tables, v6_errs) = read_family_tables_s("IPv6", &v6_cands, true).await;
            ip6_bin_used = v6_bin;
            if !v6_errs.is_empty() {
                errors.extend(v6_errs);
                ipv6_ok = false;
            } else if let Some((ref mangle_s, ref filter_s, ref nat_s)) = v6_tables {
                let (req_divert, req_dns_nat) = effective_require_divert_and_dns_nat(mangle_s);
                let (ok, fam_missing) = evaluate_iptables_s_family_ext(
                    "IPv6",
                    proxy_mode,
                    mangle_s,
                    filter_s,
                    nat_s.as_deref(),
                    req_divert,
                    req_dns_nat,
                    req_mangle_input,
                );
                missing.extend(fam_missing);
                ipv6_ok = ok;
            }
        }
    }

    let is_tproxy_mode = {
        let mode = proxy_mode.trim().to_ascii_lowercase();
        match mode.as_str() {
            "tproxy" | "redirect" => true,
            "tun" | "socks" => false,
            _ => v4_tables
                .as_ref()
                .is_some_and(|(m, _, _)| iptables_s_has_chain(m, "TACHYON_PREROUTING")),
        }
    };
    let policy_routing_ok = if is_tproxy_mode {
        let ok = crate::net_stack::inspect_tproxy_policy_routing_active(check_ipv6).await;
        if !ok {
            missing.push(
                "policy routing: TProxy RPDB rules or table 100 local route missing".to_string(),
            );
        }
        ok
    } else {
        true
    };

    let active = ipv4_ok && (!ipv6_checked || ipv6_ok) && policy_routing_ok && errors.is_empty();
    IptablesActiveCheck {
        active,
        ipv4_ok,
        ipv6_ok,
        ipv6_checked,
        iptables_bin: v4_bin,
        ip6tables_bin: ip6_bin_used,
        missing,
        errors,
    }
}

/// Check whether all required Tachyon iptables jump rules are currently active in the kernel.
pub async fn check_iptables_active(proxy_mode: &str) -> bool {
    let ipv6_active = crate::store::load_cached_wan6_runtime_state().wan6_available;
    inspect_iptables_active(proxy_mode, ipv6_active)
        .await
        .active
}

/// Runtime summary of active `TACHYON_*` chains in iptables `mangle` and `nat` tables.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct IptablesDiagSummary {
    pub has_mangle: bool,
    pub mangle_rules_count: usize,
    pub mangle_packets: u64,
    pub has_output: bool,
    pub mangle_output_rules_count: usize,
    pub mangle_output_packets: u64,
    pub has_proxy: bool,
    pub proxy_rules_count: usize,
    pub proxy_packets: u64,
    pub has_dns_nat: bool,
    pub dns_nat_rules_count: usize,
    pub dns_nat_packets: u64,
}

fn parse_iptables_counter_line(line: &str) -> Option<(u64, &str)> {
    let mut parts = line.split_whitespace();
    let pkts = parts.next()?.parse::<u64>().ok()?;
    let _bytes = parts.next()?.parse::<u64>().ok()?;
    let target = parts.next()?;
    Some((pkts, target))
}

/// Parse `iptables -t mangle -L -v -n -x` output for `TACHYON_*` chains and packet counters.
pub fn parse_iptables_mangle_summary(mangle_vnx: &str) -> IptablesDiagSummary {
    let mut out = IptablesDiagSummary::default();
    let mut current_chain: &str = "";

    for raw in mangle_vnx.lines() {
        let trimmed = raw.trim();
        if let Some(rest) = trimmed.strip_prefix("Chain ") {
            let name = rest.split_whitespace().next().unwrap_or("");
            current_chain = match name {
                "TACHYON_PREROUTING" => {
                    out.has_mangle = true;
                    "TACHYON_PREROUTING"
                }
                "TACHYON_DIVERT" => {
                    out.has_mangle = true;
                    "TACHYON_DIVERT"
                }
                "TACHYON_TPROXY" => {
                    out.has_proxy = true;
                    "TACHYON_TPROXY"
                }
                "TACHYON_OUTPUT" => {
                    out.has_output = true;
                    "TACHYON_OUTPUT"
                }
                _ => "",
            };
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with("pkts ") {
            continue;
        }
        let Some((pkts, target)) = parse_iptables_counter_line(trimmed) else {
            continue;
        };
        match current_chain {
            "TACHYON_PREROUTING" | "TACHYON_DIVERT" => {
                out.mangle_rules_count += 1;
                out.mangle_packets = out.mangle_packets.saturating_add(pkts);
                if matches!(target, "TPROXY" | "TACHYON_TPROXY") {
                    out.has_proxy = true;
                    out.proxy_rules_count += 1;
                    out.proxy_packets = out.proxy_packets.saturating_add(pkts);
                }
            }
            "TACHYON_TPROXY" => {
                out.proxy_rules_count += 1;
                out.proxy_packets = out.proxy_packets.saturating_add(pkts);
            }
            "TACHYON_OUTPUT" => {
                out.mangle_output_rules_count += 1;
                out.mangle_output_packets = out.mangle_output_packets.saturating_add(pkts);
            }
            _ => {}
        }
    }
    out
}

/// Inspect active `TACHYON_*` iptables mangle and NAT DNS redirect chains.
pub async fn inspect_iptables_summary() -> IptablesDiagSummary {
    let mut summary = IptablesDiagSummary::default();
    if cfg!(not(target_os = "linux")) {
        return summary;
    }
    let Some(ipt_bin) = select_iptables_pair(false).0 else {
        return summary;
    };
    if let Ok(Ok(out)) = tokio::time::timeout(
        Duration::from_secs(3),
        Command::new(&ipt_bin)
            .args(["-t", "mangle", "-L", "-v", "-n", "-x"])
            .output(),
    )
    .await
        && out.status.success()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        summary = parse_iptables_mangle_summary(&text);
    }
    if let Ok(Ok(out)) = tokio::time::timeout(
        Duration::from_secs(3),
        Command::new(&ipt_bin)
            .args(["-t", "nat", "-L", "TACHYON_DNS_NAT", "-v", "-n", "-x"])
            .output(),
    )
    .await
        && out.status.success()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        summary.has_dns_nat = true;
        for line in text.lines() {
            if let Some((pkts, _)) = parse_iptables_counter_line(line.trim()) {
                summary.dns_nat_rules_count += 1;
                summary.dns_nat_packets = summary.dns_nat_packets.saturating_add(pkts);
            }
        }
    }
    summary
}

/// Check whether `PREROUTING -> TACHYON_DNS_NAT` redirect jump is active on Entware/iptables.
pub async fn check_entware_dns_redirect_active() -> bool {
    if cfg!(not(target_os = "linux")) {
        return true;
    }
    let Some(ipt_bin) = select_iptables_pair(false).0 else {
        return false;
    };
    run_iptables_status(
        &ipt_bin,
        &["-t", "nat", "-C", "PREROUTING", "-j", "TACHYON_DNS_NAT"],
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_select_preferred_bin_prefers_system_over_opt() {
        let found = select_preferred_bin(IPTABLES_BIN_CANDIDATES, |p| {
            matches!(p, "/sbin/iptables" | "/opt/sbin/iptables")
        });
        assert_eq!(found.as_deref(), Some("/sbin/iptables"));

        let opt_only = select_preferred_bin(IPTABLES_BIN_CANDIDATES, |p| p == "/opt/sbin/iptables");
        assert_eq!(opt_only.as_deref(), Some("/opt/sbin/iptables"));
    }

    #[test]
    fn test_parse_entware_net_caps_from_signals() {
        let caps = parse_entware_net_caps_from_signals(
            Some("/usr/sbin/iptables".to_string()),
            Some("/usr/sbin/ip6tables".to_string()),
            true,
            true,
            "MARK\nTPROXY\nREDIRECT\n",
            "comment\nsocket\nset\n",
            true,
        );
        assert!(caps.has_iptables);
        assert!(caps.has_ip6tables);
        assert!(caps.has_iptables_restore);
        assert!(caps.has_ipset);
        assert!(caps.has_tproxy);
        assert!(caps.has_socket_match);
        assert!(caps.has_tun);

        let no_tproxy = parse_entware_net_caps_from_signals(
            Some("/sbin/iptables".to_string()),
            None,
            true,
            true,
            "MARK\nREDIRECT\n",
            "comment\n",
            true,
        );
        assert!(!no_tproxy.has_tproxy);
        assert!(!no_tproxy.has_socket_match);
        assert!(no_tproxy.has_tun);
    }

    #[test]
    fn test_compile_ipset_restore_script_atomic_swap_and_macs() {
        let mut store = RouterStoreData::default();
        store.settings.excluded_ips = vec![
            "192.168.1.50".to_string(),
            "10.10.0.0/24".to_string(),
            "AA:BB:CC:DD:EE:FF".to_string(),
            "fd00::10/128".to_string(),
        ];

        let script = compile_ipset_restore_script(&store, true);
        assert!(script.contains("create tachyon_local_v4_tmp hash:net family inet -exist"));
        assert!(script.contains("flush tachyon_local_v4_tmp"));
        assert!(script.contains("add tachyon_local_v4_tmp 192.168.0.0/16 -exist"));
        assert!(script.contains("swap tachyon_local_v4_tmp tachyon_local_v4"));
        assert!(script.contains("destroy tachyon_local_v4_tmp"));

        assert!(script.contains("add tachyon_excl_src_v4_tmp 192.168.1.50 -exist"));
        assert!(script.contains("add tachyon_excl_src_v4_tmp 10.10.0.0/24 -exist"));
        assert!(script.contains("swap tachyon_excl_src_v4_tmp tachyon_excl_src_v4"));

        assert!(script.contains("create tachyon_excl_mac_tmp hash:mac -exist"));
        assert!(script.contains("add tachyon_excl_mac_tmp aa:bb:cc:dd:ee:ff -exist"));
        assert!(script.contains("swap tachyon_excl_mac_tmp tachyon_excl_mac"));

        assert!(script.contains("create tachyon_local_v6_tmp hash:net family inet6 -exist"));
        assert!(script.contains("add tachyon_excl_src_v6_tmp fd00::10/128 -exist"));

        // Without MAC exclusions, tachyon_excl_mac must not be emitted
        store.settings.excluded_ips = vec!["192.168.1.50".to_string()];
        let no_mac_script = compile_ipset_restore_script(&store, false);
        assert!(!no_mac_script.contains("tachyon_excl_mac"));
        assert!(!no_mac_script.contains("tachyon_local_v6"));
    }

    #[test]
    fn test_compile_iptables_tproxy_ruleset_ordering_and_guards() {
        let mut store = RouterStoreData::default();
        store.settings.selective_tproxy = false;
        store.settings.source_network_interfaces = vec!["br0".to_string()];
        store.settings.fakeip_enabled = true;
        store.settings.route_router_traffic = true;
        store.settings.block_doh = true;
        store.settings.webrtc_leak_protect = true;
        store.settings.entware_dns_mode = "redirect".to_string();
        store.settings.entware_dns_port = 1053;
        store.settings.excluded_ips =
            vec!["192.168.1.77".to_string(), "aa:bb:cc:dd:ee:11".to_string()];
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "ts_emb".to_string(),
            enabled: true,
            source_type: "tailscale".to_string(),
            tailscale_mode: "singbox".to_string(),
            ..Default::default()
        });

        let (v4, v6_opt) = compile_iptables_tproxy_ruleset(&store, true, 1053);
        let v6 = v6_opt.expect("IPv6 ruleset must be emitted when ipv6_active=true");

        // *mangle TACHYON_DIVERT, TACHYON_PREROUTING, TACHYON_OUTPUT
        assert!(v4.contains("*mangle"));
        assert!(v4.contains("-A TACHYON_DIVERT -j MARK --set-mark 0x04000000"));
        assert!(v4.contains("-A TACHYON_DIVERT -j ACCEPT"));
        assert!(v4.contains("-m mark --mark 0x40000000/0x40000000 -j RETURN"));
        assert!(v4.contains("-m set --match-set tachyon_excl_src_v4 src -j RETURN"));
        assert!(v4.contains("-m set --match-set tachyon_excl_mac src -j RETURN"));
        assert!(v4.contains("-m owner --gid-owner 65533 -j RETURN"));
        assert!(v4.contains("-A TACHYON_OUTPUT -p tcp -j MARK --set-mark 0x10000000"));

        // FakeIP 198.18.0.0/15 and Tailscale CGNAT 100.64.0.0/10 MUST precede tachyon_local_v4 return
        let idx_fakeip = v4
            .find("-p tcp -d 198.18.0.0/15 -j TPROXY --on-port 1602 --on-ip 127.0.0.1 --tproxy-mark 0x04000000/0x04000000")
            .expect("FakeIP TPROXY rule");
        let idx_ts = v4
            .find("-p tcp -d 100.64.0.0/10 -j TPROXY --on-port 1602 --on-ip 127.0.0.1 --tproxy-mark 0x04000000/0x04000000")
            .expect("Tailscale CGNAT TPROXY rule");
        let idx_local = v4
            .find("-m set --match-set tachyon_local_v4 dst -j RETURN")
            .expect("local v4 return");
        assert!(idx_fakeip < idx_local);
        assert!(idx_ts < idx_local);

        // *nat TACHYON_DNS_NAT redirects LAN :53 to :1053
        assert!(
            v4.contains("-A TACHYON_DNS_NAT -i br0 -p udp --dport 53 -j REDIRECT --to-ports 1053")
        );
        assert!(
            v4.contains("-A TACHYON_DNS_NAT -i br0 -p tcp --dport 53 -j REDIRECT --to-ports 1053")
        );

        // *filter TACHYON_INPUT protects dns_port & TPROXY port from non-LAN
        assert!(v4.contains("-A TACHYON_INPUT -i br0 -j RETURN"));
        assert!(v4.contains("-A TACHYON_INPUT -p udp --dport 1053 -j DROP"));
        assert!(v4.contains("-A TACHYON_INPUT -p tcp --dport 1602 -j DROP"));

        // *filter TACHYON_FORWARD enforces DoH & WebRTC
        assert!(v4.contains(
            "-A TACHYON_FORWARD -d 1.1.1.1 -p tcp -m multiport --dports 443,853 -j REJECT"
        ));
        assert!(
            v4.contains("-A TACHYON_WEBRTC -p udp -m multiport --dports 3478,5349,19302 -j REJECT")
        );

        // IPv6 uses ::1 and tachyon_local_v6
        assert!(v6.contains("--on-ip ::1 --tproxy-mark 0x04000000/0x04000000"));
        assert!(v6.contains("tachyon_local_v6"));

        // Override mode disables DNS NAT redirect rules
        store.settings.entware_dns_mode = "override".to_string();
        let (v4_ovr, _) = compile_iptables_tproxy_ruleset(&store, false, 53);
        assert!(!v4_ovr.contains("-j REDIRECT --to-ports"));
    }

    #[test]
    fn test_compile_iptables_tun_and_kill_switch() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tun".to_string();
        store.settings.tun_interface = "tun0".to_string();
        store.settings.source_network_interfaces = vec!["br0".to_string()];

        let (v4, v6) = compile_iptables_tun_ruleset(&store, false, 1053);
        assert!(v6.is_none());
        assert!(v4.contains("-A TACHYON_FORWARD -i tun0 -j ACCEPT"));
        assert!(v4.contains("-A TACHYON_FORWARD -o tun0 -j ACCEPT"));
        assert!(v4.contains("-A TACHYON_POSTROUTING -o tun0 -j MASQUERADE"));
        assert!(
            v4.contains("-A TACHYON_DNS_NAT -i br0 -p udp --dport 53 -j REDIRECT --to-ports 1053")
        );

        let ks = compile_iptables_kill_switch(&["br0".to_string(), "br1".to_string()]);
        assert!(ks.contains(":TACHYON_KILLSWITCH - [0:0]"));
        assert!(ks.contains("-A TACHYON_KILLSWITCH -i br0 -o br0 -j RETURN"));
        assert!(ks.contains("-A TACHYON_KILLSWITCH -i br0 -o br1 -j RETURN"));
        assert!(ks.contains("-A TACHYON_KILLSWITCH -i br0 -j DROP"));
        assert!(ks.contains("-A TACHYON_KILLSWITCH -i br1 -j DROP"));
    }

    #[test]
    fn test_compile_iptables_preview_outputs_ipset_and_rules() {
        let mut store = RouterStoreData::default();
        store.settings.source_network_interfaces = vec!["br0".to_string()];
        store.settings.entware_dns_mode = "redirect".to_string();
        store.settings.entware_dns_port = 1053;
        let preview = compile_iptables_preview(&store);
        assert!(preview.contains("# === ipset restore -! ==="));
        assert!(preview.contains("# === iptables-restore --noflush (IPv4) ==="));
        assert!(preview.contains("TACHYON_PREROUTING"));
        assert!(preview.contains("TACHYON_DNS_NAT"));
    }

    #[test]
    fn test_iptables_restore_chain_declarations_precede_rules_and_keenetic_caps() {
        let mut store = RouterStoreData::default();
        store.settings.source_network_interfaces = vec!["br0".to_string()];
        store.settings.fakeip_enabled = true;
        store.settings.block_doh = true;
        store.settings.webrtc_leak_protect = true;
        store.settings.disable_quic = true;
        store.settings.entware_dns_mode = "redirect".to_string();
        store.settings.entware_dns_port = 1053;
        #[cfg(feature = "parental")]
        {
            store.guest_mode.enabled = true;
            store.guest_mode.mode = "zero_trust".to_string();
            store.guest_mode.isolate_lan = true;
        }

        let keenetic_caps = parse_entware_net_caps_from_signals(
            Some("/opt/sbin/iptables".to_string()),
            None,
            true,
            true,
            "MARK\nTPROXY\nREDIRECT\n",
            "comment\nsocket\nset\nmark\n",
            true,
        );
        assert!(!keenetic_caps.has_owner);
        assert!(!keenetic_caps.has_addrtype);
        assert!(!keenetic_caps.has_conntrack);
        assert!(!keenetic_caps.has_multiport);
        assert!(!keenetic_caps.has_reject);

        let (v4, _) =
            compile_iptables_tproxy_ruleset_with_caps(&store, false, 1053, &keenetic_caps);
        assert!(!v4.contains("-m owner"));
        assert!(!v4.contains("-m addrtype"));
        assert!(!v4.contains("-m conntrack"));
        assert!(!v4.contains("-m multiport"));
        assert!(!v4.contains("-j REJECT"));
        assert!(v4.contains("-j DROP"));
        assert!(v4.contains("-m mark --mark 0x00200000/0x00200000 -j RETURN"));
        assert!(v4.contains("-m mark --mark 0x00040000/0x00040000 -j RETURN"));
        assert!(!v4.contains("0x00340000/0x00340000"));

        // Verify EVERY table in both TProxy and TUN modes declares/flushes all :CHAIN before any -A rule.
        let (tun_v4, _) = compile_iptables_tun_ruleset(&store, false, 1053);
        for ruleset in [v4, tun_v4] {
            let mut seen_append_in_table = false;
            for line in ruleset.lines() {
                let t = line.trim();
                if t.starts_with('*') || t == "COMMIT" {
                    seen_append_in_table = false;
                } else if t.starts_with(':') || t.starts_with("-F ") {
                    assert!(
                        !seen_append_in_table,
                        "chain declaration/flush `{t}` must appear before any -A rule in:\n{ruleset}"
                    );
                } else if t.starts_with("-A ") {
                    seen_append_in_table = true;
                }
            }
        }
    }

    #[test]
    fn test_parse_iptables_mangle_summary() {
        let sample = "\
Chain PREROUTING (policy ACCEPT 1200 packets, 90000 bytes)
    pkts      bytes target     prot opt in     out     source               destination
     150    12000 TACHYON_PREROUTING  all  --  *      *       0.0.0.0/0            0.0.0.0/0

Chain TACHYON_DIVERT (1 references)
    pkts      bytes target     prot opt in     out     source               destination
      10      800 MARK       all  --  *      *       0.0.0.0/0            0.0.0.0/0            MARK xset 0x4000000/0x4000000
      10      800 ACCEPT     all  --  *      *       0.0.0.0/0            0.0.0.0/0

Chain TACHYON_PREROUTING (1 references)
    pkts      bytes target     prot opt in     out     source               destination
      42     3500 TACHYON_TPROXY  all  --  br0    *       0.0.0.0/0            0.0.0.0/0
       0        0 RETURN     all  --  *      *       0.0.0.0/0            0.0.0.0/0

Chain TACHYON_TPROXY (1 references)
    pkts      bytes target     prot opt in     out     source               destination
      35     2900 TPROXY     tcp  --  *      *       0.0.0.0/0            0.0.0.0/0            TPROXY redirect 127.0.0.1:1602 mark 0x4000000/0x4000000
       7      600 TPROXY     udp  --  *      *       0.0.0.0/0            0.0.0.0/0            TPROXY redirect 127.0.0.1:1602 mark 0x4000000/0x4000000

Chain TACHYON_OUTPUT (1 references)
    pkts      bytes target     prot opt in     out     source               destination
      25     1800 MARK       tcp  --  *      *       0.0.0.0/0            0.0.0.0/0            MARK xset 0x10000000/0x10000000
";
        let summary = parse_iptables_mangle_summary(sample);
        assert!(summary.has_mangle);
        assert_eq!(summary.mangle_rules_count, 4);
        assert_eq!(summary.mangle_packets, 62);
        assert!(summary.has_output);
        assert_eq!(summary.mangle_output_rules_count, 1);
        assert_eq!(summary.mangle_output_packets, 25);
        assert!(summary.has_proxy);
        assert_eq!(summary.proxy_rules_count, 3);
        assert_eq!(summary.proxy_packets, 84);
    }

    #[test]
    fn test_compile_iptables_selective_tproxy_expands_ip_ranges_to_cidrs() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.selective_tproxy = true;
        store.settings.route_router_traffic = true;
        store.sections.push(crate::store::RoutingSection {
            id: "sec_range".to_string(),
            label: "RangeTest".to_string(),
            enabled: true,
            action: "connection".to_string(),
            connection_type: "proxy".to_string(),
            user_subnets: vec![
                "57.141.2.0-57.141.6.255".to_string(),
                "198.51.100.7-198.51.100.7".to_string(),
                "203.0.113.10-203.0.113.1".to_string(),
            ],
            ..Default::default()
        });

        let caps = EntwareNetCaps::full_for_preview();
        let (v4, _) = compile_iptables_tproxy_ruleset_with_caps(&store, false, 1053, &caps);

        for expected_cidr in [
            "57.141.2.0/23",
            "57.141.4.0/23",
            "57.141.6.0/24",
            "198.51.100.7/32",
        ] {
            assert!(
                v4.contains(&format!("-p tcp -d {expected_cidr} -j TPROXY")),
                "missing expanded TCP TPROXY rule for {expected_cidr} in:\n{v4}"
            );
            assert!(
                v4.contains(&format!("-p udp -d {expected_cidr} -j TPROXY")),
                "missing expanded UDP TPROXY rule for {expected_cidr} in:\n{v4}"
            );
            assert!(
                v4.contains(&format!(
                    "-A TACHYON_OUTPUT -p tcp -d {expected_cidr} -j MARK"
                )),
                "missing expanded OUTPUT rule for {expected_cidr} in:\n{v4}"
            );
        }

        // No raw hyphen IP ranges may ever reach iptables-restore `-d` / `-s`.
        for line in v4.lines() {
            let tokens: Vec<&str> = line.split_whitespace().collect();
            for pair in tokens.windows(2) {
                if matches!(pair[0], "-d" | "-s") {
                    assert!(
                        !pair[1].contains('-'),
                        "iptables-restore rejects IP range `{}` in line: {line}",
                        pair[1]
                    );
                }
            }
        }
    }

    #[test]
    fn test_parse_iptables_s_active_requires_mangle_prerouting_and_divert() {
        let mangle_ok = "\
-P PREROUTING ACCEPT
-P OUTPUT ACCEPT
-N TACHYON_DIVERT
-N TACHYON_OUTPUT
-N TACHYON_PREROUTING
-N TACHYON_TPROXY
-A PREROUTING -p tcp -m socket -j TACHYON_DIVERT
-A PREROUTING -j TACHYON_PREROUTING
-A OUTPUT -j TACHYON_OUTPUT
";
        let mangle_missing_prerouting = "\
-P PREROUTING ACCEPT
-P OUTPUT ACCEPT
-N TACHYON_DIVERT
-N TACHYON_OUTPUT
-N TACHYON_PREROUTING
-N TACHYON_TPROXY
-A OUTPUT -j TACHYON_OUTPUT
";
        let mangle_missing_divert = "\
-P PREROUTING ACCEPT
-P OUTPUT ACCEPT
-N TACHYON_DIVERT
-N TACHYON_OUTPUT
-N TACHYON_PREROUTING
-A PREROUTING -j TACHYON_PREROUTING
-A OUTPUT -j TACHYON_OUTPUT
";
        let filter_ok = "\
-P FORWARD ACCEPT
-N TACHYON_FORWARD
-A FORWARD -j TACHYON_FORWARD
";
        let nat_ok = "\
-P PREROUTING ACCEPT
-N TACHYON_DNS_NAT
-A PREROUTING -j TACHYON_DNS_NAT
";

        assert!(parse_iptables_s_active(
            "tproxy", mangle_ok, filter_ok, nat_ok, true, true
        ));
        assert!(parse_iptables_s_active(
            "", mangle_ok, filter_ok, nat_ok, true, true
        ));

        // Keenetic policy change wipes mangle/PREROUTING while filter and nat survive -> MUST be false!
        assert!(!parse_iptables_s_active(
            "",
            mangle_missing_prerouting,
            filter_ok,
            nat_ok,
            true,
            true
        ));
        assert!(!parse_iptables_s_active(
            "tproxy",
            mangle_missing_prerouting,
            filter_ok,
            nat_ok,
            true,
            true
        ));

        // Missing TACHYON_DIVERT must fail when xt_socket is available, and pass when not required.
        assert!(!parse_iptables_s_active(
            "tproxy",
            mangle_missing_divert,
            filter_ok,
            nat_ok,
            true,
            true
        ));
        assert!(parse_iptables_s_active(
            "tproxy",
            mangle_missing_divert,
            filter_ok,
            nat_ok,
            false,
            true
        ));

        // Missing filter/FORWARD or nat/PREROUTING must also fail (`&&`, never `||`).
        assert!(!parse_iptables_s_active(
            "tproxy", mangle_ok, "", nat_ok, true, true
        ));
        assert!(!parse_iptables_s_active(
            "tproxy", mangle_ok, filter_ok, "", true, true
        ));

        // TUN mode checks filter/FORWARD && nat/POSTROUTING && nat/PREROUTING.
        let nat_tun_ok = "\
-P PREROUTING ACCEPT
-P POSTROUTING ACCEPT
-N TACHYON_DNS_NAT
-N TACHYON_POSTROUTING
-A PREROUTING -j TACHYON_DNS_NAT
-A POSTROUTING -j TACHYON_POSTROUTING
";
        assert!(parse_iptables_s_active(
            "tun", "", filter_ok, nat_tun_ok, true, true
        ));
        assert!(parse_iptables_s_active(
            "", "", filter_ok, nat_tun_ok, true, true
        ));
        assert!(!parse_iptables_s_active(
            "tun", "", "", nat_tun_ok, true, true
        ));
    }

    #[test]
    fn test_resolve_required_ipset_bin_errors_clearly_when_missing() {
        let mut caps = EntwareNetCaps::full_for_preview();
        caps.has_set = true;
        caps.has_ipset = false;
        let err = resolve_required_ipset_bin(&caps, || None)
            .expect_err("missing ipset binary must error when has_set=true");
        let msg = format!("{err:#}");
        assert!(msg.contains("ipset"), "error must mention ipset: {msg}");
        assert!(
            msg.contains("opkg install ipset"),
            "error must include install hint: {msg}"
        );

        let ok = resolve_required_ipset_bin(&caps, || Some("/opt/sbin/ipset".to_string()))
            .expect("present ipset binary must succeed");
        assert_eq!(ok.as_deref(), Some("/opt/sbin/ipset"));

        caps.has_set = false;
        let skipped = resolve_required_ipset_bin(&caps, || None)
            .expect("disabled has_set must not require ipset binary");
        assert_eq!(skipped, None);
    }

    #[tokio::test]
    async fn test_run_stdin_command_reports_command_and_stderr_on_broken_pipe() {
        #[cfg(windows)]
        let (bin, args): (&str, &[&str]) =
            ("cmd", &["/C", "echo ipset_err_marker 1>&2 & exit /B 1"]);
        #[cfg(not(windows))]
        let (bin, args): (&str, &[&str]) = ("sh", &["-c", "echo ipset_err_marker >&2; exit 1"]);

        // Large stdin payload triggers BrokenPipe if child exits immediately without reading.
        let large_input = "create tachyon_test hash:net\n".repeat(4096);
        let err = run_stdin_command(bin, args, &large_input)
            .await
            .expect_err("non-zero exiting command must return error");
        let msg = format!("{err:#}");
        assert!(
            msg.contains(bin),
            "error must include failed command name '{bin}': {msg}"
        );
        assert!(
            msg.contains("ipset_err_marker"),
            "error must preserve child stderr even on broken pipe: {msg}"
        );
    }

    #[test]
    fn test_keenetic_real_iptables_and_ip6tables_s_outputs_and_failure_details() {
        // Real KeeneticOS 5.01 + Entware TProxy IPv4 `iptables -t <table> -S` format
        // with NDM chains alongside TACHYON_* chains and jumps.
        let keenetic_v4_mangle = "\
-P PREROUTING ACCEPT
-P INPUT ACCEPT
-P FORWARD ACCEPT
-P OUTPUT ACCEPT
-P POSTROUTING ACCEPT
-N TACHYON_DIVERT
-N TACHYON_OUTPUT
-N TACHYON_PREROUTING
-N TACHYON_TPROXY
-N _NDM_MANGLE_PRE
-A PREROUTING -p tcp -m socket -j TACHYON_DIVERT
-A PREROUTING -j TACHYON_PREROUTING
-A PREROUTING -j _NDM_MANGLE_PRE
-A OUTPUT -j TACHYON_OUTPUT
-A TACHYON_DIVERT -j MARK --set-xmark 0x4000000/0x4000000
-A TACHYON_DIVERT -j ACCEPT
-A TACHYON_PREROUTING -i br0 -j TACHYON_TPROXY
-A TACHYON_TPROXY -p tcp -j TPROXY --on-port 1602 --on-ip 127.0.0.1 --tproxy-mark 0x4000000/0x4000000
";
        let keenetic_v4_filter = "\
-P INPUT ACCEPT
-P FORWARD DROP
-P OUTPUT ACCEPT
-N TACHYON_FORWARD
-N TACHYON_INPUT
-N _NDM_FORWARD
-N _NDM_INPUT
-A INPUT -j TACHYON_INPUT
-A INPUT -j _NDM_INPUT
-A FORWARD -j TACHYON_FORWARD
-A FORWARD -j _NDM_FORWARD
";
        let keenetic_v4_nat = "\
-P PREROUTING ACCEPT
-P INPUT ACCEPT
-P OUTPUT ACCEPT
-P POSTROUTING ACCEPT
-N TACHYON_DNS_NAT
-N _NDM_DNAT
-A PREROUTING -j TACHYON_DNS_NAT
-A PREROUTING -j _NDM_DNAT
-A TACHYON_DNS_NAT -i br0 -p udp -m udp --dport 53 -j REDIRECT --to-ports 1053
";

        let (v4_ok, v4_missing) = evaluate_iptables_s_family(
            "IPv4",
            "",
            keenetic_v4_mangle,
            keenetic_v4_filter,
            Some(keenetic_v4_nat),
            true,
            true,
        );
        assert!(
            v4_ok,
            "expected Keenetic IPv4 to be active, missing={v4_missing:?}"
        );
        assert!(v4_missing.is_empty());

        // Real KeeneticOS 5.01 IPv6 `ip6tables -t <table> -S` format (Auto Dual-Stack).
        let keenetic_v6_mangle = "\
-P PREROUTING ACCEPT
-P INPUT ACCEPT
-P FORWARD ACCEPT
-P OUTPUT ACCEPT
-P POSTROUTING ACCEPT
-N TACHYON_DIVERT
-N TACHYON_OUTPUT
-N TACHYON_PREROUTING
-N TACHYON_TPROXY
-A PREROUTING -p tcp -m socket -j TACHYON_DIVERT
-A PREROUTING -j TACHYON_PREROUTING
-A OUTPUT -j TACHYON_OUTPUT
-A TACHYON_TPROXY -p tcp -j TPROXY --on-port 1602 --on-ip ::1 --tproxy-mark 0x4000000/0x4000000
";
        let keenetic_v6_filter = "\
-P INPUT ACCEPT
-P FORWARD DROP
-P OUTPUT ACCEPT
-N TACHYON_FORWARD
-N TACHYON_INPUT
-A INPUT -j TACHYON_INPUT
-A FORWARD -j TACHYON_FORWARD
";
        let keenetic_v6_nat = "\
-P PREROUTING ACCEPT
-P POSTROUTING ACCEPT
-N TACHYON_DNS_NAT
-A PREROUTING -j TACHYON_DNS_NAT
";

        let (v6_ok, v6_missing) = evaluate_iptables_s_family(
            "IPv6",
            "tproxy",
            keenetic_v6_mangle,
            keenetic_v6_filter,
            Some(keenetic_v6_nat),
            true,
            true,
        );
        assert!(
            v6_ok,
            "expected Keenetic IPv6 to be active, missing={v6_missing:?}"
        );

        // IPv6 without kernel ip6table_nat (nat_s = None) must still pass when mangle+filter are intact.
        let (v6_no_nat_ok, v6_no_nat_missing) = evaluate_iptables_s_family(
            "IPv6",
            "tproxy",
            keenetic_v6_mangle,
            keenetic_v6_filter,
            None,
            true,
            true,
        );
        assert!(v6_no_nat_ok, "unexpected missing: {v6_no_nat_missing:?}");

        // Real failure: mangle PREROUTING -> TACHYON_PREROUTING flushed and TACHYON_DNS_NAT chain missing.
        let broken_mangle = "-P PREROUTING ACCEPT\n-N TACHYON_PREROUTING\n-N TACHYON_OUTPUT\n-A PREROUTING -p tcp -m socket -j TACHYON_DIVERT\n-A OUTPUT -j TACHYON_OUTPUT\n";
        let broken_nat = "-P PREROUTING ACCEPT\n";
        let (bad_ok, bad_missing) = evaluate_iptables_s_family(
            "IPv4",
            "tproxy",
            broken_mangle,
            keenetic_v4_filter,
            Some(broken_nat),
            true,
            true,
        );
        assert!(!bad_ok);
        assert!(bad_missing.contains(&"IPv4 mangle: PREROUTING -> TACHYON_PREROUTING".to_string()));
        assert!(bad_missing.contains(
            &"IPv4 nat: PREROUTING -> TACHYON_DNS_NAT (chain TACHYON_DNS_NAT missing)".to_string()
        ));

        assert!(is_xtables_lock_error(
            "Another app is currently holding the xtables lock. Perhaps you want to use the -w option?"
        ));
        assert!(is_missing_table_error(
            "ip6tables v1.4.21: can't initialize ip6tables table `nat': Table does not exist (do you need to insmod?)"
        ));
    }

    #[test]
    fn test_mangle_input_accept_first_position_guard() {
        let first_ok = "\
-P INPUT ACCEPT
-N TACHYON_DIVERT
-N TACHYON_OUTPUT
-N TACHYON_PREROUTING
-A PREROUTING -p tcp -m socket -j TACHYON_DIVERT
-A PREROUTING -j TACHYON_PREROUTING
-A INPUT -m mark --mark 0x4000000/0x4000000 -m addrtype ! --dst-type LOCAL -j ACCEPT
-A INPUT -j _NDM_HTTPS_GUARD
-A OUTPUT -j TACHYON_OUTPUT
";
        let filter_ok = "-P INPUT ACCEPT\n-P FORWARD ACCEPT\n-N TACHYON_FORWARD\n-A FORWARD -j TACHYON_FORWARD\n";
        let nat_ok = "-P PREROUTING ACCEPT\n-N TACHYON_DNS_NAT\n-A PREROUTING -j TACHYON_DNS_NAT\n";

        let (ok, missing) = evaluate_iptables_s_family_ext(
            "IPv4",
            "tproxy",
            first_ok,
            filter_ok,
            Some(nat_ok),
            true,
            true,
            true,
        );
        assert!(ok, "missing={missing:?}");

        let buried_mangle = "\
-P INPUT ACCEPT
-N TACHYON_DIVERT
-N TACHYON_OUTPUT
-N TACHYON_PREROUTING
-A PREROUTING -p tcp -m socket -j TACHYON_DIVERT
-A PREROUTING -j TACHYON_PREROUTING
-A INPUT -j _NDM_HTTPS_GUARD
-A INPUT -m mark --mark 0x04000000/0x04000000 -m addrtype ! --dst-type LOCAL -j ACCEPT
-A OUTPUT -j TACHYON_OUTPUT
";
        let (buried_ok, buried_missing) = evaluate_iptables_s_family_ext(
            "IPv4",
            "tproxy",
            buried_mangle,
            filter_ok,
            Some(nat_ok),
            true,
            true,
            true,
        );
        assert!(!buried_ok);
        assert!(buried_missing.iter().any(|m| m.contains("INPUT[1]")));
    }

    #[test]
    fn test_selective_tproxy_router_traffic_iptables_rules_do_not_clear_mark() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.proxy_mode = "tproxy".into();
        store.settings.route_router_traffic = true;
        store.settings.selective_tproxy = true;
        store.settings.fakeip_enabled = true;
        store.sections.push(crate::store::RoutingSection {
            id: "sec_sel".into(),
            enabled: true,
            action: "connection".into(),
            connection_type: "proxy".into(),
            user_subnets: vec!["198.51.100.10/32".into()],
            ..Default::default()
        });
        let (v4, v6) = compile_iptables_tproxy_ruleset(&store, true, 1053);
        assert!(v4.contains("-i lo -m mark --mark 0x10000000/0x10000000 -p tcp -j TPROXY"));
        assert!(v4.contains("-i lo -m mark --mark 0x10000000/0x10000000 -p udp -j TPROXY"));
        assert!(!v4.contains("--set-xmark 0x0/0x10000000"));

        let v6 = v6.expect("ipv6 tproxy ruleset");
        assert!(v6.contains("-i lo -m mark --mark 0x10000000/0x10000000 -p tcp -j TPROXY"));
        assert!(v6.contains("-i lo -m mark --mark 0x10000000/0x10000000 -p udp -j TPROXY"));
        assert!(!v6.contains("--set-xmark 0x0/0x10000000"));
    }
}
