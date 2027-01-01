use super::*;

pub(super) fn sanitize_probe_host(raw: &str) -> Option<String> {
    let mut s = raw.trim();
    for prefix in [
        "https://", "http://", "domain:", "full:", "keyword:", "geosite:", "regexp:",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest;
        }
    }
    s = s.split('/').next().unwrap_or("");
    if let Some((host_part, _port)) = s.split_once(':') {
        s = host_part;
    }
    s = s.trim_start_matches("*.").trim_matches('.');
    let lower = s.to_ascii_lowercase();
    if lower.is_empty()
        || lower.len() > 253
        || lower.starts_with('-')
        || lower.ends_with('-')
        || !lower.contains('.')
    {
        return None;
    }
    if !lower
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        return None;
    }
    Some(lower)
}

pub(super) fn clean_section_label(sec: &crate::store::RoutingSection) -> String {
    let raw = if !sec.label.trim().is_empty() {
        sec.label.trim()
    } else {
        sec.id.trim()
    };
    let cleaned = raw
        .trim_start_matches(|c: char| !c.is_alphanumeric() && c != '[' && c != '(')
        .trim();
    if cleaned.is_empty() {
        sec.id.clone()
    } else {
        cleaned.to_string()
    }
}

pub(super) fn resolve_section_route_type(
    sec: &crate::store::RoutingSection,
    outbounds: &[crate::store::OutboundSource],
) -> Option<&'static str> {
    if !sec.enabled {
        return None;
    }
    let conn = sec.connection_type.trim().to_ascii_lowercase();
    let act = sec.action.trim().to_ascii_lowercase();
    if matches!(conn.as_str(), "block" | "reject") || matches!(act.as_str(), "block" | "reject") {
        return None;
    }
    if matches!(conn.as_str(), "direct" | "bypass") || matches!(act.as_str(), "direct" | "bypass") {
        return Some("direct");
    }
    if matches!(conn.as_str(), "hosts" | "dns") || matches!(act.as_str(), "hosts" | "dns") {
        return Some("hosts");
    }
    if matches!(conn.as_str(), "desync" | "zapret2" | "zapret" | "byedpi")
        || matches!(act.as_str(), "desync" | "zapret2" | "zapret" | "byedpi")
    {
        return Some("desync");
    }
    let has_desync_outbound = sec.outbound_source_refs.iter().any(|ref_id| {
        outbounds.iter().any(|o| {
            o.enabled
                && o.id == *ref_id
                && matches!(
                    o.source_type.as_str(),
                    "desync" | "zapret2" | "zapret" | "byedpi"
                )
        })
    });
    if has_desync_outbound {
        return Some("desync");
    }
    Some("connection")
}

pub(super) fn map_list_key_to_service(
    list_key: &str,
) -> Option<(&'static str, &'static [&'static str])> {
    let k = list_key
        .trim()
        .trim_start_matches("geosite:")
        .to_ascii_lowercase();
    match k.as_str() {
        "youtube" | "google-video" => Some(("YouTube", &["www.youtube.com", "i.ytimg.com"])),
        "discord" => Some(("Discord", &["discord.com", "gateway.discord.gg"])),
        "telegram" => Some(("Telegram", &["web.telegram.org"])),
        "openai" | "chatgpt" => Some(("ChatGPT / OpenAI", &["chatgpt.com", "api.openai.com"])),
        "anthropic" | "claude" => Some(("Claude / Anthropic", &["claude.ai"])),
        "gemini" | "google-gemini" | "bard" => Some(("Gemini / Google AI", &["gemini.google.com"])),
        "qwen" => Some(("Qwen", &["qwen.ai", "chat.qwen.ai"])),
        "kimi" => Some(("Kimi", &["kimi.com", "kimi.ai"])),
        "paas_db" => Some(("PaaS / Cloud DB", &["vercel.com", "supabase.com"])),
        "kick" => Some(("Kick", &["kick.com"])),
        "github" => Some(("GitHub", &["github.com", "api.github.com"])),
        "instagram" | "meta" | "facebook" => Some(("Instagram / Meta", &["www.instagram.com"])),
        "twitter" | "x" => Some(("X / Twitter", &["x.com"])),
        "twitch" => Some(("Twitch", &["www.twitch.tv"])),
        "spotify" => Some(("Spotify", &["open.spotify.com"])),
        "netflix" => Some(("Netflix", &["www.netflix.com"])),
        "tiktok" => Some(("TikTok", &["www.tiktok.com"])),
        "steam" => Some(("Steam", &["store.steampowered.com"])),
        "rutracker" => Some(("RuTracker", &["rutracker.org"])),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ServiceProbeRoutePlan {
    pub(super) route_type: String,
    pub(super) matched_section_label: Option<String>,
    pub(super) expects_router_fakeip: bool,
    pub(super) use_core_mixed_proxy: bool,
    pub(super) section_mixed_port: Option<u16>,
}

pub(super) fn condition_has_client_scope(
    cond_id: &str,
    conditions: &[crate::store::TrafficCondition],
    visited: &mut std::collections::HashSet<String>,
) -> bool {
    if !visited.insert(cond_id.to_string()) {
        return false;
    }
    let Some(cond) = conditions.iter().find(|c| c.enabled && c.id == cond_id) else {
        return false;
    };
    let direct_scope = !cond.client_ips.is_empty()
        || !cond.source_macs.is_empty()
        || !cond.source_policies.is_empty()
        || !cond.source_hostnames.is_empty()
        || !cond.source_inbounds.is_empty()
        || !cond.fully_routed_ips.is_empty();
    if direct_scope {
        return true;
    }
    cond.children
        .iter()
        .any(|child| condition_has_client_scope(child, conditions, visited))
}

pub(super) fn section_has_client_scope(
    sec: &crate::store::RoutingSection,
    conditions: &[crate::store::TrafficCondition],
) -> bool {
    if !sec.source_ip_cidr.is_empty()
        || !sec.source_macs.is_empty()
        || !sec.source_policies.is_empty()
        || !sec.source_hostnames.is_empty()
        || !sec.source_inbounds.is_empty()
        || !sec.fully_routed_ips.is_empty()
    {
        return true;
    }
    let mut visited = std::collections::HashSet::new();
    sec.condition_refs
        .iter()
        .any(|cid| condition_has_client_scope(cid, conditions, &mut visited))
}

pub(super) fn is_domain_fakeip_excluded(
    clean_domain: &str,
    settings: &crate::store::GlobalSettings,
) -> bool {
    let target = clean_domain
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if target.is_empty() {
        return false;
    }
    if crate::store::DEFAULT_FAKEIP_EXCLUDE_DOMAINS
        .iter()
        .any(|d| {
            let entry = d.trim().trim_end_matches('.').to_ascii_lowercase();
            target == entry || target.ends_with(&format!(".{entry}"))
        })
    {
        return true;
    }
    settings
        .fakeip_exclude
        .iter()
        .any(|rule| crate::diagnostics::domain_matches_excluded_token(&target, rule))
}

pub(super) fn resolve_service_probe_route(
    store: &crate::store::RouterStoreData,
    raw_domain: &str,
    explicit_route_type: Option<&str>,
    is_entware: bool,
    is_adguard_dnsmasq: bool,
) -> ServiceProbeRoutePlan {
    let explicit_clean = explicit_route_type
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("auto"));
    let Some(clean) = sanitize_probe_host(raw_domain) else {
        return ServiceProbeRoutePlan {
            route_type: explicit_clean.unwrap_or("direct").to_string(),
            matched_section_label: None,
            expects_router_fakeip: false,
            use_core_mixed_proxy: false,
            section_mixed_port: None,
        };
    };
    let explained = crate::diagnostics::explain_route_static(store, &clean);
    let matched_sec = store
        .sections
        .iter()
        .find(|s| s.enabled && s.id == explained.matched_section_id);
    let route_type = if let Some(sec) = matched_sec {
        resolve_section_route_type(sec, &store.outbound_sources)
            .unwrap_or("direct")
            .to_string()
    } else if explicit_clean == Some("direct") {
        "direct".to_string()
    } else if explained.matched_section_id == "unknown" {
        explicit_clean.map(str::to_string).unwrap_or_else(|| {
            infer_domain_route_type(
                &clean,
                &store.sections,
                &store.outbound_sources,
                &store.conditions,
            )
        })
    } else if matches!(
        explained.connection_type.as_str(),
        "direct" | "local" | "bypass" | "block"
    ) || explained.resolved_outbound == "direct"
    {
        "direct".to_string()
    } else if let Some(rt) = explicit_clean {
        rt.to_string()
    } else {
        infer_domain_route_type(
            &clean,
            &store.sections,
            &store.outbound_sources,
            &store.conditions,
        )
    };
    let rt_lower = route_type.trim().to_ascii_lowercase();
    let is_proxy_route = matches!(rt_lower.as_str(), "connection" | "proxy" | "outbound");
    let client_scoped = store
        .settings
        .keenetic_policy_mode
        .trim()
        .eq_ignore_ascii_case("selected")
        || matched_sec.is_some_and(|s| section_has_client_scope(s, &store.conditions));
    let router_dns_uses_tachyon = !store.settings.dont_touch_dhcp
        && !is_adguard_dnsmasq
        && (!is_entware
            || store
                .settings
                .entware_dns_mode
                .trim()
                .eq_ignore_ascii_case("override"));
    let section_disables_fakeip =
        matched_sec.is_some_and(|s| s.disable_fakeip || s.routed_dns_enabled);
    let domain_fakeip_excluded = is_domain_fakeip_excluded(&clean, &store.settings);
    let expects_router_fakeip = is_proxy_route
        && store.settings.fakeip_enabled
        && store.settings.proxy_mode != "socks"
        && router_dns_uses_tachyon
        && !section_disables_fakeip
        && !domain_fakeip_excluded
        && !client_scoped;
    let section_mixed_port = matched_sec
        .filter(|s| s.mixed_proxy_enabled && s.mixed_proxy_port > 0 && !s.mixed_proxy_auth_enabled)
        .map(|s| s.mixed_proxy_port);
    let use_core_mixed_proxy = is_proxy_route
        && store.settings.proxy_mode != "socks"
        && !expects_router_fakeip
        && (!client_scoped || section_mixed_port.is_some());
    let matched_section_label = matched_sec.map(clean_section_label);
    ServiceProbeRoutePlan {
        route_type,
        matched_section_label,
        expects_router_fakeip,
        use_core_mixed_proxy,
        section_mixed_port,
    }
}

pub(super) async fn resolve_service_probe_socks_proxy(
    state: &AppState,
    store: &crate::store::RouterStoreData,
    plan: &ServiceProbeRoutePlan,
) -> Option<String> {
    if store.settings.proxy_mode == "socks" && plan.route_type != "direct" {
        return Some("socks5h://127.0.0.1:1080".to_string());
    }
    if !plan.use_core_mixed_proxy {
        return None;
    }
    let port = plan.section_mixed_port.or_else(|| {
        let cfg_p = CoreManager::effective_core_config_path_for(state, &store.settings);
        let cfg_str = cfg_p.to_string_lossy();
        crate::core_mgr::read_inbound_port_from_config(&cfg_str, "service-mixed-in")
    })?;
    if tokio::time::timeout(
        Duration::from_millis(150),
        tokio::net::TcpStream::connect(("127.0.0.1", port)),
    )
    .await
    .is_ok_and(|res| res.is_ok())
    {
        Some(format!("socks5h://127.0.0.1:{port}"))
    } else {
        None
    }
}

pub(super) fn infer_domain_route_type(
    raw_domain: &str,
    sections: &[crate::store::RoutingSection],
    outbounds: &[crate::store::OutboundSource],
    conditions: &[crate::store::TrafficCondition],
) -> String {
    let Some(host) = sanitize_probe_host(raw_domain) else {
        return "connection".to_string();
    };
    let mut fallback_route: Option<&'static str> = None;
    for sec in sections {
        let Some(rt) = resolve_section_route_type(sec, outbounds) else {
            continue;
        };
        if sec.match_all && fallback_route.is_none() {
            fallback_route = Some(rt);
        }
        let matches_explicit = sec
            .domains
            .iter()
            .chain(sec.user_domains.iter())
            .filter_map(|d| sanitize_probe_host(d))
            .any(|d| host == d || host.ends_with(&format!(".{d}")));
        if matches_explicit {
            return rt.to_string();
        }
        for cond_id in &sec.condition_refs {
            if let Some(cond) = conditions.iter().find(|c| c.enabled && &c.id == cond_id) {
                if cond
                    .domains
                    .iter()
                    .chain(cond.user_domains.iter())
                    .filter_map(|d| sanitize_probe_host(d))
                    .any(|d| host == d || host.ends_with(&format!(".{d}")))
                {
                    return rt.to_string();
                }
                for key in cond.community_lists.iter().chain(cond.geosite_codes.iter()) {
                    if let Some((_, domains)) = map_list_key_to_service(key)
                        && domains.iter().any(|&d| {
                            let root = d.strip_prefix("www.").unwrap_or(d);
                            host == d || host == root || host.ends_with(&format!(".{root}"))
                        })
                    {
                        return rt.to_string();
                    }
                }
            }
        }
        for key in sec.community_lists.iter().chain(sec.geosite_codes.iter()) {
            if let Some((_, domains)) = map_list_key_to_service(key)
                && domains.iter().any(|&d| {
                    let root = d.strip_prefix("www.").unwrap_or(d);
                    host == d || host == root || host.ends_with(&format!(".{root}"))
                })
            {
                return rt.to_string();
            }
        }
    }
    fallback_route.unwrap_or("connection").to_string()
}

pub(super) fn build_service_health_targets(
    sections: &[crate::store::RoutingSection],
    outbounds: &[crate::store::OutboundSource],
    conditions: &[crate::store::TrafficCondition],
    include_all: bool,
) -> Vec<Value> {
    let mut seen = std::collections::HashSet::<String>::new();
    let mut targets = Vec::<Value>::new();
    let mut push_target = |section: &str, route_type: &str, domain: &str| -> bool {
        if let Some(clean) = sanitize_probe_host(domain)
            && seen.insert(clean.clone())
        {
            targets.push(json!({
                "section": section,
                "route_type": route_type,
                "domain": clean,
            }));
            return true;
        }
        false
    };

    let mut default_tunnel_rt = "connection";
    for sec in sections {
        let Some(rt) = resolve_section_route_type(sec, outbounds) else {
            continue;
        };
        if !matches!(rt, "direct" | "hosts") && (sec.match_all || default_tunnel_rt == "connection")
        {
            default_tunnel_rt = rt;
        }
        let sec_label = clean_section_label(sec);
        let mut keys: Vec<&str> = sec
            .community_lists
            .iter()
            .chain(sec.geosite_codes.iter())
            .chain(sec.domain_ip_lists.iter())
            .map(String::as_str)
            .collect();
        let mut extra_domains: Vec<&str> = sec
            .domains
            .iter()
            .chain(sec.user_domains.iter())
            .map(String::as_str)
            .collect();

        for cond_id in &sec.condition_refs {
            if let Some(cond) = conditions.iter().find(|c| c.enabled && &c.id == cond_id) {
                keys.extend(
                    cond.community_lists
                        .iter()
                        .chain(cond.geosite_codes.iter())
                        .chain(cond.domain_ip_lists.iter())
                        .map(String::as_str),
                );
                extra_domains.extend(
                    cond.domains
                        .iter()
                        .chain(cond.user_domains.iter())
                        .map(String::as_str),
                );
            }
        }

        for key in keys {
            if let Some((svc_name, svc_domains)) = map_list_key_to_service(key) {
                for &dom in svc_domains {
                    let _ = push_target(svc_name, rt, dom);
                }
            }
        }

        let mut custom_added = 0usize;
        for dom in extra_domains {
            if custom_added >= 4 {
                break;
            }
            if push_target(&sec_label, rt, dom) {
                custom_added += 1;
            }
        }
    }

    let mut probe_store = crate::store::RouterStoreData::empty_base();
    probe_store.sections = sections.to_vec();
    probe_store.outbound_sources = outbounds.to_vec();
    probe_store.conditions = conditions.to_vec();
    let baseline = [
        ("YouTube", default_tunnel_rt, "www.youtube.com"),
        ("YouTube", default_tunnel_rt, "i.ytimg.com"),
        ("Discord", default_tunnel_rt, "discord.com"),
        ("Discord", default_tunnel_rt, "gateway.discord.gg"),
        ("GitHub", default_tunnel_rt, "github.com"),
        ("GitHub", default_tunnel_rt, "api.github.com"),
        ("ChatGPT / OpenAI", default_tunnel_rt, "api.openai.com"),
        ("Telegram", default_tunnel_rt, "web.telegram.org"),
        ("Базовая связность", "direct", "cp.cloudflare.com"),
        ("Базовая связность", "direct", "ya.ru"),
    ];
    for (svc, _rt, dom) in baseline {
        let effective_rt = if svc == "Базовая связность" {
            "direct".to_string()
        } else {
            resolve_service_probe_route(&probe_store, dom, None, false, false).route_type
        };
        push_target(svc, &effective_rt, dom);
    }

    if include_all {
        let extended = [
            ("Gemini / Google AI", "gemini.google.com"),
            ("Claude / Anthropic", "claude.ai"),
            ("Instagram / Meta", "www.instagram.com"),
            ("X / Twitter", "x.com"),
            ("Twitch", "www.twitch.tv"),
            ("Spotify", "open.spotify.com"),
            ("Steam", "store.steampowered.com"),
            ("Netflix", "www.netflix.com"),
            ("Cloudflare CDN", "one.one.one.one"),
            ("Docker Hub", "registry-1.docker.io"),
        ];
        for (svc, dom) in extended {
            let rt = resolve_service_probe_route(&probe_store, dom, None, false, false).route_type;
            push_target(svc, &rt, dom);
        }
    }

    targets
}

/// Known HTTPS probe endpoints and non-2xx status codes that confirm the
/// target service itself is reachable (e.g. REST API auth challenge or WS gateway).
pub(super) fn known_service_probe_spec(host: &str) -> Option<(&'static str, &'static [u16])> {
    match host {
        "www.youtube.com"
        | "cp.cloudflare.com"
        | "www.gstatic.com"
        | "connectivitycheck.gstatic.com"
        | "i.ytimg.com"
        | "storage.googleapis.com"
        | "www.googleapis.com" => Some(("/generate_204", &[204])),
        "api.openai.com" => Some(("/v1/models", &[401])),
        "gateway.discord.gg" => Some(("/", &[400, 404])),
        "registry-1.docker.io" => Some(("/v2/", &[401])),
        _ => None,
    }
}

/// Classify the completed HTTPS probe shown in the service availability modal (strict 2xx).
pub(super) fn service_http_outcome(http_code: u16, exit_code: i32) -> (bool, String) {
    if exit_code == 0 && (200..300).contains(&http_code) {
        return (true, format!("OK {http_code}"));
    }
    let reason = match exit_code {
        6 => "DNS Error",
        7 => "TCP Refused",
        28 => "Timeout",
        35 => "TLS Handshake Error",
        51 | 58 | 60 => "TLS Certificate Error",
        52 | 55 | 56 => "Conn Reset",
        0 if http_code != 0 => return (false, format!("HTTP {http_code}")),
        0 => "No HTTP response",
        _ => "HTTP probe failed",
    };
    (false, reason.to_string())
}

/// Classify the HTTPS probe for a specific target host:
/// - Known hosts in `known_service_probe_spec` require 2xx or one of their expected codes.
/// - Custom/other hosts treat any complete post-TLS HTTP response (except 451) as reachable
///   with a warning (`warning = true`) instead of a hard connectivity failure.
/// - Transport, DNS, TLS, timeout, and incomplete-transfer errors always fail.
pub(super) fn service_http_outcome_for_host(
    host: &str,
    http_code: u16,
    exit_code: i32,
) -> (bool, bool, String) {
    if exit_code == 0 && (200..300).contains(&http_code) {
        return (true, false, format!("OK {http_code}"));
    }
    if let Some((_, expected_codes)) = known_service_probe_spec(host) {
        if exit_code == 0 && expected_codes.contains(&http_code) {
            return (true, false, format!("OK {http_code}"));
        }
        let (ok, label) = service_http_outcome(http_code, exit_code);
        return (ok, false, label);
    }
    if exit_code == 0 && http_code != 0 && http_code != 451 {
        return (true, true, format!("Reachable (HTTP {http_code})"));
    }
    let (ok, label) = service_http_outcome(http_code, exit_code);
    (ok, false, label)
}

pub(super) fn ip_in_cidr(ip: std::net::IpAddr, cidr: &str) -> bool {
    let Some((net_str, prefix_str)) = cidr.trim().split_once('/') else {
        return false;
    };
    let Ok(net_ip) = net_str.trim().parse::<std::net::IpAddr>() else {
        return false;
    };
    let Ok(prefix) = prefix_str.trim().parse::<u32>() else {
        return false;
    };
    match (ip, net_ip) {
        (std::net::IpAddr::V4(a), std::net::IpAddr::V4(b)) if prefix <= 32 => {
            let mask = if prefix == 0 {
                0u32
            } else {
                !0u32 << (32 - prefix)
            };
            (u32::from(a) & mask) == (u32::from(b) & mask)
        }
        (std::net::IpAddr::V6(a), std::net::IpAddr::V6(b)) if prefix <= 128 => {
            let mask = if prefix == 0 {
                0u128
            } else {
                !0u128 << (128 - prefix)
            };
            (u128::from(a) & mask) == (u128::from(b) & mask)
        }
        _ => false,
    }
}

pub(super) fn detect_fakeip_route_mismatch(
    route_type: &str,
    remote_ip: &str,
    fakeip_v4: &str,
    fakeip_v6: &str,
) -> bool {
    let rt = route_type.trim().to_ascii_lowercase();
    if !matches!(rt.as_str(), "connection" | "proxy" | "outbound") {
        return false;
    }
    let Ok(ip) = remote_ip.trim().parse::<std::net::IpAddr>() else {
        return false;
    };
    if ip.is_loopback() {
        return false;
    }
    let cidr = match ip {
        std::net::IpAddr::V4(_) => {
            let r = fakeip_v4.trim();
            if r.is_empty() { "198.18.0.0/15" } else { r }
        }
        std::net::IpAddr::V6(_) => {
            let r = fakeip_v6.trim();
            if r.is_empty() {
                crate::store::DEFAULT_FAKEIP_V6
            } else {
                r
            }
        }
    };
    !ip_in_cidr(ip, cidr)
}

fn service_probe_curl_args(url: &str, socks_proxy: Option<&str>) -> Vec<String> {
    let mut args = vec![
        "-q".to_string(), // Ignore ~/.curlrc; diagnostic transport must be explicit.
        "-4".to_string(),
        "-sS".to_string(),
        "--proto".to_string(),
        "=https".to_string(),
        "--proto-redir".to_string(),
        "=https".to_string(),
        "-L".to_string(),
        "--max-redirs".to_string(),
        "2".to_string(),
        "--connect-timeout".to_string(),
        "6".to_string(),
        "--max-time".to_string(),
        "10".to_string(),
        "-A".to_string(),
        "Mozilla/5.0 (X11; Linux aarch64) TachyonProbe/2.0".to_string(),
        "-r".to_string(),
        "0-4095".to_string(),
        "-o".to_string(),
        "/dev/null".to_string(),
        "-w".to_string(),
        "%{http_code}|%{remote_ip}|%{time_namelookup}|%{time_connect}|%{time_appconnect}|%{time_starttransfer}".to_string(),
    ];

    // An empty --noproxy list forces the selected proxy for every host.
    // For a direct probe, "*" prevents inherited proxy environment variables.
    args.push("--noproxy".to_string());
    args.push(if socks_proxy.is_some() {
        String::new()
    } else {
        "*".to_string()
    });
    if let Some(proxy) = socks_proxy {
        args.push("-x".to_string());
        args.push(proxy.to_string());
    }
    args.push(url.to_string());
    args
}

pub(super) async fn probe_service_target(
    section: String,
    route_type: String,
    raw_domain: String,
    socks_proxy: Option<String>,
    fakeip_ranges: Option<(String, String)>,
) -> Value {
    let Some(clean_domain) = sanitize_probe_host(&raw_domain) else {
        return json!({
            "section": section,
            "route_type": route_type,
            "domain": raw_domain.trim(),
            "ip": "-",
            "dns_ms": 0,
            "tcp_ms": 0,
            "tls_ms": 0,
            "http_ms": 0,
            "status_class": "Invalid Host",
            "success": false,
            "warning": false,
            "route_mismatch": false,
        });
    };

    let path = known_service_probe_spec(clean_domain.as_str())
        .map(|(p, _)| p)
        .unwrap_or("/");
    let url = format!("https://{clean_domain}{path}");

    let args = service_probe_curl_args(&url, socks_proxy.as_deref());
    let curl_bin = crate::diagnostics::resolve_curl_bin().await;
    let mut curl_cmd = Command::new(&curl_bin);

    let mut last_out = None;
    for attempt in 0..2u8 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            curl_cmd = Command::new(&curl_bin);
        }
        curl_cmd
            .args(&args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let res = tokio::time::timeout(Duration::from_secs(12), curl_cmd.output()).await;
        let retryable = match &res {
            Ok(Ok(out)) => {
                let code = String::from_utf8_lossy(&out.stdout)
                    .trim()
                    .split('|')
                    .next()
                    .and_then(|s| s.trim().parse::<u16>().ok())
                    .unwrap_or(0);
                code == 0
            }
            _ => true,
        };
        last_out = Some(res);
        if !retryable {
            break;
        }
    }

    match last_out.expect("at least one attempt") {
        Ok(Ok(out)) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let parts: Vec<&str> = stdout.trim().split('|').collect();
            let http_code: u16 = parts
                .first()
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0);
            let remote_ip = parts
                .get(1)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("-");
            let t_dns: f64 = parts
                .get(2)
                .and_then(|s| s.trim().replace(',', ".").parse().ok())
                .unwrap_or(0.0);
            let t_tcp: f64 = parts
                .get(3)
                .and_then(|s| s.trim().replace(',', ".").parse().ok())
                .unwrap_or(0.0);
            let t_tls: f64 = parts
                .get(4)
                .and_then(|s| s.trim().replace(',', ".").parse().ok())
                .unwrap_or(0.0);
            let t_ttfb: f64 = parts
                .get(5)
                .and_then(|s| s.trim().replace(',', ".").parse().ok())
                .unwrap_or(0.0);

            let dns_ms = if t_dns > 0.0 {
                (t_dns * 1000.0).round().max(1.0) as u64
            } else {
                0
            };
            let tcp_ms = if t_tcp > 0.0 {
                ((t_tcp - t_dns).max(0.001) * 1000.0).round() as u64
            } else {
                0
            };
            let tls_ms = if t_tls > 0.0 {
                ((t_tls - t_tcp).max(0.001) * 1000.0).round() as u64
            } else {
                0
            };
            let http_ms = if t_ttfb > 0.0 {
                (t_ttfb * 1000.0).round().max(1.0) as u64
            } else {
                0
            };

            let exit_code = out.status.code().unwrap_or(-1);
            let (success, warning, status_class) =
                service_http_outcome_for_host(clean_domain.as_str(), http_code, exit_code);
            let route_mismatch = if socks_proxy.is_none()
                && let Some((ref f4, ref f6)) = fakeip_ranges
            {
                detect_fakeip_route_mismatch(&route_type, remote_ip, f4, f6)
            } else {
                false
            };

            let display_ip = if socks_proxy.is_some() && matches!(remote_ip, "127.0.0.1" | "::1") {
                "via proxy"
            } else {
                remote_ip
            };

            json!({
                "section": section,
                "route_type": route_type,
                "domain": clean_domain,
                "ip": display_ip,
                "dns_ms": dns_ms,
                "tcp_ms": tcp_ms,
                "tls_ms": tls_ms,
                "http_ms": http_ms,
                "status_class": status_class,
                "success": success,
                "warning": warning,
                "route_mismatch": route_mismatch,
            })
        }
        Ok(Err(_)) if socks_proxy.is_some() => json!({
            "section": section,
            "route_type": route_type,
            "domain": clean_domain,
            "ip": "-",
            "dns_ms": 0,
            "tcp_ms": 0,
            "tls_ms": 0,
            "http_ms": 0,
            "status_class": "Proxy probe unavailable",
            "success": false,
        }),
        Ok(Err(_)) => {
            // TCP evidence alone does not establish HTTP availability.
            let dns_start = std::time::Instant::now();
            let addrs = tokio::time::timeout(
                Duration::from_secs(2),
                tokio::net::lookup_host((clean_domain.as_str(), 443)),
            )
            .await
            .ok()
            .and_then(Result::ok)
            .map(|it| it.collect::<Vec<_>>())
            .unwrap_or_default();
            let dns_ms = if addrs.is_empty() {
                0
            } else {
                (dns_start.elapsed().as_millis() as u64).max(1)
            };
            let ip_str = addrs
                .first()
                .map(|a| a.ip().to_string())
                .unwrap_or_else(|| "-".to_string());
            let mut tcp_ms = 0u64;
            let mut reachable = false;
            if let Some(&sock) = addrs.first() {
                let tcp_start = std::time::Instant::now();
                if let Ok(Ok(_)) = tokio::time::timeout(
                    Duration::from_secs(3),
                    tokio::net::TcpStream::connect(sock),
                )
                .await
                {
                    tcp_ms = (tcp_start.elapsed().as_millis() as u64).max(1);
                    reachable = true;
                }
            }
            json!({
                "section": section,
                "route_type": route_type,
                "domain": clean_domain,
                "ip": ip_str,
                "dns_ms": dns_ms,
                "tcp_ms": tcp_ms,
                "tls_ms": 0,
                "http_ms": 0,
                "status_class": if reachable { "TCP only (HTTP unverified)" } else { "Unreachable" },
                "success": false,
            })
        }
        Err(_) => json!({
            "section": section,
            "route_type": route_type,
            "domain": clean_domain,
            "ip": "-",
            "dns_ms": 0,
            "tcp_ms": 0,
            "tls_ms": 0,
            "http_ms": 0,
            "status_class": "Timeout",
            "success": false,
        }),
    }
}

#[cfg(test)]
mod service_http_outcome_tests {
    use super::service_http_outcome;

    #[test]
    fn complete_successful_http_response_is_reachable() {
        for code in [200, 204, 206, 299] {
            assert_eq!(service_http_outcome(code, 0), (true, format!("OK {code}")));
        }
    }

    #[test]
    fn redirects_denials_rate_limits_and_server_errors_are_not_success() {
        for code in [0, 301, 302, 401, 403, 404, 429, 451, 500, 503] {
            assert!(!service_http_outcome(code, 0).0, "{code}");
        }
    }

    #[test]
    fn direct_probe_forces_direct_transport_and_secure_https() {
        let args = super::service_probe_curl_args("https://example.com/", None);
        assert_eq!(args.first().map(String::as_str), Some("-q"));
        assert!(!args.iter().any(|arg| arg == "-k" || arg == "--insecure"));
        let option = |name: &str| {
            let index = args
                .iter()
                .position(|arg| arg == name)
                .expect("option exists");
            args.get(index + 1)
                .map(String::as_str)
                .expect("option value exists")
        };
        assert_eq!(option("--proto"), "=https");
        assert_eq!(option("--proto-redir"), "=https");
        assert_eq!(option("--noproxy"), "*");
        assert!(!args.iter().any(|arg| arg == "-x"));
        assert_eq!(
            args.last().map(String::as_str),
            Some("https://example.com/")
        );
    }

    #[test]
    fn socks_probe_forces_the_selected_proxy_without_environment_bypass() {
        let proxy = "socks5h://127.0.0.1:1080";
        let args = super::service_probe_curl_args("https://example.com/", Some(proxy));
        let no_proxy = args
            .iter()
            .position(|arg| arg == "--noproxy")
            .expect("noproxy exists");
        assert_eq!(args.get(no_proxy + 1).map(String::as_str), Some(""));
        let proxy_option = args
            .iter()
            .position(|arg| arg == "-x")
            .expect("proxy exists");
        assert_eq!(args.get(proxy_option + 1).map(String::as_str), Some(proxy));
        assert_eq!(
            args.last().map(String::as_str),
            Some("https://example.com/")
        );
    }

    #[test]
    fn failed_curl_cannot_become_success_from_partial_http_status() {
        for code in [6, 7, 18, 28, 35, 51, 58, 60, 63] {
            assert!(!service_http_outcome(200, code).0, "{code}");
        }
    }

    #[test]
    fn known_service_targets_use_service_paths_and_expected_status_codes() {
        assert_eq!(
            super::known_service_probe_spec("i.ytimg.com").map(|(p, _)| p),
            Some("/generate_204")
        );
        assert_eq!(
            super::known_service_probe_spec("storage.googleapis.com").map(|(p, _)| p),
            Some("/generate_204")
        );
        assert_eq!(
            super::known_service_probe_spec("api.openai.com").map(|(p, _)| p),
            Some("/v1/models")
        );
        assert_eq!(
            super::service_http_outcome_for_host("api.openai.com", 401, 0),
            (true, false, "OK 401".to_string())
        );
        assert_eq!(
            super::service_http_outcome_for_host("gateway.discord.gg", 404, 0),
            (true, false, "OK 404".to_string())
        );
        assert_eq!(
            super::service_http_outcome_for_host("gateway.discord.gg", 400, 0),
            (true, false, "OK 400".to_string())
        );
        assert_eq!(
            super::service_http_outcome_for_host("i.ytimg.com", 204, 0),
            (true, false, "OK 204".to_string())
        );
        // Known targets stay strict on unexpected HTTP error codes.
        assert_eq!(
            super::service_http_outcome_for_host("i.ytimg.com", 403, 0),
            (false, false, "HTTP 403".to_string())
        );
        assert_eq!(
            super::service_http_outcome_for_host("api.openai.com", 429, 0),
            (false, false, "HTTP 429".to_string())
        );
    }

    #[test]
    fn custom_domains_mark_complete_non_2xx_http_as_reachable_warning_while_keeping_errors_red() {
        assert_eq!(
            super::service_http_outcome_for_host("googleapis.com", 404, 0),
            (true, true, "Reachable (HTTP 404)".to_string())
        );
        assert_eq!(
            super::service_http_outcome_for_host("custom.example.org", 403, 0),
            (true, true, "Reachable (HTTP 403)".to_string())
        );
        assert_eq!(
            super::service_http_outcome_for_host("custom.example.org", 451, 0),
            (false, false, "HTTP 451".to_string())
        );
        assert_eq!(
            super::service_http_outcome_for_host("custom.example.org", 0, 28),
            (false, false, "Timeout".to_string())
        );
        assert_eq!(
            super::service_http_outcome_for_host("custom.example.org", 404, 35),
            (false, false, "TLS Handshake Error".to_string())
        );
    }

    #[test]
    fn fakeip_route_mismatch_flags_real_ip_on_proxy_route_only() {
        assert!(super::detect_fakeip_route_mismatch(
            "connection",
            "142.250.74.46",
            "198.18.0.0/15",
            "fc00::/18"
        ));
        assert!(!super::detect_fakeip_route_mismatch(
            "connection",
            "198.18.0.42",
            "198.18.0.0/15",
            "fc00::/18"
        ));
        assert!(!super::detect_fakeip_route_mismatch(
            "direct",
            "142.250.74.46",
            "198.18.0.0/15",
            "fc00::/18"
        ));
        assert!(!super::detect_fakeip_route_mismatch(
            "desync",
            "142.250.74.46",
            "198.18.0.0/15",
            "fc00::/18"
        ));
        assert!(!super::detect_fakeip_route_mismatch(
            "connection",
            "127.0.0.1",
            "198.18.0.0/15",
            "fc00::/18"
        ));
    }

    fn base_probe_store() -> crate::store::RouterStoreData {
        let mut store = crate::store::RouterStoreData::empty_base();
        store.settings.fakeip_enabled = true;
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.dont_touch_dhcp = false;
        store.settings.fakeip_inet4_range = "198.18.0.0/15".to_string();
        store.settings.fakeip_inet6_range = crate::store::DEFAULT_FAKEIP_V6.to_string();
        store.sections.push(crate::store::RoutingSection {
            id: "sec_main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            connection_type: "connection".to_string(),
            action: "connection".to_string(),
            domains: vec!["chatgpt.com".to_string()],
            ..Default::default()
        });
        store
    }

    #[test]
    fn resolve_section_route_type_treats_bypass_as_direct() {
        let sec_conn = crate::store::RoutingSection {
            id: "s1".to_string(),
            enabled: true,
            connection_type: "bypass".to_string(),
            ..Default::default()
        };
        let sec_act = crate::store::RoutingSection {
            id: "s2".to_string(),
            enabled: true,
            action: "bypass".to_string(),
            ..Default::default()
        };
        assert_eq!(
            super::resolve_section_route_type(&sec_conn, &[]),
            Some("direct")
        );
        assert_eq!(
            super::resolve_section_route_type(&sec_act, &[]),
            Some("direct")
        );
    }

    #[test]
    fn resolve_service_probe_route_disables_fakeip_expectation_and_uses_core_proxy_when_section_disables_fakeip()
     {
        let mut store = base_probe_store();
        store.sections[0].disable_fakeip = true;
        let plan = super::resolve_service_probe_route(&store, "chatgpt.com", None, false, false);
        assert_eq!(plan.route_type, "connection");
        assert_eq!(plan.matched_section_label.as_deref(), Some("Main"));
        assert!(!plan.expects_router_fakeip);
        assert!(plan.use_core_mixed_proxy);
    }

    #[test]
    fn resolve_service_probe_route_respects_routed_dns_and_fakeip_exclude_and_ncsi() {
        let mut store = base_probe_store();
        store.sections[0].routed_dns_enabled = true;
        let plan = super::resolve_service_probe_route(&store, "chatgpt.com", None, false, false);
        assert!(!plan.expects_router_fakeip);
        assert!(plan.use_core_mixed_proxy);

        let mut store_excl = base_probe_store();
        store_excl
            .settings
            .fakeip_exclude
            .push("chatgpt.com".to_string());
        let plan_excl =
            super::resolve_service_probe_route(&store_excl, "chatgpt.com", None, false, false);
        assert!(!plan_excl.expects_router_fakeip);
        assert!(plan_excl.use_core_mixed_proxy);

        let mut store_ncsi = base_probe_store();
        store_ncsi.sections[0]
            .domains
            .push("dns.msftncsi.com".to_string());
        let plan_ncsi =
            super::resolve_service_probe_route(&store_ncsi, "dns.msftncsi.com", None, false, false);
        assert!(!plan_ncsi.expects_router_fakeip);
        assert!(plan_ncsi.use_core_mixed_proxy);
    }

    #[test]
    fn resolve_service_probe_route_respects_client_scope_and_keenetic_selected_policies() {
        let mut store_sec = base_probe_store();
        store_sec.sections[0].source_ip_cidr = vec!["192.168.1.236/32".to_string()];
        let plan_sec =
            super::resolve_service_probe_route(&store_sec, "chatgpt.com", None, false, false);
        assert!(!plan_sec.expects_router_fakeip);
        assert!(!plan_sec.use_core_mixed_proxy);

        let mut store_cond = base_probe_store();
        store_cond.sections[0].domains.clear();
        store_cond.sections[0].condition_refs = vec!["c_parent".to_string()];
        store_cond.conditions.push(crate::store::TrafficCondition {
            id: "c_parent".to_string(),
            enabled: true,
            condition_type: "all".to_string(),
            children: vec!["c_dom".to_string(), "c_dev".to_string()],
            ..Default::default()
        });
        store_cond.conditions.push(crate::store::TrafficCondition {
            id: "c_dom".to_string(),
            enabled: true,
            domains: vec!["chatgpt.com".to_string()],
            ..Default::default()
        });
        store_cond.conditions.push(crate::store::TrafficCondition {
            id: "c_dev".to_string(),
            enabled: true,
            client_ips: vec!["192.168.1.100/32".to_string()],
            ..Default::default()
        });
        let plan_cond =
            super::resolve_service_probe_route(&store_cond, "chatgpt.com", None, false, false);
        assert_eq!(plan_cond.matched_section_label.as_deref(), Some("Main"));
        assert!(!plan_cond.expects_router_fakeip);
        assert!(!plan_cond.use_core_mixed_proxy);

        let mut store_mixed = base_probe_store();
        store_mixed.sections[0].source_ip_cidr = vec!["192.168.1.100/32".to_string()];
        store_mixed.sections[0].mixed_proxy_enabled = true;
        store_mixed.sections[0].mixed_proxy_port = 5500;
        let plan_mixed =
            super::resolve_service_probe_route(&store_mixed, "chatgpt.com", None, false, false);
        assert_eq!(plan_mixed.matched_section_label.as_deref(), Some("Main"));
        assert!(!plan_mixed.expects_router_fakeip);
        assert!(plan_mixed.use_core_mixed_proxy);
        assert_eq!(plan_mixed.section_mixed_port, Some(5500));

        let mut store_keenetic = base_probe_store();
        store_keenetic.settings.keenetic_policy_mode = "selected".to_string();
        let plan_keenetic =
            super::resolve_service_probe_route(&store_keenetic, "chatgpt.com", None, true, false);
        assert!(!plan_keenetic.expects_router_fakeip);
        assert!(!plan_keenetic.use_core_mixed_proxy);
    }

    #[test]
    fn resolve_service_probe_route_handles_entware_redirect_and_dont_touch_dhcp_and_adguard() {
        let mut store_entware = base_probe_store();
        store_entware.settings.entware_dns_mode = "redirect".to_string();
        let plan_redirect =
            super::resolve_service_probe_route(&store_entware, "chatgpt.com", None, true, false);
        assert!(!plan_redirect.expects_router_fakeip);
        assert!(plan_redirect.use_core_mixed_proxy);

        store_entware.settings.entware_dns_mode = "override".to_string();
        let plan_override =
            super::resolve_service_probe_route(&store_entware, "chatgpt.com", None, true, false);
        assert!(plan_override.expects_router_fakeip);
        assert!(!plan_override.use_core_mixed_proxy);

        let mut store_dhcp = base_probe_store();
        store_dhcp.settings.dont_touch_dhcp = true;
        let plan_dhcp =
            super::resolve_service_probe_route(&store_dhcp, "chatgpt.com", None, false, false);
        assert!(!plan_dhcp.expects_router_fakeip);
        assert!(plan_dhcp.use_core_mixed_proxy);

        let store_adg = base_probe_store();
        let plan_adg =
            super::resolve_service_probe_route(&store_adg, "chatgpt.com", None, false, true);
        assert!(!plan_adg.expects_router_fakeip);
        assert!(plan_adg.use_core_mixed_proxy);
    }

    #[test]
    fn resolve_service_probe_route_keeps_fakeip_mismatch_check_for_normal_openwrt_proxy_section() {
        let store = base_probe_store();
        let plan = super::resolve_service_probe_route(&store, "chatgpt.com", None, false, false);
        assert_eq!(plan.route_type, "connection");
        assert_eq!(plan.matched_section_label.as_deref(), Some("Main"));
        assert!(plan.expects_router_fakeip);
        assert!(!plan.use_core_mixed_proxy);
    }

    #[test]
    fn detect_fakeip_route_mismatch_uses_default_fakeip_v6_range() {
        assert!(!super::detect_fakeip_route_mismatch(
            "connection",
            "2001:2::42",
            "198.18.0.0/15",
            ""
        ));
        assert!(super::detect_fakeip_route_mismatch(
            "connection",
            "fc00::42",
            "198.18.0.0/15",
            ""
        ));
    }

    #[test]
    fn test_service_health_baseline_not_forced_direct_by_leading_bypass_section() {
        let sections = vec![
            crate::store::RoutingSection {
                id: "sec_exclude".into(),
                label: "Exclude".into(),
                enabled: true,
                action: "direct".into(),
                connection_type: "direct".into(),
                community_lists: vec!["ru_whitelist".into()],
                ..Default::default()
            },
            crate::store::RoutingSection {
                id: "sec_main".into(),
                label: "Main Rule".into(),
                enabled: true,
                action: "connection".into(),
                connection_type: "connection".into(),
                match_all: false,
                domains: vec!["api.openai.com".into()],
                outbound_source_refs: vec!["src_proxy".into()],
                ..Default::default()
            },
        ];
        let outbounds = vec![crate::store::OutboundSource {
            id: "src_proxy".into(),
            enabled: true,
            source_type: "proxy_links".into(),
            ..Default::default()
        }];
        let targets = super::build_service_health_targets(&sections, &outbounds, &[], false);
        let openai = targets
            .iter()
            .find(|t| t["domain"] == "api.openai.com")
            .expect("api.openai.com target");
        assert_eq!(openai["route_type"], "connection");
        let cf = targets
            .iter()
            .find(|t| t["domain"] == "cp.cloudflare.com")
            .expect("cp.cloudflare.com target");
        assert_eq!(cf["route_type"], "direct");

        let mut store = crate::store::RouterStoreData::empty_base();
        store.sections = sections;
        store.outbound_sources = outbounds;
        let plan = super::resolve_service_probe_route(
            &store,
            "api.openai.com",
            Some("direct"),
            false,
            false,
        );
        assert_eq!(plan.route_type, "connection");
    }
}

#[cfg(all(test, unix))]
mod service_probe_integration_tests {
    use super::{service_http_outcome, service_probe_curl_args};
    use serde_json::Value;
    use std::io::{BufRead, BufReader};
    use std::path::PathBuf;
    use std::process::{Child, Command, Output, Stdio};

    struct Fixture {
        child: Child,
        tls_port: u16,
        socks_port: u16,
        cert_path: PathBuf,
        hits_path: PathBuf,
    }

    impl Fixture {
        fn start() -> Self {
            let fixture_script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/service_probe_tls_socks.py");
            let mut child = Command::new("python3")
                .arg(fixture_script)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .expect("python3 and the local HTTPS/SOCKS fixture must be available");
            let stdout = child.stdout.take().expect("fixture stdout is piped");
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            reader
                .read_line(&mut line)
                .expect("fixture must publish its ports");
            let metadata: Value =
                serde_json::from_str(&line).expect("fixture must publish valid JSON");
            Self {
                child,
                tls_port: metadata["tls_port"].as_u64().unwrap() as u16,
                socks_port: metadata["socks_port"].as_u64().unwrap() as u16,
                cert_path: PathBuf::from(metadata["cert_path"].as_str().unwrap()),
                hits_path: PathBuf::from(metadata["hits_path"].as_str().unwrap()),
            }
        }

        fn curl(&self, path: &str, proxy: Option<&str>, trust_certificate: bool) -> Output {
            let url = format!("https://localhost:{}{}", self.tls_port, path);
            let args = service_probe_curl_args(&url, proxy);
            let mut command = Command::new("curl");
            command
                .args(&args)
                .env("HTTPS_PROXY", "http://127.0.0.1:1")
                .env("https_proxy", "http://127.0.0.1:1")
                .env("ALL_PROXY", "http://127.0.0.1:1")
                .env("all_proxy", "http://127.0.0.1:1")
                .env("NO_PROXY", "localhost")
                .env("no_proxy", "localhost")
                .env_remove("CURL_CA_BUNDLE")
                .env_remove("SSL_CERT_FILE")
                .env_remove("SSL_CERT_DIR");
            if trust_certificate {
                command.env("CURL_CA_BUNDLE", &self.cert_path);
            }
            command
                .output()
                .expect("curl must be installed for integration tests")
        }

        fn outcome(output: &Output) -> (u16, bool, String) {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let http_code = stdout
                .trim()
                .split('|')
                .next()
                .and_then(|value| value.parse::<u16>().ok())
                .unwrap_or(0);
            let exit_code = output.status.code().unwrap_or(-1);
            let (success, reason) = service_http_outcome(http_code, exit_code);
            (http_code, success, reason)
        }

        fn socks_hits(&self) -> usize {
            std::fs::read(&self.hits_path)
                .map(|data| data.len())
                .unwrap_or(0)
        }

        fn socks_url(&self) -> String {
            format!("socks5h://127.0.0.1:{}", self.socks_port)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    #[test]
    fn direct_https_probe_accepts_a_trusted_completed_2xx_response() {
        let fixture = Fixture::start();
        let output = fixture.curl("/ok", None, true);
        let (code, success, reason) = Fixture::outcome(&output);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(code, 200);
        assert!(success, "{reason}");
    }

    #[test]
    fn invalid_tls_certificate_is_not_reachable() {
        let fixture = Fixture::start();
        let output = fixture.curl("/ok", None, false);
        let (_, success, _) = Fixture::outcome(&output);
        assert!(!success, "an untrusted local certificate must not pass");
        assert_ne!(output.status.code(), Some(0));
    }

    #[test]
    fn http_denials_and_rate_limits_are_not_reachable() {
        let fixture = Fixture::start();
        for (path, expected) in [("/forbidden", 403), ("/rate-limit", 429)] {
            let output = fixture.curl(path, None, true);
            let (code, success, _) = Fixture::outcome(&output);
            assert_eq!(output.status.code(), Some(0));
            assert_eq!(code, expected);
            assert!(!success, "{path} must not be classified as reachable");
        }
    }

    #[test]
    fn redirect_from_https_to_http_is_rejected() {
        let fixture = Fixture::start();
        let output = fixture.curl("/redirect-http", None, true);
        let (_, success, _) = Fixture::outcome(&output);
        assert!(!success, "HTTP downgrade redirect must not pass");
        assert_ne!(output.status.code(), Some(0));
    }

    #[test]
    fn truncated_http_body_is_not_reachable_even_after_200_headers() {
        let fixture = Fixture::start();
        let output = fixture.curl("/truncated", None, true);
        let (code, success, _) = Fixture::outcome(&output);
        assert_eq!(code, 200);
        assert_ne!(output.status.code(), Some(0));
        assert!(
            !success,
            "curl's incomplete-transfer exit code must be honored"
        );
    }

    #[test]
    fn socks5h_is_used_even_when_no_proxy_environment_matches() {
        let fixture = Fixture::start();
        let proxy = fixture.socks_url();
        let output = fixture.curl("/ok", Some(&proxy), true);
        let (code, success, reason) = Fixture::outcome(&output);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(code, 200);
        assert!(success, "{reason}");
        assert!(
            fixture.socks_hits() > 0,
            "the local SOCKS5 proxy must receive the request"
        );
    }

    #[test]
    fn unavailable_socks_proxy_does_not_fall_back_to_direct_path() {
        let fixture = Fixture::start();
        let output = fixture.curl("/ok", Some("socks5h://127.0.0.1:1"), true);
        let (_, success, _) = Fixture::outcome(&output);
        assert!(
            !success,
            "NO_PROXY must not bypass the selected SOCKS proxy"
        );
        assert_ne!(output.status.code(), Some(0));
    }
}
