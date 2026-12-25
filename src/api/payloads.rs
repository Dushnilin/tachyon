use super::*;

#[cfg(feature = "server-inbounds")]
pub(super) fn is_usable_external_host(raw: &str) -> bool {
    let bare = config_gen::extract_host_only(raw.trim()).to_ascii_lowercase();
    !bare.is_empty()
        && !matches!(
            bare.as_str(),
            "0.0.0.0" | "127.0.0.1" | "localhost" | "::" | "::1"
        )
}

pub(super) fn extract_router_sub_parts<'a>(
    path: &'a str,
    query: &'a str,
) -> Option<(&'a str, Option<&'a str>)> {
    if let Some(sub_rest) = path.strip_prefix("/sub/") {
        let mut it = sub_rest.split('/');
        let tok = it.next().unwrap_or(sub_rest);
        let cli = it.next().map(str::trim).filter(|s| !s.is_empty());
        return Some((tok, cli));
    }
    if let Some(cgi_rest) = path.strip_prefix("/cgi-bin/tachyon-sub/") {
        let mut it = cgi_rest.split('/');
        let tok = it.next().unwrap_or(cgi_rest);
        let cli = it.next().map(str::trim).filter(|s| !s.is_empty());
        return Some((tok, cli));
    }
    if path == "/cgi-bin/tachyon-sub" {
        let tok = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("token="))
            .unwrap_or("");
        let cli = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("client="))
            .map(str::trim)
            .filter(|s| !s.is_empty());
        return Some((tok, cli));
    }
    None
}

#[cfg(test)]
pub(super) fn extract_router_sub_token<'a>(path: &'a str, query: &'a str) -> Option<&'a str> {
    extract_router_sub_parts(path, query).map(|(tok, _)| tok)
}

#[cfg(feature = "server-inbounds")]
pub(super) fn extract_ipv4_host(cidr_or_ip: &str) -> Option<std::net::Ipv4Addr> {
    let first = cidr_or_ip.split(',').next()?.trim();
    let bare = first.split('/').next().unwrap_or("").trim();
    bare.parse::<std::net::Ipv4Addr>().ok()
}

#[cfg(feature = "server-inbounds")]
pub(super) fn normalize_wg_client_ip(raw: &str) -> Result<String, String> {
    let entry = raw.split(',').next().unwrap_or("").trim();
    if entry.is_empty() {
        return Err("wg_client_ip cannot be empty".to_string());
    }
    if let Some((ip_part, prefix_part)) = entry.split_once('/') {
        let ip = ip_part
            .trim()
            .parse::<std::net::IpAddr>()
            .map_err(|_| format!("invalid wg_client_ip address: {entry}"))?;
        let prefix = prefix_part
            .trim()
            .parse::<u8>()
            .map_err(|_| format!("invalid wg_client_ip prefix: {entry}"))?;
        let max_prefix = match ip {
            std::net::IpAddr::V4(_) => 32,
            std::net::IpAddr::V6(_) => 128,
        };
        if prefix > max_prefix {
            return Err(format!("invalid wg_client_ip prefix length: {prefix}"));
        }
        Ok(format!("{ip}/{prefix}"))
    } else {
        let ip = entry
            .parse::<std::net::IpAddr>()
            .map_err(|_| format!("invalid wg_client_ip address: {entry}"))?;
        let prefix = match ip {
            std::net::IpAddr::V4(_) => 32,
            std::net::IpAddr::V6(_) => 128,
        };
        Ok(format!("{ip}/{prefix}"))
    }
}

#[cfg(feature = "server-inbounds")]
pub(super) fn allocate_next_wg_client_ip(
    local_address: &str,
    used_ips: &[String],
) -> Result<String, String> {
    let entry = local_address
        .split(',')
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("10.8.0.1/24");
    let (ip_str, prefix_opt) = match entry.split_once('/') {
        Some((ip, pref)) => (ip.trim(), Some(pref.trim())),
        None => (entry.trim(), None),
    };
    let server_ip = ip_str
        .parse::<std::net::Ipv4Addr>()
        .unwrap_or(std::net::Ipv4Addr::new(10, 8, 0, 1));
    let raw_prefix = prefix_opt.and_then(|p| p.parse::<u8>().ok()).unwrap_or(24);
    let prefix = if (16..=30).contains(&raw_prefix) {
        raw_prefix
    } else {
        24
    };
    let mask: u32 = u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0);
    let srv_u32 = u32::from(server_ip);
    let net_u32 = srv_u32 & mask;
    let bcast_u32 = net_u32 | !mask;

    let mut taken: std::collections::HashSet<u32> = used_ips
        .iter()
        .filter_map(|u| extract_ipv4_host(u).map(u32::from))
        .collect();
    taken.insert(srv_u32);

    for host_u32 in (net_u32.saturating_add(1))..bcast_u32 {
        if !taken.contains(&host_u32) {
            return Ok(format!("{}/32", std::net::Ipv4Addr::from(host_u32)));
        }
    }
    Err("No free IP addresses left in tunnel subnet".to_string())
}

#[cfg(feature = "server-inbounds")]
pub(super) fn resolve_effective_sub_host(
    d: &RouterStoreData,
    host_hdr: Option<&str>,
) -> Option<String> {
    if is_usable_external_host(&d.settings.server_subscription_host) {
        return Some(d.settings.server_subscription_host.trim().to_string());
    }
    if let Some(hdr) = host_hdr.filter(|h| is_usable_external_host(h)) {
        return Some(hdr.trim().to_string());
    }
    let (lan_ip, _) = sys_info::detect_router_ips();
    if is_usable_external_host(&lan_ip) {
        return Some(lan_ip);
    }
    None
}

pub(super) fn apply_settings_save_payload(
    current: &crate::store::GlobalSettings,
    val: &Value,
) -> Result<crate::store::GlobalSettings, String> {
    let Some(src) = val.as_object() else {
        return Err("settings payload must be a JSON object".to_string());
    };
    if let Some(raw_v6) = src.get("ipv6_mode").and_then(Value::as_str) {
        let lower = raw_v6.trim().to_ascii_lowercase();
        if !lower.is_empty()
            && !matches!(
                lower.as_str(),
                "off"
                    | "ipv4_only"
                    | "ipv4-only"
                    | "ipv4"
                    | "disabled"
                    | "none"
                    | "auto"
                    | "dual_stack"
                    | "dual-stack"
                    | "ipv4_ipv6"
                    | "ipv4-ipv6"
                    | "on"
                    | "full"
                    | "always"
                    | "tunnel_over_v4"
                    | "tunnel-over-v4"
                    | "v6_over_v4"
                    | "v6-over-v4"
                    | "tunnel"
            )
        {
            return Err(format!(
                "Unsupported ipv6_mode '{raw_v6}'. Expected off, auto, dual_stack, or tunnel_over_v4."
            ));
        }
    }
    if let Some(raw_dns) = src.get("dns_strategy").and_then(Value::as_str) {
        let lower = raw_dns.trim().to_ascii_lowercase();
        if !lower.is_empty()
            && !matches!(
                lower.as_str(),
                "prefer_ipv4" | "ipv4_only" | "prefer_ipv6" | "ipv6_only"
            )
        {
            return Err(format!(
                "Unsupported dns_strategy '{raw_dns}'. Expected prefer_ipv4, ipv4_only, prefer_ipv6, or ipv6_only."
            ));
        }
    }

    if let Some(raw_ts_web) = src.get("tailscale_web_access").and_then(Value::as_str) {
        let lower = raw_ts_web.trim().to_ascii_lowercase();
        if !lower.is_empty()
            && !matches!(
                lower.as_str(),
                "auto" | "1" | "0" | "true" | "false" | "on" | "off" | "yes" | "no"
            )
        {
            return Err(format!(
                "Unsupported tailscale_web_access '{raw_ts_web}'. Expected auto, 1, or 0."
            ));
        }
    }

    let validated_launcher_url = if let Some(url_val) = src.get("luci_launcher_url") {
        let raw_url = url_val.as_str().ok_or_else(|| {
            "Invalid luci_launcher_url: expected an http:// or https:// URL string.".to_string()
        })?;
        Some(crate::store::validate_luci_launcher_url(raw_url)?)
    } else {
        None
    };

    if let Some(raw_ent_mode) = src.get("entware_dns_mode").and_then(Value::as_str) {
        let lower = raw_ent_mode.trim().to_ascii_lowercase();
        if !lower.is_empty() && !matches!(lower.as_str(), "redirect" | "override") {
            return Err(format!(
                "Unsupported entware_dns_mode '{raw_ent_mode}'. Expected redirect or override."
            ));
        }
    }
    let parsed_entware_dns_port = if let Some(port_val) = src.get("entware_dns_port") {
        let parsed = match port_val {
            Value::Number(n) => n.as_u64().and_then(|v| u16::try_from(v).ok()),
            Value::String(s) => {
                let t = s.trim();
                if t.is_empty() {
                    Some(1053)
                } else {
                    t.parse::<u16>().ok()
                }
            }
            _ => None,
        };
        match parsed {
            Some(p) if p >= 1 => Some(p),
            _ => {
                return Err(
                    "Invalid entware_dns_port: expected an integer in range 1..=65535.".to_string(),
                );
            }
        }
    } else {
        None
    };

    let parsed_stream_port = if let Some(port_val) = src.get("stream_port") {
        let parsed = match port_val {
            Value::Number(n) => n.as_u64().and_then(|v| u16::try_from(v).ok()),
            Value::String(s) => {
                let t = s.trim();
                if t.is_empty() {
                    Some(8090)
                } else {
                    t.parse::<u16>().ok()
                }
            }
            _ => None,
        };
        match parsed {
            Some(p) if p >= 1 => Some(p),
            _ => {
                return Err(
                    "Invalid stream_port: expected an integer in range 1..=65535.".to_string(),
                );
            }
        }
    } else {
        None
    };

    // The UI writes `disable_quic` as the off/tunneled/all enum while the store keeps
    // a boolean flag plus `disable_quic_mode`: map the enum instead of failing the whole
    // settings schema, and reject unknown values naming the offending field.
    let quic_pair = match src.get("disable_quic") {
        None | Some(Value::Bool(_)) => None,
        Some(Value::String(s)) => {
            let Some(pair) = crate::store::disable_quic_pair_from_raw(s) else {
                return Err(format!(
                    "Unsupported disable_quic '{s}'. Expected off, tunneled, or all."
                ));
            };
            Some(pair)
        }
        Some(_) => {
            return Err(
                "Invalid disable_quic: expected off, tunneled, all, or a boolean.".to_string(),
            );
        }
    };
    if let Some(mode_val) = src.get("disable_quic_mode")
        && !mode_val.is_string()
    {
        return Err(
            "Invalid disable_quic_mode: expected a string (off, tunneled, or all).".to_string(),
        );
    }

    let mut cur_json = serde_json::to_value(current).map_err(|e| e.to_string())?;
    let sent_ipv6_mode = src.contains_key("ipv6_mode");
    let sent_enable_ipv6 = src.contains_key("enable_ipv6");
    if let Some(dst) = cur_json.as_object_mut() {
        const BLOCKED_SETTINGS_KEYS: &[&str] = &[
            "admin_pass_hash",
            "admin_pass_salt",
            "session_secret",
            "panel_auth_enabled",
            "panel_auth_mode",
            "core_bin_path",
            "core_config_path",
            "agent_api_token",
            "clash_api_secret",
            "server_subscription_token",
        ];
        for (k, v) in src {
            if k == "new_password" {
                if let Some(pw) = v.as_str().filter(|s| !s.trim().is_empty()) {
                    let salt = crypto_gen::generate_hex(8);
                    let hash = crypto_gen::hash_password(pw.trim(), &salt);
                    dst.insert("admin_pass_salt".to_string(), json!(salt));
                    dst.insert("admin_pass_hash".to_string(), json!(hash));
                }
            } else if k == "luci_launcher_url" {
                if let Some(url) = &validated_launcher_url {
                    dst.insert("luci_launcher_url".to_string(), json!(url));
                }
            } else if k == "entware_dns_port" {
                if let Some(p) = parsed_entware_dns_port {
                    dst.insert("entware_dns_port".to_string(), json!(p));
                }
            } else if k == "stream_port" {
                if let Some(p) = parsed_stream_port {
                    dst.insert("stream_port".to_string(), json!(p));
                }
            } else if k == "disable_quic" && quic_pair.is_some() {
                // Normalized after the merge: the explicit enum wins over a stale mode.
                continue;
            } else if BLOCKED_SETTINGS_KEYS.contains(&k.as_str())
                || (k == "ai_doctor_api_key"
                    && v.as_str().is_some_and(|s| s.trim() == "[REDACTED]"))
            {
                continue;
            } else if matches!(
                k.as_str(),
                "ai_adaptive_intervals_enabled"
                    | "ai_anomaly_detection_enabled"
                    | "ai_reload_dedup_enabled"
                    | "ai_metrics_enabled"
                    | "ai_smart_cooldowns_enabled"
                    | "ai_config_validation_enabled"
                    | "ai_graceful_degradation_enabled"
                    | "ai_persistent_smart_detect"
                    | "ai_proxy_health_enabled"
                    | "ai_dns_continuous_enabled"
                    | "enable_ai_doctor"
                    | "enable_rag"
                    | "honeypot_enabled"
                    | "enable_badwan_interface_monitoring"
                    | "wan_failover_enabled"
                    | "adaptive_probes_enabled"
                    | "tailscale_enabled"
                    | "download_all_presets"
                    | "luci_launcher_auto_open"
                    | "smart_queue"
                    | "qos_cake_diffserv"
                    | "priority_desync_degradation_failover"
                    | "stream_enabled"
                    | "torrserver_direct_enabled"
                    | "dns_reverse_mapping"
            ) && v.is_string()
            {
                let parsed = matches!(
                    v.as_str()
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase()
                        .as_str(),
                    "1" | "true" | "yes" | "on"
                );
                dst.insert(k.clone(), json!(parsed));
            } else if matches!(
                k.as_str(),
                "qos_inbound_limit_kbps" | "sqm_download_kbps" | "sqm_upload_kbps"
            ) {
                let parsed = match v {
                    Value::Number(n) => n.as_u64().and_then(|u| u32::try_from(u).ok()),
                    Value::String(s) => {
                        let t = s.trim();
                        if t.is_empty() {
                            Some(0)
                        } else {
                            t.parse::<u32>().ok()
                        }
                    }
                    _ => None,
                };
                match parsed {
                    Some(n) => {
                        dst.insert(k.clone(), json!(n));
                    }
                    None => {
                        return Err(format!("Invalid {k}: expected a non-negative integer."));
                    }
                }
            } else {
                dst.insert(k.clone(), v.clone());
            }
        }
        if let Some((flag, mode)) = quic_pair {
            dst.insert("disable_quic".to_string(), json!(flag));
            let eff_mode = match mode {
                Some(m) => m.to_string(),
                None => {
                    let cur = dst
                        .get("disable_quic_mode")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    crate::store::disable_quic_effective_mode(cur)
                }
            };
            dst.insert("disable_quic_mode".to_string(), json!(eff_mode));
        }
    }
    let mut updated: crate::store::GlobalSettings =
        serde_json::from_value(cur_json).map_err(|_| "invalid settings schema".to_string())?;
    updated.ui_mode = crate::store::normalize_ui_mode(&updated.ui_mode);
    updated.log_level = crate::store::normalize_core_log_level(&updated.log_level).to_string();
    updated.component_update_channel =
        crate::updater::normalize_update_channel(&updated.component_update_channel).to_string();
    updated.safe_update_confirm_mins =
        crate::store::normalize_safe_update_confirm_mins(updated.safe_update_confirm_mins);
    updated.ipv6_mode = crate::store::normalize_ipv6_mode(&updated.ipv6_mode);
    if sent_enable_ipv6 && !sent_ipv6_mode {
        updated.ipv6_mode = if updated.enable_ipv6 {
            "dual_stack".to_string()
        } else {
            "off".to_string()
        };
    } else if sent_ipv6_mode {
        updated.enable_ipv6 = updated.ipv6_mode == "dual_stack";
    }
    updated.dns_strategy = crate::store::normalize_dns_strategy(&updated.dns_strategy);
    updated.self_heal_mode =
        crate::store::normalize_self_heal_mode(&updated.self_heal_mode).to_string();
    updated.tailscale_web_access = crate::store::normalize_auto_mode(&updated.tailscale_web_access);
    updated.entware_dns_mode =
        ubus_bridge::normalize_entware_dns_mode(&updated.entware_dns_mode).to_string();
    if updated.entware_dns_port == 0 {
        updated.entware_dns_port = 1053;
    }
    if updated.stream_port == 0 {
        updated.stream_port = 8090;
    }
    updated.subscription_engine = "core".to_string();
    updated.cache_path = crate::store::sanitize_cache_path(&updated.cache_path);
    updated.fakeip_inet4_range = if updated.fakeip_inet4_range.trim().is_empty() {
        "198.18.0.0/15".to_string()
    } else {
        updated.fakeip_inet4_range.trim().to_string()
    };
    updated.fakeip_inet6_range = if updated.fakeip_inet6_range.trim().is_empty() {
        crate::store::DEFAULT_FAKEIP_V6.to_string()
    } else {
        updated.fakeip_inet6_range.trim().to_string()
    };
    updated.tun_inet4 = if updated.tun_inet4.trim().is_empty() {
        "172.19.0.1/30".to_string()
    } else {
        updated.tun_inet4.trim().to_string()
    };
    updated.tun_inet6 = updated.tun_inet6.trim().to_string();

    let is_v4_cidr = |s: &str| s.contains('/') && crate::store::parse_ipv4_cidr(s).is_some();
    let is_v6_cidr = |s: &str| s.contains('/') && crate::store::parse_ipv6_cidr(s).is_some();
    if !is_v4_cidr(&updated.fakeip_inet4_range) {
        return Err(format!(
            "Invalid fakeip_inet4_range '{}'",
            updated.fakeip_inet4_range
        ));
    }
    if !is_v6_cidr(&updated.fakeip_inet6_range) {
        return Err(format!(
            "Invalid fakeip_inet6_range '{}'",
            updated.fakeip_inet6_range
        ));
    }
    if !is_v4_cidr(&updated.tun_inet4) {
        return Err(format!("Invalid tun_inet4 '{}'", updated.tun_inet4));
    }
    if !updated.tun_inet6.is_empty() && !is_v6_cidr(&updated.tun_inet6) {
        return Err(format!("Invalid tun_inet6 '{}'", updated.tun_inet6));
    }
    if crate::store::cidrs_overlap(&updated.tun_inet4, &updated.fakeip_inet4_range) {
        return Err(format!(
            "TUN IPv4 CIDR '{}' overlaps FakeIPv4 range '{}'",
            updated.tun_inet4, updated.fakeip_inet4_range
        ));
    }
    if !updated.tun_inet6.is_empty()
        && crate::store::cidrs_overlap(&updated.tun_inet6, &updated.fakeip_inet6_range)
    {
        return Err(format!(
            "TUN IPv6 CIDR '{}' overlaps FakeIPv6 range '{}'",
            updated.tun_inet6, updated.fakeip_inet6_range
        ));
    }
    Ok(updated)
}

pub(super) fn apply_section_save_payload(
    existing: Option<&RoutingSection>,
    body: &[u8],
) -> Result<RoutingSection, String> {
    let raw_val: Value = serde_json::from_slice(body).map_err(|_| "invalid section".to_string())?;
    let obj = raw_val.as_object();
    let has_ipv6_support_key = obj.is_some_and(|o| o.contains_key("ipv6_support"));
    let has_active_selected_tag_key = obj.is_some_and(|o| o.contains_key("active_selected_tag"));
    let has_balancer_settings_key = obj.is_some_and(|o| o.contains_key("balancer_settings"));
    let has_mode_overrides_key = obj.is_some_and(|o| o.contains_key("mode_overrides"));
    let mut sec: RoutingSection =
        serde_json::from_value(raw_val).map_err(|_| "invalid section".to_string())?;
    if !has_active_selected_tag_key && let Some(prev) = existing {
        sec.active_selected_tag = prev.active_selected_tag.clone();
    }
    if !has_balancer_settings_key && let Some(prev) = existing {
        sec.balancer_settings = prev.balancer_settings.clone();
    }
    if !has_mode_overrides_key && let Some(prev) = existing {
        sec.mode_overrides = prev.mode_overrides.clone();
    } else {
        sec.mode_overrides = crate::store::normalize_section_mode_overrides(sec.mode_overrides);
    }
    if !has_ipv6_support_key && let Some(prev) = existing {
        sec.ipv6_support = prev.ipv6_support.clone();
    } else {
        let lower = sec.ipv6_support.trim().to_ascii_lowercase();
        if !lower.is_empty()
            && lower != "auto"
            && !matches!(
                lower.as_str(),
                "0" | "1" | "true" | "false" | "yes" | "no" | "on" | "off"
            )
        {
            return Err(format!(
                "Invalid ipv6_support '{}' (expected auto, 0, or 1)",
                sec.ipv6_support
            ));
        }
        sec.ipv6_support = lower;
    }
    Ok(sec)
}

#[cfg(feature = "tg-bot")]
pub(super) fn prepare_telegram_save_config(
    prev: &TgBotConfig,
    body: &[u8],
) -> Result<TgBotConfig, String> {
    let mut tg = serde_json::from_slice::<TgBotConfig>(body)
        .map_err(|_| "invalid telegram config".to_string())?;
    if (!tg.quiet_hours_start.trim().is_empty() || tg.quiet_hours_enabled)
        && tg_bot::parse_hhmm(&tg.quiet_hours_start).is_none()
    {
        return Err("invalid quiet_hours_start (expected HH:MM)".to_string());
    }
    if (!tg.quiet_hours_end.trim().is_empty() || tg.quiet_hours_enabled)
        && tg_bot::parse_hhmm(&tg.quiet_hours_end).is_none()
    {
        return Err("invalid quiet_hours_end (expected HH:MM)".to_string());
    }
    tg.fallback_socks =
        tg_bot::validate_fallback_socks(&tg.fallback_socks).map_err(str::to_string)?;
    tg.admin_ids = crate::store::dedup_admin_ids(tg.admin_ids);
    if tg.bot_token.trim() == "[REDACTED]" {
        tg.bot_token = prev.bot_token.clone();
    }
    if tg.webhook_secret.trim() == "[REDACTED]" {
        tg.webhook_secret = prev.webhook_secret.clone();
    }
    for mr in &mut tg.managed_routers {
        if mr.api_token.trim() == "[REDACTED]" {
            let preserved = prev
                .managed_routers
                .iter()
                .find(|old| {
                    (!mr.id.trim().is_empty() && old.id == mr.id)
                        || (!mr.url.trim().is_empty()
                            && old.url.trim().eq_ignore_ascii_case(mr.url.trim()))
                })
                .map(|old| old.api_token.clone())
                .unwrap_or_default();
            mr.api_token = preserved;
        }
    }
    Ok(tg)
}

#[cfg(feature = "parental")]
pub(super) fn apply_guest_mode_save_payload(
    current: &GuestModeConfig,
    body: &[u8],
) -> Result<GuestModeConfig, String> {
    let raw_val: Value =
        serde_json::from_slice(body).map_err(|_| "invalid guest mode config".to_string())?;
    let Some(src) = raw_val.as_object() else {
        return Err("invalid guest mode config".to_string());
    };
    let mut cur_json =
        serde_json::to_value(current).map_err(|_| "invalid guest mode config".to_string())?;
    if let Some(dst) = cur_json.as_object_mut() {
        for (k, v) in src {
            if k == "allow_proxy"
                && let Some(s) = v.as_str()
            {
                let lower = s.trim().to_ascii_lowercase();
                match lower.as_str() {
                    "1" | "true" | "yes" | "on" => {
                        dst.insert(k.clone(), json!(true));
                    }
                    "0" | "false" | "no" | "off" => {
                        dst.insert(k.clone(), json!(false));
                    }
                    _ => return Err(format!("invalid allow_proxy value '{s}'")),
                }
            } else {
                dst.insert(k.clone(), v.clone());
            }
        }
    }
    let mut gm: GuestModeConfig =
        serde_json::from_value(cur_json).map_err(|_| "invalid guest mode config".to_string())?;
    let norm_mode = gm.mode.trim().to_ascii_lowercase();
    gm.mode = if norm_mode.is_empty() {
        "selected".to_string()
    } else if matches!(norm_mode.as_str(), "selected" | "inverted") {
        norm_mode
    } else {
        return Err(format!("unsupported guest mode '{}'", gm.mode));
    };
    gm.guest_devices = gm
        .guest_devices
        .into_iter()
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .collect();
    gm.trusted_devices = gm
        .trusted_devices
        .into_iter()
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .collect();
    Ok(gm)
}

pub(super) fn validate_source_proxy_links(proxy_links: &[String]) -> Result<(), String> {
    for raw in proxy_links {
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("vpn://") {
                config_gen::diagnose_amnezia_vpn_uri(trimmed)
                    .map_err(|msg| format!("Invalid Amnezia vpn:// URI: {msg}"))?;
            }
        }
    }
    Ok(())
}

pub(super) fn preserve_redacted_amnezia_fields(
    src: &mut OutboundSource,
    prev: Option<&OutboundSource>,
) {
    let Some(old) = prev else {
        return;
    };
    if src.amnezia_premium_key.trim() == "[REDACTED]" {
        src.amnezia_premium_key = old.amnezia_premium_key.clone();
    }
    if src.amnezia_premium_public_key.trim() == "[REDACTED]" {
        src.amnezia_premium_public_key = old.amnezia_premium_public_key.clone();
    }
    if src.amnezia_wg_privkey.trim().is_empty() || src.amnezia_wg_privkey.trim() == "[REDACTED]" {
        src.amnezia_wg_privkey = old.amnezia_wg_privkey.clone();
    }
    if src.amnezia_xray_uuid.trim().is_empty() || src.amnezia_xray_uuid.trim() == "[REDACTED]" {
        src.amnezia_xray_uuid = old.amnezia_xray_uuid.clone();
    }
    if src.amnezia_device_uuid.trim().is_empty() || src.amnezia_device_uuid.trim() == "[REDACTED]" {
        src.amnezia_device_uuid = old.amnezia_device_uuid.clone();
    }
}

#[inline(never)]
pub(super) fn sync_uci_snapshot_after_rollback(committed: &RouterStoreData) {
    let prev_sections = Value::Object(ubus_bridge::get_json_sections_snapshot());
    if let Value::Object(map) =
        crate::store::sync_store_to_json_sections(committed, Some(&prev_sections))
    {
        ubus_bridge::set_json_sections_snapshot(map);
    }
    ubus_bridge::sync_section_cache(committed);
}

#[inline(never)]
pub(super) fn apply_reload_after_rollback_boxed(
    core: &Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
    Box::pin(core.apply_or_reload())
}

#[inline(never)]
pub(super) fn rollback_config_history_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    body: &'a [u8],
    hist_dir: Option<std::path::PathBuf>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (u16, Value)> + Send + 'a>> {
    Box::pin(async move {
        let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
        let target = val.get("target").and_then(Value::as_str).unwrap_or("");
        let id = val.get("id").and_then(Value::as_str).unwrap_or("");
        let mode = val.get("mode").and_then(Value::as_str).unwrap_or("before");
        let is_lkg = target.eq_ignore_ascii_case("lkg");
        #[cfg(feature = "config-history")]
        let dir_buf = hist_dir.clone().unwrap_or_else(config_history::history_dir);

        #[cfg_attr(not(feature = "config-history"), allow(unused_mut))]
        let mut target_was_working = is_lkg;
        let restored: Box<RouterStoreData> = if is_lkg {
            match transaction::load_known_good_boxed(&state.lkg_path) {
                Ok(mut d) => {
                    let cur_guard = state.data.read().await;
                    #[cfg(feature = "config-history")]
                    config_history::preserve_live_cached_nodes(&mut d, Some(&cur_guard));
                    #[cfg(not(feature = "config-history"))]
                    for src in &mut d.outbound_sources {
                        if let Some(cur_src) =
                            cur_guard.outbound_sources.iter().find(|s| s.id == src.id)
                            && !cur_src.cached_nodes.is_empty()
                        {
                            src.cached_nodes = cur_src.cached_nodes.clone();
                        }
                    }
                    d
                }
                Err(e) => {
                    return (
                        400,
                        json!({
                            "ok": false,
                            "success": false,
                            "error": format!("Не удалось загрузить LKG-снимок: {e}")
                        }),
                    );
                }
            }
        } else {
            #[cfg(not(feature = "config-history"))]
            {
                let _ = (id, mode, &hist_dir);
                return (
                    501,
                    json!({
                        "ok": false,
                        "success": false,
                        "error": "Feature requires tachyon full edition",
                        "requires_full": true,
                        "edition": crate::store::TACHYON_EDITION,
                    }),
                );
            }
            #[cfg(feature = "config-history")]
            {
                if mode.eq_ignore_ascii_case("after") {
                    target_was_working = config_history::list_revisions_in(&dir_buf)
                        .into_iter()
                        .find(|r| r.id == id)
                        .is_some_and(|r| r.status == "working");
                }
                let cur_guard = state.data.read().await;
                let loaded = match hist_dir.as_deref() {
                    Some(dir) => {
                        config_history::load_revision_store_in(dir, id, mode, Some(&cur_guard))
                    }
                    None => config_history::load_revision_store(id, mode, Some(&cur_guard)),
                };
                match loaded {
                    Ok(d) => d,
                    Err(e) => {
                        return (
                            400,
                            json!({
                                "ok": false,
                                "success": false,
                                "error": e.to_string()
                            }),
                        );
                    }
                }
            }
        };

        let prev_active_id = { state.live.read().await.active_revision_id.clone() };
        if let Err(e) = transaction::commit_transaction_boxed_in_history_dir(
            state, restored, "rollback", hist_dir,
        )
        .await
        {
            return (
                400,
                json!({
                    "ok": false,
                    "success": false,
                    "error": e.to_string()
                }),
            );
        }

        {
            let committed = state.data.read().await;
            sync_uci_snapshot_after_rollback(&committed);
        }
        let reload_ok = if core.is_manually_stopped() {
            true
        } else {
            apply_reload_after_rollback_boxed(core).await.is_ok()
        };

        if target_was_working && reload_ok {
            let rb_rev_id = {
                let mut live = state.live.write().await;
                live.lkg_observing = false;
                live.lkg_remaining_secs = 0;
                live.last_auto_rollback_reason.clear();
                live.last_auto_rollback_ts = 0;
                live.active_revision_id.clone()
            };
            #[cfg(feature = "config-history")]
            if !rb_rev_id.trim().is_empty() && rb_rev_id != prev_active_id {
                let _ = config_history::mark_revision_status_in(
                    &dir_buf,
                    Some(rb_rev_id.as_str()),
                    "working",
                    "Восстановлен рабочий конфиг",
                );
            }
            #[cfg(not(feature = "config-history"))]
            let _ = (&rb_rev_id, &prev_active_id);
        }

        if reload_ok {
            (
                200,
                json!({
                    "ok": true,
                    "success": true,
                    "reload_ok": true,
                    "restored_id": if is_lkg { "lkg" } else { id },
                    "lkg": is_lkg,
                }),
            )
        } else {
            (
                500,
                json!({
                    "ok": false,
                    "success": false,
                    "reload_ok": false,
                    "restored_id": if is_lkg { "lkg" } else { id },
                    "lkg": is_lkg,
                    "error": "Откат сохранён, но применение конфигурации ядром завершилось с ошибкой",
                }),
            )
        }
    })
}

#[inline(never)]
pub(super) fn device_enroll_default_name<'a>(
    state: &'a Arc<AppState>,
    requested: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = String> + Send + 'a>> {
    Box::pin(async move {
        let trimmed = requested.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
        let custom = {
            let d = state.data.read().await;
            discovery_router_name(&d)
        };
        custom.unwrap_or_else(sys_info::read_router_model)
    })
}

#[inline(never)]
pub(super) fn apply_and_reload_device_profile_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    profile: &'a Value,
    source_label: Option<&'a str>,
) -> std::pin::Pin<
    Box<
        dyn std::future::Future<Output = anyhow::Result<device_enroll::AppliedProfileSummary>>
            + Send
            + 'a,
    >,
> {
    Box::pin(async move {
        let mut candidate = Box::new(state.data.read().await.clone());
        let summary =
            device_enroll::apply_router_device_profile(&mut candidate, profile, source_label)?;
        let _plan =
            transaction::commit_transaction_with_source(state, *candidate, "device_enroll").await?;
        {
            let committed = state.data.read().await.clone();
            ubus_bridge::sync_from_store_to_json_and_cache(&committed);
        }
        if !core.is_manually_stopped() {
            core.apply_or_reload().await?;
        }
        Ok(summary)
    })
}

#[inline(never)]
pub(super) fn device_enroll_start_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    body: &'a [u8],
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (u16, Value)> + Send + 'a>> {
    Box::pin(async move {
        let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
        let raw_invite = val
            .get("invite_uri")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let raw_panel = val
            .get("panel_url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let raw_name = val.get("device_name").and_then(Value::as_str).unwrap_or("");
        let device_name = device_enroll_default_name(state, raw_name).await;

        let (panel_url, invite_token, pinned_pub, pinned_fp, pinned_bot) = if !raw_invite.is_empty()
        {
            if raw_invite.starts_with("tachyon://invite/")
                || raw_invite.starts_with("tachyon://invite?")
                || raw_invite.starts_with("tachyon://enroll/")
                || raw_invite.starts_with("tachyon://enroll?")
            {
                match device_enroll::parse_enrollment_uri(raw_invite) {
                    Ok(parsed) => (
                        parsed.panel_url,
                        (!parsed.token.is_empty()).then_some(parsed.token),
                        (!parsed.panel_pub_key.is_empty()).then_some(parsed.panel_pub_key),
                        (!parsed.panel_fp.is_empty()).then_some(parsed.panel_fp),
                        (!parsed.bot_username.is_empty()).then_some(parsed.bot_username),
                    ),
                    Err(e) => {
                        return (400, json!({"ok": false, "error": e.to_string()}));
                    }
                }
            } else if raw_invite.starts_with("https://") || raw_invite.starts_with("http://") {
                (raw_invite.to_string(), None, None, None, None)
            } else {
                return (
                    400,
                    json!({
                        "ok": false,
                        "error": "Ожидается ссылка tachyon://invite/..., tachyon://enroll/... или URL панели"
                    }),
                );
            }
        } else if !raw_panel.is_empty() {
            (raw_panel.to_string(), None, None, None, None)
        } else {
            return (
                400,
                json!({"ok": false, "error": "Укажите panel_url или invite_uri"}),
            );
        };

        let auth_path = device_enroll::resolve_device_auth_path(state);
        let mut enroll_state = device_enroll::load_device_auth_state_readonly(&auth_path);
        match device_enroll::start_online_enrollment(
            core,
            &mut enroll_state,
            &panel_url,
            invite_token.as_deref(),
            pinned_pub.as_deref(),
            pinned_fp.as_deref(),
            pinned_bot.as_deref(),
            &device_name,
        )
        .await
        {
            Ok(started) => {
                if let Err(e) =
                    device_enroll::save_device_auth_state_if_changed(&auth_path, &enroll_state)
                {
                    return (500, json!({"ok": false, "error": e.to_string()}));
                }
                (
                    200,
                    json!({
                        "ok": true,
                        "request_id": started.request_id,
                        "user_code": device_enroll::format_user_code(&started.user_code),
                        "deep_link_tg": started.tg_deep_link,
                        "panel_fp": enroll_state.panel_fp,
                        "panel_pub_key": enroll_state.panel_pub_key,
                        "bot_username": enroll_state.bot_username,
                        "expires_at": started.expires_at,
                    }),
                )
            }
            Err(e) => (400, json!({"ok": false, "error": e.to_string()})),
        }
    })
}

#[inline(never)]
pub(super) fn device_enroll_poll_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (u16, Value)> + Send + 'a>> {
    Box::pin(async move {
        let auth_path = device_enroll::resolve_device_auth_path(state);
        let mut enroll_state = device_enroll::load_device_auth_state_readonly(&auth_path);
        let prev_snapshot = serde_json::to_vec(&enroll_state).unwrap_or_default();

        let poll_res = device_enroll::poll_online_enrollment(core, &mut enroll_state).await;
        match poll_res {
            Ok(device_enroll::EnrollPollOutcome::Pending { status }) => (
                200,
                json!({"ok": true, "status": status, "enrolled": false}),
            ),
            Ok(device_enroll::EnrollPollOutcome::Completed {
                device_id,
                sub_id,
                delivery_mode,
                panel_fp,
                ..
            }) => {
                if let Err(e) =
                    device_enroll::save_device_auth_state_if_changed(&auth_path, &enroll_state)
                {
                    return (500, json!({"ok": false, "error": e.to_string()}));
                }
                let now = unix_now_secs();
                let mut applied_summary: Option<device_enroll::AppliedProfileSummary> = None;
                match device_enroll::fetch_device_profile(core, &enroll_state, now).await {
                    Ok(device_enroll::DeviceProfileFetchOutcome::Updated { bundle, opened }) => {
                        let remark = (!bundle.header.sub_remark.trim().is_empty())
                            .then_some(bundle.header.sub_remark.as_str());
                        match apply_and_reload_device_profile_boxed(
                            state,
                            core,
                            &opened.payload,
                            remark,
                        )
                        .await
                        {
                            Ok(summary) => {
                                enroll_state.installed_version = opened.header.profile_version;
                                enroll_state.last_sync_at = now;
                                enroll_state.last_sync_channel = "https".to_string();
                                enroll_state.last_error.clear();
                                let _ = device_enroll::save_device_auth_state_if_changed(
                                    &auth_path,
                                    &enroll_state,
                                );
                                let _ = device_enroll::send_device_ack(
                                    core,
                                    &enroll_state,
                                    enroll_state.installed_version,
                                    "https",
                                    unix_now_secs(),
                                )
                                .await;
                                applied_summary = Some(summary);
                            }
                            Err(e) => {
                                enroll_state.last_error = e.to_string();
                                let _ = device_enroll::save_device_auth_state_if_changed(
                                    &auth_path,
                                    &enroll_state,
                                );
                                return (500, json!({"ok": false, "error": e.to_string()}));
                            }
                        }
                    }
                    Ok(device_enroll::DeviceProfileFetchOutcome::UpToDate) => {}
                    Err(e) => {
                        enroll_state.last_error = e.to_string();
                        let _ = device_enroll::save_device_auth_state_if_changed(
                            &auth_path,
                            &enroll_state,
                        );
                        return (502, json!({"ok": false, "error": e.to_string()}));
                    }
                }
                (
                    200,
                    json!({
                        "ok": true,
                        "status": "completed",
                        "enrolled": true,
                        "device_id": device_id,
                        "sub_id": sub_id,
                        "delivery_mode": delivery_mode,
                        "panel_fp": panel_fp,
                        "installed_version": enroll_state.installed_version,
                        "applied": applied_summary,
                    }),
                )
            }
            Err(e) => {
                let next_snapshot = serde_json::to_vec(&enroll_state).unwrap_or_default();
                if next_snapshot != prev_snapshot {
                    let _ =
                        device_enroll::save_device_auth_state_if_changed(&auth_path, &enroll_state);
                }
                (400, json!({"ok": false, "error": e.to_string()}))
            }
        }
    })
}

#[inline(never)]
pub(super) fn device_enroll_sync_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (u16, Value)> + Send + 'a>> {
    Box::pin(async move {
        let auth_path = device_enroll::resolve_device_auth_path(state);
        let mut enroll_state = device_enroll::load_device_auth_state_readonly(&auth_path);
        if !enroll_state.is_enrolled() {
            return (
                400,
                json!({"ok": false, "error": "Устройство ещё не привязано"}),
            );
        }
        let now = unix_now_secs();
        match device_enroll::fetch_device_profile(core, &enroll_state, now).await {
            Ok(device_enroll::DeviceProfileFetchOutcome::UpToDate) => (
                200,
                json!({
                    "ok": true,
                    "up_to_date": true,
                    "installed_version": enroll_state.installed_version,
                }),
            ),
            Ok(device_enroll::DeviceProfileFetchOutcome::Updated { bundle, opened }) => {
                let remark = (!bundle.header.sub_remark.trim().is_empty())
                    .then_some(bundle.header.sub_remark.as_str());
                match apply_and_reload_device_profile_boxed(state, core, &opened.payload, remark)
                    .await
                {
                    Ok(summary) => {
                        enroll_state.installed_version = opened.header.profile_version;
                        enroll_state.last_sync_at = now;
                        enroll_state.last_sync_channel = "https".to_string();
                        enroll_state.last_error.clear();
                        if let Err(e) = device_enroll::save_device_auth_state_if_changed(
                            &auth_path,
                            &enroll_state,
                        ) {
                            return (500, json!({"ok": false, "error": e.to_string()}));
                        }
                        let ack_ok = device_enroll::send_device_ack(
                            core,
                            &enroll_state,
                            enroll_state.installed_version,
                            "https",
                            unix_now_secs(),
                        )
                        .await
                        .is_ok();
                        (
                            200,
                            json!({
                                "ok": true,
                                "up_to_date": false,
                                "installed_version": enroll_state.installed_version,
                                "ack_sent": ack_ok,
                                "applied": summary,
                            }),
                        )
                    }
                    Err(e) => {
                        enroll_state.last_error = e.to_string();
                        let _ = device_enroll::save_device_auth_state_if_changed(
                            &auth_path,
                            &enroll_state,
                        );
                        (500, json!({"ok": false, "error": e.to_string()}))
                    }
                }
            }
            Err(e) => {
                enroll_state.last_error = e.to_string();
                let _ = device_enroll::save_device_auth_state_if_changed(&auth_path, &enroll_state);
                (502, json!({"ok": false, "error": e.to_string()}))
            }
        }
    })
}

#[inline(never)]
pub(super) fn device_enroll_offline_request_boxed<'a>(
    state: &'a Arc<AppState>,
    body: &'a [u8],
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (u16, Value)> + Send + 'a>> {
    Box::pin(async move {
        let val = serde_json::from_slice::<Value>(body).unwrap_or_else(|_| json!({}));
        let raw_name = val.get("device_name").and_then(Value::as_str).unwrap_or("");
        let device_name = device_enroll_default_name(state, raw_name).await;

        let auth_path = device_enroll::resolve_device_auth_path(state);
        let mut enroll_state = device_enroll::load_device_auth_state_readonly(&auth_path);
        let raw_invite = val
            .get("invite_uri")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if !raw_invite.is_empty() {
            match device_enroll::parse_enrollment_uri(raw_invite) {
                Ok(parsed) => {
                    if !parsed.panel_pub_key.is_empty() && !parsed.panel_fp.is_empty() {
                        enroll_state.panel_pub_key = parsed.panel_pub_key;
                        enroll_state.panel_fp = parsed.panel_fp;
                    }
                    if !parsed.panel_url.is_empty() {
                        enroll_state.panel_url = parsed.panel_url;
                    }
                    if !parsed.bot_username.is_empty() {
                        enroll_state.bot_username = parsed.bot_username;
                    }
                }
                Err(e) => {
                    return (400, json!({"ok": false, "error": e.to_string()}));
                }
            }
        }

        let now = unix_now_secs();
        match device_enroll::build_offline_enroll_request(&mut enroll_state, &device_name, now) {
            Ok(artifact) => {
                if let Err(e) =
                    device_enroll::save_device_auth_state_if_changed(&auth_path, &enroll_state)
                {
                    return (500, json!({"ok": false, "error": e.to_string()}));
                }
                (
                    200,
                    json!({
                        "ok": true,
                        "request_id": artifact.request_id,
                        "user_code": artifact.user_code,
                        "request_uri": artifact.request_uri,
                        "request_json": artifact.request_json,
                        "sign_pub_b64": artifact.sign_pub_b64,
                        "enc_pub_b64": artifact.enc_pub_b64,
                        "expires_at": artifact.expires_at,
                    }),
                )
            }
            Err(e) => (500, json!({"ok": false, "error": e.to_string()})),
        }
    })
}

#[inline(never)]
pub(super) fn device_enroll_import_bundle_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    body: &'a [u8],
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (u16, Value)> + Send + 'a>> {
    Box::pin(async move {
        let val = match serde_json::from_slice::<Value>(body) {
            Ok(v) => v,
            Err(e) => {
                return (
                    400,
                    json!({"ok": false, "error": format!("invalid json: {e}")}),
                );
            }
        };
        let bundle_val = match val.get("bundle") {
            Some(Value::String(s)) => match serde_json::from_str::<Value>(s.trim()) {
                Ok(parsed) => parsed,
                Err(e) => {
                    return (
                        400,
                        json!({"ok": false, "error": format!("invalid bundle JSON string: {e}")}),
                    );
                }
            },
            Some(other) => other.clone(),
            None => {
                return (400, json!({"ok": false, "error": "missing bundle payload"}));
            }
        };
        let bundle: device_enroll::TachyonEncryptedBundle = match serde_json::from_value(bundle_val)
        {
            Ok(b) => b,
            Err(e) => {
                return (
                    400,
                    json!({"ok": false, "error": format!("malformed bundle structure: {e}"), "reason": "invalid_format"}),
                );
            }
        };

        let auth_path = device_enroll::resolve_device_auth_path(state);
        let mut enroll_state = device_enroll::load_device_auth_state_readonly(&auth_path);

        let req_fp = val
            .get("expected_panel_fp")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let expected_fp = match req_fp {
            Some(fp) => {
                if !enroll_state.panel_fp.trim().is_empty()
                    && !crypto_gen::constant_time_eq(&enroll_state.panel_fp, &fp)
                {
                    return (
                        400,
                        json!({
                            "ok": false,
                            "error": "Отпечаток панели не совпадает с ранее закреплённым ключом",
                            "reason": "untrusted_panel_fingerprint"
                        }),
                    );
                }
                fp
            }
            None if !enroll_state.panel_fp.trim().is_empty() => enroll_state.panel_fp.clone(),
            None => {
                return (
                    400,
                    json!({
                        "ok": false,
                        "error": "Укажите ожидаемый отпечаток панели (expected_panel_fp)",
                        "reason": "untrusted_panel_fingerprint"
                    }),
                );
            }
        };

        let trusted_pub = val
            .get("trusted_panel_pub_key")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(|| enroll_state.panel_pub_key.clone());

        let x_priv_bytes = match device_enroll::decode_b64_url_or_std(
            &enroll_state.x25519_private_b64,
        )
        .ok()
        .and_then(|v| <[u8; 32]>::try_from(v).ok())
        {
            Some(b) if b.iter().any(|&x| x != 0) => b,
            _ => {
                return (
                    400,
                    json!({"ok": false, "error": "Локальные ключи устройства не инициализированы: сначала создайте офлайн-запрос"}),
                );
            }
        };

        let expected_nonce = if bundle.header.kind == "offline_enroll_response"
            && !enroll_state.pending_nonce_b64.trim().is_empty()
        {
            Some(enroll_state.pending_nonce_b64.as_str())
        } else {
            None
        };

        let now = unix_now_secs();
        let opened = match device_enroll::open_encrypted_bundle(
            &bundle,
            &x_priv_bytes,
            &enroll_state.sign_pub_b64,
            &trusted_pub,
            &expected_fp,
            enroll_state.installed_version,
            expected_nonce,
            now,
        ) {
            Ok(ok) => ok,
            Err(reason) => {
                return (
                    400,
                    json!({
                        "ok": false,
                        "error": format!("Проверка пакета отклонена: {}", reason.as_str()),
                        "reason": reason.as_str(),
                    }),
                );
            }
        };

        let remark = (!opened.header.sub_remark.trim().is_empty())
            .then_some(opened.header.sub_remark.as_str());
        let summary = match apply_and_reload_device_profile_boxed(
            state,
            core,
            &opened.payload,
            remark,
        )
        .await
        {
            Ok(s) => s,
            Err(e) => {
                return (
                    400,
                    json!({
                        "ok": false,
                        "error": format!("Не удалось применить профиль (рабочая конфигурация сохранена): {e}"),
                    }),
                );
            }
        };

        enroll_state.device_id = opened.header.device_id.clone();
        enroll_state.sub_id = opened.header.sub_id.clone();
        if !opened.header.device_name.trim().is_empty() {
            enroll_state.device_name = opened.header.device_name.clone();
        }
        enroll_state.delivery_mode = opened.header.delivery_mode.clone();
        enroll_state.panel_pub_key = trusted_pub;
        enroll_state.panel_fp = expected_fp;
        enroll_state.installed_version = opened.header.profile_version;
        enroll_state.last_sync_at = now;
        enroll_state.last_sync_channel = "offline_file".to_string();
        enroll_state.last_error.clear();
        if opened.header.kind == "offline_enroll_response" {
            enroll_state.clear_pending();
        }

        if let Err(e) = device_enroll::save_device_auth_state_if_changed(&auth_path, &enroll_state)
        {
            return (500, json!({"ok": false, "error": e.to_string()}));
        }

        let ack_res = device_enroll::build_offline_version_ack(
            &enroll_state,
            &opened.header.device_id,
            opened.header.profile_version,
            &opened.header.bundle_id,
            now,
        );
        match ack_res {
            Ok(ack) => (
                200,
                json!({
                    "ok": true,
                    "device_id": enroll_state.device_id,
                    "sub_id": enroll_state.sub_id,
                    "installed_version": enroll_state.installed_version,
                    "bundle_id": opened.header.bundle_id,
                    "ack_uri": ack.ack_uri,
                    "ack_json": ack.ack_json,
                    "applied": summary,
                }),
            ),
            Err(e) => (500, json!({"ok": false, "error": e.to_string()})),
        }
    })
}
