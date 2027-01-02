//! Universal `iptables` + `ipset` network stack driver for Entware targets
//! (Keenetic NDMS, Asuswrt-Merlin, Padavan, and generic Linux/Entware routers).
//!
//! - Uses atomic `ipset restore -!` staging (`<set>_tmp` -> `swap` -> `destroy`) to prevent
//!   traffic gaps and memory spikes on 128-256 MiB routers.
//! - Uses `iptables-restore --noflush` / `ip6tables-restore --noflush` with dedicated
//!   `TACHYON_*` chains so firmware-owned chains (NDM / Merlin / Padavan) remain untouched.
//! - Manages jump hooks idempotently (`-C ... || -I ... 1`) and cleans all chains, sets,
//!   and policy routing rules cleanly on teardown.

mod keenetic;
pub(crate) use keenetic::{queue_policy_refresh, refresh_if_needed, validate_policy_kernel};
use std::fmt::Write as _;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::config_gen::{DOH_IPS_V4, DOH_IPS_V6};
use crate::net_stack::{
    BYPASS_FWMARK, CT_TPROXY_MARK_MASKED, DIRECT_PROBE_SKGID, FAKEIP_V6_ROUTES_STATE_FILE,
    FPTN_TUNNEL_BYPASS_MARK, LEGACY_TPROXY_FWMARK_MASKED, ROUTER_TPROXY_FWMARK,
    ROUTER_TPROXY_FWMARK_MASKED, TAILSCALE_DAEMON_BYPASS_MARK, TPROXY_FWMARK, TPROXY_FWMARK_MASKED,
    TPROXY_PORT, TPROXY_ROUTE_TABLE, TPROXY_RULE_PRIO_LAN, TPROXY_RULE_PRIO_LO,
    TPROXY_RULE_PRIO_ROUTER, TPROXY6_LISTEN_ADDR, cleanup_legacy_fwmark_policy_rules_checked,
    cleanup_policy_rules_v4, cleanup_policy_rules_v6_without_fakeip_routes,
    cleanup_stale_fakeip_v6_routes_best_effort_at, cleanup_stale_fakeip_v6_routes_checked_at,
    collect_bypass_macs, collect_managed_lan_ifaces, collect_parental_blocked_macs,
    collect_proxy_udp_ports, collect_tailscale_bypass_ifaces, direct_fallback_veto,
    embedded_tailscale_enabled, ensure_bridge_netfilter_disabled, fakeip_v6_state_file_has_entries,
    has_source_aware_dns, kill_switch_source_interfaces, native_tailscale_enabled,
    record_applied_fakeip_v6_cidr_at, run_checked_ip, run_status_with_timeout, sanitize_iface_name,
    try_modprobe_quiet,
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
pub const IPSET_SEL_DST_V4: &str = "tachyon_sel_dst_v4";
pub const IPSET_SEL_DST_V6: &str = "tachyon_sel_dst_v6";
pub const IPSET_SEL_SRC_V4: &str = "tachyon_sel_src_v4";
pub const IPSET_SEL_SRC_V6: &str = "tachyon_sel_src_v6";
pub const IPSET_SEL_SRC_MAC: &str = "tachyon_sel_src_mac";

const IPTABLES_SELECTIVE_INLINE_LIMIT: usize = 8;
const IPTABLES_SELECTIVE_NO_IPSET_MAX_CIDRS: usize = 128;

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
    pub has_connmark: bool,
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
            has_connmark: true,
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
        has_connmark: match_or("connmark", false) && target_or("CONNMARK", false),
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
                        TPROXY_FWMARK,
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
            if !caps.has_conntrack {
                caps.has_conntrack = probe_xtables_feature(
                    ipt_bin,
                    "mangle",
                    &[
                        "-m",
                        "conntrack",
                        "--ctstate",
                        "ESTABLISHED,RELATED",
                        "-j",
                        "RETURN",
                    ],
                );
            }
            if !caps.has_connmark {
                caps.has_connmark = probe_xtables_feature(
                    ipt_bin,
                    "mangle",
                    &[
                        "-m",
                        "connmark",
                        "!",
                        "--mark",
                        CT_TPROXY_MARK_MASKED,
                        "-j",
                        "CONNMARK",
                        "--set-xmark",
                        CT_TPROXY_MARK_MASKED,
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

pub(crate) fn split_excluded_client_entries(
    items: &[String],
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut v4 = Vec::new();
    let mut v6 = Vec::new();
    let mut macs = Vec::new();
    for raw in items {
        let tok = raw.trim();
        if tok.is_empty() {
            continue;
        }
        if let Some(lladdr) = crate::store::normalize_lladdr(tok) {
            if !macs.contains(&lladdr) {
                macs.push(lladdr);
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

fn normalize_ipset_net_entries(entries: Vec<String>, ipv6: bool) -> Vec<String> {
    if ipv6 {
        if entries
            .iter()
            .any(|ip| matches!(crate::store::parse_ipv6_cidr(ip), Some((_, 0))))
        {
            vec!["::/1".into(), "8000::/1".into()]
        } else {
            entries
        }
    } else if entries
        .iter()
        .any(|ip| matches!(crate::store::parse_ipv4_cidr(ip), Some((_, 0))))
    {
        vec!["0.0.0.0/1".into(), "128.0.0.0/1".into()]
    } else {
        entries
    }
}

fn selective_ipset_net_spec(ipv6: bool, count: usize) -> String {
    let family = if ipv6 { "inet6" } else { "inet" };
    let maxelem = count.saturating_add(1024).next_power_of_two().max(131072);
    format!("hash:net family {family} maxelem {maxelem}")
}

fn selective_scoped_dst_ipset_name(idx: usize, ipv6: bool) -> String {
    format!("tachyon_sel_sd{}_{idx}", if ipv6 { 6 } else { 4 })
}

fn selective_scoped_src_ipset_name(idx: usize, ipv6: bool) -> String {
    format!("tachyon_sel_ss{}_{idx}", if ipv6 { 6 } else { 4 })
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
    let (raw_excl_v4, raw_excl_v6, excl_mac) =
        split_excluded_client_entries(&store.settings.excluded_ips);
    // hash:net rejects /0. Two /1 entries cover the same address family,
    // including all of its narrower exclusions. Keep iptables rules unchanged.
    let excl_v4 = normalize_ipset_net_entries(raw_excl_v4, false);
    let excl_v6 = if ipv6_active {
        normalize_ipset_net_entries(raw_excl_v6, true)
    } else {
        raw_excl_v6
    };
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

    if crate::net_stack::selective_tproxy_active(store) {
        let targets =
            crate::net_stack::collect_selective_tproxy_targets_with_ipv6(store, ipv6_active);
        let families: &[bool] = if ipv6_active {
            &[false, true]
        } else {
            &[false]
        };
        for &ipv6 in families {
            let (raw_dst, raw_src, dst_name, src_name) = if ipv6 {
                (
                    &targets.dst_v6,
                    &targets.src_v6,
                    IPSET_SEL_DST_V6,
                    IPSET_SEL_SRC_V6,
                )
            } else {
                (
                    &targets.dst_v4,
                    &targets.src_v4,
                    IPSET_SEL_DST_V4,
                    IPSET_SEL_SRC_V4,
                )
            };
            let dst = expand_iptables_ip_spec_list(raw_dst, ipv6);
            if dst.len() > IPTABLES_SELECTIVE_INLINE_LIMIT {
                let norm = normalize_ipset_net_entries(dst, ipv6);
                let spec = selective_ipset_net_spec(ipv6, norm.len());
                append_atomic_ipset(&mut out, dst_name, &spec, &norm);
            }
            let src = expand_iptables_ip_spec_list(raw_src, ipv6);
            if src.len() > IPTABLES_SELECTIVE_INLINE_LIMIT {
                let norm = normalize_ipset_net_entries(src, ipv6);
                let spec = selective_ipset_net_spec(ipv6, norm.len());
                append_atomic_ipset(&mut out, src_name, &spec, &norm);
            }
        }
        if targets.src_macs.len() > IPTABLES_SELECTIVE_INLINE_LIMIT {
            append_atomic_ipset(&mut out, IPSET_SEL_SRC_MAC, "hash:mac", &targets.src_macs);
        }
        for (idx, scoped) in targets.scoped_rules.iter().enumerate() {
            for &ipv6 in families {
                let (raw_dst, raw_src) = if ipv6 {
                    (&scoped.dst_v6, &scoped.src_v6)
                } else {
                    (&scoped.dst_v4, &scoped.src_v4)
                };
                let dst = expand_iptables_ip_spec_list(raw_dst, ipv6);
                if dst.len() > IPTABLES_SELECTIVE_INLINE_LIMIT {
                    let norm = normalize_ipset_net_entries(dst, ipv6);
                    let spec = selective_ipset_net_spec(ipv6, norm.len());
                    let name = selective_scoped_dst_ipset_name(idx, ipv6);
                    append_atomic_ipset(&mut out, &name, &spec, &norm);
                }
                let src = expand_iptables_ip_spec_list(raw_src, ipv6);
                if src.len() > IPTABLES_SELECTIVE_INLINE_LIMIT {
                    let norm = normalize_ipset_net_entries(src, ipv6);
                    let spec = selective_ipset_net_spec(ipv6, norm.len());
                    let name = selective_scoped_src_ipset_name(idx, ipv6);
                    append_atomic_ipset(&mut out, &name, &spec, &norm);
                }
            }
        }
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

fn append_p2p_port_bypass_iptables(
    out: &mut String,
    chain: &str,
    store: &RouterStoreData,
    fakeip_cidr: &str,
) {
    let (tcp_ports, udp_ports) = crate::net_stack::parse_p2p_bypass_ports(store);
    if tcp_ports.is_empty() && udp_ports.is_empty() {
        return;
    }
    let guard = if store.settings.fakeip_enabled {
        format!(" ! -d {fakeip_cidr}")
    } else {
        String::new()
    };
    for (proto, ports) in [("tcp", tcp_ports), ("udp", udp_ports)] {
        for tok in ports {
            let ipt_tok = tok.replace('-', ":");
            let _ = writeln!(
                out,
                "-A {chain}{guard} -p {proto} --dport {ipt_tok} -j RETURN"
            );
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

// TProxy owns only bit 29. Keep comparing every other connmark bit, including
// in INPUT and FORWARD after TProxy has tagged a selected connection.
const POLICY_CONNMARK_MASK: u32 = !0x2000_0000;

fn policy_connection_match(mark: u32) -> String {
    format!("-m conntrack --ctdir ORIGINAL -m connmark --mark {mark:#x}/{POLICY_CONNMARK_MASK:#x}")
}

// Jump only in the original direction. In mangle, NDM must already have
// classified this very packet, not just an earlier packet in conntrack.
fn append_policy_dispatch(
    out: &mut String,
    store: &RouterStoreData,
    entry: &str,
    target: &str,
    packet_mark: bool,
) {
    if let Some(scope) = &store.settings.keenetic_scope {
        for mac in &scope.denied {
            let _ = writeln!(out, "-A {entry} -m mac --mac-source {mac} -j RETURN");
        }
        for mac in collect_parental_blocked_macs(store) {
            let _ = writeln!(out, "-A {entry} -m mac --mac-source {mac} -j RETURN");
        }
        for iface in collect_managed_lan_ifaces(store) {
            for mark in scope.bindings.values() {
                let connection = policy_connection_match(*mark);
                let check = if packet_mark {
                    format!(" -m mark --mark {mark:#x}")
                } else {
                    String::new()
                };
                let _ = writeln!(out, "-A {entry} -i {iface} {connection}{check} -j {target}");
            }
        }
    }
    let _ = writeln!(out, "-A {entry} -j RETURN");
}

fn append_direct_exclusions(out: &mut String, chain: &str, store: &RouterStoreData, ipv6: bool) {
    let (v4, v6, macs) = split_excluded_client_entries(&store.settings.excluded_ips);
    for ip in if ipv6 { v6 } else { v4 } {
        let _ = writeln!(out, "-A {chain} -s {ip} -j RETURN");
    }
    for mac in macs {
        let _ = writeln!(out, "-A {chain} -m mac --mac-source {mac} -j RETURN");
    }
}

fn dns_redirect_active(store: &RouterStoreData, dns_port: u16, caps: &EntwareNetCaps) -> bool {
    !store.settings.dont_touch_dhcp
        && !store
            .settings
            .entware_dns_mode
            .trim()
            .eq_ignore_ascii_case("override")
        && dns_port != 0
        && caps.has_redirect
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
    if !dns_redirect_active(store, dns_port, caps) {
        return;
    }

    let _ = writeln!(out, "-A TACHYON_DNS_NAT -i lo -j RETURN");
    for bif in bypass_ifaces {
        let pat = to_iptables_iface_pattern(bif);
        let _ = writeln!(out, "-A TACHYON_DNS_NAT -i {pat} -j RETURN");
    }

    let chain = if store.settings.selected_policies() {
        append_policy_dispatch(out, store, "TACHYON_DNS_NAT", "TACHYON_POLICY_DNS", false);
        "TACHYON_POLICY_DNS"
    } else {
        "TACHYON_DNS_NAT"
    };

    if !store.settings.selected_policies() && crate::config_gen::has_excluded_dns_bypass(store) {
        let excl_port = crate::config_gen::EXCLUDED_DNS_INBOUND_PORT;
        let (excl_v4, excl_v6, excl_mac) =
            split_excluded_client_entries(&store.settings.excluded_ips);
        let ips = if ipv6 { &excl_v6 } else { &excl_v4 };
        for ip in ips {
            let _ = writeln!(
                out,
                "-A {chain} -s {ip} -m addrtype --dst-type LOCAL -p udp --dport 53 -j REDIRECT --to-ports {excl_port}"
            );
            let _ = writeln!(
                out,
                "-A {chain} -s {ip} -m addrtype --dst-type LOCAL -p tcp --dport 53 -j REDIRECT --to-ports {excl_port}"
            );
        }
        if caps.has_mac {
            for mac in &excl_mac {
                let _ = writeln!(
                    out,
                    "-A {chain} -m mac --mac-source {mac} -m addrtype --dst-type LOCAL -p udp --dport 53 -j REDIRECT --to-ports {excl_port}"
                );
                let _ = writeln!(
                    out,
                    "-A {chain} -m mac --mac-source {mac} -m addrtype --dst-type LOCAL -p tcp --dport 53 -j REDIRECT --to-ports {excl_port}"
                );
            }
        }
    }

    append_excl_src_returns(out, chain, ipv6, has_excl_mac, store, caps);
    append_dns_redirects(out, chain, store, lan_ifaces, ipv6, ipv6_active, dns_port);
}

fn append_dns_redirects(
    out: &mut String,
    chain: &str,
    store: &RouterStoreData,
    lan_ifaces: &[String],
    ipv6: bool,
    ipv6_active: bool,
    dns_port: u16,
) {
    let (src_v4, src_v6) = crate::config_gen::collect_source_aware_dns_cidrs(store, ipv6_active);
    let src_cidrs = if ipv6 { &src_v6 } else { &src_v4 };
    let src_port = crate::config_gen::SOURCE_DNS_INBOUND_PORT;
    for cidr in src_cidrs {
        let _ = writeln!(
            out,
            "-A {chain} -s {cidr} -p udp --dport 53 -j REDIRECT --to-ports {src_port}"
        );
        let _ = writeln!(
            out,
            "-A {chain} -s {cidr} -p tcp --dport 53 -j REDIRECT --to-ports {src_port}"
        );
    }

    for lan in lan_ifaces {
        let _ = writeln!(
            out,
            "-A {chain} -i {lan} -p udp --dport 53 -j REDIRECT --to-ports {dns_port}"
        );
        let _ = writeln!(
            out,
            "-A {chain} -i {lan} -p tcp --dport 53 -j REDIRECT --to-ports {dns_port}"
        );
    }
}

// TProxy delivers intercepted packets via INPUT, so FORWARD cannot enforce
// the port filters on them. Match only LAN packets already taken by TProxy,
// before the usual LAN return. Leave router services and loopback alone.
fn append_tproxy_input_filters(
    out: &mut String,
    store: &RouterStoreData,
    lan_ifaces: &[String],
    caps: &EntwareNetCaps,
    webrtc: bool,
) {
    let dns = crate::store::effective_dns_intercept_all(store);
    if !dns && !webrtc {
        return;
    }
    let reject = if caps.has_reject { "REJECT" } else { "DROP" };
    for lan in lan_ifaces {
        let mut append = |policy: &str| {
            let prefix =
                format!("-A TACHYON_INPUT -i {lan} -m mark --mark {TPROXY_FWMARK_MASKED}{policy}");
            if dns {
                for proto in ["tcp", "udp"] {
                    let _ = writeln!(out, "{prefix} -p {proto} --dport 853 -j {reject}");
                }
            }
            if webrtc {
                let _ = writeln!(out, "{prefix} -p udp -j TACHYON_WEBRTC");
            }
        };
        if !store.settings.selected_policies() {
            append("");
        } else if let Some(scope) = &store.settings.keenetic_scope {
            for mark in scope.bindings.values() {
                append(&format!(" {}", policy_connection_match(*mark)));
            }
        }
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
    if crate::config_gen::has_excluded_dns_bypass(store) {
        protected_ports.push(crate::config_gen::EXCLUDED_DNS_INBOUND_PORT);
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

fn append_webrtc_tunnel_returns(out: &mut String, keenetic: bool) {
    if keenetic {
        // NDM policy marks also set Tailscale's individual bits. Only
        // standalone tunnel marks may skip the STUN port filter here.
        for mark in [
            "0x00200000",
            "0x00040000",
            TAILSCALE_DAEMON_BYPASS_MARK,
            FPTN_TUNNEL_BYPASS_MARK,
        ] {
            let _ = writeln!(out, "-A TACHYON_WEBRTC -m mark --mark {mark} -j RETURN");
        }
    } else {
        append_tailscale_tunnel_mark_returns(out, "TACHYON_WEBRTC", "");
        let _ = writeln!(
            out,
            "-A TACHYON_WEBRTC -m mark --mark {TAILSCALE_DAEMON_BYPASS_MARK}/{TAILSCALE_DAEMON_BYPASS_MARK} -j RETURN"
        );
        let _ = writeln!(
            out,
            "-A TACHYON_WEBRTC -m mark --mark {FPTN_TUNNEL_BYPASS_MARK}/0x00ff0000 -j RETURN"
        );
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

    let chain = if store.settings.selected_policies() {
        append_direct_exclusions(out, "TACHYON_FORWARD", store, ipv6);
        append_policy_dispatch(out, store, "TACHYON_FORWARD", "TACHYON_POLICY_FWD", false);
        "TACHYON_POLICY_FWD"
    } else {
        "TACHYON_FORWARD"
    };
    let eff_dns_intercept = crate::store::effective_dns_intercept_all(store);
    if crate::net_stack::effective_disable_quic_global(store) {
        let _ = writeln!(out, "-A {chain} -p udp --dport 443 -j {reject_target}");
    }
    if eff_dns_intercept {
        let _ = writeln!(out, "-A {chain} -p tcp --dport 853 -j {reject_target}");
        let _ = writeln!(out, "-A {chain} -p udp --dport 853 -j {reject_target}");
    }
    if store.settings.block_doh || eff_dns_intercept {
        let doh_ips = if ipv6 { DOH_IPS_V6 } else { DOH_IPS_V4 };
        for ip in doh_ips {
            append_proto_ports_rule(
                out,
                chain,
                &format!("-d {ip}"),
                "tcp",
                &[443, 853],
                reject_target,
                caps,
            );
            append_proto_ports_rule(
                out,
                chain,
                &format!("-d {ip}"),
                "udp",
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
        if !store.settings.selected_policies() {
            append_webrtc_tunnel_returns(out, crate::platform::is_keenetic());
        }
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
        let _ = writeln!(out, "-A {chain} -j TACHYON_WEBRTC");
    }
}

fn append_iptables_tproxy_rule(
    out: &mut String,
    chain: &str,
    match_clause: &str,
    tproxy_on_ip: &str,
    caps: &EntwareNetCaps,
) {
    if caps.has_conntrack && caps.has_connmark {
        let _ = writeln!(
            out,
            "-A {chain} {match_clause} -j CONNMARK --set-xmark {CT_TPROXY_MARK_MASKED}"
        );
    }
    let _ = writeln!(
        out,
        "-A {chain} {match_clause} -j TPROXY --on-port {TPROXY_PORT} --on-ip {tproxy_on_ip} --tproxy-mark {TPROXY_FWMARK_MASKED}"
    );
}

fn format_iptables_port_match_clauses(ports: &[String], caps: &EntwareNetCaps) -> Vec<String> {
    if ports.is_empty() {
        return vec![String::new()];
    }
    let specs: Vec<String> = ports.iter().map(|p| p.replace('-', ":")).collect();
    if specs.len() == 1 {
        return vec![format!(" --dport {}", specs[0])];
    }
    if !caps.has_multiport {
        return specs.into_iter().map(|s| format!(" --dport {s}")).collect();
    }
    let mut clauses = Vec::new();
    let mut chunk: Vec<String> = Vec::new();
    let mut slots = 0usize;
    for spec in specs {
        let need = if spec.contains(':') { 2 } else { 1 };
        if !chunk.is_empty() && slots + need > 15 {
            if chunk.len() == 1 {
                clauses.push(format!(" --dport {}", chunk[0]));
            } else {
                clauses.push(format!(" -m multiport --dports {}", chunk.join(",")));
            }
            chunk.clear();
            slots = 0;
        }
        slots += need;
        chunk.push(spec);
    }
    if !chunk.is_empty() {
        if chunk.len() == 1 {
            clauses.push(format!(" --dport {}", chunk[0]));
        } else {
            clauses.push(format!(" -m multiport --dports {}", chunk.join(",")));
        }
    }
    clauses
}

fn scoped_rule_has_exclusions(rule: &crate::net_stack::SelectiveScopedRule, ipv6: bool) -> bool {
    if ipv6 {
        !rule.exclude_src_v6.is_empty()
            || !rule.exclude_src_macs.is_empty()
            || !rule.exclude_dst_v6.is_empty()
    } else {
        !rule.exclude_src_v4.is_empty()
            || !rule.exclude_src_macs.is_empty()
            || !rule.exclude_dst_v4.is_empty()
    }
}

fn append_selective_scoped_iptables_rules(
    out: &mut String,
    chain: &str,
    rule_idx: usize,
    rule: &crate::net_stack::SelectiveScopedRule,
    ipv6: bool,
    tproxy_on_ip: &str,
    caps: &EntwareNetCaps,
) {
    let target_chain = if scoped_rule_has_exclusions(rule, ipv6) {
        let excl_srcs = if ipv6 {
            &rule.exclude_src_v6
        } else {
            &rule.exclude_src_v4
        };
        let excl_dsts = if ipv6 {
            &rule.exclude_dst_v6
        } else {
            &rule.exclude_dst_v4
        };
        for src in expand_iptables_ip_spec_list(excl_srcs, ipv6) {
            let _ = writeln!(out, "-A TACHYON_SMART_DETECT -s {src} -j RETURN");
        }
        if caps.has_mac {
            for mac in &rule.exclude_src_macs {
                let _ = writeln!(
                    out,
                    "-A TACHYON_SMART_DETECT -m mac --mac-source {mac} -j RETURN"
                );
            }
        }
        for dst in expand_iptables_ip_spec_list(excl_dsts, ipv6) {
            let _ = writeln!(out, "-A TACHYON_SMART_DETECT -d {dst} -j RETURN");
        }
        let _ = writeln!(out, "-A {chain} -j TACHYON_SMART_DETECT");
        "TACHYON_SMART_DETECT"
    } else {
        chain
    };
    let chain = target_chain;
    let has_any_src =
        !rule.src_v4.is_empty() || !rule.src_v6.is_empty() || !rule.src_macs.is_empty();
    let has_any_dst = !rule.dst_v4.is_empty() || !rule.dst_v6.is_empty();

    let raw_dsts = if ipv6 { &rule.dst_v6 } else { &rule.dst_v4 };
    let dst_clauses: Vec<String> = if !raw_dsts.is_empty() {
        let expanded = expand_iptables_ip_spec_list(raw_dsts, ipv6);
        if caps.has_set && expanded.len() > IPTABLES_SELECTIVE_INLINE_LIMIT {
            let set_name = selective_scoped_dst_ipset_name(rule_idx, ipv6);
            vec![format!(" -m set --match-set {set_name} dst")]
        } else {
            expanded.into_iter().map(|d| format!(" -d {d}")).collect()
        }
    } else if has_any_dst {
        return;
    } else {
        vec![String::new()]
    };

    let raw_srcs = if ipv6 { &rule.src_v6 } else { &rule.src_v4 };
    let mut src_clauses: Vec<String> = Vec::new();
    let expanded_srcs = expand_iptables_ip_spec_list(raw_srcs, ipv6);
    if caps.has_set && expanded_srcs.len() > IPTABLES_SELECTIVE_INLINE_LIMIT {
        let set_name = selective_scoped_src_ipset_name(rule_idx, ipv6);
        src_clauses.push(format!(" -m set --match-set {set_name} src"));
    } else {
        for s in expanded_srcs {
            src_clauses.push(format!(" -s {s}"));
        }
    }
    if caps.has_mac {
        for mac in &rule.src_macs {
            src_clauses.push(format!(" -m mac --mac-source {mac}"));
        }
    }
    if src_clauses.is_empty() {
        if has_any_src {
            return;
        }
        src_clauses.push(String::new());
    }

    let protos: &[&str] = match rule.l4_proto.as_str() {
        "tcp" => &["tcp"],
        "udp" => &["udp"],
        _ => &["tcp", "udp"],
    };
    let port_clauses = format_iptables_port_match_clauses(&rule.ports, caps);

    for src_c in &src_clauses {
        for dst_c in &dst_clauses {
            for proto in protos {
                for port_c in &port_clauses {
                    let clause = format!("{src_c}{dst_c} -p {proto}{port_c}");
                    append_iptables_tproxy_rule(out, chain, clause.trim(), tproxy_on_ip, caps);
                }
            }
        }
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
            crate::store::DEFAULT_FAKEIP_V6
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
    let selected = store.settings.selected_policies();
    let use_multi_src_chain =
        selected || (!source_ifaces.is_empty() && allowed_src_ifaces.len() > 1);
    let selective_targets = if crate::net_stack::selective_tproxy_active(store) {
        Some(crate::net_stack::collect_selective_tproxy_targets_with_ipv6(store, ipv6))
    } else {
        None
    };
    let selective_dst_expanded = selective_targets.as_ref().map(|t| {
        let raw = if ipv6 { &t.dst_v6 } else { &t.dst_v4 };
        expand_iptables_ip_spec_list(raw, ipv6)
    });
    let selective_src_expanded = selective_targets.as_ref().map(|t| {
        let raw = if ipv6 { &t.src_v6 } else { &t.src_v4 };
        expand_iptables_ip_spec_list(raw, ipv6)
    });
    let use_selective = if let Some(ref t) = selective_targets {
        if caps.has_set {
            true
        } else {
            let mut total = selective_dst_expanded.as_ref().map_or(0, Vec::len)
                + selective_src_expanded.as_ref().map_or(0, Vec::len);
            for scoped in &t.scoped_rules {
                let sd = if ipv6 { &scoped.dst_v6 } else { &scoped.dst_v4 };
                let ss = if ipv6 { &scoped.src_v6 } else { &scoped.src_v4 };
                total = total
                    .saturating_add(expand_iptables_ip_spec_list(sd, ipv6).len())
                    .saturating_add(expand_iptables_ip_spec_list(ss, ipv6).len());
                if total > IPTABLES_SELECTIVE_NO_IPSET_MAX_CIDRS {
                    break;
                }
            }
            total <= IPTABLES_SELECTIVE_NO_IPSET_MAX_CIDRS
        }
    } else {
        false
    };
    let has_scoped_excl = use_selective
        && selective_targets.as_ref().is_some_and(|t| {
            t.scoped_rules
                .iter()
                .any(|r| scoped_rule_has_exclusions(r, ipv6))
        });
    if use_multi_src_chain {
        let _ = writeln!(out, ":TACHYON_TPROXY - [0:0]");
    }
    if has_scoped_excl {
        let _ = writeln!(out, ":TACHYON_SMART_DETECT - [0:0]");
    }
    let _ = writeln!(out, "-F TACHYON_DIVERT");
    let _ = writeln!(out, "-F TACHYON_PREROUTING");
    let _ = writeln!(out, "-F TACHYON_OUTPUT");
    if use_multi_src_chain {
        let _ = writeln!(out, "-F TACHYON_TPROXY");
    }
    if has_scoped_excl {
        let _ = writeln!(out, "-F TACHYON_SMART_DETECT");
    }

    // TACHYON_DIVERT for already-established local transparent sockets (`-m socket`)
    if selected {
        if caps.has_conntrack && caps.has_connmark {
            let _ = writeln!(
                out,
                "-A TACHYON_DIVERT -j CONNMARK --set-xmark {CT_TPROXY_MARK_MASKED}"
            );
        }
        let _ = writeln!(
            out,
            "-A TACHYON_DIVERT -j MARK --set-xmark {TPROXY_FWMARK_MASKED}"
        );
    } else {
        let _ = writeln!(out, "-A TACHYON_DIVERT -j MARK --set-mark {TPROXY_FWMARK}");
    }
    let _ = writeln!(out, "-A TACHYON_DIVERT -j ACCEPT");

    let target_pre_chain = if selected {
        let _ = writeln!(
            out,
            "-A TACHYON_PREROUTING -i lo -m mark --mark {ROUTER_TPROXY_FWMARK_MASKED} -j TACHYON_TPROXY"
        );
        append_policy_dispatch(
            &mut out,
            store,
            "TACHYON_PREROUTING",
            "TACHYON_TPROXY",
            true,
        );
        "TACHYON_TPROXY"
    } else if use_multi_src_chain {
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
    // The full NDM mark includes bits used by Tailscale and FPTN. Only
    // loopback re-entry still uses those guards after exact LAN dispatch.
    let tunnel_guard = if selected { "-i lo " } else { "" };
    let _ = writeln!(
        out,
        "-A {target_pre_chain} {tunnel_guard}-m mark --mark {TAILSCALE_DAEMON_BYPASS_MARK}/{TAILSCALE_DAEMON_BYPASS_MARK} -j RETURN"
    );
    let _ = writeln!(
        out,
        "-A {target_pre_chain} {tunnel_guard}-m mark --mark {FPTN_TUNNEL_BYPASS_MARK}/0x00ff0000 -j RETURN"
    );
    if store.settings.fakeip_enabled {
        append_tailscale_tunnel_mark_returns(
            &mut out,
            target_pre_chain,
            &format!("{tunnel_guard}! -d {fakeip_cidr}"),
        );
    } else {
        append_tailscale_tunnel_mark_returns(&mut out, target_pre_chain, tunnel_guard.trim());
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

    if selected && dns_redirect_active(store, dns_port, caps) {
        for proto in ["tcp", "udp"] {
            let _ = writeln!(
                out,
                "-A {target_pre_chain} ! -i lo -p {proto} --dport 53 -j RETURN"
            );
        }
    }
    if selected && caps.has_socket_match {
        let _ = writeln!(
            out,
            "-A {target_pre_chain} -p tcp -m socket -j TACHYON_DIVERT"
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
    append_p2p_port_bypass_iptables(&mut out, target_pre_chain, store, fakeip_cidr);

    let (direct_dst_v4, direct_dst_v6) =
        crate::net_stack::collect_direct_bypass_dst_cidrs(store, ipv6);
    let direct_dst_ips = if ipv6 { &direct_dst_v6 } else { &direct_dst_v4 };
    for cidr in direct_dst_ips {
        let _ = writeln!(out, "-A {target_pre_chain} -d {cidr} -j RETURN");
    }

    // FakeIP & embedded Tailscale CGNAT/ULA MUST enter TPROXY BEFORE tachyon_local_v4/v6 return!
    if store.settings.fakeip_enabled {
        append_iptables_tproxy_rule(
            &mut out,
            target_pre_chain,
            &format!("-p tcp -d {fakeip_cidr}"),
            tproxy_on_ip,
            caps,
        );
        append_iptables_tproxy_rule(
            &mut out,
            target_pre_chain,
            &format!("-p udp -d {fakeip_cidr}"),
            tproxy_on_ip,
            caps,
        );
    }
    if intercept_embedded_ts {
        let ts_cidr = if ipv6 {
            "fd7a:115c:a1e0::/48"
        } else {
            "100.64.0.0/10"
        };
        append_iptables_tproxy_rule(
            &mut out,
            target_pre_chain,
            &format!("-p tcp -d {ts_cidr}"),
            tproxy_on_ip,
            caps,
        );
        append_iptables_tproxy_rule(
            &mut out,
            target_pre_chain,
            &format!("-p udp -d {ts_cidr}"),
            tproxy_on_ip,
            caps,
        );
    }

    // Return for local / RFC1918 / loopback / multicast / CGNAT destinations
    if ipv6 {
        let _ = writeln!(out, "-A {target_pre_chain} -p ipv6-icmp -j RETURN");
    }
    append_local_dst_returns(&mut out, target_pre_chain, ipv6, caps);

    // In selected mode NDM saves the entire policy mark before this chain,
    // so a missing TProxy bit does not identify a direct flow. Still set the
    // bit on interception: after a switch to all, this chain runs before NDM.
    if !selected && caps.has_conntrack && caps.has_connmark {
        let _ = writeln!(
            out,
            "-A {target_pre_chain} -m conntrack --ctstate ESTABLISHED,RELATED -m connmark ! --mark {CT_TPROXY_MARK_MASKED} -j RETURN"
        );
        let _ = writeln!(
            out,
            "-A {target_pre_chain} -p tcp ! --syn -m connmark ! --mark {CT_TPROXY_MARK_MASKED} -j RETURN"
        );
    }

    // TPROXY interception: selective (FakeIP + explicit subnets/sources) or catch-all
    if use_selective && let Some(ref targets) = selective_targets {
        let dsts = selective_dst_expanded.as_deref().unwrap_or(&[]);
        let srcs = selective_src_expanded.as_deref().unwrap_or(&[]);
        if caps.has_set && dsts.len() > IPTABLES_SELECTIVE_INLINE_LIMIT {
            let sel_dst_set = if ipv6 {
                IPSET_SEL_DST_V6
            } else {
                IPSET_SEL_DST_V4
            };
            append_iptables_tproxy_rule(
                &mut out,
                target_pre_chain,
                &format!("-p tcp -m set --match-set {sel_dst_set} dst"),
                tproxy_on_ip,
                caps,
            );
            append_iptables_tproxy_rule(
                &mut out,
                target_pre_chain,
                &format!("-p udp -m set --match-set {sel_dst_set} dst"),
                tproxy_on_ip,
                caps,
            );
        } else {
            for dst in dsts {
                append_iptables_tproxy_rule(
                    &mut out,
                    target_pre_chain,
                    &format!("-p tcp -d {dst}"),
                    tproxy_on_ip,
                    caps,
                );
                append_iptables_tproxy_rule(
                    &mut out,
                    target_pre_chain,
                    &format!("-p udp -d {dst}"),
                    tproxy_on_ip,
                    caps,
                );
            }
        }
        if caps.has_set && srcs.len() > IPTABLES_SELECTIVE_INLINE_LIMIT {
            let sel_src_set = if ipv6 {
                IPSET_SEL_SRC_V6
            } else {
                IPSET_SEL_SRC_V4
            };
            append_iptables_tproxy_rule(
                &mut out,
                target_pre_chain,
                &format!("-p tcp -m set --match-set {sel_src_set} src"),
                tproxy_on_ip,
                caps,
            );
            append_iptables_tproxy_rule(
                &mut out,
                target_pre_chain,
                &format!("-p udp -m set --match-set {sel_src_set} src"),
                tproxy_on_ip,
                caps,
            );
        } else {
            for src in srcs {
                append_iptables_tproxy_rule(
                    &mut out,
                    target_pre_chain,
                    &format!("-p tcp -s {src}"),
                    tproxy_on_ip,
                    caps,
                );
                append_iptables_tproxy_rule(
                    &mut out,
                    target_pre_chain,
                    &format!("-p udp -s {src}"),
                    tproxy_on_ip,
                    caps,
                );
            }
        }
        if caps.has_set && targets.src_macs.len() > IPTABLES_SELECTIVE_INLINE_LIMIT {
            append_iptables_tproxy_rule(
                &mut out,
                target_pre_chain,
                &format!("-m set --match-set {IPSET_SEL_SRC_MAC} src -p tcp"),
                tproxy_on_ip,
                caps,
            );
            append_iptables_tproxy_rule(
                &mut out,
                target_pre_chain,
                &format!("-m set --match-set {IPSET_SEL_SRC_MAC} src -p udp"),
                tproxy_on_ip,
                caps,
            );
        } else if caps.has_mac {
            for mac in &targets.src_macs {
                append_iptables_tproxy_rule(
                    &mut out,
                    target_pre_chain,
                    &format!("-m mac --mac-source {mac} -p tcp"),
                    tproxy_on_ip,
                    caps,
                );
                append_iptables_tproxy_rule(
                    &mut out,
                    target_pre_chain,
                    &format!("-m mac --mac-source {mac} -p udp"),
                    tproxy_on_ip,
                    caps,
                );
            }
        }
        for (rule_idx, scoped) in targets.scoped_rules.iter().enumerate() {
            append_selective_scoped_iptables_rules(
                &mut out,
                target_pre_chain,
                rule_idx,
                scoped,
                ipv6,
                tproxy_on_ip,
                caps,
            );
        }
        if store.settings.route_router_traffic {
            append_iptables_tproxy_rule(
                &mut out,
                target_pre_chain,
                &format!("-i lo -m mark --mark {ROUTER_TPROXY_FWMARK_MASKED} -p tcp"),
                tproxy_on_ip,
                caps,
            );
            append_iptables_tproxy_rule(
                &mut out,
                target_pre_chain,
                &format!("-i lo -m mark --mark {ROUTER_TPROXY_FWMARK_MASKED} -p udp"),
                tproxy_on_ip,
                caps,
            );
        }
    } else {
        append_iptables_tproxy_rule(&mut out, target_pre_chain, "-p tcp", tproxy_on_ip, caps);
        append_iptables_tproxy_rule(&mut out, target_pre_chain, "-p udp", tproxy_on_ip, caps);
    }

    // TACHYON_OUTPUT (router-originated traffic)
    let keenetic = selected || crate::platform::is_keenetic();
    if keenetic && store.settings.route_router_traffic && caps.has_conntrack {
        // Transparent replies to a client outside the built-in private
        // ranges must not be routed into TProxy a second time.
        for lan in &lan_ifaces {
            let _ = writeln!(
                out,
                "-A TACHYON_OUTPUT -o {lan} -m conntrack --ctdir REPLY -j RETURN"
            );
        }
    }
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
    append_p2p_port_bypass_iptables(&mut out, "TACHYON_OUTPUT", store, fakeip_cidr);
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
        if caps.has_conntrack && caps.has_connmark {
            let _ = writeln!(
                out,
                "-A TACHYON_OUTPUT -m conntrack --ctstate ESTABLISHED,RELATED -m connmark ! --mark {CT_TPROXY_MARK_MASKED} -j RETURN"
            );
            let _ = writeln!(
                out,
                "-A TACHYON_OUTPUT -p tcp ! --syn -m connmark ! --mark {CT_TPROXY_MARK_MASKED} -j RETURN"
            );
        }
        if use_selective && let Some(ref targets) = selective_targets {
            let dsts = selective_dst_expanded.as_deref().unwrap_or(&[]);
            if caps.has_set && dsts.len() > IPTABLES_SELECTIVE_INLINE_LIMIT {
                let sel_dst_set = if ipv6 {
                    IPSET_SEL_DST_V6
                } else {
                    IPSET_SEL_DST_V4
                };
                let _ = writeln!(
                    out,
                    "-A TACHYON_OUTPUT -p tcp -m set --match-set {sel_dst_set} dst -j MARK --set-mark {ROUTER_TPROXY_FWMARK}"
                );
                let _ = writeln!(
                    out,
                    "-A TACHYON_OUTPUT -p udp -m set --match-set {sel_dst_set} dst -j MARK --set-mark {ROUTER_TPROXY_FWMARK}"
                );
            } else {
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
    if selected {
        let _ = writeln!(out, ":TACHYON_POLICY_DNS - [0:0]");
    }
    let _ = writeln!(out, "-F TACHYON_DNS_NAT");
    if selected {
        let _ = writeln!(out, "-F TACHYON_POLICY_DNS");
    }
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
    if selected {
        let _ = writeln!(out, ":TACHYON_POLICY_FWD - [0:0]");
    }
    if zero_trust_guest {
        let _ = writeln!(out, ":TACHYON_GUEST - [0:0]");
    }
    if webrtc_enabled {
        let _ = writeln!(out, ":TACHYON_WEBRTC - [0:0]");
    }
    let _ = writeln!(out, "-F TACHYON_INPUT");
    let _ = writeln!(out, "-F TACHYON_FORWARD");
    if selected {
        let _ = writeln!(out, "-F TACHYON_POLICY_FWD");
    }
    if zero_trust_guest {
        let _ = writeln!(out, "-F TACHYON_GUEST");
    }
    if webrtc_enabled {
        let _ = writeln!(out, "-F TACHYON_WEBRTC");
    }
    if keenetic {
        append_tproxy_input_filters(&mut out, store, &lan_ifaces, caps, webrtc_enabled);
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

    // 3. *mangle: preserve WAN->LAN port forwarding (DNAT) and inbound routed replies in TUN mode.
    // Reply packets arriving from LAN interfaces belong to inbound-initiated flows and must bypass
    // TUN policy rule `9000: not fwmark 0x2022/0xffff lookup 2022` so they exit via main/WAN
    // instead of being routed into `tun0` (preserving upper NDM fwmark bits via `/0x0000ffff`).
    if caps.has_conntrack && !lan_ifaces.is_empty() {
        let _ = writeln!(out, "*mangle");
        let _ = writeln!(out, ":TACHYON_TUN_MANGLE - [0:0]");
        let _ = writeln!(out, "-F TACHYON_TUN_MANGLE");
        for iface in &lan_ifaces {
            let pat = to_iptables_iface_pattern(iface);
            let _ = writeln!(
                out,
                "-A TACHYON_TUN_MANGLE -i {pat} -m conntrack --ctdir REPLY -j MARK --set-xmark 0x00002022/0x0000ffff"
            );
            if !ipv6 {
                let _ = writeln!(
                    out,
                    "-A TACHYON_TUN_MANGLE -i {pat} -m conntrack --ctstate DNAT -j MARK --set-xmark 0x00002022/0x0000ffff"
                );
            }
        }
        let _ = writeln!(out, "COMMIT");
    }

    out
}

fn strip_ctdir_reply_rules(sec: &str) -> String {
    let mut out = String::with_capacity(sec.len());
    for line in sec.lines() {
        if !line.contains("--ctdir REPLY") {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

async fn apply_tun_mangle_section(
    ipt_bin: &str,
    ipt_restore_bin: &str,
    mangle_sec: Option<String>,
    ipv6: bool,
) {
    let Some(sec) = mangle_sec else {
        remove_iptables_jump_all(
            ipt_bin,
            "mangle",
            "PREROUTING",
            &["-j", "TACHYON_TUN_MANGLE"],
        )
        .await;
        flush_and_delete_chain(ipt_bin, "mangle", "TACHYON_TUN_MANGLE").await;
        return;
    };
    let applied = match run_stdin_command(ipt_restore_bin, &["--noflush"], &sec).await {
        Ok(()) => true,
        Err(err) if !ipv6 && sec.contains("--ctdir REPLY") => {
            let fallback = strip_ctdir_reply_rules(&sec);
            match run_stdin_command(ipt_restore_bin, &["--noflush"], &fallback).await {
                Ok(()) => true,
                Err(fb_err) => {
                    eprintln!(
                        "[tachyon] TUN IPv4 mangle DNAT bypass skipped ({err:#}; fallback {fb_err:#})"
                    );
                    false
                }
            }
        }
        Err(err) => {
            eprintln!(
                "[tachyon] TUN {} mangle inbound reply bypass skipped ({err:#})",
                if ipv6 { "IPv6" } else { "IPv4" }
            );
            false
        }
    };
    if applied {
        if !ipv6
            && let Ok(val) =
                std::fs::read_to_string("/proc/sys/net/ipv4/netfilter/ip_conntrack_fastnat")
        {
            let trimmed = val.trim();
            if !trimmed.is_empty() && trimmed != "0" {
                eprintln!(
                    "[tachyon] WARN: ip_conntrack_fastnat={trimmed} активен в режиме TUN — на Keenetic NDMS 2.x это может нарушать проброс портов (WAN->LAN); отключите через CLI: system set net.ipv4.netfilter.ip_conntrack_fastnat 0 && system configuration save"
                );
            }
        }
        ensure_iptables_jump(
            ipt_bin,
            "mangle",
            "PREROUTING",
            &["-j", "TACHYON_TUN_MANGLE"],
        )
        .await;
    } else {
        remove_iptables_jump_all(
            ipt_bin,
            "mangle",
            "PREROUTING",
            &["-j", "TACHYON_TUN_MANGLE"],
        )
        .await;
    }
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
    if store.settings.selected_policies() {
        let _ = writeln!(out, ":TACHYON_POLICY_FWD - [0:0]");
    }
    let _ = writeln!(out, "-F TACHYON_INPUT");
    let _ = writeln!(out, "-F TACHYON_FORWARD");
    if store.settings.selected_policies() {
        let _ = writeln!(out, "-F TACHYON_POLICY_FWD");
    }
    let _ = writeln!(out, "-A TACHYON_INPUT -i lo -j RETURN");
    for lan in &lan_ifaces {
        let _ = writeln!(out, "-A TACHYON_INPUT -i {lan} -j RETURN");
    }
    let _ = writeln!(out, "-A TACHYON_FORWARD -p ipv6-icmp -j RETURN");
    for cidr in LOCAL_CIDRS_V6 {
        let _ = writeln!(out, "-A TACHYON_FORWARD -d {cidr} -j RETURN");
    }
    if store.settings.selected_policies() {
        append_direct_exclusions(&mut out, "TACHYON_FORWARD", store, true);
        append_policy_dispatch(
            &mut out,
            store,
            "TACHYON_FORWARD",
            "TACHYON_POLICY_FWD",
            false,
        );
        let _ = writeln!(out, "-A TACHYON_POLICY_FWD -j {reject_target}");
    } else {
        let _ = writeln!(out, "-A TACHYON_FORWARD -j {reject_target}");
    }
    let _ = writeln!(out, "COMMIT");
    out
}

/// Compile fail-closed `*filter` `TACHYON_KILLSWITCH` chain for `iptables-restore --noflush`.
#[cfg(test)]
pub fn compile_iptables_kill_switch(interfaces: &[String]) -> String {
    compile_iptables_kill_switch_with_mode(interfaces, false)
}

pub fn compile_iptables_kill_switch_with_mode(
    interfaces: &[String],
    allow_established_direct: bool,
) -> String {
    compile_guard(interfaces, None, false, None, allow_established_direct)
}

fn compile_guard(
    interfaces: &[String],
    store: Option<&RouterStoreData>,
    v6: bool,
    scope: Option<&crate::keenetic_policy::Scope>,
    allow_established_direct: bool,
) -> String {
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
    if let Some(store) = store {
        for chain in ["TACHYON_KILLSWITCH", "TACHYON_KILLSWITCH_IN"] {
            append_direct_exclusions(&mut out, chain, store, v6);
        }
    }
    let checks: Vec<String> = match scope {
        Some(scope) => scope
            .bindings
            .values()
            .map(|mark| format!(" {}", policy_connection_match(*mark)))
            .collect(),
        None => vec![String::new()],
    };
    for src in effective {
        for dst in effective {
            let _ = writeln!(out, "-A TACHYON_KILLSWITCH -i {src} -o {dst} -j RETURN");
        }
        if allow_established_direct {
            let _ = writeln!(
                out,
                "-A TACHYON_KILLSWITCH -i {src} -m conntrack --ctstate ESTABLISHED,RELATED -m connmark ! --mark {CT_TPROXY_MARK_MASKED} -j RETURN"
            );
        }
        for check in &checks {
            let _ = writeln!(out, "-A TACHYON_KILLSWITCH -i {src}{check} -j DROP");
            for port in [53, 853] {
                for proto in ["udp", "tcp"] {
                    let _ = writeln!(
                        out,
                        "-A TACHYON_KILLSWITCH_IN -i {src} -p {proto}{check} --dport {port} -j DROP"
                    );
                }
            }
        }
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

const LEGACY_TPROXY_MANGLE_INPUT_ACCEPT_ARGS: [&str; 11] = [
    "-m",
    "mark",
    "--mark",
    LEGACY_TPROXY_FWMARK_MASKED,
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

const EMBEDDED_NDM_NETFILTER_HOOK: &str = include_str!("../entware/ndm/netfilter.d/100-tachyon.sh");

/// Exact SHA-256 digests of unmodified Keenetic NDM hooks shipped in legacy releases
/// (`v2.0.1` / `v2.0.2`) prior to the fwmark migration (#770).
const KNOWN_SHIPPED_NDM_NETFILTER_HOOK_SHA256S: &[&str] = &[
    "3f75451018a2fbd6612243980415aa6b812f971a3f512ca6ee8bda09eaffecb4",
    "32fa17e3773f6732b814a4754d763df8bd7d099c7f98bd76893539f8496ffdea",
    "3648d6eb0770083978bdcc42f46d266b19247cf72b4dbc9d983ce9097e50217f",
];
const KNOWN_SHIPPED_NDM_IFSTATE_HOOK_SHA256S: &[&str] =
    &["92fb40f0110bf7caee99f8d84de3c8f47dab00ad2804ca3b06218feaccbf4629"];
const KNOWN_SHIPPED_NDM_FS_HOOK_SHA256S: &[&str] =
    &["67d6604bfde2d9aaf5766f70f4d1eef640d0a2e83432acc29a849b4a67856f4e"];

fn known_shipped_ndm_hook_sha256s(rel_ndm_path: &str) -> &'static [&'static str] {
    match rel_ndm_path {
        "netfilter.d/100-tachyon.sh" => KNOWN_SHIPPED_NDM_NETFILTER_HOOK_SHA256S,
        "ifstatechanged.d/100-tachyon.sh" => KNOWN_SHIPPED_NDM_IFSTATE_HOOK_SHA256S,
        "fs.d/100-tachyon.sh" => KNOWN_SHIPPED_NDM_FS_HOOK_SHA256S,
        _ => &[],
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

/// Render a shipped Entware NDM hook template for the installed Entware `--root`,
/// matching `install.sh`'s `sed "s|/opt|${ENTWARE_ROOT}|g"` substitution.
pub(crate) fn render_ndm_hook_for_root(template: &str, entware_root: &Path) -> String {
    let root_str = entware_root.to_string_lossy();
    let trimmed = root_str.trim_end_matches('/');
    if trimmed.is_empty() || trimmed == "/opt" {
        template.to_string()
    } else {
        template.replace("/opt", trimmed)
    }
}

fn normalize_ndm_hook_to_default_root(content: &str, entware_root: &Path) -> String {
    let root_str = entware_root.to_string_lossy();
    let trimmed = root_str.trim_end_matches('/');
    if trimmed.is_empty() || trimmed == "/opt" {
        content.to_string()
    } else {
        content.replace(trimmed, "/opt")
    }
}

fn is_unmodified_shipped_ndm_hook_with_hashes(
    existing: &str,
    entware_root: &Path,
    prev_share_template: Option<&str>,
    known_sha256s: &[&str],
) -> bool {
    if let Some(prev_tpl) = prev_share_template
        && existing == render_ndm_hook_for_root(prev_tpl, entware_root)
    {
        return true;
    }
    if known_sha256s.is_empty() {
        return false;
    }
    let normalized = normalize_ndm_hook_to_default_root(existing, entware_root);
    // Bijection round-trip check: forward-rendering `normalized` must reproduce `existing`
    // byte-for-byte. Prevents reverse-substitution collisions when a user edits one
    // `<custom_root>/...` path back to `/opt/...`.
    if render_ndm_hook_for_root(&normalized, entware_root) != existing {
        return false;
    }
    let digest = sha256_hex(normalized.as_bytes());
    known_sha256s.iter().any(|&h| h == digest)
}

/// Verify that an existing installed NDM hook is an unmodified copy of a shipped
/// Tachyon hook (either matching the previously staged template in `share/tachyon/hooks/ndm/`
/// rendered for `entware_root`, or matching an exact known shipped legacy release SHA-256
/// with verified forward-render round-trip equality).
/// Any user-created script or locally modified copy of the shipped hook returns `false`.
pub(crate) fn is_unmodified_shipped_ndm_hook(
    existing: &str,
    entware_root: &Path,
    rel_ndm_path: &str,
    prev_share_template: Option<&str>,
) -> bool {
    is_unmodified_shipped_ndm_hook_with_hashes(
        existing,
        entware_root,
        prev_share_template,
        known_shipped_ndm_hook_sha256s(rel_ndm_path),
    )
}

/// Keep an already-installed unmodified Keenetic NDM netfilter hook synchronized with the
/// running binary (important when upgrading from <=2.0.2 via the legacy updater,
/// which ignored `share/tachyon/hooks/ndm/`). Never creates a hook where none exists,
/// never overwrites custom user scripts or locally modified copies of the shipped hook,
/// and preserves custom `--root` prefixes.
pub(crate) fn sync_installed_ndm_netfilter_hook_for(
    ndm_dir: &Path,
    share_dir: &Path,
    entware_root: &Path,
) -> bool {
    let hook = ndm_dir.join("netfilter.d").join("100-tachyon.sh");
    if !hook.is_file() {
        return false;
    }
    let Ok(existing) = std::fs::read_to_string(&hook) else {
        return false;
    };
    let rendered = render_ndm_hook_for_root(EMBEDDED_NDM_NETFILTER_HOOK, entware_root);
    if existing == rendered {
        return false;
    }
    let prev_share_template =
        std::fs::read_to_string(share_dir.join("hooks/ndm/netfilter.d/100-tachyon.sh")).ok();
    if !is_unmodified_shipped_ndm_hook(
        &existing,
        entware_root,
        "netfilter.d/100-tachyon.sh",
        prev_share_template.as_deref(),
    ) {
        return false;
    }
    let Ok(changed) = crate::platform::write_file_if_changed_durable(&hook, rendered.as_bytes())
    else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755));
    }
    changed
}

fn parse_iptables_mark_eq(tok: &str, expected_hex_trimmed: &str) -> bool {
    let mut parts = tok.split('/');
    let Some(raw_val) = parts.next() else {
        return false;
    };
    let Some(raw_mask) = parts.next() else {
        return false;
    };
    if parts.next().is_some() {
        return false;
    }
    let val = raw_val
        .trim_start_matches("0x")
        .trim_start_matches("0X")
        .trim_start_matches('0')
        .to_ascii_lowercase();
    let mask = raw_mask
        .trim_start_matches("0x")
        .trim_start_matches("0X")
        .trim_start_matches('0')
        .to_ascii_lowercase();
    !val.is_empty() && val == expected_hex_trimmed && mask == expected_hex_trimmed
}

/// Exact token matcher for Tachyon's global unscoped `mangle/INPUT` ACCEPT rule:
/// `-A INPUT -m mark --mark <val>/<mask> -m addrtype ! --dst-type LOCAL -j ACCEPT`
/// (allowing the two `-m` matches in either order, but rejecting any extra scoping or
/// modifying flags such as `-i br0`, `-s <cidr>`, `-p tcp`, or unmasked marks).
fn line_matches_exact_tproxy_mangle_input_accept(line: &str, expected_hex_trimmed: &str) -> bool {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.len() < 4 || tokens[0] != "-A" || tokens[1] != "INPUT" {
        return false;
    }
    let mut i = 2usize;
    let mut saw_mark = false;
    let mut saw_addrtype = false;
    let mut saw_accept = false;
    while i < tokens.len() {
        match tokens[i] {
            "-m" => match tokens.get(i + 1).copied() {
                Some("mark") => {
                    if saw_mark
                        || tokens.get(i + 2).copied() != Some("--mark")
                        || !tokens
                            .get(i + 3)
                            .copied()
                            .is_some_and(|m| parse_iptables_mark_eq(m, expected_hex_trimmed))
                    {
                        return false;
                    }
                    saw_mark = true;
                    i += 4;
                }
                Some("addrtype") => {
                    if saw_addrtype
                        || tokens.get(i + 2).copied() != Some("!")
                        || tokens.get(i + 3).copied() != Some("--dst-type")
                        || !tokens
                            .get(i + 4)
                            .copied()
                            .is_some_and(|d| d.eq_ignore_ascii_case("LOCAL"))
                    {
                        return false;
                    }
                    saw_addrtype = true;
                    i += 5;
                }
                _ => return false,
            },
            "-j" => {
                if saw_accept
                    || tokens.get(i + 1).copied() != Some("ACCEPT")
                    || i + 2 != tokens.len()
                {
                    return false;
                }
                saw_accept = true;
                i += 2;
            }
            _ => return false,
        }
    }
    saw_mark && saw_addrtype && saw_accept
}

fn line_matches_tproxy_mangle_input_accept(line: &str) -> bool {
    line_matches_exact_tproxy_mangle_input_accept(line, "20000000")
}

fn line_matches_legacy_tproxy_mangle_input_accept(line: &str) -> bool {
    line_matches_exact_tproxy_mangle_input_accept(line, "4000000")
}

pub(crate) fn mangle_input_accept_is_first(mangle_s: &str) -> bool {
    let first_input = mangle_s
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("-A INPUT "));
    first_input.is_some_and(line_matches_tproxy_mangle_input_accept)
}

pub(crate) fn mangle_input_accept_is_clean_and_first(mangle_s: &str) -> bool {
    let has_legacy = mangle_s
        .lines()
        .any(line_matches_legacy_tproxy_mangle_input_accept);
    !has_legacy && mangle_input_accept_is_first(mangle_s)
}

/// Additive Phase-1 insertion of the current (`0x20000000`) global `mangle/INPUT` ACCEPT
/// rule at position 1 without deleting any legacy (`0x04000000`) rule, any existing working
/// copy, or any rule by numeric index (avoiding TOCTOU deletion of concurrent firmware rules).
async fn ensure_tproxy_mangle_input_accept_additive(bin: &str) -> bool {
    if let Ok(existing) = run_iptables_output(bin, &["-t", "mangle", "-S", "INPUT"]).await
        && mangle_input_accept_is_first(&existing)
    {
        return true;
    }
    let mut insert_args = Vec::with_capacity(TPROXY_MANGLE_INPUT_ACCEPT_ARGS.len() + 5);
    insert_args.extend(["-t", "mangle", "-I", "INPUT", "1"]);
    insert_args.extend_from_slice(&TPROXY_MANGLE_INPUT_ACCEPT_ARGS);
    run_iptables_status(bin, &insert_args).await
}

/// Phase-3 removal of only the legacy (`0x04000000`) `mangle/INPUT` ACCEPT rule after
/// `*mangle COMMIT` has atomically migrated to `0x20000000`.
async fn remove_legacy_tproxy_mangle_input_accept(bin: &str) {
    remove_iptables_jump_all(
        bin,
        "mangle",
        "INPUT",
        &LEGACY_TPROXY_MANGLE_INPUT_ACCEPT_ARGS,
    )
    .await;
}

/// Phase-3 checked removal: removes legacy `0x04000000` `mangle/INPUT` ACCEPT rules and
/// verifies via `-t mangle -S INPUT` that none remain.
async fn remove_legacy_tproxy_mangle_input_accept_checked(bin: &str) -> anyhow::Result<()> {
    remove_legacy_tproxy_mangle_input_accept(bin).await;
    let listing = run_iptables_output(bin, &["-t", "mangle", "-S", "INPUT"])
        .await
        .map_err(|err| {
            anyhow::anyhow!(
                "failed to verify `{bin} -t mangle -S INPUT` after legacy 0x04000000 cleanup: {err:#}"
            )
        })?;
    if listing
        .lines()
        .any(line_matches_legacy_tproxy_mangle_input_accept)
    {
        anyhow::bail!(
            "legacy 0x04000000 mangle/INPUT ACCEPT rule still present after Phase-3 cleanup ({bin})"
        );
    }
    Ok(())
}

async fn remove_tproxy_mangle_input_accept(bin: &str) {
    remove_legacy_tproxy_mangle_input_accept(bin).await;
    remove_iptables_jump_all(bin, "mangle", "INPUT", &TPROXY_MANGLE_INPUT_ACCEPT_ARGS).await;
}

/// Phase-3 checked removal for `!caps.has_addrtype`: attempts to remove both legacy and
/// current `mangle/INPUT` ACCEPT rules and verifies via `-t mangle -S INPUT` that none remain.
async fn remove_tproxy_mangle_input_accept_checked(bin: &str) -> anyhow::Result<()> {
    remove_tproxy_mangle_input_accept(bin).await;
    let listing = run_iptables_output(bin, &["-t", "mangle", "-S", "INPUT"])
        .await
        .map_err(|err| {
            anyhow::anyhow!(
                "failed to verify `{bin} -t mangle -S INPUT` after mangle/INPUT ACCEPT cleanup: {err:#}"
            )
        })?;
    if listing.lines().any(|l| {
        line_matches_legacy_tproxy_mangle_input_accept(l)
            || line_matches_tproxy_mangle_input_accept(l)
    }) {
        anyhow::bail!(
            "TProxy mangle/INPUT ACCEPT rule still present after Phase-3 cleanup ({bin})"
        );
    }
    Ok(())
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

/// Extract a single `*table ... COMMIT` section from an `iptables-restore` script.
/// Applying IPv6 tables individually (`*filter`, optional `*nat`, then `*mangle` last)
/// prevents legacy `ip6tables-restore` from committing new `*mangle` fwmark rules before
/// a later `*filter` section fails.
fn extract_restore_table_section(script: &str, table_header: &str) -> Option<String> {
    let mut out = String::new();
    let mut in_table = false;
    let mut found = false;
    for line in script.lines() {
        let trimmed = line.trim();
        if !in_table {
            if trimmed == table_header {
                in_table = true;
                found = true;
                out.push_str(line);
                out.push('\n');
            }
        } else {
            out.push_str(line);
            out.push('\n');
            if trimmed == "COMMIT" {
                break;
            }
        }
    }
    if found { Some(out) } else { None }
}

fn effective_fakeip_v6_cidr(store: &RouterStoreData) -> &str {
    let trimmed = store.settings.fakeip_inet6_range.trim();
    if trimmed.is_empty() {
        crate::store::DEFAULT_FAKEIP_V6
    } else {
        trimmed
    }
}

/// Phase-1 purely additive IPv4 TProxy RPDB preparation: NEVER deletes any existing
/// working RPDB rules (`0x04000000`, `0x10000000`, or `0x20000000`). Replaces the local
/// delivery route in table 100 and adds only the missing `pref 97/98/99` rules.
async fn prepare_tproxy_policy_routes_v4_with_runner<S, SFut, R, RFut>(
    read_rules: S,
    mut run_ip: R,
) -> anyhow::Result<()>
where
    S: FnOnce() -> SFut,
    SFut: std::future::Future<Output = Option<String>>,
    R: FnMut(&[&str]) -> RFut,
    RFut: std::future::Future<Output = anyhow::Result<()>>,
{
    let Some(existing) = read_rules().await else {
        anyhow::bail!(
            "failed to read IPv4 RPDB rules (`ip rule show`) before Phase-1 TProxy preparation"
        );
    };
    let prio_lo: u32 = TPROXY_RULE_PRIO_LO.parse().unwrap_or(97);
    let prio_lan: u32 = TPROXY_RULE_PRIO_LAN.parse().unwrap_or(98);
    let prio_router: u32 = TPROXY_RULE_PRIO_ROUTER.parse().unwrap_or(99);

    run_ip(&[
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
    if !crate::net_stack::has_strict_tproxy_iif_lo_rule(&existing, prio_lo, TPROXY_FWMARK) {
        run_ip(&[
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
    }
    if !crate::net_stack::has_strict_tproxy_rpdb_rule(&existing, prio_lan, TPROXY_FWMARK) {
        run_ip(&[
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
    }
    if !crate::net_stack::has_strict_tproxy_rpdb_rule(&existing, prio_router, ROUTER_TPROXY_FWMARK)
    {
        run_ip(&[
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
    }
    Ok(())
}

async fn prepare_tproxy_policy_routes_v4() -> anyhow::Result<()> {
    prepare_tproxy_policy_routes_v4_with_runner(
        || crate::net_stack::read_ip_rules_stdout(false),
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

/// Phase-1 purely additive IPv6 TProxy RPDB preparation: NEVER deletes any existing
/// working RPDB rules (`0x04000000`, `0x10000000`, or `0x20000000`). Replaces the local
/// delivery route in table 100 (plus `fakeip_v6` when enabled) and adds only missing rules.
async fn prepare_tproxy_policy_routes_v6_with_runner_at<S, SFut, R, RFut>(
    store: &RouterStoreData,
    fakeip_state_path: &Path,
    read_rules: S,
    mut run_ip: R,
) -> anyhow::Result<()>
where
    S: FnOnce() -> SFut,
    SFut: std::future::Future<Output = Option<String>>,
    R: FnMut(&[&str]) -> RFut,
    RFut: std::future::Future<Output = anyhow::Result<()>>,
{
    let Some(existing) = read_rules().await else {
        anyhow::bail!(
            "failed to read IPv6 RPDB rules (`ip -6 rule show`) before Phase-1 TProxy preparation"
        );
    };
    let prio_lo: u32 = TPROXY_RULE_PRIO_LO.parse().unwrap_or(97);
    let prio_lan: u32 = TPROXY_RULE_PRIO_LAN.parse().unwrap_or(98);
    let prio_router: u32 = TPROXY_RULE_PRIO_ROUTER.parse().unwrap_or(99);
    let fakeip_v6 = effective_fakeip_v6_cidr(store).to_string();

    run_ip(&[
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
    .await?;
    if store.settings.fakeip_enabled {
        record_applied_fakeip_v6_cidr_at(fakeip_state_path, &fakeip_v6)?;
        run_ip(&["-6", "route", "replace", &fakeip_v6, "dev", "lo"]).await?;
    }
    if !crate::net_stack::has_strict_tproxy_iif_lo_rule(&existing, prio_lo, TPROXY_FWMARK) {
        run_ip(&[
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
        .await?;
    }
    if !crate::net_stack::has_strict_tproxy_rpdb_rule(&existing, prio_lan, TPROXY_FWMARK) {
        run_ip(&[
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
        .await?;
    }
    if !crate::net_stack::has_strict_tproxy_rpdb_rule(&existing, prio_router, ROUTER_TPROXY_FWMARK)
    {
        run_ip(&[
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
        .await?;
    }
    Ok(())
}

async fn prepare_tproxy_policy_routes_v6_at(
    store: &RouterStoreData,
    fakeip_state_path: &Path,
) -> anyhow::Result<()> {
    prepare_tproxy_policy_routes_v6_with_runner_at(
        store,
        fakeip_state_path,
        || crate::net_stack::read_ip_rules_stdout(true),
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
async fn acquire_iptables_apply_lock_at(
    lock_path: &Path,
    attempts: u16,
    delay: Duration,
) -> anyhow::Result<std::fs::File> {
    use std::os::fd::AsRawFd as _;
    const LOCK_EX: i32 = 2;
    const LOCK_NB: i32 = 4;
    unsafe extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }
    if let Some(parent) = lock_path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| {
            anyhow::anyhow!(
                "failed to create lock directory {} for iptables apply lock: {err}",
                parent.display()
            )
        })?;
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(lock_path)
        .map_err(|err| {
            anyhow::anyhow!(
                "failed to open exclusive iptables apply lock {}: {err}",
                lock_path.display()
            )
        })?;
    for _ in 0..attempts.max(1) {
        let rc = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) };
        if rc == 0 {
            return Ok(file);
        }
        tokio::time::sleep(delay).await;
    }
    anyhow::bail!(
        "timed out acquiring exclusive iptables apply lock {}; refusing to mutate network stack or FakeIP route state concurrently",
        lock_path.display()
    )
}

#[cfg(target_os = "linux")]
async fn acquire_iptables_apply_lock() -> anyhow::Result<std::fs::File> {
    let lock_path = crate::store::runtime_state_dir().join("net_stack.lock");
    acquire_iptables_apply_lock_at(&lock_path, 400, Duration::from_millis(25)).await
}

async fn apply_socks_teardown_iptables_with<T, TFut, C, CFut>(
    store: &RouterStoreData,
    fakeip_state_path: &Path,
    has_ip6tables_bin: bool,
    has_ip6tables_kernel: bool,
    teardown_fn: T,
    cleanup_fakeip_v6: C,
) -> anyhow::Result<()>
where
    T: FnOnce() -> TFut,
    TFut: std::future::Future<Output = ()>,
    C: FnOnce(std::path::PathBuf, String, bool) -> CFut,
    CFut: std::future::Future<Output = anyhow::Result<()>>,
{
    teardown_fn().await;
    let state_has_entries = fakeip_v6_state_file_has_entries(fakeip_state_path);
    if !has_ip6tables_bin {
        if state_has_entries {
            anyhow::bail!(
                "ip6tables binary is unavailable during SOCKS teardown while previously applied IPv6 FakeIP routes remain recorded in {}; preserving IPv6 state and refusing to report clean teardown",
                fakeip_state_path.display()
            );
        }
        return Ok(());
    }
    let cur = effective_fakeip_v6_cidr(store).to_string();
    let verify_v6_routes = has_ip6tables_kernel || state_has_entries;
    cleanup_fakeip_v6(fakeip_state_path.to_path_buf(), cur, verify_v6_routes).await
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
    let _net_stack_lock = acquire_iptables_apply_lock().await?;
    crate::keenetic_policy::validate(store)?;
    if store.settings.selected_policies() {
        let result = Box::pin(keenetic::apply_selected(store)).await;
        if result.is_err() {
            crate::keenetic_policy::apply_failed().await;
        }
        return result;
    }
    let result = Box::pin(apply_resolved_iptables(store)).await;
    keenetic::finish_all(store, result.is_ok()).await?;
    result.map(drop)
}

// Return the actual restore scripts so the selected-policy verifier can
// compare the kernel against the same rules without probing or compiling twice.
type RestoreScripts = (String, Option<String>);

async fn apply_resolved_iptables(store: &RouterStoreData) -> anyhow::Result<RestoreScripts> {
    let platform_paths = crate::platform::paths();
    let fakeip_v6_state_file = platform_paths
        .runtime_tmpfs_dir
        .join(FAKEIP_V6_ROUTES_STATE_FILE);
    let fakeip_v6_state_ref = fakeip_v6_state_file.as_path();

    if store.settings.proxy_mode == "socks" {
        let caps = tokio::task::spawn_blocking(probe_entware_net_caps).await?;
        let has_ip6_bin = caps.ip6tables_bin.is_some();
        return apply_socks_teardown_iptables_with(
            store,
            fakeip_v6_state_ref,
            has_ip6_bin,
            caps.has_ip6tables,
            || async move {
                teardown_iptables_network_stack_without_fakeip_v6(has_ip6_bin).await;
            },
            |state_path, cur, verify_v6_routes| async move {
                if verify_v6_routes {
                    cleanup_stale_fakeip_v6_routes_checked_at(&state_path, Some(&cur), None)
                        .await?;
                } else {
                    cleanup_stale_fakeip_v6_routes_best_effort_at(&state_path, Some(&cur)).await;
                }
                Ok(())
            },
        )
        .await
        .map(|()| RestoreScripts::default());
    }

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
        "xt_connmark",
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
    let wan6_cache = tokio::task::spawn_blocking(crate::store::probe_wan6_runtime_state).await?;

    apply_iptables_network_stack_core(
        store,
        &caps,
        wan6_cache.wan6_available,
        platform_paths,
        || find_bin_with_path_fallback(IPSET_BIN_CANDIDATES, "ipset"),
        || async { ensure_bridge_netfilter_disabled().await },
        || async {
            cleanup_policy_rules_v4().await;
            crate::net_stack::tun_guard_sync_family(store, false).await
        },
        || async { prepare_tproxy_policy_routes_v4().await },
        || async { cleanup_legacy_fwmark_policy_rules_checked(false).await },
        || async { prepare_tproxy_policy_routes_v6_at(store, fakeip_v6_state_ref).await },
        || async {
            cleanup_legacy_fwmark_policy_rules_checked(true).await?;
            let cur = effective_fakeip_v6_cidr(store);
            let keep = store.settings.fakeip_enabled.then_some(cur);
            cleanup_stale_fakeip_v6_routes_checked_at(fakeip_v6_state_ref, Some(cur), keep).await?;
            Ok(())
        },
        |is_tun, verify_v6_routes| async move {
            cleanup_policy_rules_v6_without_fakeip_routes().await;
            let cur = effective_fakeip_v6_cidr(store);
            if verify_v6_routes {
                cleanup_stale_fakeip_v6_routes_checked_at(fakeip_v6_state_ref, Some(cur), None)
                    .await?;
            } else {
                cleanup_stale_fakeip_v6_routes_best_effort_at(fakeip_v6_state_ref, Some(cur)).await;
            }
            if is_tun {
                crate::net_stack::tun_guard_sync_family(store, true).await?;
            }
            Ok(())
        },
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn apply_iptables_network_stack_core<
    FIpset,
    FSysctl,
    FutSysctl,
    FV4Tun,
    FutV4Tun,
    FV4Prep,
    FutV4Prep,
    FV4Leg,
    FutV4Leg,
    FV6Prep,
    FutV6Prep,
    FV6Leg,
    FutV6Leg,
    FV6Clean,
    FutV6Clean,
>(
    store: &RouterStoreData,
    caps: &EntwareNetCaps,
    wan6_available: bool,
    platform_paths: &crate::platform::PlatformPaths,
    find_ipset: FIpset,
    disable_bridge_nf: FSysctl,
    apply_v4_tun_rpdb: FV4Tun,
    prepare_v4_tproxy_rpdb: FV4Prep,
    cleanup_v4_legacy_rpdb: FV4Leg,
    prepare_v6_tproxy_rpdb: FV6Prep,
    cleanup_v6_legacy_rpdb: FV6Leg,
    cleanup_v6_rpdb: FV6Clean,
) -> anyhow::Result<RestoreScripts>
where
    FIpset: FnOnce() -> Option<String>,
    FSysctl: FnOnce() -> FutSysctl,
    FutSysctl: std::future::Future<Output = ()>,
    FV4Tun: FnOnce() -> FutV4Tun,
    FutV4Tun: std::future::Future<Output = anyhow::Result<()>>,
    FV4Prep: FnOnce() -> FutV4Prep,
    FutV4Prep: std::future::Future<Output = anyhow::Result<()>>,
    FV4Leg: FnOnce() -> FutV4Leg,
    FutV4Leg: std::future::Future<Output = anyhow::Result<()>>,
    FV6Prep: FnOnce() -> FutV6Prep,
    FutV6Prep: std::future::Future<Output = anyhow::Result<()>>,
    FV6Leg: FnOnce() -> FutV6Leg,
    FutV6Leg: std::future::Future<Output = anyhow::Result<()>>,
    FV6Clean: FnOnce(bool, bool) -> FutV6Clean,
    FutV6Clean: std::future::Future<Output = anyhow::Result<()>>,
{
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

    if store.settings.selected_policies() {
        anyhow::ensure!(
            caps.has_mac
                && caps.has_addrtype
                && caps.has_conntrack
                && (store.settings.dont_touch_dhcp || caps.has_redirect),
            store.settings.policy_text("Для политик Keenetic нужны модули ядра mac, addrtype, conntrack и поддержка REDIRECT при перехвате DNS.", "Missing kernel match or DNS REDIRECT support for Keenetic policies")
        );
    }
    let ipv6_state = crate::store::resolve_effective_ipv6_state(&store.settings, wan6_available);
    let ipv6_active = ipv6_state.is_active() && caps.has_ip6tables;
    let ipv6_mode_off = crate::store::normalize_ipv6_mode(&store.settings.ipv6_mode) == "off";
    let forward_guard = (ipv6_state.is_leak_guard() || ipv6_mode_off) && caps.has_ip6tables;
    let dns_port = effective_entware_dns_port(store);

    // Fail fast before mutating any sysctl, ipset, iptables, or RPDB state when IPv6
    // requires ip6tables / ip6tables-restore and a required binary is missing.
    validate_ipv6_iptables_prereqs(
        caps,
        &store.settings.ipv6_mode,
        ipv6_state.is_active(),
        forward_guard,
    )?;

    disable_bridge_nf().await;

    // Keep an installed unmodified Keenetic NDM netfilter hook synchronized with the new fwmark.
    let _ = sync_installed_ndm_netfilter_hook_for(
        &platform_paths.ndm_dir,
        &platform_paths.share_dir,
        &platform_paths.root,
    );

    // 1. Atomic ipset restore (if kernel xt_set is active; fail clearly if ipset binary is absent)
    LAST_CAPS_SOCKET_MATCH.store(caps.has_socket_match, std::sync::atomic::Ordering::Relaxed);
    LAST_CAPS_REDIRECT.store(caps.has_redirect, std::sync::atomic::Ordering::Relaxed);
    LAST_CAPS_ADDRTYPE.store(caps.has_addrtype, std::sync::atomic::Ordering::Relaxed);
    LAST_CAPS_INITIALIZED.store(true, std::sync::atomic::Ordering::Relaxed);
    if let Some(ipset_bin) = resolve_required_ipset_bin(caps, find_ipset)? {
        let ipset_script = compile_ipset_restore_script(store, ipv6_active);
        run_stdin_command(&ipset_bin, &["restore", "-!"], &ipset_script).await?;
    }

    // 2. Compile IPv4 & IPv6 rulesets without flushing firmware rules
    let is_tun = store.settings.proxy_mode == "tun";
    // In selected mode the hooks are part of the corresponding restore
    // transaction and verified by install(). A failed -C must not insert a
    // second hook ahead of the firmware classifier or the kill switch.
    let policy_hooks = store.settings.selected_policies();
    let (mut v4_rules, mut v6_rules_opt) = if is_tun {
        compile_iptables_tun_ruleset_with_caps(store, ipv6_active, dns_port, caps)
    } else {
        compile_iptables_tproxy_ruleset_with_caps(store, ipv6_active, dns_port, caps)
    };

    keenetic::prepare_hooks(store, ipt_bin, false, caps.has_redirect, &mut v4_rules).await?;
    if let (Some(v6), Some(bin)) = (v6_rules_opt.as_mut(), caps.ip6tables_bin.as_deref()) {
        keenetic::prepare_hooks(store, bin, true, caps.has_redirect, v6).await?;
    }
    // 3. Apply IPv4 stack using table-by-table two-phase migration (IPv6 untouched until step 4):
    //    Phase 1: *filter -> *nat -> filter/nat jumps -> additive 0x20000000 RPDB & mangle/INPUT
    //    Phase 2: *mangle COMMIT (single atomic kernel flip from 0x04000000 -> 0x20000000)
    //    Phase 3: mangle jumps -> remove legacy 0x04000000 RPDB & legacy mangle/INPUT
    let v4_filter = extract_restore_table_section(&v4_rules, "*filter");
    let v4_nat = extract_restore_table_section(&v4_rules, "*nat");
    let v4_mangle = extract_restore_table_section(&v4_rules, "*mangle");
    if v4_filter.is_none() && v4_nat.is_none() && v4_mangle.is_none() {
        anyhow::bail!("compiled IPv4 iptables ruleset has no *filter/*nat/*mangle sections");
    }
    if let Some(sec) = v4_filter {
        run_stdin_command(ipt_restore_bin, &["--noflush"], &sec)
            .await
            .map_err(|err| {
                anyhow::anyhow!(
                    "iptables-restore *filter failed ({err:#}); preserving existing IPv4 *mangle chains and RPDB"
                )
            })?;
    }
    if let Some(sec) = v4_nat {
        run_stdin_command(ipt_restore_bin, &["--noflush"], &sec)
            .await
            .map_err(|err| {
                anyhow::anyhow!(
                    "iptables-restore *nat failed ({err:#}); preserving existing IPv4 *mangle chains and RPDB"
                )
            })?;
    }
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
        apply_tun_mangle_section(ipt_bin, ipt_restore_bin, v4_mangle, false).await;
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
        apply_v4_tun_rpdb().await?;
    } else {
        remove_iptables_jump_all(
            ipt_bin,
            "mangle",
            "PREROUTING",
            &["-j", "TACHYON_TUN_MANGLE"],
        )
        .await;
        flush_and_delete_chain(ipt_bin, "mangle", "TACHYON_TUN_MANGLE").await;
        remove_iptables_jump_all(
            ipt_bin,
            "nat",
            "POSTROUTING",
            &["-j", "TACHYON_POSTROUTING"],
        )
        .await;
        if !policy_hooks {
            ensure_required_iptables_jump(ipt_bin, "filter", "INPUT", &["-j", "TACHYON_INPUT"])
                .await?;
            ensure_required_iptables_jump(ipt_bin, "filter", "FORWARD", &["-j", "TACHYON_FORWARD"])
                .await?;
        }
        if caps.has_redirect && (!policy_hooks || store.settings.dont_touch_dhcp) {
            ensure_required_iptables_jump(ipt_bin, "nat", "PREROUTING", &["-j", "TACHYON_DNS_NAT"])
                .await?;
        }
        // Phase 1: install new 0x20000000 RPDB + mangle/INPUT BEFORE flipping *mangle.
        prepare_v4_tproxy_rpdb().await?;
        if caps.has_addrtype && !ensure_tproxy_mangle_input_accept_additive(ipt_bin).await {
            anyhow::bail!("failed to install required iptables mangle/INPUT TProxy ACCEPT rule");
        }
        // Phase 2: single atomic *mangle COMMIT.
        if let Some(sec) = v4_mangle {
            run_stdin_command(ipt_restore_bin, &["--noflush"], &sec)
                .await
                .map_err(|err| {
                    anyhow::anyhow!(
                        "iptables-restore *mangle failed ({err:#}); preserving existing IPv4 chains and legacy RPDB"
                    )
                })?;
        }
        // Phase 3: ensure mangle jumps, then remove legacy 0x04000000 rules.
        if !policy_hooks {
            ensure_required_iptables_jump(
                ipt_bin,
                "mangle",
                "PREROUTING",
                &["-j", "TACHYON_PREROUTING"],
            )
            .await?;
        }
        if caps.has_socket_match && !policy_hooks {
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
        cleanup_v4_legacy_rpdb().await?;
        if caps.has_addrtype {
            remove_legacy_tproxy_mangle_input_accept_checked(ipt_bin).await?;
        } else {
            remove_tproxy_mangle_input_accept_checked(ipt_bin).await?;
        }
    }

    // 4. IPv6 stack: skip kernel IPv6 mutations when ip6tables is absent, so existing
    //    kernel IPv6 chains never lose routes if ip6tables disappeared during upgrade.
    //    However, if previously applied IPv6 FakeIP routes remain recorded on disk, return
    //    an error instead of reporting clean IPv6 teardown.
    let Some(ip6_bin) = caps.ip6tables_bin.as_deref() else {
        let state_path = platform_paths
            .runtime_tmpfs_dir
            .join(FAKEIP_V6_ROUTES_STATE_FILE);
        if fakeip_v6_state_file_has_entries(&state_path) {
            anyhow::bail!(
                "ip6tables binary is unavailable while previously applied IPv6 FakeIP routes remain recorded in {}; preserving kernel IPv6 chains/RPDB and refusing to report clean IPv6 teardown",
                state_path.display()
            );
        }
        return Ok((v4_rules, None));
    };
    if let Some(v6_rules) = &v6_rules_opt {
        let Some(ip6_restore_bin) = caps.ip6tables_restore_bin.as_deref() else {
            anyhow::bail!(
                "ip6tables-restore binary is unavailable while IPv6 interception is active; refusing to mutate IPv6 chains or RPDB"
            );
        };
        let filter_sec = extract_restore_table_section(v6_rules, "*filter");
        let nat_sec = extract_restore_table_section(v6_rules, "*nat");
        let mangle_sec = extract_restore_table_section(v6_rules, "*mangle");
        if filter_sec.is_none() && nat_sec.is_none() && mangle_sec.is_none() {
            anyhow::bail!("compiled IPv6 iptables ruleset has no *filter/*nat/*mangle sections");
        }
        if let Some(sec) = filter_sec {
            run_stdin_command(ip6_restore_bin, &["--noflush"], &sec)
                .await
                .map_err(|err| {
                    anyhow::anyhow!(
                        "ip6tables-restore *filter failed ({err:#}); preserving existing IPv6 *mangle chains and RPDB"
                    )
                })?;
        }
        let mut ip6_nat_ok = nat_sec.is_some();
        if let Some(sec) = nat_sec
            && let Err(err) = run_stdin_command(ip6_restore_bin, &["--noflush"], &sec).await
        {
            if store.settings.selected_policies() && !store.settings.dont_touch_dhcp {
                return Err(err);
            }
            ip6_nat_ok = false;
            eprintln!(
                "[tachyon] ip6tables *nat unsupported on this kernel ({err:#}); applying IPv6 *filter/*mangle only"
            );
        }
        if is_tun {
            remove_iptables_jump_all(
                ip6_bin,
                "mangle",
                "PREROUTING",
                &["-j", "TACHYON_PREROUTING"],
            )
            .await;
            remove_iptables_jump_all(
                ip6_bin,
                "mangle",
                "PREROUTING",
                &["-p", "tcp", "-m", "socket", "-j", "TACHYON_DIVERT"],
            )
            .await;
            remove_iptables_jump_all(ip6_bin, "mangle", "OUTPUT", &["-j", "TACHYON_OUTPUT"]).await;
            remove_tproxy_mangle_input_accept(ip6_bin).await;
            apply_tun_mangle_section(ip6_bin, ip6_restore_bin, mangle_sec, true).await;
            ensure_required_iptables_jump(ip6_bin, "filter", "INPUT", &["-j", "TACHYON_INPUT"])
                .await?;
            ensure_required_iptables_jump(ip6_bin, "filter", "FORWARD", &["-j", "TACHYON_FORWARD"])
                .await?;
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
            cleanup_v6_rpdb(true, true).await?;
        } else {
            remove_iptables_jump_all(
                ip6_bin,
                "mangle",
                "PREROUTING",
                &["-j", "TACHYON_TUN_MANGLE"],
            )
            .await;
            flush_and_delete_chain(ip6_bin, "mangle", "TACHYON_TUN_MANGLE").await;
            if !policy_hooks {
                ensure_required_iptables_jump(ip6_bin, "filter", "INPUT", &["-j", "TACHYON_INPUT"])
                    .await?;
                ensure_required_iptables_jump(
                    ip6_bin,
                    "filter",
                    "FORWARD",
                    &["-j", "TACHYON_FORWARD"],
                )
                .await?;
            }
            if ip6_nat_ok && caps.has_redirect && (!policy_hooks || store.settings.dont_touch_dhcp)
            {
                ensure_iptables_jump(ip6_bin, "nat", "PREROUTING", &["-j", "TACHYON_DNS_NAT"])
                    .await;
            }
            // Phase 1: install new 0x20000000 IPv6 RPDB + mangle/INPUT BEFORE flipping *mangle.
            prepare_v6_tproxy_rpdb().await?;
            if caps.has_addrtype && !ensure_tproxy_mangle_input_accept_additive(ip6_bin).await {
                anyhow::bail!(
                    "failed to install required ip6tables mangle/INPUT TProxy ACCEPT rule"
                );
            }
            // Phase 2: single atomic IPv6 *mangle COMMIT.
            if let Some(sec) = mangle_sec {
                run_stdin_command(ip6_restore_bin, &["--noflush"], &sec)
                    .await
                    .map_err(|err| {
                        anyhow::anyhow!(
                            "ip6tables-restore *mangle failed ({err:#}); preserving existing IPv6 chains and legacy RPDB"
                        )
                    })?;
            }
            // Phase 3: ensure mangle jumps, then remove legacy 0x04000000 rules.
            if !policy_hooks {
                ensure_required_iptables_jump(
                    ip6_bin,
                    "mangle",
                    "PREROUTING",
                    &["-j", "TACHYON_PREROUTING"],
                )
                .await?;
            }
            if caps.has_socket_match && !policy_hooks {
                ensure_required_iptables_jump(
                    ip6_bin,
                    "mangle",
                    "PREROUTING",
                    &["-p", "tcp", "-m", "socket", "-j", "TACHYON_DIVERT"],
                )
                .await?;
            }
            ensure_required_iptables_jump(ip6_bin, "mangle", "OUTPUT", &["-j", "TACHYON_OUTPUT"])
                .await?;
            cleanup_v6_legacy_rpdb().await?;
            if caps.has_addrtype {
                remove_legacy_tproxy_mangle_input_accept_checked(ip6_bin).await?;
            } else {
                remove_tproxy_mangle_input_accept_checked(ip6_bin).await?;
            }
        }
    } else if forward_guard {
        let Some(ip6_restore_bin) = caps.ip6tables_restore_bin.as_deref() else {
            anyhow::bail!(
                "ip6tables-restore binary is unavailable while IPv6 leak guard is enabled; refusing to leave IPv6 unguarded"
            );
        };
        let mut guard_rules = compile_iptables_v6_leak_guard_ruleset(store, caps);
        if policy_hooks {
            keenetic::prepare_filter(ip6_bin, &mut guard_rules).await?;
        }
        run_stdin_command(ip6_restore_bin, &["--noflush"], &guard_rules)
            .await
            .map_err(|err| anyhow::anyhow!("ip6tables-restore leak guard failed: {err:#}"))?;
        v6_rules_opt = Some(guard_rules);
        if !policy_hooks {
            if !ensure_iptables_jump(ip6_bin, "filter", "FORWARD", &["-j", "TACHYON_FORWARD"]).await
            {
                anyhow::bail!(
                    "failed to ensure ip6tables filter/FORWARD -> TACHYON_FORWARD leak guard"
                );
            }
            ensure_iptables_jump(ip6_bin, "filter", "INPUT", &["-j", "TACHYON_INPUT"]).await;
        }
        teardown_family_mangle_and_nat_iptables(ip6_bin).await;
        cleanup_v6_rpdb(is_tun, true).await?;
    } else {
        let state_path = platform_paths
            .runtime_tmpfs_dir
            .join(FAKEIP_V6_ROUTES_STATE_FILE);
        let verify_v6_routes = caps.has_ip6tables || fakeip_v6_state_file_has_entries(&state_path);
        teardown_family_iptables(ip6_bin).await;
        cleanup_v6_rpdb(is_tun, verify_v6_routes).await?;
    }

    Ok((v4_rules, v6_rules_opt))
}

fn validate_ipv6_iptables_prereqs(
    caps: &EntwareNetCaps,
    ipv6_mode: &str,
    ipv6_state_active: bool,
    forward_guard: bool,
) -> anyhow::Result<()> {
    if caps.ip6tables_bin.is_none() {
        let norm_mode = crate::store::normalize_ipv6_mode(ipv6_mode);
        if matches!(norm_mode.as_str(), "dual_stack" | "tunnel_over_v4") {
            anyhow::bail!(
                "ip6tables binary is unavailable while ipv6_mode is '{norm_mode}'; refusing to mutate firewall or clear IPv6 RPDB"
            );
        }
        return Ok(());
    }
    if caps.ip6tables_restore_bin.is_none() {
        if ipv6_state_active {
            anyhow::bail!(
                "ip6tables-restore binary is unavailable while IPv6 interception is active; refusing to mutate IPv6 rules or RPDB"
            );
        }
        if forward_guard {
            anyhow::bail!(
                "ip6tables-restore binary is unavailable while IPv6 leak guard is enabled; refusing to mutate IPv6 rules or leave IPv6 unguarded"
            );
        }
    }
    Ok(())
}

/// Idempotently reconcile iptables/ipset/policy-routing state (invoked by NDM/Merlin hooks).
pub async fn reconcile_iptables_network_stack(store: &RouterStoreData) -> anyhow::Result<()> {
    apply_iptables_network_stack(store).await
}

async fn teardown_family_mangle_and_nat_iptables(bin: &str) {
    remove_tproxy_mangle_input_accept(bin).await;
    remove_iptables_jump_all(
        bin,
        "mangle",
        "PREROUTING",
        &["-p", "tcp", "-m", "socket", "-j", "TACHYON_DIVERT"],
    )
    .await;
    remove_iptables_jump_all(bin, "mangle", "PREROUTING", &["-j", "TACHYON_PREROUTING"]).await;
    remove_iptables_jump_all(bin, "mangle", "PREROUTING", &["-j", "TACHYON_TUN_MANGLE"]).await;
    remove_iptables_jump_all(bin, "mangle", "OUTPUT", &["-j", "TACHYON_OUTPUT"]).await;
    remove_iptables_jump_all(bin, "nat", "PREROUTING", &["-j", "TACHYON_DNS_NAT"]).await;
    remove_iptables_jump_all(bin, "nat", "POSTROUTING", &["-j", "TACHYON_POSTROUTING"]).await;

    for (table, chain) in [
        ("mangle", "TACHYON_PREROUTING"),
        ("mangle", "TACHYON_TUN_MANGLE"),
        ("mangle", "TACHYON_TPROXY"),
        ("mangle", "TACHYON_DIVERT"),
        ("mangle", "TACHYON_OUTPUT"),
        ("nat", "TACHYON_DNS_NAT"),
        ("nat", "TACHYON_POLICY_DNS"),
        ("nat", "TACHYON_POSTROUTING"),
    ] {
        flush_and_delete_chain(bin, table, chain).await;
    }
}

async fn teardown_family_iptables(bin: &str) {
    teardown_family_mangle_and_nat_iptables(bin).await;
    remove_iptables_jump_all(bin, "filter", "INPUT", &["-j", "TACHYON_INPUT"]).await;
    remove_iptables_jump_all(bin, "filter", "FORWARD", &["-j", "TACHYON_FORWARD"]).await;

    for (table, chain) in [
        ("filter", "TACHYON_INPUT"),
        ("filter", "TACHYON_FORWARD"),
        ("filter", "TACHYON_POLICY_FWD"),
        ("filter", "TACHYON_GUEST"),
        ("filter", "TACHYON_WEBRTC"),
    ] {
        flush_and_delete_chain(bin, table, chain).await;
    }
}

async fn teardown_iptables_network_stack_without_fakeip_v6(cleanup_v6_stack: bool) {
    if cfg!(not(target_os = "linux")) {
        return;
    }
    if let (Some(ipt_bin), _) = select_iptables_pair(false) {
        teardown_family_iptables(&ipt_bin).await;
    }
    if cleanup_v6_stack && let (Some(ip6_bin), _) = select_iptables_pair(true) {
        teardown_family_iptables(&ip6_bin).await;
    }
    if let Some(ipset_bin) = find_bin_with_path_fallback(IPSET_BIN_CANDIDATES, "ipset") {
        for set_name in [
            IPSET_LOCAL_V4,
            IPSET_EXCL_SRC_V4,
            IPSET_EXCL_MAC,
            IPSET_LOCAL_V6,
            IPSET_EXCL_SRC_V6,
            IPSET_SEL_DST_V4,
            IPSET_SEL_DST_V6,
            IPSET_SEL_SRC_V4,
            IPSET_SEL_SRC_V6,
            IPSET_SEL_SRC_MAC,
        ] {
            let mut cmd = Command::new(&ipset_bin);
            cmd.args(["destroy", set_name])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let _ = run_status_with_timeout(&mut cmd, CMD_TIMEOUT).await;
        }
        let mut list_cmd = Command::new(&ipset_bin);
        list_cmd
            .args(["list", "-n"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        if let Ok(Ok(list_out)) = tokio::time::timeout(CMD_TIMEOUT, list_cmd.output()).await
            && list_out.status.success()
        {
            for line in String::from_utf8_lossy(&list_out.stdout).lines() {
                let name = line.trim();
                if name.starts_with("tachyon_sel_sd4_")
                    || name.starts_with("tachyon_sel_sd6_")
                    || name.starts_with("tachyon_sel_ss4_")
                    || name.starts_with("tachyon_sel_ss6_")
                {
                    let mut cmd = Command::new(&ipset_bin);
                    cmd.args(["destroy", name])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null());
                    let _ = run_status_with_timeout(&mut cmd, CMD_TIMEOUT).await;
                }
            }
        }
    }
    cleanup_policy_rules_v4().await;
    if cleanup_v6_stack {
        cleanup_policy_rules_v6_without_fakeip_routes().await;
    }
}

#[cfg(target_os = "linux")]
async fn teardown_iptables_network_stack_with_lock_at<F, FFut>(
    lock_path: &Path,
    attempts: u16,
    delay: Duration,
    teardown_body: F,
) -> anyhow::Result<()>
where
    F: FnOnce() -> FFut,
    FFut: std::future::Future<Output = anyhow::Result<()>>,
{
    let _net_stack_lock = acquire_iptables_apply_lock_at(lock_path, attempts, delay).await?;
    teardown_body().await
}

/// Remove all `TACHYON_*` jumps, chains, ipsets, and TProxy policy routing rules under the
/// exclusive `net_stack.lock`, returning an error if the lock cannot be acquired or if
/// recorded IPv6 FakeIP routes cannot be verified removed.
pub async fn teardown_iptables_network_stack_checked() -> anyhow::Result<()> {
    #[cfg(not(target_os = "linux"))]
    {
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        let lock_path = crate::store::runtime_state_dir().join("net_stack.lock");
        teardown_iptables_network_stack_with_lock_at(
            &lock_path,
            400,
            Duration::from_millis(25),
            || async {
                let has_ip6_bin = select_iptables_pair(true).0.is_some();
                teardown_iptables_network_stack_without_fakeip_v6(has_ip6_bin).await;
                let state_path = crate::net_stack::default_fakeip_v6_state_path();
                let state_has_entries = fakeip_v6_state_file_has_entries(&state_path);
                if !has_ip6_bin {
                    if state_has_entries {
                        anyhow::bail!(
                            "ip6tables binary is unavailable during teardown while previously applied IPv6 FakeIP routes remain recorded in {}; preserving IPv6 state and refusing to report clean teardown",
                            state_path.display()
                        );
                    }
                    return Ok(());
                }
                if state_has_entries {
                    cleanup_stale_fakeip_v6_routes_checked_at(&state_path, None, None).await?;
                } else {
                    cleanup_stale_fakeip_v6_routes_best_effort_at(&state_path, None).await;
                }
                Ok(())
            },
        )
        .await
    }
}

/// Activate fail-closed `TACHYON_KILLSWITCH` chain when direct fallback is vetoed.
pub async fn hold_iptables_kill_switch(store: &RouterStoreData) -> Option<String> {
    let Some(veto) = direct_fallback_veto(store) else {
        remove_iptables_kill_switch().await;
        return None;
    };
    if cfg!(target_os = "linux") {
        if store.settings.selected_policies() {
            if let Err(err) = keenetic::sync_guard(store, true).await {
                eprintln!("[tachyon] Keenetic kill switch failed: {err:#}");
            }
            // This return value is the policy veto, even if the kernel refused it.
            return Some(veto);
        }
        let caps = tokio::task::spawn_blocking(probe_entware_net_caps)
            .await
            .ok();
        let allow_established_direct = store.settings.emergency_direct_bypass
            && caps
                .as_ref()
                .is_some_and(|c| c.has_conntrack && c.has_connmark);
        let ifaces = kill_switch_source_interfaces(&store.settings);
        let rules = compile_iptables_kill_switch_with_mode(&ifaces, allow_established_direct);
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
        if mangle_s
            .lines()
            .any(|l| l.starts_with("-A TACHYON_DIVERT -j MARK --set-xmark 0x20000000/0x20000000"))
            && mangle_s
                .lines()
                .any(|l| l.starts_with("-A TACHYON_PREROUTING -i lo "))
        {
            if !keenetic::ordered(mangle_s, family == "IPv6" || family == "ipv6")
                || (require_divert
                    && !iptables_s_has_jump(mangle_s, "TACHYON_TPROXY", "TACHYON_DIVERT"))
            {
                missing.push(format!("{family} NDM classifier / scoped DIVERT order"));
            }
        } else if require_divert {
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
        if require_mangle_input_accept && !mangle_input_accept_is_clean_and_first(mangle_s) {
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
    let mut ipv6_active = crate::store::load_cached_wan6_runtime_state().wan6_available;
    if crate::platform::is_keenetic()
        && let Some(applied) = crate::keenetic_policy::applied_ipv6().await
    {
        ipv6_active = applied;
    }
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
    fn ipset_catch_all_exclusions_do_not_emit_unsupported_zero_prefixes() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.excluded_ips = vec!["192.0.2.1/0".into(), "fd00::10/128".into()];
        let v4 = compile_ipset_restore_script(&store, true);
        assert!(v4.contains("add tachyon_excl_src_v4_tmp 0.0.0.0/1 -exist"));
        assert!(v4.contains("add tachyon_excl_src_v4_tmp 128.0.0.0/1 -exist"));
        assert!(v4.contains("add tachyon_excl_src_v6_tmp fd00::10/128 -exist"));
        assert!(!v4.contains("/0 "));
        store.settings.excluded_ips.push("::/0".into());
        let dual = compile_ipset_restore_script(&store, true);
        assert!(dual.contains("add tachyon_excl_src_v6_tmp ::/1 -exist"));
        assert!(dual.contains("add tachyon_excl_src_v6_tmp 8000::/1 -exist"));
        assert!(!dual.contains("/0 "));
        assert!(!compile_ipset_restore_script(&store, false).contains("family inet6"));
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
        assert!(v4.contains("-A TACHYON_DIVERT -j MARK --set-mark 0x20000000"));
        assert!(v4.contains("-A TACHYON_DIVERT -j ACCEPT"));
        assert!(v4.contains("-m mark --mark 0x40000000/0x40000000 -j RETURN"));
        assert!(v4.contains("-m set --match-set tachyon_excl_src_v4 src -j RETURN"));
        assert!(v4.contains("-m set --match-set tachyon_excl_mac src -j RETURN"));
        assert!(v4.contains("-m owner --gid-owner 65533 -j RETURN"));
        assert!(v4.contains("-A TACHYON_OUTPUT -p tcp -j MARK --set-mark 0x10000000"));

        // FakeIP 198.18.0.0/15 and Tailscale CGNAT 100.64.0.0/10 MUST precede tachyon_local_v4 return
        let idx_fakeip = v4
            .find("-p tcp -d 198.18.0.0/15 -j TPROXY --on-port 1602 --on-ip 127.0.0.1 --tproxy-mark 0x20000000/0x20000000")
            .expect("FakeIP TPROXY rule");
        let idx_ts = v4
            .find("-p tcp -d 100.64.0.0/10 -j TPROXY --on-port 1602 --on-ip 127.0.0.1 --tproxy-mark 0x20000000/0x20000000")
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
        assert!(v6.contains("--on-ip ::1 --tproxy-mark 0x20000000/0x20000000"));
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
        // Issue #824: WAN->LAN port forwarding (DNAT) and inbound replies must bypass TUN.
        assert!(v4.contains("*mangle\n:TACHYON_TUN_MANGLE - [0:0]\n-F TACHYON_TUN_MANGLE\n"));
        assert!(v4.contains(
            "-A TACHYON_TUN_MANGLE -i br0 -m conntrack --ctdir REPLY -j MARK --set-xmark 0x00002022/0x0000ffff"
        ));
        assert!(v4.contains(
            "-A TACHYON_TUN_MANGLE -i br0 -m conntrack --ctstate DNAT -j MARK --set-xmark 0x00002022/0x0000ffff"
        ));
        let stripped = strip_ctdir_reply_rules(&v4);
        assert!(!stripped.contains("--ctdir REPLY"));
        assert!(stripped.contains("--ctstate DNAT"));

        let (_, v6_tun) = compile_iptables_tun_ruleset(&store, true, 1053);
        let v6_tun = v6_tun.expect("IPv6 TUN ruleset");
        assert!(v6_tun.contains(
            "-A TACHYON_TUN_MANGLE -i br0 -m conntrack --ctdir REPLY -j MARK --set-xmark 0x00002022/0x0000ffff"
        ));
        assert!(!v6_tun.contains("--ctstate DNAT"));

        let mut no_ct_caps = EntwareNetCaps::full_for_preview();
        no_ct_caps.has_conntrack = false;
        let (v4_no_ct, _) =
            compile_iptables_tun_ruleset_with_caps(&store, false, 1053, &no_ct_caps);
        assert!(!v4_no_ct.contains("TACHYON_TUN_MANGLE"));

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
        assert!(v4.contains("-d 104.16.248.249 -p udp --dport 443 -j DROP"));
        assert!(v4.contains("-d 104.16.249.249 -p udp --dport 853 -j DROP"));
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
      10      800 MARK       all  --  *      *       0.0.0.0/0            0.0.0.0/0            MARK xset 0x20000000/0x20000000
      10      800 ACCEPT     all  --  *      *       0.0.0.0/0            0.0.0.0/0

Chain TACHYON_PREROUTING (1 references)
    pkts      bytes target     prot opt in     out     source               destination
      42     3500 TACHYON_TPROXY  all  --  br0    *       0.0.0.0/0            0.0.0.0/0
       0        0 RETURN     all  --  *      *       0.0.0.0/0            0.0.0.0/0

Chain TACHYON_TPROXY (1 references)
    pkts      bytes target     prot opt in     out     source               destination
      35     2900 TPROXY     tcp  --  *      *       0.0.0.0/0            0.0.0.0/0            TPROXY redirect 127.0.0.1:1602 mark 0x20000000/0x20000000
       7      600 TPROXY     udp  --  *      *       0.0.0.0/0            0.0.0.0/0            TPROXY redirect 127.0.0.1:1602 mark 0x20000000/0x20000000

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
-A TACHYON_DIVERT -j MARK --set-xmark 0x20000000/0x20000000
-A TACHYON_DIVERT -j ACCEPT
-A TACHYON_PREROUTING -i br0 -j TACHYON_TPROXY
-A TACHYON_TPROXY -p tcp -j TPROXY --on-port 1602 --on-ip 127.0.0.1 --tproxy-mark 0x20000000/0x20000000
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
-A TACHYON_TPROXY -p tcp -j TPROXY --on-port 1602 --on-ip ::1 --tproxy-mark 0x20000000/0x20000000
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
-A INPUT -m mark --mark 0x20000000/0x20000000 -m addrtype ! --dst-type LOCAL -j ACCEPT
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
        assert!(mangle_input_accept_is_clean_and_first(first_ok));

        // Mixed state (#770): current 0x20000000 first, legacy 0x04000000 / 0x4000000 below
        // MUST fail both apply early-return check AND diagnostics evaluation.
        for legacy_mark in ["0x04000000/0x04000000", "0x4000000/0x4000000"] {
            let mixed_input = format!(
                "-P INPUT ACCEPT\n\
                 -N TACHYON_DIVERT\n\
                 -N TACHYON_OUTPUT\n\
                 -N TACHYON_PREROUTING\n\
                 -A PREROUTING -p tcp -m socket -j TACHYON_DIVERT\n\
                 -A PREROUTING -j TACHYON_PREROUTING\n\
                 -A INPUT -m mark --mark 0x20000000/0x20000000 -m addrtype ! --dst-type LOCAL -j ACCEPT\n\
                 -A INPUT -m mark --mark {legacy_mark} -m addrtype ! --dst-type LOCAL -j ACCEPT\n\
                 -A OUTPUT -j TACHYON_OUTPUT\n"
            );
            assert!(
                !mangle_input_accept_is_clean_and_first(&mixed_input),
                "mixed new+legacy mangle INPUT ({legacy_mark}) must trigger cleanup"
            );
            let (mixed_ok, mixed_missing) = evaluate_iptables_s_family_ext(
                "IPv4",
                "tproxy",
                &mixed_input,
                filter_ok,
                Some(nat_ok),
                true,
                true,
                true,
            );
            assert!(
                !mixed_ok && mixed_missing.iter().any(|m| m.contains("INPUT[1]")),
                "diagnostics must flag mixed new+legacy mangle INPUT ({legacy_mark}): {mixed_missing:?}"
            );
            let legacy_only = format!(
                "-P INPUT ACCEPT\n\
                 -A INPUT -m mark --mark {legacy_mark} -m addrtype ! --dst-type LOCAL -j ACCEPT\n"
            );
            assert!(!mangle_input_accept_is_first(&legacy_only));
            assert!(!mangle_input_accept_is_clean_and_first(&legacy_only));
        }

        // Self-sync of installed Keenetic NDM netfilter hook (#770):
        // - no-op if absent
        // - never overwrites a user custom script mentioning "tachyon"
        // - never overwrites a locally modified copy of the shipped hook (even with all markers)
        // - upgrades unmodified shipped hook (matching prev share template) while preserving --root
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let tmp_base = std::env::temp_dir().join(format!("tachyon_ndm_hook_sync_{uniq}"));
        let custom_root = tmp_base.join("mnt/entware");
        let tmp_ndm = custom_root.join("etc/ndm");
        let tmp_share = custom_root.join("share/tachyon");
        assert!(!sync_installed_ndm_netfilter_hook_for(
            &tmp_ndm,
            &tmp_share,
            &custom_root
        ));
        let hook_path = tmp_ndm.join("netfilter.d").join("100-tachyon.sh");
        let prev_share_path = tmp_share.join("hooks/ndm/netfilter.d/100-tachyon.sh");
        std::fs::create_dir_all(hook_path.parent().unwrap()).unwrap();
        std::fs::create_dir_all(prev_share_path.parent().unwrap()).unwrap();

        let prev_shipped_template = "#!/bin/sh\n\
             # Keenetic NDM netfilter.d hook: re-applies Tachyon iptables/ipset/policy rules\n\
             TACHYON_ROOT=\"${TACHYON_ROOT:-/opt}\"\n\
             FINGERPRINT_FILE=\"/tmp/tachyon-rs/ndm-netfilter.fingerprint\"\n\
             _rules_fingerprint() { :; }\n\
             _partial_flush_detected() { ip -4 rule show | grep -qE '0x0?4000000.*lookup (100|tachyon)'; }\n";
        std::fs::write(&prev_share_path, prev_shipped_template).unwrap();

        // 1. Completely custom user script -> preserved untouched.
        let custom_user_script = "#!/bin/sh\n# my custom tachyon wrapper\necho keep-me\n";
        std::fs::write(&hook_path, custom_user_script).unwrap();
        assert!(!sync_installed_ndm_netfilter_hook_for(
            &tmp_ndm,
            &tmp_share,
            &custom_root
        ));
        assert_eq!(
            std::fs::read_to_string(&hook_path).unwrap(),
            custom_user_script
        );

        // 2. Locally modified copy of the shipped hook (retains all markers + extra user line) -> preserved untouched.
        let locally_modified_shipped = format!(
            "{}# user local customization\n",
            render_ndm_hook_for_root(prev_shipped_template, &custom_root)
        );
        std::fs::write(&hook_path, &locally_modified_shipped).unwrap();
        assert!(!sync_installed_ndm_netfilter_hook_for(
            &tmp_ndm,
            &tmp_share,
            &custom_root
        ));
        assert_eq!(
            std::fs::read_to_string(&hook_path).unwrap(),
            locally_modified_shipped
        );

        // 2b. Partial path revert (user changed one `<custom_root>/sbin` back to `/opt/sbin`):
        //     must be rejected even when `prev_share_template` is absent (bijection round-trip check).
        let embedded_hash = sha256_hex(EMBEDDED_NDM_NETFILTER_HOOK.as_bytes());
        let embedded_rendered = render_ndm_hook_for_root(EMBEDDED_NDM_NETFILTER_HOOK, &custom_root);
        assert!(
            EMBEDDED_NDM_NETFILTER_HOOK.contains("rt_tables")
                && EMBEDDED_NDM_NETFILTER_HOOK.contains("tbl100"),
            "embedded NDM netfilter hook must resolve rt_tables aliases for table 100"
        );
        assert!(is_unmodified_shipped_ndm_hook_with_hashes(
            &embedded_rendered,
            &custom_root,
            None,
            &[embedded_hash.as_str()],
        ));
        let custom_sbin = format!("{}/sbin", custom_root.display());
        let partial_path_revert = embedded_rendered.replacen(&custom_sbin, "/opt/sbin", 1);
        assert_ne!(partial_path_revert, embedded_rendered);
        assert!(
            !is_unmodified_shipped_ndm_hook_with_hashes(
                &partial_path_revert,
                &custom_root,
                None,
                &[embedded_hash.as_str()],
            ),
            "partial revert of a single path from custom_root back to /opt must be detected as user edit"
        );

        // 3. Unmodified shipped hook rendered for custom --root -> upgraded cleanly, preserving --root.
        let shipped_v202_custom_root =
            render_ndm_hook_for_root(prev_shipped_template, &custom_root);
        std::fs::write(&hook_path, &shipped_v202_custom_root).unwrap();
        assert!(sync_installed_ndm_netfilter_hook_for(
            &tmp_ndm,
            &tmp_share,
            &custom_root
        ));
        let updated_hook = std::fs::read_to_string(&hook_path).unwrap();
        assert!(updated_hook.contains("20000000"));
        assert!(
            updated_hook.contains(&format!(
                "TACHYON_ROOT=\"${{TACHYON_ROOT:-{}}}\"",
                custom_root.display()
            )),
            "custom --root must be preserved in synced hook"
        );
        assert!(!sync_installed_ndm_netfilter_hook_for(
            &tmp_ndm,
            &tmp_share,
            &custom_root
        ));
        let _ = std::fs::remove_dir_all(&tmp_base);

        let buried_mangle = "\
-P INPUT ACCEPT
-N TACHYON_DIVERT
-N TACHYON_OUTPUT
-N TACHYON_PREROUTING
-A PREROUTING -p tcp -m socket -j TACHYON_DIVERT
-A PREROUTING -j TACHYON_PREROUTING
-A INPUT -j _NDM_HTTPS_GUARD
-A INPUT -m mark --mark 0x20000000/0x20000000 -m addrtype ! --dst-type LOCAL -j ACCEPT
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

    #[cfg(unix)]
    #[tokio::test]
    async fn test_apply_ipv6_section_errors_without_teardown_when_ip6tables_restore_missing_or_fails()
     {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tachyon_ipv6_guard_test_{uniq}"));
        std::fs::create_dir_all(&dir).unwrap();
        let ip4_log = dir.join("iptables.log");
        let ip6_log = dir.join("ip6tables.log");
        let committed_v4_log = dir.join("ip4-committed-tables.log");
        let committed_v6_log = dir.join("ip6-committed-tables.log");
        let fake_ip4 = dir.join("fake-iptables");
        let fake_ip4_fail_mangle_input = dir.join("fake-iptables-fail-mangle-input");
        let fake_ip4_restore_ok = dir.join("fake-iptables-restore-ok");
        let fake_ip4_restore_fail_filter = dir.join("fake-iptables-restore-fail-filter");
        let fake_ipset = dir.join("fake-ipset");
        let fake_ip6 = dir.join("fake-ip6tables");
        let fake_ip6_fail_mangle_input = dir.join("fake-ip6tables-fail-mangle-input");
        let fake_ip6_fail_prerouting = dir.join("fake-ip6tables-fail-prerouting");
        let fake_restore_fail_filter = dir.join("fake-ip6tables-restore-fail-filter");
        let fake_restore_ok = dir.join("fake-ip6tables-restore-ok");

        std::fs::write(
            &fake_ip4,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"{}\"\nexit 0\n",
                ip4_log.display()
            ),
        )
        .unwrap();
        std::fs::write(
            &fake_ip4_fail_mangle_input,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"{}\"\ncase \"$*\" in *\"-t mangle -I INPUT 1\"*) exit 1;; esac\nexit 0\n",
                ip4_log.display()
            ),
        )
        .unwrap();
        std::fs::write(
            &fake_ip4_restore_ok,
            format!(
                "#!/bin/sh\ncur=\"\"\nwhile IFS= read -r line; do\n  case \"$line\" in\n    \\**) cur=\"$line\" ;;\n    COMMIT) printf '%s\\n' \"$cur\" >> \"{}\"; cur=\"\" ;;\n  esac\ndone\nexit 0\n",
                committed_v4_log.display()
            ),
        )
        .unwrap();
        std::fs::write(
            &fake_ip4_restore_fail_filter,
            format!(
                "#!/bin/sh\ncur=\"\"\nwhile IFS= read -r line; do\n  case \"$line\" in\n    \\**) cur=\"$line\" ;;\n    COMMIT)\n      if [ \"$cur\" = \"*filter\" ]; then exit 1; fi\n      printf '%s\\n' \"$cur\" >> \"{}\"\n      cur=\"\"\n      ;;\n  esac\ndone\nexit 0\n",
                committed_v4_log.display()
            ),
        )
        .unwrap();
        std::fs::write(&fake_ipset, "#!/bin/sh\ncat >/dev/null\nexit 0\n").unwrap();
        std::fs::write(
            &fake_ip6,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"{}\"\nexit 0\n",
                ip6_log.display()
            ),
        )
        .unwrap();
        std::fs::write(
            &fake_ip6_fail_mangle_input,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"{}\"\ncase \"$*\" in *\"-t mangle -I INPUT 1\"*) exit 1;; esac\nexit 0\n",
                ip6_log.display()
            ),
        )
        .unwrap();
        std::fs::write(
            &fake_ip6_fail_prerouting,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"{}\"\ncase \"$*\" in *\"-t mangle\"*\"PREROUTING\"*\"TACHYON_PREROUTING\"*) exit 1;; esac\nexit 0\n",
                ip6_log.display()
            ),
        )
        .unwrap();
        std::fs::write(
            &fake_restore_fail_filter,
            format!(
                "#!/bin/sh\ncur=\"\"\nwhile IFS= read -r line; do\n  case \"$line\" in\n    \\**) cur=\"$line\" ;;\n    COMMIT)\n      if [ \"$cur\" = \"*filter\" ]; then exit 1; fi\n      printf '%s\\n' \"$cur\" >> \"{}\"\n      cur=\"\"\n      ;;\n  esac\ndone\nexit 0\n",
                committed_v6_log.display()
            ),
        )
        .unwrap();
        std::fs::write(
            &fake_restore_ok,
            format!(
                "#!/bin/sh\ncur=\"\"\nwhile IFS= read -r line; do\n  case \"$line\" in\n    \\**) cur=\"$line\" ;;\n    COMMIT) printf '%s\\n' \"$cur\" >> \"{}\"; cur=\"\" ;;\n  esac\ndone\nexit 0\n",
                committed_v6_log.display()
            ),
        )
        .unwrap();
        for p in [
            &fake_ip4,
            &fake_ip4_fail_mangle_input,
            &fake_ip4_restore_ok,
            &fake_ip4_restore_fail_filter,
            &fake_ipset,
            &fake_ip6,
            &fake_ip6_fail_mangle_input,
            &fake_ip6_fail_prerouting,
            &fake_restore_fail_filter,
            &fake_restore_ok,
        ] {
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        let opt_root = dir.join("opt");
        let dummy_paths = crate::platform::PlatformPaths {
            root: opt_root.clone(),
            bin_dir: opt_root.join("bin"),
            data_dir: opt_root.join("etc/tachyon"),
            core_config_dir: opt_root.join("etc/tachyon-core"),
            www_dir: opt_root.join("share/tachyon/www"),
            share_dir: opt_root.join("share/tachyon"),
            init_script: opt_root.join("etc/init.d/S99tachyon"),
            runtime_tmpfs_dir: dir.join("run"),
            rulesets_dir: opt_root.join("etc/tachyon/rulesets"),
            ndm_dir: opt_root.join("etc/ndm"),
            jffs_scripts_dir: dir.join("jffs/scripts"),
        };
        let mut store = RouterStoreData::factory_defaults();
        store.settings.ipv6_mode = "on".into();
        store.settings.proxy_mode = "tproxy".into();

        let mut caps = parse_entware_net_caps_from_signals(
            Some(fake_ip4.to_string_lossy().into_owned()),
            Some(fake_ip6.to_string_lossy().into_owned()),
            true,
            true,
            "TPROXY\nREJECT\nREDIRECT\nMASQUERADE\n",
            "socket\naddrtype\nconntrack\n",
            true,
        );
        caps.iptables_restore_bin = Some(fake_ip4_restore_ok.to_string_lossy().into_owned());
        caps.ip6tables_restore_bin = None;

        // 1. Missing ip6tables-restore with active IPv6:
        //    must fail at preflight BEFORE sysctl, ipset, IPv4, IPv6, or any RPDB mutation.
        let sysctl_calls = Arc::new(AtomicUsize::new(0));
        let v4_prep = Arc::new(AtomicUsize::new(0));
        let v6_clean = Arc::new(AtomicUsize::new(0));
        let sc = sysctl_calls.clone();
        let c4 = v4_prep.clone();
        let c6 = v6_clean.clone();
        let err_missing_restore = apply_iptables_network_stack_core(
            &store,
            &caps,
            true,
            &dummy_paths,
            || Some(fake_ipset.to_string_lossy().into_owned()),
            move || async move {
                sc.fetch_add(1, Ordering::SeqCst);
            },
            || async { Ok(()) },
            move || async move {
                c4.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            move |_, _| async move {
                c6.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .await;
        assert!(err_missing_restore.is_err());
        assert_eq!(sysctl_calls.load(Ordering::SeqCst), 0);
        assert_eq!(v4_prep.load(Ordering::SeqCst), 0);
        assert_eq!(v6_clean.load(Ordering::SeqCst), 0);

        // 2. Missing ip6tables binary:
        //    (a) ipv6_mode="on" -> preflight returns Err, 0 IPv6 RPDB cleanup calls.
        //    (b) ipv6_mode="auto" + wan6=true -> returns Ok(()), 0 IPv6 RPDB cleanup calls
        //        (never deletes IPv6 RPDB routes underneath existing kernel IPv6 chains).
        let mut caps_no_ip6 = caps.clone();
        caps_no_ip6.has_ip6tables = false;
        caps_no_ip6.ip6tables_bin = None;
        caps_no_ip6.ip6tables_restore_bin = None;
        let v6_clean_no_bin = Arc::new(AtomicUsize::new(0));
        let c6nb = v6_clean_no_bin.clone();
        let err_no_ip6_on = apply_iptables_network_stack_core(
            &store,
            &caps_no_ip6,
            true,
            &dummy_paths,
            || Some(fake_ipset.to_string_lossy().into_owned()),
            || async {},
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            move |_, _| async move {
                c6nb.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .await;
        assert!(
            err_no_ip6_on.is_err(),
            "ipv6_mode=on without ip6tables must fail"
        );
        assert_eq!(v6_clean_no_bin.load(Ordering::SeqCst), 0);

        let mut auto_store = store.clone();
        auto_store.settings.ipv6_mode = "auto".into();
        let c6nb2 = v6_clean_no_bin.clone();
        let ok_no_ip6_auto = apply_iptables_network_stack_core(
            &auto_store,
            &caps_no_ip6,
            true,
            &dummy_paths,
            || Some(fake_ipset.to_string_lossy().into_owned()),
            || async {},
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            move |_, _| async move {
                c6nb2.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .await;
        assert!(ok_no_ip6_auto.is_ok());
        assert_eq!(
            v6_clean_no_bin.load(Ordering::SeqCst),
            0,
            "missing ip6tables binary must never clear IPv6 RPDB"
        );

        // 3. IPv4 hot-upgrade from v2.0.2 with failing *filter:
        //    *filter runs BEFORE *mangle, so *mangle is NEVER committed (stays 0x04000000)
        //    and legacy 0x04000000 IPv4 RPDB is NEVER deleted.
        let _ = std::fs::remove_file(&committed_v4_log);
        caps.iptables_restore_bin =
            Some(fake_ip4_restore_fail_filter.to_string_lossy().into_owned());
        caps.ip6tables_restore_bin = Some(fake_restore_ok.to_string_lossy().into_owned());
        let v4_leg = Arc::new(AtomicUsize::new(0));
        let c4l = v4_leg.clone();
        let err_v4_filter = apply_iptables_network_stack_core(
            &store,
            &caps,
            true,
            &dummy_paths,
            || Some(fake_ipset.to_string_lossy().into_owned()),
            || async {},
            || async { Ok(()) },
            || async { Ok(()) },
            move || async move {
                c4l.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
            || async { Ok(()) },
            || async { Ok(()) },
            |_, _| async { Ok(()) },
        )
        .await;
        assert!(err_v4_filter.is_err());
        let v4_comm = std::fs::read_to_string(&committed_v4_log).unwrap_or_default();
        assert!(
            !v4_comm.contains("*mangle"),
            "IPv4 *mangle must never commit before *filter succeeds: {v4_comm:?}"
        );
        assert_eq!(v4_leg.load(Ordering::SeqCst), 0);

        // 4. IPv4 mangle/INPUT insertion failure (has_addrtype=true):
        //    must return Err BEFORE IPv4 *mangle COMMIT and preserve legacy 0x04000000 rules.
        let _ = std::fs::remove_file(&committed_v4_log);
        caps.iptables_bin = Some(fake_ip4_fail_mangle_input.to_string_lossy().into_owned());
        caps.iptables_restore_bin = Some(fake_ip4_restore_ok.to_string_lossy().into_owned());
        let err_v4_input = apply_iptables_network_stack_core(
            &store,
            &caps,
            true,
            &dummy_paths,
            || Some(fake_ipset.to_string_lossy().into_owned()),
            || async {},
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            |_, _| async { Ok(()) },
        )
        .await;
        assert!(
            err_v4_input.is_err(),
            "IPv4 mangle/INPUT insert failure must return Err"
        );
        let v4_comm_in = std::fs::read_to_string(&committed_v4_log).unwrap_or_default();
        assert!(
            !v4_comm_in.contains("*mangle"),
            "IPv4 *mangle must not commit after mangle/INPUT insert failure: {v4_comm_in:?}"
        );

        // 5. Stateful v2.0.2 IPv6 hot-upgrade failure tests:
        //    Start with active v2.0.2 state: active_v6_mark = 0x04000000, legacy RPDB present.
        caps.iptables_bin = Some(fake_ip4.to_string_lossy().into_owned());

        // 5a. IPv6 mangle/INPUT insertion fails -> fails BEFORE *mangle COMMIT;
        //     active mark stays 0x04000000 and legacy 0x04000000 RPDB stays intact.
        let _ = std::fs::remove_file(&committed_v6_log);
        caps.ip6tables_bin = Some(fake_ip6_fail_mangle_input.to_string_lossy().into_owned());
        caps.ip6tables_restore_bin = Some(fake_restore_ok.to_string_lossy().into_owned());
        let v6_leg_deleted = Arc::new(AtomicUsize::new(0));
        let c6l = v6_leg_deleted.clone();
        let err_v6_input = apply_iptables_network_stack_core(
            &store,
            &caps,
            true,
            &dummy_paths,
            || Some(fake_ipset.to_string_lossy().into_owned()),
            || async {},
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            move || async move {
                c6l.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
            |_, _| async { Ok(()) },
        )
        .await;
        assert!(err_v6_input.is_err());
        let v6_comm_in = std::fs::read_to_string(&committed_v6_log).unwrap_or_default();
        assert!(
            !v6_comm_in.contains("*mangle"),
            "IPv6 *mangle must not commit when mangle/INPUT insert fails: {v6_comm_in:?}"
        );
        assert_eq!(v6_leg_deleted.load(Ordering::SeqCst), 0);

        // 5b. Phase-1 purely additive IPv6 RPDB on v2.0.2 state (`98: 0x04000000`, `99: 0x10000000`):
        //     must NEVER delete pref 99 (`0x10000000`) or pref 98 (`0x04000000`) when pref 98 (`0x20000000`) fails,
        //     and must not commit *mangle.
        let _ = std::fs::remove_file(&committed_v6_log);
        caps.ip6tables_bin = Some(fake_ip6.to_string_lossy().into_owned());
        let v6_ip_cmds = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let v6_cmds_rec = v6_ip_cmds.clone();
        let v202_rules = "\
0:\tfrom all lookup local
97:\tfrom all iif lo fwmark 0x4000000/0x4000000 lookup main
98:\tfrom all fwmark 0x4000000/0x4000000 lookup 100
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
32766:\tfrom all lookup main
";
        let store_for_5b = store.clone();
        let state_5b = dummy_paths
            .runtime_tmpfs_dir
            .join(FAKEIP_V6_ROUTES_STATE_FILE);
        let state_5b_move = state_5b.clone();
        let err_v6_rpdb_prep = apply_iptables_network_stack_core(
            &store,
            &caps,
            true,
            &dummy_paths,
            || Some(fake_ipset.to_string_lossy().into_owned()),
            || async {},
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            move || {
                let cmds = v6_cmds_rec.clone();
                let st = store_for_5b.clone();
                let sp = state_5b_move.clone();
                async move {
                    prepare_tproxy_policy_routes_v6_with_runner_at(
                        &st,
                        &sp,
                        || async { Some(v202_rules.to_string()) },
                        |args| {
                            let joined = args.join(" ");
                            cmds.lock().unwrap().push(joined);
                            let fail = args.contains(&TPROXY_FWMARK_MASKED)
                                && args.contains(&TPROXY_ROUTE_TABLE);
                            async move {
                                if fail {
                                    anyhow::bail!("simulated ip -6 rule add failure");
                                }
                                Ok(())
                            }
                        },
                    )
                    .await
                }
            },
            || async { Ok(()) },
            |_, _| async { Ok(()) },
        )
        .await;
        assert!(err_v6_rpdb_prep.is_err());
        let recorded_v6_cmds = v6_ip_cmds.lock().unwrap().clone();
        assert!(
            !recorded_v6_cmds.iter().any(|c| c.contains(" del ")),
            "Phase-1 RPDB must never delete working v2.0.2 rules (pref 99 / 0x04000000): {recorded_v6_cmds:?}"
        );
        assert!(
            !recorded_v6_cmds.iter().any(|c| c.contains("0x10000000")),
            "existing pref 99 (0x10000000) must be preserved without re-adding or deleting: {recorded_v6_cmds:?}"
        );
        let v6_comm_rpdb = std::fs::read_to_string(&committed_v6_log).unwrap_or_default();
        assert!(
            !v6_comm_rpdb.contains("*mangle"),
            "IPv6 *mangle must not commit when Phase-1 IPv6 RPDB prep fails: {v6_comm_rpdb:?}"
        );

        // 5b-read-fail: Phase-1 RPDB MUST fail with 0 ip mutations when `ip rule show` fails.
        let v4_read_fail_cmds = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let v4_rf = v4_read_fail_cmds.clone();
        let err_v4_read = prepare_tproxy_policy_routes_v4_with_runner(
            || async { None },
            |args| {
                v4_rf.lock().unwrap().push(args.join(" "));
                async { Ok(()) }
            },
        )
        .await;
        assert!(err_v4_read.is_err());
        assert!(
            v4_read_fail_cmds.lock().unwrap().is_empty(),
            "Phase-1 IPv4 RPDB must perform 0 ip commands when `ip rule show` fails"
        );
        let v6_read_fail_cmds = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let v6_rf = v6_read_fail_cmds.clone();
        let err_v6_read = prepare_tproxy_policy_routes_v6_with_runner_at(
            &store,
            &state_5b,
            || async { None },
            |args| {
                v6_rf.lock().unwrap().push(args.join(" "));
                async { Ok(()) }
            },
        )
        .await;
        assert!(err_v6_read.is_err());
        assert!(
            v6_read_fail_cmds.lock().unwrap().is_empty(),
            "Phase-1 IPv6 RPDB must perform 0 ip commands when `ip -6 rule show` fails"
        );

        // 5b-reconcile: steady-state reconcile on already-migrated IPv4 RPDB adds 0 rules and deletes 0 rules.
        let r8_steady_rules = "\
0:\tfrom all lookup local
97:\tfrom all iif lo fwmark 0x20000000/0x20000000 lookup main
98:\tfrom all fwmark 0x20000000/0x20000000 lookup 100
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
32766:\tfrom all lookup main
";
        let v4_steady_cmds = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let v4_sc = v4_steady_cmds.clone();
        prepare_tproxy_policy_routes_v4_with_runner(
            || async { Some(r8_steady_rules.to_string()) },
            |args| {
                v4_sc.lock().unwrap().push(args.join(" "));
                async { Ok(()) }
            },
        )
        .await
        .unwrap();
        let v4_sc_lines = v4_steady_cmds.lock().unwrap().clone();
        assert!(
            !v4_sc_lines.iter().any(|c| c.starts_with("rule ")),
            "steady-state Phase-1 IPv4 reconcile must not add or delete existing pref 97/98/99 rules: {v4_sc_lines:?}"
        );

        // 5c. Phase-2 *mangle COMMIT succeeds, then Phase-3 mangle/PREROUTING jump fails:
        //     Phase-1 ALREADY installed 0x20000000 RPDB (v6_prep == 1) and did NOT delete
        //     legacy RPDB yet (v6_leg_deleted == 0), so active mark 0x20000000 has a live route!
        let _ = std::fs::remove_file(&committed_v6_log);
        caps.ip6tables_bin = Some(fake_ip6_fail_prerouting.to_string_lossy().into_owned());
        let v6_prep_done = Arc::new(AtomicUsize::new(0));
        let v6_leg_5c = Arc::new(AtomicUsize::new(0));
        let p5c = v6_prep_done.clone();
        let l5c = v6_leg_5c.clone();
        let err_v6_jump = apply_iptables_network_stack_core(
            &store,
            &caps,
            true,
            &dummy_paths,
            || Some(fake_ipset.to_string_lossy().into_owned()),
            || async {},
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            move || async move {
                p5c.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
            move || async move {
                l5c.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
            |_, _| async { Ok(()) },
        )
        .await;
        assert!(err_v6_jump.is_err());
        assert_eq!(
            v6_prep_done.load(Ordering::SeqCst),
            1,
            "new 0x20000000 IPv6 RPDB must already be installed before *mangle COMMIT"
        );
        assert_eq!(v6_leg_5c.load(Ordering::SeqCst), 0);

        // 5d. ensure_tproxy_mangle_input_accept_additive insert-first invariant:
        //     (i) If a buried working copy exists and `-I INPUT 1` FAILS, 0 `-D INPUT` calls happen!
        let mangle_buried_fail_log = dir.join("mangle-buried-fail.log");
        let fake_ipt_buried_fail = dir.join("fake-ipt-buried-fail");
        std::fs::write(
            &fake_ipt_buried_fail,
            format!(
                "#!/bin/sh\n\
                 printf '%s\\n' \"$*\" >> \"{}\"\n\
                 case \"$*\" in\n\
                   *\"-t mangle -S INPUT\"*)\n\
                     printf -- '-P INPUT ACCEPT\\n-A INPUT -j _NDM_HTTPS_GUARD\\n-A INPUT -m mark --mark 0x20000000/0x20000000 -m addrtype ! --dst-type LOCAL -j ACCEPT\\n'\n\
                     exit 0 ;;\n\
                   *\"-t mangle -I INPUT 1\"*) exit 1 ;;\n\
                 esac\n\
                 exit 0\n",
                mangle_buried_fail_log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(
            &fake_ipt_buried_fail,
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        assert!(
            !ensure_tproxy_mangle_input_accept_additive(fake_ipt_buried_fail.to_str().unwrap())
                .await
        );
        let bf_log = std::fs::read_to_string(&mangle_buried_fail_log).unwrap();
        assert!(
            !bf_log.contains("-D INPUT"),
            "failed -I INPUT 1 must never delete existing working mangle/INPUT ACCEPT copy: {bf_log}"
        );

        //     (ii) If `-I INPUT 1` succeeds with a buried copy (or a scoped `-i br0` rule at INPUT[1]),
        //          no numeric `-D INPUT <idx>` deletion occurs (eliminating TOCTOU race with firmware
        //          rules and preserving any existing global copy).
        let scoped_first_mangle = "\
-P INPUT ACCEPT
-A INPUT -i br0 -m mark --mark 0x20000000/0x20000000 -m addrtype ! --dst-type LOCAL -j ACCEPT
-A INPUT -m mark --mark 0x20000000/0x20000000 -m addrtype ! --dst-type LOCAL -j ACCEPT
";
        assert!(
            !mangle_input_accept_is_first(scoped_first_mangle),
            "interface-scoped -i br0 rule at INPUT[1] must NOT satisfy global mangle/INPUT check"
        );
        assert!(
            !mangle_input_accept_is_clean_and_first(scoped_first_mangle),
            "diagnostics must reject interface-scoped -i br0 rule at INPUT[1]"
        );

        let mangle_buried_ok_log = dir.join("mangle-buried-ok.log");
        let fake_ipt_buried_ok = dir.join("fake-ipt-buried-ok");
        std::fs::write(
            &fake_ipt_buried_ok,
            format!(
                "#!/bin/sh\n\
                 printf '%s\\n' \"$*\" >> \"{}\"\n\
                 case \"$*\" in\n\
                   *\"-t mangle -S INPUT\"*)\n\
                     printf -- '-P INPUT ACCEPT\\n-A INPUT -i br0 -m mark --mark 0x20000000/0x20000000 -m addrtype ! --dst-type LOCAL -j ACCEPT\\n-A INPUT -m mark --mark 0x20000000/0x20000000 -m addrtype ! --dst-type LOCAL -j ACCEPT\\n'\n\
                     exit 0 ;;\n\
                 esac\n\
                 exit 0\n",
                mangle_buried_ok_log.display(),
            ),
        )
        .unwrap();
        std::fs::set_permissions(&fake_ipt_buried_ok, std::fs::Permissions::from_mode(0o755))
            .unwrap();
        assert!(
            ensure_tproxy_mangle_input_accept_additive(fake_ipt_buried_ok.to_str().unwrap()).await
        );
        let bo_log = std::fs::read_to_string(&mangle_buried_ok_log).unwrap();
        assert!(
            bo_log.contains("-t mangle -I INPUT 1"),
            "must insert global ACCEPT at position 1 when INPUT[1] is scoped (-i br0): {bo_log}"
        );
        assert!(
            !bo_log.contains("-D INPUT"),
            "Phase-1 additive mangle/INPUT must never issue -D INPUT <index>: {bo_log}"
        );

        // 5e. Phase-3 verified legacy cleanup:
        //     - RPDB post-check fails when legacy 0x04000000 remains (including standalone pref 97) and succeeds when gone.
        //     - mangle/INPUT post-check fails when legacy 0x04000000 remains (both has_addrtype=true and false).
        let legacy_pref97_only = "\
0:\tfrom all lookup local
97:\tfrom all iif lo fwmark 0x4000000/0x4000000 lookup main
97:\tfrom all iif lo fwmark 0x20000000/0x20000000 lookup main
98:\tfrom all fwmark 0x20000000/0x20000000 lookup 100
99:\tfrom all fwmark 0x10000000/0x10000000 lookup 100
32766:\tfrom all lookup main
";
        assert!(
            crate::net_stack::verify_no_legacy_tproxy_rpdb_conflict_with(false, || async {
                Some(v202_rules.to_string())
            })
            .await
            .is_err(),
            "Phase-3 RPDB check must return Err if legacy 0x04000000 rule remains"
        );
        assert!(
            crate::net_stack::verify_no_legacy_tproxy_rpdb_conflict_with(false, || async {
                Some(legacy_pref97_only.to_string())
            })
            .await
            .is_err(),
            "Phase-3 RPDB check must return Err if standalone legacy pref 97 remains"
        );
        assert!(
            crate::net_stack::verify_no_legacy_tproxy_rpdb_conflict_with(false, || async {
                Some(r8_steady_rules.to_string())
            })
            .await
            .is_ok()
        );
        let fake_ipt_stuck_legacy = dir.join("fake-ipt-stuck-legacy");
        std::fs::write(
            &fake_ipt_stuck_legacy,
            "#!/bin/sh\n\
             case \"$*\" in\n\
               *\"-t mangle -D INPUT\"*) exit 1 ;;\n\
               *\"-t mangle -S INPUT\"*)\n\
                 printf -- '-P INPUT ACCEPT\\n-A INPUT -m mark --mark 0x20000000/0x20000000 -m addrtype ! --dst-type LOCAL -j ACCEPT\\n-A INPUT -m mark --mark 0x4000000/0x4000000 -m addrtype ! --dst-type LOCAL -j ACCEPT\\n'\n\
                 exit 0 ;;\n\
             esac\n\
             exit 0\n",
        )
        .unwrap();
        std::fs::set_permissions(
            &fake_ipt_stuck_legacy,
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        assert!(
            remove_legacy_tproxy_mangle_input_accept_checked(
                fake_ipt_stuck_legacy.to_str().unwrap()
            )
            .await
            .is_err(),
            "Phase-3 mangle/INPUT cleanup must return Err if legacy 0x04000000 rule remains"
        );
        assert!(
            remove_tproxy_mangle_input_accept_checked(fake_ipt_stuck_legacy.to_str().unwrap())
                .await
                .is_err(),
            "Phase-3 !has_addrtype mangle/INPUT cleanup must return Err if legacy/current rule remains"
        );
        assert!(
            remove_legacy_tproxy_mangle_input_accept_checked(fake_ip4.to_str().unwrap())
                .await
                .is_ok()
        );
        assert!(
            remove_tproxy_mangle_input_accept_checked(fake_ip4.to_str().unwrap())
                .await
                .is_ok()
        );

        // 6. TProxy -> TUN with failing IPv6 *filter:
        //    IPv4 TUN guard runs ONLY for IPv4; IPv6 cleanup/TUN guard does NOT run.
        let _ = std::fs::remove_file(&ip6_log);
        let mut tun_store = RouterStoreData::factory_defaults();
        tun_store.settings.ipv6_mode = "on".into();
        tun_store.settings.proxy_mode = "tun".into();
        tun_store.settings.tun_kill_switch = true;
        caps.ip6tables_bin = Some(fake_ip6.to_string_lossy().into_owned());
        caps.ip6tables_restore_bin = Some(fake_restore_fail_filter.to_string_lossy().into_owned());
        let v4_tun_calls = Arc::new(AtomicUsize::new(0));
        let v6_tun_calls = Arc::new(AtomicUsize::new(0));
        let c4t = v4_tun_calls.clone();
        let c6t = v6_tun_calls.clone();
        let err_tun_fail = apply_iptables_network_stack_core(
            &tun_store,
            &caps,
            true,
            &dummy_paths,
            || Some(fake_ipset.to_string_lossy().into_owned()),
            || async {},
            move || async move {
                c4t.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            move |_, _| async move {
                c6t.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .await;
        assert!(err_tun_fail.is_err());
        assert_eq!(v4_tun_calls.load(Ordering::SeqCst), 1);
        assert_eq!(v6_tun_calls.load(Ordering::SeqCst), 0);
        assert!(!ip6_log.exists());

        // 7. forward_guard with succeeding ip6tables-restore:
        //    ensures filter/FORWARD FIRST, tears down ONLY mangle/nat (never filter),
        //    and runs IPv6 RPDB cleanup AFTER ip6tables transition succeeds.
        let _ = std::fs::remove_file(&ip6_log);
        caps.ip6tables_bin = Some(fake_ip6.to_string_lossy().into_owned());
        caps.ip6tables_restore_bin = Some(fake_restore_ok.to_string_lossy().into_owned());
        let mut off_store = RouterStoreData::factory_defaults();
        off_store.settings.ipv6_mode = "off".into();
        off_store.settings.proxy_mode = "tproxy".into();
        let guard_rpdb_calls = Arc::new(AtomicUsize::new(0));
        let cg = guard_rpdb_calls.clone();
        let ip6_log_for_hook = ip6_log.clone();
        let ok_guard = apply_iptables_network_stack_core(
            &off_store,
            &caps,
            false,
            &dummy_paths,
            || Some(fake_ipset.to_string_lossy().into_owned()),
            || async {},
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            move |_, verify_v6_routes| async move {
                assert!(
                    verify_v6_routes,
                    "forward_guard transition must verify IPv6 route cleanup"
                );
                assert!(
                    ip6_log_for_hook.exists(),
                    "IPv6 RPDB cleanup must run only AFTER ip6tables guard transition"
                );
                cg.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .await;
        assert!(ok_guard.is_ok(), "forward_guard transition should succeed");

        // 8. Active IPv6 -> inactive IPv6 (`auto` with wan6=false):
        //    both `ip -6 route show dev lo` read failure AND stuck stale FakeIP route MUST propagate
        //    Err from `apply_iptables_network_stack_core`, keep state file intact, and succeed on retry.
        let inactive_state_file = dir.join("inactive-transition.state");
        record_applied_fakeip_v6_cidr_at(&inactive_state_file, "fd10::/48").unwrap();
        let mut auto_inactive_store = RouterStoreData::factory_defaults();
        auto_inactive_store.settings.ipv6_mode = "auto".into();
        auto_inactive_store.settings.proxy_mode = "tproxy".into();
        auto_inactive_store.settings.fakeip_inet6_range = "fd20::/48".into();

        // 8a. Read failure -> Err, state file preserved.
        let sp_8a = inactive_state_file.clone();
        let cur_8 = effective_fakeip_v6_cidr(&auto_inactive_store).to_string();
        let cur_8a = cur_8.clone();
        let err_8a = apply_iptables_network_stack_core(
            &auto_inactive_store,
            &caps,
            false,
            &dummy_paths,
            || Some(fake_ipset.to_string_lossy().into_owned()),
            || async {},
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            move |_, verify_v6_routes| async move {
                assert!(verify_v6_routes);
                crate::net_stack::cleanup_stale_fakeip_v6_routes_with_runner_at(
                    &sp_8a,
                    Some(&cur_8a),
                    None,
                    |_| async {},
                    || async { None },
                )
                .await
            },
        )
        .await;
        assert!(
            err_8a.is_err(),
            "route read failure during IPv6 disable must fail reconcile"
        );
        assert!(
            crate::net_stack::read_fakeip_v6_state_file(&inactive_state_file)
                .unwrap()
                .contains("fd10::/48")
        );

        // 8b. Stuck route failure -> Err, state file preserved.
        let sp_8b = inactive_state_file.clone();
        let cur_8b = cur_8.clone();
        let err_8b = apply_iptables_network_stack_core(
            &auto_inactive_store,
            &caps,
            false,
            &dummy_paths,
            || Some(fake_ipset.to_string_lossy().into_owned()),
            || async {},
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            move |_, verify_v6_routes| async move {
                assert!(verify_v6_routes);
                crate::net_stack::cleanup_stale_fakeip_v6_routes_with_runner_at(
                    &sp_8b,
                    Some(&cur_8b),
                    None,
                    |_| async {},
                    || async { Some("fd10::/48 dev lo metric 1024\n".to_string()) },
                )
                .await
            },
        )
        .await;
        assert!(
            err_8b.is_err(),
            "stuck FakeIP route during IPv6 disable must fail reconcile"
        );
        assert!(
            crate::net_stack::read_fakeip_v6_state_file(&inactive_state_file)
                .unwrap()
                .contains("fd10::/48")
        );

        // 8c. Retry after route deletion succeeds -> Ok and state file cleared.
        let sp_8c = inactive_state_file.clone();
        let cur_8c = cur_8.clone();
        let ok_8c = apply_iptables_network_stack_core(
            &auto_inactive_store,
            &caps,
            false,
            &dummy_paths,
            || Some(fake_ipset.to_string_lossy().into_owned()),
            || async {},
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            move |_, verify_v6_routes| async move {
                assert!(verify_v6_routes);
                crate::net_stack::cleanup_stale_fakeip_v6_routes_with_runner_at(
                    &sp_8c,
                    Some(&cur_8c),
                    None,
                    |_| async {},
                    || async { Some("local ::1 dev lo proto kernel metric 256\n".to_string()) },
                )
                .await
            },
        )
        .await;
        assert!(
            ok_8c.is_ok(),
            "retry after stale IPv6 FakeIP route is gone must succeed"
        );
        assert!(
            crate::net_stack::read_fakeip_v6_state_file(&inactive_state_file)
                .unwrap()
                .is_empty()
        );

        // 9. Two separate apply runs with different FakeIP IPv6 configs (`fd10::/48` -> `fd20::/48`)
        //    sharing ONLY the persistent state file and mock route table:
        //    Run 1 installs `fd10::/48 dev lo`; Run 2 installs `fd20::/48 dev lo` and deletes `fd10::/48`.
        let two_run_state = dir.join("two-runs-fakeip-v6.state");
        let shared_lo_routes = Arc::new(std::sync::Mutex::new(vec![
            "local ::1 dev lo proto kernel metric 256".to_string(),
        ]));
        let mut store_run1 = RouterStoreData::factory_defaults();
        store_run1.settings.ipv6_mode = "on".into();
        store_run1.settings.proxy_mode = "tproxy".into();
        store_run1.settings.fakeip_enabled = true;
        store_run1.settings.fakeip_inet6_range = "fd10::/48".into();

        let sr1 = store_run1.clone();
        let st1_prep = two_run_state.clone();
        let st1_clean = two_run_state.clone();
        let rt1_prep = shared_lo_routes.clone();
        let rt1_del = shared_lo_routes.clone();
        let rt1_read = shared_lo_routes.clone();
        let cur1 = effective_fakeip_v6_cidr(&store_run1).to_string();
        apply_iptables_network_stack_core(
            &store_run1,
            &caps,
            true,
            &dummy_paths,
            || Some(fake_ipset.to_string_lossy().into_owned()),
            || async {},
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            move || async move {
                prepare_tproxy_policy_routes_v6_with_runner_at(
                    &sr1,
                    &st1_prep,
                    || async { Some(r8_steady_rules.to_string()) },
                    |args| {
                        if args.len() >= 5
                            && args[1] == "route"
                            && args[2] == "replace"
                            && args[4] == "dev"
                        {
                            rt1_prep
                                .lock()
                                .unwrap()
                                .push(format!("{} dev lo metric 1024", args[3]));
                        }
                        async { Ok(()) }
                    },
                )
                .await
            },
            move || async move {
                crate::net_stack::cleanup_stale_fakeip_v6_routes_with_runner_at(
                    &st1_clean,
                    Some(&cur1),
                    Some(&cur1),
                    |cidr| {
                        let c = cidr.to_string();
                        let routes = rt1_del.clone();
                        async move {
                            routes
                                .lock()
                                .unwrap()
                                .retain(|l| !l.starts_with(&format!("{c} ")));
                        }
                    },
                    || {
                        let out = rt1_read.lock().unwrap().join("\n");
                        async move { Some(out) }
                    },
                )
                .await
            },
            |_, _| async { Ok(()) },
        )
        .await
        .expect("Run 1 installing fd10::/48 should succeed");
        assert!(
            shared_lo_routes
                .lock()
                .unwrap()
                .iter()
                .any(|l| l.starts_with("fd10::/48 "))
        );

        let mut store_run2 = store_run1.clone();
        store_run2.settings.fakeip_inet6_range = "fd20::/48".into();
        let sr2 = store_run2.clone();
        let st2_prep = two_run_state.clone();
        let st2_clean = two_run_state.clone();
        let rt2_prep = shared_lo_routes.clone();
        let rt2_del = shared_lo_routes.clone();
        let rt2_read = shared_lo_routes.clone();
        let cur2 = effective_fakeip_v6_cidr(&store_run2).to_string();
        apply_iptables_network_stack_core(
            &store_run2,
            &caps,
            true,
            &dummy_paths,
            || Some(fake_ipset.to_string_lossy().into_owned()),
            || async {},
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            move || async move {
                prepare_tproxy_policy_routes_v6_with_runner_at(
                    &sr2,
                    &st2_prep,
                    || async { Some(r8_steady_rules.to_string()) },
                    |args| {
                        if args.len() >= 5
                            && args[1] == "route"
                            && args[2] == "replace"
                            && args[4] == "dev"
                        {
                            rt2_prep
                                .lock()
                                .unwrap()
                                .push(format!("{} dev lo metric 1024", args[3]));
                        }
                        async { Ok(()) }
                    },
                )
                .await
            },
            move || async move {
                crate::net_stack::cleanup_stale_fakeip_v6_routes_with_runner_at(
                    &st2_clean,
                    Some(&cur2),
                    Some(&cur2),
                    |cidr| {
                        let c = cidr.to_string();
                        let routes = rt2_del.clone();
                        async move {
                            routes
                                .lock()
                                .unwrap()
                                .retain(|l| !l.starts_with(&format!("{c} ")));
                        }
                    },
                    || {
                        let out = rt2_read.lock().unwrap().join("\n");
                        async move { Some(out) }
                    },
                )
                .await
            },
            |_, _| async { Ok(()) },
        )
        .await
        .expect("Run 2 switching to fd20::/48 should delete fd10::/48 and succeed");
        let final_routes = shared_lo_routes.lock().unwrap().join("\n");
        assert!(
            !final_routes.contains("fd10::/48"),
            "Run 2 must delete previous Run 1 fd10::/48 route: {final_routes}"
        );
        assert!(
            final_routes.contains("fd20::/48"),
            "Run 2 must preserve active fd20::/48 route: {final_routes}"
        );

        // 10. Missing `ip6tables` binary with ipv6_mode="off" while persistent state file still
        //     records `fd10::/48`: MUST preserve kernel IPv6 chains/RPDB (0 cleanup calls),
        //     preserve the state file, and return Err instead of false Ok(()).
        let state_no_ip6 = dummy_paths
            .runtime_tmpfs_dir
            .join(FAKEIP_V6_ROUTES_STATE_FILE);
        record_applied_fakeip_v6_cidr_at(&state_no_ip6, "fd10::/48").unwrap();
        let v6_clean_missing_bin = Arc::new(AtomicUsize::new(0));
        let c6mb = v6_clean_missing_bin.clone();
        let err_off_no_ip6 = apply_iptables_network_stack_core(
            &off_store,
            &caps_no_ip6,
            false,
            &dummy_paths,
            || Some(fake_ipset.to_string_lossy().into_owned()),
            || async {},
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
            move |_, _| async move {
                c6mb.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .await;
        assert!(
            err_off_no_ip6.is_err(),
            "missing ip6tables with recorded IPv6 FakeIP route must return Err"
        );
        assert_eq!(
            v6_clean_missing_bin.load(Ordering::SeqCst),
            0,
            "missing ip6tables must still preserve kernel IPv6 RPDB"
        );
        assert!(
            crate::net_stack::read_fakeip_v6_state_file(&state_no_ip6)
                .unwrap()
                .contains("fd10::/48"),
            "state file must remain intact when ip6tables is unavailable"
        );

        // 11. TProxy -> SOCKS teardown propagates FakeIP IPv6 cleanup failure and clears state on retry.
        let socks_state_file = dir.join("socks-teardown.state");
        record_applied_fakeip_v6_cidr_at(&socks_state_file, "fd10::/48").unwrap();
        let mut socks_store = RouterStoreData::factory_defaults();
        socks_store.settings.proxy_mode = "socks".into();
        let err_socks_stuck = apply_socks_teardown_iptables_with(
            &socks_store,
            &socks_state_file,
            true,
            true,
            || async {},
            |sp, cur, verify| async move {
                assert!(verify);
                crate::net_stack::cleanup_stale_fakeip_v6_routes_with_runner_at(
                    &sp,
                    Some(&cur),
                    None,
                    |_| async {},
                    || async { Some("fd10::/48 dev lo metric 1024\n".to_string()) },
                )
                .await
            },
        )
        .await;
        assert!(
            err_socks_stuck.is_err(),
            "SOCKS teardown must return Err while fd10::/48 remains on dev lo"
        );
        assert!(
            crate::net_stack::read_fakeip_v6_state_file(&socks_state_file)
                .unwrap()
                .contains("fd10::/48")
        );
        let ok_socks_retry = apply_socks_teardown_iptables_with(
            &socks_store,
            &socks_state_file,
            true,
            true,
            || async {},
            |sp, cur, verify| async move {
                assert!(verify);
                crate::net_stack::cleanup_stale_fakeip_v6_routes_with_runner_at(
                    &sp,
                    Some(&cur),
                    None,
                    |_| async {},
                    || async { Some("local ::1 dev lo proto kernel metric 256\n".to_string()) },
                )
                .await
            },
        )
        .await;
        assert!(ok_socks_retry.is_ok());
        assert!(
            crate::net_stack::read_fakeip_v6_state_file(&socks_state_file)
                .unwrap()
                .is_empty()
        );

        // 12. Contended exclusive flock (`net_stack.lock`) fails with Err on apply, teardown,
        //     and command-level `stop-and-restore-native` flow without running cleanup or reporting Ok.
        #[cfg(target_os = "linux")]
        {
            let lock_path = dir.join("net_stack.lock");
            let held_lock = acquire_iptables_apply_lock_at(&lock_path, 1, Duration::from_millis(5))
                .await
                .expect("first caller acquires exclusive flock");
            let second_attempt =
                acquire_iptables_apply_lock_at(&lock_path, 3, Duration::from_millis(5)).await;
            assert!(
                second_attempt.is_err(),
                "second concurrent caller must fail when net_stack.lock is held"
            );
            let teardown_ran = Arc::new(AtomicUsize::new(0));
            let restore_ran = Arc::new(AtomicUsize::new(0));
            let tr = teardown_ran.clone();
            let rr = restore_ran.clone();
            let lp = lock_path.clone();
            let cmd_while_locked = crate::run_stop_and_restore_native_with(
                || async move {
                    teardown_iptables_network_stack_with_lock_at(
                        &lp,
                        3,
                        Duration::from_millis(5),
                        move || async move {
                            tr.fetch_add(1, Ordering::SeqCst);
                            Ok(())
                        },
                    )
                    .await
                },
                || async move {
                    rr.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                },
            )
            .await;
            assert!(
                cmd_while_locked.is_err(),
                "stop-and-restore-native must return Err when net_stack.lock times out"
            );
            assert_eq!(teardown_ran.load(Ordering::SeqCst), 0);
            assert_eq!(restore_ran.load(Ordering::SeqCst), 0);

            drop(held_lock);
            let tr2 = teardown_ran.clone();
            let rr2 = restore_ran.clone();
            let lp2 = lock_path.clone();
            let cmd_after_unlock = crate::run_stop_and_restore_native_with(
                || async move {
                    teardown_iptables_network_stack_with_lock_at(
                        &lp2,
                        1,
                        Duration::from_millis(5),
                        move || async move {
                            tr2.fetch_add(1, Ordering::SeqCst);
                            Ok(())
                        },
                    )
                    .await
                },
                || async move {
                    rr2.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                },
            )
            .await;
            assert!(
                cmd_after_unlock.is_ok(),
                "stop-and-restore-native must succeed once net_stack.lock is released"
            );
            assert_eq!(teardown_ran.load(Ordering::SeqCst), 1);
            assert_eq!(restore_ran.load(Ordering::SeqCst), 1);
        }
        assert_eq!(guard_rpdb_calls.load(Ordering::SeqCst), 1);
        let log_lines: Vec<String> = std::fs::read_to_string(&ip6_log)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();
        let fwd_idx = log_lines
            .iter()
            .position(|l| {
                l.contains("-t filter") && l.contains("FORWARD") && l.contains("TACHYON_FORWARD")
            })
            .expect("filter/FORWARD jump must be checked/installed");
        let first_mangle_del = log_lines
            .iter()
            .position(|l| l.contains("-t mangle") && (l.contains("-D ") || l.contains("-F ")))
            .expect("mangle teardown must run after guard is verified");
        assert!(fwd_idx < first_mangle_del);
        assert!(
            !log_lines.iter().any(|l| {
                l.contains("-t filter")
                    && (l.contains("-D ") || l.contains("-F ") || l.contains("-X "))
            }),
            "forward_guard transition must never remove filter rules/chains: {log_lines:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_iptables_direct_section_user_subnets_bypass_before_tproxy() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".into();
        store.settings.selective_tproxy = false;
        store.sections.clear();
        store.sections.push(crate::store::RoutingSection {
            id: "direct_p2p".into(),
            label: "Direct P2P".into(),
            enabled: true,
            action: "direct".into(),
            user_subnets: vec!["203.0.113.88".into()],
            ..Default::default()
        });

        let (v4, _) = compile_iptables_tproxy_ruleset(&store, false, 1053);
        let idx_bypass = v4
            .find("-d 203.0.113.88/32 -j RETURN")
            .expect("iptables direct dst bypass rule");
        let idx_tproxy = v4
            .find("-j TPROXY --on-port 1602")
            .expect("iptables TPROXY rule");
        assert!(idx_bypass < idx_tproxy);
    }

    #[test]
    fn test_iptables_connmark_protects_established_direct_and_respects_legacy_keenetic_caps() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".into();
        store.settings.selective_tproxy = false;
        store.settings.fakeip_enabled = true;
        store.settings.route_router_traffic = true;
        store.settings.source_network_interfaces = vec!["br0".into()];

        let full_caps = parse_entware_net_caps_from_signals(
            Some("/opt/sbin/iptables".into()),
            Some("/opt/sbin/ip6tables".into()),
            true,
            true,
            "MARK\nCONNMARK\nTPROXY\nREDIRECT\nREJECT\n",
            "comment\nsocket\nset\nmark\nconntrack\nconnmark\nmultiport\n",
            true,
        );
        assert!(full_caps.has_conntrack && full_caps.has_connmark);

        let (v4, _) = compile_iptables_tproxy_ruleset_with_caps(&store, false, 1053, &full_caps);
        let idx_fakeip_cm = v4
            .find("-A TACHYON_TPROXY -p tcp -d 198.18.0.0/15 -j CONNMARK --set-xmark 0x20000000/0x20000000")
            .expect("FakeIP CONNMARK");
        let idx_fakeip_tp = v4
            .find("-A TACHYON_TPROXY -p tcp -d 198.18.0.0/15 -j TPROXY --on-port 1602")
            .expect("FakeIP TPROXY");
        let idx_est_ret = v4
            .find("-A TACHYON_TPROXY -m conntrack --ctstate ESTABLISHED,RELATED -m connmark ! --mark 0x20000000/0x20000000 -j RETURN")
            .expect("established direct RETURN");
        let idx_nonsyn_ret = v4
            .find("-A TACHYON_TPROXY -p tcp ! --syn -m connmark ! --mark 0x20000000/0x20000000 -j RETURN")
            .expect("mid-stream non-SYN RETURN");
        let idx_catchall_cm = v4
            .find("-A TACHYON_TPROXY -p tcp -j CONNMARK --set-xmark 0x20000000/0x20000000")
            .expect("catch-all CONNMARK");
        let idx_catchall_tp = v4
            .find("-A TACHYON_TPROXY -p tcp -j TPROXY --on-port 1602")
            .expect("catch-all TPROXY");

        assert!(idx_fakeip_cm < idx_fakeip_tp);
        assert!(idx_fakeip_tp < idx_est_ret);
        assert!(idx_est_ret < idx_nonsyn_ret);
        assert!(idx_nonsyn_ret < idx_catchall_cm);
        assert!(idx_catchall_cm < idx_catchall_tp);

        // smart_detect plus mode in iptables stays selective and intercepts only TCP 80,443
        store.settings.selective_tproxy = true;
        store.settings.smart_detect = true;
        store.settings.smart_detect_mode = "plus".into();
        let (v4_plus, _) =
            compile_iptables_tproxy_ruleset_with_caps(&store, false, 1053, &full_caps);
        assert!(v4_plus.contains(
            "-A TACHYON_TPROXY -p tcp -m multiport --dports 80,443 -j TPROXY --on-port 1602"
        ));
        assert!(!v4_plus.contains("\n-A TACHYON_TPROXY -p udp -j TPROXY"));

        store.settings.smart_detect_exclude_clients =
            vec!["10.100.100.185".into(), "aa:bb:cc:dd:ee:ff".into()];
        store.settings.smart_detect_exclude_ips = vec!["194.221.250.50".into()];
        let mut mac_caps = full_caps.clone();
        mac_caps.has_mac = true;
        let (v4_plus_excl, _) =
            compile_iptables_tproxy_ruleset_with_caps(&store, false, 1053, &mac_caps);
        assert!(v4_plus_excl.contains(":TACHYON_SMART_DETECT - [0:0]"));
        assert!(
            v4_plus_excl.contains("-A TACHYON_SMART_DETECT -s 10.100.100.185/32 -j RETURN")
                || v4_plus_excl.contains("-A TACHYON_SMART_DETECT -s 10.100.100.185 -j RETURN")
        );
        assert!(
            v4_plus_excl.contains(
                "-A TACHYON_SMART_DETECT -m mac --mac-source aa:bb:cc:dd:ee:ff -j RETURN"
            )
        );
        assert!(
            v4_plus_excl.contains("-A TACHYON_SMART_DETECT -d 194.221.250.50/32 -j RETURN")
                || v4_plus_excl.contains("-A TACHYON_SMART_DETECT -d 194.221.250.50 -j RETURN")
        );
        assert!(v4_plus_excl.contains(
            "-A TACHYON_SMART_DETECT -p tcp -m multiport --dports 80,443 -j TPROXY --on-port 1602"
        ));

        // Legacy Keenetic kernel with xt_conntrack but WITHOUT xt_connmark must never emit connmark/CONNMARK
        let mut no_connmark_caps = full_caps.clone();
        no_connmark_caps.has_connmark = false;
        let (v4_legacy, _) =
            compile_iptables_tproxy_ruleset_with_caps(&store, false, 1053, &no_connmark_caps);
        assert!(!v4_legacy.contains("connmark"));
        assert!(!v4_legacy.contains("CONNMARK"));

        // Kill-switch with allow_established_direct=true preserves direct flows before DROP
        let ks_sec = compile_iptables_kill_switch_with_mode(&["br0".into()], true);
        let idx_ks_ret = ks_sec
            .find("-A TACHYON_KILLSWITCH -i br0 -m conntrack --ctstate ESTABLISHED,RELATED -m connmark ! --mark 0x20000000/0x20000000 -j RETURN")
            .expect("killswitch established direct return");
        let idx_ks_drop = ks_sec
            .find("-A TACHYON_KILLSWITCH -i br0 -j DROP")
            .expect("killswitch drop");
        assert!(idx_ks_ret < idx_ks_drop);
    }

    #[test]
    fn p2p_ports_bypass_in_iptables_respects_fakeip_and_block_policy() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.proxy_mode = "tproxy".into();
        store.settings.fakeip_enabled = true;
        store.settings.isolate_p2p = true;
        store.settings.bittorrent_policy = "direct".into();
        store.settings.p2p_ports = "tcp:51413,udp:51413,tcp:50000-50250,udp:50000-50250".into();

        let caps = parse_entware_net_caps_from_signals(
            Some("/opt/sbin/iptables".into()),
            Some("/opt/sbin/ip6tables".into()),
            true,
            true,
            "MARK\nCONNMARK\nTPROXY\nREDIRECT\nREJECT\n",
            "comment\nsocket\nset\nmark\nconntrack\nconnmark\nmultiport\n",
            true,
        );
        let (v4, _) = compile_iptables_tproxy_ruleset_with_caps(&store, false, 1053, &caps);
        assert!(v4.contains("-A TACHYON_TPROXY ! -d 198.18.0.0/15 -p tcp --dport 51413 -j RETURN"));
        assert!(
            v4.contains(
                "-A TACHYON_TPROXY ! -d 198.18.0.0/15 -p tcp --dport 50000:50250 -j RETURN"
            )
        );
        assert!(v4.contains("-A TACHYON_TPROXY ! -d 198.18.0.0/15 -p udp --dport 51413 -j RETURN"));
        assert!(
            v4.contains(
                "-A TACHYON_TPROXY ! -d 198.18.0.0/15 -p udp --dport 50000:50250 -j RETURN"
            )
        );

        store.settings.bittorrent_policy = "block".into();
        let (v4_block, _) = compile_iptables_tproxy_ruleset_with_caps(&store, false, 1053, &caps);
        assert!(!v4_block.contains("--dport 50000:50250 -j RETURN"));
    }

    #[test]
    fn test_iptables_selective_tproxy_uses_ipset_for_large_block_subnet_lists() {
        let mut store = RouterStoreData::empty_base();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.selective_tproxy = true;
        store.settings.route_router_traffic = true;
        store.settings.fakeip_enabled = true;
        let cidrs: Vec<String> = (0..150).map(|i| format!("198.51.100.{i}/32")).collect();
        store.sections.push(crate::store::RoutingSection {
            id: "Block_Ads".to_string(),
            label: "Block_Ads".to_string(),
            enabled: true,
            action: "block".to_string(),
            connection_type: "block".to_string(),
            user_subnets: cidrs.clone(),
            ..Default::default()
        });

        // With ipset available, large CIDR list stays O(1) via hash:net with maxelem >= 131072
        let caps = EntwareNetCaps::full_for_preview();
        let ipset_script = compile_ipset_restore_script(&store, false);
        assert!(
            ipset_script.contains(
                "create tachyon_sel_dst_v4_tmp hash:net family inet maxelem 131072 -exist"
            ),
            "missing selective dst ipset creation:\n{ipset_script}"
        );
        for c in &cidrs {
            assert!(
                ipset_script.contains(&format!("add tachyon_sel_dst_v4_tmp {c} -exist")),
                "missing {c} in selective dst ipset"
            );
        }
        assert!(ipset_script.contains("swap tachyon_sel_dst_v4_tmp tachyon_sel_dst_v4"));

        let (v4, _) = compile_iptables_tproxy_ruleset_with_caps(&store, false, 1053, &caps);
        let mangle_lines: Vec<&str> = v4
            .lines()
            .skip_while(|l| *l != "*mangle")
            .take_while(|l| *l != "COMMIT")
            .collect();
        assert!(
            mangle_lines.len() < 80,
            "mangle table bloated to {} lines:\n{}",
            mangle_lines.len(),
            mangle_lines.join("\n")
        );
        assert!(v4.contains("-p tcp -m set --match-set tachyon_sel_dst_v4 dst -j TPROXY"));
        assert!(v4.contains("-p udp -m set --match-set tachyon_sel_dst_v4 dst -j TPROXY"));
        assert!(v4.contains(
            "-A TACHYON_OUTPUT -p tcp -m set --match-set tachyon_sel_dst_v4 dst -j MARK"
        ));
        assert!(v4.contains(
            "-A TACHYON_OUTPUT -p udp -m set --match-set tachyon_sel_dst_v4 dst -j MARK"
        ));

        // Without ipset and > 128 CIDRs, fall back to catch-all TPROXY instead of bloating mangle
        let mut no_ipset_caps = caps.clone();
        no_ipset_caps.has_set = false;
        let (v4_fallback, _) =
            compile_iptables_tproxy_ruleset_with_caps(&store, false, 1053, &no_ipset_caps);
        let fallback_mangle: Vec<&str> = v4_fallback
            .lines()
            .skip_while(|l| *l != "*mangle")
            .take_while(|l| *l != "COMMIT")
            .collect();
        assert!(
            fallback_mangle.len() < 80,
            "fallback mangle table bloated to {} lines",
            fallback_mangle.len()
        );
        assert!(v4_fallback.contains("-p tcp -j TPROXY"));
        assert!(v4_fallback.contains("-p udp -j TPROXY"));

        // /0 inside a large selective list is normalized to two /1 prefixes (never /0)
        store.sections[0].user_subnets.push("0.0.0.0/0".to_string());
        let zero_script = compile_ipset_restore_script(&store, false);
        assert!(zero_script.contains("add tachyon_sel_dst_v4_tmp 0.0.0.0/1 -exist"));
        assert!(zero_script.contains("add tachyon_sel_dst_v4_tmp 128.0.0.0/1 -exist"));
        assert!(!zero_script.contains("0.0.0.0/0"));
    }

    #[test]
    fn test_iptables_selective_full_intercept_clients_respects_excluded_ips() {
        let mut store = RouterStoreData::empty_base();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.selective_tproxy = true;
        store.settings.excluded_ips = vec!["192.168.1.99".to_string()];
        store.settings.selective_full_intercept_clients =
            vec!["192.168.1.50".to_string(), "192.168.1.99".to_string()];
        let caps = parse_entware_net_caps_from_signals(
            Some("/opt/sbin/iptables".into()),
            Some("/opt/sbin/ip6tables".into()),
            true,
            true,
            "MARK\nCONNMARK\nTPROXY\nREDIRECT\nREJECT\n",
            "comment\nsocket\nset\nmark\nconntrack\nconnmark\nmultiport\n",
            true,
        );
        let (v4, _) = compile_iptables_tproxy_ruleset_with_caps(&store, false, 1053, &caps);
        assert!(v4.contains("-s 192.168.1.50"));
        assert!(!v4.contains("-s 192.168.1.99 -j TPROXY"));
    }
}
