use super::*;

#[derive(Debug, Clone, Default)]
pub(super) struct MacIpTable {
    pub(super) ip_to_mac: std::collections::HashMap<String, String>,
    pub(super) mac_to_ips: std::collections::HashMap<String, Vec<String>>,
}

impl MacIpTable {
    pub(super) fn resolve_client_mac(&self, client: &str) -> Option<String> {
        let trimmed = client.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(mac) = parse_normalized_mac(trimmed) {
            return Some(mac);
        }
        self.ip_to_mac.get(&trimmed.to_ascii_lowercase()).cloned()
    }
}

pub(super) fn normalize_mac_str(raw: &str) -> String {
    raw.trim().replace('-', ":").to_ascii_lowercase()
}

pub(super) fn parse_normalized_mac(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.contains(':') && t.contains('-') {
        return None;
    }
    let normalized = normalize_mac_str(t);
    crate::store::is_mac_address(&normalized).then_some(normalized)
}

pub(super) fn parse_mac_ip_table(arp_raw: &str, leases_raw: &str) -> MacIpTable {
    let mut table = MacIpTable::default();
    let mut record = |ip_raw: &str, mac_raw: &str| {
        let ip = ip_raw.trim().to_ascii_lowercase();
        let Some(mac) = parse_normalized_mac(mac_raw) else {
            return;
        };
        if ip.is_empty() || mac == "00:00:00:00:00:00" {
            return;
        }
        table
            .ip_to_mac
            .entry(ip.clone())
            .or_insert_with(|| mac.clone());
        let ips = table.mac_to_ips.entry(mac).or_default();
        if !ips.iter().any(|existing| existing == &ip) {
            ips.push(ip);
        }
    };

    for line in arp_raw.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 4 {
            record(cols[0], cols[3]);
        }
    }
    for line in leases_raw.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 3 {
            record(cols[2], cols[1]);
        }
    }
    table
}

pub(super) fn load_system_mac_ip_table() -> MacIpTable {
    if cfg!(windows) || cfg!(test) {
        return MacIpTable::default();
    }
    let arp_raw = std::fs::read_to_string("/proc/net/arp").unwrap_or_default();
    let leases_raw = std::fs::read_to_string("/tmp/dhcp.leases").unwrap_or_default();
    parse_mac_ip_table(&arp_raw, &leases_raw)
}

pub(super) async fn load_system_mac_ip_table_async() -> MacIpTable {
    if cfg!(windows) || cfg!(test) {
        return MacIpTable::default();
    }
    let (arp_res, leases_res) = tokio::join!(
        tokio::fs::read_to_string("/proc/net/arp"),
        tokio::fs::read_to_string("/tmp/dhcp.leases"),
    );
    parse_mac_ip_table(
        &arp_res.unwrap_or_default(),
        &leases_res.unwrap_or_default(),
    )
}

pub(super) fn client_matches_entry(
    entry: &str,
    client_ip: &str,
    client_mac: Option<&str>,
    table: &MacIpTable,
) -> bool {
    let entry_trim = entry.trim();
    if entry_trim.is_empty() {
        return false;
    }
    let client_trim = client_ip.trim();
    if !client_trim.is_empty()
        && (entry_trim.eq_ignore_ascii_case(client_trim)
            || crate::store::ip_in_cidr(client_trim, entry_trim))
    {
        return true;
    }
    if let Some(target_mac) = parse_normalized_mac(entry_trim) {
        if let Some(cm) = client_mac
            && parse_normalized_mac(cm).as_deref() == Some(target_mac.as_str())
        {
            return true;
        }
        if parse_normalized_mac(client_trim).as_deref() == Some(target_mac.as_str()) {
            return true;
        }
        if let Some(ips) = table.mac_to_ips.get(&target_mac) {
            return ips.iter().any(|mapped| {
                mapped.eq_ignore_ascii_case(client_trim)
                    || crate::store::ip_in_cidr(client_trim, mapped)
            });
        }
    }
    false
}

/// Deterministic offline route explanation helper for `route_guard` preflight and service checks without `/proc` reads.
pub(crate) fn explain_route_static(store: &RouterStoreData, target: &str) -> RouteExplainResult {
    explain_route_with_mac_table(
        store,
        "192.168.1.100",
        target,
        443,
        "tcp",
        &MacIpTable::default(),
    )
}

/// Trace packet route across `RouterStoreData` (`route_explain`).
#[cfg(any(feature = "mcp", test))]
pub fn explain_route(
    store: &RouterStoreData,
    client_ip: &str,
    target: &str,
    port: u16,
    protocol: &str,
) -> RouteExplainResult {
    let mac_table = load_system_mac_ip_table();
    explain_route_with_mac_table(store, client_ip, target, port, protocol, &mac_table)
}

pub(crate) fn domain_matches_excluded_token(target_lower: &str, raw_rule: &str) -> bool {
    let clean = raw_rule.split('#').next().unwrap_or("").trim();
    if clean.is_empty() || clean.starts_with("//") {
        return false;
    }
    let lower = clean.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("full:") {
        let host = rest.trim();
        !host.is_empty() && target_lower == host
    } else if let Some(rest) = lower
        .strip_prefix("domain_keyword:")
        .or_else(|| lower.strip_prefix("keyword:"))
    {
        let kw = rest.trim();
        !kw.is_empty() && target_lower.contains(kw)
    } else if let Some(rest) = lower
        .strip_prefix("domain_regex:")
        .or_else(|| lower.strip_prefix("regex:"))
    {
        let pat = rest.trim().trim_start_matches('^').trim_end_matches('$');
        !pat.is_empty() && target_lower.contains(pat)
    } else {
        let dom = lower
            .strip_prefix("domain_suffix:")
            .or_else(|| lower.strip_prefix("domain:"))
            .unwrap_or(&lower)
            .trim()
            .trim_start_matches("*.")
            .trim_start_matches('.');
        let norm_dom = crate::config_gen::normalize_domain_ascii(dom);
        let norm_target = crate::config_gen::normalize_domain_ascii(target_lower);
        !norm_dom.is_empty()
            && (norm_target == norm_dom || norm_target.ends_with(&format!(".{norm_dom}")))
    }
}

/// Normalize a user-supplied target (`https://example.com:8443/path`, `[2001:4860::8888]:443`, `host:port`)
/// into `(host_or_ip, effective_port)`.
pub fn normalize_route_target(raw: &str, default_port: u16) -> (String, u16) {
    let mut s = raw.trim();
    if s.is_empty() {
        return (String::new(), default_port);
    }
    for scheme in [
        "https://",
        "http://",
        "wss://",
        "ws://",
        "socks5://",
        "socks://",
    ] {
        if s.as_bytes()
            .get(..scheme.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(scheme.as_bytes()))
        {
            s = &s[scheme.len()..];
            break;
        }
    }
    s = s.split(['/', '?', '#']).next().unwrap_or("").trim();
    if let Some(at_pos) = s.rfind('@') {
        s = &s[at_pos + 1..];
    }
    if let Some(after_open) = s.strip_prefix('[')
        && let Some(close_idx) = after_open.find(']')
    {
        let host = after_open[..close_idx].trim();
        let rest = after_open[close_idx + 1..].trim();
        let port = rest
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .filter(|&p| p > 0)
            .unwrap_or(default_port);
        return (host.to_string(), port);
    }
    if s.matches(':').count() == 1
        && let Some((host, port_str)) = s.split_once(':')
        && let Ok(p) = port_str.trim().parse::<u16>()
        && p > 0
    {
        return (host.trim().to_string(), p);
    }
    (s.trim_matches(['[', ']']).to_string(), default_port)
}

pub(super) fn is_private_or_local_target_ip(
    target: &str,
    settings: &crate::store::GlobalSettings,
) -> bool {
    let Ok(ip) = target.trim().parse::<std::net::IpAddr>() else {
        return false;
    };
    let fakeip_v4 = if settings.fakeip_inet4_range.trim().is_empty() {
        "198.18.0.0/15"
    } else {
        settings.fakeip_inet4_range.trim()
    };
    let fakeip_v6 = if settings.fakeip_inet6_range.trim().is_empty() {
        crate::store::DEFAULT_FAKEIP_V6
    } else {
        settings.fakeip_inet6_range.trim()
    };
    if crate::store::ip_in_cidr(&ip.to_string(), fakeip_v4)
        || crate::store::ip_in_cidr(&ip.to_string(), fakeip_v6)
        || crate::store::ip_in_cidr(&ip.to_string(), crate::store::DEFAULT_FAKEIP_V6)
        || crate::store::ip_in_cidr(&ip.to_string(), crate::store::LEGACY_FAKEIP_V6)
        || crate::store::ip_in_cidr(&ip.to_string(), "100.64.0.0/10")
        || crate::store::ip_in_cidr(&ip.to_string(), "fd7a:115c:a1e0::/48")
    {
        return false;
    }
    match ip {
        std::net::IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_broadcast()
                || v4.is_unspecified()
        }
        std::net::IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.is_unicast_link_local()
                || v6.is_unique_local()
        }
    }
}

pub(super) fn section_has_inline_route_matchers(sec: &crate::store::RoutingSection) -> bool {
    !sec.fully_routed_ips.is_empty()
        || !sec.community_lists.is_empty()
        || !sec.rule_set_urls.is_empty()
        || !sec.rule_set_with_subnets.is_empty()
        || !sec.domain_ip_lists.is_empty()
        || !sec.domains.is_empty()
        || !sec.user_domains.is_empty()
        || !sec.user_subnets.is_empty()
        || !sec.asn_list.is_empty()
        || !sec.geoip_codes.is_empty()
        || !sec.geosite_codes.is_empty()
        || !sec.ports.is_empty()
        || !sec.source_ip_cidr.is_empty()
        || !sec.source_inbounds.is_empty()
        || !sec.source_ports.is_empty()
        || !sec.protocol.is_empty()
        || !sec.dscp.is_empty()
}

pub(super) fn resolve_section_explain_outbound(
    sec: &crate::store::RoutingSection,
    store: &RouterStoreData,
) -> String {
    if sec.action == "block" || sec.connection_type == "block" {
        "block".to_string()
    } else if matches!(sec.action.as_str(), "direct" | "bypass")
        || matches!(sec.connection_type.as_str(), "direct" | "bypass" | "hosts")
    {
        "direct".to_string()
    } else if !sec.balancer_refs.is_empty() {
        let bal_id = &sec.balancer_refs[0];
        if let Some(b) = store.balancers.iter().find(|b| &b.id == bal_id) {
            format!("bal-{}-{}", sec.id, b.id)
        } else {
            format!("bal-{}-{}", sec.id, bal_id)
        }
    } else {
        sec.outbound_source_refs
            .first()
            .cloned()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| sec.connection_type.clone())
    }
}

pub(super) fn build_local_lan_route_result(
    client_ip: &str,
    target: &str,
    port: u16,
    proto_lower: &str,
    mut steps: Vec<String>,
    en: bool,
) -> RouteExplainResult {
    let reason = if en {
        format!("Target {target} is a local/private address -> direct LAN bypass")
    } else {
        format!("Назначение {target} является локальным/частным адресом -> прямой LAN-маршрут")
    };
    steps.push(format!("3. {reason}"));
    let sec_label = if en {
        "Local Network (LAN)".to_string()
    } else {
        "Локальная сеть (LAN)".to_string()
    };
    RouteExplainResult {
        client_ip: client_ip.to_string(),
        target: target.to_string(),
        port,
        protocol: proto_lower.to_string(),
        matched_section_id: "local_lan".to_string(),
        matched_section_label: sec_label.clone(),
        matched_section: sec_label,
        matched_condition_id: "local_lan".to_string(),
        matched_reason: reason,
        resolved_outbound: "direct".to_string(),
        selected_outbound: "direct".to_string(),
        dns_strategy: "local".to_string(),
        connection_type: "local".to_string(),
        trace_steps: steps.clone(),
        steps,
    }
}

pub(super) fn explain_route_with_mac_table(
    store: &RouterStoreData,
    client_ip: &str,
    target: &str,
    port: u16,
    protocol: &str,
    mac_table: &MacIpTable,
) -> RouteExplainResult {
    let en = is_en_lang(&store.settings.lang);
    let (norm_target, eff_port) = normalize_route_target(target, port);
    let effective_target = if norm_target.is_empty() {
        target.trim().to_string()
    } else {
        norm_target
    };
    let target_lower = crate::config_gen::normalize_domain_ascii(&effective_target);
    let proto_lower = protocol.trim().to_ascii_lowercase();
    let resolved_client_mac = mac_table.resolve_client_mac(client_ip);
    let is_local_ip = is_private_or_local_target_ip(&effective_target, &store.settings);
    let match_ctx = RouteMatchTarget {
        client_ip,
        client_mac: resolved_client_mac.as_deref(),
        mac_table,
        target_lower: &target_lower,
        port: eff_port,
        proto_lower: &proto_lower,
        en,
    };
    let dns_label =
        if crate::platform::is_entware() && store.settings.entware_dns_mode != "override" {
            format!("0.0.0.0:{}", store.settings.entware_dns_port)
        } else {
            "127.0.0.42:53".to_string()
        };
    let mut steps = vec![
        if en {
            format!(
                "1. Incoming packet from {client_ip} -> {effective_target}:{eff_port} ({proto_lower})"
            )
        } else {
            format!(
                "1. Входящий пакет от {client_ip} -> {effective_target}:{eff_port} ({proto_lower})"
            )
        },
        if en {
            format!(
                "2. DNS FakeIP pipeline ({dns_label}, strategy: {})",
                store.settings.dns_strategy
            )
        } else {
            format!(
                "2. DNS FakeIP конвейер ({dns_label}, стратегия: {})",
                store.settings.dns_strategy
            )
        },
    ];

    if store
        .settings
        .excluded_ips
        .iter()
        .any(|ip| client_matches_entry(ip, client_ip, resolved_client_mac.as_deref(), mac_table))
    {
        let reason = if en {
            format!("Client {client_ip} is listed in global excluded_ips -> direct")
        } else {
            format!(
                "Клиент {client_ip} входит в глобальные исключения (excluded_ips) -> прямой маршрут"
            )
        };
        steps.push(format!("3. {reason}"));
        let sec_label = if en {
            "Global Client Exclusion (Direct)".to_string()
        } else {
            "Глобальное исключение клиента (Direct)".to_string()
        };
        return RouteExplainResult {
            client_ip: client_ip.to_string(),
            target: effective_target,
            port: eff_port,
            protocol: proto_lower,
            matched_section_id: "excluded_client".to_string(),
            matched_section_label: sec_label.clone(),
            matched_section: sec_label,
            matched_condition_id: "excluded_ips".to_string(),
            matched_reason: reason,
            resolved_outbound: "direct".to_string(),
            selected_outbound: "direct".to_string(),
            dns_strategy: "system (direct)".to_string(),
            connection_type: "direct".to_string(),
            trace_steps: steps.clone(),
            steps,
        };
    }

    // Check parental profiles first
    #[cfg(feature = "parental")]
    for prof in store.profiles.iter().filter(|p| p.enabled) {
        if prof.device_ips.iter().any(|ip| {
            client_matches_entry(ip, client_ip, resolved_client_mac.as_deref(), mac_table)
        }) && prof.blocked_domains.iter().any(|d| {
            target_lower == d.to_ascii_lowercase()
                || target_lower.ends_with(&format!(".{}", d.to_ascii_lowercase()))
        }) {
            steps.push(if en {
                format!("3. Matched parental profile \"{}\" -> BLOCK", prof.label)
            } else {
                format!(
                    "3. Совпадение с семейным профилем «{}» -> БЛОКИРОВКА",
                    prof.label
                )
            });
            let sec_label = if en {
                format!("Parental profile: {}", prof.label)
            } else {
                format!("Семейный профиль: {}", prof.label)
            };
            return RouteExplainResult {
                client_ip: client_ip.to_string(),
                resolved_outbound: "block".to_string(),
                selected_outbound: "block".to_string(),
                dns_strategy: "reject".to_string(),
                connection_type: "block".to_string(),
                trace_steps: steps.clone(),
                steps,
                target: effective_target.clone(),
                port: eff_port,
                protocol: proto_lower,
                matched_section_id: prof.id.clone(),
                matched_section_label: sec_label.clone(),
                matched_section: sec_label,
                matched_condition_id: "blocked_domains".to_string(),
                matched_reason: if en {
                    format!("Domain '{effective_target}' is blocked by parental profile")
                } else {
                    format!("Домен '{effective_target}' заблокирован семейным профилем")
                },
            };
        }
    }

    // DNS sections emit domain-only `direct` routing rules before all other section rules.
    // Check them first so that a domain in a DNS section is not incorrectly attributed to a
    // later proxy catch-all section whose IP-based rule-set might match the resolved address.
    for sec in store.sections.iter().filter(|s| s.enabled) {
        if sec.action != "dns" && sec.connection_type != "dns" {
            continue;
        }
        if effective_target.parse::<std::net::IpAddr>().is_ok() {
            continue;
        }
        // Collect domains from inline fields and condition_refs (non-inverted only).
        let mut dns_sec_domains: Vec<&str> = Vec::new();
        for d in sec.user_domains.iter().chain(sec.domains.iter()) {
            let t = d.trim();
            if !t.is_empty() {
                dns_sec_domains.push(t);
            }
        }
        for cref in &sec.condition_refs {
            if let Some(cond) = store.conditions.iter().find(|c| c.id == *cref) {
                if !cond.enabled || cond.invert {
                    continue;
                }
                for d in cond.user_domains.iter().chain(cond.domains.iter()) {
                    let t = d.trim();
                    if !t.is_empty() {
                        dns_sec_domains.push(t);
                    }
                }
            }
        }
        let matched_dns_sec = dns_sec_domains.iter().any(|d| {
            let raw = d.trim_start_matches("full:");
            target_lower == raw.to_ascii_lowercase()
                || target_lower.ends_with(&format!(".{}", raw.to_ascii_lowercase()))
        });
        if matched_dns_sec {
            let reason = if en {
                format!(
                    "Domain '{effective_target}' is in DNS section \"{}\"; routed direct with custom DNS resolver",
                    sec.label
                )
            } else {
                format!(
                    "Домен '{effective_target}' находится в DNS-секции «{}»; маршрут direct с кастомным резолвером",
                    sec.label
                )
            };
            steps.push(if en {
                format!(
                    "3. Domain matched DNS section \"{}\" -> DIRECT (custom DNS)",
                    sec.label
                )
            } else {
                format!(
                    "3. Домен совпал с DNS-секцией «{}» → НАПРЯМУЮ (кастомный DNS)",
                    sec.label
                )
            });
            return RouteExplainResult {
                client_ip: client_ip.to_string(),
                target: effective_target,
                port: eff_port,
                protocol: proto_lower,
                matched_section_id: sec.id.clone(),
                matched_section_label: sec.label.clone(),
                matched_section: sec.label.clone(),
                matched_condition_id: "dns_section_domain".to_string(),
                matched_reason: reason,
                resolved_outbound: "direct".to_string(),
                selected_outbound: "direct".to_string(),
                dns_strategy: format!("custom DNS via section \"{}\"", sec.label),
                connection_type: "direct".to_string(),
                trace_steps: steps.clone(),
                steps,
            };
        }
    }

    // Запоминаем первое условие, чьи списки прочитать не удалось: без этого
    // финальный fallback не имеет права утверждать определённый «direct».
    let mut undetermined_reason: Option<String> = None;
    for sec in store.sections.iter().filter(|s| s.enabled) {
        if sec.action == "dns" || sec.connection_type == "dns" {
            continue;
        }
        let resolved_out = resolve_section_explain_outbound(sec, store);

        let is_excluded_client = sec.excluded_ips.iter().any(|ip| {
            client_matches_entry(ip, client_ip, resolved_client_mac.as_deref(), mac_table)
        });
        let is_excluded_port = port_list_matches_port(&sec.exclude_ports, eff_port);
        let is_excluded_domain = sec
            .exclude_domains
            .iter()
            .any(|d| domain_matches_excluded_token(&target_lower, d));
        let is_excluded_subnet = sec.exclude_subnets.iter().any(|s| {
            let clean = s.trim();
            !clean.is_empty()
                && (clean.eq_ignore_ascii_case(&target_lower)
                    || crate::store::ip_in_cidr(effective_target.trim(), clean))
        });
        if is_excluded_client || is_excluded_port || is_excluded_domain || is_excluded_subnet {
            continue;
        }

        let fakeip_active = store.settings.fakeip_enabled;
        let fakeip_v4_label = if store.settings.fakeip_inet4_range.trim().is_empty() {
            "198.18.0.0/15"
        } else {
            store.settings.fakeip_inet4_range.trim()
        };
        let dns_strategy = if fakeip_active && !resolved_out.eq_ignore_ascii_case("direct") {
            format!("fakeip ({fakeip_v4_label})")
        } else if fakeip_active {
            "fakeip / realip".to_string()
        } else {
            "system (77.88.8.8)".to_string()
        };

        if !is_local_ip
            && sec.fully_routed_ips.iter().any(|ip| {
                client_matches_entry(ip, client_ip, resolved_client_mac.as_deref(), mac_table)
            })
        {
            steps.push(if en {
                format!(
                    "3. Client {client_ip} is in full-routing list of section \"{}\" -> {resolved_out}",
                    sec.label
                )
            } else {
                format!(
                    "3. Клиент {client_ip} входит в список полной маршрутизации секции «{}» -> {resolved_out}",
                    sec.label
                )
            });
            return RouteExplainResult {
                client_ip: client_ip.to_string(),
                target: effective_target,
                port: eff_port,
                protocol: proto_lower,
                matched_section_id: sec.id.clone(),
                matched_section_label: sec.label.clone(),
                matched_section: sec.label.clone(),
                matched_condition_id: "fully_routed_ips".to_string(),
                matched_reason: if en {
                    format!("Client {client_ip} is listed in fully_routed_ips")
                } else {
                    format!("Клиент {client_ip} задан в fully_routed_ips")
                },
                resolved_outbound: resolved_out.clone(),
                selected_outbound: resolved_out,
                dns_strategy,
                connection_type: sec.connection_type.clone(),
                trace_steps: steps.clone(),
                steps,
            };
        }

        // Check referenced conditions (aligned with sec.condition_expression and sec.condition_operator)
        let sec_expr_trimmed = sec.condition_expression.trim();
        let sec_op_lower = sec.condition_operator.trim().to_ascii_lowercase();
        let active_ref_conds: Vec<&crate::store::TrafficCondition> = sec
            .condition_refs
            .iter()
            .filter_map(|cref| store.conditions.iter().find(|c| &c.id == cref && c.enabled))
            .collect();

        if !sec_expr_trimmed.is_empty() {
            if let Some(parsed_expr) = crate::store::parse_condition_bool_expr(sec_expr_trimmed) {
                match eval_section_condition_bool_expr(
                    &parsed_expr,
                    &store.conditions,
                    &match_ctx,
                    sec_expr_trimmed,
                ) {
                    Some(ConditionMatch::Undetermined(reason)) => {
                        undetermined_reason.get_or_insert(reason);
                    }
                    Some(ConditionMatch::Matched(reason)) => {
                        steps.push(if en {
                            format!(
                                "3. Matched condition expression \"{sec_expr_trimmed}\" ({reason}) in section \"{}\"",
                                sec.label
                            )
                        } else {
                            format!(
                                "3. Совпадение с булевым выражением «{sec_expr_trimmed}» ({reason}) в секции «{}»",
                                sec.label
                            )
                        });
                        steps.push(if en {
                            format!(
                                "4. Outbound handler: {resolved_out} ({})",
                                sec.connection_type
                            )
                        } else {
                            format!(
                                "4. Выходной обработчик: {resolved_out} ({})",
                                sec.connection_type
                            )
                        });
                        return RouteExplainResult {
                            client_ip: client_ip.to_string(),
                            target: effective_target,
                            port: eff_port,
                            protocol: proto_lower,
                            matched_section_id: sec.id.clone(),
                            matched_section_label: sec.label.clone(),
                            matched_section: sec.label.clone(),
                            matched_condition_id: "condition_expression".to_string(),
                            matched_reason: reason,
                            resolved_outbound: resolved_out.clone(),
                            selected_outbound: resolved_out,
                            dns_strategy,
                            connection_type: sec.connection_type.clone(),
                            trace_steps: steps.clone(),
                            steps,
                        };
                    }
                    None => {}
                }
            }
        } else if sec_op_lower == "not" {
            if !active_ref_conds.is_empty() {
                let mut any_matched = false;
                let mut any_undetermined: Option<String> = None;
                for cond in &active_ref_conds {
                    match match_condition_against_target_with_table(
                        cond,
                        &store.conditions,
                        &match_ctx,
                    ) {
                        Some(ConditionMatch::Matched(_)) => {
                            any_matched = true;
                            break;
                        }
                        Some(ConditionMatch::Undetermined(reason)) => {
                            any_undetermined.get_or_insert(reason);
                        }
                        None => {}
                    }
                }
                if !any_matched {
                    if let Some(reason) = any_undetermined {
                        undetermined_reason.get_or_insert(reason);
                    } else {
                        let cond_labels = active_ref_conds
                            .iter()
                            .map(|c| {
                                if c.name.trim().is_empty() {
                                    c.id.as_str()
                                } else {
                                    c.name.as_str()
                                }
                            })
                            .collect::<Vec<_>>()
                            .join(", ");
                        let matched_cond_id = if active_ref_conds.len() == 1 {
                            active_ref_conds[0].id.clone()
                        } else {
                            format!(
                                "not({})",
                                active_ref_conds
                                    .iter()
                                    .map(|c| c.id.as_str())
                                    .collect::<Vec<_>>()
                                    .join(",")
                            )
                        };
                        let reason = if en {
                            format!("NOT ({cond_labels})")
                        } else {
                            format!("НЕ ({cond_labels})")
                        };
                        steps.push(if en {
                            format!(
                                "3. Matched inverted condition ({reason}) in section \"{}\"",
                                sec.label
                            )
                        } else {
                            format!(
                                "3. Совпадение с инвертированным условием ({reason}) в секции «{}»",
                                sec.label
                            )
                        });
                        steps.push(if en {
                            format!(
                                "4. Outbound handler: {resolved_out} ({})",
                                sec.connection_type
                            )
                        } else {
                            format!(
                                "4. Выходной обработчик: {resolved_out} ({})",
                                sec.connection_type
                            )
                        });
                        return RouteExplainResult {
                            client_ip: client_ip.to_string(),
                            target: effective_target,
                            port: eff_port,
                            protocol: proto_lower,
                            matched_section_id: sec.id.clone(),
                            matched_section_label: sec.label.clone(),
                            matched_section: sec.label.clone(),
                            matched_condition_id: matched_cond_id,
                            matched_reason: reason,
                            resolved_outbound: resolved_out.clone(),
                            selected_outbound: resolved_out,
                            dns_strategy,
                            connection_type: sec.connection_type.clone(),
                            trace_steps: steps.clone(),
                            steps,
                        };
                    }
                }
            }
        } else if sec_op_lower == "and" && active_ref_conds.len() >= 2 {
            let mut all_reasons = Vec::with_capacity(active_ref_conds.len());
            let mut any_failed = false;
            let mut first_undetermined: Option<String> = None;
            for cond in &active_ref_conds {
                match match_condition_against_target_with_table(cond, &store.conditions, &match_ctx)
                {
                    Some(ConditionMatch::Matched(reason)) => all_reasons.push(reason),
                    Some(ConditionMatch::Undetermined(reason)) => {
                        first_undetermined.get_or_insert(reason);
                    }
                    None => {
                        any_failed = true;
                        break;
                    }
                }
            }
            if !any_failed {
                if let Some(reason) = first_undetermined {
                    undetermined_reason.get_or_insert(reason);
                } else {
                    let cond_labels = active_ref_conds
                        .iter()
                        .map(|c| {
                            if c.name.trim().is_empty() {
                                c.id.as_str()
                            } else {
                                c.name.as_str()
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" AND ");
                    let matched_cond_id = active_ref_conds
                        .iter()
                        .map(|c| c.id.as_str())
                        .collect::<Vec<_>>()
                        .join("+");
                    let reason = all_reasons.join(" AND ");
                    steps.push(if en {
                        format!(
                            "3. Matched combined AND conditions \"{cond_labels}\" ({reason}) in section \"{}\"",
                            sec.label
                        )
                    } else {
                        format!(
                            "3. Совпадение всех условий AND «{cond_labels}» ({reason}) в секции «{}»",
                            sec.label
                        )
                    });
                    steps.push(if en {
                        format!(
                            "4. Outbound handler: {resolved_out} ({})",
                            sec.connection_type
                        )
                    } else {
                        format!(
                            "4. Выходной обработчик: {resolved_out} ({})",
                            sec.connection_type
                        )
                    });
                    return RouteExplainResult {
                        client_ip: client_ip.to_string(),
                        target: effective_target,
                        port: eff_port,
                        protocol: proto_lower,
                        matched_section_id: sec.id.clone(),
                        matched_section_label: sec.label.clone(),
                        matched_section: sec.label.clone(),
                        matched_condition_id: matched_cond_id,
                        matched_reason: reason,
                        resolved_outbound: resolved_out.clone(),
                        selected_outbound: resolved_out,
                        dns_strategy,
                        connection_type: sec.connection_type.clone(),
                        trace_steps: steps.clone(),
                        steps,
                    };
                }
            }
        } else {
            for cond in &active_ref_conds {
                match match_condition_against_target_with_table(cond, &store.conditions, &match_ctx)
                {
                    Some(ConditionMatch::Undetermined(reason)) => {
                        undetermined_reason.get_or_insert(reason);
                    }
                    Some(ConditionMatch::Matched(reason)) => {
                        steps.push(if en {
                            format!(
                                "3. Matched condition \"{}\" ({reason}) in section \"{}\"",
                                cond.name, sec.label
                            )
                        } else {
                            format!(
                                "3. Совпадение с условием «{}» ({reason}) в секции «{}»",
                                cond.name, sec.label
                            )
                        });
                        steps.push(if en {
                            format!(
                                "4. Outbound handler: {resolved_out} ({})",
                                sec.connection_type
                            )
                        } else {
                            format!(
                                "4. Выходной обработчик: {resolved_out} ({})",
                                sec.connection_type
                            )
                        });
                        return RouteExplainResult {
                            client_ip: client_ip.to_string(),
                            target: effective_target,
                            port: eff_port,
                            protocol: proto_lower,
                            matched_section_id: sec.id.clone(),
                            matched_section_label: sec.label.clone(),
                            matched_section: sec.label.clone(),
                            matched_condition_id: cond.id.clone(),
                            matched_reason: reason,
                            resolved_outbound: resolved_out.clone(),
                            selected_outbound: resolved_out,
                            dns_strategy,
                            connection_type: sec.connection_type.clone(),
                            trace_steps: steps.clone(),
                            steps,
                        };
                    }
                    None => {}
                }
            }
        }

        // Handle GeoIP exclude_direct before inline matcher evaluation
        if !sec.geoip_codes.is_empty()
            && sec.geoip_mode.trim().eq_ignore_ascii_case("exclude_direct")
            && resolved_out != "direct"
        {
            let comm_dirs = default_community_subnet_dirs();
            for code in &sec.geoip_codes {
                let code_lc = code.trim().to_ascii_lowercase();
                if !code_lc.is_empty()
                    && (check_community_ip_match_in_dirs(&target_lower, &code_lc, &comm_dirs)
                        || check_community_ip_match_in_dirs(
                            &target_lower,
                            &format!("geoip-{code_lc}"),
                            &comm_dirs,
                        ))
                {
                    let reason = if en {
                        format!(
                            "GeoIP exclude_direct ({code}) matched in section \"{}\"",
                            sec.label
                        )
                    } else {
                        format!(
                            "GeoIP exclude_direct ({code}) сработал в секции «{}»",
                            sec.label
                        )
                    };
                    steps.push(format!("3. {reason}"));
                    return RouteExplainResult {
                        client_ip: client_ip.to_string(),
                        target: effective_target,
                        port: eff_port,
                        protocol: proto_lower,
                        matched_section_id: sec.id.clone(),
                        matched_section_label: sec.label.clone(),
                        matched_section: sec.label.clone(),
                        matched_condition_id: format!("geoip-exclude-{code_lc}"),
                        matched_reason: reason,
                        resolved_outbound: "direct".to_string(),
                        selected_outbound: "direct".to_string(),
                        dns_strategy: "fakeip / realip".to_string(),
                        connection_type: "direct".to_string(),
                        trace_steps: steps.clone(),
                        steps,
                    };
                }
            }
        }

        // Also check inline section domains/lists/geosite/ports/protocol
        let has_inline_targets = !sec.community_lists.is_empty()
            || !sec.rule_set_urls.is_empty()
            || !sec.rule_set_with_subnets.is_empty()
            || !sec.domain_ip_lists.is_empty()
            || !sec.domains.is_empty()
            || !sec.user_domains.is_empty()
            || !sec.user_subnets.is_empty()
            || !sec.geoip_codes.is_empty()
            || !sec.geosite_codes.is_empty();
        let has_active_cond_ref = !active_ref_conds.is_empty() || !sec_expr_trimmed.is_empty();
        if has_inline_targets || !has_active_cond_ref {
            let inline_l4_proto = if sec.protocol.len() == 1
                && (sec.protocol[0].eq_ignore_ascii_case("tcp")
                    || sec.protocol[0].eq_ignore_ascii_case("udp"))
            {
                sec.protocol[0].clone()
            } else {
                String::new()
            };
            let inline_cond = crate::store::TrafficCondition {
                id: sec.id.clone(),
                enabled: true,
                name: sec.label.clone(),
                condition_type: "atomic".to_string(),
                community_lists: sec.community_lists.clone(),
                community_subnets: sec.community_subnets,
                rule_set: sec.rule_set_urls.clone(),
                rule_set_with_subnets: sec.rule_set_with_subnets.clone(),
                domain_ip_lists: sec.domain_ip_lists.clone(),
                domains: sec.domains.clone(),
                user_domains: sec.user_domains.clone(),
                exclude_domains: sec.exclude_domains.clone(),
                user_subnets: sec.user_subnets.clone(),
                exclude_subnets: sec.exclude_subnets.clone(),
                geoip_codes: sec.geoip_codes.clone(),
                geoip_mode: sec.geoip_mode.clone(),
                geosite_codes: sec.geosite_codes.clone(),
                client_ips: sec.source_ip_cidr.clone(),
                source_macs: sec.source_macs.clone(),
                ports: sec.ports.clone(),
                source_ports: sec.source_ports.clone(),
                dscp: sec.dscp.clone(),
                l4_proto: inline_l4_proto,
                ..Default::default()
            };
            match match_condition_against_target_with_table(
                &inline_cond,
                &store.conditions,
                &match_ctx,
            ) {
                Some(ConditionMatch::Undetermined(reason)) => {
                    undetermined_reason.get_or_insert(reason);
                }
                Some(ConditionMatch::Matched(reason)) => {
                    steps.push(if en {
                        format!("3. Matched section \"{}\" rules ({reason})", sec.label)
                    } else {
                        format!(
                            "3. Совпадение с правилами секции «{}» ({reason})",
                            sec.label
                        )
                    });
                    steps.push(if en {
                        format!(
                            "4. Outbound handler: {resolved_out} ({})",
                            sec.connection_type
                        )
                    } else {
                        format!(
                            "4. Выходной обработчик: {resolved_out} ({})",
                            sec.connection_type
                        )
                    });
                    return RouteExplainResult {
                        client_ip: client_ip.to_string(),
                        target: effective_target,
                        port: eff_port,
                        protocol: proto_lower,
                        matched_section_id: sec.id.clone(),
                        matched_section_label: sec.label.clone(),
                        matched_section: sec.label.clone(),
                        matched_condition_id: sec.id.clone(),
                        matched_reason: reason,
                        resolved_outbound: resolved_out.clone(),
                        selected_outbound: resolved_out,
                        dns_strategy,
                        connection_type: sec.connection_type.clone(),
                        trace_steps: steps.clone(),
                        steps,
                    };
                }
                None => {}
            }
        }

        let is_empty_catch_all = sec.condition_refs.is_empty()
            && sec_expr_trimmed.is_empty()
            && !section_has_inline_route_matchers(sec);
        if sec.match_all || is_empty_catch_all {
            if is_local_ip {
                return build_local_lan_route_result(
                    client_ip,
                    &effective_target,
                    eff_port,
                    &proto_lower,
                    steps,
                    en,
                );
            }
            let cond_id = if sec.match_all {
                "match_all"
            } else {
                "section_catch_all"
            };
            let reason = if en {
                format!(
                    "Section \"{}\" is configured to route all traffic ({cond_id})",
                    sec.label
                )
            } else {
                format!(
                    "Секция «{}» настроена на перехват всего трафика ({cond_id})",
                    sec.label
                )
            };
            steps.push(format!("3. {reason}"));
            steps.push(if en {
                format!(
                    "4. Outbound handler: {resolved_out} ({})",
                    sec.connection_type
                )
            } else {
                format!(
                    "4. Выходной обработчик: {resolved_out} ({})",
                    sec.connection_type
                )
            });
            return RouteExplainResult {
                client_ip: client_ip.to_string(),
                target: effective_target,
                port: eff_port,
                protocol: proto_lower,
                matched_section_id: sec.id.clone(),
                matched_section_label: sec.label.clone(),
                matched_section: sec.label.clone(),
                matched_condition_id: cond_id.to_string(),
                matched_reason: reason,
                resolved_outbound: resolved_out.clone(),
                selected_outbound: resolved_out,
                dns_strategy,
                connection_type: sec.connection_type.clone(),
                trace_steps: steps.clone(),
                steps,
            };
        }
    }

    if store
        .settings
        .routing_strategy
        .trim()
        .eq_ignore_ascii_case("full_tunnel")
    {
        if is_local_ip {
            return build_local_lan_route_result(
                client_ip,
                &effective_target,
                eff_port,
                &proto_lower,
                steps,
                en,
            );
        }
        let def_sec_id = store.settings.default_tunnel_section.trim();
        let target_sec = store
            .sections
            .iter()
            .find(|s| s.enabled && s.id == def_sec_id)
            .or_else(|| {
                store.sections.iter().find(|s| {
                    s.enabled
                        && !matches!(s.action.as_str(), "dns" | "direct" | "bypass" | "block")
                        && !matches!(
                            s.connection_type.as_str(),
                            "dns" | "direct" | "bypass" | "hosts" | "block" | "desync"
                        )
                })
            })
            .or_else(|| {
                store.sections.iter().find(|s| {
                    s.enabled
                        && !matches!(s.action.as_str(), "dns" | "direct" | "bypass" | "block")
                        && !matches!(
                            s.connection_type.as_str(),
                            "dns" | "direct" | "bypass" | "hosts" | "block"
                        )
                })
            });
        if let Some(sec) = target_sec {
            let resolved_out = resolve_section_explain_outbound(sec, store);
            let reason = if en {
                format!(
                    "Full Tunnel mode routes remaining traffic via \"{}\"",
                    sec.label
                )
            } else {
                format!(
                    "Режим полного туннелирования (Full Tunnel) направляет трафик через «{}»",
                    sec.label
                )
            };
            steps.push(format!("3. {reason}"));
            return RouteExplainResult {
                client_ip: client_ip.to_string(),
                target: effective_target,
                port: eff_port,
                protocol: proto_lower,
                matched_section_id: sec.id.clone(),
                matched_section_label: sec.label.clone(),
                matched_section: sec.label.clone(),
                matched_condition_id: "full_tunnel".to_string(),
                matched_reason: reason,
                resolved_outbound: resolved_out.clone(),
                selected_outbound: resolved_out,
                dns_strategy: if store.settings.fakeip_enabled {
                    "fakeip".to_string()
                } else {
                    "system".to_string()
                },
                connection_type: sec.connection_type.clone(),
                trace_steps: steps.clone(),
                steps,
            };
        } else if crate::store::has_fail_closed_section(store)
            || !store.settings.emergency_direct_bypass
        {
            let reason = if en {
                "Full Tunnel fail-closed reject (no active tunnel outbound)".to_string()
            } else {
                "Блокировка Full Tunnel fail-closed (нет активного туннельного узла)".to_string()
            };
            steps.push(format!("3. {reason}"));
            return RouteExplainResult {
                client_ip: client_ip.to_string(),
                target: effective_target,
                port: eff_port,
                protocol: proto_lower,
                matched_section_id: "full_tunnel_reject".to_string(),
                matched_section_label: "Full Tunnel (Reject)".to_string(),
                matched_section: "Full Tunnel (Reject)".to_string(),
                matched_condition_id: "full_tunnel_reject".to_string(),
                matched_reason: reason,
                resolved_outbound: "block".to_string(),
                selected_outbound: "block".to_string(),
                dns_strategy: "reject".to_string(),
                connection_type: "block".to_string(),
                trace_steps: steps.clone(),
                steps,
            };
        }
    }

    // Какие-то условия ссылаются на списки, содержимое которых прочитать не удалось:
    // утверждать определённый Direct в этом случае нельзя.
    if let Some(reason) = undetermined_reason {
        steps.push(format!("3. {reason}"));
        let sec_label = if en {
            "Undetermined (Unknown)"
        } else {
            "Неопределено (Unknown)"
        };
        return RouteExplainResult {
            client_ip: client_ip.to_string(),
            target: effective_target,
            port: eff_port,
            protocol: proto_lower,
            matched_section_id: "unknown".to_string(),
            matched_section_label: sec_label.to_string(),
            matched_section: sec_label.to_string(),
            matched_condition_id: "unknown".to_string(),
            matched_reason: reason,
            resolved_outbound: "direct".to_string(),
            selected_outbound: "direct".to_string(),
            dns_strategy: "system (77.88.8.8)".to_string(),
            connection_type: "direct".to_string(),
            trace_steps: steps.clone(),
            steps,
        };
    }

    steps.push(if en {
        "3. No section rules matched -> fallback route (route.final = direct)".to_string()
    } else {
        "3. Ни одно правило секций не совпало -> маршрут по умолчанию (route.final = direct)"
            .to_string()
    });
    let final_section = if en {
        "Direct Route (Direct)"
    } else {
        "Прямой маршрут (Direct)"
    };
    RouteExplainResult {
        client_ip: client_ip.to_string(),
        target: effective_target,
        port: eff_port,
        protocol: proto_lower,
        matched_section_id: "final".to_string(),
        matched_section_label: final_section.to_string(),
        matched_section: final_section.to_string(),
        matched_condition_id: "none".to_string(),
        matched_reason: if en {
            "No conditions matched; routed directly (direct)".to_string()
        } else {
            "Не совпало ни одно условие; направлено напрямую (direct)".to_string()
        },
        resolved_outbound: "direct".to_string(),
        selected_outbound: "direct".to_string(),
        dns_strategy: "system (77.88.8.8)".to_string(),
        connection_type: "direct".to_string(),
        trace_steps: steps.clone(),
        steps,
    }
}

pub(super) fn match_list_tag_against_domain(tag_lower: &str, target_lower: &str) -> bool {
    if target_lower.contains(tag_lower) {
        return true;
    }
    let has = |needles: &[&str]| {
        needles.iter().any(|n| {
            target_lower == *n
                || target_lower.ends_with(&format!(".{n}"))
                || target_lower.contains(n)
        })
    };
    match tag_lower {
        "youtube" => has(&[
            "youtube.com",
            "youtu.be",
            "googlevideo.com",
            "ytimg.com",
            "yt3.ggpht.com",
        ]),
        "discord" => has(&[
            "discord.com",
            "discord.gg",
            "discordapp.com",
            "discordapp.net",
            "discord.media",
        ]),
        "telegram" => has(&[
            "t.me",
            "telegram.org",
            "telegram.me",
            "telegra.ph",
            "telesco.pe",
            "tdesktop.com",
            "tx.me",
            "tg.dev",
        ]),
        "openai" | "chatgpt" => has(&[
            "openai.com",
            "chatgpt.com",
            "oaistatic.com",
            "oaiusercontent.com",
        ]),
        "qwen" => has(&[
            "qwen.ai",
            "chat.qwen.ai",
            "qwenlm.ai",
            "tongyi.com",
            "tongyi.aliyun.com",
            "dashscope.aliyuncs.com",
            "modelscope.cn",
        ]),
        "kimi" => has(&[
            "kimi.com",
            "kimi.ai",
            "kimi.moonshot.cn",
            "moonshot.cn",
            "moonshot.ai",
            "byteoversea.com",
            "volcengine.com",
            "volces.com",
            "bytedance.com",
            "bytecdn.com",
            "byted.org",
            "byteimg.com",
        ]),
        "paas_db" => has(&["vercel.com", "supabase.com", "supabase.co", "neon.tech"]),
        "kick" => has(&["kick.com"]),
        "ai" | "ai_all" => has(&[
            "openai.com",
            "chatgpt.com",
            "claude.ai",
            "anthropic.com",
            "gemini.google.com",
            "perplexity.ai",
            "x.ai",
            "grok.com",
            "deepseek.com",
            "huggingface.co",
            "mistral.ai",
            "qwen.ai",
            "chat.qwen.ai",
            "qwenlm.ai",
            "kimi.com",
            "kimi.ai",
            "kimi.moonshot.cn",
            "moonshot.ai",
            "moonshot.cn",
            "byteoversea.com",
            "volcengine.com",
            "volces.com",
            "bytedance.com",
            "bytecdn.com",
            "byted.org",
            "byteimg.com",
        ]),
        "meta" => has(&[
            "instagram.com",
            "cdninstagram.com",
            "facebook.com",
            "fb.com",
            "fbcdn.net",
            "threads.net",
            "whatsapp.com",
        ]),
        "instagram" => has(&["instagram.com", "cdninstagram.com", "ig.me"]),
        "facebook" => has(&["facebook.com", "fb.com", "fbcdn.net"]),
        "twitter" | "x" => has(&["x.com", "twitter.com", "twimg.com", "t.co"]),
        "spotify" => has(&["spotify.com", "scdn.co", "spotifycdn.com"]),
        "netflix" => has(&["netflix.com", "nflxvideo.net", "nflximg.net"]),
        "twitch" => has(&["twitch.tv", "ttvnw.net", "jtvnw.net"]),
        "twitch_ads" => {
            matches!(target_lower, "twitch.tv" | "www.twitch.tv")
                || has(&[
                    "gql.twitch.tv",
                    "usher.ttvnw.net",
                    "ads.twitch.tv",
                    "playlist.ttvnw.net",
                    "static-cdn.jtvnw.net",
                ])
        }
        "tiktok" => has(&["tiktok.com", "tiktokcdn.com", "tiktokv.com", "musical.ly"]),
        "google" => has(&[
            "google.com",
            "gstatic.com",
            "googleapis.com",
            "gmail.com",
            "g.co",
        ]),
        "github" => has(&[
            "github.com",
            "githubusercontent.com",
            "githubassets.com",
            "github.io",
        ]),
        "cloudflare" => has(&[
            "cloudflare.com",
            "cloudflareclient.com",
            "cloudflare-dns.com",
            "one.one.one.one",
        ]),
        "ru" | "category-gov-ru" | "ru_whitelist" | "ru_only_inside" | "ru_domains" => {
            has(&[
                "ya.ru",
                "yandex.ru",
                "vk.com",
                "ok.ru",
                "mail.ru",
                "gosuslugi.ru",
                "sberbank.ru",
                "ozon.ru",
                "wildberries.ru",
                "avito.ru",
                "kinopoisk.ru",
            ]) || target_lower.ends_with(".ru")
                || target_lower.ends_with(".su")
        }
        _ => false,
    }
}

pub(super) fn check_community_ip_match_in_dirs(
    target_ip: &str,
    community_name: &str,
    dirs: &[std::path::PathBuf],
) -> bool {
    let target_t = target_ip.trim();
    if target_t.parse::<std::net::IpAddr>().is_err() {
        return false;
    }
    let name_lc = community_name.trim().to_ascii_lowercase();
    if name_lc.is_empty() {
        return false;
    }
    let canonical =
        crate::config_gen::canonical_community_subnet_service(&name_lc).to_ascii_lowercase();
    let mut names = vec![name_lc.as_str()];
    if canonical != name_lc {
        names.push(canonical.as_str());
    }
    for dir in dirs {
        for name in &names {
            let path = dir.join(format!("community-subnets-{name}.lst"));
            if let Ok(raw) = std::fs::read_to_string(&path) {
                for cidr in crate::config_gen::parse_valid_cidr_list(&raw) {
                    if crate::store::ip_in_cidr(target_t, &cidr) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Результат сопоставления одного условия с целью.
pub(super) enum ConditionMatch {
    /// Условие совпало (строка — причина для трассировки).
    Matched(String),
    /// Содержимое одного из списков условия прочитать не удалось — исход неопределённый.
    Undetermined(String),
}

/// Результат проверки содержимого списка правил по файлам на диске.
pub(super) enum ListContent {
    /// Содержимое прочитано, цель найдена.
    Matched,
    /// Содержимое прочитано, совпадений нет.
    NotMatched,
    /// Содержимое прочитать не удалось (файл отсутствует либо бинарный формат без парсера).
    Unavailable,
}

/// Candidate files for a rule-set token: an explicit path wins outright, otherwise the
/// bare name is looked up in the known ruleset directories (`.lst` text and JSON rulesets).
pub(super) fn rule_set_content_files(
    clean: &str,
    dirs: &[std::path::PathBuf],
) -> Vec<std::path::PathBuf> {
    if crate::config_gen::is_remote_ruleset_url(clean) {
        return Vec::new();
    }
    if clean.contains('/') || clean.contains('\\') {
        return vec![std::path::PathBuf::from(clean)];
    }
    let mut stems: Vec<String> = Vec::new();
    for base in [clean, clean.strip_prefix("trs-").unwrap_or(clean)] {
        for stem in [base.to_string(), format!("community-{base}")] {
            if !stem.is_empty() && !stems.contains(&stem) {
                stems.push(stem);
            }
        }
    }
    let mut out = Vec::new();
    for dir in dirs {
        for stem in &stems {
            for name in [
                format!("{stem}.lst"),
                format!("{stem}-ruleset.json"),
                format!("{stem}.json"),
            ] {
                let p = dir.join(name);
                if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
    }
    out
}

/// Match a parsed ruleset JSON (`rules` array / `domain` / `domain_suffix` keys) against the target.
pub(super) fn json_rules_match_target(
    v: &serde_json::Value,
    target_lower: &str,
    is_ip: bool,
) -> bool {
    if is_ip {
        return false;
    }
    if let Some(rules) = v.get("rules").and_then(serde_json::Value::as_array) {
        return rules
            .iter()
            .any(|r| json_rules_match_target(r, target_lower, is_ip));
    }
    if let Some(entries) = v.get("domain_suffix").and_then(serde_json::Value::as_array)
        && entries
            .iter()
            .filter_map(serde_json::Value::as_str)
            .any(|e| domain_matches_excluded_token(target_lower, e))
    {
        return true;
    }
    if let Some(entries) = v
        .get("domain_keyword")
        .and_then(serde_json::Value::as_array)
        && entries
            .iter()
            .filter_map(serde_json::Value::as_str)
            .any(|e| {
                let kw = e.trim().to_ascii_lowercase();
                !kw.is_empty() && target_lower.contains(&kw)
            })
    {
        return true;
    }
    if let Some(entries) = v.get("domain").and_then(serde_json::Value::as_array) {
        return entries
            .iter()
            .filter_map(serde_json::Value::as_str)
            .any(|e| {
                let d = e.trim().trim_start_matches('.').to_ascii_lowercase();
                !d.is_empty() && target_lower == d
            });
    }
    false
}

/// Check the actual content of a rule-set (`.lst` text or `*-ruleset.json`) for the target.
/// Binary `.trs`/`.srs` have no parser here, so such a list yields [`ListContent::Unavailable`].
pub(super) fn check_rule_set_list_content(
    clean: &str,
    target_lower: &str,
    dirs: &[std::path::PathBuf],
) -> ListContent {
    let is_ip = target_lower.parse::<std::net::IpAddr>().is_ok();
    let mut readable = false;
    let mut unreadable = false;
    for path in rule_set_content_files(clean, dirs) {
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .map(|e| e.to_ascii_lowercase().to_string_lossy().into_owned())
            .unwrap_or_default();
        if ext == "trs" || ext == "srs" {
            // бинарный формат: парсера содержимого в панели нет
            unreadable = true;
            continue;
        }
        let raw = match std::fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(_) => {
                unreadable = true;
                continue;
            }
        };
        if ext == "json" {
            match serde_json::from_str::<serde_json::Value>(&raw) {
                Ok(v) => {
                    readable = true;
                    if json_rules_match_target(&v, target_lower, is_ip) {
                        return ListContent::Matched;
                    }
                }
                Err(_) => unreadable = true,
            }
            continue;
        }
        readable = true;
        let matched = if is_ip {
            crate::config_gen::parse_valid_cidr_list(&raw)
                .iter()
                .any(|cidr| crate::store::ip_in_cidr(target_lower, cidr))
        } else {
            raw.lines()
                .any(|line| domain_matches_excluded_token(target_lower, line))
        };
        if matched {
            return ListContent::Matched;
        }
    }
    if readable && !unreadable {
        ListContent::NotMatched
    } else {
        ListContent::Unavailable
    }
}

pub(super) fn default_community_subnet_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    for env_key in ["TMP_RULESET_FOLDER", "TACHYON_RULESETS_DIR"] {
        if let Ok(val) = std::env::var(env_key) {
            let t = val.trim();
            if !t.is_empty() {
                let p = std::path::PathBuf::from(t);
                if !dirs.contains(&p) {
                    dirs.push(p);
                }
            }
        }
    }
    let ppaths = crate::platform::paths();
    for candidate in [
        PathBuf::from("/tmp/tachyon-core/rulesets"),
        ppaths.rulesets_dir.clone(),
        ppaths.share_dir.join("rulesets"),
        PathBuf::from("/etc/tachyon/rulesets"),
        PathBuf::from("/usr/share/tachyon/rulesets"),
    ] {
        if !dirs.contains(&candidate) {
            dirs.push(candidate);
        }
    }
    dirs
}

#[cfg(test)]
pub(super) fn match_condition_community_lists_in_dirs(
    cond: &crate::store::TrafficCondition,
    target_lower: &str,
    dirs: &[std::path::PathBuf],
) -> Option<String> {
    match match_condition_community_lists_in_dirs_lang(cond, target_lower, dirs, false)? {
        ConditionMatch::Matched(reason) => Some(reason),
        ConditionMatch::Undetermined(_) => None,
    }
}

pub(super) fn match_condition_community_lists_in_dirs_lang(
    cond: &crate::store::TrafficCondition,
    target_lower: &str,
    dirs: &[std::path::PathBuf],
    en: bool,
) -> Option<ConditionMatch> {
    for list in &cond.community_lists {
        let ll = list.trim().to_ascii_lowercase();
        if !ll.is_empty()
            && (match_list_tag_against_domain(&ll, target_lower)
                || (cond.community_subnets
                    && check_community_ip_match_in_dirs(target_lower, &ll, dirs)))
        {
            return Some(ConditionMatch::Matched(if en {
                format!("Community list trs-{list} in condition \"{}\"", cond.name)
            } else {
                format!("Список сообщества trs-{list} в условии «{}»", cond.name)
            }));
        }
    }

    let mut unverified: Option<String> = None;
    for rset in cond
        .rule_set
        .iter()
        .chain(cond.rule_set_with_subnets.iter())
        .chain(cond.domain_ip_lists.iter())
    {
        let clean = rset.trim();
        if clean.is_empty() {
            continue;
        }
        if crate::config_gen::is_community_list_token(clean) {
            let ll = clean.to_ascii_lowercase();
            if match_list_tag_against_domain(&ll, target_lower)
                || check_community_ip_match_in_dirs(target_lower, &ll, dirs)
            {
                return Some(ConditionMatch::Matched(if en {
                    format!("Rule set {clean} in condition \"{}\"", cond.name)
                } else {
                    format!("Набор правил {clean} в условии «{}»", cond.name)
                }));
            }
        }
        // Сверяем содержимое списка (а не только имя), как это делает ядро.
        match check_rule_set_list_content(clean, target_lower, dirs) {
            ListContent::Matched => {
                return Some(ConditionMatch::Matched(if en {
                    format!(
                        "Rule set {clean} matched by list content in condition \"{}\"",
                        cond.name
                    )
                } else {
                    format!(
                        "Набор правил {clean} совпал по содержимому списка в условии «{}»",
                        cond.name
                    )
                }));
            }
            ListContent::NotMatched => {}
            ListContent::Unavailable => {
                if unverified.is_none() {
                    unverified = Some(clean.to_string());
                }
            }
        }
    }
    unverified.map(|name| {
        ConditionMatch::Undetermined(if en {
            format!("Content of list {name} is unavailable — result is undetermined")
        } else {
            format!("Содержимое списка {name} недоступно — результат неопределённый")
        })
    })
}

pub(super) struct RouteMatchTarget<'a> {
    pub(super) client_ip: &'a str,
    pub(super) client_mac: Option<&'a str>,
    pub(super) mac_table: &'a MacIpTable,
    pub(super) target_lower: &'a str,
    pub(super) port: u16,
    pub(super) proto_lower: &'a str,
    pub(super) en: bool,
}

pub(super) fn condition_bool_expr_has_active_leaf(
    expr: &crate::store::ConditionBoolExpr,
    all_conditions: &[crate::store::TrafficCondition],
) -> bool {
    match expr {
        crate::store::ConditionBoolExpr::Cond(cid) => {
            all_conditions.iter().any(|c| c.id == *cid && c.enabled)
        }
        crate::store::ConditionBoolExpr::Not(inner) => {
            condition_bool_expr_has_active_leaf(inner, all_conditions)
        }
        crate::store::ConditionBoolExpr::And(items) => items
            .iter()
            .all(|it| condition_bool_expr_has_active_leaf(it, all_conditions)),
        crate::store::ConditionBoolExpr::Or(items) => items
            .iter()
            .any(|it| condition_bool_expr_has_active_leaf(it, all_conditions)),
    }
}

pub(super) fn eval_section_condition_bool_expr(
    expr: &crate::store::ConditionBoolExpr,
    all_conditions: &[crate::store::TrafficCondition],
    ctx: &RouteMatchTarget<'_>,
    raw_expr: &str,
) -> Option<ConditionMatch> {
    match expr {
        crate::store::ConditionBoolExpr::Cond(cid) => {
            let cond = all_conditions.iter().find(|c| c.id == *cid && c.enabled)?;
            match_condition_against_target_with_table(cond, all_conditions, ctx)
        }
        crate::store::ConditionBoolExpr::Not(inner) => {
            if !condition_bool_expr_has_active_leaf(inner, all_conditions) {
                return None;
            }
            match eval_section_condition_bool_expr(inner, all_conditions, ctx, raw_expr) {
                Some(ConditionMatch::Matched(_)) => None,
                Some(ConditionMatch::Undetermined(reason)) => {
                    Some(ConditionMatch::Undetermined(reason))
                }
                None => Some(ConditionMatch::Matched(if ctx.en {
                    format!("NOT ({raw_expr})")
                } else {
                    format!("НЕ ({raw_expr})")
                })),
            }
        }
        crate::store::ConditionBoolExpr::And(items) => {
            let mut reasons = Vec::with_capacity(items.len());
            let mut undetermined: Option<String> = None;
            for item in items {
                if !condition_bool_expr_has_active_leaf(item, all_conditions) {
                    return None;
                }
                match eval_section_condition_bool_expr(item, all_conditions, ctx, raw_expr) {
                    Some(ConditionMatch::Matched(r)) => reasons.push(r),
                    Some(ConditionMatch::Undetermined(r)) => {
                        undetermined.get_or_insert(r);
                    }
                    None => return None,
                }
            }
            if let Some(reason) = undetermined {
                Some(ConditionMatch::Undetermined(reason))
            } else {
                Some(ConditionMatch::Matched(reasons.join(" AND ")))
            }
        }
        crate::store::ConditionBoolExpr::Or(items) => {
            let mut undetermined: Option<String> = None;
            for item in items {
                match eval_section_condition_bool_expr(item, all_conditions, ctx, raw_expr) {
                    Some(ConditionMatch::Matched(r)) => return Some(ConditionMatch::Matched(r)),
                    Some(ConditionMatch::Undetermined(r)) => {
                        undetermined.get_or_insert(r);
                    }
                    None => {}
                }
            }
            undetermined.map(ConditionMatch::Undetermined)
        }
    }
}

pub(super) fn match_condition_against_target_with_table(
    cond: &crate::store::TrafficCondition,
    all_conditions: &[crate::store::TrafficCondition],
    ctx: &RouteMatchTarget<'_>,
) -> Option<ConditionMatch> {
    match cond.condition_type.as_str() {
        "all" if !cond.children.is_empty() => {
            let mut matched_reasons = Vec::new();
            let mut undetermined: Option<String> = None;
            for cid in &cond.children {
                let child = all_conditions.iter().find(|c| c.id == *cid && c.enabled)?;
                match match_condition_against_target_with_table(child, all_conditions, ctx)? {
                    ConditionMatch::Matched(reason) => matched_reasons.push(reason),
                    ConditionMatch::Undetermined(reason) => undetermined = Some(reason),
                }
            }
            // Пока хоть один вложенный список не прочитан, совпадение не подтверждено.
            if let Some(reason) = undetermined {
                return Some(ConditionMatch::Undetermined(reason));
            }
            return Some(ConditionMatch::Matched(matched_reasons.join(" AND ")));
        }
        "any" if !cond.children.is_empty() => {
            let mut undetermined: Option<String> = None;
            for cid in &cond.children {
                if let Some(child) = all_conditions.iter().find(|c| c.id == *cid && c.enabled) {
                    match match_condition_against_target_with_table(child, all_conditions, ctx) {
                        Some(ConditionMatch::Matched(reason)) => {
                            return Some(ConditionMatch::Matched(reason));
                        }
                        Some(ConditionMatch::Undetermined(reason)) => undetermined = Some(reason),
                        None => {}
                    }
                }
            }
            return undetermined.map(ConditionMatch::Undetermined);
        }
        "not" if !cond.children.is_empty() => {
            let cid = &cond.children[0];
            let child = all_conditions.iter().find(|c| c.id == *cid && c.enabled)?;
            return match match_condition_against_target_with_table(child, all_conditions, ctx) {
                Some(ConditionMatch::Matched(_)) => None,
                Some(ConditionMatch::Undetermined(reason)) => {
                    Some(ConditionMatch::Undetermined(reason))
                }
                None => Some(ConditionMatch::Matched(if ctx.en {
                    format!("Negation of condition \"{}\"", cond.name)
                } else {
                    format!("Отрицание условия «{}»", cond.name)
                })),
            };
        }
        _ => {}
    }

    if !cond.l4_proto.is_empty() && !cond.l4_proto.eq_ignore_ascii_case(ctx.proto_lower) {
        return None;
    }
    let eff = cond.effective_source_macs();
    let has_client_filter = !cond.client_ips.is_empty() || !eff.is_empty();
    if has_client_filter
        && !cond
            .client_ips
            .iter()
            .chain(eff.iter())
            .any(|entry| client_matches_entry(entry, ctx.client_ip, ctx.client_mac, ctx.mac_table))
    {
        return None;
    }
    if cond
        .exclude_client_ips
        .iter()
        .any(|entry| client_matches_entry(entry, ctx.client_ip, ctx.client_mac, ctx.mac_table))
    {
        return None;
    }
    if cond
        .exclude_domains
        .iter()
        .any(|d| domain_matches_excluded_token(ctx.target_lower, d))
    {
        return None;
    }

    if cond
        .domains
        .iter()
        .chain(cond.user_domains.iter())
        .any(|d| {
            let dl = d.trim().to_ascii_lowercase();
            !dl.is_empty()
                && (ctx.target_lower == dl || ctx.target_lower.ends_with(&format!(".{dl}")))
        })
    {
        return Some(ConditionMatch::Matched(if ctx.en {
            format!("Custom domain in condition \"{}\"", cond.name)
        } else {
            format!("Пользовательский домен в условии «{}»", cond.name)
        }));
    }

    if !cond.ports.is_empty() && port_list_matches_port(&cond.ports, ctx.port) {
        return Some(ConditionMatch::Matched(if ctx.en {
            format!("Port {} in condition \"{}\"", ctx.port, cond.name)
        } else {
            format!("Порт {} в условии «{}»", ctx.port, cond.name)
        }));
    }

    if !cond.user_subnets.is_empty()
        && cond.user_subnets.iter().any(|s| {
            let clean = s.trim();
            !clean.is_empty()
                && (clean.eq_ignore_ascii_case(ctx.target_lower)
                    || crate::store::ip_in_cidr(ctx.target_lower, clean))
        })
    {
        return Some(ConditionMatch::Matched(if ctx.en {
            format!("Subnet in condition \"{}\"", cond.name)
        } else {
            format!("Подсеть в условии «{}»", cond.name)
        }));
    }

    let comm_dirs = default_community_subnet_dirs();
    if let Some(m) =
        match_condition_community_lists_in_dirs_lang(cond, ctx.target_lower, &comm_dirs, ctx.en)
    {
        return Some(m);
    }

    for gs in &cond.geosite_codes {
        let gl = gs.trim().to_ascii_lowercase();
        if !gl.is_empty() && match_list_tag_against_domain(&gl, ctx.target_lower) {
            return Some(ConditionMatch::Matched(if ctx.en {
                format!("Geosite list geosite-{gs} in condition \"{}\"", cond.name)
            } else {
                format!("Набор geosite-{gs} в условии «{}»", cond.name)
            }));
        }
    }

    if has_client_filter
        && cond.domains.is_empty()
        && cond.user_domains.is_empty()
        && cond.ports.is_empty()
        && cond.user_subnets.is_empty()
        && cond.community_lists.is_empty()
        && cond.rule_set.is_empty()
        && cond.rule_set_with_subnets.is_empty()
        && cond.domain_ip_lists.is_empty()
        && cond.geosite_codes.is_empty()
    {
        return Some(ConditionMatch::Matched(if ctx.en {
            format!("Device/source in condition \"{}\"", cond.name)
        } else {
            format!("Устройство/источник в условии «{}»", cond.name)
        }));
    }
    None
}

pub(super) struct RouteTraceInput<'a> {
    pub(super) d: &'a RouterStoreData,
    pub(super) client_ip: &'a str,
    pub(super) domain: &'a str,
    pub(super) target_or_ip: &'a str,
    pub(super) port: u16,
    pub(super) protocol: &'a str,
    pub(super) nft_active: bool,
    pub(super) wan6_available: bool,
    pub(super) mac_table: &'a MacIpTable,
}

/// Build the unified 7-stage routing explanation JSON used by CLI, RPC (`trace_rules`/`route_explain`), and HTTP API.
#[cfg(any(feature = "tg-bot", test))]
pub fn build_route_trace_json(
    d: &RouterStoreData,
    client_ip: &str,
    domain: &str,
    target_or_ip: &str,
    port: u16,
    protocol: &str,
    nft_active: bool,
) -> Value {
    let mac_table = load_system_mac_ip_table();
    let (_lan_v6, wan_v6, _) = crate::sys_info::detect_router_ipv6_ips();
    build_route_trace_json_with_mac_table(&RouteTraceInput {
        d,
        client_ip,
        domain,
        target_or_ip,
        port,
        protocol,
        nft_active,
        wan6_available: !wan_v6.is_empty(),
        mac_table: &mac_table,
    })
}

/// Async variant of [`build_route_trace_json`] using non-blocking Tokio file reads.
pub async fn build_route_trace_json_async(
    d: &RouterStoreData,
    client_ip: &str,
    domain: &str,
    target_or_ip: &str,
    port: u16,
    protocol: &str,
    nft_active: bool,
) -> Value {
    let (mac_table, v6_res) = tokio::join!(
        load_system_mac_ip_table_async(),
        tokio::task::spawn_blocking(crate::sys_info::detect_router_ipv6_ips),
    );
    let (_lan_v6, wan_v6, _) = v6_res.unwrap_or_default();
    build_route_trace_json_with_mac_table(&RouteTraceInput {
        d,
        client_ip,
        domain,
        target_or_ip,
        port,
        protocol,
        nft_active,
        wan6_available: !wan_v6.is_empty(),
        mac_table: &mac_table,
    })
}

pub(super) fn build_route_trace_json_with_mac_table(input: &RouteTraceInput<'_>) -> Value {
    let RouteTraceInput {
        d,
        client_ip,
        domain,
        target_or_ip,
        port,
        protocol,
        nft_active,
        wan6_available,
        mac_table,
    } = *input;
    let raw_target = if !domain.trim().is_empty() {
        domain.trim()
    } else if !target_or_ip.trim().is_empty() {
        target_or_ip.trim()
    } else {
        "example.com"
    };
    let (norm_target, eff_port) = normalize_route_target(raw_target, port);
    let effective_target = if norm_target.is_empty() {
        raw_target
    } else {
        norm_target.as_str()
    };
    let client_mac = mac_table.resolve_client_mac(client_ip);
    let tr = explain_route_with_mac_table(
        d,
        client_ip,
        effective_target,
        eff_port,
        protocol,
        mac_table,
    );
    let ipv6_state = crate::store::resolve_effective_ipv6_state(&d.settings, wan6_available);
    let runtime_dns_strategy = crate::store::effective_dns_strategy(&d.settings, ipv6_state);
    let is_local =
        tr.connection_type.eq_ignore_ascii_case("local") || tr.matched_section_id == "local_lan";
    let is_excluded_client = tr.matched_section_id == "excluded_client";
    let is_direct = tr.selected_outbound.eq_ignore_ascii_case("direct") || is_local;
    let is_block = tr.selected_outbound.eq_ignore_ascii_case("block")
        || tr.connection_type.eq_ignore_ascii_case("block");
    let is_desync = tr.connection_type.eq_ignore_ascii_case("desync") && !is_direct && !is_block;
    // Исход неопределён: содержимое какого-то списка прочитать не удалось.
    let is_undetermined = tr.matched_condition_id == "unknown";
    let verdict = if is_undetermined {
        "unknown"
    } else if is_local {
        "local"
    } else if is_block {
        "block"
    } else if is_desync {
        "desync"
    } else if is_direct {
        "direct"
    } else {
        "proxied"
    };
    let action_str = if is_undetermined {
        "unknown"
    } else if is_block {
        "block"
    } else if is_direct {
        "direct"
    } else {
        "proxy"
    };

    let matched_sec = d.sections.iter().find(|s| s.id == tr.matched_section_id);
    let sec_src = matched_sec
        .and_then(|s| s.outbound_source_refs.first())
        .and_then(|ref_id| d.outbound_sources.iter().find(|o| &o.id == ref_id));
    let fallback_src = sec_src.or_else(|| d.outbound_sources.first());
    let srv_addr = if is_desync {
        effective_target
    } else if is_direct || is_block {
        ""
    } else {
        fallback_src
            .map(|s| s.server.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("127.0.0.1")
    };
    let srv_port = if is_desync {
        tr.port
    } else if is_direct || is_block {
        0
    } else {
        fallback_src.map(|s| s.server_port).unwrap_or(443)
    };
    let srv_proto = if is_desync {
        "desync"
    } else if is_local {
        "local"
    } else if is_direct {
        "direct"
    } else if is_block {
        "block"
    } else {
        fallback_src
            .map(|s| s.source_type.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&tr.connection_type)
    };

    let fw_kind = crate::platform::firewall_kind();
    let is_iptables = fw_kind == crate::platform::FirewallKind::Iptables;
    let proxy_mode = d.settings.proxy_mode.as_str();
    let is_tproxy = proxy_mode == "tproxy";
    let is_ebpf = proxy_mode == "ebpf";
    let is_tun = proxy_mode == "tun";
    let is_socks = proxy_mode == "socks";
    let intercepted = !is_socks && nft_active && !is_direct && !is_local && !is_excluded_client;
    let nft_action = if is_socks {
        "socks"
    } else if !nft_active {
        if is_iptables {
            "iptables_inactive"
        } else if is_ebpf {
            "ebpf_policy_route_inactive"
        } else {
            "nft_inactive"
        }
    } else if is_local || is_excluded_client {
        "return"
    } else if is_direct {
        "accept"
    } else if is_block {
        "reject"
    } else if is_tun {
        "tun"
    } else if is_ebpf {
        "ebpf"
    } else {
        "tproxy"
    };
    let en = is_en_lang(&d.settings.lang);
    let fw_stage_name = if is_iptables {
        if en {
            "iptables Interception"
        } else {
            "Перехват iptables"
        }
    } else if is_ebpf {
        if en {
            "eBPF TC Interception"
        } else {
            "Перехват eBPF TC"
        }
    } else if en {
        "nftables Interception"
    } else {
        "Перехват nftables"
    };
    let fw_table_name = if is_iptables {
        if is_tun {
            "iptables (filter/nat)"
        } else {
            "iptables (mangle/nat)"
        }
    } else if is_ebpf {
        "eBPF TC (bpf_sk_assign)"
    } else {
        "inet TachyonTable"
    };
    let fw_chain_name = if is_iptables {
        if is_tun {
            "TACHYON_FORWARD"
        } else {
            "TACHYON_PREROUTING"
        }
    } else if is_ebpf {
        "tc-ingress"
    } else if is_tun {
        "forward"
    } else {
        "prerouting"
    };
    let nft_details = if is_socks {
        if en {
            "SOCKS/Mixed mode active; packet interception table is not used"
        } else {
            "Активен режим SOCKS/Mixed; перехват фаерволом не используется"
        }
    } else if !nft_active {
        if is_iptables {
            if en {
                "iptables chains TACHYON_* are not loaded (traffic goes directly via WAN)"
            } else {
                "Цепочки iptables TACHYON_* не загружены (трафик идёт напрямую через WAN)"
            }
        } else if en {
            "Table inet TachyonTable is not loaded in kernel (traffic goes directly via WAN)"
        } else {
            "Таблица inet TachyonTable не загружена в ядро (трафик идёт напрямую через WAN)"
        }
    } else if is_local {
        if en {
            "Local/private IP matched local network bypass"
        } else {
            "Локальный/частный IP прошёл напрямую мимо перехвата"
        }
    } else if is_excluded_client {
        if en {
            "Client is in excluded_ips; packet bypassed interception"
        } else {
            "Клиент в excluded_ips; пакет пропущен в обход перехвата"
        }
    } else if is_direct {
        if en {
            "Direct/bypass section; packet bypassed proxy interception"
        } else {
            "Секция direct/bypass; пакет направлен напрямую"
        }
    } else if is_tun {
        if en {
            "Packet routed into TUN interface of tachyon-core"
        } else {
            "Пакет направлен в TUN-интерфейс tachyon-core"
        }
    } else if en {
        "Packet redirected to tproxy :1602 with fwmark 0x20000000"
    } else {
        "Пакет направлен в tproxy :1602 с меткой 0x20000000"
    };

    let is_ip_target = tr.target.parse::<std::net::IpAddr>().is_ok();
    let is_private_target = is_private_or_local_target_ip(&tr.target, &d.settings);
    let inbound_tag = if is_socks {
        "mixed-in"
    } else if is_tun {
        "tun-in"
    } else {
        "tproxy-in"
    };
    let fakeip_range_trace = if d.settings.fakeip_inet4_range.trim().is_empty() {
        "198.18.0.0/15"
    } else {
        d.settings.fakeip_inet4_range.trim()
    };
    let dns_stage_fakeip = d.settings.fakeip_enabled
        && !is_direct
        && !is_local
        && !is_excluded_client
        && !is_ip_target;
    let dns_stage_mode = if is_local {
        "local"
    } else if is_direct || is_excluded_client {
        "realip"
    } else if d.settings.fakeip_enabled {
        "fakeip"
    } else {
        "realip"
    };
    let (dns_upstream_label, sim_dns_resolution) = resolve_configured_dns_upstream(
        d,
        matched_sec,
        is_direct,
        is_local,
        is_excluded_client,
        is_ip_target,
        dns_stage_fakeip,
    );
    let dns_resolver_label =
        if crate::platform::is_entware() && d.settings.entware_dns_mode != "override" {
            format!(
                "{} (0.0.0.0:{})",
                dns_upstream_label, d.settings.entware_dns_port
            )
        } else {
            dns_upstream_label.clone()
        };
    let dns_stage_details = if is_local {
        if en {
            "Local destination does not require remote DNS resolution".to_string()
        } else {
            "Локальное назначение не требует удалённого DNS-резолва".to_string()
        }
    } else if dns_stage_fakeip {
        if en {
            format!("Domain matched through FakeIP table ({fakeip_range_trace})")
        } else {
            format!("Домен сопоставлен через таблицу FakeIP ({fakeip_range_trace})")
        }
    } else if d.settings.fakeip_enabled && (is_direct || is_excluded_client) {
        if en {
            "Bypass/direct route uses real IP resolution (BypassRealIp)".to_string()
        } else {
            "Прямой маршрут использует реальный IP без подмены FakeIP (BypassRealIp)".to_string()
        }
    } else if en {
        "Real IP name resolution without FakeIP substitution".to_string()
    } else {
        "Используется реальное разрешение имён без подмены FakeIP".to_string()
    };

    let pbr_table = if is_socks || is_local || is_excluded_client {
        "main".to_string()
    } else if is_tun {
        format!("tun ({})", d.settings.tun_interface)
    } else {
        crate::net_stack::TPROXY_ROUTE_TABLE.to_string()
    };
    let pbr_ip_rule = if is_socks || is_local || is_excluded_client {
        "main (direct)".to_string()
    } else if is_tun {
        format!("dev {}", d.settings.tun_interface)
    } else {
        format!(
            "fwmark {} table {}",
            crate::net_stack::TPROXY_FWMARK,
            crate::net_stack::TPROXY_ROUTE_TABLE
        )
    };
    let pbr_route = if is_socks || is_local || is_excluded_client {
        "default via WAN".to_string()
    } else if is_tun {
        format!("default dev {}", d.settings.tun_interface)
    } else {
        "local 0.0.0.0/0 dev lo".to_string()
    };
    let pbr_details = if is_socks || is_local || is_excluded_client {
        if en {
            "Standard main routing table (no TProxy policy routing)"
        } else {
            "Используется основная таблица маршрутизации (без TProxy PBR)"
        }
    } else if is_tun {
        if en {
            "Traffic forwarded into TUN virtual interface"
        } else {
            "Трафик направляется в виртуальный интерфейс TUN"
        }
    } else if nft_active {
        if en {
            "Routing table 100 delivers the packet to Tachyon Core socket (:1602)"
        } else {
            "Таблица маршрутизации 100 доставляет пакет в сокет Tachyon Core (:1602)"
        }
    } else if en {
        "PBR policy inactive — firewall rules are not loaded"
    } else {
        "Политика PBR неактивна — правила фаервола не загружены"
    };

    let group_type = if is_local {
        "local"
    } else if is_direct {
        "direct"
    } else if is_block {
        "block"
    } else {
        "selector"
    };

    let runtime_outbound_tag = if tr.matched_section_id.trim().is_empty() {
        String::new()
    } else {
        crate::config_gen::resolve_section_outbound_tags(d)
            .get(&tr.matched_section_id)
            .cloned()
            .unwrap_or_default()
    };

    json!({
        "success": true,
        "verdict": verdict,
        "action": action_str,
        "engine": "tachyon-core",
        "target": tr.target,
        "client": client_ip,
        "client_ip": tr.client_ip,
        "domain": domain,
        "dest_ip": if target_or_ip != domain { target_or_ip } else { "" },
        "source_ip": client_ip,
        "protocol": tr.protocol,
        "proto": tr.protocol,
        "port": tr.port,
        "rule_matched": tr.matched_condition_id,
        "matched_rule": {
            "type": "condition",
            "value": tr.matched_condition_id,
            "section": tr.matched_section,
            "action": action_str
        },
        "section": tr.matched_section,
        "matched_section_id": tr.matched_section_id,
        "matched_section_label": tr.matched_section_label,
        "matched_section": tr.matched_section,
        "matched_condition_id": tr.matched_condition_id,
        "matched_reason": tr.matched_reason,
        "outbound": tr.selected_outbound,
        "outbound_label": tr.selected_outbound,
        "resolved_outbound": tr.resolved_outbound,
        "selected_outbound": tr.selected_outbound,
        "runtime_outbound_tag": runtime_outbound_tag,
        "dns_strategy": tr.dns_strategy,
        "runtime_dns_strategy": runtime_dns_strategy,
        "dns_upstream": dns_upstream_label,
        "dns_resolution": sim_dns_resolution,
        "fake_ip": Value::Null,
        "resolved_ip": Value::Null,
        "trace_kind": "simulation",
        "simulation_fields": [
            "verdict",
            "action",
            "section",
            "outbound",
            "selected_outbound",
            "dns_strategy",
            "dns_upstream",
            "dns_resolution",
            "fakeip_active"
        ],
        "live_only_fields": [
            "fake_ip",
            "resolved_ip",
            "remote_proxy_resolved_ip"
        ],
        "ipv6_effective_state": ipv6_state.as_str(),
        "connection_type": tr.connection_type,
        "reason": tr.matched_reason,
        "query": {
            "client": client_ip,
            "client_mac": client_mac,
            "target": tr.target,
            "target_type": if is_ip_target { "ip" } else { "domain" },
            "port": tr.port,
            "proto": tr.protocol
        },
        "stages": {
            "1_client_classification": {
                "stage": 1,
                "name": if en { "Client Classification" } else { "Классификация клиента" },
                "client": client_ip,
                "ip": client_ip,
                "mac": client_mac,
                "client_type": "lan",
                "is_excluded": is_excluded_client,
                "details": if is_excluded_client {
                    if en {
                        format!("LAN client {client_ip} is excluded globally (direct)")
                    } else {
                        format!("Клиент {client_ip} находится в глобальных исключениях (direct)")
                    }
                } else if en {
                    format!("LAN client {client_ip} is included in routing")
                } else {
                    format!("Клиент локальной сети {client_ip} включен в обработку")
                }
            },
            "2_target_classification": {
                "stage": 2,
                "name": if en { "Target Classification" } else { "Классификация назначения" },
                "target": tr.target,
                "target_type": if is_ip_target { "ip" } else { "domain" },
                "port": tr.port,
                "proto": tr.protocol,
                "is_private_ip": is_private_target,
                "is_fakeip": dns_stage_fakeip,
                "details": if en {
                    format!("Target {}:{} ({})", tr.target, tr.port, tr.protocol.to_uppercase())
                } else {
                    format!("Назначение {}:{} ({})", tr.target, tr.port, tr.protocol.to_uppercase())
                }
            },
            "3_section_matching": {
                "stage": 3,
                "name": if en { "Section Rules Matching" } else { "Сопоставление правил секции" },
                "matched_section": tr.matched_section,
                "section_label": tr.matched_section,
                "action": action_str,
                "rule_type": "condition",
                "rule_value": tr.matched_condition_id,
                "details": tr.matched_reason
            },
            "4_dns_decision": {
                "stage": 4,
                "name": if en { "DNS / FakeIP Decision" } else { "Решение DNS / FakeIP" },
                "mode": dns_stage_mode,
                "resolver": dns_resolver_label,
                "dns_upstream": dns_upstream_label,
                "dns_resolution": sim_dns_resolution,
                "fake_ip": Value::Null,
                "resolved_ip": Value::Null,
                "fakeip_active": dns_stage_fakeip,
                "ipv6_effective_state": ipv6_state.as_str(),
                "runtime_dns_strategy": runtime_dns_strategy,
                "details": dns_stage_details
            },
            "5_nftables_interception": {
                "stage": 5,
                "name": fw_stage_name,
                "table": fw_table_name,
                "chain": fw_chain_name,
                "hook": "prerouting",
                "intercepted": intercepted,
                "fwmark": crate::net_stack::TPROXY_FWMARK,
                "action": nft_action,
                "details": nft_details
            },
            "6_policy_routing": {
                "stage": 6,
                "name": if en { "Policy Routing (PBR)" } else { "Политика маршрутизации (PBR)" },
                "table": pbr_table,
                "ip_rule": pbr_ip_rule,
                "route": pbr_route,
                "details": pbr_details
            },
            "7_engine_outbound": {
                "stage": 7,
                "name": if en { "Core Outbound Node" } else { "Исходящий узел ядра" },
                "engine": "tachyon-core",
                "engaged": nft_active || !is_tproxy,
                "inbound_tag": inbound_tag,
                "group_tag": tr.matched_section,
                "group_type": group_type,
                "outbound_tag": tr.selected_outbound,
                "selected_node": tr.selected_outbound,
                "node_type": srv_proto,
                "server_address": srv_addr,
                "server_port": srv_port,
                "transport": tr.protocol,
                "details": if en {
                    format!("Traffic routed via {} ({})", tr.selected_outbound, srv_proto.to_uppercase())
                } else {
                    format!("Трафик отправлен через узел {} ({})", tr.selected_outbound, srv_proto.to_uppercase())
                }
            }
        },
        "explanation": {
            "ru": format!(
                "Трафик от {client_ip} к {}:{} ({}) попал в секцию '{}' ({}) и направлен через '{}'.",
                tr.target, tr.port, tr.protocol.to_uppercase(), tr.matched_section, tr.matched_reason, tr.selected_outbound
            ),
            "en": format!(
                "Traffic from {client_ip} to {}:{} ({}) matched section '{}' ({}) and routed via '{}'.",
                tr.target, tr.port, tr.protocol.to_uppercase(), tr.matched_section, tr.matched_reason, tr.selected_outbound
            )
        },
        "trace_steps": tr.trace_steps,
        "steps": [
            { "stage": "ingress", "detail": format!("{} {}:{}", tr.protocol.to_uppercase(), tr.target, tr.port), "matched": true },
            { "stage": "rule", "detail": tr.matched_condition_id, "matched": true },
            { "stage": "outbound", "detail": tr.selected_outbound, "matched": true }
        ]
    })
}

pub(super) fn extract_engine_evidence_text(val: Option<&Value>) -> Option<String> {
    let val = val?;
    match val {
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
        Value::Array(items) => {
            let parts: Vec<String> = items
                .iter()
                .filter_map(|item| extract_engine_evidence_text(Some(item)))
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join(", "))
            }
        }
        Value::Object(map) if !map.is_empty() => serde_json::to_string(val).ok(),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

pub(super) fn resolve_configured_dns_upstream(
    d: &RouterStoreData,
    matched_sec: Option<&crate::store::RoutingSection>,
    is_direct: bool,
    is_local: bool,
    is_excluded_client: bool,
    is_ip_target: bool,
    dns_stage_fakeip: bool,
) -> (String, String) {
    let (dns_type_raw, servers): (&str, &[String]) = if let Some(sec) = matched_sec {
        if sec.routed_dns_enabled && !sec.routed_dns_use_global {
            let t = if sec.routed_dns_type.trim().is_empty() {
                d.settings.dns_type.as_str()
            } else {
                sec.routed_dns_type.as_str()
            };
            let s = if sec.routed_dns_servers.is_empty() {
                d.settings.dns_servers.as_slice()
            } else {
                sec.routed_dns_servers.as_slice()
            };
            (t, s)
        } else {
            let t = if sec.dns_type.trim().is_empty() {
                d.settings.dns_type.as_str()
            } else {
                sec.dns_type.as_str()
            };
            let s = if sec.dns_servers.is_empty() {
                d.settings.dns_servers.as_slice()
            } else {
                sec.dns_servers.as_slice()
            };
            (t, s)
        }
    } else {
        (
            d.settings.dns_type.as_str(),
            d.settings.dns_servers.as_slice(),
        )
    };
    let clean_type = if dns_type_raw.trim().is_empty() {
        "system"
    } else {
        dns_type_raw.trim()
    };
    let clean_servers: Vec<&str> = servers
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    let upstream_label = if clean_servers.is_empty() {
        clean_type.to_string()
    } else {
        format!("{clean_type} ({})", clean_servers.join(", "))
    };
    let dns_resolution = if is_ip_target {
        "direct_ip"
    } else if is_direct || is_local || is_excluded_client {
        "local"
    } else if dns_stage_fakeip {
        "remote_proxy"
    } else {
        "local"
    };
    (upstream_label, dns_resolution.to_string())
}

pub(super) fn merge_engine_dns_fields(out: &mut Value, engine_res: &Value, en: bool) {
    let fake_ip = engine_res
        .get("fake_ip")
        .or_else(|| engine_res.get("fakeip"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let dns_upstream = engine_res
        .get("dns_upstream")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let dns_resolution = engine_res
        .get("dns_resolution")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let dest_addrs: Vec<String> = engine_res
        .get("destination_addresses")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    let resolved_ip = dest_addrs
        .iter()
        .find(|ip| Some(ip.as_str()) != fake_ip.as_deref())
        .cloned();

    if let Some(ref fip) = fake_ip {
        out["fake_ip"] = json!(fip);
    }
    if let Some(ref rip) = resolved_ip {
        out["resolved_ip"] = json!(rip);
        if out
            .get("dest_ip")
            .and_then(Value::as_str)
            .is_none_or(|s| s.trim().is_empty())
        {
            out["dest_ip"] = json!(rip);
        }
    }
    if let Some(ref up) = dns_upstream {
        out["dns_upstream"] = json!(up);
    }
    if let Some(ref res) = dns_resolution {
        out["dns_resolution"] = json!(res);
    }
    if !dest_addrs.is_empty() {
        out["destination_addresses"] = json!(dest_addrs);
    }
    if let Some(tk) = engine_res.get("trace_kind").and_then(Value::as_str)
        && !tk.trim().is_empty()
    {
        out["trace_kind"] = json!(tk);
    }
    if let Some(lof) = engine_res.get("live_only_fields")
        && lof.is_array()
    {
        out["live_only_fields"] = lof.clone();
    }

    if let Some(stage4) = out
        .pointer_mut("/stages/4_dns_decision")
        .and_then(Value::as_object_mut)
    {
        if let Some(ref fip) = fake_ip {
            stage4.insert("fake_ip".to_string(), json!(fip));
            stage4.insert("fakeip_active".to_string(), json!(true));
            stage4.insert("mode".to_string(), json!("fakeip"));
        }
        if let Some(ref rip) = resolved_ip {
            stage4.insert("resolved_ip".to_string(), json!(rip));
        }
        if !dest_addrs.is_empty() {
            stage4.insert("destination_addresses".to_string(), json!(dest_addrs));
        }
        if let Some(ref up) = dns_upstream {
            stage4.insert("dns_upstream".to_string(), json!(up));
            stage4.insert("resolver".to_string(), json!(up));
        }
        if let Some(ref res) = dns_resolution {
            stage4.insert("dns_resolution".to_string(), json!(res));
            if res == "remote_proxy" {
                stage4.insert(
                    "details".to_string(),
                    json!(if en {
                        "Domain is handed to the remote proxy (actual IP is resolved on the proxy side)"
                    } else {
                        "Домен передаётся удалённому прокси (реальный IP определяется на стороне прокси)"
                    }),
                );
            }
        }
    }
}

pub(super) fn strip_engine_outbound_prefix(outbound: &str) -> String {
    for prefix in ["desync-sec-", "tailscale-sec-", "sel-", "desync-", "bal-"] {
        if let Some(rest) = outbound.strip_prefix(prefix)
            && !rest.is_empty()
        {
            return rest.to_string();
        }
    }
    outbound.to_string()
}

pub(super) fn find_section_by_engine_outbound<'a>(
    store: &'a RouterStoreData,
    outbound: &str,
) -> Option<&'a crate::store::RoutingSection> {
    let find_sec_by_id = |id: &str| {
        store
            .sections
            .iter()
            .find(|s| s.enabled && s.id == id)
            .or_else(|| store.sections.iter().find(|s| s.id == id))
    };

    for prefix in ["desync-sec-", "sel-", "tailscale-sec-"] {
        if let Some(sec_id) = outbound.strip_prefix(prefix)
            && let Some(sec) = find_sec_by_id(sec_id)
        {
            return Some(sec);
        }
    }

    if let Some(rest) = outbound.strip_prefix("bal-") {
        let best_enabled = store
            .sections
            .iter()
            .filter(|s| s.enabled && rest.starts_with(&format!("{}-", s.id)))
            .max_by_key(|s| s.id.len());
        if let Some(sec) = best_enabled {
            return Some(sec);
        }
        let best_any = store
            .sections
            .iter()
            .filter(|s| rest.starts_with(&format!("{}-", s.id)))
            .max_by_key(|s| s.id.len());
        if let Some(sec) = best_any {
            return Some(sec);
        }
    }

    if let Some(rest) = outbound.strip_prefix("desync-") {
        if let Some(sec) = find_sec_by_id(rest) {
            return Some(sec);
        }
        if let Some(sec) = store
            .sections
            .iter()
            .find(|s| s.enabled && s.outbound_source_refs.iter().any(|r| r == rest))
            .or_else(|| {
                store
                    .sections
                    .iter()
                    .find(|s| s.outbound_source_refs.iter().any(|r| r == rest))
            })
        {
            return Some(sec);
        }
    }

    let tag_map = crate::config_gen::resolve_section_outbound_tags(store);
    if let Some((sec_id, _)) = tag_map.iter().find(|(_, tag)| tag.as_str() == outbound)
        && let Some(sec) = find_sec_by_id(sec_id)
    {
        return Some(sec);
    }

    if outbound == "adaptive-desync-default"
        && let Some(sec) = store
            .sections
            .iter()
            .find(|s| s.enabled && s.connection_type.eq_ignore_ascii_case("desync"))
    {
        return Some(sec);
    }

    store
        .sections
        .iter()
        .find(|s| {
            s.enabled
                && (s.outbound_source_refs.iter().any(|r| r == outbound)
                    || resolve_section_explain_outbound(s, store) == outbound)
        })
        .or_else(|| {
            store.sections.iter().find(|s| {
                s.outbound_source_refs.iter().any(|r| r == outbound)
                    || resolve_section_explain_outbound(s, store) == outbound
            })
        })
}

pub(super) fn update_route_trace_stage3(
    out: &mut Value,
    matched_section: &str,
    action_str: &str,
    rule_type: Option<&str>,
    rule_val: Option<&str>,
    details: &str,
) {
    let Some(stages) = out.get_mut("stages").and_then(Value::as_object_mut) else {
        return;
    };
    for stage_key in ["3_section_matching", "3_routing_decision"] {
        if let Some(stage3) = stages.get_mut(stage_key).and_then(Value::as_object_mut) {
            stage3.insert("matched_section".to_string(), json!(matched_section));
            stage3.insert("section_label".to_string(), json!(matched_section));
            stage3.insert("action".to_string(), json!(action_str));
            if let Some(rt) = rule_type {
                stage3.insert("rule_type".to_string(), json!(rt));
            }
            if let Some(rv) = rule_val {
                stage3.insert("rule_value".to_string(), json!(rv));
            }
            stage3.insert("details".to_string(), json!(details));
        }
    }
}

pub(super) fn update_route_trace_explanation(
    out: &mut Value,
    matched_section: &str,
    reason_ru: &str,
    reason_en: &str,
    selected_outbound: &str,
) {
    let client_ip = out
        .get("client")
        .or_else(|| out.get("client_ip"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let target = out.get("target").and_then(Value::as_str).unwrap_or("");
    let port = out.get("port").and_then(Value::as_u64).unwrap_or(0);
    let proto = out
        .get("protocol")
        .or_else(|| out.get("proto"))
        .and_then(Value::as_str)
        .unwrap_or("tcp")
        .to_uppercase();
    out["explanation"] = json!({
        "ru": format!(
            "Трафик от {client_ip} к {target}:{port} ({proto}) попал в секцию '{matched_section}' ({reason_ru}) и направлен через '{selected_outbound}'."
        ),
        "en": format!(
            "Traffic from {client_ip} to {target}:{port} ({proto}) matched section '{matched_section}' ({reason_en}) and routed via '{selected_outbound}'."
        )
    });
}

/// Reconciles the static route trace JSON with the live `tachyon-core` `/tachyon/route-check` response.
pub fn reconcile_route_trace_with_engine_check(
    out: &mut Value,
    store: &RouterStoreData,
    engine_res: &Value,
    en: bool,
) {
    let Some(engine_outbound) = engine_res
        .get("outbound")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return;
    };

    let matched_rule_text = extract_engine_evidence_text(engine_res.get("matched_rule"));
    let rule_evidence_text = extract_engine_evidence_text(engine_res.get("rule_evidence"));
    let mut evidence_en = Vec::new();
    let mut evidence_ru = Vec::new();
    if let Some(ref mr) = matched_rule_text {
        evidence_en.push(format!("rule: {mr}"));
        evidence_ru.push(format!("правило: {mr}"));
    }
    if let Some(ref ev) = rule_evidence_text {
        evidence_en.push(format!("evidence: {ev}"));
        evidence_ru.push(format!("подтверждение: {ev}"));
    }
    let evidence_suffix_en = if evidence_en.is_empty() {
        String::new()
    } else {
        format!(" [{}]", evidence_en.join("; "))
    };
    let evidence_suffix_ru = if evidence_ru.is_empty() {
        String::new()
    } else {
        format!(" [{}]", evidence_ru.join("; "))
    };

    let out_lc = engine_outbound.to_ascii_lowercase();
    let is_engine_direct = matches!(
        out_lc.as_str(),
        "direct" | "direct-out" | "lo-direct-out" | "lan-direct-out"
    );
    let is_engine_block = matches!(out_lc.as_str(), "block" | "block-out" | "reject");
    let matched_sec = if is_engine_direct || is_engine_block {
        None
    } else {
        find_section_by_engine_outbound(store, engine_outbound)
    };

    let prev_section_id = out
        .get("matched_section_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let prev_section = out
        .get("matched_section")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let prev_outbound = out
        .get("selected_outbound")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let prev_runtime_tag = out
        .get("runtime_outbound_tag")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let prev_verdict = out
        .get("verdict")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let prev_action = out
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let prev_reason = out
        .get("matched_reason")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let changed = if is_engine_direct {
        !(prev_outbound.eq_ignore_ascii_case("direct")
            && prev_verdict != "unknown"
            && prev_section_id != "unknown")
    } else if is_engine_block {
        !(prev_outbound.eq_ignore_ascii_case("block") && prev_verdict == "block")
    } else {
        let same_out = prev_outbound.eq_ignore_ascii_case(engine_outbound)
            || (!prev_runtime_tag.is_empty()
                && prev_runtime_tag.eq_ignore_ascii_case(engine_outbound));
        let same_sec = matched_sec.is_none_or(|s| s.id == prev_section_id);
        !(prev_verdict != "unknown"
            && !prev_outbound.eq_ignore_ascii_case("direct")
            && !prev_outbound.eq_ignore_ascii_case("block")
            && same_out
            && same_sec)
    };

    out["engine_reconciled"] = json!(changed);
    merge_engine_dns_fields(out, engine_res, en);

    if !changed {
        if !evidence_suffix_en.is_empty() {
            let active_suffix = if en {
                &evidence_suffix_en
            } else {
                &evidence_suffix_ru
            };
            let updated_reason = if prev_reason.contains(active_suffix.trim()) {
                prev_reason.clone()
            } else {
                format!("{prev_reason}{active_suffix}")
            };
            let reason_ru = format!("{prev_reason}{evidence_suffix_ru}");
            let reason_en = format!("{prev_reason}{evidence_suffix_en}");
            out["matched_reason"] = json!(updated_reason);
            out["reason"] = json!(updated_reason);
            update_route_trace_stage3(
                out,
                &prev_section,
                &prev_action,
                None,
                matched_rule_text.as_deref(),
                &updated_reason,
            );
            update_route_trace_explanation(
                out,
                &prev_section,
                &reason_ru,
                &reason_en,
                &prev_outbound,
            );
        }
        return;
    }

    let (
        new_section_id,
        new_section_label,
        new_selected_outbound,
        new_resolved_outbound,
        new_verdict,
        new_action,
        new_group_type,
        srv_proto,
        srv_addr,
        srv_port,
    ) = if is_engine_direct {
        let label = if en {
            "Direct Route (Direct)"
        } else {
            "Прямой маршрут (Direct)"
        };
        (
            "final".to_string(),
            label.to_string(),
            "direct".to_string(),
            "direct".to_string(),
            "direct".to_string(),
            "direct".to_string(),
            "direct".to_string(),
            "direct".to_string(),
            String::new(),
            0u16,
        )
    } else if is_engine_block {
        let label = if en {
            "Blocked (Block)"
        } else {
            "Блокировка (Block)"
        };
        (
            "block".to_string(),
            label.to_string(),
            "block".to_string(),
            "block".to_string(),
            "block".to_string(),
            "block".to_string(),
            "block".to_string(),
            "block".to_string(),
            String::new(),
            0u16,
        )
    } else {
        let sec_id = matched_sec
            .map(|s| s.id.clone())
            .unwrap_or_else(|| strip_engine_outbound_prefix(engine_outbound));
        let sec_label = matched_sec
            .map(|s| s.label.trim().to_string())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| sec_id.clone());
        let is_desync = out_lc.starts_with("desync-")
            || out_lc == "adaptive-desync-default"
            || matched_sec.is_some_and(|s| s.connection_type.eq_ignore_ascii_case("desync"));
        let resolved_out = extract_engine_evidence_text(
            engine_res
                .get("resolved_outbound")
                .or_else(|| engine_res.get("selected_node")),
        )
        .unwrap_or_else(|| engine_outbound.to_string());
        let sec_src = matched_sec
            .and_then(|s| s.outbound_source_refs.first())
            .and_then(|ref_id| store.outbound_sources.iter().find(|o| &o.id == ref_id))
            .or_else(|| store.outbound_sources.first());
        let target_str = out.get("target").and_then(Value::as_str).unwrap_or("");
        let port_num = out.get("port").and_then(Value::as_u64).unwrap_or(443) as u16;
        let addr = if is_desync {
            target_str.to_string()
        } else {
            sec_src
                .map(|s| s.server.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "127.0.0.1".to_string())
        };
        let port = if is_desync {
            port_num
        } else {
            sec_src.map(|s| s.server_port).unwrap_or(443)
        };
        let proto = if is_desync {
            "desync".to_string()
        } else {
            sec_src
                .map(|s| s.source_type.clone())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    matched_sec
                        .map(|s| s.connection_type.clone())
                        .filter(|s| !s.is_empty())
                })
                .unwrap_or_else(|| "proxy".to_string())
        };
        (
            sec_id,
            sec_label,
            engine_outbound.to_string(),
            resolved_out,
            if is_desync {
                "desync".to_string()
            } else {
                "proxied".to_string()
            },
            "proxy".to_string(),
            "selector".to_string(),
            proto,
            addr,
            port,
        )
    };

    let reason_en = format!(
        "Confirmed by tachyon-core route check: '{new_section_label}' ({new_selected_outbound}){evidence_suffix_en}"
    );
    let reason_ru = format!(
        "Подтверждено проверкой ядра tachyon-core: '{new_section_label}' ({new_selected_outbound}){evidence_suffix_ru}"
    );
    let reason_active = if en { &reason_en } else { &reason_ru };
    let rule_val = matched_rule_text.as_deref().unwrap_or("engine_route_check");

    out["verdict"] = json!(new_verdict);
    out["action"] = json!(new_action);
    out["section"] = json!(new_section_label);
    out["matched_section_id"] = json!(new_section_id);
    out["matched_section_label"] = json!(new_section_label);
    out["matched_section"] = json!(new_section_label);
    out["matched_condition_id"] = json!(rule_val);
    out["rule_matched"] = json!(rule_val);
    out["matched_rule"] = json!({
        "type": "engine_route_check",
        "value": rule_val,
        "section": new_section_label,
        "action": new_action
    });
    out["outbound"] = json!(new_selected_outbound);
    out["outbound_label"] = json!(new_selected_outbound);
    out["selected_outbound"] = json!(new_selected_outbound);
    out["resolved_outbound"] = json!(new_resolved_outbound);
    out["runtime_outbound_tag"] = json!(engine_outbound);
    out["matched_reason"] = json!(reason_active);
    out["reason"] = json!(reason_active);

    update_route_trace_stage3(
        out,
        &new_section_label,
        &new_action,
        Some("engine_route_check"),
        Some(rule_val),
        reason_active,
    );

    let is_ip_target = out.pointer("/query/target_type").and_then(Value::as_str) == Some("ip");
    if let Some(stage4) = out
        .pointer_mut("/stages/4_dns_decision")
        .and_then(Value::as_object_mut)
        && store.settings.fakeip_enabled
        && !is_ip_target
    {
        let fakeip_active = !is_engine_direct && !is_engine_block;
        stage4.insert("fakeip_active".to_string(), json!(fakeip_active));
        stage4.insert(
            "mode".to_string(),
            json!(if fakeip_active { "fakeip" } else { "realip" }),
        );
    }

    if let Some(stage5) = out
        .pointer_mut("/stages/5_nftables_interception")
        .and_then(Value::as_object_mut)
    {
        let curr_action = stage5
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !matches!(
            curr_action.as_str(),
            "socks" | "nft_inactive" | "iptables_inactive" | "return"
        ) {
            let (intercepted, nft_action) = if is_engine_direct {
                (false, "accept")
            } else if is_engine_block {
                (true, "reject")
            } else if store.settings.proxy_mode == "tun" {
                (true, "tun")
            } else {
                (true, "tproxy")
            };
            stage5.insert("intercepted".to_string(), json!(intercepted));
            stage5.insert("action".to_string(), json!(nft_action));
        }
    }

    if let Some(stage7) = out
        .pointer_mut("/stages/7_engine_outbound")
        .and_then(Value::as_object_mut)
    {
        let stage7_details = if is_engine_direct {
            if en {
                "Traffic routed directly via direct".to_string()
            } else {
                "Трафик направлен напрямую через direct".to_string()
            }
        } else if is_engine_block {
            if en {
                "Traffic blocked by core routing rule (block)".to_string()
            } else {
                "Трафик заблокирован правилом ядра (block)".to_string()
            }
        } else if en {
            format!(
                "Traffic routed via {new_selected_outbound} ({})",
                srv_proto.to_uppercase()
            )
        } else {
            format!(
                "Трафик отправлен через узел {new_selected_outbound} ({})",
                srv_proto.to_uppercase()
            )
        };
        stage7.insert("group_tag".to_string(), json!(new_section_label));
        stage7.insert("group_type".to_string(), json!(new_group_type));
        stage7.insert("outbound_tag".to_string(), json!(new_selected_outbound));
        stage7.insert("selected_node".to_string(), json!(new_resolved_outbound));
        stage7.insert("node_type".to_string(), json!(srv_proto));
        stage7.insert("server_address".to_string(), json!(srv_addr));
        stage7.insert("server_port".to_string(), json!(srv_port));
        stage7.insert("details".to_string(), json!(stage7_details));
    }

    update_route_trace_explanation(
        out,
        &new_section_label,
        &reason_ru,
        &reason_en,
        &new_selected_outbound,
    );

    if let Some(steps) = out.get_mut("steps").and_then(Value::as_array_mut) {
        for step in steps {
            match step.get("stage").and_then(Value::as_str) {
                Some("rule") => {
                    step["detail"] = json!(rule_val);
                }
                Some("outbound") => {
                    step["detail"] = json!(new_selected_outbound);
                }
                _ => {}
            }
        }
    }

    if let Some(trace_steps) = out.get_mut("trace_steps").and_then(Value::as_array_mut) {
        let note = if en {
            format!(
                "Core route check reconciled decision: {new_section_label} -> {new_selected_outbound}"
            )
        } else {
            format!(
                "Проверка ядра уточнила маршрут: {new_section_label} -> {new_selected_outbound}"
            )
        };
        trace_steps.push(json!(note));
    }
}

/// Explain packet route + live `tachyon-core` `/tachyon/route-check` dual probe (`routed` vs `direct`).
pub async fn explain_route_with_engine(
    core: &Arc<CoreManager>,
    store: &RouterStoreData,
    client_ip: &str,
    target: &str,
    port: u16,
    protocol: &str,
) -> Value {
    explain_route_with_engine_ctx(core, store, client_ip, target, port, protocol, None, None).await
}

/// Explain packet route + live `tachyon-core` `/tachyon/route-check` with optional `inbound` / `auth_user`.
#[allow(clippy::too_many_arguments)]
pub async fn explain_route_with_engine_ctx(
    core: &Arc<CoreManager>,
    store: &RouterStoreData,
    client_ip: &str,
    target: &str,
    port: u16,
    protocol: &str,
    inbound: Option<&str>,
    auth_user: Option<&str>,
) -> Value {
    let (norm_target, eff_port) = normalize_route_target(target, port);
    let clean_target = if norm_target.is_empty() {
        target.trim()
    } else {
        norm_target.as_str()
    };
    let nft_active = crate::net_stack::check_nft_table_active().await;
    let mut out = build_route_trace_json_async(
        store,
        client_ip,
        clean_target,
        clean_target,
        eff_port,
        protocol,
        nft_active,
    )
    .await;
    out["evidence_kind"] = json!("simulation");
    let mut req = json!({
        "target": clean_target,
        "port": eff_port,
        "network": protocol,
        "source_ip": client_ip,
        "probe": true,
        "timeout": 3500
    });
    if let Some(inb) = inbound.map(str::trim).filter(|s| !s.is_empty()) {
        req["inbound"] = json!(inb);
        out["requested_inbound"] = json!(inb);
    }
    if let Some(user) = auth_user.map(str::trim).filter(|s| !s.is_empty()) {
        req["auth_user"] = json!(user);
        out["requested_auth_user"] = json!(user);
    }
    let req_body = req.to_string();
    if let Ok(mut engine_res) = core
        .clash_request("POST", "/tachyon/route-check", Some(&req_body))
        .await
        && (engine_res.get("outbound").is_some()
            || engine_res.get("action").is_some()
            || engine_res.get("ok").is_some())
    {
        if let Some(obj) = engine_res.as_object_mut() {
            obj.insert("evidence_kind".to_string(), json!("runtime_engine_check"));
        }
        let en = is_en_lang(&store.settings.lang);
        reconcile_route_trace_with_engine_check(&mut out, store, &engine_res, en);
        out["engine_route_check"] = engine_res;
    }
    out
}

pub(super) struct TraceRulesEvalResult {
    pub(super) exact: bool,
    pub(super) presence: bool,
    pub(super) hits: Vec<String>,
    pub(super) unmatched_leaves: Vec<String>,
}

/// Parse a single port (`"50000"`, `":50000"`) or inclusive port range
/// (`"50000-50100"`, `"50000:50100"`, `":19294-19344"`) into `(lo, hi)`.
pub(crate) fn parse_port_range_token(raw: &str) -> Option<(u16, u16)> {
    let clean = raw.trim().trim_start_matches(':').trim();
    if clean.is_empty() {
        return None;
    }
    if let Some((a, b)) = clean.split_once(['-', ':']) {
        let p1 = a.trim().parse::<u16>().ok()?;
        let p2 = b.trim().parse::<u16>().ok()?;
        if p1 == 0 || p2 == 0 {
            return None;
        }
        Some(if p1 <= p2 { (p1, p2) } else { (p2, p1) })
    } else {
        let p = clean.parse::<u16>().ok()?;
        (p > 0).then_some((p, p))
    }
}

pub(crate) fn port_list_matches_range(specs: &[String], q_lo: u16, q_hi: u16) -> bool {
    let (lo_q, hi_q) = if q_lo <= q_hi {
        (q_lo, q_hi)
    } else {
        (q_hi, q_lo)
    };
    specs.iter().any(|entry| {
        entry
            .split([',', ';', ' ', '\t', '\n'])
            .any(|tok| parse_port_range_token(tok).is_some_and(|(lo, hi)| lo <= hi_q && lo_q <= hi))
    })
}

pub(crate) fn port_list_matches_port(specs: &[String], port: u16) -> bool {
    port > 0 && port_list_matches_range(specs, port, port)
}

pub(super) struct TraceRulesQuery<'a> {
    pub(super) search_raw: &'a str,
    pub(super) search_lower: &'a str,
    pub(super) is_ip: bool,
    pub(super) source_ip: &'a str,
    pub(super) source_mac: Option<String>,
    pub(super) port_range: Option<(u16, u16)>,
    pub(super) mac_table: &'a MacIpTable,
    pub(super) comm_dirs: &'a [PathBuf],
}

pub(super) fn eval_atomic_condition_trace(
    cond: &crate::store::TrafficCondition,
    q: &TraceRulesQuery<'_>,
) -> TraceRulesEvalResult {
    let mut hits = Vec::new();
    let mut unmatched_leaves = Vec::new();

    if cond
        .exclude_domains
        .iter()
        .any(|d| !q.search_lower.is_empty() && domain_matches_excluded_token(q.search_lower, d))
    {
        return TraceRulesEvalResult {
            exact: false,
            presence: false,
            hits,
            unmatched_leaves: vec![format!("excluded:{}", q.search_lower)],
        };
    }

    let eff = cond.effective_source_macs();
    let has_client_filter = !cond.client_ips.is_empty() || !eff.is_empty();
    let client_ok = if has_client_filter {
        let matched = (!q.source_ip.is_empty() || q.source_mac.is_some())
            && cond.client_ips.iter().chain(eff.iter()).any(|e| {
                client_matches_entry(e, q.source_ip, q.source_mac.as_deref(), q.mac_table)
            });
        if matched {
            hits.push(format!(
                "source({})",
                q.source_mac.as_deref().unwrap_or(q.source_ip)
            ));
        } else {
            unmatched_leaves.push("source_ip/mac".to_string());
        }
        matched
    } else {
        true
    };

    let port_ok = if !cond.ports.is_empty() {
        let matched = q
            .port_range
            .is_some_and(|(lo, hi)| port_list_matches_range(&cond.ports, lo, hi));
        if matched {
            let label = match q.port_range {
                Some((lo, hi)) if lo == hi => format!("port({lo})"),
                Some((lo, hi)) => format!("port({lo}-{hi})"),
                None => "port(0)".to_string(),
            };
            hits.push(label);
        } else {
            unmatched_leaves.push(format!("port({})", cond.ports.join(",")));
        }
        matched
    } else {
        true
    };

    let has_target_filter = !cond.domains.is_empty()
        || !cond.user_domains.is_empty()
        || !cond.user_subnets.is_empty()
        || !cond.community_lists.is_empty()
        || !cond.rule_set.is_empty()
        || !cond.rule_set_with_subnets.is_empty()
        || !cond.domain_ip_lists.is_empty()
        || !cond.geosite_codes.is_empty();

    let target_ok = if has_target_filter {
        let mut matched = false;
        if !q.search_lower.is_empty() {
            if !q.is_ip
                && cond
                    .domains
                    .iter()
                    .chain(cond.user_domains.iter())
                    .any(|d| {
                        let dl = d.trim().to_ascii_lowercase();
                        !dl.is_empty()
                            && (q.search_lower == dl || q.search_lower.ends_with(&format!(".{dl}")))
                    })
            {
                hits.push(format!("domain({})", q.search_lower));
                matched = true;
            }
            if !matched
                && q.is_ip
                && cond.user_subnets.iter().any(|s| {
                    let clean = s.trim();
                    !clean.is_empty()
                        && (clean.eq_ignore_ascii_case(q.search_raw)
                            || crate::store::ip_in_cidr(q.search_raw, clean))
                })
            {
                hits.push(format!("subnet({})", q.search_raw));
                matched = true;
            }
            if !matched
                && let Some(ConditionMatch::Matched(reason)) =
                    match_condition_community_lists_in_dirs_lang(
                        cond,
                        q.search_lower,
                        q.comm_dirs,
                        true,
                    )
            {
                hits.push(reason);
                matched = true;
            }
            if !matched && !q.is_ip {
                for gs in &cond.geosite_codes {
                    let gl = gs.trim().to_ascii_lowercase();
                    if !gl.is_empty() && match_list_tag_against_domain(&gl, q.search_lower) {
                        hits.push(format!("geosite-{gs}"));
                        matched = true;
                        break;
                    }
                }
            }
        }
        if !matched {
            unmatched_leaves.push("target".to_string());
        }
        matched
    } else {
        true
    };

    let exact = (has_client_filter || !cond.ports.is_empty() || has_target_filter)
        && client_ok
        && port_ok
        && target_ok;
    let presence = !hits.is_empty();
    TraceRulesEvalResult {
        exact,
        presence,
        hits,
        unmatched_leaves,
    }
}

pub(super) fn eval_condition_trace_node(
    cond: &crate::store::TrafficCondition,
    all_conditions: &[crate::store::TrafficCondition],
    q: &TraceRulesQuery<'_>,
    depth: u8,
) -> TraceRulesEvalResult {
    if depth >= 16 {
        return TraceRulesEvalResult {
            exact: false,
            presence: false,
            hits: Vec::new(),
            unmatched_leaves: vec!["max_depth".to_string()],
        };
    }
    match cond.condition_type.as_str() {
        "all" if !cond.children.is_empty() => {
            let mut all_exact = true;
            let mut any_presence = false;
            let mut hits = Vec::new();
            let mut unmatched_leaves = Vec::new();
            for cid in &cond.children {
                let Some(child) = all_conditions.iter().find(|c| c.id == *cid && c.enabled) else {
                    all_exact = false;
                    unmatched_leaves.push(cid.clone());
                    continue;
                };
                let res = eval_condition_trace_node(child, all_conditions, q, depth + 1);
                if !res.exact {
                    all_exact = false;
                    if res.unmatched_leaves.is_empty() {
                        unmatched_leaves.push(child.name.clone());
                    } else {
                        unmatched_leaves.extend(res.unmatched_leaves);
                    }
                }
                if res.presence {
                    any_presence = true;
                    hits.extend(res.hits);
                }
            }
            TraceRulesEvalResult {
                exact: all_exact,
                presence: any_presence,
                hits,
                unmatched_leaves,
            }
        }
        "any" if !cond.children.is_empty() => {
            let mut any_exact = false;
            let mut any_presence = false;
            let mut hits = Vec::new();
            let mut unmatched_leaves = Vec::new();
            for cid in &cond.children {
                if let Some(child) = all_conditions.iter().find(|c| c.id == *cid && c.enabled) {
                    let res = eval_condition_trace_node(child, all_conditions, q, depth + 1);
                    if res.exact {
                        any_exact = true;
                    }
                    if res.presence {
                        any_presence = true;
                        hits.extend(res.hits);
                    } else {
                        unmatched_leaves.extend(res.unmatched_leaves);
                    }
                }
            }
            TraceRulesEvalResult {
                exact: any_exact,
                presence: any_presence,
                hits,
                unmatched_leaves: if any_exact {
                    Vec::new()
                } else {
                    unmatched_leaves
                },
            }
        }
        "not" if !cond.children.is_empty() => {
            let cid = &cond.children[0];
            let child_res = all_conditions
                .iter()
                .find(|c| c.id == *cid && c.enabled)
                .map(|c| eval_condition_trace_node(c, all_conditions, q, depth + 1));
            let exact = child_res.as_ref().is_some_and(|r| !r.exact);
            let mut hits = Vec::new();
            if exact {
                hits.push(format!("not({cid})"));
            }
            TraceRulesEvalResult {
                exact,
                presence: exact,
                hits,
                unmatched_leaves: if exact { Vec::new() } else { vec![cid.clone()] },
            }
        }
        _ => eval_atomic_condition_trace(cond, q),
    }
}

/// 2-mode rule tracer (`exact` vs `presence`) backing the Conditions & Sections rule analyzer UI.
pub fn trace_rules_two_mode(store: &RouterStoreData, payload: &Value) -> Value {
    let mode = match payload.get("mode").and_then(Value::as_str).map(str::trim) {
        Some("presence") => "presence",
        _ => "exact",
    };
    let raw_search = payload
        .get("search")
        .or_else(|| payload.get("domain"))
        .or_else(|| payload.get("target"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let raw_port = payload
        .get("port")
        .and_then(|v| {
            v.as_str()
                .map(str::to_string)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_default();
    let explicit_port_range = parse_port_range_token(&raw_port);
    let search_as_port_range = if explicit_port_range.is_none()
        && !raw_search.contains('.')
        && raw_search.parse::<std::net::IpAddr>().is_err()
        && parse_normalized_mac(raw_search).is_none()
    {
        parse_port_range_token(raw_search)
    } else {
        None
    };
    let explicit_port = explicit_port_range
        .filter(|(lo, hi)| lo == hi)
        .map(|(lo, _)| lo);
    let (norm_search, norm_port) = if search_as_port_range.is_some() {
        (String::new(), 0)
    } else {
        normalize_route_target(raw_search, explicit_port.unwrap_or(0))
    };
    let search_clean = if search_as_port_range.is_some() {
        String::new()
    } else if norm_search.is_empty() {
        raw_search.to_string()
    } else {
        norm_search
    };
    let search_lower = crate::config_gen::normalize_domain_ascii(&search_clean);
    let is_ip = search_clean.parse::<std::net::IpAddr>().is_ok();
    let source_ip = payload
        .get("source_ip")
        .or_else(|| payload.get("client_ip"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let source_mac_raw = payload
        .get("source_mac")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let mac_table = load_system_mac_ip_table();
    let resolved_mac =
        parse_normalized_mac(source_mac_raw).or_else(|| mac_table.resolve_client_mac(source_ip));
    let comm_dirs = default_community_subnet_dirs();
    let port_range = explicit_port_range
        .or(search_as_port_range)
        .or_else(|| (norm_port > 0).then_some((norm_port, norm_port)));
    let port_num = port_range.filter(|(lo, hi)| lo == hi).map(|(lo, _)| lo);

    let q = TraceRulesQuery {
        search_raw: &search_clean,
        search_lower: &search_lower,
        is_ip,
        source_ip,
        source_mac: resolved_mac.clone(),
        port_range,
        mac_table: &mac_table,
        comm_dirs: &comm_dirs,
    };

    let mut exact_conditions = Vec::new();
    let mut presence_conditions = Vec::new();
    let mut cond_evals: std::collections::HashMap<String, TraceRulesEvalResult> =
        std::collections::HashMap::new();

    for cond in store.conditions.iter().filter(|c| c.enabled) {
        let ev = eval_condition_trace_node(cond, &store.conditions, &q, 0);
        let entry = json!({
            "id": cond.id,
            "name": cond.name,
            "condition_type": cond.condition_type,
            "exact_match": ev.exact,
            "presence_match": ev.presence,
            "hits": ev.hits,
            "unmatched_leaves": ev.unmatched_leaves,
        });
        if ev.exact {
            exact_conditions.push(entry.clone());
        }
        if ev.presence {
            presence_conditions.push(entry);
        }
        cond_evals.insert(cond.id.clone(), ev);
    }

    let mut exact_sections = Vec::new();
    let mut presence_sections = Vec::new();
    let mut dns_sections: Vec<Value> = Vec::new();
    let mut winning_section: Value = Value::Null;

    for sec in store.sections.iter().filter(|s| s.enabled) {
        if sec.action == "dns" || sec.connection_type == "dns" {
            // DNS-only sections route DNS queries, not TCP/UDP traffic.
            // Evaluate them separately so the tracer can show which DNS
            // server would be used — without confusing them with routing hits.
            let mut sec_hits = Vec::new();
            let mut sec_match = false;
            for cref in &sec.condition_refs {
                if let Some(ev) = cond_evals.get(cref.as_str())
                    && (ev.exact || ev.presence)
                {
                    sec_match = true;
                    sec_hits.extend(ev.hits.clone());
                }
            }
            let inline_cond = crate::store::TrafficCondition {
                id: sec.id.clone(),
                enabled: true,
                name: sec.label.clone(),
                condition_type: "atomic".to_string(),
                community_lists: sec.community_lists.clone(),
                community_subnets: sec.community_subnets,
                rule_set: sec.rule_set_urls.clone(),
                rule_set_with_subnets: sec.rule_set_with_subnets.clone(),
                domain_ip_lists: sec.domain_ip_lists.clone(),
                domains: sec.domains.clone(),
                user_domains: sec.user_domains.clone(),
                exclude_domains: sec.exclude_domains.clone(),
                user_subnets: sec.user_subnets.clone(),
                exclude_subnets: sec.exclude_subnets.clone(),
                geoip_codes: sec.geoip_codes.clone(),
                geosite_codes: sec.geosite_codes.clone(),
                client_ips: sec.source_ip_cidr.clone(),
                ports: sec.ports.clone(),
                ..Default::default()
            };
            let inline_eval = eval_atomic_condition_trace(&inline_cond, &q);
            if inline_eval.exact || inline_eval.presence {
                sec_match = true;
                sec_hits.extend(inline_eval.hits);
            }
            if sec.match_all {
                sec_match = true;
                sec_hits.push("match_all".to_string());
            }
            if sec_match {
                let dns_server_label = resolve_section_explain_outbound(sec, store);
                dns_sections.push(json!({
                    "id": sec.id,
                    "name": sec.label,
                    "action": "dns",
                    "dns_server": dns_server_label,
                    "hits": sec_hits,
                    "note": "DNS-only section: affects DNS resolution, not traffic routing"
                }));
            }
            continue;
        }
        let sec_excluded_client = (!source_ip.is_empty() || resolved_mac.is_some())
            && sec
                .excluded_ips
                .iter()
                .any(|e| client_matches_entry(e, source_ip, resolved_mac.as_deref(), &mac_table));
        let sec_excluded_port =
            port_range.is_some_and(|(lo, hi)| port_list_matches_range(&sec.exclude_ports, lo, hi));
        let sec_excluded_domain = !search_lower.is_empty()
            && sec
                .exclude_domains
                .iter()
                .any(|d| domain_matches_excluded_token(&search_lower, d));
        let sec_excluded_subnet = !search_clean.is_empty()
            && sec.exclude_subnets.iter().any(|s| {
                let c = s.trim();
                !c.is_empty()
                    && (c.eq_ignore_ascii_case(&search_clean)
                        || crate::store::ip_in_cidr(&search_clean, c))
            });
        if sec_excluded_client || sec_excluded_port || sec_excluded_domain || sec_excluded_subnet {
            continue;
        }

        let mut sec_hits = Vec::new();
        let mut sec_exact = false;
        let mut sec_presence = false;

        if (!source_ip.is_empty() || resolved_mac.is_some())
            && sec
                .fully_routed_ips
                .iter()
                .any(|e| client_matches_entry(e, source_ip, resolved_mac.as_deref(), &mac_table))
        {
            sec_exact = true;
            sec_presence = true;
            sec_hits.push("fully_routed_ips".to_string());
        }

        let sec_expr_trimmed = sec.condition_expression.trim();
        let sec_op_lower = sec.condition_operator.trim().to_ascii_lowercase();
        let active_evals: Vec<(&str, &TraceRulesEvalResult)> = sec
            .condition_refs
            .iter()
            .filter_map(|cref| cond_evals.get(cref.as_str()).map(|ev| (cref.as_str(), ev)))
            .collect();
        for &(_, ev) in &active_evals {
            if ev.presence {
                sec_presence = true;
                sec_hits.extend(ev.hits.clone());
            }
        }
        if !sec_expr_trimmed.is_empty() {
            fn eval_trace_bool_expr(
                expr: &crate::store::ConditionBoolExpr,
                evals: &std::collections::HashMap<String, TraceRulesEvalResult>,
            ) -> Option<bool> {
                match expr {
                    crate::store::ConditionBoolExpr::Cond(cid) => {
                        evals.get(cid.trim()).map(|ev| ev.exact)
                    }
                    crate::store::ConditionBoolExpr::Not(inner) => {
                        eval_trace_bool_expr(inner, evals).map(|v| !v)
                    }
                    crate::store::ConditionBoolExpr::And(items) => {
                        let mut all = true;
                        for it in items {
                            if !eval_trace_bool_expr(it, evals)? {
                                all = false;
                            }
                        }
                        Some(all)
                    }
                    crate::store::ConditionBoolExpr::Or(items) => {
                        let mut any_valid = false;
                        let mut any_true = false;
                        for it in items {
                            if let Some(v) = eval_trace_bool_expr(it, evals) {
                                any_valid = true;
                                if v {
                                    any_true = true;
                                }
                            }
                        }
                        any_valid.then_some(any_true)
                    }
                }
            }
            if let Some(parsed_expr) = crate::store::parse_condition_bool_expr(sec_expr_trimmed)
                && eval_trace_bool_expr(&parsed_expr, &cond_evals) == Some(true)
            {
                sec_exact = true;
                sec_presence = true;
            }
        } else if sec_op_lower == "not" {
            if !active_evals.is_empty() && active_evals.iter().all(|(_, ev)| !ev.exact) {
                sec_exact = true;
                sec_presence = true;
            }
        } else if sec_op_lower == "and" && active_evals.len() >= 2 {
            if active_evals.iter().all(|(_, ev)| ev.exact) {
                sec_exact = true;
            }
        } else if active_evals.iter().any(|(_, ev)| ev.exact) {
            sec_exact = true;
        }

        let inline_cond = crate::store::TrafficCondition {
            id: sec.id.clone(),
            enabled: true,
            name: sec.label.clone(),
            condition_type: "atomic".to_string(),
            community_lists: sec.community_lists.clone(),
            community_subnets: sec.community_subnets,
            rule_set: sec.rule_set_urls.clone(),
            rule_set_with_subnets: sec.rule_set_with_subnets.clone(),
            domain_ip_lists: sec.domain_ip_lists.clone(),
            domains: sec.domains.clone(),
            user_domains: sec.user_domains.clone(),
            exclude_domains: sec.exclude_domains.clone(),
            user_subnets: sec.user_subnets.clone(),
            exclude_subnets: sec.exclude_subnets.clone(),
            geoip_codes: sec.geoip_codes.clone(),
            geosite_codes: sec.geosite_codes.clone(),
            client_ips: sec.source_ip_cidr.clone(),
            source_macs: sec.source_macs.clone(),
            ports: sec.ports.clone(),
            ..Default::default()
        };
        let inline_eval = eval_atomic_condition_trace(&inline_cond, &q);
        if inline_eval.exact {
            sec_exact = true;
        }
        if inline_eval.presence {
            sec_presence = true;
            sec_hits.extend(inline_eval.hits);
        }

        if sec.match_all {
            sec_exact = true;
            sec_presence = true;
            sec_hits.push("match_all".to_string());
        }

        let action_label = resolve_section_explain_outbound(sec, store);
        let sec_entry = json!({
            "id": sec.id,
            "name": sec.label,
            "action": if sec.action.is_empty() { action_label.as_str() } else { sec.action.as_str() },
            "outbound": action_label,
            "exact_match": sec_exact,
            "presence_match": sec_presence,
            "hits": sec_hits,
        });

        if sec_exact {
            if winning_section.is_null() {
                winning_section = sec_entry.clone();
            }
            exact_sections.push(sec_entry.clone());
        }
        if sec_presence {
            presence_sections.push(sec_entry);
        }
    }

    json!({
        "ok": true,
        "mode": mode,
        "query": {
            "search": search_clean,
            "source_ip": source_ip,
            "source_mac": resolved_mac,
            "port": port_num,
        },
        "winning_section": winning_section,
        "exact_conditions": exact_conditions,
        "presence_conditions": presence_conditions,
        "exact_sections": exact_sections,
        "presence_sections": presence_sections,
        // DNS-only sections that match the query (affect DNS resolution, not routing)
        "dns_sections": dns_sections,
    })
}
