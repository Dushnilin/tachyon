use super::*;
use crate::store::JsonMapExt;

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
    if let Some(raw_time) = src
        .get("scheduled_core_restart_time")
        .and_then(Value::as_str)
    {
        let trimmed = raw_time.trim();
        if !trimmed.is_empty() {
            let valid = trimmed
                .split_once(':')
                .and_then(|(h, m)| {
                    if m.contains(':') {
                        return None;
                    }
                    let hh = h.trim().parse::<u8>().ok()?;
                    let mm = m.trim().parse::<u8>().ok()?;
                    Some(hh <= 23 && mm <= 59)
                })
                .unwrap_or(false);
            if !valid {
                return Err(
                    "Invalid scheduled_core_restart_time: expected HH:MM (00:00-23:59)."
                        .to_string(),
                );
            }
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

    let mut cur_json =
        crate::store::to_json_value_via_compact(current).map_err(|e| e.to_string())?;
    let sent_ipv6_mode = src.contains_key("ipv6_mode");
    let sent_enable_ipv6 = src.contains_key("enable_ipv6");
    let sent_dns_intercept_flag = src.contains_key("dns_intercept_all");
    let sent_dns_intercept_mode = src.contains_key("dns_intercept_all_mode");
    let sent_webrtc_flag = src.contains_key("webrtc_leak_protect");
    let sent_webrtc_mode = src.contains_key("webrtc_leak_protect_mode");
    if let Some(dst) = cur_json.as_object_mut() {
        const ALLOWED_CORE_CONFIG_PATHS: &[&str] = &[
            "/etc/tachyon/tachyon.yaml",
            "/tmp/tachyon-core/tachyon.yaml",
            "/opt/etc/tachyon/tachyon.yaml",
        ];
        let core_cfg_path_override = src
            .get("core_config_path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| ALLOWED_CORE_CONFIG_PATHS.contains(s))
            .map(String::from);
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
            "yacd_secret_key",
            "server_subscription_token",
        ];
        for (k, v) in src {
            if k == "new_password" {
                continue;
            } else if k == "luci_launcher_url" {
                if let Some(url) = &validated_launcher_url {
                    dst.set_val("luci_launcher_url", json!(url));
                }
            } else if k == "entware_dns_port" {
                if let Some(p) = parsed_entware_dns_port {
                    dst.set_val("entware_dns_port", json!(p));
                }
            } else if k == "stream_port" {
                if let Some(p) = parsed_stream_port {
                    dst.set_val("stream_port", json!(p));
                }
            } else if k == "disable_quic" && quic_pair.is_some() {
                // Normalized after the merge: the explicit enum wins over a stale mode.
                continue;
            } else if BLOCKED_SETTINGS_KEYS.contains(&k.as_str())
                || (matches!(k.as_str(), "ai_doctor_api_key" | "github_token")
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
                    | "scheduled_core_restart_enabled"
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
                for &(canon, aliases) in crate::store::SETTINGS_ALIAS_PAIRS {
                    if aliases.contains(&k.as_str()) {
                        dst.remove(canon);
                    }
                }
                dst.insert(k.clone(), v.clone());
            }
        }
        if let Some((flag, mode)) = quic_pair {
            dst.set_val("disable_quic", json!(flag));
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
            dst.set_val("disable_quic_mode", json!(eff_mode));
        }
        if let Some(p) = core_cfg_path_override {
            dst.set_val("core_config_path", json!(p));
        }
        crate::store::dedup_object_alias_keys(dst, crate::store::SETTINGS_ALIAS_PAIRS);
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
    let sync_auto_bool_pair =
        |flag: &mut bool, mode: &mut String, sent_flag: bool, sent_mode: bool| {
            if sent_mode {
                *mode = crate::store::normalize_auto_mode(mode);
                *flag = match mode.as_str() {
                    "1" => true,
                    "0" => false,
                    _ => false,
                };
            } else if sent_flag {
                *mode = if *flag {
                    "1".to_string()
                } else {
                    "0".to_string()
                };
            } else {
                *mode = crate::store::normalize_auto_mode(mode);
            }
        };
    sync_auto_bool_pair(
        &mut updated.dns_intercept_all,
        &mut updated.dns_intercept_all_mode,
        sent_dns_intercept_flag,
        sent_dns_intercept_mode,
    );
    sync_auto_bool_pair(
        &mut updated.webrtc_leak_protect,
        &mut updated.webrtc_leak_protect_mode,
        sent_webrtc_flag,
        sent_webrtc_mode,
    );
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
    let mut raw_val: Value =
        serde_json::from_slice(body).map_err(|_| "invalid section".to_string())?;
    if let Some(obj) = raw_val.as_object_mut()
        && obj.contains_key("label")
        && obj.contains_key("name")
    {
        let label_empty = obj
            .get("label")
            .and_then(Value::as_str)
            .is_none_or(|s| s.trim().is_empty());
        if label_empty
            && let Some(name_val) = obj
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        {
            obj.insert("label".into(), Value::String(name_val));
        }
        obj.remove("name");
    }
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
    let mut tg = crate::store::from_json_slice_deduped::<TgBotConfig>(
        body,
        crate::store::TELEGRAM_ALIAS_PAIRS,
    )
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
    let mut cur_json = crate::store::to_json_value_via_compact(current)
        .map_err(|_| "invalid guest mode config".to_string())?;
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

fn restore_if_redacted_or_empty(target: &mut String, existing: &str) {
    let trimmed = target.trim();
    if (trimmed == "[REDACTED]" || trimmed.is_empty()) && !existing.trim().is_empty() {
        *target = existing.to_string();
    }
}

fn restore_if_redacted(target: &mut String, existing: &str) {
    if target.trim() == "[REDACTED]" {
        *target = existing.to_string();
    }
}

pub(super) fn preserve_redacted_store_secrets(
    candidate: &mut RouterStoreData,
    existing: &RouterStoreData,
) {
    // Auth hashes, session secret, and blocked runtime/auth flags are never accepted from store PUT / wizard apply payloads.
    candidate.settings.admin_pass_hash = existing.settings.admin_pass_hash.clone();
    candidate.settings.admin_pass_salt = existing.settings.admin_pass_salt.clone();
    candidate.settings.session_secret = existing.settings.session_secret.clone();
    candidate.settings.panel_auth_enabled = existing.settings.panel_auth_enabled;
    candidate.settings.panel_auth_mode = existing.settings.panel_auth_mode.clone();
    candidate.settings.core_bin_path = existing.settings.core_bin_path.clone();
    candidate.settings.core_config_path = existing.settings.core_config_path.clone();

    restore_if_redacted_or_empty(
        &mut candidate.settings.clash_api_secret,
        &existing.settings.clash_api_secret,
    );
    restore_if_redacted_or_empty(
        &mut candidate.settings.yacd_secret_key,
        &existing.settings.yacd_secret_key,
    );
    restore_if_redacted_or_empty(
        &mut candidate.settings.agent_api_token,
        &existing.settings.agent_api_token,
    );
    restore_if_redacted_or_empty(
        &mut candidate.settings.ai_doctor_api_key,
        &existing.settings.ai_doctor_api_key,
    );
    restore_if_redacted_or_empty(
        &mut candidate.settings.github_token,
        &existing.settings.github_token,
    );
    restore_if_redacted_or_empty(
        &mut candidate.settings.server_subscription_token,
        &existing.settings.server_subscription_token,
    );

    #[cfg(feature = "tg-bot")]
    {
        restore_if_redacted_or_empty(
            &mut candidate.telegram.bot_token,
            &existing.telegram.bot_token,
        );
        restore_if_redacted_or_empty(
            &mut candidate.telegram.webhook_secret,
            &existing.telegram.webhook_secret,
        );
        for mr in &mut candidate.telegram.managed_routers {
            let trimmed = mr.api_token.trim();
            if (trimmed == "[REDACTED]" || trimmed.is_empty())
                && let Some(old) = existing.telegram.managed_routers.iter().find(|old| {
                    (!mr.id.trim().is_empty() && old.id == mr.id)
                        || (!mr.url.trim().is_empty()
                            && old.url.trim().eq_ignore_ascii_case(mr.url.trim()))
                })
                && !old.api_token.trim().is_empty()
            {
                mr.api_token = old.api_token.clone();
            }
        }
    }
    #[cfg(not(feature = "tg-bot"))]
    {
        if let (Some(cand_tg), Some(prev_tg)) = (
            candidate.telegram.as_object_mut(),
            existing.telegram.as_object(),
        ) {
            for key in ["bot_token", "webhook_secret"] {
                if let Some(prev_val) = prev_tg.get(key).and_then(Value::as_str)
                    && !prev_val.trim().is_empty()
                {
                    let should_restore = cand_tg
                        .get(key)
                        .and_then(Value::as_str)
                        .is_none_or(|s| s.trim().is_empty() || s.trim() == "[REDACTED]");
                    if should_restore {
                        cand_tg.insert(key.to_string(), json!(prev_val));
                    }
                }
            }
            if let (Some(cand_routers), Some(prev_routers)) = (
                cand_tg
                    .get_mut("managed_routers")
                    .and_then(Value::as_array_mut),
                prev_tg.get("managed_routers").and_then(Value::as_array),
            ) {
                for router in cand_routers {
                    let Some(r_obj) = router.as_object_mut() else {
                        continue;
                    };
                    let cur_tok = r_obj
                        .get("api_token")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim();
                    if cur_tok != "[REDACTED]" && !cur_tok.is_empty() {
                        continue;
                    }
                    let rid = r_obj.get("id").and_then(Value::as_str).unwrap_or("").trim();
                    let rurl = r_obj
                        .get("url")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim();
                    if let Some(prev_tok) = prev_routers.iter().find_map(|old| {
                        let o_obj = old.as_object()?;
                        let oid = o_obj.get("id").and_then(Value::as_str).unwrap_or("").trim();
                        let ourl = o_obj
                            .get("url")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim();
                        let matches = (!rid.is_empty() && oid == rid)
                            || (!rurl.is_empty() && ourl.eq_ignore_ascii_case(rurl));
                        matches
                            .then(|| o_obj.get("api_token").and_then(Value::as_str))
                            .flatten()
                            .filter(|s| !s.trim().is_empty())
                    }) {
                        r_obj.set_val("api_token", json!(prev_tok));
                    }
                }
            }
        }
    }

    for src in &mut candidate.outbound_sources {
        let prev_opt = existing.outbound_sources.iter().find(|s| s.id == src.id);
        preserve_redacted_source_secrets(src, prev_opt);
    }
}

pub(super) fn preserve_redacted_source_secrets(
    src: &mut OutboundSource,
    prev_opt: Option<&OutboundSource>,
) {
    preserve_redacted_amnezia_fields(src, prev_opt);
    if let Some(old) = prev_opt {
        restore_if_redacted(&mut src.wg_private_key, &old.wg_private_key);
        restore_if_redacted(&mut src.wg_preshared_key, &old.wg_preshared_key);
        restore_if_redacted(&mut src.warp_private_key, &old.warp_private_key);
        restore_if_redacted(&mut src.warp_access_token, &old.warp_access_token);
        restore_if_redacted(&mut src.fptn_access_token, &old.fptn_access_token);
        restore_if_redacted(&mut src.password, &old.password);
        restore_if_redacted(&mut src.psk, &old.psk);
        restore_if_redacted(&mut src.uuid, &old.uuid);
        restore_if_redacted(&mut src.openvpn_key, &old.openvpn_key);
        restore_if_redacted(&mut src.openvpn_tls_auth, &old.openvpn_tls_auth);
        restore_if_redacted(&mut src.openvpn_tls_crypt, &old.openvpn_tls_crypt);
        restore_if_redacted(
            &mut src.awg_header_protection_key,
            &old.awg_header_protection_key,
        );
        restore_if_redacted(&mut src.masque_private_key, &old.masque_private_key);
        restore_if_redacted(&mut src.tailscale_auth_key, &old.tailscale_auth_key);
        restore_if_redacted(&mut src.csqtt_password, &old.csqtt_password);
        restore_if_redacted(&mut src.csqtt_turn_password, &old.csqtt_turn_password);
        restore_if_redacted(&mut src.csqtt_vk_cookie, &old.csqtt_vk_cookie);
        restore_if_redacted(&mut src.csqtt_wg_private_key, &old.csqtt_wg_private_key);
        restore_if_redacted(&mut src.csqtt_uri, &old.csqtt_uri);
    }
}

#[inline(never)]
pub(super) fn sync_uci_snapshot_after_rollback(committed: &RouterStoreData) {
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
        #[cfg(feature = "stream")]
        let (prev_stream_enabled, next_stream_enabled) = {
            let prev = state.data.read().await.settings.stream_enabled;
            (prev, restored.settings.stream_enabled)
        };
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
        #[cfg(feature = "stream")]
        if next_stream_enabled != prev_stream_enabled {
            crate::stream_mgr::sync_stream_enabled_state(state, next_stream_enabled).await;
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
        let has_config_outbounds = profile
            .pointer("/config/outbounds")
            .and_then(Value::as_array)
            .is_some_and(|arr| !arr.is_empty());
        let mut pre_parsed_nodes = Vec::new();
        if !has_config_outbounds && let Some(uris) = profile.get("uris").and_then(Value::as_array) {
            for uri in uris
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if let Ok(nodes) = core.parse_subscription_payload_via_core(uri).await {
                    for mut node in nodes {
                        if !node.raw_uri.starts_with("json:") {
                            node.raw_uri = uri.to_string();
                        }
                        pre_parsed_nodes.push(node);
                    }
                }
            }
        }
        let mut candidate = Box::new(state.data.read().await.clone());
        let summary = device_enroll::apply_router_device_profile_with_nodes(
            &mut candidate,
            profile,
            source_label,
            pre_parsed_nodes,
        )?;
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

pub(super) fn apply_settings_secrets_payload(
    current: &crate::store::GlobalSettings,
    val: &Value,
) -> Result<(crate::store::GlobalSettings, Vec<&'static str>), String> {
    let Some(src) = val.as_object() else {
        return Err("secrets payload must be a JSON object".to_string());
    };
    let mut next = current.clone();
    let mut updated = Vec::new();
    for (field, target) in [
        ("agent_api_token", &mut next.agent_api_token),
        ("yacd_secret_key", &mut next.yacd_secret_key),
        ("clash_api_secret", &mut next.clash_api_secret),
        (
            "server_subscription_token",
            &mut next.server_subscription_token,
        ),
    ] {
        let Some(raw) = src.get(field) else {
            continue;
        };
        let Some(s) = raw.as_str() else {
            return Err(format!("invalid {field}: expected a string"));
        };
        let trimmed = s.trim();
        if trimmed == "[REDACTED]" {
            continue;
        }
        *target = trimmed.to_string();
        updated.push(field);
    }
    Ok((next, updated))
}

pub(super) fn build_ui_prefs_patch(val: &Value) -> Result<Value, String> {
    let Some(src) = val.as_object() else {
        return Err("ui prefs payload must be a JSON object".to_string());
    };
    let mut patch = serde_json::Map::new();
    if let Some(mode) = src.get("ui_mode").and_then(Value::as_str) {
        patch.insert(
            "ui_mode".to_string(),
            json!(crate::store::normalize_ui_mode(mode)),
        );
    }
    if let Some(pos) = src.get("sidebar_pos").and_then(Value::as_str) {
        let trimmed = pos.trim();
        if matches!(trimmed, "left" | "top" | "right") {
            patch.set_val("sidebar_pos", json!(trimmed));
        }
    }
    if let Some(acc) = src
        .get("accent_theme")
        .or_else(|| src.get("theme_accent"))
        .and_then(Value::as_str)
    {
        let trimmed = acc.trim();
        if !trimmed.is_empty() && trimmed.len() <= 64 {
            patch.set_val("accent_theme", json!(trimmed));
        }
    }
    if let Some(layout) = src.get("dashboard_layout")
        && (layout.is_object() || layout.is_null())
    {
        patch.insert("dashboard_layout".to_string(), layout.clone());
    }
    if let Some(views) = src.get("studio_views") {
        if views.is_object() {
            patch.insert("studio_views".to_string(), views.clone());
        } else if let Some(raw) = views.as_str()
            && let Ok(parsed) = serde_json::from_str::<Value>(raw)
            && parsed.is_object()
        {
            patch.insert("studio_views".to_string(), parsed);
        }
    }
    if let Some(width) = src.get("layout_width").and_then(Value::as_str) {
        let trimmed = width.trim();
        if !trimmed.is_empty() && trimmed.len() <= 32 {
            patch.set_val("layout_width", json!(trimmed));
        }
    }
    for bool_key in [
        "sidebar_collapsed",
        "topbar_collapsed",
        "dashboard_show_hidden",
    ] {
        if let Some(flag) = src.get(bool_key).and_then(Value::as_bool) {
            patch.insert(bool_key.to_string(), json!(flag));
        }
    }
    Ok(Value::Object(patch))
}

pub(super) fn apply_draft_condition_to_store(
    store: &mut RouterStoreData,
    draft_val: &Value,
) -> Result<(), String> {
    let mut obj = draft_val
        .as_object()
        .cloned()
        .ok_or_else(|| "draft_condition must be a JSON object".to_string())?;
    let id_missing = obj
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .is_none_or(str::is_empty);
    if id_missing {
        obj.set_str("id", "draft-condition");
    }
    let cond: TrafficCondition = serde_json::from_value(Value::Object(obj))
        .map_err(|e| format!("invalid draft_condition: {e}"))?;
    if let Some(existing) = store.conditions.iter_mut().find(|c| c.id == cond.id) {
        *existing = cond;
    } else {
        store.conditions.push(cond);
    }
    Ok(())
}

pub(super) fn apply_config_batch_mutations(
    current: &RouterStoreData,
    val: &Value,
) -> Result<(RouterStoreData, bool, bool), (u16, Value)> {
    let Some(src) = val.as_object() else {
        return Err((
            400,
            json!({"ok": false, "error": "batch payload must be a JSON object"}),
        ));
    };
    let mut candidate = current.clone();
    let mut has_settings = false;
    #[cfg_attr(not(feature = "tg-bot"), allow(unused_mut))]
    let mut has_telegram = false;

    if let Some(settings_val) = src.get("settings").filter(|v| !v.is_null()) {
        match apply_settings_save_payload(&candidate.settings, settings_val) {
            Ok(updated) => {
                candidate.settings = updated;
                has_settings = true;
            }
            Err(err) => return Err((400, json!({"ok": false, "error": err}))),
        }
    }

    if let Some(tg_val) = src.get("telegram").filter(|v| !v.is_null()) {
        #[cfg(not(feature = "tg-bot"))]
        {
            let _ = tg_val;
            return Err((
                501,
                json!({
                    "ok": false,
                    "success": false,
                    "error": "Feature requires tachyon full edition",
                    "requires_full": true,
                    "edition": crate::store::TACHYON_EDITION,
                }),
            ));
        }
        #[cfg(feature = "tg-bot")]
        {
            let Some(tg_patch) = tg_val.as_object() else {
                return Err((
                    400,
                    json!({"ok": false, "error": "invalid telegram config"}),
                ));
            };
            let mut merged_tg = crate::store::to_json_value_via_compact(&candidate.telegram)
                .map_err(|e| (400, json!({"ok": false, "error": e.to_string()})))?;
            if let Some(dst) = merged_tg.as_object_mut() {
                for (k, v) in tg_patch {
                    for &(canon, aliases) in crate::store::TELEGRAM_ALIAS_PAIRS {
                        if aliases.contains(&k.as_str()) {
                            dst.remove(canon);
                        }
                    }
                    dst.insert(k.clone(), v.clone());
                }
                crate::store::dedup_object_alias_keys(dst, crate::store::TELEGRAM_ALIAS_PAIRS);
            }
            let tg_bytes = serde_json::to_vec(&merged_tg)
                .map_err(|e| (400, json!({"ok": false, "error": e.to_string()})))?;
            match prepare_telegram_save_config(&candidate.telegram, &tg_bytes) {
                Ok(cfg) => {
                    candidate.telegram = cfg;
                    has_telegram = true;
                }
                Err(msg) => return Err((400, json!({"ok": false, "error": msg}))),
            }
        }
    }

    if let Some(gm_val) = src.get("guest_mode").filter(|v| !v.is_null()) {
        #[cfg(not(feature = "parental"))]
        {
            let _ = gm_val;
            return Err((
                501,
                json!({
                    "ok": false,
                    "success": false,
                    "error": "Feature requires tachyon full edition",
                    "requires_full": true,
                    "edition": crate::store::TACHYON_EDITION,
                }),
            ));
        }
        #[cfg(feature = "parental")]
        {
            let gm_bytes = serde_json::to_vec(gm_val)
                .map_err(|e| (400, json!({"ok": false, "error": e.to_string()})))?;
            match apply_guest_mode_save_payload(&candidate.guest_mode, &gm_bytes) {
                Ok(gm) => candidate.guest_mode = gm,
                Err(err) => return Err((400, json!({"ok": false, "error": err}))),
            }
        }
    }

    Ok((candidate, has_settings, has_telegram))
}

#[inline(never)]
pub(super) fn apply_config_batch_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    body: &'a [u8],
    hist_dir: Option<std::path::PathBuf>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (u16, Value)> + Send + 'a>> {
    Box::pin(async move {
        let Ok(val) = serde_json::from_slice::<Value>(body) else {
            return (400, json!({"ok": false, "error": "invalid json"}));
        };
        let apply = val.get("apply").and_then(Value::as_bool).unwrap_or(true);
        let current = state.data.read().await.clone();
        let prev_update_channel =
            crate::updater::normalize_update_channel(&current.settings.component_update_channel);
        let (candidate, has_settings, has_telegram) =
            match apply_config_batch_mutations(&current, &val) {
                Ok(res) => res,
                Err(err_resp) => return err_resp,
            };
        let next_update_channel =
            crate::updater::normalize_update_channel(&candidate.settings.component_update_channel);
        let new_port = candidate.settings.listen_port;
        let new_base = candidate.settings.web_base_path.clone();
        let new_launcher_url = candidate.settings.luci_launcher_url.clone();
        let new_launcher_auto_open = candidate.settings.luci_launcher_auto_open;
        let launcher_changed = new_port != current.settings.listen_port
            || new_base != current.settings.web_base_path
            || new_launcher_url != current.settings.luci_launcher_url
            || new_launcher_auto_open != current.settings.luci_launcher_auto_open;
        #[cfg(feature = "tg-bot")]
        let saved_tg = candidate.telegram.clone();
        #[cfg(not(feature = "tg-bot"))]
        let _ = has_telegram;

        let plan = match transaction::commit_transaction_boxed_in_history_dir(
            state,
            Box::new(candidate),
            "batch",
            hist_dir,
        )
        .await
        {
            Ok(p) => p,
            Err(e) => return (400, json!({"ok": false, "error": e.to_string()})),
        };
        let committed = state.data.read().await.clone();
        ubus_bridge::sync_from_store_to_json_and_cache(&committed);

        if has_settings && next_update_channel != prev_update_channel {
            crate::updater::invalidate_all_update_caches();
        }
        #[cfg(feature = "monitoring-full")]
        if has_settings && apply {
            let _ =
                crate::temp_overrides::process_watchdog_sweep(core, crate::store::unix_now_secs())
                    .await;
        }
        if has_settings && launcher_changed && !crate::platform::is_entware() {
            ubus_bridge::sync_router_luci_launcher(
                new_port,
                &new_base,
                &new_launcher_url,
                new_launcher_auto_open,
            )
            .await;
        }
        #[cfg(feature = "tg-bot")]
        if has_telegram {
            let _ = &saved_tg;
            tg_bot::set_runtime_override(None);
            tg_bot::notify_bot_wakeup();
        }
        let mut applied = apply;
        let mut reload_error: Option<String> = None;
        if apply && let Err(e) = core.apply_or_reload().await {
            eprintln!("[tachyon] core reload failed after apply-batch: {e:#}");
            applied = false;
            reload_error = Some(e.to_string());
        }
        let revision_id = {
            let live = state.live.read().await;
            let id = live.active_revision_id.trim();
            (!id.is_empty()).then(|| id.to_string())
        };
        let mut resp = json!({
            "ok": true,
            "revision_id": revision_id,
            "applied": applied,
            "plan": plan,
        });
        if let Some(err) = reload_error {
            resp.set_val("reload_error", json!(err));
        }
        (200, resp)
    })
}

fn read_json_dir_map(
    dir: &std::path::Path,
    out: &mut serde_json::Map<String, Value>,
    mtimes: &mut std::collections::HashMap<String, std::time::SystemTime>,
) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if stem.is_empty() || stem.contains("..") || stem.contains('/') || stem.contains('\\') {
            continue;
        }
        let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        if let Some(prev) = mtimes.get(stem)
            && mtime < *prev
        {
            continue;
        }
        if let Ok(raw) = std::fs::read_to_string(&path)
            && let Ok(parsed) = serde_json::from_str::<Value>(&raw)
        {
            mtimes.insert(stem.to_string(), mtime);
            out.insert(stem.to_string(), parsed);
        }
    }
}

pub(super) fn read_runtime_section_state_in(roots: &[std::path::PathBuf]) -> Value {
    let mut priority = serde_json::Map::new();
    let mut priority_mtimes = std::collections::HashMap::new();
    let mut section_cache = serde_json::Map::new();
    let mut cache_mtimes = std::collections::HashMap::new();
    let mut errors = serde_json::Map::new();
    let mut error_mtimes = std::collections::HashMap::new();

    for root in roots {
        read_json_dir_map(&root.join("priority"), &mut priority, &mut priority_mtimes);
        read_json_dir_map(
            &root.join("section-cache"),
            &mut section_cache,
            &mut cache_mtimes,
        );

        let err_file = root.join("section-errors.json");
        if let Ok(meta) = std::fs::symlink_metadata(&err_file)
            && meta.file_type().is_file()
            && let Ok(raw) = std::fs::read_to_string(&err_file)
            && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw)
        {
            let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            for (k, v) in map {
                if let Some(prev) = error_mtimes.get(&k)
                    && mtime < *prev
                {
                    continue;
                }
                let msg = match v {
                    Value::String(s) => s,
                    other => other.to_string(),
                };
                error_mtimes.insert(k.clone(), mtime);
                errors.insert(k, Value::String(msg));
            }
        }

        let err_dir = root.join("section-errors");
        if let Ok(rd) = std::fs::read_dir(&err_dir) {
            for entry in rd.flatten() {
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if !meta.is_file() {
                    continue;
                }
                let path = entry.path();
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if stem.is_empty()
                    || stem.contains("..")
                    || stem.contains('/')
                    || stem.contains('\\')
                {
                    continue;
                }
                let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                if let Some(prev) = error_mtimes.get(stem)
                    && mtime < *prev
                {
                    continue;
                }
                if let Ok(raw) = std::fs::read_to_string(&path) {
                    let trimmed = raw.trim();
                    if !trimmed.is_empty() {
                        error_mtimes.insert(stem.to_string(), mtime);
                        errors.insert(stem.to_string(), Value::String(trimmed.to_string()));
                    }
                }
            }
        }
    }

    json!({
        "ok": true,
        "priority": Value::Object(priority),
        "section_cache": Value::Object(section_cache),
        "errors": Value::Object(errors),
    })
}

pub(super) fn read_runtime_section_state() -> Value {
    let mut roots = Vec::new();
    let sys_rt = std::path::PathBuf::from("/var/run/tachyon");
    if cfg!(unix) {
        roots.push(sys_rt.clone());
    }
    let state_rt = crate::store::runtime_state_dir();
    if !roots.contains(&state_rt) {
        roots.push(state_rt);
    }
    read_runtime_section_state_in(&roots)
}

pub(super) fn validate_ruleset_preview_target(
    val: &Value,
    store: &RouterStoreData,
) -> Result<(String, Option<String>, usize), String> {
    let Some(obj) = val.as_object() else {
        return Err("preview payload must be a JSON object".to_string());
    };
    let format_hint = match obj.get("format") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let low = s.trim().to_ascii_lowercase();
            if low.is_empty() {
                None
            } else if matches!(low.as_str(), "trs" | "srs") {
                Some(low)
            } else {
                return Err(format!(
                    "unsupported ruleset format '{s}'. Expected trs or srs."
                ));
            }
        }
        Some(_) => return Err("invalid format: expected trs or srs".to_string()),
    };
    let limit = obj
        .get("limit")
        .and_then(Value::as_u64)
        .map(|n| usize::try_from(n).unwrap_or(2000).clamp(1, 2000))
        .unwrap_or(200);

    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let url = obj
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let target_ref = match (name, url) {
        (Some(n), _) => {
            if n.contains('\0') || n.contains('\\') || n.contains("..") {
                return Err("invalid ruleset name".to_string());
            }
            if n.starts_with('/') {
                if !ubus_bridge::is_safe_abs_path(n)
                    || (!ubus_bridge::is_allowed_bridge_read_path(n)
                        && !ubus_bridge::is_configured_local_ruleset_path(n, store))
                {
                    return Err("ruleset path is not permitted".to_string());
                }
            } else {
                let alias = n
                    .strip_prefix("community:")
                    .or_else(|| n.strip_prefix("local:"))
                    .unwrap_or(n);
                if alias.is_empty()
                    || alias == "."
                    || !alias
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
                {
                    return Err("invalid ruleset name".to_string());
                }
            }
            n.to_string()
        }
        (None, Some(u)) => {
            if u.contains('\0')
                || u.chars().any(char::is_whitespace)
                || !(u.starts_with("http://") || u.starts_with("https://"))
            {
                return Err("invalid ruleset url: expected http:// or https://".to_string());
            }
            u.to_string()
        }
        (None, None) => return Err("either name or url is required".to_string()),
    };

    Ok((target_ref, format_hint, limit))
}

pub(super) fn read_ruleset_preview_from_file(
    path: &std::path::Path,
    format_hint: Option<&str>,
    limit: usize,
) -> Result<Value, String> {
    const MAX_PREVIEW_BYTES: u64 = 16 * 1024 * 1024;
    let meta = std::fs::symlink_metadata(path).map_err(|e| format!("ruleset unreadable: {e}"))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err("ruleset must be a regular file".to_string());
    }
    if meta.len() > MAX_PREVIEW_BYTES {
        return Err("ruleset file exceeds preview size limit".to_string());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("failed to read ruleset: {e}"))?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let is_trs =
        format_hint == Some("trs") || ext == "trs" || bytes.starts_with(crate::tdlt::TSRS_MAGIC);
    if is_trs {
        let view = crate::tdlt::TsrsView::parse(&bytes)
            .ok_or_else(|| "invalid or unsupported .trs rule-set image".to_string())?;
        let (items, total) = view.preview_items(limit);
        return Ok(json!({
            "ok": true,
            "items": items,
            "total": total,
        }));
    }

    if format_hint == Some("srs") || ext == "srs" || bytes.starts_with(b"SRS") {
        return Err("preview of binary .srs rule-sets is not supported".to_string());
    }

    let mut items = Vec::new();
    let mut total = 0usize;
    if ext == "json" || bytes.first().copied() == Some(b'{') {
        let doc: Value =
            serde_json::from_slice(&bytes).map_err(|e| format!("invalid JSON rule-set: {e}"))?;
        let rules = doc
            .get("rules")
            .and_then(Value::as_array)
            .ok_or_else(|| "JSON rule-set missing rules array".to_string())?;
        for rule in rules {
            let Some(obj) = rule.as_object() else {
                continue;
            };
            for field in [
                "domain",
                "domain_suffix",
                "domain_keyword",
                "domain_regex",
                "ip_cidr",
                "port_range",
                "port",
            ] {
                let Some(val) = obj.get(field) else {
                    continue;
                };
                match val {
                    Value::Array(arr) => {
                        for entry in arr {
                            total = total.saturating_add(1);
                            if items.len() < limit {
                                let text = entry
                                    .as_str()
                                    .map(str::to_string)
                                    .unwrap_or_else(|| entry.to_string());
                                items.push(text);
                            }
                        }
                    }
                    Value::String(s) => {
                        total = total.saturating_add(1);
                        if items.len() < limit {
                            items.push(s.clone());
                        }
                    }
                    Value::Number(n) => {
                        total = total.saturating_add(1);
                        if items.len() < limit {
                            items.push(n.to_string());
                        }
                    }
                    _ => {}
                }
            }
        }
        return Ok(json!({
            "ok": true,
            "items": items,
            "total": total,
        }));
    }

    let text = std::str::from_utf8(&bytes)
        .map_err(|_| "ruleset file is not valid UTF-8 text".to_string())?;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        total = total.saturating_add(1);
        if items.len() < limit {
            items.push(trimmed.to_string());
        }
    }
    Ok(json!({
        "ok": true,
        "items": items,
        "total": total,
    }))
}

#[cfg(test)]
mod runtime_section_state_tests {
    use super::*;

    #[test]
    fn test_read_runtime_section_state_prefers_newer_mtime_across_roots() {
        let base = std::env::temp_dir().join(format!(
            "tachyon_rt_sec_mtime_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        let root_older = base.join("older");
        let root_newer = base.join("newer");
        std::fs::create_dir_all(root_older.join("section-cache")).expect("mkdir older");
        std::fs::create_dir_all(root_newer.join("section-cache")).expect("mkdir newer");

        std::fs::write(
            root_older.join("section-cache/Main.json"),
            r#"{"revision":"stale"}"#,
        )
        .expect("write older");
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(
            root_newer.join("section-cache/Main.json"),
            r#"{"revision":"fresh"}"#,
        )
        .expect("write newer");

        let res = read_runtime_section_state_in(&[root_newer, root_older]);
        let _ = std::fs::remove_dir_all(&base);

        assert_eq!(
            res.pointer("/section_cache/Main/revision")
                .and_then(Value::as_str),
            Some("fresh"),
            "stale secondary root must not overwrite newer primary section-cache"
        );
    }
}
