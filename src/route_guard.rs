//! Preflight route shadowing, conflict detection, and bounded regression diff.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::config_gen::{PreparedSources, normalize_domain_ascii};
use crate::diagnostics::explain_route_static;
use crate::store::{
    RouterStoreData, RoutingSection, TrafficCondition, cidrs_overlap, parse_ipv4_cidr,
    parse_ipv6_cidr,
};

const MAX_INDEXED_DOMAINS: usize = 512;
const MAX_INDEXED_CIDRS: usize = 256;
const MAX_FINDINGS: usize = 32;
const MAX_DIFF_TARGETS: usize = 24;
const PROBE_UNLISTED_DOMAIN: &str = "unlisted-probe.example";
const PROBE_UNLISTED_IP: &str = "198.51.100.1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteGuardFinding {
    pub code: String,
    pub severity: String,
    pub section_id: String,
    pub shadowed_by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sample: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteRegressionDiff {
    pub target: String,
    pub before_section: String,
    pub before_outbound: String,
    pub after_section: String,
    pub after_outbound: String,
    pub undetermined: bool,
    pub reason: String,
}

#[derive(Clone)]
struct IndexedDomain<'a> {
    sec_idx: usize,
    sec_id: &'a str,
    target_class: &'a str,
    domain: String,
    is_full: bool,
}

#[derive(Clone)]
struct IndexedCidr<'a> {
    sec_idx: usize,
    sec_id: &'a str,
    target_class: &'a str,
    cidr: String,
}

fn is_non_route_section(sec: &RoutingSection) -> bool {
    let act = sec.action.trim();
    let conn = sec.connection_type.trim();
    act.eq_ignore_ascii_case("dns")
        || conn.eq_ignore_ascii_case("dns")
        || act.eq_ignore_ascii_case("hosts")
        || conn.eq_ignore_ascii_case("hosts")
}

fn is_bypass_or_block_section(sec: &RoutingSection) -> bool {
    let act = sec.action.trim();
    let conn = sec.connection_type.trim();
    act.eq_ignore_ascii_case("bypass")
        || act.eq_ignore_ascii_case("direct")
        || act.eq_ignore_ascii_case("block")
        || conn.eq_ignore_ascii_case("bypass")
        || conn.eq_ignore_ascii_case("direct")
        || conn.eq_ignore_ascii_case("block")
}

fn effective_section_target_class(sec: &RoutingSection, prepared: &PreparedSources) -> String {
    let act = sec.action.trim().to_ascii_lowercase();
    let conn = sec.connection_type.trim().to_ascii_lowercase();
    if act == "block" || conn == "block" {
        return "block".to_string();
    }
    if matches!(act.as_str(), "direct" | "bypass")
        || matches!(conn.as_str(), "direct" | "bypass" | "hosts")
    {
        return "direct".to_string();
    }
    if act == "desync" || conn == "desync" {
        if let Some(first_src) = sec.outbound_source_refs.first() {
            return format!("desync:{first_src}");
        }
        return "desync".to_string();
    }
    if !sec.output_interface.trim().is_empty() {
        return format!("interface:{}", sec.output_interface.trim());
    }
    if let Some(bref) = sec.balancer_refs.first() {
        return format!("balancer:{bref}");
    }
    if !sec.outbound_group_ref.trim().is_empty() {
        return format!("group:{}", sec.outbound_group_ref.trim());
    }
    if let Some(gref) = sec.outbound_group_refs.first() {
        return format!("group:{gref}");
    }
    if let Some(src_ref) = sec.outbound_source_refs.first() {
        let count = prepared.all_built.get(src_ref).map_or(0, Vec::len);
        return format!("source:{src_ref}({count})");
    }
    format!(
        "route:{}",
        if act.is_empty() {
            conn.as_str()
        } else {
            act.as_str()
        }
    )
}

fn condition_has_narrowing_scope<'a>(
    cond_id: &str,
    cond_by_id: &HashMap<&str, &'a TrafficCondition>,
    visited: &mut HashSet<&'a str>,
) -> bool {
    let Some(cond) = cond_by_id.get(cond_id).copied() else {
        return false;
    };
    if !cond.enabled || !visited.insert(cond.id.as_str()) {
        return false;
    }
    if cond.invert
        || !cond.client_ips.is_empty()
        || !cond.exclude_client_ips.is_empty()
        || !cond.source_macs.is_empty()
        || !cond.source_policies.is_empty()
        || !cond.source_inbounds.is_empty()
        || !cond.ports.is_empty()
        || !cond.source_ports.is_empty()
        || !cond.exclude_ports.is_empty()
        || !cond.l4_proto.trim().is_empty()
        || !cond.protocol.is_empty()
        || !cond.excluded_protocol.is_empty()
        || !cond.dscp.is_empty()
        || !cond.time_window.trim().is_empty()
        || !cond.fully_routed_ips.is_empty()
        || cond.condition_type.trim().eq_ignore_ascii_case("not")
        || !cond.expression.trim().is_empty()
    {
        return true;
    }
    // In an `all`/`and`/`composite` group, sibling child conditions narrow the match set.
    let ctype = cond.condition_type.trim().to_ascii_lowercase();
    if matches!(ctype.as_str(), "all" | "and" | "composite") && cond.children.len() > 1 {
        return true;
    }
    cond.children
        .iter()
        .any(|cid| condition_has_narrowing_scope(cid.as_str(), cond_by_id, visited))
}

fn section_has_client_or_port_scope(
    sec: &RoutingSection,
    cond_by_id: &HashMap<&str, &TrafficCondition>,
) -> bool {
    if !sec.source_ip_cidr.is_empty()
        || !sec.source_macs.is_empty()
        || !sec.source_policies.is_empty()
        || !sec.excluded_ips.is_empty()
        || !sec.exclude_ports.is_empty()
        || !sec.ports.is_empty()
        || !sec.source_ports.is_empty()
        || !sec.fully_routed_ips.is_empty()
        || !sec.source_inbounds.is_empty()
        || !sec.protocol.is_empty()
        || !sec.excluded_protocol.is_empty()
        || !sec.dscp.is_empty()
        || !sec.interfaces.is_empty()
    {
        return true;
    }
    let mut visited = HashSet::new();
    sec.condition_refs
        .iter()
        .any(|cid| condition_has_narrowing_scope(cid.as_str(), cond_by_id, &mut visited))
}

fn condition_has_target_exclusions<'a>(
    cond_id: &str,
    cond_by_id: &HashMap<&str, &'a TrafficCondition>,
    visited: &mut HashSet<&'a str>,
) -> bool {
    let Some(cond) = cond_by_id.get(cond_id).copied() else {
        return false;
    };
    if !cond.enabled || cond.invert || !visited.insert(cond.id.as_str()) {
        return false;
    }
    if !cond.exclude_domains.is_empty() || !cond.exclude_subnets.is_empty() {
        return true;
    }
    cond.children
        .iter()
        .any(|cid| condition_has_target_exclusions(cid.as_str(), cond_by_id, visited))
}

fn section_has_target_exclusions(
    sec: &RoutingSection,
    cond_by_id: &HashMap<&str, &TrafficCondition>,
) -> bool {
    if !sec.exclude_domains.is_empty() || !sec.exclude_subnets.is_empty() {
        return true;
    }
    let mut visited = HashSet::new();
    sec.condition_refs
        .iter()
        .any(|cid| condition_has_target_exclusions(cid.as_str(), cond_by_id, &mut visited))
}

fn normalize_domain_rule(raw: &str) -> Option<(String, bool)> {
    let clean = raw.split('#').next().unwrap_or("").trim();
    if clean.is_empty() || clean.starts_with("//") {
        return None;
    }
    let lc = clean.to_ascii_lowercase();
    if lc.starts_with("keyword:")
        || lc.starts_with("domain_keyword:")
        || lc.starts_with("regex:")
        || lc.starts_with("domain_regex:")
    {
        return None;
    }
    let (body, is_full) = if let Some(rest) = lc.strip_prefix("full:") {
        (rest.trim(), true)
    } else if let Some(rest) = lc
        .strip_prefix("domain_suffix:")
        .or_else(|| lc.strip_prefix("domain:"))
    {
        (rest.trim(), false)
    } else {
        (lc.as_str(), false)
    };
    let norm = normalize_domain_ascii(body.trim_start_matches("*.").trim_start_matches('.'));
    (!norm.is_empty()).then_some((norm, is_full))
}

fn earlier_domain_shadows_later(earlier_dom: &str, earlier_full: bool, later_dom: &str) -> bool {
    if earlier_dom == later_dom {
        return true;
    }
    !earlier_full
        && later_dom.len() > earlier_dom.len()
        && later_dom.ends_with(earlier_dom)
        && later_dom.as_bytes()[later_dom.len() - earlier_dom.len() - 1] == b'.'
}

fn earlier_cidr_shadows_later(earlier: &str, later: &str) -> bool {
    if !cidrs_overlap(earlier, later) {
        return false;
    }
    if let (Some((_, epfx)), Some((_, lpfx))) = (parse_ipv4_cidr(earlier), parse_ipv4_cidr(later)) {
        return epfx <= lpfx;
    }
    if let (Some((_, epfx)), Some((_, lpfx))) = (parse_ipv6_cidr(earlier), parse_ipv6_cidr(later)) {
        return epfx <= lpfx;
    }
    false
}

fn collect_condition_rules<'a>(
    cond_id: &str,
    cond_by_id: &HashMap<&str, &'a TrafficCondition>,
    visited: &mut HashSet<&'a str>,
    domains_out: &mut Vec<(String, bool)>,
    cidrs_out: &mut Vec<String>,
) {
    let Some(cond) = cond_by_id.get(cond_id).copied() else {
        return;
    };
    if !cond.enabled || cond.invert || !visited.insert(cond.id.as_str()) {
        return;
    }
    let ctype = cond.condition_type.trim().to_ascii_lowercase();
    if ctype == "not" {
        return;
    }
    for raw in cond.user_domains.iter().chain(cond.domains.iter()) {
        if let Some(d) = normalize_domain_rule(raw) {
            domains_out.push(d);
        }
    }
    for raw in &cond.user_subnets {
        let t = raw.trim();
        if parse_ipv4_cidr(t).is_some() || parse_ipv6_cidr(t).is_some() {
            cidrs_out.push(t.to_string());
        }
    }
    if matches!(ctype.as_str(), "all" | "any" | "composite" | "and" | "or")
        || !cond.children.is_empty()
    {
        for child_id in &cond.children {
            collect_condition_rules(
                child_id.as_str(),
                cond_by_id,
                visited,
                domains_out,
                cidrs_out,
            );
        }
    }
}

fn collect_explicit_section_rules<'a>(
    sec: &'a RoutingSection,
    cond_by_id: &HashMap<&str, &'a TrafficCondition>,
    domains_out: &mut Vec<(String, bool)>,
    cidrs_out: &mut Vec<String>,
) {
    for raw in sec.user_domains.iter().chain(sec.domains.iter()) {
        if let Some(d) = normalize_domain_rule(raw) {
            domains_out.push(d);
        }
    }
    for raw in &sec.user_subnets {
        let t = raw.trim();
        if parse_ipv4_cidr(t).is_some() || parse_ipv6_cidr(t).is_some() {
            cidrs_out.push(t.to_string());
        }
    }
    let mut visited = HashSet::new();
    for cref in &sec.condition_refs {
        collect_condition_rules(
            cref.as_str(),
            cond_by_id,
            &mut visited,
            domains_out,
            cidrs_out,
        );
    }
}

fn condition_excludes_domain<'a>(
    cond_id: &str,
    cond_by_id: &HashMap<&str, &'a TrafficCondition>,
    visited: &mut HashSet<&'a str>,
    dom: &str,
    later_is_full: bool,
) -> bool {
    let Some(cond) = cond_by_id.get(cond_id).copied() else {
        return false;
    };
    if !cond.enabled || cond.invert || !visited.insert(cond.id.as_str()) {
        return false;
    }
    if cond.exclude_domains.iter().any(|raw| {
        normalize_domain_rule(raw).is_some_and(|(ex, ex_is_full)| {
            (!ex_is_full || later_is_full) && earlier_domain_shadows_later(&ex, ex_is_full, dom)
        })
    }) {
        return true;
    }
    cond.children
        .iter()
        .any(|cid| condition_excludes_domain(cid.as_str(), cond_by_id, visited, dom, later_is_full))
}

fn section_excludes_domain(
    sec: &RoutingSection,
    cond_by_id: &HashMap<&str, &TrafficCondition>,
    dom: &str,
    later_is_full: bool,
) -> bool {
    if sec.exclude_domains.iter().any(|raw| {
        normalize_domain_rule(raw).is_some_and(|(ex, ex_is_full)| {
            (!ex_is_full || later_is_full) && earlier_domain_shadows_later(&ex, ex_is_full, dom)
        })
    }) {
        return true;
    }
    let mut visited = HashSet::new();
    sec.condition_refs.iter().any(|cid| {
        condition_excludes_domain(cid.as_str(), cond_by_id, &mut visited, dom, later_is_full)
    })
}

fn condition_excludes_cidr<'a>(
    cond_id: &str,
    cond_by_id: &HashMap<&str, &'a TrafficCondition>,
    visited: &mut HashSet<&'a str>,
    cidr: &str,
) -> bool {
    let Some(cond) = cond_by_id.get(cond_id).copied() else {
        return false;
    };
    if !cond.enabled || cond.invert || !visited.insert(cond.id.as_str()) {
        return false;
    }
    if cond
        .exclude_subnets
        .iter()
        .any(|ex| earlier_cidr_shadows_later(ex.trim(), cidr))
    {
        return true;
    }
    cond.children
        .iter()
        .any(|cid| condition_excludes_cidr(cid.as_str(), cond_by_id, visited, cidr))
}

fn section_excludes_cidr(
    sec: &RoutingSection,
    cond_by_id: &HashMap<&str, &TrafficCondition>,
    cidr: &str,
) -> bool {
    if sec
        .exclude_subnets
        .iter()
        .any(|ex| earlier_cidr_shadows_later(ex.trim(), cidr))
    {
        return true;
    }
    let mut visited = HashSet::new();
    sec.condition_refs
        .iter()
        .any(|cid| condition_excludes_cidr(cid.as_str(), cond_by_id, &mut visited, cidr))
}

fn push_finding(out: &mut Vec<RouteGuardFinding>, finding: RouteGuardFinding) {
    if out.len() < MAX_FINDINGS && !out.contains(&finding) {
        out.push(finding);
    }
}

/// Inspect enabled sections (mirroring `config_gen` bypass/block hoisting plus raw order hints)
/// for shadowing and route conflicts without running any extra `tachyon-core` compilation.
pub fn analyze_route_guard(
    candidate: &RouterStoreData,
    prepared: &PreparedSources,
) -> Vec<RouteGuardFinding> {
    let mut findings = Vec::new();
    let cond_by_id: HashMap<&str, &TrafficCondition> = candidate
        .conditions
        .iter()
        .filter(|c| c.enabled)
        .map(|c| (c.id.as_str(), c))
        .collect();

    let enabled_sections: Vec<&RoutingSection> = candidate
        .sections
        .iter()
        .filter(|s| s.enabled && !is_non_route_section(s))
        .collect();

    // Flag raw section ordering where bypass/direct/block sits after a non-bypass/non-block
    // unconditional catch-all: `config_gen` hoists it before the catch-all in generated core
    // config, whereas raw top-to-bottom UI/explainer order shows the catch-all first.
    let first_raw_tunnel_catchall_idx = enabled_sections.iter().position(|s| {
        !is_bypass_or_block_section(s)
            && s.match_all
            && !section_has_client_or_port_scope(s, &cond_by_id)
            && !section_has_target_exclusions(s, &cond_by_id)
    });
    if let Some(catchall_idx) = first_raw_tunnel_catchall_idx {
        let catchall_sec = enabled_sections[catchall_idx];
        for sec in &enabled_sections[catchall_idx + 1..] {
            if findings.len() >= MAX_FINDINGS {
                break;
            }
            if is_bypass_or_block_section(sec) {
                push_finding(
                    &mut findings,
                    RouteGuardFinding {
                        code: "section_order_after_catchall".to_string(),
                        severity: "warning".to_string(),
                        section_id: sec.id.clone(),
                        shadowed_by: catchall_sec.id.clone(),
                        sample: "hoisted_by_config_gen".to_string(),
                        message: format!(
                            "Section '{}' sits below catch-all '{}' in raw section order; config generator hoists bypass/direct/block sections above catch-all, but move it above '{}' to match display and explainer order",
                            sec.id, catchall_sec.id, catchall_sec.id
                        ),
                    },
                );
            }
        }
    }

    // Mirror `config_gen.rs` section hoisting for precedence analysis:
    // later bypass/direct/block sections are evaluated before the first tunnel catch-all.
    let first_cg_catchall_idx = enabled_sections
        .iter()
        .position(|s| !is_bypass_or_block_section(s) && s.match_all);
    let ordered_sections: Vec<&RoutingSection> = if let Some(catchall_idx) = first_cg_catchall_idx {
        let mut reordered = Vec::with_capacity(enabled_sections.len());
        reordered.extend_from_slice(&enabled_sections[..catchall_idx]);
        for s in &enabled_sections[catchall_idx + 1..] {
            if is_bypass_or_block_section(s) {
                reordered.push(*s);
            }
        }
        reordered.push(enabled_sections[catchall_idx]);
        for s in &enabled_sections[catchall_idx + 1..] {
            if !is_bypass_or_block_section(s) {
                reordered.push(*s);
            }
        }
        reordered
    } else {
        enabled_sections
    };

    let target_classes: Vec<String> = ordered_sections
        .iter()
        .map(|sec| effective_section_target_class(sec, prepared))
        .collect();

    let mut first_unconditional_match_all: Option<(&str, &str)> = None;
    let mut indexed_domains: Vec<IndexedDomain<'_>> = Vec::new();
    let mut indexed_cidrs: Vec<IndexedCidr<'_>> = Vec::new();
    let mut seen_pair_warnings: HashSet<(&str, &str, &'static str)> = HashSet::new();

    for (sec_idx, sec) in ordered_sections.iter().enumerate() {
        if findings.len() >= MAX_FINDINGS {
            break;
        }
        let cur_class = target_classes[sec_idx].as_str();
        let cur_scoped = section_has_client_or_port_scope(sec, &cond_by_id);

        if let Some((prev_id, prev_class)) = first_unconditional_match_all
            && !sec.ignore_order_conflicts
        {
            let msg = format!(
                "Section '{}' is placed after unconditional match_all section '{}' and is unreachable",
                sec.id, prev_id
            );
            push_finding(
                &mut findings,
                RouteGuardFinding {
                    code: "match_all_shadow".to_string(),
                    severity: "warning".to_string(),
                    section_id: sec.id.clone(),
                    shadowed_by: prev_id.to_string(),
                    sample: "match_all".to_string(),
                    message: msg,
                },
            );
            if prev_class != cur_class && !cur_scoped {
                push_finding(
                    &mut findings,
                    RouteGuardFinding {
                        code: "unreachable_section".to_string(),
                        severity: "warning".to_string(),
                        section_id: sec.id.clone(),
                        shadowed_by: prev_id.to_string(),
                        sample: String::new(),
                        message: format!(
                            "Section '{}' target ({cur_class}) cannot trigger below catch-all section '{}' ({prev_class})",
                            sec.id, prev_id
                        ),
                    },
                );
            }
        }

        let mut sec_domains = Vec::new();
        let mut sec_cidrs = Vec::new();
        collect_explicit_section_rules(sec, &cond_by_id, &mut sec_domains, &mut sec_cidrs);

        for (dom, is_full) in &sec_domains {
            if !sec.ignore_order_conflicts
                && let Some(prev) = indexed_domains.iter().find(|prev| {
                    prev.target_class != cur_class
                        && earlier_domain_shadows_later(&prev.domain, prev.is_full, dom)
                        && !section_excludes_domain(
                            ordered_sections[prev.sec_idx],
                            &cond_by_id,
                            dom,
                            *is_full,
                        )
                        && !section_has_client_or_port_scope(
                            ordered_sections[prev.sec_idx],
                            &cond_by_id,
                        )
                })
                && seen_pair_warnings.insert((prev.sec_id, sec.id.as_str(), "domain"))
            {
                push_finding(
                    &mut findings,
                    RouteGuardFinding {
                        code: "domain_conflict".to_string(),
                        severity: "warning".to_string(),
                        section_id: sec.id.clone(),
                        shadowed_by: prev.sec_id.to_string(),
                        sample: dom.clone(),
                        message: format!(
                            "Domain rule '{dom}' in section '{}' ({cur_class}) is shadowed by earlier section '{}' ({}, rule '{}')",
                            sec.id, prev.sec_id, prev.target_class, prev.domain
                        ),
                    },
                );
            }
            if indexed_domains.len() < MAX_INDEXED_DOMAINS {
                indexed_domains.push(IndexedDomain {
                    sec_idx,
                    sec_id: sec.id.as_str(),
                    target_class: cur_class,
                    domain: dom.clone(),
                    is_full: *is_full,
                });
            }
        }

        for cidr in &sec_cidrs {
            if !sec.ignore_order_conflicts
                && let Some(prev) = indexed_cidrs.iter().find(|prev| {
                    prev.target_class != cur_class
                        && earlier_cidr_shadows_later(&prev.cidr, cidr)
                        && !section_excludes_cidr(ordered_sections[prev.sec_idx], &cond_by_id, cidr)
                        && !section_has_client_or_port_scope(
                            ordered_sections[prev.sec_idx],
                            &cond_by_id,
                        )
                })
                && seen_pair_warnings.insert((prev.sec_id, sec.id.as_str(), "cidr"))
            {
                push_finding(
                    &mut findings,
                    RouteGuardFinding {
                        code: "cidr_conflict".to_string(),
                        severity: "warning".to_string(),
                        section_id: sec.id.clone(),
                        shadowed_by: prev.sec_id.to_string(),
                        sample: cidr.clone(),
                        message: format!(
                            "CIDR rule '{cidr}' in section '{}' ({cur_class}) overlaps earlier section '{}' ({}, CIDR '{}')",
                            sec.id, prev.sec_id, prev.target_class, prev.cidr
                        ),
                    },
                );
            }
            if indexed_cidrs.len() < MAX_INDEXED_CIDRS {
                indexed_cidrs.push(IndexedCidr {
                    sec_idx,
                    sec_id: sec.id.as_str(),
                    target_class: cur_class,
                    cidr: cidr.clone(),
                });
            }
        }

        if first_unconditional_match_all.is_none()
            && sec.match_all
            && !cur_scoped
            && !section_has_target_exclusions(sec, &cond_by_id)
        {
            first_unconditional_match_all = Some((sec.id.as_str(), cur_class));
        }
    }

    findings
}

fn sample_ip_from_cidr(raw_cidr: &str) -> Option<String> {
    let trimmed = raw_cidr.trim();
    if let Some((net, mask)) = parse_ipv4_cidr(trimmed) {
        let host = if mask >= 32 {
            net
        } else {
            net.saturating_add(1)
        };
        let addr = std::net::Ipv4Addr::from(host);
        return Some(addr.to_string());
    }
    if let Some((net, mask)) = parse_ipv6_cidr(trimmed) {
        let host = if mask >= 128 {
            net
        } else {
            net.saturating_add(1)
        };
        let addr = std::net::Ipv6Addr::from(host);
        return Some(addr.to_string());
    }
    None
}

fn push_target_unique(t: String, targets: &mut Vec<String>, seen: &mut HashSet<String>) {
    if targets.len() < MAX_DIFF_TARGETS && !t.is_empty() && seen.insert(t.clone()) {
        targets.push(t);
    }
}

fn collect_store_section_queues(store: &RouterStoreData) -> Vec<Vec<String>> {
    let cond_by_id: HashMap<&str, &TrafficCondition> = store
        .conditions
        .iter()
        .filter(|c| c.enabled)
        .map(|c| (c.id.as_str(), c))
        .collect();
    store
        .sections
        .iter()
        .filter(|s| s.enabled)
        .map(|sec| {
            let mut domains = Vec::new();
            let mut cidrs = Vec::new();
            collect_explicit_section_rules(sec, &cond_by_id, &mut domains, &mut cidrs);
            let mut q = Vec::new();
            for (d, _) in domains {
                q.push(d);
            }
            for c in cidrs {
                if let Some(ip) = sample_ip_from_cidr(&c) {
                    q.push(ip);
                }
            }
            q
        })
        .filter(|q| !q.is_empty())
        .collect()
}

fn store_external_list_flags(store: &RouterStoreData) -> (bool, bool) {
    let has_domain_ext = store.sections.iter().any(|sec| {
        sec.enabled
            && (!sec.geosite_codes.is_empty()
                || !sec.community_lists.is_empty()
                || !sec.rule_set_urls.is_empty()
                || !sec.rule_set_with_subnets.is_empty()
                || !sec.domain_ip_lists.is_empty())
    }) || store.conditions.iter().any(|c| {
        c.enabled
            && (!c.geosite_codes.is_empty()
                || !c.community_lists.is_empty()
                || !c.rule_set.is_empty()
                || !c.rule_set_with_subnets.is_empty()
                || !c.domain_ip_lists.is_empty()
                || !c.remote_domain_lists.is_empty())
    });

    let has_ip_ext = store.sections.iter().any(|sec| {
        sec.enabled
            && (!sec.geoip_codes.is_empty()
                || !sec.asn_list.is_empty()
                || !sec.rule_set_urls.is_empty()
                || !sec.rule_set_with_subnets.is_empty()
                || !sec.domain_ip_lists.is_empty())
    }) || store.conditions.iter().any(|c| {
        c.enabled
            && (!c.geoip_codes.is_empty()
                || !c.asn_list.is_empty()
                || !c.rule_set.is_empty()
                || !c.rule_set_with_subnets.is_empty()
                || !c.domain_ip_lists.is_empty()
                || !c.remote_subnet_lists.is_empty())
    });

    (has_domain_ext, has_ip_ext)
}

fn collect_regression_probe_targets(
    before: &RouterStoreData,
    after: &RouterStoreData,
) -> Vec<String> {
    let (b_dom_ext, b_ip_ext) = store_external_list_flags(before);
    let (a_dom_ext, a_ip_ext) = store_external_list_flags(after);
    let has_catchall_or_full_tunnel = [before, after].into_iter().any(|s| {
        s.settings
            .routing_strategy
            .trim()
            .eq_ignore_ascii_case("full_tunnel")
            || s.sections
                .iter()
                .any(|sec| sec.enabled && !is_non_route_section(sec) && sec.match_all)
    });
    let reserve_dom = b_dom_ext || a_dom_ext || has_catchall_or_full_tunnel;
    let reserve_ip = b_ip_ext || a_ip_ext || has_catchall_or_full_tunnel;
    let reserved_slots = usize::from(reserve_dom) + usize::from(reserve_ip);
    let explicit_budget = MAX_DIFF_TARGETS.saturating_sub(reserved_slots);

    let mut targets = Vec::new();
    let mut seen = HashSet::new();

    // Round-robin across enabled sections so one large rule block cannot starve downstream rules.
    let mut queues = collect_store_section_queues(before);
    queues.extend(collect_store_section_queues(after));
    let mut offsets = vec![0usize; queues.len()];
    while targets.len() < explicit_budget {
        let mut pushed_any = false;
        for (idx, q) in queues.iter().enumerate() {
            if targets.len() >= explicit_budget {
                break;
            }
            while offsets[idx] < q.len() {
                let candidate = q[offsets[idx]].clone();
                offsets[idx] += 1;
                if seen.insert(candidate.clone()) {
                    targets.push(candidate);
                    pushed_any = true;
                    break;
                }
            }
        }
        if !pushed_any {
            break;
        }
    }

    if reserve_dom {
        push_target_unique(PROBE_UNLISTED_DOMAIN.to_string(), &mut targets, &mut seen);
    }
    if reserve_ip {
        push_target_unique(PROBE_UNLISTED_IP.to_string(), &mut targets, &mut seen);
    }
    targets
}

fn store_has_unverified_offline_lists(store: &RouterStoreData, is_ip: bool) -> bool {
    let cond_ext = store.conditions.iter().any(|c| {
        c.enabled
            && (!c.remote_domain_lists.is_empty()
                || !c.remote_subnet_lists.is_empty()
                || !c.asn_list.is_empty()
                || (is_ip && !c.geoip_codes.is_empty()))
    });
    let sec_ext = store.sections.iter().any(|sec| {
        sec.enabled && (!sec.asn_list.is_empty() || (is_ip && !sec.geoip_codes.is_empty()))
    });
    cond_ext || sec_ext
}

/// Compare bounded pre-edit and candidate route resolution decisions using `explain_route_static`.
/// Preserves explicit `undetermined` status whenever external geo/ASN/ruleset state cannot be proved.
pub fn diff_route_regressions(
    before: &RouterStoreData,
    after: &RouterStoreData,
) -> Vec<RouteRegressionDiff> {
    let targets = collect_regression_probe_targets(before, after);
    let mut diffs = Vec::new();

    for target in targets {
        let is_ip = target.parse::<std::net::IpAddr>().is_ok();
        let b = explain_route_static(before, &target);
        let a = explain_route_static(after, &target);
        let before_unknown = b.matched_section_id == "unknown"
            || (b.matched_section_id == "final"
                && store_has_unverified_offline_lists(before, is_ip));
        let after_unknown = a.matched_section_id == "unknown"
            || (a.matched_section_id == "final"
                && store_has_unverified_offline_lists(after, is_ip));
        let changed = b.matched_section_id != a.matched_section_id
            || b.resolved_outbound != a.resolved_outbound
            || b.connection_type != a.connection_type;

        if changed || before_unknown || after_unknown {
            let undetermined = before_unknown || after_unknown;
            let reason = if after_unknown {
                if a.matched_section_id == "unknown" {
                    format!("undetermined after change: {}", a.matched_reason)
                } else {
                    "undetermined after change: external geoip/ASN/remote ruleset cannot be statically verified offline".to_string()
                }
            } else if before_unknown {
                if b.matched_section_id == "unknown" {
                    format!("undetermined before change: {}", b.matched_reason)
                } else {
                    "undetermined before change: external geoip/ASN/remote ruleset cannot be statically verified offline".to_string()
                }
            } else {
                format!(
                    "{} ({}) -> {} ({})",
                    b.resolved_outbound,
                    b.matched_section_id,
                    a.resolved_outbound,
                    a.matched_section_id
                )
            };
            diffs.push(RouteRegressionDiff {
                target,
                before_section: if before_unknown && b.matched_section_id == "final" {
                    "unknown".to_string()
                } else {
                    b.matched_section_id
                },
                before_outbound: b.resolved_outbound,
                after_section: if after_unknown && a.matched_section_id == "final" {
                    "unknown".to_string()
                } else {
                    a.matched_section_id
                },
                after_outbound: a.resolved_outbound,
                undetermined,
                reason,
            });
        }
    }

    diffs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{OutboundSource, RouterStoreData, RoutingSection, TrafficCondition};

    fn mk_proxy_section(id: &str, domains: Vec<&str>, subnets: Vec<&str>) -> RoutingSection {
        RoutingSection {
            id: id.to_string(),
            enabled: true,
            label: id.to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_vless".to_string()],
            domains: domains.into_iter().map(String::from).collect(),
            user_subnets: subnets.into_iter().map(String::from).collect(),
            ..Default::default()
        }
    }

    fn mk_direct_section(id: &str, domains: Vec<&str>, subnets: Vec<&str>) -> RoutingSection {
        RoutingSection {
            id: id.to_string(),
            enabled: true,
            label: id.to_string(),
            action: "direct".to_string(),
            connection_type: "direct".to_string(),
            domains: domains.into_iter().map(String::from).collect(),
            user_subnets: subnets.into_iter().map(String::from).collect(),
            ..Default::default()
        }
    }

    fn base_store(sections: Vec<RoutingSection>) -> RouterStoreData {
        let mut s = RouterStoreData::empty_base();
        s.outbound_sources.push(OutboundSource {
            id: "src_vless".to_string(),
            enabled: true,
            name: "VLESS".to_string(),
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@203.0.113.10:443?encryption=none#N1"
                    .to_string(),
            ],
            ..Default::default()
        });
        s.sections = sections;
        s
    }

    #[test]
    fn test_default_seeded_store_has_zero_route_guard_warnings() {
        let d = RouterStoreData::default();
        let prep = PreparedSources::build(&d);
        assert!(analyze_route_guard(&d, &prep).is_empty());
    }

    #[test]
    fn test_match_all_shadow_and_unreachable_detection() {
        let mut catch_all = mk_direct_section("sec_all", vec![], vec![]);
        catch_all.match_all = true;
        let blocked = RoutingSection {
            id: "sec_block".to_string(),
            enabled: true,
            label: "Block".to_string(),
            action: "block".to_string(),
            connection_type: "block".to_string(),
            domains: vec!["ads.example".to_string()],
            ..Default::default()
        };
        let store = base_store(vec![catch_all, blocked]);
        let prep = PreparedSources::build(&store);
        let findings = analyze_route_guard(&store, &prep);
        assert!(findings.iter().any(|f| f.code == "match_all_shadow"
            && f.section_id == "sec_block"
            && f.shadowed_by == "sec_all"));
        assert!(
            findings
                .iter()
                .any(|f| f.code == "unreachable_section" && f.section_id == "sec_block")
        );
    }

    #[test]
    fn test_bypass_after_proxy_catchall_warns_order_not_unreachable() {
        let mut proxy_all = mk_proxy_section("sec_proxy_all", vec![], vec![]);
        proxy_all.match_all = true;
        let bypass = mk_direct_section("sec_bypass", vec!["local.example"], vec![]);
        let second_proxy = mk_proxy_section("sec_proxy_extra", vec!["app.example"], vec![]);
        let store = base_store(vec![proxy_all, bypass, second_proxy]);
        let prep = PreparedSources::build(&store);
        let findings = analyze_route_guard(&store, &prep);
        assert!(
            findings
                .iter()
                .any(|f| f.code == "section_order_after_catchall" && f.section_id == "sec_bypass"),
            "bypass after tunnel match_all should emit ordering warning: {findings:?}"
        );
        assert!(
            !findings
                .iter()
                .any(|f| f.code == "unreachable_section" && f.section_id == "sec_bypass"),
            "config_gen hoists bypass above tunnel catch-all so bypass must not be called unreachable: {findings:?}"
        );
        assert!(
            findings
                .iter()
                .any(|f| f.code == "match_all_shadow" && f.section_id == "sec_proxy_extra"),
            "non-bypass section after proxy match_all must still report match_all_shadow: {findings:?}"
        );
    }

    #[test]
    fn test_hosts_and_dns_sections_excluded_and_scoped_sections_respect_bounds() {
        let hosts = RoutingSection {
            id: "sec_hosts".to_string(),
            enabled: true,
            label: "Hosts".to_string(),
            action: "hosts".to_string(),
            connection_type: "hosts".to_string(),
            domains: vec!["example.org".to_string()],
            ..Default::default()
        };
        let mut scoped_direct = mk_direct_section(
            "sec_direct_scoped",
            vec!["example.org"],
            vec!["198.51.100.0/24"],
        );
        scoped_direct.source_inbounds = vec!["tun-in".to_string()];
        let excluded_direct = RoutingSection {
            id: "sec_direct_excluded".to_string(),
            enabled: true,
            label: "DirectExcl".to_string(),
            action: "direct".to_string(),
            connection_type: "direct".to_string(),
            domains: vec!["example.org".to_string()],
            user_subnets: vec!["198.51.100.0/24".to_string()],
            exclude_domains: vec!["sub.example.org".to_string()],
            exclude_subnets: vec!["198.51.100.64/26".to_string()],
            ..Default::default()
        };
        let proxy = mk_proxy_section(
            "sec_proxy",
            vec!["sub.example.org"],
            vec!["198.51.100.64/26"],
        );
        let store = base_store(vec![hosts, scoped_direct, excluded_direct, proxy]);
        let prep = PreparedSources::build(&store);
        let findings = analyze_route_guard(&store, &prep);
        assert!(
            findings.is_empty(),
            "hosts, scoped, and explicitly excluded rules must not trigger false conflicts: {findings:?}"
        );
    }

    #[test]
    fn test_domain_and_cidr_conflict_detected_across_different_actions_and_clean_when_specific_first()
     {
        let bad = base_store(vec![
            mk_direct_section(
                "sec_direct_first",
                vec!["example.org"],
                vec!["198.51.100.0/24"],
            ),
            mk_proxy_section(
                "sec_proxy_second",
                vec!["sub.example.org"],
                vec!["198.51.100.64/26"],
            ),
        ]);
        let prep_bad = PreparedSources::build(&bad);
        let findings_bad = analyze_route_guard(&bad, &prep_bad);
        assert!(
            findings_bad
                .iter()
                .any(|f| f.code == "domain_conflict" && f.sample == "sub.example.org")
        );
        assert!(
            findings_bad
                .iter()
                .any(|f| f.code == "cidr_conflict" && f.sample == "198.51.100.64/26")
        );

        let good = base_store(vec![
            mk_proxy_section(
                "sec_proxy_first",
                vec!["sub.example.org"],
                vec!["198.51.100.64/26"],
            ),
            mk_direct_section(
                "sec_direct_second",
                vec!["example.org"],
                vec!["198.51.100.0/24"],
            ),
        ]);
        let prep_good = PreparedSources::build(&good);
        let findings_good = analyze_route_guard(&good, &prep_good);
        assert!(
            findings_good.is_empty(),
            "more-specific rule first should not falsely warn: {findings_good:?}"
        );
    }

    #[test]
    fn test_composite_condition_domains_detected_on_any_and_scoped_on_all() {
        let mut store = base_store(vec![
            RoutingSection {
                id: "sec_comp".to_string(),
                enabled: true,
                label: "CompDirect".to_string(),
                action: "direct".to_string(),
                connection_type: "direct".to_string(),
                condition_refs: vec!["cond_any".to_string()],
                ..Default::default()
            },
            mk_proxy_section("sec_proxy", vec!["sub.comp.example"], vec![]),
        ]);
        store.conditions.push(TrafficCondition {
            id: "cond_any".to_string(),
            enabled: true,
            name: "AnyGroup".to_string(),
            condition_type: "any".to_string(),
            children: vec!["cond_leaf".to_string()],
            ..Default::default()
        });
        store.conditions.push(TrafficCondition {
            id: "cond_leaf".to_string(),
            enabled: true,
            name: "LeafDom".to_string(),
            condition_type: "atomic".to_string(),
            user_domains: vec!["comp.example".to_string()],
            ..Default::default()
        });
        let prep = PreparedSources::build(&store);
        let findings = analyze_route_guard(&store, &prep);
        assert!(
            findings
                .iter()
                .any(|f| f.code == "domain_conflict" && f.section_id == "sec_proxy"),
            "composite `any` domain condition should surface domain_conflict: {findings:?}"
        );
    }

    #[test]
    fn test_diff_route_regressions_detects_shift_and_preserves_undetermined() {
        let before = base_store(vec![mk_proxy_section(
            "sec_proxy",
            vec!["app.example.com"],
            vec![],
        )]);
        let mut after = before.clone();
        after.sections.insert(
            0,
            mk_direct_section("sec_bypass", vec!["example.com"], vec![]),
        );

        let diffs = diff_route_regressions(&before, &after);
        assert!(
            diffs.iter().any(|d| d.target == "app.example.com"
                && !d.undetermined
                && d.before_section == "sec_proxy"
                && d.after_section == "sec_bypass"
                && d.after_outbound == "direct"),
            "expected proxy -> direct shift, got {diffs:?}"
        );

        let mut geo_after = base_store(vec![RoutingSection {
            id: "sec_geo".to_string(),
            enabled: true,
            label: "Geo".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_vless".to_string()],
            condition_refs: vec!["cond_geo".to_string()],
            ..Default::default()
        }]);
        geo_after.conditions.push(TrafficCondition {
            id: "cond_geo".to_string(),
            enabled: true,
            name: "UnloadedGeosite".to_string(),
            condition_type: "atomic".to_string(),
            rule_set: vec!["/nonexistent/rules/missing-geosite.srs".to_string()],
            ..Default::default()
        });
        let geo_diffs = diff_route_regressions(&before, &geo_after);
        assert!(
            geo_diffs
                .iter()
                .any(|d| d.undetermined && d.reason.contains("undetermined")),
            "expected explicit undetermined status for unreadable ruleset, got {geo_diffs:?}"
        );

        let mut asn_after = before.clone();
        asn_after.sections.push(RoutingSection {
            id: "sec_asn".to_string(),
            enabled: true,
            label: "ASN".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            asn_list: vec!["AS13335".to_string()],
            ..Default::default()
        });
        let asn_diffs = diff_route_regressions(&before, &asn_after);
        assert!(
            asn_diffs.iter().any(|d| d.undetermined),
            "expected explicit undetermined status when ASN list falls through to final, got {asn_diffs:?}"
        );

        let mut remote_after = before.clone();
        remote_after.sections.push(RoutingSection {
            id: "sec_remote".to_string(),
            enabled: true,
            label: "Remote".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            condition_refs: vec!["cond_remote".to_string()],
            ..Default::default()
        });
        remote_after.conditions.push(TrafficCondition {
            id: "cond_remote".to_string(),
            enabled: true,
            name: "RemoteList".to_string(),
            condition_type: "atomic".to_string(),
            remote_domain_lists: vec!["https://example.com/domains.txt".to_string()],
            ..Default::default()
        });
        let remote_diffs = diff_route_regressions(&before, &remote_after);
        assert!(
            remote_diffs.iter().any(|d| d.undetermined),
            "expected explicit undetermined status for remote_domain_lists, got {remote_diffs:?}"
        );
    }

    #[test]
    fn test_sample_ip_from_cidr_preserves_host_routes() {
        assert_eq!(
            sample_ip_from_cidr("203.0.113.42/32").as_deref(),
            Some("203.0.113.42")
        );
        assert_eq!(
            sample_ip_from_cidr("2001:db8::42/128").as_deref(),
            Some("2001:db8::42")
        );
        assert_eq!(
            sample_ip_from_cidr("198.51.100.0/24").as_deref(),
            Some("198.51.100.1")
        );
        assert_eq!(
            sample_ip_from_cidr("2001:db8:cafe::/48").as_deref(),
            Some("2001:db8:cafe::1")
        );
    }

    #[test]
    fn test_host_cidr_before_subnet_does_not_falsely_shadow_subnet() {
        let specific_host_first = base_store(vec![
            mk_proxy_section("sec_host", vec![], vec!["198.51.100.42/32"]),
            mk_direct_section("sec_net", vec![], vec!["198.51.100.0/24"]),
        ]);
        let prep = PreparedSources::build(&specific_host_first);
        let findings = analyze_route_guard(&specific_host_first, &prep);
        assert!(
            !findings.iter().any(|f| f.code == "cidr_conflict"),
            "host /32 before broader /24 must not warn as shadowing /24: {findings:?}"
        );
    }

    #[test]
    fn test_exclusions_only_exempt_excluded_targets_and_not_sibling_conflicts() {
        let mut store = base_store(vec![
            RoutingSection {
                id: "sec_direct_ex".to_string(),
                enabled: true,
                label: "DirectEx".to_string(),
                action: "direct".to_string(),
                connection_type: "direct".to_string(),
                domains: vec!["example.org".to_string()],
                user_subnets: vec!["198.51.100.0/24".to_string()],
                exclude_domains: vec![
                    "allowed.example.org".to_string(),
                    "full:exact.example.org".to_string(),
                ],
                exclude_subnets: vec!["198.51.100.128/25".to_string()],
                condition_refs: vec!["cond_ex".to_string()],
                ..Default::default()
            },
            mk_proxy_section(
                "sec_proxy_blocked",
                vec!["blocked.example.org", "exact.example.org"],
                vec!["198.51.100.0/25"],
            ),
            mk_proxy_section(
                "sec_proxy_allowed",
                vec!["allowed.example.org", "cond-allowed.example.org"],
                vec!["198.51.100.128/25"],
            ),
        ]);
        store.conditions.push(TrafficCondition {
            id: "cond_ex".to_string(),
            enabled: true,
            name: "CondExcl".to_string(),
            condition_type: "atomic".to_string(),
            exclude_domains: vec!["cond-allowed.example.org".to_string()],
            ..Default::default()
        });
        let prep = PreparedSources::build(&store);
        let findings = analyze_route_guard(&store, &prep);
        assert!(
            findings.iter().any(|f| f.code == "domain_conflict"
                && f.section_id == "sec_proxy_blocked"
                && f.sample == "blocked.example.org"),
            "unrelated exclude_domains must not suppress domain_conflict on non-excluded target: {findings:?}"
        );
        assert!(
            findings.iter().any(|f| f.code == "cidr_conflict"
                && f.section_id == "sec_proxy_blocked"
                && f.sample == "198.51.100.0/25"),
            "unrelated exclude_subnets must not suppress cidr_conflict on non-excluded subnet: {findings:?}"
        );
        assert!(
            !findings.iter().any(|f| f.section_id == "sec_proxy_allowed"),
            "explicitly excluded domain/subnet (direct or condition) must not warn: {findings:?}"
        );

        let full_excl_vs_suffix = base_store(vec![
            RoutingSection {
                id: "sec_dir_full_ex".to_string(),
                enabled: true,
                label: "DirectFullEx".to_string(),
                action: "direct".to_string(),
                connection_type: "direct".to_string(),
                domains: vec!["example.org".to_string()],
                exclude_domains: vec!["full:sub.example.org".to_string()],
                ..Default::default()
            },
            mk_proxy_section("sec_proxy_suffix", vec!["sub.example.org"], vec![]),
        ]);
        let prep_full_ex = PreparedSources::build(&full_excl_vs_suffix);
        let findings_full_ex = analyze_route_guard(&full_excl_vs_suffix, &prep_full_ex);
        assert!(
            findings_full_ex.iter().any(|f| f.code == "domain_conflict"
                && f.section_id == "sec_proxy_suffix"
                && f.sample == "sub.example.org"),
            "full: exclusion must not exempt a later suffix rule on subdomains: {findings_full_ex:?}"
        );
    }

    #[test]
    fn test_balancer_precedence_distinguishes_sections_sharing_outbound_source() {
        let mut s1 = mk_proxy_section("sec_bal_nl", vec!["example.net"], vec![]);
        s1.balancer_refs = vec!["bal_nl".to_string()];
        let mut s2 = mk_proxy_section("sec_bal_us", vec!["app.example.net"], vec![]);
        s2.balancer_refs = vec!["bal_us".to_string()];
        let store = base_store(vec![s1, s2]);
        let prep = PreparedSources::build(&store);
        let findings = analyze_route_guard(&store, &prep);
        assert!(
            findings.iter().any(|f| f.code == "domain_conflict"
                && f.section_id == "sec_bal_us"
                && f.shadowed_by == "sec_bal_nl"),
            "different balancers sharing source ref must be treated as distinct target classes: {findings:?}"
        );
    }

    #[test]
    fn test_diff_route_regressions_detects_match_all_and_full_tunnel_policy_shifts() {
        let before = base_store(vec![{
            let mut s = mk_proxy_section("sec_default", vec![], vec![]);
            s.match_all = true;
            s
        }]);
        let mut after_match_all = before.clone();
        after_match_all.sections[0].action = "direct".to_string();
        after_match_all.sections[0].connection_type = "direct".to_string();
        let diffs_ma = diff_route_regressions(&before, &after_match_all);
        assert!(
            diffs_ma.iter().any(|d| d.target == PROBE_UNLISTED_DOMAIN
                && !d.undetermined
                && d.after_outbound == "direct"),
            "expected match_all policy shift diff without explicit domains, got {diffs_ma:?}"
        );

        let before_ft = base_store(vec![mk_proxy_section(
            "sec_ft",
            vec!["only-foo.example"],
            vec![],
        )]);
        let mut after_ft = before_ft.clone();
        after_ft.settings.routing_strategy = "full_tunnel".to_string();
        let diffs_ft = diff_route_regressions(&before_ft, &after_ft);
        assert!(
            diffs_ft
                .iter()
                .any(|d| d.target == PROBE_UNLISTED_DOMAIN && d.after_section == "sec_ft"),
            "expected selective -> full_tunnel strategy diff without explicit domains, got {diffs_ft:?}"
        );
    }

    #[test]
    fn test_policy_scope_marks_narrowing() {
        let mut store = RouterStoreData::empty_base();
        store.conditions.push(TrafficCondition {
            id: "cond_policy".into(),
            enabled: true,
            condition_type: "atomic".into(),
            source_policies: vec!["Policy1".into()],
            ..Default::default()
        });
        let cond_by_id: HashMap<&str, &TrafficCondition> = store
            .conditions
            .iter()
            .map(|c| (c.id.as_str(), c))
            .collect();

        let mut visited = HashSet::new();
        assert!(
            condition_has_narrowing_scope("cond_policy", &cond_by_id, &mut visited),
            "source_policies alone must mark a condition as narrowing"
        );

        let sec = RoutingSection {
            id: "sec_policy".into(),
            enabled: true,
            source_policies: vec!["Policy1".into()],
            ..Default::default()
        };
        assert!(
            section_has_client_or_port_scope(&sec, &cond_by_id),
            "source_policies alone must mark a section as client/port-scoped"
        );
    }

    #[test]
    fn backup_section_with_ignore_order_conflicts_suppresses_shadow_warnings() {
        let make_domain_store = |ignore_backup: bool| {
            let mut store = RouterStoreData::empty_base();
            store.sections.push(RoutingSection {
                id: "sec_primary".into(),
                enabled: true,
                action: "bypass".into(),
                connection_type: "direct".into(),
                domains: vec!["example.com".into()],
                ..Default::default()
            });
            store.sections.push(RoutingSection {
                id: "sec_backup".into(),
                enabled: true,
                action: "connection".into(),
                connection_type: "proxy".into(),
                domains: vec!["example.com".into()],
                ignore_order_conflicts: ignore_backup,
                ..Default::default()
            });
            store
        };

        let store_domain_warn = make_domain_store(false);
        let findings_warn = analyze_route_guard(
            &store_domain_warn,
            &PreparedSources::build(&store_domain_warn),
        );
        assert!(
            findings_warn
                .iter()
                .any(|f| f.section_id == "sec_backup" && f.code == "domain_conflict"),
            "expected domain_conflict without ignore_order_conflicts: {findings_warn:?}"
        );

        let store_domain_ok = make_domain_store(true);
        let findings_ok =
            analyze_route_guard(&store_domain_ok, &PreparedSources::build(&store_domain_ok));
        assert!(
            findings_ok.iter().all(|f| f.section_id != "sec_backup"
                || !matches!(
                    f.code.as_str(),
                    "domain_conflict"
                        | "cidr_conflict"
                        | "match_all_shadow"
                        | "unreachable_section"
                )),
            "backup section with ignore_order_conflicts must suppress domain_conflict: {findings_ok:?}"
        );

        let make_catchall_store = |ignore_backup: bool| {
            let mut store = RouterStoreData::empty_base();
            store.sections.push(RoutingSection {
                id: "sec_catchall".into(),
                enabled: true,
                action: "connection".into(),
                connection_type: "proxy".into(),
                match_all: true,
                ..Default::default()
            });
            store.sections.push(RoutingSection {
                id: "sec_backup_catchall".into(),
                enabled: true,
                action: "connection".into(),
                connection_type: "proxy".into(),
                match_all: true,
                ignore_order_conflicts: ignore_backup,
                ..Default::default()
            });
            store
        };

        let store_ca_warn = make_catchall_store(false);
        let catchall_warn =
            analyze_route_guard(&store_ca_warn, &PreparedSources::build(&store_ca_warn));
        assert!(
            catchall_warn
                .iter()
                .any(|f| f.section_id == "sec_backup_catchall" && f.code == "match_all_shadow"),
            "expected match_all_shadow without ignore_order_conflicts: {catchall_warn:?}"
        );

        let store_ca_ok = make_catchall_store(true);
        let catchall_ok = analyze_route_guard(&store_ca_ok, &PreparedSources::build(&store_ca_ok));
        assert!(
            catchall_ok
                .iter()
                .all(|f| f.section_id != "sec_backup_catchall" || f.code != "match_all_shadow"),
            "backup catch-all with ignore_order_conflicts must suppress match_all_shadow: {catchall_ok:?}"
        );
    }
}
