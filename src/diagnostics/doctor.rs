use super::quick_fix::*;
use super::support_bundle::*;
use super::*;

/// Keep only fields consumed by Local Doctor and its firewall/DNS helpers.
/// Lists used solely through `is_empty()` are represented by one empty sentinel.
pub(super) fn build_doctor_store_snapshot(store: &RouterStoreData) -> (RouterStoreData, usize) {
    let settings = crate::store::GlobalSettings {
        lang: store.settings.lang.clone(),
        core_bin_path: store.settings.core_bin_path.clone(),
        core_config_path: store.settings.core_config_path.clone(),
        proxy_mode: store.settings.proxy_mode.clone(),
        smart_queue: store.settings.smart_queue,
        smart_detect: store.settings.smart_detect,
        smart_detect_mode: store.settings.smart_detect_mode.clone(),
        selective_tproxy: crate::net_stack::selective_tproxy_active(store),
        routing_strategy: store.settings.routing_strategy.clone(),
        bootstrap_dns_servers: if store.settings.bootstrap_dns_servers.is_empty() {
            Vec::new()
        } else {
            vec![String::new()]
        },
        fakeip_enabled: store.settings.fakeip_enabled,
        enable_watchdog: store.settings.enable_watchdog,
        dont_touch_dhcp: store.settings.dont_touch_dhcp,
        entware_dns_mode: store.settings.entware_dns_mode.clone(),
        entware_dns_port: store.settings.entware_dns_port,
        fakeip_inet4_range: store.settings.fakeip_inet4_range.clone(),
        fakeip_inet6_range: store.settings.fakeip_inet6_range.clone(),
        dns_type: store.settings.dns_type.clone(),
        dns_strategy: store.settings.dns_strategy.clone(),
        ipv6_mode: store.settings.ipv6_mode.clone(),
        ipv6_leak_guard: store.settings.ipv6_leak_guard,
        enable_ipv6: store.settings.enable_ipv6,
        tun_interface: store.settings.tun_interface.clone(),
        ..Default::default()
    };

    let needs_fakeip_matchers = |section: &crate::store::RoutingSection| {
        section.enabled
            && section.disable_fakeip
            && !matches!(
                section.action.trim().to_ascii_lowercase().as_str(),
                "dns" | "direct" | "bypass" | "block" | "reject" | "hosts"
            )
    };
    let condition_ids: HashSet<&str> = store
        .sections
        .iter()
        .filter(|section| needs_fakeip_matchers(section))
        .flat_map(|section| section.condition_refs.iter().map(String::as_str))
        .collect();
    let sections = store
        .sections
        .iter()
        .map(|section| {
            let include_matchers = needs_fakeip_matchers(section);
            crate::store::RoutingSection {
                id: section.id.clone(),
                enabled: section.enabled,
                match_all: section.match_all,
                label: section.label.clone(),
                action: section.action.clone(),
                connection_type: section.connection_type.clone(),
                disable_fakeip: section.disable_fakeip,
                condition_refs: if include_matchers {
                    section.condition_refs.clone()
                } else {
                    Vec::new()
                },
                domains: if include_matchers && !section.domains.is_empty() {
                    vec![String::new()]
                } else {
                    Vec::new()
                },
                community_lists: if include_matchers && !section.community_lists.is_empty() {
                    vec![String::new()]
                } else {
                    Vec::new()
                },
                rule_set_urls: if include_matchers && !section.rule_set_urls.is_empty() {
                    vec![String::new()]
                } else {
                    Vec::new()
                },
                active_selected_tag: section.active_selected_tag.clone(),
                ..Default::default()
            }
        })
        .collect();
    let conditions = store
        .conditions
        .iter()
        .filter(|condition| condition_ids.contains(condition.id.as_str()))
        .map(|condition| crate::store::TrafficCondition {
            id: condition.id.clone(),
            enabled: condition.enabled,
            domains: if condition.domains.is_empty() {
                Vec::new()
            } else {
                vec![String::new()]
            },
            user_domains: if condition.user_domains.is_empty() {
                Vec::new()
            } else {
                vec![String::new()]
            },
            community_lists: if condition.community_lists.is_empty() {
                Vec::new()
            } else {
                vec![String::new()]
            },
            remote_domain_lists: if condition.remote_domain_lists.is_empty() {
                Vec::new()
            } else {
                vec![String::new()]
            },
            ..Default::default()
        })
        .collect();
    let outbound_sources = store
        .outbound_sources
        .iter()
        .map(|source| crate::store::OutboundSource {
            id: source.id.clone(),
            enabled: source.enabled,
            name: source.name.clone(),
            source_type: source.source_type.clone(),
            proxy_links: if source.proxy_links.is_empty() {
                Vec::new()
            } else {
                vec![String::new()]
            },
            cached_nodes: if source.cached_nodes.is_empty() {
                Vec::new()
            } else {
                vec![Default::default()]
            },
            ..Default::default()
        })
        .collect();

    #[cfg(feature = "server-inbounds")]
    let servers = store
        .servers
        .iter()
        .map(|server| crate::store::InboundServer {
            id: server.id.clone(),
            enabled: server.enabled,
            label: server.label.clone(),
            country: server.country.clone(),
            protocol: server.protocol.clone(),
            listen: server.listen.clone(),
            listen_port: server.listen_port,
            listen_port_range: server.listen_port_range.clone(),
            public_host: server.public_host.clone(),
            public_port: server.public_port,
            open_firewall_port: server.open_firewall_port,
            behind_reverse_proxy: server.behind_reverse_proxy,
            routing_mode: server.routing_mode.clone(),
            routing_section: server.routing_section.clone(),
            security: server.security.clone(),
            vless_flow: server.vless_flow.clone(),
            transport: server.transport.clone(),
            transport_xhttp_mode: server.transport_xhttp_mode.clone(),
            isolate_lan_for_users: server.isolate_lan_for_users,
            clients_managed: server.clients_managed,
            ..Default::default()
        })
        .collect();
    #[cfg(not(feature = "server-inbounds"))]
    let servers = Vec::new();

    let balancers_count = store.balancers.len();
    let snapshot = RouterStoreData {
        settings,
        sections,
        conditions,
        outbound_sources,
        servers,
        ..RouterStoreData::empty_base()
    };
    (snapshot, balancers_count)
}

#[derive(Debug, Clone, Default)]
pub(super) struct QuicNodeAuditMeta {
    pub(super) tag: String,
    pub(super) protocol: String,
    pub(super) up_mbps: u64,
    pub(super) down_mbps: u64,
    pub(super) masque_mtu: u16,
}

#[derive(Debug, Clone, Default)]
pub(super) struct UrltestBalancerAuditMeta {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) check_interval: u32,
    pub(super) urltest_active_check_interval_secs: Option<u32>,
    pub(super) tolerance: u32,
    pub(super) compiled_tags: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct QuicConfigAuditSnapshot {
    pub(super) proxy_mode: String,
    pub(super) tun_mtu: u16,
    /// Active enabled outbound tag -> normalized protocol (`hysteria2`, `tuic`, `masque`, etc.).
    pub(super) node_protocols: HashMap<String, String>,
    /// Active Hysteria2 outbounds with `up_mbps` or `down_mbps` > 1000 Mbps.
    pub(super) excessive_brutal_nodes: Vec<QuicNodeAuditMeta>,
    /// Active MASQUE outbounds with MTU > 1420 or 1..1200.
    pub(super) bad_masque_mtu_nodes: Vec<QuicNodeAuditMeta>,
    /// Enabled `urltest` balancers whose resolved candidate pool includes QUIC/Hysteria2 nodes.
    pub(super) quic_urltest_balancers: Vec<UrltestBalancerAuditMeta>,
}

pub(super) fn is_quic_protocol(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "hysteria2" | "hy2" | "tuic" | "tuic5" | "masque"
    )
}

pub(super) fn normalize_proto_label(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "hy2" => "hysteria2".to_string(),
        "tuic5" => "tuic".to_string(),
        other => other.to_string(),
    }
}

pub(super) fn json_u64_flexible(val: Option<&Value>) -> Option<u64> {
    match val? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => {
            let digits = s
                .trim()
                .trim_end_matches(|c: char| !c.is_ascii_digit())
                .trim();
            (!digits.is_empty())
                .then(|| digits.parse::<u64>().ok())
                .flatten()
        }
        _ => None,
    }
}

pub(super) fn parse_probe_interval_secs(raw: &str) -> Option<u32> {
    let lc = raw.trim().to_ascii_lowercase();
    if lc.is_empty() {
        return None;
    }
    if let Some(ms_raw) = lc.strip_suffix("ms") {
        let ms: u64 = ms_raw.trim().parse().ok()?;
        return Some((ms / 1000).min(u32::MAX as u64) as u32);
    }
    if let Some(s_raw) = lc.strip_suffix('s') {
        return s_raw.trim().parse::<u32>().ok();
    }
    if let Some(m_raw) = lc.strip_suffix('m') {
        return m_raw
            .trim()
            .parse::<u32>()
            .ok()
            .map(|v| v.saturating_mul(60));
    }
    if let Some(h_raw) = lc.strip_suffix('h') {
        return h_raw
            .trim()
            .parse::<u32>()
            .ok()
            .map(|v| v.saturating_mul(3600));
    }
    if lc.bytes().all(|b| b.is_ascii_digit()) {
        return lc.parse::<u32>().ok();
    }
    None
}

pub(super) fn protocol_passes_filter(proto: &str, include: &[String], exclude: &[String]) -> bool {
    let norm = normalize_proto_label(proto);
    if exclude
        .iter()
        .any(|ex| normalize_proto_label(ex) == norm && !norm.is_empty())
    {
        return false;
    }
    if !include.is_empty()
        && !include
            .iter()
            .any(|inc| normalize_proto_label(inc) == norm && !norm.is_empty())
    {
        return false;
    }
    true
}

pub(super) fn inspect_outbound_json_quic_fields(
    obj: &Value,
    fallback_tag: &str,
    fallback_proto: &str,
    audit: &mut QuicConfigAuditSnapshot,
    source_nodes: &mut Vec<(String, String)>,
) {
    let raw_proto = obj
        .get("type")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(fallback_proto);
    let proto = normalize_proto_label(raw_proto);
    if proto.is_empty() {
        return;
    }
    let tag = obj
        .get("tag")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_tag)
        .to_string();
    if tag.is_empty() {
        return;
    }
    if audit.node_protocols.len() < 2048 {
        audit
            .node_protocols
            .entry(tag.clone())
            .or_insert_with(|| proto.clone());
    }
    if source_nodes.len() < 2048 {
        source_nodes.push((tag.clone(), proto.clone()));
    }
    if proto == "hysteria2" {
        let up_mbps = json_u64_flexible(obj.get("up_mbps")).unwrap_or(0);
        let down_mbps = json_u64_flexible(obj.get("down_mbps")).unwrap_or(0);
        if (up_mbps > 1000 || down_mbps > 1000)
            && audit.excessive_brutal_nodes.len() < 16
            && !audit.excessive_brutal_nodes.iter().any(|n| n.tag == tag)
        {
            audit.excessive_brutal_nodes.push(QuicNodeAuditMeta {
                tag,
                protocol: proto,
                up_mbps,
                down_mbps,
                masque_mtu: 0,
            });
        }
    } else if proto == "masque" {
        let mtu = json_u64_flexible(obj.get("mtu"))
            .and_then(|v| u16::try_from(v).ok())
            .unwrap_or(0);
        if (mtu > 1420 || (mtu > 0 && mtu < 1200))
            && audit.bad_masque_mtu_nodes.len() < 16
            && !audit.bad_masque_mtu_nodes.iter().any(|n| n.tag == tag)
        {
            audit.bad_masque_mtu_nodes.push(QuicNodeAuditMeta {
                tag,
                protocol: proto,
                up_mbps: 0,
                down_mbps: 0,
                masque_mtu: mtu,
            });
        }
    }
}

pub(super) fn extract_quic_config_audit_snapshot(
    store: &RouterStoreData,
) -> QuicConfigAuditSnapshot {
    let mut audit = QuicConfigAuditSnapshot {
        proxy_mode: store.settings.proxy_mode.clone(),
        tun_mtu: store.settings.tun_mtu,
        ..Default::default()
    };
    let mut nodes_by_source: HashMap<&str, Vec<(String, String)>> =
        HashMap::with_capacity(store.outbound_sources.len());

    for src in &store.outbound_sources {
        if !src.enabled {
            continue;
        }
        let mut src_nodes: Vec<(String, String)> = Vec::new();
        let st = src.source_type.trim().to_ascii_lowercase();
        if st == "masque" {
            if !src.masque_configs.is_empty() {
                for (idx, raw) in src.masque_configs.iter().take(64).enumerate() {
                    if let Ok(val) = serde_json::from_str::<Value>(raw.trim()) {
                        let fallback = if idx == 0 {
                            format!("masque-{}", src.id)
                        } else {
                            format!("masque-{}-{idx}", src.id)
                        };
                        inspect_outbound_json_quic_fields(
                            &val,
                            &fallback,
                            "masque",
                            &mut audit,
                            &mut src_nodes,
                        );
                    }
                }
            } else if !src.server.trim().is_empty() {
                let tag = format!("masque-{}", src.id);
                if audit.node_protocols.len() < 2048 {
                    audit
                        .node_protocols
                        .entry(tag.clone())
                        .or_insert_with(|| "masque".to_string());
                }
                src_nodes.push((tag.clone(), "masque".to_string()));
                if (src.masque_mtu > 1420 || (src.masque_mtu > 0 && src.masque_mtu < 1200))
                    && audit.bad_masque_mtu_nodes.len() < 16
                    && !audit.bad_masque_mtu_nodes.iter().any(|n| n.tag == tag)
                {
                    audit.bad_masque_mtu_nodes.push(QuicNodeAuditMeta {
                        tag,
                        protocol: "masque".to_string(),
                        up_mbps: 0,
                        down_mbps: 0,
                        masque_mtu: src.masque_mtu,
                    });
                }
            }
        } else if matches!(st.as_str(), "hysteria2" | "tuic") && !src.server.trim().is_empty() {
            let tag = format!("{st}-{}", src.id);
            if audit.node_protocols.len() < 2048 {
                audit
                    .node_protocols
                    .entry(tag.clone())
                    .or_insert_with(|| st.clone());
            }
            src_nodes.push((tag, st));
        }

        let mut seen_raw_uris: HashSet<&str> = HashSet::new();
        for node in &src.cached_nodes {
            let raw = node.raw_uri.trim();
            if !raw.is_empty() {
                seen_raw_uris.insert(raw);
            }
            let fallback_proto = normalize_proto_label(&node.protocol);
            inspect_outbound_json_quic_fields(
                &node.outbound_json,
                node.tag.trim(),
                &fallback_proto,
                &mut audit,
                &mut src_nodes,
            );
        }
        for (idx, link) in src.proxy_links.iter().enumerate() {
            let trimmed = link.trim();
            if trimmed.is_empty() || seen_raw_uris.contains(trimmed) {
                continue;
            }
            let lc = trimmed.to_ascii_lowercase();
            if (lc.starts_with("hysteria2://")
                || lc.starts_with("hy2://")
                || lc.starts_with("tuic://")
                || lc.starts_with("tuic5://")
                || lc.starts_with("masque://"))
                && let Some(node) = crate::config_gen::parse_proxy_uri(trimmed, idx)
            {
                let fallback_proto = normalize_proto_label(&node.protocol);
                inspect_outbound_json_quic_fields(
                    &node.outbound_json,
                    node.tag.trim(),
                    &fallback_proto,
                    &mut audit,
                    &mut src_nodes,
                );
            }
        }
        for (idx, raw_json) in src
            .outbound_jsons
            .iter()
            .chain((!src.custom_json.trim().is_empty()).then_some(&src.custom_json))
            .take(64)
            .enumerate()
        {
            let trimmed = raw_json.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
                let fallback_tag = if idx == 0 {
                    format!("custom-{}", src.id)
                } else {
                    format!("custom-{}-{idx}", src.id)
                };
                match parsed {
                    Value::Array(items) => {
                        for (sub_idx, item) in items.iter().take(64).enumerate() {
                            let sub_tag = format!("custom-{}-{idx}-{sub_idx}", src.id);
                            inspect_outbound_json_quic_fields(
                                item,
                                &sub_tag,
                                "",
                                &mut audit,
                                &mut src_nodes,
                            );
                        }
                    }
                    other => {
                        inspect_outbound_json_quic_fields(
                            &other,
                            &fallback_tag,
                            "",
                            &mut audit,
                            &mut src_nodes,
                        );
                    }
                }
            }
        }
        nodes_by_source.insert(src.id.as_str(), src_nodes);
    }

    // Expand merged subscription references (1-level/acyclic) so sections using merged subs inherit their nodes.
    let merged_refs: Vec<(&str, Vec<&str>)> = store
        .outbound_sources
        .iter()
        .filter(|s| {
            s.enabled && s.source_type == "subscription" && !s.merged_subscription_ids.is_empty()
        })
        .map(|s| {
            (
                s.id.as_str(),
                s.merged_subscription_ids
                    .iter()
                    .map(String::as_str)
                    .collect(),
            )
        })
        .collect();
    for (parent_id, child_ids) in merged_refs {
        let mut extra = Vec::new();
        for cid in child_ids {
            if let Some(child_nodes) = nodes_by_source.get(cid) {
                extra.extend(child_nodes.iter().cloned());
            }
        }
        if !extra.is_empty()
            && let Some(parent_nodes) = nodes_by_source.get_mut(parent_id)
        {
            parent_nodes.extend(extra);
        }
    }

    let group_map: HashMap<&str, &crate::store::OutboundGroup> = store
        .outbound_groups
        .iter()
        .filter(|g| g.enabled)
        .map(|g| (g.id.as_str(), g))
        .collect();
    let sec_map: HashMap<&str, &crate::store::RoutingSection> = store
        .sections
        .iter()
        .filter(|s| s.enabled)
        .map(|s| (s.id.as_str(), s))
        .collect();
    let bal_map: HashMap<&str, &crate::store::BalancerConfig> = store
        .balancers
        .iter()
        .filter(|b| b.enabled)
        .map(|b| (b.id.as_str(), b))
        .collect();

    let mut urltest_by_id: BTreeMap<String, UrltestBalancerAuditMeta> = BTreeMap::new();
    for sec in &store.sections {
        if !sec.enabled
            || sec.balancer_refs.is_empty()
            || matches!(
                sec.action.trim().to_ascii_lowercase().as_str(),
                "dns" | "direct" | "bypass" | "block" | "reject" | "hosts"
            )
        {
            continue;
        }
        let mut sec_nodes: Vec<(String, String)> = Vec::new();
        let push_source = |src_id: &str, nodes_out: &mut Vec<(String, String)>| {
            if let Some(list) = nodes_by_source.get(src_id) {
                nodes_out.extend(list.iter().cloned());
            }
        };
        for sid in &sec.outbound_source_refs {
            push_source(sid, &mut sec_nodes);
        }
        let mut group_ids: Vec<&str> = Vec::new();
        if !sec.outbound_group_ref.trim().is_empty() {
            group_ids.push(sec.outbound_group_ref.trim());
        }
        for gid in &sec.outbound_group_refs {
            if !gid.trim().is_empty() {
                group_ids.push(gid.trim());
            }
        }
        for gid in group_ids {
            if let Some(grp) = group_map.get(gid) {
                let mut grp_nodes = Vec::new();
                for sid in grp
                    .source_refs
                    .iter()
                    .chain(grp.primary_refs.iter())
                    .chain(grp.backup_refs.iter())
                {
                    push_source(sid, &mut grp_nodes);
                }
                grp_nodes.retain(|(_, proto)| {
                    protocol_passes_filter(proto, &grp.include_protocols, &grp.exclude_protocols)
                });
                sec_nodes.extend(grp_nodes);
            }
        }
        if sec_nodes.is_empty() {
            for child_id in &sec.section_refs {
                if let Some(child) = sec_map.get(child_id.as_str()) {
                    for sid in &child.outbound_source_refs {
                        push_source(sid, &mut sec_nodes);
                    }
                }
            }
        }
        sec_nodes.retain(|(_, proto)| {
            protocol_passes_filter(proto, &sec.include_protocols, &sec.exclude_protocols)
                && protocol_passes_filter(
                    proto,
                    &sec.section_include_protocols,
                    &sec.section_exclude_protocols,
                )
        });
        if sec_nodes.is_empty() {
            continue;
        }

        for bal_id in &sec.balancer_refs {
            let Some(bal) = bal_map.get(bal_id.as_str()) else {
                continue;
            };
            let btype = bal.balancer_type.trim().to_ascii_lowercase();
            let bmode = bal.mode.trim().to_ascii_lowercase();
            let is_selector = btype == "selector";
            let is_priority_only = (btype == "priority"
                || matches!(bmode.as_str(), "priority" | "failover"))
                && !bal.pick_fastest
                && !bal.switch_to_faster_same_priority;
            if is_selector || is_priority_only {
                continue;
            }
            let has_quic = sec_nodes.iter().any(|(tag, proto)| {
                is_quic_protocol(proto)
                    && protocol_passes_filter(proto, &bal.include_protocols, &bal.exclude_protocols)
                    && (bal.balancer_pool.is_empty()
                        || bal.balancer_pool.iter().any(|p| p.trim() == tag))
            });
            if !has_quic {
                continue;
            }
            let compiled_tag = format!("bal-{}-{}", sec.id, bal.id);
            let entry =
                urltest_by_id
                    .entry(bal.id.clone())
                    .or_insert_with(|| UrltestBalancerAuditMeta {
                        id: bal.id.clone(),
                        name: if bal.name.trim().is_empty() {
                            bal.id.clone()
                        } else {
                            bal.name.trim().to_string()
                        },
                        check_interval: bal.check_interval,
                        urltest_active_check_interval_secs: parse_probe_interval_secs(
                            &bal.urltest_active_check_interval,
                        ),
                        tolerance: bal.tolerance,
                        compiled_tags: Vec::new(),
                    });
            if !entry.compiled_tags.contains(&compiled_tag) {
                entry.compiled_tags.push(compiled_tag);
            }
        }
    }
    audit.quic_urltest_balancers = urltest_by_id.into_values().take(16).collect();
    audit
}

#[derive(Debug, Default)]
pub(super) struct CompiledUrltestAudit {
    pub(super) tag: String,
    pub(super) interval_secs: Option<u32>,
    pub(super) tolerance_ms: Option<u32>,
}

#[derive(Debug, Default)]
pub(super) struct CompiledQuicAudit {
    pub(super) compiled_kinds: HashMap<String, String>,
    pub(super) excessive_brutal: Vec<QuicNodeAuditMeta>,
    pub(super) bad_masque_mtu: Vec<QuicNodeAuditMeta>,
    pub(super) aggressive_urltests: Vec<CompiledUrltestAudit>,
}

pub(super) fn read_compiled_quic_audit(
    config_path: &str,
    store_node_protocols: &HashMap<String, String>,
) -> CompiledQuicAudit {
    let resolved = first_existing_runtime_core_config_path(config_path);
    let Ok(raw) = std::fs::read_to_string(&resolved) else {
        return CompiledQuicAudit::default();
    };
    let Some(config) = parse_core_config_doc(&raw) else {
        return CompiledQuicAudit::default();
    };
    let Some(outbounds) = config
        .get("outbounds")
        .or_else(|| config.get("upstreams"))
        .and_then(Value::as_array)
    else {
        return CompiledQuicAudit::default();
    };

    let mut out = CompiledQuicAudit::default();
    for ob in outbounds {
        let kind = normalize_proto_label(ob.get("type").and_then(Value::as_str).unwrap_or(""));
        let tag = ob
            .get("tag")
            .or_else(|| ob.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if tag.is_empty() || kind.is_empty() {
            continue;
        }
        if out.compiled_kinds.len() < 2048 {
            out.compiled_kinds.insert(tag.to_string(), kind.clone());
        }
        if kind == "hysteria2" {
            let up_mbps = json_u64_flexible(ob.get("up_mbps")).unwrap_or(0);
            let down_mbps = json_u64_flexible(ob.get("down_mbps")).unwrap_or(0);
            if (up_mbps > 1000 || down_mbps > 1000) && out.excessive_brutal.len() < 16 {
                out.excessive_brutal.push(QuicNodeAuditMeta {
                    tag: tag.to_string(),
                    protocol: kind,
                    up_mbps,
                    down_mbps,
                    masque_mtu: 0,
                });
            }
        } else if kind == "masque" {
            let mtu = json_u64_flexible(ob.get("mtu"))
                .and_then(|v| u16::try_from(v).ok())
                .unwrap_or(0);
            if (mtu > 1420 || (mtu > 0 && mtu < 1200)) && out.bad_masque_mtu.len() < 16 {
                out.bad_masque_mtu.push(QuicNodeAuditMeta {
                    tag: tag.to_string(),
                    protocol: kind,
                    up_mbps: 0,
                    down_mbps: 0,
                    masque_mtu: mtu,
                });
            }
        }
    }

    for ob in outbounds {
        let kind = ob.get("type").and_then(Value::as_str).unwrap_or("");
        if !kind.eq_ignore_ascii_case("urltest") {
            continue;
        }
        let mode = ob.get("mode").and_then(Value::as_str).unwrap_or("");
        if mode.eq_ignore_ascii_case("priority") {
            continue;
        }
        let Some(tag) = ob
            .get("tag")
            .or_else(|| ob.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let members: Vec<String> = ob
            .get("outbounds")
            .or_else(|| ob.get("members"))
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let has_quic = members.iter().any(|m| {
            out.compiled_kinds
                .get(m)
                .is_some_and(|k| is_quic_protocol(k))
                || store_node_protocols
                    .get(m)
                    .is_some_and(|k| is_quic_protocol(k))
        });
        if !has_quic {
            continue;
        }
        let interval_secs = ob
            .get("interval")
            .and_then(Value::as_str)
            .and_then(parse_probe_interval_secs);
        let tolerance_ms = ob
            .get("tolerance")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok());
        let aggressive_interval = interval_secs.is_some_and(|s| s < 30);
        let aggressive_tolerance = tolerance_ms.is_some_and(|t| t < 30);
        if (aggressive_interval || aggressive_tolerance) && out.aggressive_urltests.len() < 16 {
            out.aggressive_urltests.push(CompiledUrltestAudit {
                tag: tag.to_string(),
                interval_secs,
                tolerance_ms,
            });
        }
    }
    out
}

pub(super) struct OutboundHealthRow<'a> {
    pub(super) tag: &'a str,
    pub(super) kind: &'a str,
    pub(super) dial_ok: u64,
    pub(super) dial_fail: u64,
    pub(super) err_class: &'a str,
    pub(super) err_detail: &'a str,
    pub(super) wg_age_secs: Option<u64>,
}

pub(super) fn format_outbound_error_detail(
    err_class: &str,
    err_detail: &str,
    quic_audit: &QuicConfigAuditSnapshot,
    en: bool,
) -> String {
    if err_class == "quic_timeout" {
        let hint = if en {
            if quic_audit.proxy_mode == "tun" && quic_audit.tun_mtu > 1420 {
                format!(
                    "QUIC/UDP handshake timed out — check ISP UDP blocking/throttling, UDP path MTU/fragmentation (tun_mtu={}, try 1280-1400), and Hysteria2 Brutal up_mbps/down_mbps limits.",
                    quic_audit.tun_mtu
                )
            } else {
                "QUIC/UDP handshake timed out — check ISP UDP blocking/throttling, UDP path MTU/fragmentation (e.g. PPPoE 1492 or LTE; try 1280-1400), and Hysteria2 Brutal up_mbps/down_mbps limits.".to_string()
            }
        } else if quic_audit.proxy_mode == "tun" && quic_audit.tun_mtu > 1420 {
            format!(
                "Таймаут QUIC/UDP handshake — проверьте блокировку/шейпинг UDP провайдером, фрагментацию по MTU (tun_mtu={}, попробуйте 1280-1400) и лимиты up_mbps/down_mbps для Hysteria2.",
                quic_audit.tun_mtu
            )
        } else {
            "Таймаут QUIC/UDP handshake — проверьте блокировку/шейпинг UDP провайдером, фрагментацию по MTU (напр. PPPoE 1492 или LTE; попробуйте 1280-1400) и лимиты up_mbps/down_mbps для Hysteria2.".to_string()
        };
        return if err_detail.is_empty() {
            hint
        } else {
            format!("{err_detail}. {hint}")
        };
    }
    if err_detail.is_empty() {
        if en {
            "High dial failure ratio on this outbound.".to_string()
        } else {
            "Высокая доля отказов при установке соединения.".to_string()
        }
    } else {
        err_detail.to_string()
    }
}

pub(super) fn append_group_flapping_findings(
    findings: &mut Vec<DoctorFinding>,
    live: &DoctorLiveSnapshot,
    quic_audit: &QuicConfigAuditSnapshot,
    compiled_quic: &CompiledQuicAudit,
    group_membership: &BTreeMap<String, Vec<String>>,
    outbound_rows: &[OutboundHealthRow<'_>],
    en: bool,
) {
    let member_is_quic = |tag: &str| -> bool {
        compiled_quic
            .compiled_kinds
            .get(tag)
            .is_some_and(|k| is_quic_protocol(k))
            || quic_audit
                .node_protocols
                .get(tag)
                .is_some_and(|k| is_quic_protocol(k))
            || outbound_rows.iter().any(|r| {
                r.tag == tag && (is_quic_protocol(r.kind) || r.err_class == "quic_timeout")
            })
    };
    for (group, switches_10m, recent_targets) in &live.group_flaps {
        let has_quic_member = recent_targets.iter().any(|t| member_is_quic(t))
            || group_membership
                .get(group)
                .is_some_and(|members| members.iter().any(|m| member_is_quic(m)));
        let targets_str = if recent_targets.is_empty() {
            "-".to_string()
        } else {
            recent_targets.join(" -> ")
        };
        findings.push(DoctorFinding {
            id: format!("outbound_group_flapping_{group}"),
            severity: "warning".to_string(),
            subsystem: "outbounds".to_string(),
            title: if en {
                format!("Outbound group \"{group}\" is flapping ({switches_10m} switches in 10m)")
            } else {
                format!(
                    "Группа узлов «{group}» нестабильна ({switches_10m} переключений за 10 мин)"
                )
            },
            detail: if has_quic_member {
                if en {
                    format!(
                        "Group \"{group}\" switched {switches_10m} times in the last 10 minutes across [{targets_str}]. It includes QUIC/Hysteria2/TUIC/MASQUE members: check UDP stability/MTU, Brutal up_mbps/down_mbps limits, or increase urltest check_interval (>= 60s) and tolerance (>= 150ms)."
                    )
                } else {
                    format!(
                        "Группа «{group}» переключилась {switches_10m} раз за последние 10 минут ([{targets_str}]). В группе есть QUIC-узлы (Hysteria2/TUIC/MASQUE): проверьте стабильность UDP/MTU, лимиты up_mbps/down_mbps, либо увеличьте urltest check_interval (>= 60 с) и tolerance (>= 150 мс)."
                    )
                }
            } else if en {
                format!(
                    "Group \"{group}\" switched {switches_10m} times in the last 10 minutes across [{targets_str}]. Increase urltest check_interval (>= 60s) or latency tolerance (>= 150ms), or pin a stable node."
                )
            } else {
                format!(
                    "Группа «{group}» переключилась {switches_10m} раз за последние 10 минут ([{targets_str}]). Увеличьте интервал проверки urltest (>= 60 с) и допуск tolerance (>= 150 мс) или закрепите стабильный узел."
                )
            },
            evidence: json!({
                "group": group,
                "switches_10m": switches_10m,
                "recent_targets": recent_targets,
                "has_quic_member": has_quic_member,
            }),
            quick_fix_id: format!("stabilize_flapping_group:{group}"),
            quick_fix_label: if en {
                format!("Stabilize group \"{group}\"")
            } else {
                format!("Стабилизировать группу «{group}»")
            },
            ..Default::default()
        });
    }
}

pub(super) fn append_quic_config_audit_findings(
    findings: &mut Vec<DoctorFinding>,
    quic_audit: &QuicConfigAuditSnapshot,
    compiled_quic: &CompiledQuicAudit,
    en: bool,
) {
    let mut excessive_brutal = quic_audit.excessive_brutal_nodes.clone();
    for node in &compiled_quic.excessive_brutal {
        if excessive_brutal.len() < 16 && !excessive_brutal.iter().any(|n| n.tag == node.tag) {
            excessive_brutal.push(node.clone());
        }
    }
    if !excessive_brutal.is_empty() {
        let max_up = excessive_brutal
            .iter()
            .map(|n| n.up_mbps)
            .max()
            .unwrap_or(0);
        let max_down = excessive_brutal
            .iter()
            .map(|n| n.down_mbps)
            .max()
            .unwrap_or(0);
        let node_list: Vec<Value> = excessive_brutal
            .iter()
            .take(8)
            .map(|n| {
                json!({
                    "tag": n.tag,
                    "protocol": n.protocol,
                    "up_mbps": n.up_mbps,
                    "down_mbps": n.down_mbps,
                })
            })
            .collect();
        let tags_joined: Vec<&str> = excessive_brutal
            .iter()
            .take(5)
            .map(|n| n.tag.as_str())
            .collect();
        findings.push(DoctorFinding {
            id: "quic_hysteria2_brutal_rate".to_string(),
            severity: "warning".to_string(),
            subsystem: "outbounds".to_string(),
            title: if en {
                format!(
                    "Hysteria2 Brutal bandwidth exceeds 1000 Mbps ({} outbound(s))",
                    excessive_brutal.len()
                )
            } else {
                format!(
                    "Завышен лимит Hysteria2 Brutal (> 1000 Мбит/с) у {} узл.",
                    excessive_brutal.len()
                )
            },
            detail: if en {
                format!(
                    "Outbounds [{}] configure up_mbps/down_mbps > 1000 Mbps (peak {max_up}/{max_down} Mbps). Brutal CC transmits at the configured ceiling regardless of loss, overloading router UDP queues and triggering quic_timeout; set realistic WAN speeds.",
                    tags_joined.join(", ")
                )
            } else {
                format!(
                    "У узлов [{}] заданы up_mbps/down_mbps > 1000 Мбит/с (пик {max_up}/{max_down} Мбит/с). Алгоритм Brutal шлёт UDP на заданной скорости без учёта потерь, перегружая буферы роутера и вызывая quic_timeout; укажите реальную скорость канала.",
                    tags_joined.join(", ")
                )
            },
            evidence: json!({
                "count": excessive_brutal.len(),
                "max_up_mbps": max_up,
                "max_down_mbps": max_down,
                "nodes": node_list,
            }),
            quick_fix_id: "fix_quic_brutal_rate".to_string(),
            quick_fix_label: if en {
                "Clamp Brutal bandwidth".to_string()
            } else {
                "Ограничить лимиты Brutal".to_string()
            },
            ..Default::default()
        });
    }

    let mut bad_masque_mtu = quic_audit.bad_masque_mtu_nodes.clone();
    for node in &compiled_quic.bad_masque_mtu {
        if bad_masque_mtu.len() < 16 && !bad_masque_mtu.iter().any(|n| n.tag == node.tag) {
            bad_masque_mtu.push(node.clone());
        }
    }
    if !bad_masque_mtu.is_empty() {
        let tags_joined: Vec<&str> = bad_masque_mtu
            .iter()
            .take(5)
            .map(|n| n.tag.as_str())
            .collect();
        let node_list: Vec<Value> = bad_masque_mtu
            .iter()
            .take(8)
            .map(|n| json!({ "tag": n.tag, "mtu": n.masque_mtu }))
            .collect();
        findings.push(DoctorFinding {
            id: "quic_masque_mtu".to_string(),
            severity: "warning".to_string(),
            subsystem: "outbounds".to_string(),
            title: if en {
                format!(
                    "MASQUE MTU out of safe QUIC range ({} outbound(s))",
                    bad_masque_mtu.len()
                )
            } else {
                format!(
                    "MTU для MASQUE вне безопасного диапазона QUIC ({} узл.)",
                    bad_masque_mtu.len()
                )
            },
            detail: if en {
                format!(
                    "MASQUE outbounds [{}] have MTU outside 1200..=1420. Values > 1420 risk UDP fragmentation on PPPoE/LTE links, while < 1200 breaks QUIC packet minimum; use 1280-1400.",
                    tags_joined.join(", ")
                )
            } else {
                format!(
                    "Узлы MASQUE [{}] имеют MTU вне 1200..=1420. Значения > 1420 вызывают фрагментацию UDP на PPPoE/LTE, а < 1200 нарушают минимум QUIC; рекомендуется 1280-1400.",
                    tags_joined.join(", ")
                )
            },
            evidence: json!({
                "count": bad_masque_mtu.len(),
                "nodes": node_list,
            }),
            quick_fix_id: "fix_masque_mtu".to_string(),
            quick_fix_label: if en {
                "Normalize MASQUE MTU".to_string()
            } else {
                "Выровнять MTU MASQUE".to_string()
            },
            ..Default::default()
        });
    }

    let mut audited_compiled_urltests: HashSet<String> = HashSet::new();
    let mut urltest_findings_emitted = 0usize;
    for bal in &quic_audit.quic_urltest_balancers {
        for ct in &bal.compiled_tags {
            audited_compiled_urltests.insert(ct.clone());
        }
        let aggressive_check_interval = bal.check_interval > 0 && bal.check_interval < 30;
        let aggressive_active_interval = bal
            .urltest_active_check_interval_secs
            .is_some_and(|s| s < 30);
        let aggressive_tolerance = bal.tolerance < 30;
        if !(aggressive_check_interval || aggressive_active_interval || aggressive_tolerance) {
            continue;
        }
        if urltest_findings_emitted >= 8 {
            break;
        }
        urltest_findings_emitted += 1;
        let effective_interval = bal
            .urltest_active_check_interval_secs
            .filter(|&s| s < 30)
            .unwrap_or(bal.check_interval);
        findings.push(DoctorFinding {
            id: format!("quic_urltest_aggressive_{}", bal.id),
            severity: "warning".to_string(),
            subsystem: "outbounds".to_string(),
            title: if en {
                format!(
                    "Aggressive urltest settings on QUIC balancer \"{}\"",
                    bal.name
                )
            } else {
                format!(
                    "Агрессивный urltest на QUIC-балансировщике «{}»",
                    bal.name
                )
            },
            detail: if en {
                format!(
                    "Balancer \"{}\" includes QUIC/Hysteria2/TUIC/MASQUE nodes with check_interval={}s and tolerance={}ms. Tight intervals (< 30s) or tolerances (< 30ms) trigger unnecessary QUIC re-handshakes and flapping; use >= 60s and >= 150ms.",
                    bal.name, effective_interval, bal.tolerance
                )
            } else {
                format!(
                    "Балансировщик «{}» содержит QUIC-узлы при check_interval={} с и tolerance={} мс. Частые пробы (< 30 с) или узкий допуск (< 30 мс) вызывают переключения из-за UDP-джиттера; рекомендуется >= 60 с и >= 150 мс.",
                    bal.name, effective_interval, bal.tolerance
                )
            },
            evidence: json!({
                "balancer_id": bal.id,
                "balancer_name": bal.name,
                "check_interval_secs": bal.check_interval,
                "urltest_active_check_interval_secs": bal.urltest_active_check_interval_secs,
                "tolerance_ms": bal.tolerance,
            }),
            quick_fix_id: format!("fix_quic_urltest:{}", bal.id),
            quick_fix_label: if en {
                "Relax QUIC urltest".to_string()
            } else {
                "Смягчить QUIC urltest".to_string()
            },
            ..Default::default()
        });
    }
    for ut in &compiled_quic.aggressive_urltests {
        let tag = &ut.tag;
        let interval_secs = ut.interval_secs;
        let tolerance_ms = ut.tolerance_ms;
        if audited_compiled_urltests.contains(tag) || urltest_findings_emitted >= 8 {
            continue;
        }
        urltest_findings_emitted += 1;
        findings.push(DoctorFinding {
            id: format!("quic_urltest_aggressive_{tag}"),
            severity: "warning".to_string(),
            subsystem: "outbounds".to_string(),
            title: if en {
                format!("Aggressive urltest settings on QUIC group \"{tag}\"")
            } else {
                format!("Агрессивный urltest на QUIC-группе «{tag}»")
            },
            detail: if en {
                format!(
                    "Compiled urltest group \"{tag}\" includes QUIC/Hysteria2/TUIC/MASQUE nodes with tight probe settings (interval={}s, tolerance={}ms). Use >= 60s and >= 150ms to prevent UDP jitter flapping.",
                    interval_secs.unwrap_or(0),
                    tolerance_ms.unwrap_or(50)
                )
            } else {
                format!(
                    "Группа urltest «{tag}» содержит QUIC-узлы с агрессивными параметрами (interval={} с, tolerance={} мс). Рекомендуется >= 60 с и >= 150 мс.",
                    interval_secs.unwrap_or(0),
                    tolerance_ms.unwrap_or(50)
                )
            },
            evidence: json!({
                "group": tag,
                "interval_secs": interval_secs,
                "tolerance_ms": tolerance_ms,
            }),
            quick_fix_id: "fix_quic_urltest".to_string(),
            quick_fix_label: if en {
                "Relax QUIC urltest".to_string()
            } else {
                "Смягчить QUIC urltest".to_string()
            },
            ..Default::default()
        });
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct DoctorLiveSnapshot {
    pub(super) core_running: bool,
    pub(super) core_pid: Option<u32>,
    pub(super) core_edition: String,
    pub(super) core_binary_ok: bool,
    pub(super) core_binary_error: String,
    pub(super) applied_config_digest: String,
    pub(super) config_drift: bool,
    pub(super) desired_config_digest: String,
    pub(super) last_store_recovery_warning: Option<String>,
    pub(super) wan_healthy: bool,
    pub(super) wan_fail_streak: u32,
    pub(super) wan_probe_ms: u64,
    pub(super) nft_table_active: bool,
    pub(super) dns_healthy: bool,
    pub(super) dns_fail_streak: u32,
    pub(super) dns_upstream_errors: u64,
    pub(super) fakeip_v4_used: u64,
    pub(super) fakeip_v4_cap: u64,
    pub(super) fakeip_evictions: u64,
    pub(super) core_pressure_level: String,
    pub(super) core_fd_open: u64,
    pub(super) core_fd_limit: u64,
    pub(super) udp_nat_evictions: u64,
    pub(super) core_inbound_cap_drops: u64,
    pub(super) recent_flight_failures: usize,
    pub(super) core_rss_bytes: u64,
    pub(super) core_reload_count: u64,
    pub(super) dns_probe_ms: u64,
    pub(super) udp_nat_active: u64,
    pub(super) watchdog_state: String,
    pub(super) watchdog_restarts_10m: u32,
    pub(super) blackboxes_count: usize,
    pub(super) incidents_count: usize,
    pub(super) honeypot_hits_count: usize,
    pub(super) outbound_health: Vec<crate::store::OutboundHealthEntry>,
    pub(super) outbound_deltas: HashMap<String, crate::store::OutboundDialDelta>,
    pub(super) group_flaps: Vec<(String, usize, Vec<String>)>,
    #[cfg(feature = "monitoring-full")]
    pub(super) proxy_fault_present: bool,
}

pub(super) fn delta_entry_is_fresh(d: &crate::store::OutboundDialDelta, now: i64) -> bool {
    d.updated_at == 0
        || (d.updated_at <= now.saturating_add(60)
            && now.saturating_sub(d.updated_at) <= crate::store::OUTBOUND_DELTA_TTL_SECS)
}

impl From<&crate::store::LiveTelemetry> for DoctorLiveSnapshot {
    fn from(live: &crate::store::LiveTelemetry) -> Self {
        let now = unix_now_secs();
        let outbound_deltas: HashMap<String, crate::store::OutboundDialDelta> = live
            .outbound_deltas
            .iter()
            .filter(|(_, d)| delta_entry_is_fresh(d, now))
            .take(crate::store::MAX_OUTBOUND_DELTA_ENTRIES)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut group_flaps: Vec<(String, usize, Vec<String>)> = live
            .group_selection_history
            .iter()
            .filter_map(|(group, hist)| {
                let switches_10m = hist
                    .switch_timestamps
                    .iter()
                    .filter(|&&ts| {
                        ts > 0
                            && ts <= now.saturating_add(60)
                            && now.saturating_sub(ts) <= crate::store::GROUP_FLAP_WINDOW_SECS
                    })
                    .count();
                (switches_10m >= crate::store::GROUP_FLAP_THRESHOLD)
                    .then(|| (group.clone(), switches_10m, hist.recent_targets.clone()))
            })
            .collect();
        group_flaps.sort_by(|a, b| a.0.cmp(&b.0));
        group_flaps.truncate(16);
        #[cfg(feature = "monitoring-full")]
        let proxy_fault_present = live.outbound_health.iter().any(|o| {
            let tag = o.tag.trim();
            if o.last_err_class == "dns_fail"
                || tag.is_empty()
                || is_builtin_non_proxy_outbound(tag)
                || tag.eq_ignore_ascii_case("direct")
                || tag.eq_ignore_ascii_case("direct-out")
                || tag.eq_ignore_ascii_case("lo-direct-out")
                || tag.eq_ignore_ascii_case("lan-direct-out")
                || o.last_err_detail
                    .trim()
                    .eq_ignore_ascii_case("blocked by outbound")
            {
                return false;
            }
            let cum_fault = o.dial_fail >= 3 && o.dial_fail > o.dial_ok;
            let delta_fault = outbound_deltas.get(&o.tag).is_some_and(|d| {
                (d.dial_fail_delta >= 3 && d.dial_fail_delta > d.dial_ok_delta)
                    || (o.last_err_class == "quic_timeout"
                        && d.dial_fail_delta >= 2
                        && d.dial_ok_delta == 0)
            });
            cum_fault || delta_fault
        });
        Self {
            core_running: live.core_running,
            core_pid: live.core_pid,
            core_edition: live.core_edition.clone(),
            core_binary_ok: live.core_binary_ok,
            core_binary_error: live.core_binary_error.clone(),
            applied_config_digest: live.applied_config_digest.clone(),
            config_drift: live.config_drift,
            desired_config_digest: live.desired_config_digest.clone(),
            last_store_recovery_warning: live.last_store_recovery_warning.clone(),
            wan_healthy: live.wan_healthy,
            wan_fail_streak: live.wan_fail_streak,
            wan_probe_ms: live.wan_probe_ms,
            nft_table_active: live.nft_table_active,
            dns_healthy: live.dns_healthy,
            dns_fail_streak: live.dns_fail_streak,
            dns_upstream_errors: live.dns_upstream_errors,
            fakeip_v4_used: live.fakeip_v4_used,
            fakeip_v4_cap: live.fakeip_v4_cap,
            fakeip_evictions: live.fakeip_evictions,
            core_pressure_level: live.core_pressure_level.clone(),
            core_fd_open: live.core_fd_open,
            core_fd_limit: live.core_fd_limit,
            udp_nat_evictions: live.udp_nat_evictions,
            core_inbound_cap_drops: live.core_inbound_cap_drops,
            recent_flight_failures: live.recent_flight_failures,
            core_rss_bytes: live.core_rss_bytes,
            core_reload_count: live.core_reload_count,
            dns_probe_ms: live.dns_probe_ms,
            udp_nat_active: live.udp_nat_active,
            watchdog_state: live.watchdog_state.clone(),
            watchdog_restarts_10m: live.watchdog_restarts_10m,
            blackboxes_count: live.blackboxes.len(),
            incidents_count: live.incidents.len(),
            honeypot_hits_count: live.honeypot_hits.len(),
            outbound_health: live
                .outbound_health
                .iter()
                .take(crate::store::MAX_OUTBOUND_DELTA_ENTRIES)
                .cloned()
                .collect(),
            outbound_deltas,
            group_flaps,
            #[cfg(feature = "monitoring-full")]
            proxy_fault_present,
        }
    }
}

pub(super) async fn build_doctor_report(
    state: &Arc<AppState>,
    resolved_bin_path: Option<&str>,
    health_val: Option<Value>,
    anomalies_val: Option<Value>,
    flight_val: Option<Value>,
    failover_val: Option<Value>,
) -> DoctorReport {
    #[cfg(feature = "monitoring-full")]
    let (d, balancers_count, quic_audit, bootstrap_servers) = {
        let store = state.data.read().await;
        let (snap, bal_cnt) = build_doctor_store_snapshot(&store);
        let qa = Box::new(extract_quic_config_audit_snapshot(&store));
        let bootstrap: Vec<String> = store
            .settings
            .bootstrap_dns_servers
            .iter()
            .take(crate::dns_doctor::MAX_BOOTSTRAP_PROBES)
            .cloned()
            .collect();
        (Box::new(snap), bal_cnt, qa, bootstrap)
    };
    #[cfg(not(feature = "monitoring-full"))]
    let (d, balancers_count, quic_audit) = {
        let store = state.data.read().await;
        let (snap, bal_cnt) = build_doctor_store_snapshot(&store);
        let qa = Box::new(extract_quic_config_audit_snapshot(&store));
        (Box::new(snap), bal_cnt, qa)
    };
    let live = {
        let live = state.live.read().await;
        Box::new(DoctorLiveSnapshot::from(&*live))
    };
    let pctx = Box::new(PlatformDoctorContext::detect_live());
    let (odhcpd_present, dhcp_raw, fw4_guard_ok) = if cfg!(windows) || pctx.platform.is_entware() {
        (
            false,
            String::new(),
            pctx.platform.is_entware()
                || std::env::var_os("TACHYON_FW4_INCLUDE_ROOT").is_none()
                || flow_offload_guard_installed(&d, false),
        )
    } else {
        let present = tokio::fs::metadata("/etc/init.d/odhcpd").await.is_ok();
        let raw = tokio::fs::read_to_string("/etc/config/dhcp")
            .await
            .unwrap_or_default();
        let wan6 = crate::store::load_cached_wan6_runtime_state();
        let ipv6_active =
            crate::store::resolve_effective_ipv6_state(&d.settings, wan6.wan6_available)
                .is_active();
        let guard_ok = flow_offload_guard_installed(&d, ipv6_active)
            && match crate::net_stack::read_fw4_forward_chain_listing().await {
                Some(listing) => crate::net_stack::fw4_forward_guard_ordered_before_offload(
                    &listing,
                    &d,
                    ipv6_active,
                ),
                None => !cfg!(target_os = "linux"),
            };
        (present, raw, guard_ok)
    };
    let legacy_notrack_active =
        !pctx.platform.is_entware() && net_stack::legacy_bypass_notrack_active().await;
    let dnsmasq_cascade = if !cfg!(windows)
        && !pctx.platform.is_entware()
        && !d.settings.dont_touch_dhcp
        && !dnsmasq_adguard_mode_from_dhcp_config(&dhcp_raw)
    {
        Some(net_stack::check_dnsmasq_cascade_live().await)
    } else {
        None
    };
    let iptables_check = if pctx.firewall_kind == crate::platform::FirewallKind::Iptables
        && d.settings.proxy_mode != "socks"
    {
        let wan6_available = crate::store::load_cached_wan6_runtime_state().wan6_available;
        let ipv6_active =
            crate::store::resolve_effective_ipv6_state(&d.settings, wan6_available).is_active();
        let chk =
            crate::net_stack_iptables::inspect_iptables_active(&d.settings.proxy_mode, ipv6_active)
                .await;
        state.live.write().await.nft_table_active = chk.active;
        Some(chk)
    } else {
        None
    };
    #[cfg(feature = "monitoring-full")]
    {
        let dns_up_err = health_val
            .as_ref()
            .and_then(|h| h.pointer("/dns/servers"))
            .and_then(Value::as_array)
            .map(|arr| dns_upstream_error_total(arr, unix_now_secs()))
            .unwrap_or(live.dns_upstream_errors);
        let local_dns_addr = local_dns_probe_addr_for(pctx.platform, &d.settings);
        let dns_path_report = crate::dns_doctor::run_dns_path_audit_with_bootstrap(
            local_dns_addr,
            &d.settings,
            &bootstrap_servers,
            live.core_running,
            live.wan_healthy,
            dns_up_err,
            live.proxy_fault_present,
        )
        .await;
        assemble_doctor_report_with_dns_path_and_quic(
            state,
            &d,
            balancers_count,
            &live,
            resolved_bin_path,
            health_val,
            anomalies_val,
            flight_val,
            failover_val,
            odhcpd_present,
            &dhcp_raw,
            fw4_guard_ok,
            legacy_notrack_active,
            &pctx,
            dnsmasq_cascade.as_ref(),
            iptables_check.as_ref(),
            Some(&dns_path_report),
            Some(&quic_audit),
        )
    }
    #[cfg(not(feature = "monitoring-full"))]
    assemble_doctor_report_core(
        state,
        &d,
        balancers_count,
        &live,
        resolved_bin_path,
        health_val,
        anomalies_val,
        flight_val,
        failover_val,
        odhcpd_present,
        &dhcp_raw,
        fw4_guard_ok,
        legacy_notrack_active,
        &pctx,
        dnsmasq_cascade.as_ref(),
        iptables_check.as_ref(),
        Some(&quic_audit),
    )
}

pub(super) fn dnsmasq_adguard_mode_from_dhcp_config(dhcp_raw: &str) -> bool {
    let mut in_dnsmasq = false;
    for raw_line in dhcp_raw.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with("config ") {
            in_dnsmasq = line
                .strip_prefix("config ")
                .and_then(|rest| rest.split_whitespace().next())
                .map(|kind| kind.trim_matches('\'').trim_matches('"'))
                == Some("dnsmasq");
            continue;
        }
        if in_dnsmasq && let Some(rest) = line.strip_prefix("option ") {
            let mut parts = rest.split_whitespace();
            let key = parts.next().map(|s| s.trim_matches('\'').trim_matches('"'));
            let val = parts.next().map(|s| s.trim_matches('\'').trim_matches('"'));
            if key == Some("port") && val == Some("0") {
                return true;
            }
        }
    }
    false
}

/// WireGuard endpoints can be inbound listeners. Core health currently exposes their
/// peer handshake under `outbounds`; suppress an outbound-stale warning only when the
/// active config proves the endpoint is inbound-only. If config cannot be read, keep
/// the warning (fail open) rather than silently suppressing a real outbound failure.
pub(super) fn json_value_references_tag(value: Option<&Value>, tag: &str) -> bool {
    match value {
        Some(Value::String(value)) => value == tag,
        Some(Value::Array(values)) => values.iter().any(|value| value.as_str() == Some(tag)),
        _ => false,
    }
}

/// Search nested config objects for a tag-valued reference field. This deliberately
/// scans all supported dialer locations: outbounds, endpoints, DNS servers, NTP,
/// HTTP clients, and inbound detours. A conservative match keeps the
/// outbound warning rather than suppressing it incorrectly.
pub(super) fn json_tree_references_tag(value: Option<&Value>, field: &str, tag: &str) -> bool {
    match value {
        Some(Value::Object(object)) => object.iter().any(|(key, value)| {
            (key == field && json_value_references_tag(Some(value), tag))
                || json_tree_references_tag(Some(value), field, tag)
        }),
        Some(Value::Array(values)) => values
            .iter()
            .any(|value| json_tree_references_tag(Some(value), field, tag)),
        _ => false,
    }
}

pub(super) fn inbound_only_wireguard_endpoint_tags(config: &Value) -> Vec<String> {
    let endpoints = config
        .get("endpoints")
        .or_else(|| config.get("upstreams"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if endpoints.is_empty() {
        return Vec::new();
    }
    let outbounds = config
        .get("outbounds")
        .or_else(|| config.get("upstreams"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let outbounds_container = config.get("outbounds").or_else(|| config.get("upstreams"));
    let route = config.get("route").or_else(|| config.get("routing"));
    let rules = route.and_then(|route| route.get("rules"));
    let final_outbound =
        route.and_then(|route| route.get("final").or_else(|| route.get("default")));

    endpoints
        .iter()
        .filter_map(|endpoint| {
            let ty = endpoint.get("type").and_then(Value::as_str).unwrap_or("");
            if ty != "wireguard" && ty != "awg" {
                return None;
            }
            let is_endpoint_shape = config.get("endpoints").is_some()
                || endpoint.get("peers").is_some()
                || endpoint.get("address").is_some()
                || endpoint.get("local_address").is_some()
                || endpoint.get("private_key").is_some();
            if !is_endpoint_shape {
                return None;
            }
            let tag = endpoint
                .get("tag")
                .or_else(|| endpoint.get("id"))
                .and_then(Value::as_str)?;
            if tag.is_empty() {
                return None;
            }

            let direct_outbound = outbounds.iter().any(|outbound| {
                !outbound
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|k| k == "wireguard" || k == "awg")
                    && outbound
                        .get("tag")
                        .or_else(|| outbound.get("id"))
                        .and_then(Value::as_str)
                        == Some(tag)
            });
            let selector_member = json_tree_references_tag(outbounds_container, "outbounds", tag)
                || json_tree_references_tag(outbounds_container, "members", tag);
            let route_outbound = json_tree_references_tag(rules, "outbound", tag)
                || rules.and_then(Value::as_array).is_some_and(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .any(|s| s.split_once("->").is_some_and(|(_, rhs)| rhs.trim() == tag))
                });
            let final_outbound = json_value_references_tag(final_outbound, tag);
            let route_inbound = json_tree_references_tag(rules, "inbound", tag)
                || json_tree_references_tag(rules, "listener", tag)
                || rules.and_then(Value::as_array).is_some_and(|arr| {
                    arr.iter().filter_map(Value::as_str).any(|s| {
                        let lhs = s.split_once("->").map(|(l, _)| l).unwrap_or(s);
                        lhs.split('&').any(|cond| {
                            let tok = cond.trim();
                            tok.strip_prefix("inbound:")
                                .or_else(|| tok.strip_prefix("listener:"))
                                .is_some_and(|list| list.split(',').any(|t| t.trim() == tag))
                        })
                    })
                });
            let detour_reference = json_tree_references_tag(Some(config), "detour", tag);

            (route_inbound
                && !direct_outbound
                && !selector_member
                && !route_outbound
                && !final_outbound
                && !detour_reference)
                .then(|| tag.to_string())
        })
        .collect()
}

pub(super) fn parse_core_config_doc(raw: &str) -> Option<Value> {
    let trimmed = raw.trim_start_matches('\u{FEFF}').trim_start();
    if trimmed.starts_with('{') {
        serde_json::from_str::<Value>(trimmed).ok()
    } else {
        crate::yaml_codec::parse_yaml(raw).ok()
    }
}

pub(super) fn read_inbound_only_wireguard_endpoint_tags(config_path: &str) -> Vec<String> {
    let resolved = first_existing_runtime_core_config_path(config_path);
    let Ok(raw) = std::fs::read_to_string(&resolved) else {
        return Vec::new();
    };
    let Some(config) = parse_core_config_doc(&raw) else {
        return Vec::new();
    };
    inbound_only_wireguard_endpoint_tags(&config)
}

/// Selector/URLTest group tag -> member tags from the compiled core config.
/// Used to tell selector-pool members apart from standalone outbounds so dead
/// unselected pool members aggregate instead of flooding the report.
pub(super) fn read_selector_group_membership(config_path: &str) -> BTreeMap<String, Vec<String>> {
    let resolved = first_existing_runtime_core_config_path(config_path);
    let Ok(raw) = std::fs::read_to_string(&resolved) else {
        return BTreeMap::new();
    };
    let Some(config) = parse_core_config_doc(&raw) else {
        return BTreeMap::new();
    };
    let Some(outbounds) = config
        .get("outbounds")
        .or_else(|| config.get("upstreams"))
        .and_then(Value::as_array)
    else {
        return BTreeMap::new();
    };
    let mut groups = BTreeMap::new();
    for ob in outbounds {
        let kind = ob.get("type").and_then(Value::as_str).unwrap_or("");
        if !kind.eq_ignore_ascii_case("selector")
            && !kind.eq_ignore_ascii_case("select")
            && !kind.eq_ignore_ascii_case("urltest")
            && !kind.eq_ignore_ascii_case("auto")
            && !kind.eq_ignore_ascii_case("fallback")
            && !kind.eq_ignore_ascii_case("balance")
            && !kind.eq_ignore_ascii_case("priority")
        {
            continue;
        }
        let Some(tag) = ob
            .get("tag")
            .or_else(|| ob.get("id"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        let Some(members) = ob
            .get("outbounds")
            .or_else(|| ob.get("members"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        let list: Vec<String> = members
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        if !list.is_empty() {
            groups.insert(tag.to_string(), list);
        }
    }
    groups
}

/// Tags currently selected by selector/URLTest groups: each group's `selected`
/// chain is followed to its leaf (at most 8 hops, matching the runtime), plus
/// the store-level `active_selected_tag` of every section.
pub(super) fn collect_active_outbound_tags(
    health_val: Option<&Value>,
    live_outbounds: &[crate::store::OutboundHealthEntry],
    d: &RouterStoreData,
) -> HashSet<String> {
    let mut selected_by_group: HashMap<String, String> = HashMap::new();
    if let Some(outbounds) = health_val
        .and_then(|h| h.get("outbounds"))
        .and_then(Value::as_array)
    {
        for o in outbounds {
            if let (Some(tag), Some(sel)) = (
                o.get("tag").and_then(Value::as_str),
                o.get("selected").and_then(Value::as_str),
            ) && !tag.is_empty()
                && !sel.is_empty()
            {
                selected_by_group.insert(tag.to_string(), sel.to_string());
            }
        }
    } else {
        for o in live_outbounds {
            if let Some(sel) = o.selected.as_deref()
                && !o.tag.is_empty()
                && !sel.is_empty()
            {
                selected_by_group.insert(o.tag.clone(), sel.to_string());
            }
        }
    }
    let resolve_leaf = |start: &str| -> String {
        let mut cur = start.to_string();
        for _ in 0..8 {
            match selected_by_group.get(&cur) {
                Some(next) if next != &cur => cur = next.clone(),
                _ => break,
            }
        }
        cur
    };
    let mut active: HashSet<String> = HashSet::new();
    for start in selected_by_group.values() {
        active.insert(resolve_leaf(start));
    }
    for sec in &d.sections {
        let tag = sec.active_selected_tag.trim();
        if !tag.is_empty() {
            active.insert(resolve_leaf(tag));
        }
    }
    active
}

/// Sum the cumulative counters for upstreams with a recent error. Core's
/// last-seen timestamp also advances on failed queries.
pub(super) fn dns_upstream_error_total(servers: &[Value], now: i64) -> u64 {
    const RECENT_ERROR_WINDOW_SECS: i64 = 10 * 60;

    servers
        .iter()
        .map(|server| {
            let total = server
                .get("errors_total")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if total == 0 {
                return 0;
            }

            let Some(last_error) = server
                .get("last_error_unix")
                .and_then(Value::as_i64)
                .filter(|timestamp| *timestamp > 0)
            else {
                // Older Core builds may not expose timestamps; preserve the
                // previous cumulative-counter behavior for compatibility.
                return total;
            };

            if last_error > now || now.saturating_sub(last_error) > RECENT_ERROR_WINDOW_SECS {
                return 0;
            }

            total
        })
        .fold(0, u64::saturating_add)
}

#[inline(never)]
#[cfg_attr(not(test), allow(dead_code))]
#[allow(clippy::too_many_arguments)]
pub(super) fn assemble_doctor_report(
    state: &Arc<AppState>,
    d: &RouterStoreData,
    live: &crate::store::LiveTelemetry,
    resolved_bin_path: Option<&str>,
    health_val: Option<Value>,
    anomalies_val: Option<Value>,
    flight_val: Option<Value>,
    failover_val: Option<Value>,
    odhcpd_present: bool,
    dhcp_raw: &str,
    fw4_guard_ok: bool,
) -> DoctorReport {
    let pctx = PlatformDoctorContext::detect_live();
    assemble_doctor_report_with_platform(
        state,
        d,
        live,
        resolved_bin_path,
        health_val,
        anomalies_val,
        flight_val,
        failover_val,
        odhcpd_present,
        dhcp_raw,
        fw4_guard_ok,
        false,
        &pctx,
    )
}

pub(super) fn keenetic_hardware_ppe_suspected() -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        for p in [
            "/proc/hwnat",
            "/proc/ppe",
            "/sys/kernel/debug/hnat/hnat_version",
            "/sys/kernel/debug/hnat/all_entry",
        ] {
            if let Ok(raw) = std::fs::read_to_string(p) {
                let lc = raw.to_ascii_lowercase();
                if lc.contains("disable") || lc.contains("ppe=0") || lc.trim() == "0" {
                    return Some(false);
                }
                if lc.contains("enable") || lc.contains("ppe=1") {
                    return Some(true);
                }
            }
        }
        if let Ok(mods) = std::fs::read_to_string("/proc/modules") {
            let has_ppe_mod = mods.lines().any(|line| {
                let name = line.split_whitespace().next().unwrap_or("");
                matches!(
                    name,
                    "hw_nat" | "mtk_hnat" | "ppe" | "fast_classifier" | "shortcut_fe"
                )
            });
            if has_ppe_mod {
                return Some(true);
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub(super) fn parse_fastnat_proc_value(raw: &str) -> Option<bool> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed != "0")
    }
}

pub(super) fn keenetic_fastnat_enabled() -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/sys/net/ipv4/netfilter/ip_conntrack_fastnat")
            .ok()
            .and_then(|raw| parse_fastnat_proc_value(&raw))
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

pub(super) fn running_deleted_binary() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_link("/proc/self/exe")
            .map(|p| p.to_string_lossy().ends_with(" (deleted)"))
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

pub(super) fn append_fastnat_and_deleted_binary_findings(
    is_entware: bool,
    proxy_mode: &str,
    fastnat_enabled: Option<bool>,
    deleted_bin: bool,
    en: bool,
    findings: &mut Vec<DoctorFinding>,
) {
    if is_entware && proxy_mode.eq_ignore_ascii_case("tun") && fastnat_enabled == Some(true) {
        findings.push(DoctorFinding {
            id: "keenetic_fastnat_tun_conflict".to_string(),
            severity: "warning".to_string(),
            subsystem: "firewall".to_string(),
            title: if en {
                "Keenetic FastNAT is enabled in TUN mode (may break port forwarding)"
            } else {
                "На Keenetic включён FastNAT в режиме TUN (может нарушать проброс портов)"
            }
            .to_string(),
            detail: if en {
                "Kernel parameter ip_conntrack_fastnat=1 bypasses Netfilter conntrack/mangle rules after initial packets, causing WAN->LAN port-forwarded replies to enter tun0 instead of WAN. Disable FastNAT via Keenetic CLI: `system set net.ipv4.netfilter.ip_conntrack_fastnat 0` then `system configuration save`."
            } else {
                "Параметр ядра ip_conntrack_fastnat=1 переводит уже открытые соединения в ускоренный путь мимо цепочек mangle Netfilter, из-за чего ответные пакеты проброса портов (WAN->LAN) уходят в tun0 вместо WAN. Отключите FastNAT в Keenetic CLI: `system set net.ipv4.netfilter.ip_conntrack_fastnat 0` и сохраните `system configuration save`."
            }
            .to_string(),
            ..Default::default()
        });
    }
    if deleted_bin {
        let restart_cmd = if is_entware {
            "/opt/etc/init.d/S99tachyon restart"
        } else {
            "/etc/init.d/tachyon restart"
        };
        findings.push(DoctorFinding {
            id: "stale_deleted_binary".to_string(),
            severity: "warning".to_string(),
            subsystem: "service".to_string(),
            title: if en {
                "Tachyon daemon is still running an old replaced binary"
            } else {
                "Служба Tachyon продолжает работать на старом удалённом бинарнике"
            }
            .to_string(),
            detail: if en {
                format!(
                    "/proc/self/exe points to a removed executable after upgrade. Restart the service to apply the new binary: `{restart_cmd}`."
                )
            } else {
                format!(
                    "/proc/self/exe указывает на удалённый исполняемый файл после обновления. Перезапустите службу для применения новой версии: `{restart_cmd}`."
                )
            },
            quick_fix_id: "restart_tachyon_daemon".to_string(),
            quick_fix_label: if en {
                "Restart Tachyon daemon".to_string()
            } else {
                "Перезапустить службу Tachyon".to_string()
            },
            ..Default::default()
        });
    }
}

pub(super) fn append_ip_symlink_busybox_finding(
    clobbered: Option<(&str, &str)>,
    en: bool,
    findings: &mut Vec<DoctorFinding>,
) {
    let Some((symlink_path, real_bin)) = clobbered else {
        return;
    };
    findings.push(DoctorFinding {
        id: "ip_symlink_busybox".to_string(),
        severity: "warning".to_string(),
        subsystem: "routing".to_string(),
        title: if en {
            "BusyBox overwrote /sbin/ip symlink (ip-full still installed)"
        } else {
            "BusyBox перезаписал ссылку /sbin/ip (ip-full остался установлен)"
        }
        .to_string(),
        detail: if en {
            format!(
                "`{symlink_path}` currently points to BusyBox while `{real_bin}` is installed (a known OpenWrt busybox upgrade issue). Tachyon invokes `{real_bin}` directly so TProxy routing stays active, but restoring the symlink is recommended for other scripts: `ln -sf {real_bin} {symlink_path}`."
            )
        } else {
            format!(
                "Ссылка `{symlink_path}` сейчас указывает на BusyBox, хотя `{real_bin}` установлен (известная проблема после обновления пакета busybox в OpenWrt). Tachyon автоматически вызывает `{real_bin}` напрямую, поэтому маршрутизация TProxy продолжает работать, но для остальных скриптов системы рекомендуется восстановить ссылку: `ln -sf {real_bin} {symlink_path}`."
            )
        },
        quick_fix_id: "fix_ip_symlink".to_string(),
        quick_fix_label: if en {
            "Restore /sbin/ip symlink".to_string()
        } else {
            "Восстановить ссылку /sbin/ip".to_string()
        },
        ..Default::default()
    });
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn assemble_doctor_report_with_platform(
    state: &Arc<AppState>,
    d: &RouterStoreData,
    live: &crate::store::LiveTelemetry,
    resolved_bin_path: Option<&str>,
    health_val: Option<Value>,
    anomalies_val: Option<Value>,
    flight_val: Option<Value>,
    failover_val: Option<Value>,
    odhcpd_present: bool,
    dhcp_raw: &str,
    fw4_guard_ok: bool,
    legacy_notrack_active: bool,
    pctx: &PlatformDoctorContext,
) -> DoctorReport {
    let live_snapshot = DoctorLiveSnapshot::from(live);
    assemble_doctor_report_with_platform_snapshot(
        state,
        d,
        d.balancers.len(),
        &live_snapshot,
        resolved_bin_path,
        health_val,
        anomalies_val,
        flight_val,
        failover_val,
        odhcpd_present,
        dhcp_raw,
        fw4_guard_ok,
        legacy_notrack_active,
        pctx,
        None,
        None,
    )
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn assemble_doctor_report_with_platform_snapshot(
    state: &Arc<AppState>,
    d: &RouterStoreData,
    balancers_count: usize,
    live: &DoctorLiveSnapshot,
    resolved_bin_path: Option<&str>,
    health_val: Option<Value>,
    anomalies_val: Option<Value>,
    flight_val: Option<Value>,
    failover_val: Option<Value>,
    odhcpd_present: bool,
    dhcp_raw: &str,
    fw4_guard_ok: bool,
    legacy_notrack_active: bool,
    pctx: &PlatformDoctorContext,
    dnsmasq_cascade_override: Option<&net_stack::DnsmasqCascadeStatus>,
    iptables_check: Option<&crate::net_stack_iptables::IptablesActiveCheck>,
) -> DoctorReport {
    #[cfg(feature = "monitoring-full")]
    {
        assemble_doctor_report_with_dns_path_and_quic(
            state,
            d,
            balancers_count,
            live,
            resolved_bin_path,
            health_val,
            anomalies_val,
            flight_val,
            failover_val,
            odhcpd_present,
            dhcp_raw,
            fw4_guard_ok,
            legacy_notrack_active,
            pctx,
            dnsmasq_cascade_override,
            iptables_check,
            None,
            None,
        )
    }
    #[cfg(not(feature = "monitoring-full"))]
    assemble_doctor_report_core(
        state,
        d,
        balancers_count,
        live,
        resolved_bin_path,
        health_val,
        anomalies_val,
        flight_val,
        failover_val,
        odhcpd_present,
        dhcp_raw,
        fw4_guard_ok,
        legacy_notrack_active,
        pctx,
        dnsmasq_cascade_override,
        iptables_check,
        None,
    )
}

#[cfg(feature = "monitoring-full")]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn assemble_doctor_report_with_dns_path_and_quic(
    state: &Arc<AppState>,
    d: &RouterStoreData,
    balancers_count: usize,
    live: &DoctorLiveSnapshot,
    resolved_bin_path: Option<&str>,
    health_val: Option<Value>,
    anomalies_val: Option<Value>,
    flight_val: Option<Value>,
    failover_val: Option<Value>,
    odhcpd_present: bool,
    dhcp_raw: &str,
    fw4_guard_ok: bool,
    legacy_notrack_active: bool,
    pctx: &PlatformDoctorContext,
    dnsmasq_cascade_override: Option<&net_stack::DnsmasqCascadeStatus>,
    iptables_check: Option<&crate::net_stack_iptables::IptablesActiveCheck>,
    dns_path_opt: Option<&crate::dns_doctor::DnsPathReport>,
    quic_audit_opt: Option<&QuicConfigAuditSnapshot>,
) -> DoctorReport {
    assemble_doctor_report_core(
        state,
        d,
        balancers_count,
        live,
        resolved_bin_path,
        health_val,
        anomalies_val,
        flight_val,
        failover_val,
        odhcpd_present,
        dhcp_raw,
        fw4_guard_ok,
        legacy_notrack_active,
        pctx,
        dnsmasq_cascade_override,
        iptables_check,
        quic_audit_opt,
        dns_path_opt,
    )
}

pub(super) struct DoctorEvalCtx<'a> {
    pub(super) state: &'a Arc<AppState>,
    pub(super) d: &'a RouterStoreData,
    pub(super) live: &'a DoctorLiveSnapshot,
    pub(super) resolved_bin_path: Option<&'a str>,
    pub(super) health_val: Option<&'a Value>,
    pub(super) anomalies_val: Option<&'a Value>,
    pub(super) flight_val: Option<&'a Value>,
    pub(super) failover_val: Option<&'a Value>,
    pub(super) odhcpd_present: bool,
    pub(super) dhcp_raw: &'a str,
    pub(super) fw4_guard_ok: bool,
    pub(super) legacy_notrack_active: bool,
    pub(super) pctx: &'a PlatformDoctorContext,
    pub(super) dnsmasq_cascade_override: Option<&'a net_stack::DnsmasqCascadeStatus>,
    pub(super) iptables_check: Option<&'a crate::net_stack_iptables::IptablesActiveCheck>,
    pub(super) quic_audit: &'a QuicConfigAuditSnapshot,
    #[cfg(feature = "monitoring-full")]
    pub(super) dns_path_opt: Option<&'a crate::dns_doctor::DnsPathReport>,
    pub(super) inbound_only_wireguard_tags: &'a [String],
    pub(super) is_entware: bool,
    pub(super) is_iptables: bool,
    pub(super) effective_nft_table_active: bool,
    pub(super) dns_probe_addr: std::net::SocketAddr,
    pub(super) en: bool,
    pub(super) core_bin_path: &'a str,
    pub(super) proxy_mode: &'a str,
    pub(super) smart_queue: bool,
    pub(super) bootstrap_dns_empty: bool,
    pub(super) fakeip_enabled: bool,
    pub(super) enable_watchdog: bool,
    pub(super) enabled_sections: usize,
    pub(super) total_sections: usize,
    pub(super) empty_subs: &'a [(String, String)],
    pub(super) sources_len: usize,
    pub(super) balancers_len: usize,
    pub(super) total_servers: usize,
    pub(super) enabled_servers: usize,
    pub(super) sys: &'a sys_info::HostSysInfo,
    pub(super) checks_total: usize,
}

pub(super) struct DoctorSec1To4 {
    pub(super) bin_check_res: Result<(), String>,
    pub(super) config_drift: bool,
    pub(super) fw_rules_missing: bool,
    pub(super) iptables_failure_summary: Option<String>,
}

pub(super) struct DoctorSec5To6 {
    pub(super) dns_upstream_warning: bool,
    pub(super) fip_used: u64,
    pub(super) fip_cap: u64,
    pub(super) fip_evictions: u64,
}

pub(super) struct DoctorSec7To9<'a> {
    pub(super) pressure: &'a str,
    pub(super) fd_open: u64,
    pub(super) fd_limit: u64,
    pub(super) nat_evictions: u64,
    pub(super) cap_drops: u64,
    pub(super) anom_hosts: Vec<Value>,
}

pub(super) struct DoctorSec10To11b {
    pub(super) offload_any: bool,
    pub(super) flow_offload_sqm_conflict: bool,
    pub(super) flow_offload_guard_missing: bool,
    pub(super) odhcpd_ok: bool,
    pub(super) odhcpd_detail: String,
    pub(super) resolv_ok: bool,
    pub(super) dnsmasq_cascade_ok: bool,
    pub(super) dnsmasq_cascade_reason: Option<&'static str>,
}

pub(super) struct DoctorSummary<'a> {
    pub(super) root_causes: Vec<String>,
    pub(super) checks_passed: usize,
    pub(super) healthy: bool,
    pub(super) pipeline_nodes: Vec<Value>,
    pub(super) summary: String,
    pub(super) fakeip_v4_doc: &'a str,
    pub(super) wan_status: &'static str,
    pub(super) dns_status: &'static str,
    pub(super) outbounds_bad: bool,
    pub(super) resources_bad: bool,
    pub(super) failover_backup: bool,
}

#[inline(never)]
pub(super) fn doctor_check_core_and_firewall(
    ctx: &DoctorEvalCtx<'_>,
    findings: &mut Vec<DoctorFinding>,
) -> DoctorSec1To4 {
    let state = ctx.state;
    let live = ctx.live;
    let resolved_bin_path = ctx.resolved_bin_path;
    let health_val = ctx.health_val;
    let iptables_check = ctx.iptables_check;
    let is_iptables = ctx.is_iptables;
    let effective_nft_table_active = ctx.effective_nft_table_active;
    let en = ctx.en;
    let core_bin_path = ctx.core_bin_path.to_string();
    let proxy_mode = ctx.proxy_mode.to_string();
    let enabled_servers = ctx.enabled_servers;
    if crate::store::HAS_SERVER_INBOUNDS
        && enabled_servers > 0
        && live.core_running
        && live.core_edition == "light"
    {
        findings.push(DoctorFinding {
            id: "core_edition_mismatch".to_string(),
            severity: "warning".to_string(),
            subsystem: "core".to_string(),
            title: if en {
                "tachyon-core Light cannot host inbound servers".to_string()
            } else {
                "Установлено ядро tachyon-core Light — серверные инбаунды недоступны".to_string()
            },
            detail: if en {
                format!(
                    "{enabled_servers} inbound server(s) are enabled in config, but running tachyon-core edition is light."
                )
            } else {
                format!(
                    "В конфигурации включены входящие серверы ({enabled_servers}), но запущено ядро tachyon-core редакции light. Переключите ядро на full."
                )
            },
            quick_fix_id: "switch_core_full".to_string(),
            quick_fix_label: if en {
                "Switch tachyon-core to Full".to_string()
            } else {
                "Переключить tachyon-core на Full".to_string()
            },
            evidence: json!({
                "core_edition": live.core_edition,
                "enabled_servers": enabled_servers,
            }),
            ..Default::default()
        });
    }

    let eff_bin_path = resolved_bin_path
        .filter(|s| !s.is_empty())
        .unwrap_or(core_bin_path.as_str());
    let bin_check_res = if !eff_bin_path.is_empty() && Path::new(eff_bin_path).exists() {
        watchdog::check_core_binary_integrity(Path::new(eff_bin_path))
    } else if !live.core_binary_ok && !live.core_binary_error.is_empty() {
        Err(live.core_binary_error.clone())
    } else {
        Ok(())
    };
    if let Err(err) = &bin_check_res {
        findings.push(DoctorFinding {
            id: "core_binary_corrupt".to_string(),
            severity: "critical".to_string(),
            subsystem: "binary".to_string(),
            title: "Бинарный файл tachyon-core повреждён или заменён скриптом".to_string(),
            detail: err.clone(),
            quick_fix_id: "rollback_core_binary".to_string(),
            quick_fix_label: "Откатить бинарник ядра".to_string(),
            evidence: json!({ "path": eff_bin_path, "error": err }),
            ..Default::default()
        });
    }

    // 1. Core process liveness, unresponsive PID deadlock, duplicate processes
    if !live.core_running && health_val.is_none() {
        findings.push(DoctorFinding {
            id: "core_stopped".to_string(),
            severity: "critical".to_string(),
            subsystem: "core".to_string(),
            title: if en {
                "tachyon-core process is not running"
            } else {
                "Процесс tachyon-core не запущен"
            }
            .to_string(),
            detail: if en {
                "Routing core is stopped or not responding."
            } else {
                "Ядро маршрутизации остановлено или не отвечает."
            }
            .to_string(),
            quick_fix_id: "restart_core".to_string(),
            quick_fix_label: if en {
                "Start tachyon-core"
            } else {
                "Запустить tachyon-core"
            }
            .to_string(),
            evidence: json!({
                "core_running": live.core_running,
                "core_pid": live.core_pid,
                "proxy_mode": proxy_mode,
                "health_reachable": false,
            }),
            ..Default::default()
        });
    } else if live.core_running && health_val.is_none() {
        findings.push(DoctorFinding {
            id: "core_unresponsive".to_string(),
            severity: "critical".to_string(),
            subsystem: "core".to_string(),
            title: if en {
                "tachyon-core process is running but API is unresponsive"
            } else {
                "Процесс tachyon-core запущен, но /tachyon/health не отвечает"
            }
            .to_string(),
            detail: if en {
                "Core PID is alive, yet its control API failed to respond (possible deadlock or hang)."
            } else {
                "Процесс ядра жив по PID, но управляющий API не отвечает (возможное зависание)."
            }
            .to_string(),
            quick_fix_id: "restart_core".to_string(),
            quick_fix_label: if en {
                "Restart tachyon-core"
            } else {
                "Перезапустить tachyon-core"
            }
            .to_string(),
            evidence: json!({
                "core_running": live.core_running,
                "core_pid": live.core_pid,
                "health_reachable": false,
            }),
            ..Default::default()
        });
    }
    let dup_core_count = crate::sys_info::count_running_processes_by_name("tachyon-core");
    if dup_core_count > 1 {
        findings.push(DoctorFinding {
            id: "core_duplicate_process".to_string(),
            severity: "critical".to_string(),
            subsystem: "core".to_string(),
            title: if en {
                format!("Multiple tachyon-core processes running ({dup_core_count})")
            } else {
                format!("Обнаружено несколько процессов tachyon-core ({dup_core_count})")
            },
            detail: if en {
                "Duplicate core instances conflict on DNS/TProxy/TUN ports and must be restarted cleanly."
            } else {
                "Дублирующиеся экземпляры ядра конфликтуют за порты DNS/TProxy/TUN; требуется чистый перезапуск."
            }
            .to_string(),
            quick_fix_id: "restart_core".to_string(),
            quick_fix_label: if en {
                "Restart tachyon-core"
            } else {
                "Перезапустить tachyon-core"
            }
            .to_string(),
            evidence: json!({ "count": dup_core_count }),
            ..Default::default()
        });
    }

    // 1b. Config digest drift check (reconciled by watchdog::detect_config_drift;
    // do not compare incompatible core /config-state digest formats directly).
    let applied_digest = health_val
        .as_ref()
        .and_then(|h| h.pointer("/config_state/digest"))
        .and_then(Value::as_str)
        .unwrap_or(&live.applied_config_digest)
        .to_string();
    let config_drift = live.config_drift;
    if config_drift {
        findings.push(DoctorFinding {
            id: "config_drift".to_string(),
            severity: "warning".to_string(),
            subsystem: "config_sync".to_string(),
            title: "Рассинхронизация конфигурации ядра (config_drift)".to_string(),
            detail: "Применённый digest в памяти tachyon-core отличается от актуальной конфигурации хранилища.".to_string(),
            quick_fix_id: "hot_reload_core".to_string(),
            quick_fix_label: "Выполнить Hot-Reload ядра".to_string(),
            evidence: json!({
                "desired": live.desired_config_digest,
                "applied": applied_digest,
            }),
            ..Default::default()
        });
    }

    // 1c. Quarantined / isolated settings reported at startup/reload (`section-errors.json`)
    let section_errors = crate::core_mgr::CoreManager::read_section_errors();
    if !section_errors.is_empty() {
        let keys: Vec<String> = section_errors.keys().cloned().collect();
        let summary_lines: Vec<String> = section_errors
            .iter()
            .take(5)
            .map(|(k, v)| format!("[{k}] {v}"))
            .collect();
        let severity = if section_errors.contains_key("_core_runtime") {
            "critical"
        } else {
            "warning"
        };
        let runtime_quarantined = section_errors.contains_key("_core_runtime");
        let lkg_available = state.lkg_path.exists();
        findings.push(DoctorFinding {
            id: "config_quarantine".to_string(),
            severity: severity.to_string(),
            subsystem: "config_quarantine".to_string(),
            title: if en {
                format!(
                    "Faulty configuration settings were isolated ({})",
                    section_errors.len()
                )
            } else {
                format!(
                    "Обнаружены и изолированы проблемные настройки ({})",
                    section_errors.len()
                )
            },
            detail: if runtime_quarantined && lkg_available {
                format!(
                    "{} ({}: rollback_known_good)",
                    summary_lines.join(" | "),
                    if en {
                        "recommended quick fix"
                    } else {
                        "рекомендуемый откат"
                    }
                )
            } else {
                summary_lines.join(" | ")
            },
            quick_fix_id: if runtime_quarantined && lkg_available {
                "rollback_known_good"
            } else {
                "hot_reload_core"
            }
            .to_string(),
            quick_fix_label: if runtime_quarantined && lkg_available {
                if en {
                    "Rollback to Last Known Good (rollback_known_good)"
                } else {
                    "Откатиться к рабочей конфигурации (rollback_known_good)"
                }
            } else if en {
                "Re-apply configuration"
            } else {
                "Повторно применить конфигурацию"
            }
            .to_string(),
            evidence: json!({
                "count": section_errors.len(),
                "keys": keys,
                "errors": section_errors,
            }),
            ..Default::default()
        });
    }

    if let Some(ref warn_msg) = live.last_store_recovery_warning {
        findings.push(DoctorFinding {
            id: "store_recovered_from_lkg".to_string(),
            severity: "warning".to_string(),
            subsystem: "store".to_string(),
            title: if en {
                "Store fell back to known_good snapshot"
            } else {
                "Хранилище восстановлено из резервной копии known_good"
            }
            .to_string(),
            detail: warn_msg.clone(),
            quick_fix_id: "ack_store_recovery".to_string(),
            quick_fix_label: if en {
                "Acknowledge warning".to_string()
            } else {
                "Подтвердить предупреждение".to_string()
            },
            ..Default::default()
        });
    }

    // 2. WAN reachability (real TCP connect check state, never hardcoded)
    if !live.wan_healthy && (live.wan_fail_streak > 0 || live.wan_probe_ms > 0) {
        findings.push(DoctorFinding {
            id: "wan_down".to_string(),
            severity: "critical".to_string(),
            subsystem: "wan".to_string(),
            title: "Внешний канал WAN недоступен".to_string(),
            detail: format!(
                "Прямые TCP-пробы до внешних шлюзов не проходят (серия отказов: {}).",
                live.wan_fail_streak
            ),
            quick_fix_id: "fix_wan_interface".to_string(),
            quick_fix_label: "Проверить шлюз WAN".to_string(),
            evidence: json!({ "fail_streak": live.wan_fail_streak, "probe_ms": live.wan_probe_ms }),
            ..Default::default()
        });
    }

    // 3. System clock sanity check (critical for TLS 1.3 & REALITY)
    if unix_now_secs() < 1_700_000_000 {
        findings.push(DoctorFinding {
            id: "clock_skew".to_string(),
            severity: "critical".to_string(),
            subsystem: "time".to_string(),
            title: "Системное время роутера сбито".to_string(),
            detail: "Некорректные часы нарушают проверку сертификатов TLS 1.3 и VLESS REALITY."
                .to_string(),
            quick_fix_id: "fix_system_time".to_string(),
            quick_fix_label: "Синхронизировать NTP".to_string(),
            ..Default::default()
        });
    }

    // 4. Firewall interception rules check (nftables / iptables)
    let fw_rules_missing = if is_iptables {
        proxy_mode != "socks" && !effective_nft_table_active
    } else {
        matches!(proxy_mode.as_str(), "tproxy" | "ebpf") && !effective_nft_table_active
    };
    let iptables_failure_summary = iptables_check.and_then(|chk| {
        let mut parts = Vec::new();
        if !chk.missing.is_empty() {
            parts.push(if en {
                format!("Missing: {}", chk.missing.join(", "))
            } else {
                format!("Отсутствуют: {}", chk.missing.join(", "))
            });
        }
        if !chk.errors.is_empty() {
            parts.push(if en {
                format!("Check errors: {}", chk.errors.join("; "))
            } else {
                format!("Ошибки проверки: {}", chk.errors.join("; "))
            });
        }
        (!parts.is_empty()).then(|| parts.join(". "))
    });
    if fw_rules_missing {
        let detail = if is_iptables {
            match iptables_failure_summary {
                Some(ref summary) => {
                    if en {
                        format!("iptables/ipset routing chains are incomplete or inactive. {summary}.")
                    } else {
                        format!("Цепочки iptables/ipset неполны или не активны в ядре Linux. {summary}.")
                    }
                }
                None => {
                    if en {
                        "iptables/ipset routing chains are not loaded in the kernel (may have been flushed by router firmware)."
                    } else {
                        "Цепочки iptables/ipset не загружены в ядро Linux (возможно, сброшены прошивкой роутера)."
                    }
                    .to_string()
                }
            }
        } else if en {
            "Transparent TProxy interception rules are not loaded in the Linux kernel.".to_string()
        } else {
            "Правила перехвата TProxy не загружены в ядро Linux.".to_string()
        };
        let evidence = if let Some(chk) = iptables_check {
            json!({
                "nft_table_active": effective_nft_table_active,
                "proxy_mode": proxy_mode,
                "firewall_backend": if is_iptables { "iptables" } else { "nftables" },
                "ipv4_ok": chk.ipv4_ok,
                "ipv6_ok": chk.ipv6_ok,
                "ipv6_checked": chk.ipv6_checked,
                "iptables_bin": chk.iptables_bin,
                "ip6tables_bin": chk.ip6tables_bin,
                "missing": chk.missing,
                "errors": chk.errors,
            })
        } else {
            json!({
                "nft_table_active": effective_nft_table_active,
                "proxy_mode": proxy_mode,
                "firewall_backend": if is_iptables { "iptables" } else { "nftables" },
            })
        };
        findings.push(DoctorFinding {
            id: "nft_missing".to_string(),
            severity: "warning".to_string(),
            subsystem: "nftables".to_string(),
            title: if is_iptables {
                if en {
                    "iptables TACHYON chains are inactive"
                } else {
                    "Цепочки iptables TACHYON не активны"
                }
            } else if en {
                "nftables table inet TachyonTable is inactive"
            } else {
                "Таблица nftables inet TachyonTable не активна"
            }
            .to_string(),
            detail,
            quick_fix_id: if is_iptables {
                "reconcile_firewall".to_string()
            } else {
                "reconcile_nftables".to_string()
            },
            quick_fix_label: if en {
                "Restore network stack"
            } else {
                "Восстановить сетевой стек"
            }
            .to_string(),
            evidence,
            ..Default::default()
        });
    }

    DoctorSec1To4 {
        bin_check_res,
        config_drift,
        fw_rules_missing,
        iptables_failure_summary,
    }
}

#[inline(never)]
pub(super) fn doctor_check_dns_and_sections(
    ctx: &DoctorEvalCtx<'_>,
    findings: &mut Vec<DoctorFinding>,
) -> DoctorSec5To6 {
    let d = ctx.d;
    let live = ctx.live;
    let health_val = ctx.health_val;
    #[cfg(feature = "monitoring-full")]
    let dns_path_opt = ctx.dns_path_opt;
    let dns_probe_addr = ctx.dns_probe_addr;
    let en = ctx.en;
    let bootstrap_dns_empty = ctx.bootstrap_dns_empty;
    #[allow(unused_variables)]
    let fakeip_enabled = ctx.fakeip_enabled;
    let enabled_sections = ctx.enabled_sections;
    // 5. DNS pipeline checks
    if bootstrap_dns_empty {
        findings.push(DoctorFinding {
            id: "bootstrap_dns_empty".to_string(),
            severity: "warning".to_string(),
            subsystem: "dns".to_string(),
            title: if en {
                "Bootstrap DNS is not configured"
            } else {
                "Не задан Bootstrap DNS"
            }
            .to_string(),
            detail: if en {
                "Direct Bootstrap DNS is required to resolve proxy node domains and DoH endpoints."
            } else {
                "Для разрешения доменов узлов и DoH требуется Bootstrap DNS."
            }
            .to_string(),
            quick_fix_id: "fix_bootstrap_dns".to_string(),
            quick_fix_label: if en {
                "Reset Bootstrap DNS"
            } else {
                "Сбросить Bootstrap DNS"
            }
            .to_string(),
            ..Default::default()
        });
    }

    if live.core_running && !live.dns_healthy && live.dns_fail_streak > 0 {
        findings.push(DoctorFinding {
            id: "dns_unhealthy".to_string(),
            severity: "critical".to_string(),
            subsystem: "dns".to_string(),
            title: if en {
                format!("Local DNS resolver {dns_probe_addr} is not responding properly")
            } else {
                format!("Локальный DNS-резолвер {dns_probe_addr} не отвечает корректно")
            },
            detail: format!(
                "UDP A-проба к FakeIP/DNS ядра завершается таймаутом или SERVFAIL (отказов подряд: {}).",
                live.dns_fail_streak
            ),
            quick_fix_id: "flush_core_dns".to_string(),
            quick_fix_label: "Сбросить кэш и апстримы DNS".to_string(),
            evidence: json!({ "dns_probe_ms": live.dns_probe_ms, "fail_streak": live.dns_fail_streak }),
            ..Default::default()
        });
    }

    let dns_up_err = health_val
        .as_ref()
        .and_then(|h| h.pointer("/dns/servers"))
        .and_then(Value::as_array)
        .map(|arr| dns_upstream_error_total(arr, unix_now_secs()))
        .unwrap_or(live.dns_upstream_errors);
    let dns_upstream_warning = dns_up_err >= 5;
    if dns_upstream_warning {
        findings.push(DoctorFinding {
            id: "dns_upstream_errors".to_string(),
            severity: "warning".to_string(),
            subsystem: "dns".to_string(),
            title: format!("Ошибки и таймауты DNS-апстримов ({dns_up_err})"),
            detail: concat!(
                "Учитываются накопительные счётчики апстримов с последней ошибкой за 10 минут. ",
                "Если время ошибки недоступно, учитывается весь накопительный счётчик."
            )
            .to_string(),
            quick_fix_id: "switch_to_doh".to_string(),
            quick_fix_label: "Переключить на DoH".to_string(),
            evidence: json!({ "dns_upstream_errors": dns_up_err }),
            ..Default::default()
        });
    }

    let (fip_used, fip_cap, fip_evictions) = (
        health_val
            .as_ref()
            .and_then(|h| h.pointer("/dns/fakeip/v4_used"))
            .and_then(Value::as_u64)
            .unwrap_or(live.fakeip_v4_used),
        health_val
            .as_ref()
            .and_then(|h| h.pointer("/dns/fakeip/v4_cap"))
            .and_then(Value::as_u64)
            .unwrap_or(live.fakeip_v4_cap),
        health_val
            .as_ref()
            .and_then(|h| h.pointer("/dns/fakeip/evictions"))
            .and_then(Value::as_u64)
            .unwrap_or(live.fakeip_evictions),
    );
    if (fip_cap > 0 && fip_used.saturating_mul(100) / fip_cap >= 85) || fip_evictions > 20 {
        findings.push(DoctorFinding {
            id: "fakeip_saturation".to_string(),
            severity: "warning".to_string(),
            subsystem: "dns".to_string(),
            title: format!(
                "Пул FakeIP перегружен ({fip_used}/{fip_cap}, вытеснений: {fip_evictions})"
            ),
            detail: "Частые вытеснения из FakeIP LRU нарушают маршрутизацию открытых сессий."
                .to_string(),
            quick_fix_id: "trim_core_memory".to_string(),
            quick_fix_label: "Очистить кэши ядра".to_string(),
            evidence: json!({ "used": fip_used, "cap": fip_cap, "evictions": fip_evictions }),
            ..Default::default()
        });
    }

    let fakeip_disabled_domain_sections: Vec<String> = d
        .sections
        .iter()
        .filter(|sec| {
            sec.enabled
                && sec.disable_fakeip
                && !matches!(
                    sec.action.trim().to_ascii_lowercase().as_str(),
                    "dns" | "direct" | "bypass" | "block" | "reject" | "hosts"
                )
        })
        .filter(|sec| {
            let direct_domains = !sec.domains.is_empty()
                || !sec.community_lists.is_empty()
                || !sec.rule_set_urls.is_empty();
            let cond_domains = sec.condition_refs.iter().any(|cid| {
                d.conditions
                    .iter()
                    .find(|c| c.id == *cid && c.enabled)
                    .is_some_and(|c| {
                        !c.domains.is_empty()
                            || !c.user_domains.is_empty()
                            || !c.community_lists.is_empty()
                            || !c.remote_domain_lists.is_empty()
                    })
            });
            direct_domains || cond_domains
        })
        .map(|sec| {
            if !sec.label.trim().is_empty() {
                format!("{} ({})", sec.label.trim(), sec.id)
            } else {
                sec.id.clone()
            }
        })
        .collect();
    if !fakeip_disabled_domain_sections.is_empty() {
        let sec_list = fakeip_disabled_domain_sections.join(", ");
        findings.push(DoctorFinding {
            id: "disable_fakeip_with_domain_rules".to_string(),
            severity: "warning".to_string(),
            subsystem: "dns".to_string(),
            title: if en {
                format!(
                    "FakeIP disabled on domain routing sections ({})",
                    fakeip_disabled_domain_sections.len()
                )
            } else {
                format!(
                    "Отключён FakeIP в секциях с доменными правилами ({})",
                    fakeip_disabled_domain_sections.len()
                )
            },
            detail: if en {
                format!(
                    "Sections [{sec_list}] have disable_fakeip enabled together with domain rules. Without FakeIP, domain matching relies on TLS SNI sniffing and DNS reverse_mapping; connections using ECH, QUIC, or cached client IPs can miss domain rules."
                )
            } else {
                format!(
                    "В секциях [{sec_list}] включён отказ от FakeIP (disable_fakeip) при наличии доменных правил. Без FakeIP сопоставление доменов опирается на SNI и DNS reverse_mapping: при ECH, QUIC или кэшировании IP клиентом часть трафика может уходить мимо правил."
                )
            },
            evidence: json!({ "sections": fakeip_disabled_domain_sections }),
            quick_fix_id: "enable_fakeip_for_domain_sections".to_string(),
            quick_fix_label: if en {
                "Enable FakeIP for domain sections".to_string()
            } else {
                "Включить FakeIP для доменных секций".to_string()
            },
            ..Default::default()
        });
    }

    #[cfg(feature = "monitoring-full")]
    if let Some(dp) = dns_path_opt {
        crate::dns_doctor::append_dns_path_findings(findings, dp, en);
    } else if fakeip_enabled
        && let Some(detail) =
            crate::dns_doctor::check_fakeip_cidr_collision(&d.settings.fakeip_inet4_range)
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
            detail,
            quick_fix_id: "fix_fakeip_cidr".to_string(),
            quick_fix_label: if en {
                "Select non-overlapping FakeIP CIDR".to_string()
            } else {
                "Подобрать неконфликтный диапазон FakeIP".to_string()
            },
            ..Default::default()
        });
    }

    // 6. Active routing sections & local .trs rule-set check
    if enabled_sections == 0 {
        findings.push(DoctorFinding {
            id: "no_active_sections".to_string(),
            severity: "info".to_string(),
            subsystem: "routing".to_string(),
            title: if en {
                "No active routing sections"
            } else {
                "Нет активных секций маршрутизации"
            }
            .to_string(),
            detail: if en {
                "All traffic is currently routed directly."
            } else {
                "Весь трафик сейчас направляется напрямую (direct)."
            }
            .to_string(),
            quick_fix_id: "enable_default_desync".to_string(),
            quick_fix_label: if en {
                "Enable sections"
            } else {
                "Включить секции"
            }
            .to_string(),
            ..Default::default()
        });
    }

    DoctorSec5To6 {
        dns_upstream_warning,
        fip_used,
        fip_cap,
        fip_evictions,
    }
}

#[inline(never)]
pub(super) fn doctor_check_resources_and_outbounds<'a>(
    ctx: &DoctorEvalCtx<'a>,
    findings: &mut Vec<DoctorFinding>,
) -> DoctorSec7To9<'a> {
    #[allow(unused_variables)]
    let state = ctx.state;
    let d = ctx.d;
    let live = ctx.live;
    let health_val = ctx.health_val;
    let anomalies_val = ctx.anomalies_val;
    let failover_val = ctx.failover_val;
    let quic_audit = ctx.quic_audit;
    let inbound_only_wireguard_tags = ctx.inbound_only_wireguard_tags;
    let en = ctx.en;
    let empty_subs = ctx.empty_subs;
    let sys = ctx.sys;
    // 7. System & core resources: RAM, pressure level, FD usage, UDP NAT, inbound cap
    if sys.mem_total_bytes > 0 && !sys.mem_avail_unknown {
        let avail_bytes = sys.mem_total_bytes.saturating_sub(sys.mem_used_bytes);
        let free_pct = (avail_bytes * 100) / sys.mem_total_bytes;
        if free_pct < 12 {
            findings.push(DoctorFinding {
                id: "low_memory".to_string(),
                severity: "warning".to_string(),
                subsystem: "memory".to_string(),
                title: if en {
                    format!("Low free RAM ({free_pct}%)")
                } else {
                    format!("Мало свободной памяти ОЗУ ({free_pct}%)")
                },
                detail: if en {
                    "Consider trimming core memory buffers or lowering cache load."
                } else {
                    "Рекомендуется сжать буферы памяти ядра или снизить нагрузку кэшей."
                }
                .to_string(),
                quick_fix_id: "trim_core_memory".to_string(),
                quick_fix_label: if en {
                    "Trim core memory"
                } else {
                    "Сжать буферы памяти"
                }
                .to_string(),
                ..Default::default()
            });
        }
    }

    let pressure = health_val
        .as_ref()
        .and_then(|h| h.pointer("/memory/pressure_level"))
        .and_then(Value::as_str)
        .unwrap_or(&live.core_pressure_level);
    if pressure == "critical" || pressure == "elevated" {
        findings.push(DoctorFinding {
            id: "core_memory_pressure".to_string(),
            severity: if pressure == "critical" {
                "critical"
            } else {
                "warning"
            }
            .to_string(),
            subsystem: "memory".to_string(),
            title: if en {
                format!("Memory pressure inside tachyon-core: {pressure}")
            } else {
                format!("Давление памяти внутри tachyon-core: {pressure}")
            },
            detail: if en {
                "Core is approaching its RSS limit; buffer pools and caches need trimming."
            } else {
                "Ядро приблизилось к лимиту RSS; активные пулы буферов и кэш требуют очистки."
            }
            .to_string(),
            quick_fix_id: "trim_core_memory".to_string(),
            quick_fix_label: if en {
                "Trim core memory"
            } else {
                "Сжать буферы памяти ядра"
            }
            .to_string(),
            ..Default::default()
        });
    }

    let (fd_open, fd_limit) = (
        health_val
            .as_ref()
            .and_then(|h| h.pointer("/fds/open"))
            .and_then(Value::as_u64)
            .unwrap_or(live.core_fd_open),
        health_val
            .as_ref()
            .and_then(|h| h.pointer("/fds/soft_limit"))
            .and_then(Value::as_u64)
            .unwrap_or(live.core_fd_limit),
    );
    if fd_limit > 0 && fd_open.saturating_mul(100) / fd_limit >= 80 {
        findings.push(DoctorFinding {
            id: "fd_exhaustion".to_string(),
            severity: "critical".to_string(),
            subsystem: "resources".to_string(),
            title: format!("Исчерпание файловых дескрипторов ({fd_open}/{fd_limit})"),
            detail: "Необходимо закрыть зависшие сессии или перезапустить процесс.".to_string(),
            quick_fix_id: "flush_conntrack".to_string(),
            quick_fix_label: "Сбросить зависшие сессии".to_string(),
            evidence: json!({ "open": fd_open, "soft_limit": fd_limit }),
            ..Default::default()
        });
    }

    let nat_evictions = health_val
        .as_ref()
        .and_then(|h| h.pointer("/udp_nat/evictions_total"))
        .and_then(Value::as_u64)
        .unwrap_or(live.udp_nat_evictions);
    let cap_drops = health_val
        .as_ref()
        .and_then(|h| h.pointer("/connections/inbound_cap_drops"))
        .and_then(Value::as_u64)
        .unwrap_or(live.core_inbound_cap_drops);
    if nat_evictions > 0 || cap_drops > 0 {
        findings.push(DoctorFinding {
            id: "nat_or_cap_pressure".to_string(),
            severity: "warning".to_string(),
            subsystem: "resources".to_string(),
            title: format!(
                "Вытеснения UDP NAT ({nat_evictions}) или отказы лимита входящих ({cap_drops})"
            ),
            detail: "Таблица потоков достигла предела ёмкости.".to_string(),
            quick_fix_id: "trim_core_memory".to_string(),
            quick_fix_label: "Сбросить старые бакеты и буферы".to_string(),
            evidence: json!({ "udp_nat_evictions": nat_evictions, "inbound_cap_drops": cap_drops }),
            ..Default::default()
        });
    }

    // 8. Outbound dial errors (DialErrorClass), WireGuard stale handshake, flapping, QUIC audit & anomalies
    // Dead members of selector pools that nobody has selected must not produce one
    // warning each: aggregate them per group and keep per-node findings for the
    // selected/active node and for outbounds outside any pool.
    let group_membership = read_selector_group_membership(&d.settings.core_config_path);
    let compiled_quic =
        read_compiled_quic_audit(&d.settings.core_config_path, &quic_audit.node_protocols);
    let mut member_to_group: HashMap<&str, &str> = HashMap::new();
    for (group, members) in &group_membership {
        for member in members {
            member_to_group
                .entry(member.as_str())
                .or_insert(group.as_str());
        }
    }
    let active_tags = collect_active_outbound_tags(health_val, &live.outbound_health, d);
    let mut unselected_dead: BTreeMap<&str, Vec<(&str, &str, u64)>> = BTreeMap::new();

    let outbound_rows: Vec<OutboundHealthRow<'_>> = if let Some(out_arr) = health_val
        .as_ref()
        .and_then(|h| h.get("outbounds"))
        .and_then(Value::as_array)
    {
        out_arr
            .iter()
            .map(|o| OutboundHealthRow {
                tag: o.get("tag").and_then(Value::as_str).unwrap_or(""),
                kind: o.get("type").and_then(Value::as_str).unwrap_or(""),
                dial_ok: o.get("dial_ok").and_then(Value::as_u64).unwrap_or(0),
                dial_fail: o.get("dial_fail").and_then(Value::as_u64).unwrap_or(0),
                err_class: o
                    .get("last_err_class")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                err_detail: o
                    .get("last_err_detail")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                wg_age_secs: o.get("wg_last_handshake_age_secs").and_then(Value::as_u64),
            })
            .collect()
    } else if live.core_running {
        live.outbound_health
            .iter()
            .map(|o| OutboundHealthRow {
                tag: o.tag.as_str(),
                kind: o.kind.as_str(),
                dial_ok: o.dial_ok,
                dial_fail: o.dial_fail,
                err_class: o.last_err_class.as_str(),
                err_detail: o.last_err_detail.as_str(),
                wg_age_secs: o.wg_last_handshake_age_secs,
            })
            .collect()
    } else {
        Vec::new()
    };

    for row in &outbound_rows {
        let tag = row.tag;
        if inbound_only_wireguard_tags
            .iter()
            .any(|inbound_tag| inbound_tag == tag)
        {
            continue;
        }
        let err_detail = row.err_detail;
        if tag.is_empty()
            || is_builtin_non_proxy_outbound(tag)
            || err_detail
                .trim()
                .eq_ignore_ascii_case("blocked by outbound")
        {
            continue;
        }
        let dial_ok = row.dial_ok;
        let dial_fail = row.dial_fail;
        let err_class = row.err_class;
        let delta = live.outbound_deltas.get(tag);
        let (dial_ok_delta, dial_fail_delta) =
            delta.map_or((0, 0), |delta| (delta.dial_ok_delta, delta.dial_fail_delta));
        let cum_fault = dial_fail >= 3 && dial_fail > dial_ok;
        let delta_burst = (dial_fail_delta >= 3 && dial_fail_delta > dial_ok_delta)
            || (err_class == "quic_timeout" && dial_fail_delta >= 2 && dial_ok_delta == 0);
        if cum_fault || delta_burst {
            let unselected_pool_member = !active_tags.is_empty()
                && !active_tags.contains(tag)
                && member_to_group.contains_key(tag);
            if unselected_pool_member {
                let group = member_to_group[tag];
                unselected_dead.entry(group).or_default().push((
                    tag,
                    err_class,
                    dial_fail.max(dial_fail_delta),
                ));
                continue;
            }
            let suggested_fix = match err_class {
                "dns_fail" => "flush_core_dns".to_string(),
                _ => format!("reset_outbound_pool:{tag}"),
            };
            let proto = quic_audit
                .node_protocols
                .get(tag)
                .map(String::as_str)
                .or_else(|| compiled_quic.compiled_kinds.get(tag).map(String::as_str))
                .or_else(|| (!row.kind.is_empty()).then_some(row.kind));
            let title = if delta_burst && !cum_fault {
                if en {
                    format!(
                        "Outbound \"{tag}\" dial failures ({err_class}: +{dial_fail_delta} recent)"
                    )
                } else {
                    format!(
                        "Сбои подключения узла «{tag}» ({err_class}: +{dial_fail_delta} свежих)"
                    )
                }
            } else if en {
                format!("Outbound \"{tag}\" dial failures ({err_class}: {dial_fail})")
            } else {
                format!("Сбои подключения узла «{tag}» ({err_class}: {dial_fail} отказов)")
            };
            let detail = format_outbound_error_detail(err_class, err_detail, quic_audit, en);
            let mut evidence = json!({
                "tag": tag,
                "dial_ok": dial_ok,
                "dial_fail": dial_fail,
                "dial_ok_delta": dial_ok_delta,
                "dial_fail_delta": dial_fail_delta,
                "err_class": err_class,
            });
            if let Some(obj) = evidence.as_object_mut() {
                if let Some(p) = proto
                    && !p.is_empty()
                {
                    obj.insert("protocol".to_string(), json!(normalize_proto_label(p)));
                }
                if err_class == "quic_timeout" {
                    obj.insert("hint".to_string(), json!("udp_mtu_or_brutal_cc"));
                }
            }
            findings.push(DoctorFinding {
                id: format!("outbound_err_{err_class}_{tag}"),
                severity: "warning".to_string(),
                subsystem: "outbounds".to_string(),
                title,
                detail,
                quick_fix_id: suggested_fix,
                quick_fix_label: if en {
                    format!("Reset pool \"{tag}\"")
                } else {
                    format!("Сбросить пул «{tag}»")
                },
                evidence,
                ..Default::default()
            });
        }
        if let Some(age) = row.wg_age_secs
            && age > 180
        {
            findings.push(DoctorFinding {
                id: format!("outbound_wg_stale_{tag}"),
                severity: "warning".to_string(),
                subsystem: "outbounds".to_string(),
                title: if en {
                    format!("WireGuard \"{tag}\": stale handshake ({age}s)")
                } else {
                    format!("WireGuard «{tag}»: устаревший handshake ({age} с)")
                },
                detail: if en {
                    "Tunnel has not renewed keys for over 3 minutes; socket rebind recommended."
                } else {
                    "Туннель не обновлял ключи более 3 минут; рекомендуется rebind сокета."
                }
                .to_string(),
                quick_fix_id: format!("reset_outbound_pool:{tag}"),
                quick_fix_label: if en {
                    format!("Rebind WireGuard \"{tag}\"")
                } else {
                    format!("Rebind WireGuard «{tag}»")
                },
                evidence: json!({ "tag": tag, "handshake_age_secs": age }),
                ..Default::default()
            });
        }
    }

    for (group, dead) in &unselected_dead {
        let tags: Vec<&str> = dead.iter().map(|(tag, _, _)| *tag).collect();
        let worst = dead.iter().map(|(_, _, fail)| *fail).max().unwrap_or(0);
        findings.push(DoctorFinding {
            id: format!("outbound_pool_unselected_{group}"),
            severity: "warning".to_string(),
            subsystem: "outbounds".to_string(),
            title: if en {
                format!(
                    "{} unselected nodes of group \"{group}\" are unreachable ({worst} errors peak)",
                    tags.len()
                )
            } else {
                format!(
                    "{} не выбранных узлов группы «{group}» недоступны (пик {worst} отказов)",
                    tags.len()
                )
            },
            detail: if en {
                format!(
                    "These pool members are not selected right now; traffic uses another node: {}.",
                    tags.join(", ")
                )
            } else {
                format!(
                    "Эти узлы пула сейчас не выбраны, трафик идёт через другой узел: {}.",
                    tags.join(", ")
                )
            },
            quick_fix_id: String::new(),
            quick_fix_label: String::new(),
            evidence: json!({ "group": group, "nodes": tags, "count": tags.len() }),
            ..Default::default()
        });
    }

    // 8a-1. Outbound group flapping detector (rolling 10-minute `selected` transitions)
    append_group_flapping_findings(
        findings,
        live,
        quic_audit,
        &compiled_quic,
        &group_membership,
        &outbound_rows,
        en,
    );

    // 8a-2. Hysteria2 Brutal CC, MASQUE MTU, and aggressive urltest audit on QUIC groups
    append_quic_config_audit_findings(findings, quic_audit, &compiled_quic, en);

    // 8b. WARP Auto pool health, backoff, and explicit scanner availability
    #[cfg(feature = "warp-auto")]
    {
        let wa_now = unix_now_secs();
        for wa in crate::warp_auto::collect_all_public_statuses(state, d) {
            if !wa.enabled {
                continue;
            }
            if wa.next_allowed_scan_unix > wa_now {
                findings.push(DoctorFinding {
                    id: format!("warp_auto_backoff_{}", wa.source_id),
                    severity: "warning".to_string(),
                    subsystem: "outbounds".to_string(),
                    title: if en {
                        format!("WARP Auto \"{}\": scan error backoff active", wa.name)
                    } else {
                        format!(
                            "WARP Auto «{}»: активна пауза после ошибки сканирования",
                            wa.name
                        )
                    },
                    detail: wa.last_error.clone(),
                    evidence: json!({
                        "source_id": wa.source_id,
                        "consecutive_errors": wa.consecutive_scan_errors,
                        "next_allowed_scan_unix": wa.next_allowed_scan_unix,
                    }),
                    quick_fix_id: format!("repair_warp_auto:{}", wa.source_id),
                    quick_fix_label: if en {
                        format!("Reset backoff & scan \"{}\"", wa.name)
                    } else {
                        format!("Сбросить паузу и сканировать «{}»", wa.name)
                    },
                    ..Default::default()
                });
            }
            if wa.healthy_slots < usize::from(wa.target_count) || wa.degraded_slots > 0 {
                findings.push(DoctorFinding {
                    id: format!("warp_auto_pool_{}", wa.source_id),
                    severity: if wa.healthy_slots == 0 {
                        "critical"
                    } else {
                        "warning"
                    }
                    .to_string(),
                    subsystem: "outbounds".to_string(),
                    title: if en {
                        format!(
                            "WARP Auto \"{}\": {}/{} healthy slots ({} degraded)",
                            wa.name, wa.healthy_slots, wa.target_count, wa.degraded_slots
                        )
                    } else {
                        format!(
                            "WARP Auto «{}»: активных слотов {}/{} (деградировало: {})",
                            wa.name, wa.healthy_slots, wa.target_count, wa.degraded_slots
                        )
                    },
                    detail: if wa.last_error.is_empty() {
                        if en {
                            "Run WARP Auto scan to populate or repair degraded pool slots."
                                .to_string()
                        } else {
                            "Запустите сканирование WARP Auto для заполнения или замены проблемных слотов."
                                .to_string()
                        }
                    } else {
                        wa.last_error.clone()
                    },
                    evidence: json!({
                        "source_id": wa.source_id,
                        "healthy_slots": wa.healthy_slots,
                        "target_count": wa.target_count,
                        "degraded_slots": wa.degraded_slots,
                    }),
                    quick_fix_id: format!("repair_warp_auto:{}", wa.source_id),
                    quick_fix_label: if en {
                        format!("Repair WARP Auto \"{}\"", wa.name)
                    } else {
                        format!("Восстановить WARP Auto «{}»", wa.name)
                    },
                    ..Default::default()
                });
            }
        }
    }

    if has_true_failover_backup(failover_val) {
        findings.push(DoctorFinding {
            id: "failover_on_backup".to_string(),
            severity: "warning".to_string(),
            subsystem: "failover".to_string(),
            title: "Группа балансировки переключена на резервный узел".to_string(),
            detail: "Основной узел недоступен или показал высокий RTT.".to_string(),
            quick_fix_id: "restore_primary_failover".to_string(),
            quick_fix_label: "Проверить и вернуть основной узел".to_string(),
            ..Default::default()
        });
    }

    let anom_hosts = anomalies_val
        .as_ref()
        .and_then(|a| a.get("hosts"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !anom_hosts.is_empty() {
        let top_host = anom_hosts[0]
            .get("host")
            .and_then(Value::as_str)
            .unwrap_or("");
        findings.push(DoctorFinding {
            id: "anomalies_hosts".to_string(),
            severity: "info".to_string(),
            subsystem: "outbounds".to_string(),
            title: format!(
                "Аномалии соединений на {} хостах (например, {})",
                anom_hosts.len(),
                top_host
            ),
            detail: format_anomalies_detail(&anom_hosts),
            quick_fix_id: String::new(),
            quick_fix_label: String::new(),
            evidence: json!({ "count": anom_hosts.len(), "top": anom_hosts.first() }),
            ..Default::default()
        });
    }

    // 9. Outbound sources empty cache check
    for (src_id, src_name) in empty_subs {
        findings.push(DoctorFinding {
            id: format!("sub_empty_{src_id}"),
            severity: "warning".to_string(),
            subsystem: "subscriptions".to_string(),
            title: format!("Подписка «{src_name}» не содержит кэшированных узлов"),
            detail: "Обновите подписку для загрузки актуального списка узлов.".to_string(),
            quick_fix_id: "update_subscriptions".to_string(),
            quick_fix_label: "Обновить подписки".to_string(),
            ..Default::default()
        });
    }

    DoctorSec7To9 {
        pressure,
        fd_open,
        fd_limit,
        nat_evictions,
        cap_drops,
        anom_hosts,
    }
}

#[inline(never)]
pub(super) fn doctor_check_offload_and_platform(
    ctx: &DoctorEvalCtx<'_>,
    findings: &mut Vec<DoctorFinding>,
) -> DoctorSec10To11b {
    let state = ctx.state;
    let d = ctx.d;
    let live = ctx.live;
    let odhcpd_present = ctx.odhcpd_present;
    let dhcp_raw = ctx.dhcp_raw;
    let fw4_guard_ok = ctx.fw4_guard_ok;
    let legacy_notrack_active = ctx.legacy_notrack_active;
    let pctx = ctx.pctx;
    let dnsmasq_cascade_override = ctx.dnsmasq_cascade_override;
    let is_entware = ctx.is_entware;
    let effective_nft_table_active = ctx.effective_nft_table_active;
    let en = ctx.en;
    let proxy_mode = ctx.proxy_mode;
    let smart_queue = ctx.smart_queue;
    #[allow(unused_variables)]
    let fakeip_enabled = ctx.fakeip_enabled;
    // 10. Firewall flow offloading compatibility check (OpenWrt fw4 only; skipped on Entware)
    let (sw_offload, hw_offload) = if is_entware {
        (false, false)
    } else {
        read_firewall_flow_offloading()
    };
    let offload_any = !is_entware && (sw_offload || hw_offload);
    let flow_offload_sqm_conflict = offload_any && smart_queue;
    let flow_offload_guard_missing = offload_any
        && !smart_queue
        && matches!(proxy_mode, "tproxy" | "ebpf" | "redirect" | "tun")
        && !fw4_guard_ok;
    if flow_offload_sqm_conflict {
        findings.push(DoctorFinding {
            id: "flow_offloading_conflict".to_string(),
            severity: "warning".to_string(),
            subsystem: "firewall".to_string(),
            title: if en {
                "Firewall Flow Offloading is enabled (conflicts with SQM)"
            } else {
                "Включён Flow Offloading в Firewall (конфликт с SQM)"
            }
            .to_string(),
            detail: if en {
                "Hardware/software Flow Offloading bypasses SQM/CAKE traffic shaping queues."
            } else {
                "Аппаратный/программный Flow Offloading обходит очереди SQM/CAKE."
            }
            .to_string(),
            quick_fix_id: "disable_flow_offloading".to_string(),
            quick_fix_label: if en {
                "Disable Flow Offloading"
            } else {
                "Отключить Flow Offloading"
            }
            .to_string(),
            ..Default::default()
        });
    } else if flow_offload_guard_missing {
        let selective = crate::net_stack::selective_tproxy_active(d);
        findings.push(DoctorFinding {
            id: "flow_offloading_guard_missing".to_string(),
            severity: "warning".to_string(),
            subsystem: "firewall".to_string(),
            title: if en {
                "Flow Offloading guard is missing or incomplete in fw4"
            } else {
                "Защита Flow Offloading для fw4 отсутствует или неполна"
            }
            .to_string(),
            detail: if en {
                if selective {
                    "Selective TProxy is active: direct LAN/WAN traffic bypasses TProxy and retains Flow Offloading, but 10-tachyon-offload.nft is still required to keep proxied/FakeIP/DNS flows out of @ft."
                } else {
                    "Full TProxy capture routes WAN flows through tachyon-core userspace; install 10-tachyon-offload.nft so proxied/DNS flows bypass @ft (enable Selective TProxy in Settings to offload direct traffic)."
                }
            } else if selective {
                "Включён селективный TProxy: прямой LAN/WAN трафик не заходит в TProxy и ускоряется через Flow Offloading, но файл 10-tachyon-offload.nft необходим для исключения FakeIP/DNS и проксируемых потоков из @ft."
            } else {
                "Полный перехват TProxy направляет весь WAN-трафик через userspace ядра; установите 10-tachyon-offload.nft (или включите селективный TProxy в настройках для ускорения прямого трафика)."
            }
            .to_string(),
            quick_fix_id: "sync_flow_offload_guard".to_string(),
            quick_fix_label: if en {
                "Install Flow Offloading guard"
            } else {
                "Установить защиту Flow Offloading"
            }
            .to_string(),
            ..Default::default()
        });
    }

    // 10b. Legacy `inet tachyon_raw` notrack table (older builds): untracked BYPASS_FWMARK
    // sockets lose their replies in fw4, so DNS/DoH/rule-sets/proxy dials time out while WAN works.
    if legacy_notrack_active {
        findings.push(DoctorFinding {
            id: "legacy_bypass_notrack_active".to_string(),
            severity: "critical".to_string(),
            subsystem: "firewall".to_string(),
            title: if en {
                "Legacy tachyon_raw notrack table breaks core outbound connections"
            } else {
                "Устаревшая таблица notrack tachyon_raw обрывает исходящие соединения ядра"
            }
            .to_string(),
            detail: if en {
                "Table inet tachyon_raw removes conntrack from sockets marked 0x40000000 (BYPASS_FWMARK). fw4 drops the replies as invalid: DNS, DoH, rule-set downloads and all proxy dials fail while WAN itself is healthy. The fix deletes the table and rebuilds the network stack."
            } else {
                "Таблица inet tachyon_raw снимает conntrack с сокетов с меткой 0x40000000 (BYPASS_FWMARK). Ответные пакеты fw4 отбрасывает как invalid: DNS, DoH, загрузка rule-set и все прокси-соединения ядра падают, хотя WAN работает. Исправление удаляет таблицу и пересобирает сетевой стек."
            }
            .to_string(),
            quick_fix_id: "heal_network_stack".to_string(),
            quick_fix_label: if en {
                "Rebuild network stack"
            } else {
                "Пересобрать сетевой стек"
            }
            .to_string(),
            root_cause: true,
            ..Default::default()
        });
    }

    append_fastnat_and_deleted_binary_findings(
        is_entware,
        proxy_mode,
        keenetic_fastnat_enabled(),
        running_deleted_binary(),
        en,
        findings,
    );
    append_ip_symlink_busybox_finding(
        crate::net_stack::detect_busybox_clobbered_ip_symlink(),
        en,
        findings,
    );

    // 11. odhcpd IPv6 DNS check (OpenWrt only; skipped on Entware)
    let wan6_doc = crate::store::probe_wan6_runtime_state();
    let ipv6_state_doc =
        crate::store::resolve_effective_ipv6_state(&d.settings, wan6_doc.wan6_available);
    let (odhcpd_ok, odhcpd_detail) = if is_entware {
        (
            true,
            if en {
                "Entware environment: OpenWrt odhcpd check not applicable"
            } else {
                "Среда Entware: проверка OpenWrt odhcpd не применяется"
            }
            .to_string(),
        )
    } else if cfg!(windows) {
        (
            true,
            if en {
                "Windows test mode: odhcpd skipped"
            } else {
                "Windows test mode: odhcpd пропущен"
            }
            .to_string(),
        )
    } else if d.settings.dont_touch_dhcp {
        (
            true,
            if en {
                "DHCP/odhcpd management disabled (dont_touch_dhcp)"
            } else {
                "Управление DHCP/odhcpd отключено (dont_touch_dhcp)"
            }
            .to_string(),
        )
    } else if !ipv6_state_doc.is_active() {
        (
            true,
            if en {
                "IPv6 inactive: odhcpd IPv6 DNS check skipped"
            } else {
                "IPv6 неактивен: проверка odhcpd IPv6 DNS пропущена"
            }
            .to_string(),
        )
    } else {
        evaluate_odhcpd_ipv6_dns_lang(dhcp_raw, odhcpd_present, en)
    };
    if !odhcpd_ok {
        findings.push(DoctorFinding {
            id: "odhcpd_ipv6_dns_missing".to_string(),
            severity: "warning".to_string(),
            subsystem: "dhcp".to_string(),
            title: if en {
                "IPv6 DNS is not configured in odhcpd for LAN"
            } else {
                "Не настроен IPv6 DNS в odhcpd для LAN"
            }
            .to_string(),
            detail: odhcpd_detail.clone(),
            quick_fix_id: "fix_odhcpd_ipv6_dns".to_string(),
            quick_fix_label: if en {
                "Configure IPv6 DNS in odhcpd"
            } else {
                "Настроить IPv6 DNS в odhcpd"
            }
            .to_string(),
            ..Default::default()
        });
    }

    let resolv_ok = if cfg!(windows) || is_entware {
        true
    } else {
        std::fs::read_to_string("/etc/resolv.conf")
            .map(|raw| {
                let has_ns = raw.lines().any(|l| {
                    let t = l.trim();
                    !t.is_empty() && !t.starts_with('#') && t.starts_with("nameserver")
                });
                if !has_ns {
                    return false;
                }
                if !d.settings.dont_touch_dhcp {
                    raw.contains("127.0.0.1") || raw.contains("::1")
                } else {
                    true
                }
            })
            .unwrap_or(false)
    };
    if !resolv_ok {
        findings.push(DoctorFinding {
            id: "resolv_conf_invalid".to_string(),
            severity: "warning".to_string(),
            subsystem: "dns".to_string(),
            title: if en {
                "Invalid system /etc/resolv.conf"
            } else {
                "Некорректный системный /etc/resolv.conf"
            }
            .to_string(),
            detail: if en {
                "Router host resolver does not point to local DNS (127.0.0.1) or is missing."
            } else {
                "Резолвер хоста роутера не указывает на локальный DNS (127.0.0.1) или отсутствует."
            }
            .to_string(),
            quick_fix_id: "fix_resolv_symlink".to_string(),
            quick_fix_label: if en {
                "Repair symlink"
            } else {
                "Починить симлинк"
            }
            .to_string(),
            ..Default::default()
        });
    }

    let (dnsmasq_cascade_ok, dnsmasq_cascade_reason) = if is_entware
        || d.settings.dont_touch_dhcp
        || dnsmasq_adguard_mode_from_dhcp_config(dhcp_raw)
    {
        (true, None)
    } else if let Some(status) = dnsmasq_cascade_override {
        status.evaluate()
    } else if cfg!(windows) {
        (true, None)
    } else {
        net_stack::collect_dnsmasq_cascade_local_status(std::path::Path::new("/tmp")).evaluate()
    };
    if !dnsmasq_cascade_ok && !is_entware {
        let is_hard_error = matches!(
            dnsmasq_cascade_reason,
            Some("dns_refused" | "dns_timeout" | "dnsmasq_stopped")
        );
        let cascade_detail = match dnsmasq_cascade_reason {
            Some("dns_refused") => {
                if en {
                    "dnsmasq on 127.0.0.1:53 replied REFUSED — upstream 127.0.0.42#53 is not active in the running dnsmasq process."
                } else {
                    "dnsmasq на 127.0.0.1:53 отвечает REFUSED — запущенный процесс dnsmasq работает без upstream 127.0.0.42#53."
                }
            }
            Some("dns_timeout") => {
                if en {
                    "dnsmasq on 127.0.0.1:53 did not answer a live DNS probe."
                } else {
                    "dnsmasq на 127.0.0.1:53 не отвечает на DNS-запрос."
                }
            }
            Some("dnsmasq_stale") => {
                if en {
                    "Running dnsmasq process started before /tmp/dnsmasq*.d/tachyon.conf was updated and must be restarted."
                } else {
                    "Процесс dnsmasq запущен до обновления /tmp/dnsmasq*.d/tachyon.conf и не перечитал конфигурацию."
                }
            }
            Some("dnsmasq_stopped") => {
                if en {
                    "dnsmasq process is not running."
                } else {
                    "Процесс dnsmasq не запущен."
                }
            }
            _ => {
                if en {
                    "Drop-in /tmp/dnsmasq*.d/tachyon.conf is missing or dnsmasq is out of sync."
                } else {
                    "Отсутствует drop-in /tmp/dnsmasq*.d/tachyon.conf или dnsmasq рассинхронизирован."
                }
            }
        };
        findings.push(DoctorFinding {
            id: "dnsmasq_cascade_broken".to_string(),
            severity: if is_hard_error { "critical" } else { "warning" }.to_string(),
            subsystem: "dns".to_string(),
            title: if en {
                "dnsmasq -> 127.0.0.42#53 cascade is broken"
            } else {
                "Нарушен каскад dnsmasq -> 127.0.0.42#53"
            }
            .to_string(),
            detail: cascade_detail.to_string(),
            quick_fix_id: "fix_dnsmasq".to_string(),
            quick_fix_label: if en {
                "Restart dnsmasq"
            } else {
                "Перезапустить dnsmasq"
            }
            .to_string(),
            ..Default::default()
        });
    }

    // 11b. Entware / Keenetic / USB runtime & kernel checks
    if is_entware {
        if !pctx.has_iptables {
            findings.push(DoctorFinding {
                id: "entware_iptables_missing".to_string(),
                severity: "critical".to_string(),
                subsystem: "nftables".to_string(),
                title: if en {
                    "iptables utility is not available in Entware"
                } else {
                    "Утилита iptables не найдена в среде Entware"
                }
                .to_string(),
                detail: if en {
                    "Install iptables (opkg install iptables) or verify firmware netfilter support."
                } else {
                    "Установите iptables (opkg install iptables) или проверьте поддержку netfilter в прошивке."
                }
                .to_string(),
                quick_fix_id: "install_entware_netfilter_pkgs".to_string(),
                quick_fix_label: if en {
                    "Install iptables/ipset (opkg)"
                } else {
                    "Установить iptables/ipset (opkg)"
                }
                .to_string(),
                ..Default::default()
            });
        }
        if !pctx.has_ipset {
            findings.push(DoctorFinding {
                id: "entware_ipset_missing".to_string(),
                severity: "warning".to_string(),
                subsystem: "nftables".to_string(),
                title: if en {
                    "ipset utility is not installed in Entware"
                } else {
                    "Утилита ipset не установлена в Entware"
                }
                .to_string(),
                detail: if en {
                    "Install ipset (opkg install ipset) for atomic bypass and routing subnet sets."
                } else {
                    "Установите ipset (opkg install ipset) для атомарных наборов подсетей и исключений."
                }
                .to_string(),
                quick_fix_id: "install_entware_netfilter_pkgs".to_string(),
                quick_fix_label: if en {
                    "Install ipset (opkg)"
                } else {
                    "Установить ipset (opkg)"
                }
                .to_string(),
                ..Default::default()
            });
        }
        if proxy_mode == "tun" && !pctx.has_dev_tun {
            findings.push(DoctorFinding {
                id: "entware_tun_missing".to_string(),
                severity: "critical".to_string(),
                subsystem: "nftables".to_string(),
                title: if en {
                    "/dev/net/tun device is unavailable for TUN mode"
                } else {
                    "Устройство /dev/net/tun недоступно для режима TUN"
                }
                .to_string(),
                detail: if en {
                    "Kernel TUN module is missing or /dev/net/tun was not created. Load the tun kernel module or switch proxy mode to TProxy."
                } else {
                    "Модуль ядра tun не загружен или отсутствует /dev/net/tun. Включите модуль ядра tun в прошивке или переключите режим на TProxy."
                }
                .to_string(),
                quick_fix_id: "repair_tun_or_switch_tproxy".to_string(),
                quick_fix_label: if en {
                    "Load TUN or switch to TProxy"
                } else {
                    "Загрузить TUN или перейти на TProxy"
                }
                .to_string(),
                ..Default::default()
            });
        }
        let runtime_on_opt = {
            let s = pctx.runtime_dir.to_string_lossy();
            s == "/opt" || s.starts_with("/opt/")
        };
        if !pctx.runtime_tmpfs_ok || runtime_on_opt {
            findings.push(DoctorFinding {
                id: "entware_runtime_not_tmpfs".to_string(),
                severity: "warning".to_string(),
                subsystem: "resources".to_string(),
                title: if en {
                    "Runtime state directory is not on RAM tmpfs"
                } else {
                    "Каталог временных данных не размещён в RAM tmpfs"
                }
                .to_string(),
                detail: if en {
                    format!(
                        "runtime_state_dir ({}) is located on persistent storage instead of RAM tmpfs (/var/run or /tmp), which accelerates USB/flash wear.",
                        pctx.runtime_dir.display()
                    )
                } else {
                    format!(
                        "Каталог runtime_state_dir ({}) размещён на постоянном накопителе вместо RAM tmpfs (/var/run или /tmp), что ускоряет износ USB/флеш-памяти.",
                        pctx.runtime_dir.display()
                    )
                },
                quick_fix_id: String::new(),
                quick_fix_label: String::new(),
                ..Default::default()
            });
        }
        if !pctx.storage.is_posix
            && (!pctx.storage.fs_type.is_empty()
                || pctx.storage.kind == crate::platform::StorageKind::UsbExternal)
        {
            findings.push(DoctorFinding {
                id: "entware_non_posix_storage".to_string(),
                severity: "critical".to_string(),
                subsystem: "resources".to_string(),
                title: if en {
                    "Non-POSIX filesystem detected on Entware storage"
                } else {
                    "Обнаружена не-POSIX файловая система на накопителе Entware"
                }
                .to_string(),
                detail: if en {
                    format!(
                        "Mount {} uses filesystem '{}' (FAT/NTFS/exFAT lacks POSIX permissions, symlinks, and atomic rename guarantees). Format the USB drive to ext4.",
                        pctx.storage.mount_point, pctx.storage.fs_type
                    )
                } else {
                    format!(
                        "Точка монтирования {} использует ФС '{}' (FAT/NTFS/exFAT не поддерживает права доступа POSIX, симлинки и надёжный атомарный rename). Рекомендуется переформатировать USB-накопитель в ext4.",
                        pctx.storage.mount_point, pctx.storage.fs_type
                    )
                },
                quick_fix_id: String::new(),
                quick_fix_label: String::new(),
                ..Default::default()
            });
        }
        let has_tproxy_hook_issues = !effective_nft_table_active
            || findings.iter().any(|f| {
                f.severity == "critical" && (f.subsystem == "nftables" || f.subsystem == "routing")
            });
        if pctx.platform.is_keenetic()
            && proxy_mode == "tproxy"
            && has_tproxy_hook_issues
            && keenetic_hardware_ppe_suspected() != Some(false)
        {
            findings.push(DoctorFinding {
                id: "keenetic_tproxy_ppe_hint".to_string(),
                severity: "info".to_string(),
                subsystem: "nftables".to_string(),
                title: if en {
                    "Keenetic TProxy: verify Hardware NAT acceleration (PPE)"
                } else {
                    "Keenetic TProxy: проверьте аппаратное ускорение NAT (PPE)"
                }
                .to_string(),
                detail: if en {
                    "Hardware NAT offloading (PPE) on Keenetic can bypass iptables TPROXY hooks for forwarded flows. If PPE is already disabled (`no ppe`), ignore this notice; otherwise disable hardware PPE acceleration in router settings or switch proxy mode to TUN."
                } else {
                    "Аппаратное ускорение NAT (PPE) на роутерах Keenetic может пропускать транзитные потоки мимо правил iptables TPROXY. Если PPE уже отключено (`no ppe`), просто проигнорируйте эту подсказку; иначе отключите аппаратное PPE в настройках роутера или переключите режим на TUN."
                }
                .to_string(),
                ..Default::default()
            });
        }
    }

    let eff_dns_doc = crate::store::effective_dns_strategy(&d.settings, ipv6_state_doc);
    let core_cfg_doc =
        crate::core_mgr::CoreManager::effective_core_config_path_for(state, &d.settings);
    if live.core_running
        && d.settings.fakeip_enabled
        && ipv6_state_doc.is_active()
        && eff_dns_doc != "ipv4_only"
        && !crate::core_mgr::CoreManager::core_config_ipv6_matches(&core_cfg_doc, d, ipv6_state_doc)
    {
        findings.push(DoctorFinding {
            id: "fakeip6_config_drift".to_string(),
            severity: "warning".to_string(),
            subsystem: "dns".to_string(),
            title: if en {
                "FakeIPv6 core config is out of sync with active IPv6 state"
            } else {
                "FakeIPv6 в конфиге ядра не синхронизирован с активным IPv6"
            }
            .to_string(),
            detail: if en {
                format!(
                    "{} is missing the current inet6_range for FakeIPv6 while IPv6 state is {}.",
                    core_cfg_doc.display(),
                    ipv6_state_doc.as_str()
                )
            } else {
                format!(
                    "В {} отсутствует актуальный inet6_range для FakeIPv6 при активном состоянии IPv6 ({}).",
                    core_cfg_doc.display(),
                    ipv6_state_doc.as_str()
                )
            },
            quick_fix_id: "doctor_fix".to_string(),
            quick_fix_label: if en {
                "Auto-repair config and IPv6 (doctor --fix)"
            } else {
                "Автовосстановление конфига и IPv6 (doctor --fix)"
            }
            .to_string(),
            ..Default::default()
        });
    }

    DoctorSec10To11b {
        offload_any,
        flow_offload_sqm_conflict,
        flow_offload_guard_missing,
        odhcpd_ok,
        odhcpd_detail,
        resolv_ok,
        dnsmasq_cascade_ok,
        dnsmasq_cascade_reason,
    }
}

#[inline(never)]
pub(super) fn doctor_check_runtime_and_rulesets(
    ctx: &DoctorEvalCtx<'_>,
    findings: &mut Vec<DoctorFinding>,
) {
    let d = ctx.d;
    #[cfg(target_os = "linux")]
    let live = ctx.live;
    let pctx = ctx.pctx;
    #[cfg(target_os = "linux")]
    let is_entware = ctx.is_entware;
    let en = ctx.en;
    #[cfg(target_os = "linux")]
    let proxy_mode = ctx.proxy_mode;
    let enable_watchdog = ctx.enable_watchdog;
    // 12. Extra runtime checks: tmpfs space, watchdog, autostart, routing table rules, route_guard, rule-sets
    if let Some((avail_b, total_b, free_pct)) = crate::sys_info::stat_fs_free_pct(&pctx.runtime_dir)
        && free_pct < 15
    {
        findings.push(DoctorFinding {
            id: "tmpfs_low_space".to_string(),
            severity: if free_pct < 8 { "critical" } else { "warning" }.to_string(),
            subsystem: "resources".to_string(),
            title: if en {
                format!("Low free space in RAM tmpfs ({free_pct}%)")
            } else {
                format!("Мало свободного места в RAM tmpfs ({free_pct}%)")
            },
            detail: format!(
                "{}: {} MB / {} MB",
                pctx.runtime_dir.display(),
                avail_b / (1024 * 1024),
                total_b / (1024 * 1024)
            ),
            quick_fix_id: "cleanup_tmpfs_artifacts".to_string(),
            quick_fix_label: if en {
                "Clean up tmpfs artifacts"
            } else {
                "Очистить временные файлы tmpfs"
            }
            .to_string(),
            evidence: json!({ "path": pctx.runtime_dir.display().to_string(), "free_pct": free_pct, "avail_bytes": avail_b, "total_bytes": total_b }),
            ..Default::default()
        });
    }

    if !enable_watchdog {
        findings.push(DoctorFinding {
            id: "watchdog_disabled".to_string(),
            severity: "info".to_string(),
            subsystem: "watchdog".to_string(),
            title: if en {
                "Autonomous Watchdog is disabled"
            } else {
                "Автономный Watchdog отключён"
            }
            .to_string(),
            detail: if en {
                "Self-healing, LKG auto-rollback, and runtime drift repair are paused."
            } else {
                "Самовосстановление, автооткат к LKG и контроль дрейфа правил приостановлены."
            }
            .to_string(),
            quick_fix_id: "start_watchdog".to_string(),
            quick_fix_label: if en {
                "Enable Watchdog"
            } else {
                "Включить Watchdog"
            }
            .to_string(),
            ..Default::default()
        });
    }

    #[cfg(target_os = "linux")]
    if !cfg!(test) {
        let init_script = &crate::platform::paths().init_script;
        if init_script.exists() {
            let autostart_ok = if is_entware {
                use std::os::unix::fs::PermissionsExt;
                std::fs::metadata(init_script)
                    .map(|m| m.permissions().mode() & 0o111 != 0)
                    .unwrap_or(true)
            } else {
                std::fs::read_dir("/etc/rc.d")
                    .ok()
                    .map(|rd| {
                        rd.flatten().any(|e| {
                            let n = e.file_name().to_string_lossy().into_owned();
                            n.starts_with('S') && n.ends_with("tachyon")
                        })
                    })
                    .unwrap_or(true)
            };
            if !autostart_ok {
                findings.push(DoctorFinding {
                    id: "autostart_disabled".to_string(),
                    severity: "info".to_string(),
                    subsystem: "service".to_string(),
                    title: if en {
                        "Tachyon service autostart is disabled"
                    } else {
                        "Автозапуск службы Tachyon отключён"
                    }
                    .to_string(),
                    detail: if en {
                        "Tachyon will not start automatically after router reboot."
                    } else {
                        "Служба Tachyon не запустится автоматически после перезагрузки роутера."
                    }
                    .to_string(),
                    quick_fix_id: "enable_autostart".to_string(),
                    quick_fix_label: if en {
                        "Enable autostart"
                    } else {
                        "Включить автозапуск"
                    }
                    .to_string(),
                    ..Default::default()
                });
            }
        }
    }

    #[cfg(feature = "monitoring-full")]
    {
        let prep = crate::config_gen::PreparedSources::build(d);
        let rg = crate::route_guard::analyze_route_guard(d, &prep);
        let severe_rg: Vec<_> = rg
            .iter()
            .filter(|f| f.severity == "warning" || f.severity == "error")
            .collect();
        if !severe_rg.is_empty() {
            let summary_list: Vec<String> = severe_rg
                .iter()
                .take(4)
                .map(|f| f.message.clone())
                .collect();
            findings.push(DoctorFinding {
                id: "route_guard_conflict".to_string(),
                severity: "warning".to_string(),
                subsystem: "routing".to_string(),
                title: if en {
                    format!(
                        "Routing rule order conflicts detected ({})",
                        severe_rg.len()
                    )
                } else {
                    format!(
                        "Обнаружены конфликты порядка секций маршрутизации ({})",
                        severe_rg.len()
                    )
                },
                detail: summary_list.join(" | "),
                quick_fix_id: "fix_route_guard_order".to_string(),
                quick_fix_label: if en {
                    "Fix section order"
                } else {
                    "Исправить порядок секций"
                }
                .to_string(),
                evidence: json!({
                    "count": severe_rg.len(),
                    "items": severe_rg.iter().take(6).map(|f| &f.message).collect::<Vec<_>>(),
                }),
                ..Default::default()
            });
        }
    }

    #[cfg(target_os = "linux")]
    if !cfg!(test) && live.core_running && matches!(proxy_mode, "tproxy" | "tun" | "ebpf") {
        let ip_bin = if Path::new("/usr/sbin/ip").is_file() {
            "/usr/sbin/ip"
        } else {
            "ip"
        };
        let rule_out = std::process::Command::new(ip_bin)
            .args(["rule", "show"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let route_out = std::process::Command::new(ip_bin)
            .args(["route", "show", "table", "100"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        if let Err(err_msg) = check_routing_table_rules_output(&rule_out, &route_out, proxy_mode) {
            findings.push(DoctorFinding {
                id: "routing_table_drift".to_string(),
                severity: "critical".to_string(),
                subsystem: "nftables".to_string(),
                title: if en {
                    "Policy routing rules (ip rule / table 100) are missing"
                } else {
                    "Отсутствуют правила маршрутизации политики (ip rule / table 100)"
                }
                .to_string(),
                detail: err_msg,
                quick_fix_id: "heal_network_stack".to_string(),
                quick_fix_label: if en {
                    "Restore network stack"
                } else {
                    "Восстановить сетевой стек"
                }
                .to_string(),
                ..Default::default()
            });
        }
    }

    // Ruleset integrity check: empty (0-byte) or missing local .trs/.srs files
    {
        let rulesets_dir = effective_rulesets_dir(&d.settings);
        let mut bad_rulesets: Vec<String> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&rulesets_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(ext.as_str(), "trs" | "srs")
                    && let Ok(meta) = entry.metadata()
                    && meta.is_file()
                    && meta.len() == 0
                {
                    bad_rulesets.push(entry.file_name().to_string_lossy().into_owned());
                }
            }
        }
        if !cfg!(test) && rulesets_dir.is_dir() {
            let mut active_lists: std::collections::BTreeSet<&str> =
                std::collections::BTreeSet::new();
            for s in d.sections.iter().filter(|s| s.enabled) {
                for name in &s.community_lists {
                    let t = name.trim();
                    if !t.is_empty() {
                        active_lists.insert(t);
                    }
                }
            }
            for c in d.conditions.iter().filter(|c| c.enabled) {
                for name in &c.community_lists {
                    let t = name.trim();
                    if !t.is_empty() {
                        active_lists.insert(t);
                    }
                }
            }
            for name in active_lists {
                let trs = rulesets_dir.join(format!("{name}.trs"));
                let srs = rulesets_dir.join(format!("{name}.srs"));
                let ok_trs = trs.metadata().map(|m| m.len() > 0).unwrap_or(false);
                let ok_srs = srs.metadata().map(|m| m.len() > 0).unwrap_or(false);
                if !ok_trs && !ok_srs {
                    let fname = format!("{name}.trs");
                    if !bad_rulesets.contains(&fname) {
                        bad_rulesets.push(fname);
                    }
                }
            }
        }
        if !bad_rulesets.is_empty() {
            bad_rulesets.sort();
            let preview = bad_rulesets
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            findings.push(DoctorFinding {
                id: "ruleset_missing_or_corrupt".to_string(),
                severity: "warning".to_string(),
                subsystem: "routing".to_string(),
                title: if en {
                    format!("Missing or empty rule-set files ({})", bad_rulesets.len())
                } else {
                    format!(
                        "Отсутствуют или повреждены файлы наборов правил ({})",
                        bad_rulesets.len()
                    )
                },
                detail: preview,
                quick_fix_id: "update_rulesets".to_string(),
                quick_fix_label: if en {
                    "Update rule-sets"
                } else {
                    "Обновить наборы правил"
                }
                .to_string(),
                evidence: json!({
                    "dir": rulesets_dir.to_string_lossy(),
                    "files": bad_rulesets.iter().take(12).collect::<Vec<_>>(),
                }),
                ..Default::default()
            });
        }
    }

    #[cfg(feature = "stream")]
    if !cfg!(test)
        && d.settings.stream_enabled
        && crate::sys_info::count_running_processes_by_name("tachyon-stream") == 0
    {
        findings.push(DoctorFinding {
            id: "stream_service_down".to_string(),
            severity: "warning".to_string(),
            subsystem: "core".to_string(),
            title: if en {
                "Companion stream service is stopped"
            } else {
                "Сервис tachyon-stream остановлен"
            }
            .to_string(),
            detail: if en {
                "stream_enabled is on in settings, but tachyon-stream process is not running."
            } else {
                "В настройках включён stream_enabled, но процесс tachyon-stream не запущен."
            }
            .to_string(),
            quick_fix_id: "restart_stream_service".to_string(),
            quick_fix_label: if en {
                "Restart stream service"
            } else {
                "Перезапустить tachyon-stream"
            }
            .to_string(),
            ..Default::default()
        });
    }
}

#[inline(never)]
pub(super) fn doctor_build_pipeline_and_summary<'a>(
    ctx: &'a DoctorEvalCtx<'a>,
    findings: &mut [DoctorFinding],
    s1_4: &DoctorSec1To4,
    s5_6: &DoctorSec5To6,
    s7_9: &DoctorSec7To9<'_>,
) -> DoctorSummary<'a> {
    let d = ctx.d;
    let live = ctx.live;
    let flight_val = ctx.flight_val;
    let failover_val = ctx.failover_val;
    let is_iptables = ctx.is_iptables;
    let effective_nft_table_active = ctx.effective_nft_table_active;
    let en = ctx.en;
    let proxy_mode = ctx.proxy_mode;
    let checks_total = ctx.checks_total;
    let bin_check_res = &s1_4.bin_check_res;
    let config_drift = s1_4.config_drift;
    let dns_upstream_warning = s5_6.dns_upstream_warning;
    let fip_used = s5_6.fip_used;
    let fip_cap = s5_6.fip_cap;
    let pressure = s7_9.pressure;
    let fd_open = s7_9.fd_open;
    let fd_limit = s7_9.fd_limit;
    // Resolving that still answers probes (FakeIP/cache) means partially
    // unreachable DNS upstreams are not a resolver failure: keep their counters
    // visible but out of the score.
    let root_causes = apply_causal_suppression(findings, live.dns_healthy);
    let active_findings_count = findings
        .iter()
        .filter(|f| f.suppressed_by.is_none())
        .count();
    let checks_passed = checks_total.saturating_sub(active_findings_count.min(checks_total));
    let healthy = !findings
        .iter()
        .any(|f| f.suppressed_by.is_none() && f.severity == "critical");

    let node_status = |match_ids: &[&str], sub: &str| -> (&'static str, bool) {
        let matching: Vec<&DoctorFinding> = findings
            .iter()
            .filter(|f| f.subsystem == sub || match_ids.iter().any(|p| f.id.starts_with(p)))
            .collect();
        if matching.is_empty() {
            return ("ok", false);
        }
        if matching.iter().all(|f| f.suppressed_by.is_some()) {
            return ("suppressed", false);
        }
        let is_root = matching.iter().any(|f| f.root_cause);
        if matching
            .iter()
            .any(|f| f.suppressed_by.is_none() && f.severity == "critical")
        {
            ("err", is_root)
        } else {
            ("warn", is_root)
        }
    };

    let pipeline_specs = [
        (
            "wan",
            "WAN",
            &["wan_down"][..],
            "wan",
            format!("{} мс", live.wan_probe_ms),
        ),
        (
            "clock",
            "Часы",
            &["clock_skew"][..],
            "time",
            "NTP sync".to_string(),
        ),
        (
            "binary",
            "Бинарник",
            &["core_binary_corrupt"][..],
            "binary",
            if bin_check_res.is_ok() {
                "ELF/PE OK".into()
            } else {
                "Повреждён".into()
            },
        ),
        (
            "core_process",
            "Ядро",
            &["core_stopped"][..],
            "core",
            if live.core_running {
                format!("PID {}", live.core_pid.unwrap_or(0))
            } else {
                "Остановлено".into()
            },
        ),
        (
            "config_sync",
            "Конфиг",
            &["config_drift"][..],
            "config_sync",
            if config_drift {
                "Drift".into()
            } else {
                "Синхронизирован".into()
            },
        ),
        (
            "nftables",
            if is_iptables { "iptables" } else { "nftables" },
            if is_iptables {
                &[
                    "nft_missing",
                    "entware_iptables_missing",
                    "entware_ipset_missing",
                    "entware_tun_missing",
                ][..]
            } else {
                &["nft_missing", "flow_offloading"][..]
            },
            "nftables",
            if effective_nft_table_active {
                if is_iptables && proxy_mode != "tproxy" {
                    format!("iptables ({proxy_mode})")
                } else {
                    "TProxy :1602".into()
                }
            } else {
                proxy_mode.to_string()
            },
        ),
        (
            "dns_fakeip",
            "DNS/FakeIP",
            &["dns_", "fakeip_", "bootstrap_dns"][..],
            "dns",
            format!("{} мс · {fip_used}/{fip_cap}", live.dns_probe_ms),
        ),
        (
            "outbounds",
            "Узлы",
            &["outbound_", "failover_", "anomalies_"][..],
            "outbounds",
            format!(
                "Ошибок: {}",
                flight_val
                    .as_ref()
                    .and_then(|v| v.get("count"))
                    .and_then(Value::as_u64)
                    .unwrap_or(live.recent_flight_failures as u64)
            ),
        ),
        (
            "resources",
            "Ресурсы",
            &[
                "low_memory",
                "core_memory_pressure",
                "fd_exhaustion",
                "nat_or_cap",
            ][..],
            "resources",
            format!(
                "{} · FD {fd_open}/{fd_limit}",
                if pressure.is_empty() {
                    "normal"
                } else {
                    pressure
                }
            ),
        ),
    ];
    let pipeline_nodes: Vec<Value> = pipeline_specs
        .into_iter()
        .map(|(id, label, prefixes, sub, detail)| {
            let (st, rc) = node_status(prefixes, sub);
            json!({
                "id": id,
                "label": label,
                "status": st,
                "detail": detail,
                "root_cause": rc,
            })
        })
        .collect();

    let summary = if findings.is_empty() {
        if en {
            format!("All {checks_total} router and tachyon-core subsystems operate normally")
        } else {
            format!("Все {checks_total} подсистем роутера и ядра tachyon-core работают штатно")
        }
    } else if !root_causes.is_empty() {
        if en {
            format!(
                "Active findings: {active_findings_count} (total {}), root cause: {}",
                findings.len(),
                root_causes[0]
            )
        } else {
            format!(
                "Активных замечаний: {active_findings_count} (всего {}), корневая причина: {}",
                findings.len(),
                root_causes[0]
            )
        }
    } else if en {
        format!("Checked subsystems: {checks_total}, findings: {active_findings_count}")
    } else {
        format!("Проверено подсистем: {checks_total}, замечаний: {active_findings_count}")
    };

    let fakeip_v4_doc = if d.settings.fakeip_inet4_range.trim().is_empty() {
        "198.18.0.0/15"
    } else {
        d.settings.fakeip_inet4_range.trim()
    };
    let wan_status = if !live.wan_healthy && live.wan_fail_streak > 0 {
        "err"
    } else {
        "ok"
    };
    let dns_status = if live.core_running && !live.dns_healthy && live.dns_fail_streak > 0 {
        "err"
    } else if (dns_upstream_warning && !live.dns_healthy)
        || (fip_cap > 0 && fip_used * 100 / fip_cap >= 85)
    {
        "warn"
    } else {
        "ok"
    };
    let outbounds_bad = findings.iter().any(|f| {
        f.suppressed_by.is_none()
            && (f.id.starts_with("outbound_")
                || f.id.starts_with("sub_empty_")
                || f.id.starts_with("quic_"))
    });
    let resources_bad = findings.iter().any(|f| {
        matches!(
            f.id.as_str(),
            "low_memory" | "core_memory_pressure" | "fd_exhaustion" | "nat_or_cap_pressure"
        )
    });
    let failover_backup = has_true_failover_backup(failover_val);

    DoctorSummary {
        root_causes,
        checks_passed,
        healthy,
        pipeline_nodes,
        summary,
        fakeip_v4_doc,
        wan_status,
        dns_status,
        outbounds_bad,
        resources_bad,
        failover_backup,
    }
}

#[inline(never)]
pub(super) fn doctor_build_subsystems(
    ctx: &DoctorEvalCtx<'_>,
    s1_4: &DoctorSec1To4,
    s5_6: &DoctorSec5To6,
    s7_9: &DoctorSec7To9<'_>,
    s10_11b: &DoctorSec10To11b,
    sum: &DoctorSummary<'_>,
) -> Vec<Value> {
    let d = ctx.d;
    let live = ctx.live;
    let legacy_notrack_active = ctx.legacy_notrack_active;
    let pctx = ctx.pctx;
    let is_entware = ctx.is_entware;
    let is_iptables = ctx.is_iptables;
    let effective_nft_table_active = ctx.effective_nft_table_active;
    let dns_probe_addr = ctx.dns_probe_addr;
    let en = ctx.en;
    let proxy_mode = ctx.proxy_mode;
    let fakeip_enabled = ctx.fakeip_enabled;
    let enable_watchdog = ctx.enable_watchdog;
    let enabled_sections = ctx.enabled_sections;
    let total_sections = ctx.total_sections;
    let sources_len = ctx.sources_len;
    let balancers_len = ctx.balancers_len;
    let total_servers = ctx.total_servers;
    let enabled_servers = ctx.enabled_servers;
    let sys = ctx.sys;
    let bin_check_res = &s1_4.bin_check_res;
    let config_drift = s1_4.config_drift;
    let fw_rules_missing = s1_4.fw_rules_missing;
    let iptables_failure_summary = &s1_4.iptables_failure_summary;
    let fip_used = s5_6.fip_used;
    let fip_cap = s5_6.fip_cap;
    let fip_evictions = s5_6.fip_evictions;
    let pressure = s7_9.pressure;
    let fd_open = s7_9.fd_open;
    let fd_limit = s7_9.fd_limit;
    let nat_evictions = s7_9.nat_evictions;
    let cap_drops = s7_9.cap_drops;
    let anom_hosts = &s7_9.anom_hosts;
    let offload_any = s10_11b.offload_any;
    let flow_offload_sqm_conflict = s10_11b.flow_offload_sqm_conflict;
    let flow_offload_guard_missing = s10_11b.flow_offload_guard_missing;
    let odhcpd_ok = s10_11b.odhcpd_ok;
    let odhcpd_detail = &s10_11b.odhcpd_detail;
    let resolv_ok = s10_11b.resolv_ok;
    let dnsmasq_cascade_ok = s10_11b.dnsmasq_cascade_ok;
    let dnsmasq_cascade_reason = s10_11b.dnsmasq_cascade_reason;
    let fakeip_v4_doc = sum.fakeip_v4_doc;
    let wan_status = sum.wan_status;
    let dns_status = sum.dns_status;
    let outbounds_bad = sum.outbounds_bad;
    let resources_bad = sum.resources_bad;
    let failover_backup = sum.failover_backup;
    #[inline(never)]
    fn make_sub(
        name: impl Into<String>,
        status: &str,
        detail: impl Into<String>,
        fix_id: &str,
        fix_label: &str,
    ) -> Value {
        json!({
            "name": name.into(),
            "status": status,
            "detail": detail.into(),
            "fix_id": fix_id,
            "fix_label": fix_label,
        })
    }

    let mut subsystems = Vec::with_capacity(16);
    subsystems.push(make_sub(
        if en {
            "1. tachyon-core Engine & Binary"
        } else {
            "1. Ядро и бинарник tachyon-core"
        },
        if bin_check_res.is_err() {
            "err"
        } else if live.core_running && !config_drift {
            "ok"
        } else {
            "warn"
        },
        format!(
            "PID {} · RSS {} KB · reloads {}",
            live.core_pid.unwrap_or(0),
            live.core_rss_bytes / 1024,
            live.core_reload_count
        ),
        if bin_check_res.is_err() {
            "rollback_core_binary"
        } else if config_drift {
            "hot_reload_core"
        } else {
            "restart_core"
        },
        if bin_check_res.is_err() {
            if en {
                "Rollback binary"
            } else {
                "Откатить бинарник"
            }
        } else if config_drift {
            "Hot-Reload"
        } else if en {
            "Restart"
        } else {
            "Перезапустить"
        },
    ));
    subsystems.push(make_sub(
        if is_iptables {
            if en {
                "2. iptables / ipset Rules"
            } else {
                "2. Правила iptables / ipset"
            }
        } else if en {
            "2. nftables TProxy Table"
        } else {
            "2. Таблица nftables TProxy"
        },
        if fw_rules_missing { "err" } else { "ok" },
        if is_iptables {
            format!(
                "iptables ({}) · ipset:{} · tun:{}",
                proxy_mode,
                if pctx.has_ipset { "ok" } else { "missing" },
                if pctx.has_dev_tun { "ok" } else { "missing" }
            )
        } else {
            "inet TachyonTable :1602".to_string()
        },
        if is_iptables {
            "reconcile_firewall"
        } else {
            "reconcile_nftables"
        },
        if en {
            "Restore stack"
        } else {
            "Восстановить стек"
        },
    ));
    subsystems.push(make_sub(
        if fakeip_enabled {
            if en {
                format!("3. DNS & FakeIP ({fakeip_v4_doc})")
            } else {
                format!("3. DNS и FakeIP ({fakeip_v4_doc})")
            }
        } else {
            "3. DNS (RealIP)".to_string()
        },
        dns_status,
        if en {
            format!(
                "{dns_probe_addr} · {} ms · FakeIP {fip_used}/{fip_cap} (evictions {fip_evictions})",
                live.dns_probe_ms
            )
        } else {
            format!(
                "{dns_probe_addr} · {} мс · FakeIP {fip_used}/{fip_cap} (вытеснений {fip_evictions})",
                live.dns_probe_ms
            )
        },
        "flush_core_dns",
        if en {
            "Flush core DNS"
        } else {
            "Сбросить DNS ядра"
        },
    ));
    subsystems.push(make_sub(
        if en {
            "4. WAN Uplink"
        } else {
            "4. Внешний канал WAN"
        },
        wan_status,
        if en {
            format!(
                "TCP probe: {} ms (fail streak: {})",
                live.wan_probe_ms, live.wan_fail_streak
            )
        } else {
            format!(
                "TCP проба: {} мс (отказов подряд: {})",
                live.wan_probe_ms, live.wan_fail_streak
            )
        },
        "fix_wan_interface",
        if en {
            "Check gateway"
        } else {
            "Проверить шлюз"
        },
    ));
    subsystems.push(make_sub(
        if en {
            "5. Routing Sections"
        } else {
            "5. Секции маршрутизации"
        },
        if enabled_sections > 0 { "ok" } else { "warn" },
        if en {
            format!("Active {enabled_sections} of {total_sections}")
        } else {
            format!("Активно {enabled_sections} из {total_sections}")
        },
        "enable_default_desync",
        if en {
            "Enable sections"
        } else {
            "Включить секции"
        },
    ));
    subsystems.push(make_sub(
        if en {
            "6. Outbounds & Sources (DialErrorClass)"
        } else {
            "6. Узлы и Источники (DialErrorClass)"
        },
        if outbounds_bad { "warn" } else { "ok" },
        if en {
            format!("Sources: {sources_len} · anomalies: {}", anom_hosts.len())
        } else {
            format!("Источников: {sources_len} · аномалий: {}", anom_hosts.len())
        },
        "reset_outbound_pool",
        if en {
            "Reset outbound pool"
        } else {
            "Сбросить пул узлов"
        },
    ));
    subsystems.push(make_sub(
        if en {
            "7. Balancers & Failover"
        } else {
            "7. Балансировщики и Failover"
        },
        if failover_backup { "warn" } else { "ok" },
        if failover_backup {
            if en {
                "Backup node active".to_string()
            } else {
                "Активен резервный узел".to_string()
            }
        } else if en {
            format!("Configured: {balancers_len}")
        } else {
            format!("Алгоритмов: {balancers_len}")
        },
        "restore_primary_failover",
        if en {
            "Restore primary"
        } else {
            "Вернуть primary"
        },
    ));
    subsystems.push(make_sub(
        if en { "8. Inbound Servers & NAT" } else { "8. Входящие серверы и NAT" },
        if nat_evictions > 0 || cap_drops > 0 { "warn" } else { "ok" },
        if en {
            format!(
                "Active {enabled_servers}/{total_servers} · UDP NAT: {} (evictions {nat_evictions}) · cap drops {cap_drops}",
                live.udp_nat_active
            )
        } else {
            format!(
                "Активно {enabled_servers}/{total_servers} · UDP NAT: {} (вытеснений {nat_evictions}) · cap drops {cap_drops}",
                live.udp_nat_active
            )
        },
        "trim_core_memory",
        if en { "Trim stale NAT" } else { "Сбросить старые NAT" },
    ));
    subsystems.push(make_sub(
        if en {
            "9. RAM, FD & Buffers"
        } else {
            "9. Память ОЗУ, FD и буферы"
        },
        if resources_bad { "warn" } else { "ok" },
        if sys.mem_total_bytes > 0 && sys.mem_avail_unknown {
            if en {
                format!("RAM: n/a · {pressure} · FD {fd_open}/{fd_limit}")
            } else {
                format!("ОЗУ: н/д · {pressure} · FD {fd_open}/{fd_limit}")
            }
        } else if en {
            format!(
                "Free {} MB · {pressure} · FD {fd_open}/{fd_limit}",
                sys.mem_total_bytes.saturating_sub(sys.mem_used_bytes) / 1048576
            )
        } else {
            format!(
                "Свободно {} МБ · {pressure} · FD {fd_open}/{fd_limit}",
                sys.mem_total_bytes.saturating_sub(sys.mem_used_bytes) / 1048576
            )
        },
        "trim_core_memory",
        if en {
            "Trim memory"
        } else {
            "Сжать память"
        },
    ));
    subsystems.push(make_sub(
        if en {
            "10. NTP System Clock"
        } else {
            "10. Системное время NTP"
        },
        if unix_now_secs() > 1_700_000_000 {
            "ok"
        } else {
            "err"
        },
        if en {
            "Synced for TLS 1.3 / REALITY"
        } else {
            "Синхронизировано для TLS 1.3 / REALITY"
        },
        "fix_system_time",
        if en {
            "Sync NTP"
        } else {
            "Синхронизировать NTP"
        },
    ));
    subsystems.push(make_sub(
        if en {
            "11. Watchdog & LKG Snapshot"
        } else {
            "11. Watchdog и снимок LKG"
        },
        if !enable_watchdog || live.watchdog_restarts_10m > 0 {
            "warn"
        } else {
            "ok"
        },
        if en {
            format!(
                "{} · restarts 10m: {}",
                if live.watchdog_state.is_empty() {
                    "idle"
                } else {
                    &live.watchdog_state
                },
                live.watchdog_restarts_10m
            )
        } else {
            format!(
                "{} · рестартов за 10м: {}",
                if live.watchdog_state.is_empty() {
                    "idle"
                } else {
                    &live.watchdog_state
                },
                live.watchdog_restarts_10m
            )
        },
        "rollback_known_good",
        if en {
            "Rollback to LKG"
        } else {
            "Откат к LKG"
        },
    ));
    subsystems.push(make_sub(
        if en {
            "12. NAND Guard, Blackbox & Security"
        } else {
            "12. NAND Guard, Blackbox и Безопасность"
        },
        "ok",
        if en {
            format!(
                "Blackbox: {} · incidents: {} · honeypot: {}",
                live.blackboxes_count, live.incidents_count, live.honeypot_hits_count
            )
        } else {
            format!(
                "Blackbox: {} · инцидентов: {} · honeypot: {}",
                live.blackboxes_count, live.incidents_count, live.honeypot_hits_count
            )
        },
        "capture_blackbox",
        if en {
            "Capture Blackbox"
        } else {
            "Снять Blackbox"
        },
    ));
    if is_entware {
        let entware_dns_override = d.settings.entware_dns_mode.eq_ignore_ascii_case("override");
        let entware_dns_ok = effective_nft_table_active || entware_dns_override;
        subsystems.push(make_sub(
            if en {
                "13. Entware DNS Interception"
            } else {
                "13. Перехват DNS (Entware)"
            },
            if entware_dns_ok { "ok" } else { "warn" },
            if entware_dns_override {
                format!("override · {dns_probe_addr}")
            } else {
                format!("iptables TACHYON_DNS_NAT → {dns_probe_addr}")
            },
            "reconcile_firewall",
            if en {
                "Restore rules"
            } else {
                "Восстановить правила"
            },
        ));
    } else {
        let sub13_status = if dnsmasq_cascade_ok {
            "ok"
        } else if matches!(
            dnsmasq_cascade_reason,
            Some("dns_refused" | "dns_timeout" | "dnsmasq_stopped")
        ) {
            "err"
        } else {
            "warn"
        };
        let sub13_detail = if dnsmasq_cascade_ok {
            "noresolv=1 · 127.0.0.42#53"
        } else {
            match dnsmasq_cascade_reason {
                Some("dns_refused") => {
                    if en {
                        "dnsmasq 127.0.0.1:53 returned REFUSED (no upstream 127.0.0.42#53)"
                    } else {
                        "dnsmasq 127.0.0.1:53 отвечает REFUSED (нет upstream 127.0.0.42#53)"
                    }
                }
                Some("dns_timeout") => {
                    if en {
                        "dnsmasq 127.0.0.1:53 timed out on DNS probe"
                    } else {
                        "dnsmasq 127.0.0.1:53 не отвечает на DNS-запрос"
                    }
                }
                Some("dnsmasq_stale") => {
                    if en {
                        "dnsmasq started before tachyon.conf update (restart required)"
                    } else {
                        "dnsmasq запущен до обновления tachyon.conf (требуется перезапуск)"
                    }
                }
                Some("dnsmasq_stopped") => {
                    if en {
                        "dnsmasq is not running"
                    } else {
                        "Служба dnsmasq не запущена"
                    }
                }
                _ => {
                    if en {
                        "dnsmasq/127.0.0.42#53 cascade issue"
                    } else {
                        "Проблема каскада dnsmasq/127.0.0.42#53"
                    }
                }
            }
        };
        subsystems.push(make_sub(
            if en {
                "13. dnsmasq -> FakeIP Cascade"
            } else {
                "13. Каскад dnsmasq -> FakeIP"
            },
            sub13_status,
            sub13_detail,
            "fix_dnsmasq",
            if en {
                "Restart dnsmasq"
            } else {
                "Перезапустить dnsmasq"
            },
        ));
    }
    subsystems.push(make_sub(
        if en {
            "14. System /etc/resolv.conf"
        } else {
            "14. Системный /etc/resolv.conf"
        },
        if resolv_ok { "ok" } else { "warn" },
        if en {
            "Router host resolver"
        } else {
            "Резолвер хоста роутера"
        },
        "fix_resolv_symlink",
        if en {
            "Repair symlink"
        } else {
            "Починить симлинк"
        },
    ));
    if is_entware {
        let sub15_detail = if fw_rules_missing {
            let base = if en {
                "iptables TACHYON_* chains are inactive"
            } else {
                "Цепочки iptables TACHYON_* не активны"
            };
            match iptables_failure_summary {
                Some(summary) => format!("{base} ({summary})"),
                None => base.to_string(),
            }
        } else if en {
            "No iptables/netfilter conflicts detected".to_string()
        } else {
            "Конфликтов с iptables/netfilter не обнаружено".to_string()
        };
        subsystems.push(make_sub(
            if en {
                "15. Firewall Rules Check"
            } else {
                "15. Проверка правил Firewall"
            },
            if fw_rules_missing { "warn" } else { "ok" },
            sub15_detail,
            "reconcile_firewall",
            if en {
                "Restore rules"
            } else {
                "Восстановить правила"
            },
        ));
    } else {
        subsystems.push(make_sub(
            if en {
                "15. Firewall Conflicts (Flow Offloading)"
            } else {
                "15. Конфликты Firewall (Flow Offloading)"
            },
            if flow_offload_sqm_conflict || flow_offload_guard_missing {
                "warn"
            } else {
                "ok"
            },
            if flow_offload_sqm_conflict {
                if en {
                    "Flow Offloading active with SQM"
                } else {
                    "Обнаружен Flow Offloading при включённом SQM"
                }
            } else if flow_offload_guard_missing {
                if en {
                    "Flow Offloading guard missing in fw4 include"
                } else {
                    "Отсутствует правило исключения трафика Tachyon для Flow Offloading"
                }
            } else if offload_any {
                if en {
                    "Flow Offloading active in compatible mode (Tachyon flows excluded from fw4)"
                } else {
                    "Flow Offloading активен в совместимом режиме: трафик Tachyon исключён из flowtable fw4"
                }
            } else if en {
                "No conflicts with netfilter/TProxy detected"
            } else {
                "Конфликтов с netfilter/TProxy не обнаружено"
            },
            if flow_offload_guard_missing {
                "sync_flow_offload_guard"
            } else {
                "disable_flow_offloading"
            },
            if flow_offload_guard_missing {
                if en {
                    "Install Flow Offloading guard"
                } else {
                    "Установить защиту Flow Offloading"
                }
            } else if en {
                "Disable Flow Offloading"
            } else {
                "Отключить Flow Offloading"
            },
        ));
    }
    subsystems.push(make_sub(
        "16. odhcpd IPv6 DNS",
        if odhcpd_ok { "ok" } else { "warn" },
        odhcpd_detail,
        "heal_network_stack",
        if en {
            "Configure IPv6/DNS stack"
        } else {
            "Настроить стек IPv6/DNS"
        },
    ));
    subsystems.push(make_sub(
        if en {
            "17. Bypass-mark conntrack"
        } else {
            "17. Conntrack метки bypass"
        },
        if legacy_notrack_active { "warn" } else { "ok" },
        if legacy_notrack_active {
            if en {
                "Legacy tachyon_raw notrack table is active"
            } else {
                "Активна устаревшая таблица notrack tachyon_raw"
            }
        } else if en {
            "No legacy notrack table interfering with core sockets"
        } else {
            "Устаревших notrack-таблиц, ломающих сокеты ядра, нет"
        },
        "heal_network_stack",
        if en {
            "Rebuild network stack"
        } else {
            "Пересобрать сетевой стек"
        },
    ));

    subsystems
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn assemble_doctor_report_core(
    state: &Arc<AppState>,
    d: &RouterStoreData,
    balancers_count: usize,
    live: &DoctorLiveSnapshot,
    resolved_bin_path: Option<&str>,
    health_val: Option<Value>,
    anomalies_val: Option<Value>,
    flight_val: Option<Value>,
    failover_val: Option<Value>,
    odhcpd_present: bool,
    dhcp_raw: &str,
    fw4_guard_ok: bool,
    legacy_notrack_active: bool,
    pctx: &PlatformDoctorContext,
    dnsmasq_cascade_override: Option<&net_stack::DnsmasqCascadeStatus>,
    iptables_check: Option<&crate::net_stack_iptables::IptablesActiveCheck>,
    quic_audit_opt: Option<&QuicConfigAuditSnapshot>,
    #[cfg(feature = "monitoring-full")] dns_path_opt: Option<&crate::dns_doctor::DnsPathReport>,
) -> DoctorReport {
    let owned_quic_audit;
    let quic_audit = match quic_audit_opt {
        Some(qa) => qa,
        None => {
            owned_quic_audit = extract_quic_config_audit_snapshot(d);
            &owned_quic_audit
        }
    };
    let inbound_only_wireguard_tags =
        read_inbound_only_wireguard_endpoint_tags(&d.settings.core_config_path);
    let is_entware = pctx.platform.is_entware();
    let is_iptables = pctx.firewall_kind == crate::platform::FirewallKind::Iptables;
    let effective_nft_table_active = if is_iptables {
        iptables_check.map_or(live.nft_table_active, |c| c.active)
    } else {
        live.nft_table_active
    };
    let dns_probe_addr = local_dns_probe_addr_for(pctx.platform, &d.settings);
    let en = is_en_lang(&d.settings.lang);
    let empty_subs: Vec<(String, String)> = d
        .outbound_sources
        .iter()
        .filter(|s| {
            s.enabled
                && s.source_type == "subscription"
                && s.cached_nodes.is_empty()
                && s.proxy_links.is_empty()
        })
        .map(|s| (s.id.clone(), s.name.clone()))
        .collect();
    let (total_servers, enabled_servers) = if crate::store::HAS_SERVER_INBOUNDS {
        d.preserved_servers_counts()
    } else {
        (0, 0)
    };
    let sys = sys_info::collect_host_info();
    let checks_total = 17usize;
    let ctx = DoctorEvalCtx {
        state,
        d,
        live,
        resolved_bin_path,
        health_val: health_val.as_ref(),
        anomalies_val: anomalies_val.as_ref(),
        flight_val: flight_val.as_ref(),
        failover_val: failover_val.as_ref(),
        odhcpd_present,
        dhcp_raw,
        fw4_guard_ok,
        legacy_notrack_active,
        pctx,
        dnsmasq_cascade_override,
        iptables_check,
        quic_audit,
        #[cfg(feature = "monitoring-full")]
        dns_path_opt,
        inbound_only_wireguard_tags: &inbound_only_wireguard_tags,
        is_entware,
        is_iptables,
        effective_nft_table_active,
        dns_probe_addr,
        en,
        core_bin_path: &d.settings.core_bin_path,
        proxy_mode: &d.settings.proxy_mode,
        smart_queue: d.settings.smart_queue,
        bootstrap_dns_empty: d.settings.bootstrap_dns_servers.is_empty(),
        fakeip_enabled: d.settings.fakeip_enabled,
        enable_watchdog: d.settings.enable_watchdog,
        enabled_sections: d.sections.iter().filter(|s| s.enabled).count(),
        total_sections: d.sections.len(),
        empty_subs: &empty_subs,
        sources_len: d.outbound_sources.len(),
        balancers_len: balancers_count,
        total_servers,
        enabled_servers,
        sys: &sys,
        checks_total,
    };

    let mut findings = Vec::new();
    let s1_4 = doctor_check_core_and_firewall(&ctx, &mut findings);
    let s5_6 = doctor_check_dns_and_sections(&ctx, &mut findings);
    let s7_9 = doctor_check_resources_and_outbounds(&ctx, &mut findings);
    let s10_11b = doctor_check_offload_and_platform(&ctx, &mut findings);
    doctor_check_runtime_and_rulesets(&ctx, &mut findings);
    let sum = doctor_build_pipeline_and_summary(&ctx, &mut findings, &s1_4, &s5_6, &s7_9);
    let subsystems = doctor_build_subsystems(&ctx, &s1_4, &s5_6, &s7_9, &s10_11b, &sum);

    DoctorReport {
        healthy: sum.healthy,
        timestamp: unix_now_secs(),
        checks_total,
        checks_passed: sum.checks_passed,
        subsystems,
        findings,
        summary: sum.summary,
        pipeline_nodes: sum.pipeline_nodes,
        root_causes: sum.root_causes,
        #[cfg(feature = "monitoring-full")]
        dns_path: dns_path_opt.cloned(),
    }
}

pub fn flow_offload_guard_installed_public(store: &RouterStoreData, ipv6_active: bool) -> bool {
    flow_offload_guard_installed(store, ipv6_active)
}

pub fn read_firewall_flow_offloading_public() -> (bool, bool) {
    read_firewall_flow_offloading()
}

pub(super) fn flow_offload_guard_installed(store: &RouterStoreData, ipv6_active: bool) -> bool {
    let legacy_path = crate::net_stack::fw4_flow_offload_legacy_include_path();
    if legacy_path.exists() {
        return false;
    }
    let path = crate::net_stack::fw4_flow_offload_include_path();
    std::fs::read_to_string(&path).is_ok_and(|raw| {
        let expected = crate::net_stack::compile_fw4_flow_offload_guard(store, ipv6_active);
        raw.trim_end() == expected.trim_end()
    })
}

pub fn parse_firewall_flow_offloading(content: &str) -> (bool, bool) {
    let mut in_defaults = false;
    let mut sw = false;
    let mut hw = false;
    for raw_line in content.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(kw) = parts.next() else {
            continue;
        };
        if kw == "config" {
            let sec_type = parts
                .next()
                .map(|s| s.trim_matches(['\'', '"']))
                .unwrap_or("");
            in_defaults = sec_type == "defaults";
            continue;
        }
        if !in_defaults || kw != "option" {
            continue;
        }
        let opt_name = parts
            .next()
            .map(|s| s.trim_matches(['\'', '"']))
            .unwrap_or("");
        let opt_val = parts
            .next()
            .map(|s| s.trim_matches(['\'', '"']))
            .unwrap_or("");
        let is_on = opt_val == "1"
            || opt_val.eq_ignore_ascii_case("true")
            || opt_val.eq_ignore_ascii_case("yes");
        match opt_name {
            "flow_offloading" => sw = is_on,
            "flow_offloading_hw" => hw = is_on,
            _ => {}
        }
    }
    (sw || hw, hw)
}

pub(super) fn read_firewall_flow_offloading() -> (bool, bool) {
    std::fs::read_to_string("/etc/config/firewall")
        .map(|raw| parse_firewall_flow_offloading(&raw))
        .unwrap_or((false, false))
}

#[cfg(feature = "ai-doctor")]
#[derive(Debug, Clone)]
pub(super) struct AiDoctorSnapshot {
    pub(super) proxy_mode: String,
    pub(super) ai_doctor_provider: String,
    pub(super) ai_doctor_model: String,
    pub(super) active_sections: Vec<String>,
    pub(super) core_rss_bytes: u64,
    pub(super) nft_table_active: bool,
    pub(super) core_running: bool,
    pub(super) core_pid: Option<u32>,
    pub(super) core_uptime_secs: u64,
    pub(super) active_connections: usize,
    pub(super) total_up_bytes: u64,
    pub(super) total_down_bytes: u64,
}

#[cfg(feature = "ai-doctor")]
pub(super) async fn build_ai_doctor_snapshot(state: &AppState) -> AiDoctorSnapshot {
    let (proxy_mode, ai_doctor_provider, ai_doctor_model, active_sections) = {
        let store = state.data.read().await;
        (
            store.settings.proxy_mode.clone(),
            store.settings.ai_doctor_provider.clone(),
            store.settings.ai_doctor_model.clone(),
            store
                .sections
                .iter()
                .filter(|section| section.enabled)
                .map(|section| format!("{} ({})", section.label, section.connection_type))
                .collect(),
        )
    };
    let live = state.live.read().await;
    AiDoctorSnapshot {
        proxy_mode,
        ai_doctor_provider,
        ai_doctor_model,
        active_sections,
        core_rss_bytes: live.core_rss_bytes,
        nft_table_active: live.nft_table_active,
        core_running: live.core_running,
        core_pid: live.core_pid,
        core_uptime_secs: live.core_uptime_secs,
        active_connections: live.active_connections,
        total_up_bytes: live.total_up_bytes,
        total_down_bytes: live.total_down_bytes,
    }
}

/// AI Doctor v3.0 with optional live `tachyon-core` health and anomaly probing.
#[cfg(feature = "ai-doctor")]
pub async fn run_ai_doctor_with_core(
    state: &Arc<AppState>,
    core: Option<&Arc<CoreManager>>,
    user_query: Option<&str>,
) -> Value {
    let report = match core {
        Some(c) => Box::pin(run_local_doctor_with_core(state, c)).await,
        None => run_local_doctor(state).await,
    };
    let snapshot = build_ai_doctor_snapshot(state).await;
    let sys = sys_info::collect_host_info();

    let query_str = user_query.unwrap_or("Проведи полную диагностику маршрутизации и сети роутера");
    let rag_hits = search_knowledge_docs(query_str);

    let mut recommendations: Vec<Value> = Vec::new();
    for f in &report.findings {
        recommendations.push(json!({
            "fix_id": f.quick_fix_id,
            "label": f.quick_fix_label,
            "reason": f.title,
            "severity": f.severity
        }));
    }
    if recommendations.is_empty() {
        recommendations.push(json!({
            "fix_id": "optimize_memory",
            "label": "Сжать буферы памяти",
            "reason": "Профилактическая оптимизация ОЗУ",
            "severity": "info"
        }));
        recommendations.push(json!({
            "fix_id": "update_subscriptions",
            "label": "Обновить подписки и списки",
            "reason": "Проверка актуальности узлов",
            "severity": "info"
        }));
    }

    let mem_mb = snapshot.core_rss_bytes as f64 / (1024.0 * 1024.0);
    let active_secs = &snapshot.active_sections;

    let is_iptables = crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables;
    let fw_diag = if is_iptables {
        format!(
            "iptables `TACHYON_*`: {}",
            if snapshot.nft_table_active {
                "активны"
            } else {
                "не активны"
            }
        )
    } else {
        format!(
            "nftables `inet TachyonTable`: {}",
            if snapshot.nft_table_active {
                "активна"
            } else {
                "не активна"
            }
        )
    };
    let analysis_text = format!(
        "### Диагностическое заключение AI Doctor v3.0\n\n\
         - **Статус ядра `tachyon-core`**: {} (PID: {}, Uptime: {} с, RSS: {:.2} МБ)\n\
         - **Режим перехвата**: `{}` ({})\n\
         - **Активные секции ({})**: {}\n\
         - **Активных сессий**: {} (Трафик: ↑ {} байт / ↓ {} байт)\n\
         - **Запрос**: _{}_\n\n\
         #### Анализ и рекомендации\n\
         {}\n",
        if snapshot.core_running {
            "РАБОТАЕТ"
        } else {
            "ОСТАНОВЛЕНО"
        },
        snapshot
            .core_pid
            .map(|p| p.to_string())
            .unwrap_or_else(|| "—".to_string()),
        snapshot.core_uptime_secs,
        mem_mb,
        snapshot.proxy_mode,
        fw_diag,
        active_secs.len(),
        if active_secs.is_empty() {
            "нет".to_string()
        } else {
            active_secs.join(", ")
        },
        snapshot.active_connections,
        snapshot.total_up_bytes,
        snapshot.total_down_bytes,
        crypto_gen::redact_string(query_str),
        if report.findings.is_empty() {
            "Критических сбоев не обнаружено. Конфигурация секций, DNS FakeIP (`198.18.0.0/15`) и балансировщиков согласована.".to_string()
        } else {
            report
                .findings
                .iter()
                .map(|f| {
                    format!(
                        "- **[{}]** {}: {} → Рекомендуется `{}`",
                        f.severity.to_uppercase(),
                        f.title,
                        f.detail,
                        f.quick_fix_label
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
    );

    json!({
        "ok": true,
        "provider": snapshot.ai_doctor_provider,
        "model": snapshot.ai_doctor_model,
        "healthy": report.healthy,
        "analysis": analysis_text,
        "recommendations": recommendations,
        "rag_docs": rag_hits,
        "system": {
            "hostname": sys.router_model,
            "mem_available_bytes": sys.mem_total_bytes.saturating_sub(sys.mem_used_bytes),
            "mem_total_bytes": sys.mem_total_bytes
        }
    })
}

/// Built-in Knowledge Base RAG search (`/api/agent/v1/docs/search`).
#[cfg(feature = "ai-doctor")]
pub fn search_knowledge_docs(query: &str) -> Vec<Value> {
    let docs: [(&str, &str, &str, &str); 22] = [
        (
            "01_SYSTEM_ARCHITECTURE",
            "Архитектура Tachyon 2.0 и ядра tachyon-core",
            "arch architecture core tproxy 1602 127.0.0.42",
            "Единый бинарный оркестратор управляет /usr/bin/tachyon-core, таблицей nftables inet TachyonTable (TProxy :1602) и DNS FakeIP (127.0.0.42:53 -> 198.18.0.0/15).",
        ),
        (
            "02_CORE_HEALTH_API",
            "Телеметрия ядра (/tachyon/health, /tachyon/anomalies, /tachyon/flight)",
            "health metrics anomalies flight error_kind dial_ms ttfb fd",
            "Эндпоинты ядра возвращают аптайм, ревизию config-state, давление ОЗУ, открытые FD, статистику FakeIP/UDP NAT, EWMA RTT, классификацию DialErrorClass по outbound и отказы Flight Recorder.",
        ),
        (
            "03_NETWORKING_AND_NFTABLES",
            "Перехват трафика TProxy и таблица inet TachyonTable",
            "nft nftables tproxy fwmark table 100 intercept route",
            "В режиме tproxy пакеты из br-lan маркируются fwmark 0x1 и направляются через ip rule fwmark 0x1 lookup 100 на порт 1602. При исчезновении таблицы выполняется reconcile_nftables.",
        ),
        (
            "04_ADAPTIVE_DESYNC",
            "Адаптивная десинхронизация пакетов (Adaptive Desync 2.0)",
            "desync sni midsld ttl fragmentation clienthello",
            "Модуль desync выполняет фрагментацию TLS ClientHello (pos=1,sni,midsld), автоподбор TTL и отправку служебных пакетов без внешних утилит при фильтрации на транзитном узле.",
        ),
        (
            "05_BALANCERS_INVARIANT",
            "Инвариант секционных балансировщиков и Failover",
            "balancer urltest stability sticky failover backup primary",
            "Балансировщик хранит политику выбора (least_test, stability, sticky, priority) из узлов секции. Переключение группы на резервный узел отображается в /tachyon/failover.",
        ),
        (
            "06_DIAL_ERROR_CLASS",
            "Классификация ошибок соединения DialErrorClass",
            "dial_fail tls_handshake_fail reality_auth_fail tcp_reset eof_early connect_timeout auth_rejected",
            "Ошибки соединения классифицируются как dns_fail, connect_timeout, tcp_reset, tls_handshake_fail, reality_auth_fail, quic_timeout, auth_rejected, eof_early и cert_pin_mismatch.",
        ),
        (
            "07_CERT_PINNING",
            "Ошибка cert_pin_mismatch и проверка сертификата TLS",
            "cert certificate pin mismatch x509 tls fingerprint",
            "Ошибка cert_pin_mismatch возникает при несовпадении SHA-256 отпечатка сертификата сервера с заданным в конфиге или подмене цепочки транзитным узлом.",
        ),
        (
            "08_DNS_AND_FAKEIP",
            "Конвейер DNS, пул FakeIP и сброс кэша (/tachyon/dns/flush)",
            "dns fakeip 198.18.0.0/15 lru eviction cache flush servfail",
            "Запросы A/AAAA перехватываются на 127.0.0.42:53 и получают адреса 198.18.0.0/15. Переполнение FakeIP LRU (evictions) или ошибки апстримов лечатся через /tachyon/dns/flush и переключение на DoH.",
        ),
        (
            "09_DNSMASQ_CASCADE",
            "Каскад dnsmasq -> FakeIP и /etc/resolv.conf",
            "dnsmasq resolv.conf noresolv 127.0.0.42",
            "На OpenWrt dnsmasq перенаправляет запросы на 127.0.0.42#53 (noresolv=1). При сбое симлинка /etc/resolv.conf или зависании dnsmasq используйте fix_dnsmasq и fix_resolv_symlink.",
        ),
        (
            "10_UDP_NAT_FULLCONE",
            "Таблица UDP NAT, FullCone-сессии и вытеснения",
            "udp nat fullcone eviction quic games voip discord",
            "Активные UDP-потоки учитываются счётчиком udp_nat_active. При достижении капаситета ядро вытесняет самые старые потоки (udp_nat_evictions), что прерывает QUIC и голосовой трафик.",
        ),
        (
            "11_WIREGUARD_AWG_HANDSHAKE",
            "WireGuard / AmneziaWG: handshake, MTU и rebind",
            "wireguard wg awg amnezia handshake stale mtu rebind",
            "Если wg_last_handshake_age_secs превышает 180 секунд или сменился внешний IP WAN, выполните POST /tachyon/outbound/reset (wg.rebind) и при необходимости установите MTU 1280-1400.",
        ),
        (
            "12_HYSTERIA2_TUIC_QUIC",
            "Протоколы QUIC (Hysteria2, TUIC, MASQUE) и quic_timeout",
            "hysteria2 tuic masque quic timeout udp loss",
            "Массовые quic_timeout указывают на фильтрацию UDP на маршруте или устаревший NAT. Проверьте порт сервера, обновите пул outbound или переключите секцию на TCP/TLS-транспорт.",
        ),
        (
            "13_VLESS_REALITY_CLOCK",
            "VLESS + REALITY: системное время NTP, short_id и ключ",
            "vless reality ntp clock time skew short_id public_key sni",
            "Ошибка reality_auth_fail или tls_handshake_fail часто вызвана рассинхронизацией системных часов роутера (>30 сек) либо несоответствием short_id, public_key или SNI на сервере.",
        ),
        (
            "14_MEMORY_FD_LIMITS",
            "Память ОЗУ, PressureLevel и лимит дескрипторов FD",
            "memory rss oom pressure critical elevated fd file descriptor trim",
            "При pressure_level=elevated/critical или росте FD >80% Watchdog и Quick Fix вызывают POST /tachyon/memory/trim и закрытие зависших соединений (POST /tachyon/kick с only_stalled_ms).",
        ),
        (
            "15_CONFIG_DRIFT_RELOAD",
            "Дрейф конфигурации (config_digest) и Hot-Reload",
            "config drift digest revision reload hot",
            "Несовпадение desired_config_digest и applied_config_digest из /tachyon/config-state означает, что ядро работает со старой конфигурацией и требует hot_reload_core.",
        ),
        (
            "16_TRS_RULESETS",
            "Наборы правил .trs и диагностика маршрутизации",
            "trs srs ruleset geosite geoip route explain",
            "Tachyon 2.0 использует бинарный формат .trs. Для проверки попадания домена в секцию используйте route_explain и POST /tachyon/route-check.",
        ),
        (
            "17_FLOW_OFFLOADING",
            "Совместимость Hardware/Software Flow Offloading с TProxy и TUN",
            "flow offloading hardware software firewall conflict stall",
            "При обычном полном перехвате TProxy весь трафик LAN проходит через ядро в userspace. При включении селективного TProxy (selective_tproxy) прямой WAN-трафик остаётся в ядерном forward-конвейере и ускоряется Flow Offloading, а файл 10-tachyon-offload.nft исключает перехваченные/FakeIP/DNS потоки из @ft. Конфликт остаётся только при одновременном использовании Flow Offloading и SQM (disable_flow_offloading).",
        ),
        (
            "18_IPV6_LEAK_GUARD",
            "Контур IPv6, режим leak_guard и odhcpd",
            "ipv6 leak guard aaaa odhcpd dhcpv6",
            "При отключённом проксировании IPv6 режим leak_guard фильтрует AAAA-ответы и блокирует обходной трафик IPv6 в nftables во избежание утечек.",
        ),
        (
            "19_WATCHDOG_HYSTERESIS",
            "Автономный Watchdog, гистерезис 3/2 и circuit-breaker",
            "watchdog hysteresis wan suppress circuit breaker escalation",
            "Watchdog меняет статус только после серии отказов (3/2 для WAN и DNS), подавляет рестарты ядра при падении WAN и ограничивает перезапуски до 4 за 10 минут.",
        ),
        (
            "20_BLACKBOX_TMPFS",
            "Дампы Blackbox и журнал инцидентов в tmpfs",
            "blackbox dump tmpfs nand flash wear incidents",
            "Blackbox (макс. 5 файлов) и журнал IncidentMemory (макс. 30 записей) сохраняются строго в /tmp/tachyon (tmpfs) с автоматической ротацией и без износа NAND flash.",
        ),
        (
            "21_BINARY_INTEGRITY",
            "Целостность бинарника tachyon-core и откат резервной копии",
            "binary elf corrupt size rollback backup",
            "Watchdog проверяет наличие ELF-заголовка, размер >64 КБ и отсутствие #! обёрток у /usr/bin/tachyon-core, выполняя откат бинарной копии при повреждении.",
        ),
        (
            "22_LAST_KNOWN_GOOD",
            "Транзакции, окно наблюдения 180s и автооткат LKG",
            "lkg known good rollback 180s transaction",
            "После изменений запускается 180-секундное окно наблюдения. При устойчивом падении ядра или DNS в течение окна Watchdog автоматически откатывает tachyon.known_good.json.",
        ),
    ];

    let tokens: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s.len() >= 2)
        .collect();

    let mut scored: Vec<(i32, Value)> = Vec::new();
    for (id, title, tags, snippet) in docs {
        let title_l = title.to_lowercase();
        let tags_l = tags.to_lowercase();
        let snip_l = snippet.to_lowercase();
        let id_l = id.to_lowercase();
        let score: i32 = if tokens.is_empty() {
            1
        } else {
            let mut sc = 0i32;
            for t in &tokens {
                if id_l.contains(t) {
                    sc += 5;
                }
                if tags_l.contains(t) {
                    sc += 4;
                }
                if title_l.contains(t) {
                    sc += 3;
                }
                if snip_l.contains(t) {
                    sc += 2;
                }
            }
            sc
        };
        if score > 0 {
            scored.push((
                score,
                json!({
                    "id": id,
                    "title": title,
                    "snippet": snippet,
                    "score": score,
                }),
            ));
        }
    }

    scored.sort_by_key(|a| std::cmp::Reverse(a.0));
    if scored.is_empty() {
        return docs
            .iter()
            .take(5)
            .map(|(id, title, _, snippet)| {
                json!({
                    "id": id,
                    "title": title,
                    "snippet": snippet,
                    "score": 0,
                })
            })
            .collect();
    }
    scored.into_iter().take(5).map(|(_, v)| v).collect()
}
