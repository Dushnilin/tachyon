//! Candidate filtering, ranking, protection tags, reconciliation planner, and node serialization.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::config_gen::parse_awg_h_value;
use crate::core_mgr::CoreManager;
use crate::crypto_gen::sha256_bytes_hex;
use crate::snapshots::data_dir_for_state;
use crate::store::{AppState, OutboundSource, ParsedProxyNode, RouterStoreData};

use super::service_discovery::{
    STATUS_VERIFIED, normalize_match_mode, normalize_service_ids, recompute_service_compatibility,
};
use super::types::*;

pub fn normalize_code_list(items: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        for part in item.split([',', ';', ' ', '\t', '\n', '\r']) {
            let clean = part.trim().to_ascii_uppercase();
            if !clean.is_empty() && !out.contains(&clean) {
                out.push(clean);
            }
        }
    }
    out
}

/// Return true when any Colo, ColoCountry, or ExitCountry include/exclude filter is configured.
pub(super) fn has_geo_filters(src: &OutboundSource) -> bool {
    !normalize_code_list(&src.warp_auto_include_colos).is_empty()
        || !normalize_code_list(&src.warp_auto_exclude_colos).is_empty()
        || !normalize_code_list(&src.warp_auto_include_colo_countries).is_empty()
        || !normalize_code_list(&src.warp_auto_exclude_colo_countries).is_empty()
        || !normalize_code_list(&src.warp_auto_include_exit_countries).is_empty()
        || !normalize_code_list(&src.warp_auto_exclude_exit_countries).is_empty()
}

/// Evaluate independent Node/Colo, ColoCountry, and ExitCountry filters.
/// All filter lists default empty (zero hardcoded exclusions).
pub fn matches_geo_filters(
    src: &OutboundSource,
    colo: &str,
    colo_country: &str,
    exit_country: &str,
) -> bool {
    let check_dim = |val: &str, inc: &[String], exc: &[String]| -> bool {
        let v = val.trim().to_ascii_uppercase();
        let inc_norm = normalize_code_list(inc);
        let exc_norm = normalize_code_list(exc);
        if !inc_norm.is_empty() && (v.is_empty() || !inc_norm.contains(&v)) {
            return false;
        }
        if !exc_norm.is_empty() && !v.is_empty() && exc_norm.contains(&v) {
            return false;
        }
        true
    };

    check_dim(
        colo,
        &src.warp_auto_include_colos,
        &src.warp_auto_exclude_colos,
    ) && check_dim(
        colo_country,
        &src.warp_auto_include_colo_countries,
        &src.warp_auto_exclude_colo_countries,
    ) && check_dim(
        exit_country,
        &src.warp_auto_include_exit_countries,
        &src.warp_auto_exclude_exit_countries,
    )
}

pub(super) fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_ipv4(v4),
        IpAddr::V6(v6) => is_forbidden_ipv6(v6),
    }
}

pub(super) fn is_forbidden_ipv4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_unspecified()
        || v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_broadcast()
        || v4.is_documentation()
        || v4.is_multicast()
        || o[0] == 0
        || o[0] >= 240
        || (o[0] == 100 && (o[1] & 0xc0) == 64) // CGNAT 100.64.0.0/10
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // IETF protocol 192.0.0.0/24
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19)) // Benchmark 198.18.0.0/15
}

pub(super) fn is_forbidden_ipv6(v6: Ipv6Addr) -> bool {
    if let Some(v4) = v6.to_ipv4_mapped() {
        return is_forbidden_ipv4(v4);
    }
    if let Some(v4) = v6.to_ipv4() {
        return is_forbidden_ipv4(v4);
    }
    let seg = v6.segments();
    // NAT64 local-use 64:ff9b:1::/48 -> forbidden unconditionally;
    // NAT64 well-known 64:ff9b::/96 -> forbidden when embedded IPv4 (seg[6..=7]) is forbidden.
    if seg[0] == 0x0064 && seg[1] == 0xff9b {
        if seg[2] == 0x0001 {
            return true;
        }
        let embedded = Ipv4Addr::new(
            (seg[6] >> 8) as u8,
            (seg[6] & 0xff) as u8,
            (seg[7] >> 8) as u8,
            (seg[7] & 0xff) as u8,
        );
        if is_forbidden_ipv4(embedded) {
            return true;
        }
    }
    v6.is_unspecified()
        || v6.is_loopback()
        || v6.is_multicast()
        || (seg[0] & 0xfe00) == 0xfc00 // fc00::/7 ULA
        || (seg[0] & 0xffc0) == 0xfe80 // fe80::/10 link-local
        || (seg[0] == 0x0100 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0) // 100::/64 discard
        || (seg[0] == 0x2001 && seg[1] == 0x0db8) // 2001:db8::/32 documentation
}

pub(super) fn is_obfuscated_ip_host(lower: &str) -> bool {
    if lower.is_empty() {
        return true;
    }
    if lower.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    if lower
        .strip_prefix("0x")
        .is_some_and(|hex| !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()))
    {
        return true;
    }
    let parts: Vec<&str> = lower.split('.').collect();
    if parts.len() <= 4
        && parts.iter().all(|p| {
            !p.is_empty() && (p.starts_with("0x") || p.chars().all(|c| c.is_ascii_digit()))
        })
    {
        // Shorthand 2/3-part IPv4 (127.1, 10.1), hex parts, or leading-zero octal parts (0177.0.0.1)
        if parts.len() < 4
            || parts
                .iter()
                .any(|p| p.starts_with("0x") || (p.len() > 1 && p.starts_with('0')))
        {
            return true;
        }
    }
    false
}

/// Return true when a non-IP hostname is empty, single-label, local, internal, or metadata.
pub(super) fn is_forbidden_hostname(host: &str) -> bool {
    let clean = host.trim().trim_end_matches('.').to_ascii_lowercase();
    clean.is_empty()
        || !clean.contains('.')
        || clean == "localhost"
        || clean == "metadata.goog"
        || clean == "metadata.google"
        || clean.ends_with(".localhost")
        || clean.ends_with(".local")
        || clean.ends_with(".lan")
        || clean.ends_with(".home.arpa")
        || clean.ends_with(".internal")
        || clean.ends_with(".intranet")
        || clean.ends_with(".corp")
        || clean.ends_with(".localdomain")
}

/// Strip an ASCII prefix case-insensitively without slicing on non-UTF-8 boundaries.
pub(super) fn strip_ascii_prefix_ignore_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        s.get(prefix.len()..)
    } else {
        None
    }
}

/// Validate custom application check URL against SSRF, local hosts, obfuscated IPs, and control characters.
pub fn validate_custom_probe_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > 512 {
        return Err("Custom URL is too long (max 512 chars)".to_string());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) || trimmed.contains('\\') {
        return Err("Custom URL contains whitespace, backslash, or control characters".to_string());
    }
    let rest = if let Some(rest) = strip_ascii_prefix_ignore_case(trimmed, "https://") {
        rest
    } else if let Some(rest) = strip_ascii_prefix_ignore_case(trimmed, "http://") {
        rest
    } else {
        return Err("Custom URL must start with http:// or https://".to_string());
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err("Custom URL has invalid authority".to_string());
    }
    let host_only = if let Some(br) = authority.strip_prefix('[') {
        let Some((v6_str, after_bracket)) = br.split_once(']') else {
            return Err("Custom URL has invalid IPv6 host".to_string());
        };
        if v6_str.contains('%') {
            return Err("IPv6 zone identifiers are forbidden in Custom URL".to_string());
        }
        if !after_bracket.is_empty() {
            let Some(port_s) = after_bracket.strip_prefix(':') else {
                return Err("Custom URL has invalid IPv6 authority".to_string());
            };
            let Ok(port_num) = port_s.parse::<u16>() else {
                return Err("Custom URL has invalid port".to_string());
            };
            if port_num == 0 {
                return Err("Custom URL port cannot be 0".to_string());
            }
        }
        v6_str.trim()
    } else {
        let mut parts = authority.split(':');
        let h = parts.next().unwrap_or("").trim();
        if let Some(port_s) = parts.next() {
            if parts.next().is_some() {
                return Err("Custom URL has invalid host:port".to_string());
            }
            let Ok(port_num) = port_s.parse::<u16>() else {
                return Err("Custom URL has invalid port".to_string());
            };
            if port_num == 0 {
                return Err("Custom URL port cannot be 0".to_string());
            }
        }
        h
    };
    if host_only.is_empty() {
        return Err("Custom URL host is empty".to_string());
    }
    let lower = host_only.trim_end_matches('.').to_ascii_lowercase();
    if is_obfuscated_ip_host(&lower) {
        return Err(format!(
            "Obfuscated/numeric IP host {host_only} is forbidden"
        ));
    }
    if let Ok(ip) = lower.parse::<IpAddr>() {
        if is_forbidden_ip(ip) {
            return Err(format!("Private/loopback IP {host_only} is forbidden"));
        }
        return Ok(trimmed.to_string());
    }
    if is_forbidden_hostname(&lower) {
        return Err(format!(
            "Local/internal/single-label host {host_only} is forbidden"
        ));
    }
    Ok(trimmed.to_string())
}

/// Validate MASQUE TLS SNI hostname against CLI flag injection and malformed DNS labels.
pub fn validate_masque_sni(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > 253
        || trimmed.starts_with('-')
        || trimmed.starts_with('.')
        || trimmed.ends_with('.')
        || trimmed.contains("..")
        || !trimmed.contains('.')
        || trimmed
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || c == '.' || c == '-'))
    {
        return Err("MASQUE SNI must be a valid DNS hostname".to_string());
    }
    if trimmed
        .split('.')
        .any(|lbl| lbl.is_empty() || lbl.len() > 63 || lbl.starts_with('-') || lbl.ends_with('-'))
    {
        return Err("MASQUE SNI contains invalid DNS label".to_string());
    }
    Ok(trimmed.to_string())
}

/// Validate MASQUE SNI and AmneziaWG overrides only for fields active under the selected transport.
pub fn validate_warp_auto_overrides(src: &OutboundSource) -> Result<(), String> {
    if src.source_type != "warp_auto" {
        return Ok(());
    }
    let proto = WarpAutoProtocol::parse(&src.warp_auto_protocol);
    if matches!(
        proto,
        WarpAutoProtocol::Auto | WarpAutoProtocol::Masque | WarpAutoProtocol::MasqueH2
    ) && let Some(sni) = opt_trimmed(src.warp_auto_sni.as_deref())
    {
        validate_masque_sni(sni)?;
    }

    if matches!(
        proto,
        WarpAutoProtocol::Auto | WarpAutoProtocol::Awg20 | WarpAutoProtocol::Awg31
    ) {
        if let Some(jc) = src.warp_auto_awg_jc
            && jc > 128
        {
            return Err("AWG Jc must be between 0 and 128".to_string());
        }
        if let Some(jmin) = src.warp_auto_awg_jmin
            && jmin > 1280
        {
            return Err("AWG Jmin must be between 0 and 1280".to_string());
        }
        if let Some(jmax) = src.warp_auto_awg_jmax
            && jmax > 1280
        {
            return Err("AWG Jmax must be between 0 and 1280".to_string());
        }
        let (def_jmin, def_jmax) = if proto == WarpAutoProtocol::Awg20 {
            (WARP_AUTO_AWG20_JMIN, WARP_AUTO_AWG20_JMAX)
        } else {
            (WARP_AUTO_AWG31_JMIN, WARP_AUTO_AWG31_JMAX)
        };
        let eff_jmin = src.warp_auto_awg_jmin.unwrap_or(def_jmin);
        let eff_jmax = src.warp_auto_awg_jmax.unwrap_or(def_jmax);
        if eff_jmin > eff_jmax {
            return Err(format!(
                "AWG Jmin ({eff_jmin}) cannot exceed effective Jmax ({eff_jmax})"
            ));
        }
        if let Some(s1) = src.warp_auto_awg_s1
            && s1 > 1132
        {
            return Err("AWG S1 must be between 0 and 1132".to_string());
        }
        if let Some(s2) = src.warp_auto_awg_s2
            && s2 > 1188
        {
            return Err("AWG S2 must be between 0 and 1188".to_string());
        }
        if let Some(mtu) = src.warp_auto_awg_mtu
            && !(576..=1500).contains(&mtu)
        {
            return Err("AWG MTU must be between 576 and 1500".to_string());
        }
        for (name, opt_raw) in [
            ("H1", src.warp_auto_awg_h1.as_deref()),
            ("H2", src.warp_auto_awg_h2.as_deref()),
            ("H3", src.warp_auto_awg_h3.as_deref()),
            ("H4", src.warp_auto_awg_h4.as_deref()),
        ] {
            if let Some(raw) = opt_trimmed(opt_raw) {
                let valid = parse_awg_h_value(raw).is_some_and(|v| v.as_u64() != Some(0));
                if !valid {
                    return Err(format!(
                        "AWG {name} must be a non-zero integer or range (e.g. 1 or 100-200)"
                    ));
                }
            }
        }
    }

    if matches!(proto, WarpAutoProtocol::Auto | WarpAutoProtocol::Awg31) {
        if let Some(s3) = src.warp_auto_awg_s3
            && s3 > 1216
        {
            return Err("AWG S3 must be between 0 and 1216".to_string());
        }
        if let Some(s4) = src.warp_auto_awg_s4
            && s4 > 1248
        {
            return Err("AWG S4 must be between 0 and 1248".to_string());
        }
        for (name, opt_raw) in [
            ("J1", src.warp_auto_awg_j1.as_deref()),
            ("J2", src.warp_auto_awg_j2.as_deref()),
            ("J3", src.warp_auto_awg_j3.as_deref()),
            ("I1", src.warp_auto_awg_i1.as_deref()),
            ("I2", src.warp_auto_awg_i2.as_deref()),
            ("I3", src.warp_auto_awg_i3.as_deref()),
            ("I4", src.warp_auto_awg_i4.as_deref()),
            ("I5", src.warp_auto_awg_i5.as_deref()),
        ] {
            if let Some(raw) = opt_trimmed(opt_raw)
                && (raw.len() > 2048 || raw.chars().any(|c| matches!(c, '\r' | '\n' | '\0')))
            {
                return Err(format!(
                    "AWG {name} signature exceeds 2048 chars or contains invalid characters"
                ));
            }
        }
    }

    Ok(())
}

pub fn source_config_hash(src: &OutboundSource) -> String {
    let proto = WarpAutoProtocol::parse(&src.warp_auto_protocol);
    let effective_sni = if matches!(
        proto,
        WarpAutoProtocol::Auto | WarpAutoProtocol::Masque | WarpAutoProtocol::MasqueH2
    ) {
        resolve_effective_masque_sni(src)
    } else {
        String::new()
    };
    let effective_awg = if proto == WarpAutoProtocol::Auto || proto.is_awg() {
        let p_key = if proto == WarpAutoProtocol::Awg20 {
            "awg20"
        } else {
            "awg31"
        };
        ResolvedWarpAutoAwgProfile::resolve_for_protocol(src, p_key)
            .map(|p| {
                json!({
                    "mtu": p.mtu,
                    "sig": p.params_signature(),
                    "i1": p.i1,
                })
            })
            .unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let canonical = json!({
        "enabled": src.enabled,
        "protocol": src.warp_auto_protocol,
        "count": effective_pool_count(src),
        "interval_mins": effective_interval_mins(src),
        "replace_degraded": src.warp_auto_replace_degraded,
        "scanner": src.warp_auto_scanner,
        "sni": effective_sni,
        "awg": effective_awg,
        "targets": src.warp_auto_custom_targets,
        "conservative": effective_conservative(src),
        "inc_colos": normalize_code_list(&src.warp_auto_include_colos),
        "exc_colos": normalize_code_list(&src.warp_auto_exclude_colos),
        "inc_cc": normalize_code_list(&src.warp_auto_include_colo_countries),
        "exc_cc": normalize_code_list(&src.warp_auto_exclude_colo_countries),
        "inc_ec": normalize_code_list(&src.warp_auto_include_exit_countries),
        "exc_ec": normalize_code_list(&src.warp_auto_exclude_exit_countries),
        "min_data_kb": effective_min_data_kb(src),
        "yt": src.warp_auto_check_youtube,
        "dc": src.warp_auto_check_discord,
        "tg": src.warp_auto_check_telegram,
        "custom_url": src.warp_auto_check_custom_url.trim(),
        "services": super::service_discovery::normalize_service_ids(&src.warp_auto_services),
        "match_mode": super::service_discovery::normalize_match_mode(&src.warp_auto_match_mode),
        "resource_tier": src.warp_auto_resource_tier.trim().to_ascii_lowercase(),
    });
    let s = canonical.to_string();
    sha256_bytes_hex(s.as_bytes())
}

pub fn has_any_app_check(src: &OutboundSource) -> bool {
    src.warp_auto_check_youtube
        || src.warp_auto_check_discord
        || src.warp_auto_check_telegram
        || !src.warp_auto_check_custom_url.trim().is_empty()
        || !super::service_discovery::normalize_service_ids(&src.warp_auto_services).is_empty()
}

pub fn slot_matches_current_policy(src: &OutboundSource, slot: &WarpSlotState) -> bool {
    let desired_proto = WarpAutoProtocol::parse(&src.warp_auto_protocol);
    if desired_proto != WarpAutoProtocol::Auto && slot.protocol != desired_proto.as_str() {
        return false;
    }
    if !matches_geo_filters(src, &slot.colo, &slot.colo_country, &slot.exit_country) {
        return false;
    }
    let min_bytes = usize::try_from(effective_min_data_kb(src)).unwrap_or(64) * 1024;
    if !slot.data_ok || slot.data_bytes < min_bytes {
        return false;
    }
    if has_any_app_check(src) {
        if src.warp_auto_check_youtube && slot.youtube_ok != Some(true) {
            return false;
        }
        if src.warp_auto_check_discord && slot.discord_ok != Some(true) {
            return false;
        }
        if src.warp_auto_check_telegram && slot.telegram_ok != Some(true) {
            return false;
        }
        if !src.warp_auto_check_custom_url.trim().is_empty() && slot.custom_url_ok != Some(true) {
            return false;
        }
        let svcs = normalize_service_ids(&src.warp_auto_services);
        if !svcs.is_empty() {
            let mode = normalize_match_mode(&src.warp_auto_match_mode);
            let now_unix = crate::store::unix_now_secs();
            let compat =
                recompute_service_compatibility(&svcs, &mode, &slot.service_evaluations, now_unix);
            if !compat.matched {
                return false;
            }
        }
    }
    true
}

pub(super) fn candidate_matches_all_checks(src: &OutboundSource, cand: &VerifiedCandidate) -> bool {
    if !cand.data_ok || cand.torn {
        return false;
    }
    let min_bytes = usize::try_from(effective_min_data_kb(src)).unwrap_or(64) * 1024;
    if cand.data_bytes < min_bytes {
        return false;
    }
    if !matches_geo_filters(src, &cand.colo, &cand.colo_country, &cand.exit_country) {
        return false;
    }
    if src.warp_auto_check_youtube && cand.youtube_ok != Some(true) {
        return false;
    }
    if src.warp_auto_check_discord && cand.discord_ok != Some(true) {
        return false;
    }
    if src.warp_auto_check_telegram && cand.telegram_ok != Some(true) {
        return false;
    }
    if !src.warp_auto_check_custom_url.trim().is_empty() && cand.custom_url_ok != Some(true) {
        return false;
    }
    let svcs = normalize_service_ids(&src.warp_auto_services);
    if !svcs.is_empty() {
        let mode = normalize_match_mode(&src.warp_auto_match_mode);
        let compat = recompute_service_compatibility(&svcs, &mode, &cand.service_evaluations, 0);
        if !compat.matched {
            return false;
        }
    }
    true
}

fn candidate_rank_key(
    svcs: &[String],
    mode: &str,
    c: &VerifiedCandidate,
) -> (u8, u8, u32, u32, u32, u32, String) {
    let loss_tenths = (c.loss_pct * 10.0).round() as u32;
    if svcs.is_empty() {
        return (
            0,
            0,
            loss_tenths,
            c.latency_ms,
            c.latency_ms,
            c.jitter_ms,
            c.endpoint.clone(),
        );
    }

    let compat = recompute_service_compatibility(svcs, mode, &c.service_evaluations, 0);
    let all_full_verified = svcs.iter().all(|sid| {
        c.service_evaluations
            .get(sid)
            .is_some_and(|ev| ev.status == STATUS_VERIFIED)
    });
    let match_tier = if all_full_verified {
        0u8
    } else if compat.and_matched {
        1u8
    } else if compat.any_matched || compat.partial {
        2u8
    } else {
        3u8
    };

    let clean_high_conf = svcs.iter().all(|sid| {
        c.service_evaluations
            .get(sid)
            .is_some_and(|ev| ev.status == STATUS_VERIFIED && ev.checks.iter().all(|ch| ch.ok))
    });
    let stab_tier = if clean_high_conf { 0u8 } else { 1u8 };

    let svc_lats: Vec<u32> = svcs
        .iter()
        .filter_map(|sid| c.service_evaluations.get(sid))
        .filter(|ev| ev.latency_ms > 0)
        .map(|ev| ev.latency_ms)
        .collect();
    let eff_lat = if svc_lats.is_empty() {
        c.latency_ms
    } else {
        let svc_avg = svc_lats.iter().sum::<u32>() / (svc_lats.len() as u32);
        (c.latency_ms + svc_avg) / 2
    };

    (
        match_tier,
        stab_tier,
        loss_tenths,
        eff_lat,
        c.latency_ms,
        c.jitter_ms,
        c.endpoint.clone(),
    )
}

/// Rank verified candidates by 6-tier service match quality, stability/confidence, loss,
/// app+tunnel latency, jitter, and deterministic endpoint tie-break after filtering.
pub fn rank_verified_candidates(
    src: &OutboundSource,
    candidates: &[VerifiedCandidate],
) -> Vec<VerifiedCandidate> {
    let svcs = normalize_service_ids(&src.warp_auto_services);
    let mode = normalize_match_mode(&src.warp_auto_match_mode);
    let mut eligible: Vec<VerifiedCandidate> = candidates
        .iter()
        .filter(|c| candidate_matches_all_checks(src, c))
        .cloned()
        .collect();
    eligible.sort_by_key(|c| candidate_rank_key(&svcs, &mode, c));
    eligible
}

pub(super) fn subnet_prefix_24(host: &str) -> String {
    if let Ok(IpAddr::V4(v4)) = host.parse::<IpAddr>() {
        let o = v4.octets();
        return format!("{}.{}.{}", o[0], o[1], o[2]);
    }
    host.to_string()
}

pub(super) fn pick_diverse_candidate<'a>(
    ranked: &'a [VerifiedCandidate],
    used_endpoints: &HashSet<String>,
    used_subnets: &HashSet<String>,
    used_ports: &HashSet<u16>,
) -> Option<&'a VerifiedCandidate> {
    if let Some(c) = ranked.iter().find(|c| {
        !used_endpoints.contains(&c.endpoint)
            && !used_ports.contains(&c.port)
            && !used_subnets.contains(&subnet_prefix_24(&c.host))
    }) {
        return Some(c);
    }
    if let Some(c) = ranked
        .iter()
        .find(|c| !used_endpoints.contains(&c.endpoint) && !used_ports.contains(&c.port))
    {
        return Some(c);
    }
    if let Some(c) = ranked.iter().find(|c| {
        !used_endpoints.contains(&c.endpoint) && !used_subnets.contains(&subnet_prefix_24(&c.host))
    }) {
        return Some(c);
    }
    ranked
        .iter()
        .find(|c| !used_endpoints.contains(&c.endpoint))
}

/// Extract `Selector` group currently selected tags (`now`) from live Core `/proxies` response.
pub fn extract_selector_now_tags(proxies_resp: &Value) -> HashSet<String> {
    let mut tags = HashSet::new();
    let Some(map) = proxies_resp.get("proxies").and_then(Value::as_object) else {
        return tags;
    };
    for entry in map.values() {
        let is_selector = entry
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|t| t.eq_ignore_ascii_case("selector"));
        if !is_selector {
            continue;
        }
        if let Some(now) = entry
            .get("now")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            tags.insert(now.to_string());
        }
    }
    tags
}

/// Snapshot only the enabled dashboard section selections + failover-bound tags for `source_id`
/// so callers never need to clone `RouterStoreData` before awaiting Clash proxy queries.
pub(super) fn snapshot_protection_parts(
    store: &RouterStoreData,
    source_id: &str,
) -> (Vec<String>, HashSet<String>) {
    let section_selected: Vec<String> = store
        .sections
        .iter()
        .filter(|s| s.enabled)
        .map(|s| s.active_selected_tag.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    let failover_bound = collect_failover_bound_tags(store, source_id);
    (section_selected, failover_bound)
}

fn read_persisted_selector_tags(tags: &mut HashSet<String>) {
    let sel_paths = [
        crate::store::runtime_state_dir().join("selector_state.json"),
        PathBuf::from("/etc/tachyon/selector_state.json"),
    ];
    for sp in sel_paths {
        if let Some(raw) = read_bounded_non_symlink_text(&sp, 512 * 1024)
            && let Ok(map) = serde_json::from_str::<HashMap<String, String>>(&raw)
        {
            for v in map.values() {
                let t = v.trim();
                if !t.is_empty() {
                    tags.insert(t.to_string());
                }
            }
            break;
        }
    }
}

/// Collect WARP Auto slot tags manually selected on Dashboard (live Core selectors + persisted state).
pub fn collect_manually_selected_tags(
    core_proxies: Option<&Value>,
    store: &RouterStoreData,
) -> HashSet<String> {
    let section_selected: Vec<String> = store
        .sections
        .iter()
        .filter(|s| s.enabled)
        .map(|s| s.active_selected_tag.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    collect_manually_selected_tags_from_parts(core_proxies, &section_selected)
}

pub(super) fn collect_manually_selected_tags_from_parts(
    core_proxies: Option<&Value>,
    section_selected: &[String],
) -> HashSet<String> {
    let mut tags = HashSet::new();
    if let Some(resp) = core_proxies {
        tags.extend(extract_selector_now_tags(resp));
    }
    for t in section_selected {
        let clean = t.trim();
        if !clean.is_empty() {
            tags.insert(clean.to_string());
        }
    }
    read_persisted_selector_tags(&mut tags);
    tags
}

/// Collect individual WARP Auto slot tags referenced explicitly by Priority Failover groups/balancers/sections.
pub fn collect_failover_bound_tags(store: &RouterStoreData, source_id: &str) -> HashSet<String> {
    let prefix = format!("warp-auto-{source_id}-");
    let mut tags = HashSet::new();
    let mut push_list = |items: &[String]| {
        for t in items {
            let clean = t.trim();
            if clean.starts_with(&prefix) {
                tags.insert(clean.to_string());
            }
        }
    };
    for grp in store.outbound_groups.iter().filter(|g| g.enabled) {
        push_list(&grp.include_servers);
    }
    for bal in store.balancers.iter().filter(|b| b.enabled) {
        push_list(&bal.include_servers);
        for lvl in &bal.priority_levels {
            push_list(&lvl.include_servers);
        }
    }
    for sec in store.sections.iter().filter(|s| s.enabled) {
        push_list(&sec.section_include_outbounds);
        push_list(&sec.dashboard_include_outbounds);
    }
    tags
}

pub(super) async fn fetch_protected_tags(
    core: &CoreManager,
    section_selected: &[String],
    failover_bound: HashSet<String>,
) -> (Option<Value>, HashSet<String>, HashSet<String>) {
    let proxies_opt = tokio::time::timeout(
        Duration::from_millis(300),
        core.clash_request("GET", "/proxies", None),
    )
    .await
    .ok()
    .and_then(Result::ok);
    let manually_selected =
        collect_manually_selected_tags_from_parts(proxies_opt.as_ref(), section_selected);
    (proxies_opt, manually_selected, failover_bound)
}

/// Conservative pool reconciliation state machine with live selector & failover protection.
#[allow(clippy::too_many_arguments)]
pub fn plan_pool_reconciliation_with_protection(
    src: &OutboundSource,
    wan_ok: bool,
    current_slots: &[WarpSlotState],
    ranked_candidates: &[VerifiedCandidate],
    now_unix: i64,
    cooldown_secs: i64,
    force_bypass_cooldown: bool,
    manually_selected_tags: &HashSet<String>,
    failover_bound_tags: &HashSet<String>,
) -> (Vec<WarpSlotState>, ReconciliationPlan) {
    let target_count = effective_pool_count(src);
    let conservative = effective_conservative(src);
    let mut plan = ReconciliationPlan::default();

    let mut next_slots: Vec<WarpSlotState> = Vec::with_capacity(usize::from(target_count));
    for slot_idx in 1..=target_count {
        let tag = slot_tag(&src.id, slot_idx);
        let pin_from_src = src.warp_auto_pinned_slots.contains(&slot_idx);
        let mut s = current_slots
            .iter()
            .find(|x| x.slot == slot_idx)
            .cloned()
            .unwrap_or_else(|| WarpSlotState {
                slot: slot_idx,
                tag: tag.clone(),
                health: SlotHealthState::Empty,
                ..Default::default()
            });
        s.slot = slot_idx;
        s.tag = tag;
        s.pinned = s.pinned || pin_from_src;
        if s.endpoint.trim().is_empty() {
            s.health = SlotHealthState::Empty;
        }
        next_slots.push(s);
    }

    if current_slots.len() > usize::from(target_count) {
        plan.config_changed = true;
    }

    if !wan_ok {
        plan.aborted_reason = Some("wan_down".to_string());
        return (next_slots, plan);
    }

    if ranked_candidates.is_empty() {
        plan.aborted_reason = Some("no_qualifying_candidates".to_string());
        return (next_slots, plan);
    }

    for idx in 0..next_slots.len() {
        let (
            policy_ok,
            needs_fill,
            is_protected_working,
            is_unreachable,
            is_degraded_replaceable,
            cooldown_ok,
            can_opportunistic_swap,
            slot_latency_ms,
            slot_endpoint,
            slot_pinned,
            slot_num,
        ) = {
            let slot = &next_slots[idx];
            let policy_ok =
                slot.health != SlotHealthState::Empty && slot_matches_current_policy(src, slot);
            let needs_fill =
                slot.health == SlotHealthState::Empty || slot.endpoint.trim().is_empty();
            let is_unreachable =
                slot.health == SlotHealthState::Unreachable || slot.fail_streak >= 2;
            let is_degraded_replaceable = src.warp_auto_replace_degraded
                && slot.health == SlotHealthState::Degraded
                && slot.degraded_streak >= 2;
            let is_protected_working = !needs_fill
                && !is_unreachable
                && (manually_selected_tags.contains(&slot.tag)
                    || failover_bound_tags.contains(&slot.tag));
            let cooldown_ok = force_bypass_cooldown
                || slot.last_replaced_unix == 0
                || now_unix.saturating_sub(slot.last_replaced_unix) >= cooldown_secs;
            let can_opportunistic_swap = !conservative
                && slot.health == SlotHealthState::Healthy
                && !slot.pinned
                && !is_protected_working;
            (
                policy_ok,
                needs_fill,
                is_protected_working,
                is_unreachable,
                is_degraded_replaceable,
                cooldown_ok,
                can_opportunistic_swap,
                slot.latency_ms,
                slot.endpoint.clone(),
                slot.pinned,
                slot.slot,
            )
        };

        let should_replace = if needs_fill {
            true
        } else if slot_pinned || is_protected_working {
            false
        } else if !policy_ok {
            true
        } else if is_unreachable || is_degraded_replaceable {
            cooldown_ok
        } else if can_opportunistic_swap {
            ranked_candidates.first().is_some_and(|best| {
                best.latency_ms + 25 < slot_latency_ms && best.endpoint != slot_endpoint
            })
        } else {
            false
        };

        if !should_replace {
            if !needs_fill {
                plan.kept_healthy_slots.push(slot_num);
            }
            continue;
        }

        // Compute active sets from peer slots so stale/replaced hosts/ports are never double-counted.
        let mut used_endpoints = HashSet::new();
        let mut used_subnets = HashSet::new();
        let mut used_ports = HashSet::new();
        for (j, peer) in next_slots.iter().enumerate() {
            if j == idx || peer.health == SlotHealthState::Empty || peer.endpoint.is_empty() {
                continue;
            }
            used_endpoints.insert(peer.endpoint.clone());
            if !peer.host.is_empty() {
                used_subnets.insert(subnet_prefix_24(&peer.host));
            }
            if peer.port > 0 {
                used_ports.insert(peer.port);
            }
        }

        if let Some(cand) = pick_diverse_candidate(
            ranked_candidates,
            &used_endpoints,
            &used_subnets,
            &used_ports,
        ) {
            if !needs_fill && !is_unreachable && cand.endpoint == slot_endpoint && policy_ok {
                plan.kept_healthy_slots.push(slot_num);
                continue;
            }
            let slot = &mut next_slots[idx];
            slot.protocol = cand.protocol.clone();
            slot.endpoint = cand.endpoint.clone();
            slot.host = cand.host.clone();
            slot.port = cand.port;
            slot.sni = cand.sni.clone();
            slot.i1 = cand.i1.clone();
            slot.colo = cand.colo.clone();
            slot.colo_country = cand.colo_country.clone();
            slot.exit_country = cand.exit_country.clone();
            slot.latency_ms = cand.latency_ms;
            slot.jitter_ms = cand.jitter_ms;
            slot.loss_pct = cand.loss_pct;
            slot.data_ok = cand.data_ok;
            slot.data_bytes = cand.data_bytes;
            slot.youtube_ok = cand.youtube_ok;
            slot.discord_ok = cand.discord_ok;
            slot.telegram_ok = cand.telegram_ok;
            slot.custom_url_ok = cand.custom_url_ok;
            slot.service_evaluations = cand.service_evaluations.clone();
            slot.service_match_mode = cand.service_match_mode.clone();
            slot.service_and_matched = cand.service_and_matched;
            slot.service_any_matched = cand.service_any_matched;
            slot.health = SlotHealthState::Healthy;
            slot.fail_streak = 0;
            slot.degraded_streak = 0;
            slot.last_core_pid = 0;
            slot.last_dial_ok = 0;
            slot.last_dial_fail = 0;
            slot.last_verified_unix = cand.verified_unix.max(now_unix);
            slot.last_replaced_unix = now_unix;
            slot.last_error.clear();

            if needs_fill {
                plan.added_slots.push(slot_num);
            } else {
                plan.replaced_slots.push(slot_num);
            }
            plan.config_changed = true;
        }
    }

    (next_slots, plan)
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn plan_pool_reconciliation(
    src: &OutboundSource,
    wan_ok: bool,
    current_slots: &[WarpSlotState],
    ranked_candidates: &[VerifiedCandidate],
    now_unix: i64,
    cooldown_secs: i64,
    force_replace_degraded: bool,
) -> (Vec<WarpSlotState>, ReconciliationPlan) {
    plan_pool_reconciliation_with_protection(
        src,
        wan_ok,
        current_slots,
        ranked_candidates,
        now_unix,
        cooldown_secs,
        force_replace_degraded,
        &HashSet::new(),
        &HashSet::new(),
    )
}

pub(crate) fn strip_pem_armour(raw: &str) -> String {
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("-----"))
        .collect::<Vec<_>>()
        .join("")
}

pub fn slot_to_parsed_proxy_node_with_source(
    slot: &WarpSlotState,
    src: Option<&OutboundSource>,
) -> Option<ParsedProxyNode> {
    if slot.health == SlotHealthState::Empty || slot.endpoint.trim().is_empty() {
        return None;
    }
    let is_masque = is_masque_protocol(&slot.protocol);
    let mut outbound_json = if is_masque {
        let vhttp = if slot.protocol == "masque-h2" {
            "h2"
        } else {
            "h3"
        };
        let priv_b64 = strip_pem_armour(&slot.account.masque_private_key);
        let pub_b64 = strip_pem_armour(&slot.account.masque_peer_public_key);
        if priv_b64.is_empty() || pub_b64.is_empty() {
            return None;
        }
        let mut obj = Map::new();
        obj.insert("type".into(), json!("masque"));
        obj.insert("tag".into(), json!(slot.tag));
        obj.insert("server".into(), json!(slot.host));
        obj.insert("server_port".into(), json!(slot.port));
        obj.insert("profile".into(), json!("cloudflare"));
        obj.insert("vhttp".into(), json!(vhttp));
        obj.insert("private_key".into(), json!(priv_b64));
        obj.insert("public_key".into(), json!(pub_b64));
        let ip4 = if slot.account.masque_ipv4.contains('/') {
            slot.account.masque_ipv4.clone()
        } else if !slot.account.masque_ipv4.is_empty() {
            format!("{}/32", slot.account.masque_ipv4)
        } else {
            "172.16.0.2/32".to_string()
        };
        obj.insert("ip".into(), json!(ip4));
        if !slot.account.masque_ipv6.is_empty() {
            let ip6 = if slot.account.masque_ipv6.contains('/') {
                slot.account.masque_ipv6.clone()
            } else {
                format!("{}/128", slot.account.masque_ipv6)
            };
            obj.insert("ipv6".into(), json!(ip6));
        }
        obj.insert("mtu".into(), json!(WARP_AUTO_FIXED_MTU));
        let sni = if slot.sni.trim().is_empty() {
            DEFAULT_MASQUE_SNI
        } else {
            slot.sni.trim()
        };
        obj.insert("tls".into(), json!({ "enabled": true, "server_name": sni }));
        Value::Object(obj)
    } else {
        if slot.account.wg_private_key.is_empty() || slot.account.wg_peer_public_key.is_empty() {
            return None;
        }
        let ip4 = if slot.account.wg_ipv4.contains('/') {
            slot.account.wg_ipv4.clone()
        } else if !slot.account.wg_ipv4.is_empty() {
            format!("{}/32", slot.account.wg_ipv4)
        } else {
            "172.16.0.2/32".to_string()
        };
        let mut addrs = vec![ip4];
        if !slot.account.wg_ipv6.is_empty() {
            let ip6 = if slot.account.wg_ipv6.contains('/') {
                slot.account.wg_ipv6.clone()
            } else {
                format!("{}/128", slot.account.wg_ipv6)
            };
            addrs.push(ip6);
        }
        let mut obj = Map::new();
        obj.insert("type".into(), json!("wireguard"));
        obj.insert("tag".into(), json!(slot.tag));
        obj.insert("server".into(), json!(slot.host));
        obj.insert("server_port".into(), json!(slot.port));
        obj.insert("private_key".into(), json!(slot.account.wg_private_key));
        obj.insert(
            "peer_public_key".into(),
            json!(slot.account.wg_peer_public_key),
        );
        obj.insert("local_address".into(), json!(addrs));
        if slot.account.wg_reserved.len() == 3 {
            obj.insert("reserved".into(), json!(slot.account.wg_reserved));
        }
        obj.insert("mtu".into(), json!(WARP_AUTO_FIXED_MTU));
        if let Some(mut profile) = ResolvedWarpAutoAwgProfile::defaults_for_protocol(&slot.protocol)
        {
            if profile.is_awg31 && !slot.i1.trim().is_empty() {
                profile.i1 = slot.i1.trim().to_string();
            }
            profile.apply_to_outbound_json(&mut obj);
        }
        Value::Object(obj)
    };

    if let Some(source) = src
        && let Some(obj) = outbound_json.as_object_mut()
    {
        apply_runtime_transport_overrides(source, &slot.protocol, obj);
    }

    let country = if !slot.colo_country.is_empty() {
        slot.colo_country.clone()
    } else {
        slot.exit_country.clone()
    };

    Some(ParsedProxyNode {
        tag: slot.tag.clone(),
        protocol: slot.protocol.clone(),
        server: slot.host.clone(),
        server_port: slot.port,
        country,
        raw_uri: String::new(),
        outbound_json,
    })
}

#[cfg(test)]
pub fn slot_to_parsed_proxy_node(slot: &WarpSlotState) -> Option<ParsedProxyNode> {
    slot_to_parsed_proxy_node_with_source(slot, None)
}

pub fn materialize_cached_nodes_for_source(
    src: &OutboundSource,
    slots: &[WarpSlotState],
) -> Vec<ParsedProxyNode> {
    slots
        .iter()
        .filter_map(|s| slot_to_parsed_proxy_node_with_source(s, Some(src)))
        .collect()
}

#[cfg(test)]
pub fn materialize_cached_nodes(slots: &[WarpSlotState]) -> Vec<ParsedProxyNode> {
    slots.iter().filter_map(slot_to_parsed_proxy_node).collect()
}

pub fn hydrate_source_cached_nodes(src: &mut OutboundSource, sub_cache_dir: &Path) {
    let data_dir = sub_cache_dir.parent().unwrap_or(sub_cache_dir);
    let p = state_file_path(data_dir, &src.id);
    if let Some(st) = load_state_file(&p) {
        let nodes = materialize_cached_nodes_for_source(src, &st.slots);
        if !nodes.is_empty() {
            src.cached_nodes = nodes;
            if src.last_updated_unix == 0 {
                src.last_updated_unix = st.last_scan_unix;
            }
        }
    }
}

#[cfg(test)]
pub fn to_public_status(src: &OutboundSource, st: &WarpAutoStateFile) -> WarpAutoPublicStatus {
    to_public_status_with_protection(src, st, &HashSet::new(), &HashSet::new())
}

pub fn to_public_status_with_protection(
    src: &OutboundSource,
    st: &WarpAutoStateFile,
    manually_selected_tags: &HashSet<String>,
    failover_bound_tags: &HashSet<String>,
) -> WarpAutoPublicStatus {
    let scan_progress = get_scan_progress(&src.id);
    let services = normalize_service_ids(&src.warp_auto_services);
    let match_mode = normalize_match_mode(&src.warp_auto_match_mode);
    let now_unix = crate::store::unix_now_secs();
    let mut slots: Vec<WarpSlotPublicStatus> = st
        .slots
        .iter()
        .map(|s| {
            let compat = recompute_service_compatibility(
                &services,
                &match_mode,
                &s.service_evaluations,
                now_unix,
            );
            WarpSlotPublicStatus {
                slot: s.slot,
                tag: s.tag.clone(),
                protocol: s.protocol.clone(),
                endpoint: s.endpoint.clone(),
                colo: s.colo.clone(),
                colo_country: s.colo_country.clone(),
                exit_country: s.exit_country.clone(),
                latency_ms: s.latency_ms,
                jitter_ms: s.jitter_ms,
                loss_pct: s.loss_pct,
                data_ok: s.data_ok,
                data_bytes: s.data_bytes,
                youtube_ok: s.youtube_ok,
                discord_ok: s.discord_ok,
                telegram_ok: s.telegram_ok,
                custom_url_ok: s.custom_url_ok,
                service_evaluations: s.service_evaluations.clone(),
                service_and_matched: compat.and_matched,
                service_any_matched: compat.any_matched,
                health: s.health,
                fail_streak: s.fail_streak,
                pinned: s.pinned || src.warp_auto_pinned_slots.contains(&s.slot),
                manually_selected: manually_selected_tags.contains(&s.tag),
                failover_bound: failover_bound_tags.contains(&s.tag),
                last_verified_unix: s.last_verified_unix,
                last_replaced_unix: s.last_replaced_unix,
                last_error: s.last_error.clone(),
            }
        })
        .collect();
    slots.sort_by_key(|s| s.slot);
    let healthy_slots = slots
        .iter()
        .filter(|s| s.health == SlotHealthState::Healthy)
        .count();
    let degraded_slots = slots
        .iter()
        .filter(|s| s.health == SlotHealthState::Degraded)
        .count();
    let unreachable_slots = slots
        .iter()
        .filter(|s| s.health == SlotHealthState::Unreachable)
        .count();

    let resource_tier =
        super::service_discovery::ResourceTier::parse_or_auto(&src.warp_auto_resource_tier)
            .as_str()
            .to_string();
    let mut qualified_slots = 0usize;
    let mut partial_slots = 0usize;
    let mut stale_slots = 0usize;
    let mut untested_slots = 0usize;
    for s in &slots {
        if s.health == SlotHealthState::Empty || s.endpoint.trim().is_empty() {
            continue;
        }
        if services.is_empty() {
            if s.health == SlotHealthState::Healthy {
                qualified_slots += 1;
            }
            continue;
        }
        let compat = recompute_service_compatibility(
            &services,
            &match_mode,
            &s.service_evaluations,
            now_unix,
        );
        if s.health == SlotHealthState::Healthy && compat.matched {
            qualified_slots += 1;
        } else if compat.partial {
            partial_slots += 1;
        }
        if compat.has_stale {
            stale_slots += 1;
        }
        if compat.has_untested {
            untested_slots += 1;
        }
    }

    WarpAutoPublicStatus {
        source_id: src.id.clone(),
        name: if src.name.trim().is_empty() {
            src.id.clone()
        } else {
            src.name.clone()
        },
        enabled: src.enabled,
        protocol: WarpAutoProtocol::parse(&src.warp_auto_protocol)
            .as_str()
            .to_string(),
        target_count: effective_pool_count(src),
        interval_mins: effective_interval_mins(src),
        conservative: effective_conservative(src),
        replace_degraded: src.warp_auto_replace_degraded,
        scanner_mode: if src.warp_auto_scanner.trim().is_empty() {
            "auto".to_string()
        } else {
            src.warp_auto_scanner.trim().to_string()
        },
        scanner_used: st.scanner_used.clone(),
        scanner_installed: false,
        scanner_path: String::new(),
        scanner_version: String::new(),
        scanner_compatible: false,
        last_scan_unix: st.last_scan_unix,
        next_allowed_scan_unix: st.next_allowed_scan_unix,
        consecutive_scan_errors: st.consecutive_scan_errors,
        last_error: if scan_progress.running {
            String::new()
        } else {
            st.last_error.clone()
        },
        last_candidates_count: st.last_candidates_count,
        filtered_out_geo: st.filtered_out_geo,
        filtered_out_data: st.filtered_out_data,
        filtered_out_apps: st.filtered_out_apps,
        last_duration_ms: st.last_duration_ms,
        last_probes_sent: st.last_probes_sent,
        last_bytes_downloaded: st.last_bytes_downloaded,
        healthy_slots,
        degraded_slots,
        unreachable_slots,
        scan_progress,
        services,
        match_mode,
        resource_tier,
        qualified_slots,
        partial_slots,
        stale_slots,
        untested_slots,
        slots,
    }
}

pub(crate) fn apply_reset_scan_state(st: &mut WarpAutoStateFile) {
    st.last_error.clear();
    st.consecutive_scan_errors = 0;
    st.next_allowed_scan_unix = 0;
    st.last_scan_unix = 0;
    st.last_candidates_count = 0;
    st.filtered_out_geo = 0;
    st.filtered_out_data = 0;
    st.filtered_out_apps = 0;
    st.last_duration_ms = 0;
    st.last_probes_sent = 0;
    st.last_bytes_downloaded = 0;
    for slot in &mut st.slots {
        slot.service_evaluations.clear();
        slot.youtube_ok = None;
        slot.discord_ok = None;
        slot.telegram_ok = None;
        slot.custom_url_ok = None;
        slot.last_error.clear();
        slot.fail_streak = 0;
        slot.degraded_streak = 0;
    }
}

pub fn collect_all_public_statuses(
    state: &AppState,
    store: &RouterStoreData,
) -> Vec<WarpAutoPublicStatus> {
    let data_dir = data_dir_for_state(state);
    let manual_tags = collect_manually_selected_tags(None, store);
    store
        .outbound_sources
        .iter()
        .filter(|s| s.source_type == "warp_auto")
        .map(|src| {
            let p = state_file_path(&data_dir, &src.id);
            let st = load_state_file(&p).unwrap_or_else(|| WarpAutoStateFile {
                source_id: src.id.clone(),
                ..Default::default()
            });
            let failover_tags = collect_failover_bound_tags(store, &src.id);
            to_public_status_with_protection(src, &st, &manual_tags, &failover_tags)
        })
        .collect()
}
