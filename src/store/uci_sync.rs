use super::schema::*;
use super::uci_parser::*;
use super::*;

impl RouterStoreData {
    /// Synchronize directly from the pure-Rust JSON sections map (`config_sections.json`)
    /// into `RouterStoreData` (`tachyon.json`) with zero UCI dependency.
    pub fn import_from_json_sections(
        &mut self,
        sections_map: &serde_json::Map<String, Value>,
    ) -> usize {
        let had_legacy_marker = self
            .applied_migrations
            .iter()
            .any(|m| m == LEGACY_UCI_IMPORTED_MIGRATION);
        let mut indexed: Vec<(usize, &String, &serde_json::Map<String, Value>)> = sections_map
            .iter()
            .filter_map(|(k, v)| {
                let obj = v.as_object()?;
                let idx = obj
                    .get(".index")
                    .and_then(Value::as_u64)
                    .map(|n| n as usize)
                    .unwrap_or(usize::MAX);
                Some((idx, k, obj))
            })
            .collect();
        indexed.sort_by_key(|(idx, _, _)| *idx);

        let mut blocks = Vec::with_capacity(indexed.len());
        for (_, sec_key, obj) in indexed {
            let kind = obj
                .get(".type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if kind.is_empty() {
                continue;
            }
            let name = obj
                .get(".name")
                .and_then(Value::as_str)
                .unwrap_or(sec_key.as_str())
                .trim()
                .to_string();
            let mut options = HashMap::new();
            let mut lists = HashMap::new();
            for (k, v) in obj {
                if k.starts_with('.') {
                    continue;
                }
                match v {
                    Value::String(s) => {
                        options.insert(k.clone(), s.clone());
                    }
                    Value::Bool(b) => {
                        options.insert(
                            k.clone(),
                            if *b { "1".to_string() } else { "0".to_string() },
                        );
                    }
                    Value::Number(n) => {
                        options.insert(k.clone(), n.to_string());
                    }
                    Value::Array(arr) => {
                        if arr.iter().any(|item| item.is_object()) {
                            if let Ok(serialized) = serde_json::to_string(v) {
                                options.insert(k.clone(), serialized);
                            }
                        } else {
                            let vec_str: Vec<String> = arr
                                .iter()
                                .filter_map(|item| match item {
                                    Value::String(s) => Some(s.clone()),
                                    Value::Number(n) => Some(n.to_string()),
                                    Value::Bool(b) => {
                                        Some(if *b { "1".to_string() } else { "0".to_string() })
                                    }
                                    _ => None,
                                })
                                .collect();
                            if let Some(first) = vec_str.first() {
                                options.insert(k.clone(), first.clone());
                            }
                            lists.insert(k.clone(), vec_str);
                        }
                    }
                    Value::Object(m) => {
                        if !m.is_empty()
                            && let Ok(serialized) = serde_json::to_string(v)
                        {
                            options.insert(k.clone(), serialized);
                        }
                    }
                    _ => {}
                }
            }
            blocks.push(LegacyUciBlock {
                kind,
                name,
                options,
                lists,
            });
        }
        let imported = self.import_from_blocks_impl(
            &blocks,
            Path::new("/etc/tachyon/subscription-cache"),
            true,
        );
        if had_legacy_marker || imported > 0 {
            self.mark_legacy_uci_imported();
        }
        imported
    }

    /// Reverse-convert `RouterStoreData` (`tachyon.json`) back into a UCI-compatible JSON
    /// sections map (`config_sections.json`), preserving frontend-only fields (e.g.
    /// `ui_prefs_json`) present in `existing`.
    #[allow(dead_code)]
    pub fn to_json_sections(&self, existing: Option<&Value>) -> Value {
        sync_store_to_json_sections(self, existing)
    }

    pub(super) fn import_from_blocks_with_cache(
        &mut self,
        blocks: &[LegacyUciBlock],
        sub_cache_dir: &Path,
    ) -> usize {
        self.import_from_blocks_impl(blocks, sub_cache_dir, false)
    }

    pub(super) fn import_from_blocks_impl(
        &mut self,
        blocks: &[LegacyUciBlock],
        sub_cache_dir: &Path,
        reset_omitted_fields: bool,
    ) -> usize {
        if blocks.is_empty() {
            return 0;
        }

        let selector_state: HashMap<String, String> =
            std::fs::read_to_string(runtime_state_dir().join("selector_state.json"))
                .ok()
                .or_else(|| std::fs::read_to_string("/etc/tachyon/selector_state.json").ok())
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();

        let prev_active_selected: HashMap<String, String> = self
            .sections
            .iter()
            .filter(|s| !s.active_selected_tag.trim().is_empty())
            .map(|s| (s.id.clone(), s.active_selected_tag.trim().to_string()))
            .collect();

        let prev_mode_overrides: HashMap<String, Vec<SectionModeOverride>> = self
            .sections
            .iter()
            .filter(|s| !s.mode_overrides.is_empty())
            .map(|s| (s.id.clone(), s.mode_overrides.clone()))
            .collect();

        let prev_sources: HashMap<String, OutboundSource> = self
            .outbound_sources
            .drain(..)
            .map(|s| (s.id.clone(), s))
            .collect();

        self.sections.clear();
        self.conditions.clear();
        self.outbound_groups.clear();
        self.balancers.clear();
        #[cfg(feature = "server-inbounds")]
        self.servers.clear();
        #[cfg(feature = "parental")]
        self.profiles.clear();
        #[cfg(feature = "parental")]
        self.schedules.clear();
        self.applied_migrations.clear();

        let parse_bool = |v: &str| v == "1" || v.eq_ignore_ascii_case("true") || v == "yes";
        let mut imported = 0usize;
        let mut balancer_section_links: Vec<(String, Vec<String>)> = Vec::new();

        for b in blocks {
            match b.kind.as_str() {
                "settings" => {
                    if reset_omitted_fields {
                        let prev = self.settings.clone();
                        self.settings = GlobalSettings::default();
                        self.settings.config_version = prev.config_version;
                        self.settings.listen_addr = prev.listen_addr;
                        self.settings.listen_port = prev.listen_port;
                        self.settings.web_base_path = prev.web_base_path;
                        self.settings.admin_user = prev.admin_user;
                        self.settings.admin_pass_hash = prev.admin_pass_hash;
                        self.settings.admin_pass_salt = prev.admin_pass_salt;
                        self.settings.session_secret = prev.session_secret;
                        self.settings.panel_auth_enabled = prev.panel_auth_enabled;
                        self.settings.panel_auth_mode = prev.panel_auth_mode;
                        self.settings.core_bin_path = prev.core_bin_path;
                        self.settings.core_config_path = prev.core_config_path;
                        self.settings.rulesets_dir = prev.rulesets_dir;
                        self.settings.clash_api_addr = prev.clash_api_addr;
                        self.settings.clash_api_secret = prev.clash_api_secret;
                        self.settings.agent_api_token = prev.agent_api_token;
                        self.settings.server_subscription_token = prev.server_subscription_token;
                        self.settings.enable_badwan_interface_monitoring =
                            prev.enable_badwan_interface_monitoring;
                        self.settings.badwan_monitored_interfaces =
                            prev.badwan_monitored_interfaces;
                        self.settings.badwan_reload_delay = prev.badwan_reload_delay;
                        self.settings.fallback_wan_main = prev.fallback_wan_main;
                        self.settings.fallback_wan_bootstrap = prev.fallback_wan_bootstrap;
                        self.settings.torrserver_ports = prev.torrserver_ports;
                        self.settings.tailscale_enabled = prev.tailscale_enabled;
                        self.settings.wan_failover_failure_threshold =
                            prev.wan_failover_failure_threshold;
                        self.settings.wan_failover_recovery_threshold =
                            prev.wan_failover_recovery_threshold;
                        self.settings.download_all_presets = prev.download_all_presets;
                        self.settings.engine_variant = prev.engine_variant;
                        self.settings.honeypot_enabled = prev.honeypot_enabled;
                        self.settings.decoy_mode = prev.decoy_mode;
                        self.settings.enable_rag = prev.enable_rag;
                        self.settings.ai_reload_dedup_enabled = prev.ai_reload_dedup_enabled;
                        self.settings.ai_metrics_enabled = prev.ai_metrics_enabled;
                        self.settings.ai_smart_cooldowns_enabled = prev.ai_smart_cooldowns_enabled;
                        self.settings.ai_config_validation_enabled =
                            prev.ai_config_validation_enabled;
                        self.settings.ai_graceful_degradation_enabled =
                            prev.ai_graceful_degradation_enabled;
                        self.settings.ai_adaptive_intervals_enabled =
                            prev.ai_adaptive_intervals_enabled;
                        self.settings.ai_anomaly_detection_enabled =
                            prev.ai_anomaly_detection_enabled;
                        self.settings.ai_anomaly_reconnect_threshold =
                            prev.ai_anomaly_reconnect_threshold;
                        self.settings.section_failover_enabled = prev.section_failover_enabled;
                        self.settings.section_failover_threshold = prev.section_failover_threshold;
                        self.settings.qos_priority_engine = prev.qos_priority_engine;
                        self.settings.service_health_mode = prev.service_health_mode;
                        self.settings.self_heal_mode = prev.self_heal_mode;
                        self.settings.adaptive_probes_enabled = prev.adaptive_probes_enabled;
                        self.settings.routing_profiles = prev.routing_profiles;
                        self.settings.routing_profile_mode = prev.routing_profile_mode;
                        self.settings.active_routing_profile = prev.active_routing_profile;
                        self.settings.webrtc_stun_exceptions = prev.webrtc_stun_exceptions;
                    }
                    let has_key = |k: &str| b.lists.contains_key(k) || b.options.contains_key(k);
                    if let Some(v) = b.opt("proxy_mode") {
                        self.settings.proxy_mode = v.to_string();
                    }
                    if let Some(v) = b.opt("selective_tproxy") {
                        self.settings.selective_tproxy = parse_bool(v);
                    }
                    if has_key("ebpf_interfaces") {
                        self.settings.ebpf_interfaces = b.list("ebpf_interfaces");
                    }
                    if let Some(v) = b.opt("ebpf_auto_fallback_tproxy") {
                        self.settings.ebpf_auto_fallback_tproxy = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ebpf_stats_enabled") {
                        self.settings.ebpf_stats_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ebpf_dscp_enabled") {
                        self.settings.ebpf_dscp_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ebpf_default_dscp") {
                        self.settings.ebpf_default_dscp = v.trim().to_string();
                    }
                    if let Some(v) = b
                        .opt("routing_strategy")
                        .or_else(|| b.opt("global_routing_mode"))
                    {
                        self.settings.routing_strategy = v.to_string();
                    }
                    if let Some(v) = b.opt("default_tunnel_section") {
                        self.settings.default_tunnel_section = v.to_string();
                    }
                    if let Some(v) = b.opt("tun_interface") {
                        self.settings.tun_interface = v.to_string();
                    }
                    if let Some(v) = b.opt("tun_stack") {
                        self.settings.tun_stack = v.to_string();
                    }
                    if let Some(v) = b.opt("tun_auto_route") {
                        self.settings.tun_auto_route = parse_bool(v);
                    }
                    if let Some(v) = b.opt("tun_kill_switch") {
                        self.settings.tun_kill_switch = parse_bool(v);
                    }
                    if let Some(v) = b.opt("tun_mtu").and_then(|s| s.parse().ok()) {
                        self.settings.tun_mtu = v;
                    }
                    if let Some(v) = b.opt("tun_inet4") {
                        let t = v.trim();
                        if !t.is_empty() {
                            self.settings.tun_inet4 = t.to_string();
                        }
                    }
                    if let Some(v) = b.opt("tun_inet6") {
                        self.settings.tun_inet6 = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("tun_gso") {
                        self.settings.tun_gso = parse_bool(v);
                    }
                    if let Some(v) = b.opt("tun_endpoint_independent_nat") {
                        self.settings.tun_endpoint_independent_nat = parse_bool(v);
                    }
                    if let Some(v) = b.opt("tun_udp_timeout") {
                        self.settings.tun_udp_timeout = v.to_string();
                    }
                    if let Some(v) = b.opt("smart_queue").or_else(|| b.opt("sqm_enabled")) {
                        self.settings.smart_queue = parse_bool(v);
                    }
                    if let Some(v) = b.opt("sqm_download_kbps").and_then(|s| s.parse().ok()) {
                        self.settings.sqm_download_kbps = v;
                    }
                    if let Some(v) = b.opt("sqm_upload_kbps").and_then(|s| s.parse().ok()) {
                        self.settings.sqm_upload_kbps = v;
                    }
                    if let Some(v) = b.opt("sqm_interface") {
                        self.settings.sqm_interface = v.to_string();
                    }
                    if let Some(v) = b.opt("qos_cake_diffserv") {
                        self.settings.qos_cake_diffserv = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("qos_inbound_limit_kbps")
                        .and_then(|s| s.trim().parse().ok())
                    {
                        self.settings.qos_inbound_limit_kbps = v;
                    }
                    if let Some(v) = b.opt("tcp_profile") {
                        self.settings.tcp_profile = normalize_tcp_profile(v);
                    }
                    if let Some(v) = b.opt("tcp_bbr") {
                        self.settings.tcp_bbr = parse_bool(v);
                    }
                    if let Some(v) = b.opt("selector_auto_failover") {
                        self.settings.selector_auto_failover = parse_bool(v);
                    }
                    let src_ifaces = b.clean_tokens(&["source_network_interfaces"]);
                    if !src_ifaces.is_empty()
                        || (reset_omitted_fields && has_key("source_network_interfaces"))
                    {
                        self.settings.source_network_interfaces = src_ifaces;
                    }
                    if let Some(mode) = b.opt("keenetic_policy_mode") {
                        self.settings.keenetic_policy_mode = mode.to_string();
                    }
                    if has_key("keenetic_policy_ids") || self.settings.keenetic_policy_mode == "all"
                    {
                        self.settings.keenetic_policy_ids =
                            b.clean_tokens(&["keenetic_policy_ids"]);
                    }
                    let excluded_ips = b.clean_tokens(&["excluded_ips"]);
                    if !excluded_ips.is_empty() || (reset_omitted_fields && has_key("excluded_ips"))
                    {
                        self.settings.excluded_ips = excluded_ips;
                    }
                    if let Some(v) = b.opt("cache_path") {
                        let trimmed = v.trim();
                        if trimmed.starts_with("/tmp/") || trimmed.starts_with("/var/run/") {
                            self.settings.cache_path = trimmed.to_string();
                        } else {
                            self.settings.cache_path = "/tmp/tachyon-core/cache.db".to_string();
                        }
                    }
                    if let Some(v) = b.opt("enable_output_network_interface") {
                        self.settings.enable_output_network_interface = parse_bool(v);
                    }
                    if let Some(v) = b.opt("mwan3_compat") {
                        self.settings.mwan3_compat = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_router_connections") {
                        self.settings.show_router_connections = parse_bool(v);
                    }
                    if let Some(v) = b.opt("output_network_interface") {
                        self.settings.output_network_interface = v.to_string();
                    }
                    if let Some(v) = b.opt("ipv6_leak_guard") {
                        self.settings.ipv6_leak_guard = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ipv6_mode") {
                        self.settings.ipv6_mode = normalize_ipv6_mode(v);
                        self.settings.enable_ipv6 = self.settings.ipv6_mode == "dual_stack";
                    } else if let Some(v) = b.opt("enable_ipv6") {
                        let en = parse_bool(v);
                        self.settings.enable_ipv6 = en;
                        self.settings.ipv6_mode = if en {
                            "dual_stack".to_string()
                        } else {
                            "off".to_string()
                        };
                    }
                    if let Some(v) = b.opt("enable_yacd") {
                        self.settings.enable_yacd = parse_bool(v);
                    }
                    if let Some(v) = b.opt("enable_yacd_wan_access") {
                        self.settings.enable_yacd_wan_access = parse_bool(v);
                    }
                    if let Some(v) = b.opt("yacd_secret_key") {
                        self.settings.yacd_secret_key = v.to_string();
                    } else if reset_omitted_fields {
                        self.settings.yacd_secret_key.clear();
                    }
                    if let Some(v) = b.opt("dns_type") {
                        self.settings.dns_type = v.to_string();
                    }
                    let dns_srvs = b.list("dns_server");
                    if !dns_srvs.is_empty() || (reset_omitted_fields && has_key("dns_server")) {
                        self.settings.dns_servers = dns_srvs;
                    }
                    let boot_srvs = b.list("bootstrap_dns_server");
                    if !boot_srvs.is_empty()
                        || (reset_omitted_fields && has_key("bootstrap_dns_server"))
                    {
                        self.settings.bootstrap_dns_servers = boot_srvs;
                    }
                    let fb_srvs = b.list("dns_fallback_server");
                    if !fb_srvs.is_empty() || reset_omitted_fields {
                        self.settings.dns_fallback_servers = fb_srvs;
                    }
                    if let Some(v) = b.opt("fallback_dns_server") {
                        self.settings.fallback_dns_server = v.to_string();
                    } else if reset_omitted_fields {
                        self.settings.fallback_dns_server.clear();
                    }
                    if let Some(v) = b.opt("fallback_wan_main") {
                        self.settings.fallback_wan_main = parse_bool(v);
                    }
                    if let Some(v) = b.opt("fallback_wan_bootstrap") {
                        self.settings.fallback_wan_bootstrap = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_strategy") {
                        self.settings.dns_strategy = normalize_dns_strategy(v);
                    }
                    if let Some(v) = b.opt("dns_upstream_mode") {
                        self.settings.dns_upstream_mode = v.to_string();
                    }
                    if let Some(v) = b.opt("dns_rewrite_ttl").and_then(|s| s.parse().ok()) {
                        self.settings.dns_rewrite_ttl = v;
                    }
                    if let Some(v) = b.opt("dns_check_interval") {
                        self.settings.dns_check_interval = v.to_string();
                    }
                    if let Some(v) = b.opt("dns_recovery_check_interval") {
                        self.settings.dns_recovery_check_interval = v.to_string();
                    }
                    if let Some(v) = b.opt("dns_check_timeout") {
                        self.settings.dns_check_timeout = v.to_string();
                    }
                    if let Some(v) = b.opt("dns_failure_threshold").and_then(|s| s.parse().ok()) {
                        self.settings.dns_failure_threshold = v;
                    }
                    if let Some(v) = b.opt("dns_recovery_threshold").and_then(|s| s.parse().ok()) {
                        self.settings.dns_recovery_threshold = v;
                    }
                    if let Some(v) = b.opt("dns_detour_enabled") {
                        self.settings.dns_detour_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_detour_section") {
                        self.settings.dns_detour_section = v.to_string();
                    }
                    if let Some(v) = b.opt("dns_local_cache") {
                        self.settings.dns_local_cache = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_turbo_cache") {
                        self.settings.dns_turbo_cache = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_cache_size").and_then(|s| s.parse().ok()) {
                        self.settings.dns_cache_size = v;
                    }
                    if let Some(v) = b.opt("dns_doq_ech") {
                        self.settings.dns_doq_ech = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_optimistic") {
                        self.settings.dns_optimistic = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_optimistic_timeout") {
                        self.settings.dns_optimistic_timeout = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("dns_serve_stale") {
                        self.settings.dns_serve_stale = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_serve_stale_timeout") {
                        self.settings.dns_serve_stale_timeout = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("store_rdrc") {
                        self.settings.store_rdrc = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_mdns_enabled") {
                        self.settings.dns_mdns_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_dhcp_fallback") {
                        self.settings.dns_dhcp_fallback = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_response_guard") {
                        self.settings.dns_response_guard = parse_bool(v);
                    }
                    if has_key("dns_response_spoof_rcodes") {
                        let list = b.clean_tokens(&["dns_response_spoof_rcodes"]);
                        if !list.is_empty() || reset_omitted_fields {
                            self.settings.dns_response_spoof_rcodes = list;
                        }
                    }
                    if has_key("dns_response_spoof_answers") {
                        self.settings.dns_response_spoof_answers =
                            b.raw_list("dns_response_spoof_answers");
                    }
                    if let Some(v) = b.opt("core_overlay_path") {
                        self.settings.core_overlay_path = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("clash_mode") {
                        let clean = v.trim();
                        if !clean.is_empty() {
                            self.settings.clash_mode = clean.to_string();
                        }
                    }
                    if let Some(raw_profiles) = b
                        .opt("routing_profiles_json")
                        .or_else(|| b.opt("routing_profiles"))
                        && let Some(parsed) = parse_routing_profiles_json(raw_profiles)
                    {
                        self.settings.routing_profiles = parsed;
                    }
                    if let Some(v) = b.opt("routing_profile_mode") {
                        self.settings.routing_profile_mode =
                            if v.trim().eq_ignore_ascii_case("manual") {
                                "manual".to_string()
                            } else {
                                "auto".to_string()
                            };
                    }
                    if let Some(v) = b.opt("active_routing_profile") {
                        self.settings.active_routing_profile =
                            normalize_profile_slug(v).unwrap_or_default();
                    }
                    if let Some(v) = b.opt("dns_strip_svcb_hints") {
                        self.settings.dns_strip_svcb_hints = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_desync_doh_dot") {
                        self.settings.dns_desync_doh_dot = parse_bool(v);
                    }
                    if let Some(v) = b.opt("fakeip_enabled") {
                        self.settings.fakeip_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("fakeip_inet4_range")
                        .or_else(|| b.opt("fakeip_range"))
                    {
                        self.settings.fakeip_inet4_range = v.to_string();
                    }
                    if let Some(v) = b.opt("fakeip_inet6_range") {
                        self.settings.fakeip_inet6_range = v.to_string();
                    }
                    let fip_ex = b.list("fakeip_exclude");
                    if !fip_ex.is_empty() || (reset_omitted_fields && has_key("fakeip_exclude")) {
                        self.settings.fakeip_exclude = fip_ex;
                    }
                    if let Some(v) = b.opt("dont_touch_dhcp") {
                        self.settings.dont_touch_dhcp = parse_bool(v);
                    }
                    if let Some(v) = b.opt("hosts_enabled") {
                        self.settings.hosts_enabled = parse_bool(v);
                    }
                    let h_urls = b.list("hosts_list_urls");
                    if !h_urls.is_empty() || (reset_omitted_fields && has_key("hosts_list_urls")) {
                        self.settings.hosts_list_urls = h_urls;
                    }
                    if let Some(v) = b.opt("hosts_list_auto_update") {
                        self.settings.hosts_list_auto_update = parse_bool(v);
                    }
                    if let Some(v) = b.opt("hosts_list_update_interval") {
                        self.settings.hosts_list_update_interval = v.to_string();
                    }
                    let s_hosts = b.list("static_hosts");
                    if !s_hosts.is_empty() || (reset_omitted_fields && has_key("static_hosts")) {
                        self.settings.static_hosts = s_hosts;
                    }
                    if let Some(v) = b.opt("lite_mode") {
                        self.settings.lite_mode = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ui_mode") {
                        self.settings.ui_mode = normalize_ui_mode(v);
                    }
                    if let Some(v) = b.opt("sidebar_pos") {
                        self.settings.sidebar_pos = v.to_string();
                    }
                    if let Some(v) = b.opt("accent_theme").or_else(|| b.opt("theme_accent")) {
                        self.settings.accent_theme = v.to_string();
                    }
                    if let Some(v) = b.opt("lang").or_else(|| b.opt("language")) {
                        self.settings.lang = v.to_string();
                    }
                    if let Some(v) = b.opt("default_tab") {
                        self.settings.default_tab = v.to_string();
                    }
                    let t_order = b.list("tab_order");
                    if !t_order.is_empty() || (reset_omitted_fields && has_key("tab_order")) {
                        self.settings.tab_order = t_order;
                    }
                    if let Some(v) = b.opt("sidebar_collapsed") {
                        self.settings.sidebar_collapsed = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dashboard_preset") {
                        self.settings.dashboard_preset = v.to_string();
                    }
                    if let Some(v) = b.opt("dashboard_widgets_json") {
                        self.settings.dashboard_widgets_json = v.to_string();
                    }
                    if let Some(v) = b.opt("studio_views_json") {
                        self.settings.studio_views_json = v.to_string();
                    }
                    if b.lists.contains_key("hidden_tabs") || b.options.contains_key("hidden_tabs")
                    {
                        self.settings.hidden_tabs = b.list("hidden_tabs");
                    }
                    if let Some(v) = b.opt("show_tab_dashboard") {
                        self.settings.show_tab_dashboard = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("show_tab_section")
                        .or_else(|| b.opt("show_tab_sections"))
                    {
                        self.settings.show_tab_section = parse_bool(v);
                    }
                    if let Some(v) = b.opt_any(&["show_tab_servers", "show_tab_server"]) {
                        self.settings.show_tab_server = parse_bool(v);
                    }
                    if let Some(v) = b.opt_any(&["show_tab_profiles", "show_tab_profile"]) {
                        self.settings.show_tab_profile = parse_bool(v);
                    }
                    if let Some(v) = b.opt_any(&["show_tab_parental", "show_tab_schedule"]) {
                        self.settings.show_tab_schedule = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_guest_mode") {
                        self.settings.show_tab_guest_mode = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_local_devices") {
                        self.settings.show_tab_local_devices = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_monitoring") {
                        self.settings.show_tab_monitoring = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_diagnostic") {
                        self.settings.show_tab_diagnostic = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_updates") {
                        self.settings.show_tab_updates = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_telegram") {
                        self.settings.show_tab_telegram = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_outbounds") {
                        self.settings.show_tab_outbounds = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_conditions") {
                        self.settings.show_tab_conditions = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_balancers") {
                        self.settings.show_tab_balancers = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_settings_dns") {
                        self.settings.show_tab_settings_dns = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_settings_network") {
                        self.settings.show_tab_settings_network = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_settings_services") {
                        self.settings.show_tab_settings_services = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_settings_advanced") {
                        self.settings.show_tab_settings_advanced = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_settings_ai") {
                        self.settings.show_tab_settings_ai = parse_bool(v);
                    }
                    if let Some(v) = b.opt("show_tab_settings_updates") {
                        self.settings.show_tab_settings_updates = parse_bool(v);
                    }
                    if let Some(v) = b.opt("disable_quic_mode") {
                        let m = v.trim().to_ascii_lowercase();
                        match m.as_str() {
                            "all" => {
                                self.settings.disable_quic = true;
                                self.settings.disable_quic_mode = "all".to_string();
                            }
                            "tunneled" | "proxied" => {
                                self.settings.disable_quic = true;
                                self.settings.disable_quic_mode = "tunneled".to_string();
                            }
                            "off" => {
                                self.settings.disable_quic = false;
                                self.settings.disable_quic_mode = "off".to_string();
                            }
                            _ => {
                                self.settings.disable_quic_mode = m;
                            }
                        }
                    }
                    if let Some(v) = b.opt("disable_quic") {
                        let norm = v.trim().to_ascii_lowercase();
                        match norm.as_str() {
                            "all" => {
                                self.settings.disable_quic = true;
                                self.settings.disable_quic_mode = "all".to_string();
                            }
                            "tunneled" | "proxied" => {
                                self.settings.disable_quic = true;
                                self.settings.disable_quic_mode = "tunneled".to_string();
                            }
                            "0" | "false" | "no" | "off" => {
                                self.settings.disable_quic = false;
                                self.settings.disable_quic_mode = "off".to_string();
                            }
                            _ => {
                                self.settings.disable_quic = true;
                                if matches!(self.settings.disable_quic_mode.as_str(), "" | "off") {
                                    self.settings.disable_quic_mode = "all".to_string();
                                }
                            }
                        }
                    }
                    if let Some(v) = b.opt("block_doh") {
                        self.settings.block_doh = parse_bool(v);
                    }
                    if let Some(v) = b.opt("dns_intercept_all") {
                        let mode = normalize_auto_mode(v);
                        self.settings.dns_intercept_all_mode = mode.clone();
                        self.settings.dns_intercept_all = mode == "1";
                    }
                    if let Some(v) = b.opt("webrtc_leak_protect") {
                        let mode = normalize_auto_mode(v);
                        self.settings.webrtc_leak_protect_mode = mode.clone();
                        self.settings.webrtc_leak_protect = mode == "1";
                    }
                    if let Some(raw_exc) = b
                        .opt("webrtc_stun_exceptions_json")
                        .or_else(|| b.opt("webrtc_stun_exceptions"))
                        && let Some(parsed) = parse_webrtc_stun_exceptions_json(raw_exc)
                    {
                        self.settings.webrtc_stun_exceptions = parsed;
                    }
                    if let Some(v) = b.opt("tailscale_web_access") {
                        self.settings.tailscale_web_access = normalize_auto_mode(v);
                    }
                    if let Some(v) = b.opt("luci_launcher_url") {
                        self.settings.luci_launcher_url = normalize_luci_launcher_url(v);
                    }
                    if let Some(v) = b.opt("luci_launcher_auto_open") {
                        self.settings.luci_launcher_auto_open = parse_bool(v);
                    }
                    if let Some(v) = b.opt("route_router_traffic") {
                        self.settings.route_router_traffic = parse_bool(v);
                    }
                    if let Some(v) = b.opt("route_router_traffic_section") {
                        self.settings.route_router_traffic_section = v.to_string();
                    }
                    if let Some(v) = b.opt("wifi_calling_direct") {
                        self.settings.wifi_calling_direct = parse_bool(v);
                    }
                    if let Some(v) = b.opt("corporate_vpn_direct") {
                        self.settings.corporate_vpn_direct = parse_bool(v);
                    }
                    let corp_gws = b.list("corporate_vpn_gateways");
                    if !corp_gws.is_empty()
                        || (reset_omitted_fields && has_key("corporate_vpn_gateways"))
                    {
                        self.settings.corporate_vpn_gateways = corp_gws;
                    }
                    if let Some(v) = b.opt("isolate_p2p").or_else(|| b.opt("torrent_isolation")) {
                        self.settings.isolate_p2p = parse_bool(v);
                    }
                    if let Some(v) = b.opt("bittorrent_policy") {
                        self.settings.bittorrent_policy = v.to_string();
                    }
                    if let Some(v) = b.opt("p2p_ports") {
                        self.settings.p2p_ports = v.to_string();
                    }
                    if let Some(v) = b.opt("direct_bypass_enabled") {
                        self.settings.direct_bypass_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("direct_bypass_port").and_then(|s| s.parse().ok()) {
                        self.settings.direct_bypass_port = v;
                    }
                    if let Some(v) = b
                        .opt("game_console_optimizer")
                        .or_else(|| b.opt("console_gaming_mode"))
                    {
                        self.settings.game_console_optimizer = parse_bool(v);
                    }
                    let gc_ips = b.list("game_console_ips");
                    if !gc_ips.is_empty() || (reset_omitted_fields && has_key("game_console_ips")) {
                        self.settings.game_console_ips = gc_ips;
                    }
                    if let Some(v) = b.opt("exclude_ntp") {
                        self.settings.exclude_ntp = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("torrserver_direct_enabled")
                        .or_else(|| b.opt("torrserver_direct"))
                    {
                        self.settings.torrserver_direct_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("stream_enabled") {
                        self.settings.stream_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("stream_port")
                        .and_then(|s| s.trim().parse::<u16>().ok())
                        && v >= 1
                    {
                        self.settings.stream_port = v;
                    }
                    if let Some(v) = b.opt("enable_watchdog") {
                        self.settings.enable_watchdog = parse_bool(v);
                    }
                    if let Some(v) = b.opt("emergency_direct_bypass") {
                        self.settings.emergency_direct_bypass = parse_bool(v);
                    }
                    if let Some(v) = b.opt("wan_failover_enabled") {
                        self.settings.wan_failover_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("wan_failover_failure_threshold")
                        .and_then(|s| s.parse().ok())
                    {
                        self.settings.wan_failover_failure_threshold = v;
                    }
                    if let Some(v) = b
                        .opt("wan_failover_recovery_threshold")
                        .and_then(|s| s.parse().ok())
                    {
                        self.settings.wan_failover_recovery_threshold = v;
                    }
                    if let Some(v) = b.opt("section_failover_enabled") {
                        self.settings.section_failover_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("section_failover_threshold")
                        .and_then(|s| s.parse().ok())
                    {
                        self.settings.section_failover_threshold = v;
                    }
                    if let Some(v) = b.opt("service_health_mode") {
                        self.settings.service_health_mode = v.to_string();
                    }
                    if let Some(v) = b.opt("self_heal_mode") {
                        self.settings.self_heal_mode = normalize_self_heal_mode(v).to_string();
                    }
                    if let Some(v) = b.opt("adaptive_probes_enabled") {
                        self.settings.adaptive_probes_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("wan_failover_primary") {
                        self.settings.wan_failover_primary = v.to_string();
                    }
                    if let Some(v) = b.opt("wan_failover_backup") {
                        self.settings.wan_failover_backup = v.to_string();
                    }
                    let wf_hosts = b.list("wan_failover_probe_hosts");
                    if !wf_hosts.is_empty()
                        || (reset_omitted_fields && has_key("wan_failover_probe_hosts"))
                    {
                        self.settings.wan_failover_probe_hosts = wf_hosts;
                    }
                    if let Some(v) = b.opt("recovery_bypass") {
                        self.settings.recovery_bypass = parse_bool(v);
                    }
                    if let Some(v) = b.opt("router_name") {
                        self.settings.router_name = v.trim().to_string();
                    } else if reset_omitted_fields {
                        self.settings.router_name.clear();
                    }
                    if let Some(v) = b.opt("memory_limit_mb").and_then(|s| s.parse().ok()) {
                        self.settings.memory_limit_mb = v;
                    }
                    if let Some(v) = b.opt("log_level") {
                        self.settings.log_level = normalize_core_log_level(v).to_string();
                    }
                    if let Some(v) = b.opt("smart_detect") {
                        self.settings.smart_detect = parse_bool(v);
                    }
                    if let Some(v) = b.opt("smart_detect_mode") {
                        self.settings.smart_detect_mode = v.to_string();
                    }
                    self.settings.smart_detect_section = b
                        .opt("smart_detect_section")
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    self.settings.smart_detect_sections = b.list("smart_detect_sections");
                    if let Some(v) = b.opt("smart_detect_expand_to_root") {
                        self.settings.smart_detect_expand_to_root = parse_bool(v);
                    }
                    self.settings.smart_detect_exclude = b.list("smart_detect_exclude");
                    self.settings.smart_detect_exclude_lists = b.list("smart_detect_exclude_lists");
                    self.settings.smart_detect_exclude_clients =
                        b.list("smart_detect_exclude_clients");
                    self.settings.smart_detect_exclude_ips = b.list("smart_detect_exclude_ips");
                    if let Some(v) = b.opt("ai_persistent_smart_detect") {
                        self.settings.ai_persistent_smart_detect = parse_bool(v);
                    }
                    if let Some(v) = b.opt("list_update_enabled") {
                        self.settings.list_update_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("update_interval") {
                        self.settings.update_interval = v.to_string();
                    }
                    if let Some(v) = b.opt("github_mirror") {
                        self.settings.github_mirror = v.to_string();
                    }
                    if let Some(v) = b.opt("github_token") {
                        self.settings.github_token = v.to_string();
                    }
                    if let Some(v) = b.opt("download_lists_via_proxy") {
                        self.settings.download_lists_via_proxy = parse_bool(v);
                    }
                    if let Some(v) = b.opt("download_lists_via_proxy_section") {
                        self.settings.download_lists_via_proxy_section = v.to_string();
                    }
                    if let Some(v) = b.opt("download_components_via_proxy") {
                        self.settings.download_components_via_proxy = parse_bool(v);
                    }
                    if let Some(v) = b.opt("download_components_via_proxy_section") {
                        self.settings.download_components_via_proxy_section = v.to_string();
                    }
                    if let Some(v) = b.opt("warp_proxy_section") {
                        self.settings.warp_proxy_section = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("component_update_channel") {
                        self.settings.component_update_channel =
                            crate::updater::normalize_update_channel(v).to_string();
                    }
                    if let Some(v) = b.opt("component_update_check_enabled") {
                        self.settings.component_update_check_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("component_update_check_interval") {
                        self.settings.component_update_check_interval = v.to_string();
                    }
                    if let Some(v) = b.opt("component_auto_update_enabled") {
                        self.settings.component_auto_update_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("component_auto_update_mode") {
                        self.settings.component_auto_update_mode =
                            normalize_component_auto_update_mode(v);
                    }
                    if let Some(v) = b.opt("component_auto_update_time") {
                        self.settings.component_auto_update_time = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("scheduled_core_restart_enabled") {
                        self.settings.scheduled_core_restart_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("scheduled_core_restart_time") {
                        self.settings.scheduled_core_restart_time = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("component_auto_update_window_start") {
                        self.settings.component_auto_update_window_start = v.trim().to_string();
                    } else if reset_omitted_fields {
                        self.settings.component_auto_update_window_start.clear();
                    }
                    if let Some(v) = b.opt("component_auto_update_window_end") {
                        self.settings.component_auto_update_window_end = v.trim().to_string();
                    } else if reset_omitted_fields {
                        self.settings.component_auto_update_window_end.clear();
                    }
                    if let Some(v) = b.opt("component_auto_update_max_connections")
                        && let Ok(n) = v.trim().parse::<u32>()
                    {
                        self.settings.component_auto_update_max_connections = n;
                    }
                    if let Some(v) = b.opt("component_auto_update_max_clients")
                        && let Ok(n) = v.trim().parse::<u32>()
                    {
                        self.settings.component_auto_update_max_clients = n;
                    }
                    let auto_targets = b.list("component_auto_update_targets");
                    if !auto_targets.is_empty()
                        || (reset_omitted_fields && has_key("component_auto_update_targets"))
                    {
                        self.settings.component_auto_update_targets = auto_targets;
                    }
                    if let Some(v) = b.opt("component_backup_enabled") {
                        self.settings.component_backup_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("safe_update_enabled") {
                        self.settings.safe_update_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("safe_update_confirm_mins")
                        .and_then(|s| s.trim().parse::<u16>().ok())
                    {
                        self.settings.safe_update_confirm_mins =
                            normalize_safe_update_confirm_mins(v);
                    }
                    if let Some(v) = b.opt("latency_test_url") {
                        self.settings.latency_test_url = v.to_string();
                    }
                    if let Some(v) = b.opt("latency_test_mode") {
                        self.settings.latency_test_mode = v.to_string();
                    }
                    if let Some(v) = b.opt("auto_heal_enabled") {
                        self.settings.auto_heal_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("auto_heal_interval_mins")
                        .and_then(|s| s.parse().ok())
                    {
                        self.settings.auto_heal_interval_mins = v;
                    }
                    if let Some(v) = b.opt("enable_ai_doctor") {
                        self.settings.enable_ai_doctor = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ai_doctor_provider") {
                        self.settings.ai_doctor_provider = v.to_string();
                    }
                    if let Some(v) = b.opt("ai_doctor_model") {
                        self.settings.ai_doctor_model = v.to_string();
                    }
                    if let Some(v) = b.opt("ai_doctor_api_key") {
                        self.settings.ai_doctor_api_key = v.to_string();
                    }
                    if let Some(v) = b
                        .opt("ai_doctor_custom_url")
                        .or_else(|| b.opt("ai_doctor_base_url"))
                    {
                        self.settings.ai_doctor_custom_url = v.to_string();
                    }
                    if let Some(v) = b.opt("ai_doctor_lang") {
                        self.settings.ai_doctor_lang = v.to_string();
                    }
                    if let Some(v) = b.opt("ai_temperature").and_then(|s| s.parse().ok()) {
                        self.settings.ai_temperature = v;
                    }
                    if let Some(v) = b.opt("ai_max_tokens").and_then(|s| s.parse().ok()) {
                        self.settings.ai_max_tokens = v;
                    }
                    if let Some(v) = b
                        .opt("ai_doctor_timeout")
                        .and_then(|s| s.parse::<u64>().ok())
                    {
                        self.settings.ai_doctor_timeout = v.clamp(10, 300);
                    }
                    if let Some(v) = b.opt("dns_fastest_ip") {
                        self.settings.dns_fastest_ip = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("dns_fastest_ip_timeout_ms")
                        .and_then(|s| s.parse::<u64>().ok())
                    {
                        self.settings.dns_fastest_ip_timeout_ms = v.clamp(50, 5000);
                    }
                    if let Some(v) = b.opt("dns_reverse_mapping") {
                        self.settings.dns_reverse_mapping = parse_bool(v);
                    }
                    let sniff_ips_excluded = b.clean_tokens(&["sniff_ips_excluded"]);
                    if !sniff_ips_excluded.is_empty()
                        || (reset_omitted_fields && has_key("sniff_ips_excluded"))
                    {
                        self.settings.sniff_ips_excluded = sniff_ips_excluded;
                    }
                    let sniff_domains_excluded = b.clean_tokens(&["sniff_domains_excluded"]);
                    if !sniff_domains_excluded.is_empty()
                        || (reset_omitted_fields && has_key("sniff_domains_excluded"))
                    {
                        self.settings.sniff_domains_excluded = sniff_domains_excluded;
                    }
                    if let Some(v) = b.opt("desync_addr_health") {
                        self.settings.desync_addr_health = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("desync_addr_fail_threshold")
                        .and_then(|s| s.parse::<u32>().ok())
                    {
                        self.settings.desync_addr_fail_threshold = v.clamp(1, 10);
                    }
                    if let Some(v) = b
                        .opt("desync_addr_quarantine_secs")
                        .and_then(|s| s.parse::<u64>().ok())
                    {
                        self.settings.desync_addr_quarantine_secs = v.clamp(60, 7200);
                    }
                    if let Some(v) = b.opt("desync_addr_probe_attribution") {
                        self.settings.desync_addr_probe_attribution = parse_bool(v);
                    }
                    if let Some(v) = b.opt("priority_desync_degradation_failover") {
                        self.settings.priority_desync_degradation_failover = parse_bool(v);
                    }
                    if let Some(v) = b.opt("desync_extra") {
                        self.settings.desync_extra = v.to_string();
                    }
                    if let Some(v) = b
                        .opt("ai_metrics_retention_hours")
                        .and_then(|s| s.parse().ok())
                    {
                        self.settings.ai_metrics_retention_hours = v;
                    }
                    if let Some(v) = b.opt("ai_reload_dedup_enabled") {
                        self.settings.ai_reload_dedup_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ai_metrics_enabled") {
                        self.settings.ai_metrics_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ai_smart_cooldowns_enabled") {
                        self.settings.ai_smart_cooldowns_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ai_config_validation_enabled") {
                        self.settings.ai_config_validation_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ai_graceful_degradation_enabled") {
                        self.settings.ai_graceful_degradation_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ai_adaptive_intervals_enabled") {
                        self.settings.ai_adaptive_intervals_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ai_anomaly_detection_enabled") {
                        self.settings.ai_anomaly_detection_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("ai_anomaly_reconnect_threshold")
                        .and_then(|s| s.parse::<u32>().ok())
                    {
                        self.settings.ai_anomaly_reconnect_threshold = v.clamp(1, 1000);
                    }
                    if let Some(v) = b.opt("enable_rag") {
                        self.settings.enable_rag = parse_bool(v);
                    }
                    if let Some(v) = b.opt("qos_priority_engine") {
                        self.settings.qos_priority_engine = v.to_string();
                    }
                    if let Some(v) = b.opt("honeypot_enabled") {
                        self.settings.honeypot_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("decoy_mode") {
                        self.settings.decoy_mode = v.to_string();
                    }
                    if let Some(v) = b.opt("enable_badwan_interface_monitoring") {
                        self.settings.enable_badwan_interface_monitoring = parse_bool(v);
                    }
                    let badwan_ifaces = b.list("badwan_monitored_interfaces");
                    if !badwan_ifaces.is_empty()
                        || (reset_omitted_fields && has_key("badwan_monitored_interfaces"))
                    {
                        self.settings.badwan_monitored_interfaces = badwan_ifaces;
                    }
                    if let Some(v) = b
                        .opt("badwan_reload_delay")
                        .and_then(|s| s.parse::<u32>().ok())
                    {
                        self.settings.badwan_reload_delay = v;
                    }
                    let torr_ports: Vec<u16> = b
                        .list("torrserver_ports")
                        .into_iter()
                        .flat_map(|s| {
                            s.split([',', ' '])
                                .filter_map(|p| p.trim().parse::<u16>().ok())
                                .collect::<Vec<_>>()
                        })
                        .collect();
                    if !torr_ports.is_empty()
                        || (reset_omitted_fields && has_key("torrserver_ports"))
                    {
                        self.settings.torrserver_ports = torr_ports;
                    }
                    if let Some(v) = b.opt("tailscale_enabled") {
                        self.settings.tailscale_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("download_all_presets") {
                        self.settings.download_all_presets = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ai_proxy_health_enabled") {
                        self.settings.ai_proxy_health_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("ai_proxy_health_interval")
                        .and_then(|s| s.parse().ok())
                    {
                        self.settings.ai_proxy_health_interval = v;
                    }
                    if let Some(v) = b
                        .opt("ai_proxy_health_fail_threshold")
                        .and_then(|s| s.parse().ok())
                    {
                        self.settings.ai_proxy_health_fail_threshold = v;
                    }
                    if let Some(v) = b.opt("ai_proxy_health_url") {
                        self.settings.ai_proxy_health_url = v.to_string();
                    }
                    if let Some(v) = b.opt("ai_dns_continuous_enabled") {
                        self.settings.ai_dns_continuous_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("ai_dns_interval").and_then(|s| s.parse().ok()) {
                        self.settings.ai_dns_interval = v;
                    }
                    if let Some(v) = b.opt("server_subscription_enabled") {
                        self.settings.server_subscription_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("server_subscription_token") {
                        self.settings.server_subscription_token = v.to_string();
                    }
                    if let Some(v) = b.opt("server_subscription_host") {
                        self.settings.server_subscription_host = v.to_string();
                    }
                    if let Some(v) = b.opt("server_subscription_format") {
                        self.settings.server_subscription_format = v.to_string();
                    }
                    if let Some(v) = b.opt("server_subscription_title") {
                        self.settings.server_subscription_title = v.to_string();
                    }
                    if let Some(v) = b.opt("server_subscription_mode") {
                        self.settings.server_subscription_mode =
                            if v.trim().eq_ignore_ascii_case("selected") {
                                "selected".to_string()
                            } else {
                                "all".to_string()
                            };
                    }
                    let sub_srvs = b.list("server_subscription_servers");
                    if !sub_srvs.is_empty()
                        || has_key("server_subscription_servers")
                        || (has_key("server_subscription_mode")
                            && self.settings.server_subscription_mode == "selected")
                    {
                        self.settings.server_subscription_servers = sub_srvs;
                    }
                    if let Some(v) = b.opt("server_subscription_scheme") {
                        let s = v.trim().to_ascii_lowercase();
                        self.settings.server_subscription_scheme =
                            if s == "http" { "http" } else { "https" }.to_string();
                    }
                    if let Some(v) = b
                        .opt("server_subscription_port")
                        .and_then(|s| s.trim().parse::<u16>().ok())
                    {
                        self.settings.server_subscription_port = v;
                    }
                    if let Some(v) = b.opt("server_sub_wan_enabled") {
                        self.settings.server_sub_wan_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("server_sub_wan_port")
                        .and_then(|s| s.trim().parse::<u16>().ok())
                    {
                        self.settings.server_sub_wan_port = v;
                    }
                    if let Some(v) = b.opt("server_sub_wan_domain") {
                        self.settings.server_sub_wan_domain = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("server_sub_wan_cert") {
                        self.settings.server_sub_wan_cert = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("server_sub_wan_key") {
                        self.settings.server_sub_wan_key = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("adaptive_checkpoint_enabled") {
                        self.settings.adaptive_checkpoint_enabled = parse_bool(v);
                    }
                    if let Some(v) = b.opt("adaptive_checkpoint_dir") {
                        self.settings.adaptive_checkpoint_dir = v.trim().to_string();
                    }
                    if let Some(v) = b
                        .opt("adaptive_checkpoint_interval_secs")
                        .and_then(|s| s.trim().parse::<u64>().ok())
                    {
                        self.settings.adaptive_checkpoint_interval_secs =
                            crate::adaptive_checkpoints::effective_interval_secs(v);
                    }
                    if let Some(v) = b.opt("agent_api_token") {
                        self.settings.agent_api_token = v.to_string();
                    }
                    if let Some(v) = b
                        .opt("snapshot_enabled")
                        .or_else(|| b.opt("snapshot_enable"))
                    {
                        self.settings.snapshot_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("snapshot_max_count")
                        .or_else(|| b.opt("snapshot_max"))
                        .and_then(|s| s.parse().ok())
                    {
                        self.settings.snapshot_max_count = v;
                    }
                    let cors = b.list("cors_origins");
                    if !cors.is_empty() || (reset_omitted_fields && has_key("cors_origins")) {
                        self.settings.cors_origins = cors;
                    }
                    if let Some(v) = b.opt("session_ttl_secs").and_then(|s| s.parse().ok()) {
                        self.settings.session_ttl_secs = v;
                    }
                    self.applied_migrations = b.list("applied_migrations");
                    self.settings.subscription_engine = "core".to_string();
                    imported += 1;
                }
                #[cfg(feature = "tg-bot")]
                "telegram" => {
                    if reset_omitted_fields {
                        let prev_managed_routers =
                            std::mem::take(&mut self.telegram.managed_routers);
                        self.telegram = TgBotConfig::default();
                        self.telegram.managed_routers = prev_managed_routers;
                    }
                    self.telegram.enabled = b.opt("enabled").is_some_and(parse_bool);
                    self.telegram.bot_token = b.opt("bot_token").unwrap_or("").to_string();
                    let mut id_tokens = b.list("admin_ids");
                    if id_tokens.is_empty() {
                        id_tokens = b.list("allowed_chat_ids");
                    }
                    if id_tokens.is_empty() {
                        id_tokens = b.list("admin_id");
                    }
                    self.telegram.admin_ids = dedup_admin_ids(
                        id_tokens
                            .iter()
                            .flat_map(|s| s.split([',', ' ']))
                            .filter_map(|s| s.trim().parse::<i64>().ok()),
                    );
                    self.telegram.router_name = b.opt("router_name").unwrap_or("").to_string();
                    self.telegram.poll_interval = b
                        .opt("poll_interval")
                        .or_else(|| b.opt("polling_interval"))
                        .and_then(|s| s.trim().parse().ok())
                        .unwrap_or(5);
                    self.telegram.bot_proxy_section =
                        b.opt("bot_proxy_section").unwrap_or("").to_string();
                    if let Some(v) = b.opt("language") {
                        self.telegram.language = v.to_string();
                    }
                    self.telegram.marker_style =
                        b.opt("marker_style").unwrap_or("").trim().to_string();
                    if let Some(v) = b.opt("notify_crash") {
                        self.telegram.notify_crash = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_restart") {
                        self.telegram.notify_restart = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_server_switch") {
                        self.telegram.notify_server_switch = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_subscription") {
                        self.telegram.notify_subscription = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_dns_leak") {
                        self.telegram.notify_dns_leak = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_cert") {
                        self.telegram.notify_cert = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_auto_update") {
                        self.telegram.notify_auto_update = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_honeypot") {
                        self.telegram.notify_honeypot = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_parental") {
                        self.telegram.notify_parental = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_smart_detect") {
                        self.telegram.notify_smart_detect = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_failover") {
                        self.telegram.notify_failover = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_wan") {
                        self.telegram.notify_wan = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_update_available") {
                        self.telegram.notify_update_available = parse_bool(v);
                    }
                    if let Some(v) = b.opt("notify_route_alert") {
                        self.telegram.notify_route_alert = parse_bool(v);
                    }
                    if let Some(v) = b.opt("quiet_hours_enabled") {
                        self.telegram.quiet_hours_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("quiet_hours_start")
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        self.telegram.quiet_hours_start = v.to_string();
                    }
                    if let Some(v) = b
                        .opt("quiet_hours_end")
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        self.telegram.quiet_hours_end = v.to_string();
                    }
                    if let Some(v) = b.opt("webhook_secret") {
                        self.telegram.webhook_secret = v.to_string();
                    }
                    if let Some(v) = b.opt("bot_direct_fallback") {
                        self.telegram.bot_direct_fallback = parse_bool(v);
                    }
                    if let Some(v) = b.opt("fallback_socks") {
                        self.telegram.fallback_socks = v.trim().to_string();
                    }
                    if let Some(v) = b.opt("daily_report_enabled") {
                        self.telegram.daily_report_enabled = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("daily_report_hour")
                        .and_then(|s| s.trim().parse::<u8>().ok())
                    {
                        self.telegram.daily_report_hour = v.min(23);
                    }
                    if let Some(v) = b.opt("notify_fleet") {
                        self.telegram.notify_fleet = parse_bool(v);
                    }
                    if let Some(v) = b
                        .opt("alert_cooldown_secs")
                        .and_then(|s| s.trim().parse::<u32>().ok())
                    {
                        self.telegram.alert_cooldown_secs = v.clamp(30, 86_400);
                    }
                    if let Some(v) = b.opt("quiet_hours_critical_bypass") {
                        self.telegram.quiet_hours_critical_bypass = parse_bool(v);
                    }
                    imported += 1;
                }
                "condition" => {
                    let domains = b.explicit_domain_tokens();
                    let domains_raw = b.raw_text_with_comments(
                        &[
                            "domain",
                            "domains",
                            "domain_suffix",
                            "domain_suffix_text",
                            "domain_text",
                        ],
                        &domains,
                    );
                    let user_domains = b.clean_tokens(&["user_domains", "user_domains_text"]);
                    let user_subnets = b.explicit_subnet_tokens();
                    let user_subnets_raw = b.raw_text_with_comments(
                        &["ip_cidr", "user_subnets", "ip_cidrs", "subnets"],
                        &user_subnets,
                    );
                    let mut children = Vec::new();
                    let push_unique_trimmed = |target: &mut Vec<String>, items: Vec<String>| {
                        for item in items {
                            let trimmed = item.trim();
                            if !trimmed.is_empty()
                                && !target.iter().any(|existing| existing == trimmed)
                            {
                                target.push(trimmed.to_string());
                            }
                        }
                    };
                    if b.lists.contains_key("members") || b.options.contains_key("members") {
                        push_unique_trimmed(&mut children, b.list("members"));
                    } else {
                        push_unique_trimmed(&mut children, b.list("children"));
                        push_unique_trimmed(&mut children, b.list("condition_refs"));
                    }
                    let raw_ctype = b
                        .opt("condition_type")
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase();
                    let raw_op = b.opt("operator").unwrap_or("").trim().to_ascii_lowercase();
                    let condition_type = if raw_ctype == "composite" {
                        match raw_op.as_str() {
                            "or" | "any" => "any".to_string(),
                            "not" => "not".to_string(),
                            _ => "all".to_string(),
                        }
                    } else if !raw_ctype.is_empty() {
                        raw_ctype
                    } else if !raw_op.is_empty() {
                        match raw_op.as_str() {
                            "and" => "all".to_string(),
                            "or" => "any".to_string(),
                            other => other.to_string(),
                        }
                    } else {
                        "atomic".to_string()
                    };
                    let mut time_window = b.opt("time_window").unwrap_or("").trim().to_string();
                    if time_window.is_empty()
                        && let (Some(st), Some(et)) = (b.opt("start_time"), b.opt("end_time"))
                        && !st.trim().is_empty()
                        && !et.trim().is_empty()
                    {
                        let days = b.list("days");
                        time_window = if days.is_empty() {
                            format!("{}-{}", st.trim(), et.trim())
                        } else {
                            format!("{} {}-{}", days.join(","), st.trim(), et.trim())
                        };
                    }
                    let (comm_subnets, extra_comm_lists) = b.community_subnets_and_lists();
                    let mut comm_lists = b.list("community_lists");
                    for c in extra_comm_lists {
                        if !comm_lists.contains(&c) {
                            comm_lists.push(c);
                        }
                    }
                    // The UCI mirror uses `source_ip_cidr`. A stale `client_ips` key
                    // left by older builds must not resurrect removed addresses.
                    let client_ip_tokens = if b.lists.contains_key("source_ip_cidr")
                        || b.options.contains_key("source_ip_cidr")
                    {
                        b.clean_tokens(&["source_ip_cidr"])
                    } else {
                        b.clean_tokens(&["client_ips", "source_ip_cidr"])
                    };
                    self.conditions.push(TrafficCondition {
                        id: b.name.clone(),
                        enabled: b.opt("enabled").is_none_or(parse_bool),
                        name: b.opt("name").unwrap_or(&b.name).to_string(),
                        condition_type,
                        children,
                        community_lists: comm_lists,
                        community_subnets: comm_subnets,
                        domains,
                        domains_raw,
                        user_domains,
                        exclude_domains: b.excluded_domain_tokens(),
                        user_subnets,
                        user_subnets_raw,
                        exclude_subnets: b.clean_tokens(&["exclude_subnets"]),
                        asn_list: b.clean_tokens(&["asn_list"]),
                        remote_domain_lists: b.clean_tokens(&[
                            "rule_set",
                            "remote_domain_lists",
                            "local_domain_lists",
                            "rule_set_urls",
                        ]),
                        rule_set: b.clean_tokens(&[
                            "rule_set",
                            "remote_domain_lists",
                            "local_domain_lists",
                            "rule_set_urls",
                        ]),
                        rule_set_with_subnets: b.clean_tokens(&["rule_set_with_subnets"]),
                        remote_subnet_lists: b.clean_tokens(&[
                            "domain_ip_lists",
                            "remote_subnet_lists",
                            "local_subnet_lists",
                        ]),
                        domain_ip_lists: b.clean_tokens(&[
                            "domain_ip_lists",
                            "remote_subnet_lists",
                            "local_subnet_lists",
                        ]),
                        geoip_codes: b.clean_tokens(&["geoip_country", "geoip_codes"]),
                        geoip_mode: b.opt("geoip_mode").unwrap_or("include").to_string(),
                        geosite_codes: b.clean_tokens(&["geosite_codes"]),
                        client_ips: client_ip_tokens
                            .iter()
                            .filter(|t| !is_mac_address(t))
                            .cloned()
                            .collect(),
                        exclude_client_ips: b.clean_tokens(&["excluded_ips"]),
                        ports: b.list("ports"),
                        source_ports: b.list("source_ports"),
                        exclude_ports: b.list("exclude_ports"),
                        l4_proto: b.opt("l4_proto").unwrap_or("").to_string(),
                        protocol: b.list("protocol"),
                        excluded_protocol: b.list("excluded_protocol"),
                        dscp: b.list("dscp"),
                        time_window,
                        expression: b.opt("expression").unwrap_or("").to_string(),
                        invert: b.opt("invert").is_some_and(parse_bool),
                        fully_routed_ips: b.clean_tokens(&["fully_routed_ips"]),
                        source_macs: collect_normalized_lladdrs(
                            b.clean_tokens(&["source_macs"])
                                .iter()
                                .chain(client_ip_tokens.iter()),
                        ),
                        source_policies: b.clean_tokens(&["source_policies", "source_policy"]),
                        resolved_policy_macs: Vec::new(),
                        unresolved_source_policies: Vec::new(),
                        source_hostnames: b.clean_tokens(&["source_hostnames", "source_hostname"]),
                        source_inbounds: b.csv_list("source_inbounds"),
                        override_address: b
                            .opt("override_address")
                            .unwrap_or("")
                            .trim()
                            .to_string(),
                        override_port: b
                            .opt("override_port")
                            .and_then(|s| s.trim().parse::<u16>().ok())
                            .unwrap_or(0),
                        udp_timeout: b.opt("udp_timeout").unwrap_or("").trim().to_string(),
                        clash_modes: b.clean_tokens(&["clash_modes", "clash_mode"]),
                        use_inline_ruleset: b.opt("use_inline_ruleset").is_some_and(parse_bool),
                    });
                    imported += 1;
                }
                "balancer" | "urltest" | "priority_group" => {}
                "outbound_source" => {
                    let stype = b.opt("source_type").unwrap_or("subscription").to_string();
                    let mut urls = b.list("subscription_urls");
                    if let Some(u) = b.opt("url").map(str::trim).filter(|s| !s.is_empty())
                        && urls.len() <= 1
                    {
                        urls = vec![u.to_string()];
                    }
                    let mut proxy_links = b.list("proxy_links");
                    for opt_key in ["links", "uri", "proxy_uri"] {
                        if let Some(raw_links) = b.opt(opt_key) {
                            for line in raw_links.lines() {
                                let t = line.trim();
                                if !t.is_empty()
                                    && !t.starts_with('#')
                                    && !proxy_links.contains(&t.to_string())
                                {
                                    proxy_links.push(t.to_string());
                                }
                            }
                        }
                    }
                    let preset = b.opt("desync_preset").unwrap_or("adaptive").to_string();
                    let auto_tune = b
                        .opt("desync_auto_tune")
                        .map(parse_bool)
                        .unwrap_or_else(|| preset == "adaptive" || preset == "auto");
                    let fake_sni = b.opt("desync_fake_sni").unwrap_or("").to_string();
                    let mut sni_pool = b.csv_list("desync_sni_pool");
                    if !fake_sni.is_empty() && !sni_pool.contains(&fake_sni) {
                        sni_pool.push(fake_sni.clone());
                    }

                    let mut src = OutboundSource {
                        id: b.name.clone(),
                        enabled: b.opt("enabled").is_none_or(parse_bool),
                        name: b.opt("name").unwrap_or(&b.name).to_string(),
                        source_type: stype.clone(),
                        subscription_urls: urls,
                        merged_subscription_ids: b.list("merged_subscription_ids"),
                        subscription_update_enabled: b
                            .opt("subscription_update_enabled")
                            .is_none_or(parse_bool),
                        subscription_update_interval: b
                            .opt("subscription_update_interval")
                            .unwrap_or("3h")
                            .to_string(),
                        subscription_update_jitter: b
                            .opt("subscription_update_jitter")
                            .unwrap_or("")
                            .to_string(),
                        subscription_insecure: b
                            .opt("subscription_insecure")
                            .is_some_and(parse_bool),
                        proxy_links,
                        outbound_jsons: b.raw_list("outbound_jsons"),
                        custom_json: b
                            .opt("custom_json")
                            .or_else(|| b.opt("outbound_json"))
                            .unwrap_or("")
                            .to_string(),
                        interface_name: b
                            .opt("interface_name")
                            .or_else(|| b.opt("interface"))
                            .unwrap_or("")
                            .to_string(),
                        method: b
                            .opt("method")
                            .or_else(|| b.opt("cipher"))
                            .unwrap_or("")
                            .to_string(),
                        flow: b.opt("flow").unwrap_or("").to_string(),
                        transport: b.opt("transport").unwrap_or("").to_string(),
                        transport_path: b.opt("transport_path").unwrap_or("").to_string(),
                        transport_host: b.opt("transport_host").unwrap_or("").to_string(),
                        plugin: b.opt("plugin").unwrap_or("").to_string(),
                        plugin_opts: b.opt("plugin_opts").unwrap_or("").to_string(),
                        kcp_header_type: b.opt("kcp_header_type").unwrap_or("").to_string(),
                        kcp_seed: b.opt("kcp_seed").unwrap_or("").to_string(),
                        kcp_mtu: b.opt("kcp_mtu").and_then(|s| s.parse().ok()).unwrap_or(0),
                        kcp_tti: b.opt("kcp_tti").and_then(|s| s.parse().ok()).unwrap_or(0),
                        kcp_uplink_capacity: b
                            .opt("kcp_uplink_capacity")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        kcp_downlink_capacity: b
                            .opt("kcp_downlink_capacity")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        kcp_congestion: b.opt("kcp_congestion").is_some_and(parse_bool),
                        kcp_read_buffer_size: b
                            .opt("kcp_read_buffer_size")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        kcp_write_buffer_size: b
                            .opt("kcp_write_buffer_size")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        kcp_raw: b.opt("kcp_raw").is_some_and(parse_bool),
                        reality_public_key: b.opt("reality_public_key").unwrap_or("").to_string(),
                        reality_short_id: b.opt("reality_short_id").unwrap_or("").to_string(),
                        tcp_fast_open: b.opt("tcp_fast_open").is_some_and(parse_bool),
                        multiplex_enabled: b.opt("multiplex_enabled").is_some_and(parse_bool),
                        multiplex_protocol: b
                            .opt("multiplex_protocol")
                            .unwrap_or("h2mux")
                            .to_string(),
                        multiplex_max_connections: b
                            .opt("multiplex_max_connections")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        multiplex_padding: b.opt("multiplex_padding").is_some_and(parse_bool),
                        sni: b.opt("sni").unwrap_or("").to_string(),
                        insecure: b.opt("insecure").is_some_and(parse_bool),
                        tls_fingerprint: b
                            .opt("tls_fingerprint")
                            .or_else(|| b.opt("client_fingerprint"))
                            .unwrap_or("")
                            .to_string(),
                        tls_fragment_mode: b
                            .opt("tls_fragment_mode")
                            .or_else(|| b.opt("subscription_tls_fragment_mode"))
                            .unwrap_or("")
                            .to_string(),
                        tcp_fragment_length: b
                            .opt("tcp_fragment_length")
                            .or_else(|| b.opt("subscription_tcp_fragment_length"))
                            .unwrap_or("")
                            .to_string(),
                        tcp_fragment_delay: b
                            .opt("tcp_fragment_delay")
                            .or_else(|| b.opt("subscription_tcp_fragment_delay"))
                            .unwrap_or("")
                            .to_string(),
                        outbound_detour_enabled: b
                            .opt("outbound_detour_enabled")
                            .is_some_and(parse_bool),
                        outbound_detour_section: b
                            .opt("outbound_detour_section")
                            .or_else(|| b.opt("detour"))
                            .unwrap_or("")
                            .to_string(),
                        bind_interface: b.opt("bind_interface").unwrap_or("").to_string(),
                        amnezia_configs: b.list("amnezia_configs"),
                        amnezia_conf_text: b.opt("amnezia_conf_text").unwrap_or("").to_string(),
                        amnezia_premium_key: b.opt("amnezia_premium_key").unwrap_or("").to_string(),
                        amnezia_premium_endpoint: b
                            .opt("amnezia_premium_endpoint")
                            .unwrap_or("")
                            .to_string(),
                        amnezia_premium_public_key: b
                            .opt("amnezia_premium_public_key")
                            .unwrap_or("")
                            .to_string(),
                        amnezia_premium_protocol: b
                            .opt("amnezia_premium_protocol")
                            .unwrap_or("")
                            .to_string(),
                        amnezia_premium_countries: {
                            let mut out = Vec::new();
                            let raw_items = b.list("amnezia_premium_countries");
                            let raw_iter: Vec<&str> = if raw_items.is_empty() {
                                b.opt("amnezia_premium_countries")
                                    .map(|s| s.split([',', ' ', '\n', '\r', ';']).collect())
                                    .unwrap_or_default()
                            } else {
                                raw_items
                                    .iter()
                                    .flat_map(|s| s.split([',', ' ', '\n', '\r', ';']))
                                    .collect()
                            };
                            for part in raw_iter {
                                let cc = part.trim().to_ascii_uppercase();
                                if !cc.is_empty() && !out.iter().any(|x| x == &cc) {
                                    out.push(cc);
                                }
                            }
                            out
                        },
                        amnezia_device_uuid: b.opt("amnezia_device_uuid").unwrap_or("").to_string(),
                        amnezia_wg_privkey: b.opt("amnezia_wg_privkey").unwrap_or("").to_string(),
                        amnezia_xray_uuid: b.opt("amnezia_xray_uuid").unwrap_or("").to_string(),
                        amnezia_premium_meta: b
                            .opt("amnezia_premium_meta")
                            .and_then(|raw| {
                                crate::store::from_json_str_via_value::<AmneziaPremiumMeta>(raw)
                                    .ok()
                            })
                            .map(Box::new),
                        awg_version: b.opt("awg_version").unwrap_or("").to_string(),
                        awg_keepalive: b.opt("awg_keepalive").unwrap_or("").to_string(),
                        awg_jc: b.opt("awg_jc").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_jmin: b.opt("awg_jmin").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_jmax: b.opt("awg_jmax").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_s1: b.opt("awg_s1").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_s2: b.opt("awg_s2").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_s3: b.opt("awg_s3").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_s4: b.opt("awg_s4").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_h1: b.opt("awg_h1").unwrap_or("").to_string(),
                        awg_h2: b.opt("awg_h2").unwrap_or("").to_string(),
                        awg_h3: b.opt("awg_h3").unwrap_or("").to_string(),
                        awg_h4: b.opt("awg_h4").unwrap_or("").to_string(),
                        awg_i1: b.opt("awg_i1").unwrap_or("").to_string(),
                        awg_i2: b.opt("awg_i2").unwrap_or("").to_string(),
                        awg_i3: b.opt("awg_i3").unwrap_or("").to_string(),
                        awg_i4: b.opt("awg_i4").unwrap_or("").to_string(),
                        awg_i5: b.opt("awg_i5").unwrap_or("").to_string(),
                        awg_j1: b.opt("awg_j1").unwrap_or("").to_string(),
                        awg_j2: b.opt("awg_j2").unwrap_or("").to_string(),
                        awg_j3: b.opt("awg_j3").unwrap_or("").to_string(),
                        awg_itime: b.opt("awg_itime").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_header_protection_key: b
                            .opt("awg_header_protection_key")
                            .unwrap_or("")
                            .to_string(),
                        awg_content_padding_addition: b
                            .opt("awg_content_padding_addition")
                            .unwrap_or("")
                            .to_string(),
                        awg_random_trailers: b.opt("awg_random_trailers").is_some_and(parse_bool),
                        awg_disable_cookies: b.opt("awg_disable_cookies").is_some_and(parse_bool),
                        awg_rekey_after_time: b
                            .opt("awg_rekey_after_time")
                            .unwrap_or("")
                            .to_string(),
                        awg_rekey_timeout: b.opt("awg_rekey_timeout").unwrap_or("").to_string(),
                        awg_reject_after_time: b
                            .opt("awg_reject_after_time")
                            .unwrap_or("")
                            .to_string(),
                        awg_keepalive_timeout: b
                            .opt("awg_keepalive_timeout")
                            .unwrap_or("")
                            .to_string(),
                        awg_max_handshake_attempts: b
                            .opt("awg_max_handshake_attempts")
                            .unwrap_or("")
                            .to_string(),
                        hop_interval: b.opt("hop_interval").unwrap_or("").to_string(),
                        hop_interval_max: b.opt("hop_interval_max").unwrap_or("").to_string(),
                        warp_device_id: b.opt("warp_device_id").unwrap_or("").to_string(),
                        warp_access_token: b.opt("warp_access_token").unwrap_or("").to_string(),
                        warp_local_address: b.csv_list_any(&["warp_local_address"]).join(", "),
                        warp_ipv4: b.opt("warp_ipv4").unwrap_or("").to_string(),
                        warp_ipv6: b.opt("warp_ipv6").unwrap_or("").to_string(),
                        warp_peer_public_key: b
                            .opt("warp_peer_public_key")
                            .unwrap_or("")
                            .to_string(),
                        warp_reserved: b.opt("warp_reserved").unwrap_or("").to_string(),
                        warp_mtu: b.opt("warp_mtu").and_then(|s| s.parse().ok()).unwrap_or(0),
                        warp_fake_packets: b.opt("warp_fake_packets").unwrap_or("").to_string(),
                        warp_fake_packets_size: b
                            .opt("warp_fake_packets_size")
                            .unwrap_or("")
                            .to_string(),
                        warp_fake_packets_delay: b
                            .opt("warp_fake_packets_delay")
                            .unwrap_or("")
                            .to_string(),
                        warp_fake_packets_mode: b
                            .opt("warp_fake_packets_mode")
                            .unwrap_or("")
                            .to_string(),
                        warp_auto_protocol: b.opt("warp_auto_protocol").unwrap_or("").to_string(),
                        warp_auto_count: b
                            .opt("warp_auto_count")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        warp_auto_interval_mins: b
                            .opt("warp_auto_interval_mins")
                            .and_then(|s| s.trim().parse::<u32>().ok()),
                        warp_auto_replace_degraded: b
                            .opt("warp_auto_replace_degraded")
                            .is_some_and(parse_bool),
                        warp_auto_scanner: b.opt("warp_auto_scanner").unwrap_or("").to_string(),
                        warp_auto_sni: b
                            .opt("warp_auto_sni")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_jc: b
                            .opt("warp_auto_awg_jc")
                            .and_then(|s| s.trim().parse::<u16>().ok()),
                        warp_auto_awg_jmin: b
                            .opt("warp_auto_awg_jmin")
                            .and_then(|s| s.trim().parse::<u16>().ok()),
                        warp_auto_awg_jmax: b
                            .opt("warp_auto_awg_jmax")
                            .and_then(|s| s.trim().parse::<u16>().ok()),
                        warp_auto_awg_s1: b
                            .opt("warp_auto_awg_s1")
                            .and_then(|s| s.trim().parse::<u16>().ok()),
                        warp_auto_awg_s2: b
                            .opt("warp_auto_awg_s2")
                            .and_then(|s| s.trim().parse::<u16>().ok()),
                        warp_auto_awg_s3: b
                            .opt("warp_auto_awg_s3")
                            .and_then(|s| s.trim().parse::<u16>().ok()),
                        warp_auto_awg_s4: b
                            .opt("warp_auto_awg_s4")
                            .and_then(|s| s.trim().parse::<u16>().ok()),
                        warp_auto_awg_h1: b
                            .opt("warp_auto_awg_h1")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_h2: b
                            .opt("warp_auto_awg_h2")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_h3: b
                            .opt("warp_auto_awg_h3")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_h4: b
                            .opt("warp_auto_awg_h4")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_mtu: b
                            .opt("warp_auto_awg_mtu")
                            .and_then(|s| s.trim().parse::<u16>().ok()),
                        warp_auto_awg_j1: b
                            .opt("warp_auto_awg_j1")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_j2: b
                            .opt("warp_auto_awg_j2")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_j3: b
                            .opt("warp_auto_awg_j3")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_i1: b
                            .opt("warp_auto_awg_i1")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_i2: b
                            .opt("warp_auto_awg_i2")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_i3: b
                            .opt("warp_auto_awg_i3")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_i4: b
                            .opt("warp_auto_awg_i4")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_awg_i5: b
                            .opt("warp_auto_awg_i5")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        warp_auto_custom_targets: b.csv_list("warp_auto_custom_targets"),
                        warp_auto_conservative: b.opt("warp_auto_conservative").map(parse_bool),
                        warp_auto_pinned_slots: b
                            .csv_list("warp_auto_pinned_slots")
                            .into_iter()
                            .filter_map(|v| v.parse::<u8>().ok())
                            .collect(),
                        warp_auto_include_colos: b.csv_list("warp_auto_include_colos"),
                        warp_auto_exclude_colos: b.csv_list("warp_auto_exclude_colos"),
                        warp_auto_include_colo_countries: b
                            .csv_list("warp_auto_include_colo_countries"),
                        warp_auto_exclude_colo_countries: b
                            .csv_list("warp_auto_exclude_colo_countries"),
                        warp_auto_include_exit_countries: b
                            .csv_list("warp_auto_include_exit_countries"),
                        warp_auto_exclude_exit_countries: b
                            .csv_list("warp_auto_exclude_exit_countries"),
                        warp_auto_min_data_kb: b
                            .opt("warp_auto_min_data_kb")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        warp_auto_check_youtube: b
                            .opt("warp_auto_check_youtube")
                            .is_some_and(parse_bool),
                        warp_auto_check_discord: b
                            .opt("warp_auto_check_discord")
                            .is_some_and(parse_bool),
                        warp_auto_check_telegram: b
                            .opt("warp_auto_check_telegram")
                            .is_some_and(parse_bool),
                        warp_auto_check_custom_url: b
                            .opt("warp_auto_check_custom_url")
                            .unwrap_or("")
                            .to_string(),
                        warp_auto_services: b.csv_list("warp_auto_services"),
                        warp_auto_match_mode: b
                            .opt("warp_auto_match_mode")
                            .unwrap_or("")
                            .to_string(),
                        warp_auto_resource_tier: b
                            .opt("warp_auto_resource_tier")
                            .unwrap_or("")
                            .to_string(),
                        fptn_access_token: b
                            .opt("fptn_access_token")
                            .or_else(|| b.opt("access_token"))
                            .or_else(|| b.opt("service_token"))
                            .unwrap_or("")
                            .to_string(),
                        fptn_sni: b
                            .opt("fptn_sni")
                            .or_else(|| b.opt("sni"))
                            .unwrap_or("")
                            .to_string(),
                        fptn_bypass_method: b
                            .opt("fptn_bypass_method")
                            .or_else(|| b.opt("bypass_method"))
                            .unwrap_or("")
                            .to_string(),
                        fptn_preferred_server: b
                            .opt("fptn_preferred_server")
                            .or_else(|| b.opt("preferred_server"))
                            .unwrap_or("")
                            .to_string(),
                        openvpn_proto: b.opt("openvpn_proto").unwrap_or("").to_string(),
                        openvpn_cipher: b.opt("openvpn_cipher").unwrap_or("").to_string(),
                        openvpn_auth: b.opt("openvpn_auth").unwrap_or("").to_string(),
                        openvpn_mtu: b
                            .opt("openvpn_mtu")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        openvpn_ca: b.opt("openvpn_ca").unwrap_or("").to_string(),
                        openvpn_cert: b.opt("openvpn_cert").unwrap_or("").to_string(),
                        openvpn_key: b.opt("openvpn_key").unwrap_or("").to_string(),
                        openvpn_tls_auth: b.opt("openvpn_tls_auth").unwrap_or("").to_string(),
                        openvpn_tls_crypt: b.opt("openvpn_tls_crypt").unwrap_or("").to_string(),
                        openvpn_key_direction: b
                            .opt("openvpn_key_direction")
                            .unwrap_or("")
                            .to_string(),
                        openvpn_config: b.opt("openvpn_config").unwrap_or("").to_string(),
                        anytls_alpn: b.list("anytls_alpn"),
                        anytls_idle_session_check_interval: b
                            .opt("anytls_idle_session_check_interval")
                            .unwrap_or("")
                            .to_string(),
                        anytls_idle_session_timeout: b
                            .opt("anytls_idle_session_timeout")
                            .unwrap_or("")
                            .to_string(),
                        anytls_min_idle_session: b
                            .opt("anytls_min_idle_session")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        snell_version: b
                            .opt("snell_version")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        snell_obfs: b.opt("snell_obfs").unwrap_or("").to_string(),
                        snell_obfs_host: b.opt("snell_obfs_host").unwrap_or("").to_string(),
                        snell_uot: b.opt("snell_uot").is_some_and(parse_bool),
                        mieru_multiplexing: b.opt("mieru_multiplexing").unwrap_or("").to_string(),
                        mieru_handshake_mode: b
                            .opt("mieru_handshake_mode")
                            .unwrap_or("")
                            .to_string(),
                        mieru_traffic_pattern: b
                            .opt("mieru_traffic_pattern")
                            .unwrap_or("")
                            .to_string(),
                        naive_quic: b.opt("naive_quic").is_some_and(parse_bool),
                        naive_quic_congestion_control: b
                            .opt("naive_quic_congestion_control")
                            .unwrap_or("")
                            .to_string(),
                        naive_insecure_concurrency: b
                            .opt("naive_insecure_concurrency")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        naive_extra_headers: b.opt("naive_extra_headers").unwrap_or("").to_string(),
                        masque_vhttp: b.opt("masque_vhttp").is_some_and(|v| {
                            parse_bool(v)
                                || matches!(
                                    v.trim().to_ascii_lowercase().as_str(),
                                    "auto" | "h3" | "h2"
                                )
                        }) || b.opt("masque_vhttp_mode").is_some_and(|v| {
                            matches!(v.trim().to_ascii_lowercase().as_str(), "auto" | "h3" | "h2")
                        }),
                        masque_vhttp_mode: b
                            .opt("masque_vhttp_mode")
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .or_else(|| {
                                b.opt("masque_vhttp").and_then(|v| {
                                    let low = v.trim().to_ascii_lowercase();
                                    matches!(low.as_str(), "auto" | "h3" | "h2").then_some(low)
                                })
                            })
                            .unwrap_or_default(),
                        masque_profile: b.opt("masque_profile").unwrap_or("").to_string(),
                        masque_private_key: b.opt("masque_private_key").unwrap_or("").to_string(),
                        masque_public_key: b.opt("masque_public_key").unwrap_or("").to_string(),
                        masque_ipv6: b.opt("masque_ipv6").unwrap_or("").to_string(),
                        masque_uri: b.opt("masque_uri").unwrap_or("").to_string(),
                        masque_mtu: b
                            .opt("masque_mtu")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        masque_sni: b.opt("masque_sni").unwrap_or("").to_string(),
                        masque_configs: b.raw_list("masque_configs"),
                        openconnect_authgroup: b
                            .opt("openconnect_authgroup")
                            .unwrap_or("")
                            .to_string(),
                        shadowtls_version: b
                            .opt("shadowtls_version")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        trusttunnel_quic: b.opt("trusttunnel_quic").is_some_and(parse_bool),
                        trusttunnel_health_check: b
                            .opt("trusttunnel_health_check")
                            .is_some_and(parse_bool),
                        csqtt_server: b.opt_str("csqtt_server"),
                        csqtt_server_port: b.opt_u16(&["csqtt_server_port", "csqtt_port"]),
                        csqtt_password: b.opt_str("csqtt_password"),
                        csqtt_mode: b.opt_str("csqtt_mode"),
                        csqtt_obfs: b.opt_str("csqtt_obfs"),
                        csqtt_raw_port: b.opt_u16(&["csqtt_raw_port"]),
                        csqtt_wg_port: b.opt_u16(&["csqtt_wg_port"]),
                        csqtt_local_port: b.opt_u16(&["csqtt_local_port"]),
                        csqtt_hashes: {
                            let list = b.list("csqtt_hashes");
                            parse_csqtt_hashes_tokens(list.iter().map(String::as_str))
                        },
                        csqtt_workers: b.opt_u16(&["csqtt_workers"]),
                        csqtt_turn_transport: b.opt_str("csqtt_turn_transport"),
                        csqtt_turn_server: b.opt_str("csqtt_turn_server"),
                        csqtt_turn_urls: b.list("csqtt_turn_urls"),
                        csqtt_turn_username: b.opt_str("csqtt_turn_username"),
                        csqtt_turn_password: b.opt_str("csqtt_turn_password"),
                        csqtt_vk_auth_mode: b.opt_str("csqtt_vk_auth_mode"),
                        csqtt_vk_cookie: b.opt_str("csqtt_vk_cookie"),
                        csqtt_vk_client_ids: b.list("csqtt_vk_client_ids"),
                        csqtt_mtu: b.opt_u16(&["csqtt_mtu"]),
                        csqtt_device_id: b.opt_str("csqtt_device_id"),
                        csqtt_uri: {
                            let u = b.opt_str("csqtt_uri");
                            if u.is_empty() {
                                b.opt_str("warp_flow_uri")
                            } else {
                                u
                            }
                        },
                        csqtt_chunk1: b.opt("csqtt_chunk1").is_some_and(parse_bool),
                        csqtt_wg_private_key: b.opt_str("csqtt_wg_private_key"),
                        csqtt_wg_peer_public_key: b.opt_str("csqtt_wg_peer_public_key"),
                        csqtt_wg_address: b.opt_str("csqtt_wg_address"),
                        tor_socks_port: b
                            .opt("tor_socks_port")
                            .and_then(|s| s.parse().ok())
                            .filter(|&p| p > 0)
                            .unwrap_or(if stype == "tor" { 9050 } else { 0 }),
                        tor_bridges: b.list("tor_bridges"),
                        mtproto_telegram_ws: b.opt("mtproto_telegram_ws").is_some_and(parse_bool),
                        mtproto_ws_path: b.opt_str("mtproto_ws_path"),
                        mtproto_ws_fallback: b.opt_str("mtproto_ws_fallback"),
                        mtproto_ws_dc_ips: b.opt_str("mtproto_ws_dc_ips"),
                        mtproto_transport: b.opt_str("mtproto_transport"),
                        tailscale_mode: b.opt("tailscale_mode").unwrap_or("").to_string(),
                        tailscale_auth_key: b.opt("tailscale_auth_key").unwrap_or("").to_string(),
                        tailscale_control_url: b
                            .opt("tailscale_control_url")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_hostname: b.opt("tailscale_hostname").unwrap_or("").to_string(),
                        tailscale_use_exit_node: b
                            .opt("tailscale_exit_node")
                            .or_else(|| b.opt("tailscale_use_exit_node"))
                            .unwrap_or("")
                            .to_string(),
                        tailscale_ephemeral: b.opt("tailscale_ephemeral").is_some_and(parse_bool),
                        tailscale_exit_node_allow_lan_access: b
                            .opt("tailscale_exit_node_allow_lan_access")
                            .is_some_and(parse_bool),
                        tailscale_accept_routes: b
                            .opt("tailscale_accept_routes")
                            .is_none_or(parse_bool),
                        tailscale_advertise_routes: b.csv_list("tailscale_advertise_routes"),
                        tailscale_advertise_exit_node: b
                            .opt("tailscale_advertise_exit_node")
                            .is_some_and(parse_bool),
                        tailscale_accept_dns: b.opt("tailscale_accept_dns").is_none_or(parse_bool),
                        tailscale_accept_default_resolvers: b
                            .opt("tailscale_accept_default_resolvers")
                            .is_none_or(parse_bool),
                        tailscale_relay_server_port: b
                            .opt("tailscale_relay_server_port")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_relay_server_static_endpoints: b
                            .csv_list("tailscale_relay_server_static_endpoints"),
                        tailscale_system_interface: b
                            .opt("tailscale_system_interface")
                            .is_some_and(parse_bool),
                        tailscale_system_interface_name: b
                            .opt("tailscale_system_interface_name")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_system_interface_mtu: b
                            .opt("tailscale_system_interface_mtu")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_udp_timeout: b
                            .opt("tailscale_udp_timeout")
                            .unwrap_or("")
                            .to_string(),
                        fail_policy: b.opt("fail_policy").unwrap_or("").to_string(),
                        filter_allow_regex: b.opt("filter_allow_regex").unwrap_or("").to_string(),
                        filter_deny_regex: b.opt("filter_deny_regex").unwrap_or("").to_string(),
                        subscription_filter_include_keywords: b
                            .raw_list("subscription_filter_include_keywords"),
                        subscription_filter_exclude_keywords: b
                            .raw_list("subscription_filter_exclude_keywords"),
                        include_countries: b.list("include_countries"),
                        exclude_countries: b.list("exclude_countries"),
                        include_protocols: b.list("include_protocols"),
                        exclude_protocols: b.list("exclude_protocols"),
                        download_via_proxy_enabled: b
                            .opt("download_via_proxy_enabled")
                            .is_some_and(parse_bool),
                        download_via_proxy_section: b
                            .opt("download_via_proxy_section")
                            .unwrap_or("")
                            .to_string(),
                        auto_user_agent: b.opt("auto_user_agent").is_none_or(parse_bool),
                        user_agent: b.opt("user_agent").unwrap_or("").to_string(),
                        auto_hwid: b.opt("auto_hwid").is_none_or(parse_bool),
                        hwid: b.opt("hwid").unwrap_or("").to_string(),
                        custom_device_headers: b
                            .opt("custom_device_headers")
                            .is_some_and(parse_bool),
                        device_os: b.opt("device_os").unwrap_or("").to_string(),
                        ver_os: b.opt("ver_os").unwrap_or("").to_string(),
                        device_model: b.opt("device_model").unwrap_or("").to_string(),
                        device_locale: b.opt("device_locale").unwrap_or("").to_string(),
                        app_version: b.opt("app_version").unwrap_or("").to_string(),
                        accept_language: b.opt("accept_language").unwrap_or("").to_string(),
                        sub_preferred_user_agent: b
                            .opt("sub_preferred_user_agent")
                            .unwrap_or("")
                            .to_string(),
                        show_dashboard_metadata: b
                            .opt("show_dashboard_metadata")
                            .is_some_and(parse_bool),
                        server_interfaces: b.list("server_interfaces"),
                        domain_resolver_enabled: b
                            .opt("domain_resolver_enabled")
                            .is_some_and(parse_bool),
                        domain_resolver_dns_type: b
                            .opt("domain_resolver_dns_type")
                            .unwrap_or("")
                            .to_string(),
                        domain_resolver_dns_server: b
                            .opt("domain_resolver_dns_server")
                            .unwrap_or("")
                            .to_string(),
                        urltest_idle_timeout: b
                            .opt("urltest_idle_timeout")
                            .unwrap_or("")
                            .to_string(),
                        prefix_nodes: b.opt("prefix_nodes").is_some_and(parse_bool),
                        node_prefix: b.opt("node_prefix").unwrap_or("").to_string(),
                        node_prefix_bg: b.opt("node_prefix_bg").unwrap_or("").to_string(),
                        node_prefix_color: b.opt("node_prefix_color").unwrap_or("").to_string(),
                        include_urltest_groups: b
                            .opt("include_urltest_groups")
                            .is_none_or(parse_bool),
                        hide_urltest_group_outbounds: b
                            .opt("hide_urltest_group_outbounds")
                            .is_none_or(parse_bool),
                        hide_detour_outbounds: b
                            .opt("hide_detour_outbounds")
                            .is_some_and(parse_bool),
                        nfqws2_opt: b.opt("nfqws2_opt").unwrap_or("").to_string(),
                        nfqws_opt: b.opt("nfqws_opt").unwrap_or("").to_string(),
                        byedpi_cmd_opts: b.opt("byedpi_cmd_opts").unwrap_or("").to_string(),
                        desync_preset: preset,
                        desync_auto_tune: auto_tune,
                        desync_fake_sni: fake_sni,
                        desync_sni_pool: sni_pool,
                        desync_split_pos: b.opt("desync_split_pos").unwrap_or("sni").to_string(),
                        desync_ttl: b
                            .opt("desync_fake_ttl")
                            .or_else(|| b.opt("desync_ttl"))
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_fooling: b.opt("desync_fooling").unwrap_or("autottl").to_string(),
                        desync_quic_fake: b
                            .opt("desync_udp_fake")
                            .or_else(|| b.opt("desync_quic_fake"))
                            .is_some_and(parse_bool),
                        desync_mode: b.opt("desync_mode").unwrap_or("").to_string(),
                        desync_repeats: b
                            .opt("desync_repeats")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_split_delay_ms: b
                            .opt("desync_split_delay_ms")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_tlsrec_first: b.opt("desync_tlsrec_first").is_some_and(parse_bool),
                        desync_seqovl: b
                            .opt("desync_seqovl")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_syndata: b.opt("desync_syndata").is_some_and(parse_bool),
                        desync_wsize: b
                            .opt("desync_wsize")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_ipfrag: b.opt("desync_ipfrag").is_some_and(parse_bool),
                        desync_udplen: b
                            .opt("desync_udplen")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_udp_repeats: b
                            .opt("desync_udp_repeats")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_udp_fake_ttl: b
                            .opt("desync_udp_fake_ttl")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_udp_fake_payload: b.opt_str("desync_udp_fake_payload"),
                        desync_udp_out_range: b.opt_str("desync_udp_out_range"),
                        desync_udp_keep_socket: b.desync_keep_socket_str(),
                        desync_host_fake: b.opt("desync_host_fake").is_some_and(parse_bool),
                        desync_wscale: b
                            .opt("desync_wscale")
                            .or_else(|| b.opt("desync_scale"))
                            .and_then(|s| s.trim().parse::<u8>().ok())
                            .map(|v| v.min(14)),
                        desync_fake_payload: b.opt("desync_fake_payload").unwrap_or("").to_string(),
                        desync_fake_tls: b.opt("desync_fake_tls").unwrap_or("").to_string(),
                        desync_opts: b.opt("desync_opts").unwrap_or("").to_string(),
                        subscription_engine: "core".to_string(),
                        hidden: b.opt("hidden").is_some_and(parse_bool),
                        last_updated_unix: 0,
                        ..Default::default()
                    };
                    fill_outbound_source_from_uci_block(&mut src, b, false, true);

                    if stype == "subscription" {
                        if let Some(prev) = prev_sources.get(&src.id) {
                            let mut prev_urls: Vec<&str> = prev
                                .subscription_urls
                                .iter()
                                .map(|s| s.trim())
                                .filter(|s| !s.is_empty())
                                .collect();
                            let mut cur_urls: Vec<&str> = src
                                .subscription_urls
                                .iter()
                                .map(|s| s.trim())
                                .filter(|s| !s.is_empty())
                                .collect();
                            prev_urls.sort_unstable();
                            cur_urls.sort_unstable();
                            let fetch_changed = subscription_fetch_settings_changed(prev, &src);
                            if prev_urls == cur_urls {
                                src.cached_nodes = prev.cached_nodes.clone();
                                src.sub_title = decode_sub_header_value(&prev.sub_title);
                                src.sub_support_url = prev.sub_support_url.clone();
                                src.sub_web_page_url = prev.sub_web_page_url.clone();
                                src.sub_announce = decode_sub_header_value(&prev.sub_announce);
                                src.sub_upload_bytes = prev.sub_upload_bytes;
                                src.sub_download_bytes = prev.sub_download_bytes;
                                src.sub_total_bytes = prev.sub_total_bytes;
                                src.sub_expire_unix = prev.sub_expire_unix;
                                src.sub_last_error = prev.sub_last_error.clone();
                                src.sub_guard_status = prev.sub_guard_status.clone();
                                src.sub_guard_reason = prev.sub_guard_reason.clone();
                                src.sub_impacted_sections = prev.sub_impacted_sections.clone();
                                src.last_updated_unix = prev.last_updated_unix;
                                if fetch_changed || !src.auto_user_agent {
                                    src.sub_preferred_user_agent.clear();
                                } else if src.sub_preferred_user_agent.is_empty() {
                                    src.sub_preferred_user_agent =
                                        prev.sub_preferred_user_agent.clone();
                                }
                            } else if fetch_changed || !src.auto_user_agent {
                                src.sub_preferred_user_agent.clear();
                            }
                        }
                        if !src.auto_user_agent {
                            src.sub_preferred_user_agent.clear();
                        }
                        if src.cached_nodes.is_empty() {
                            load_cached_subscription_nodes_from(&mut src, sub_cache_dir);
                        }
                    } else if stype == "warp_auto" {
                        if let Some(prev) = prev_sources.get(&src.id)
                            && prev.source_type == "warp_auto"
                        {
                            src.cached_nodes = prev.cached_nodes.clone();
                            src.last_updated_unix = prev.last_updated_unix;
                            src.sub_last_error = prev.sub_last_error.clone();
                        }
                        if src.cached_nodes.is_empty() {
                            #[cfg(feature = "warp-auto")]
                            crate::warp_auto::hydrate_source_cached_nodes(&mut src, sub_cache_dir);
                        }
                    } else if stype == "amnezia_premium"
                        && let Some(prev) = prev_sources.get(&src.id)
                        && prev.source_type == "amnezia_premium"
                    {
                        if src.amnezia_device_uuid.trim().is_empty() {
                            src.amnezia_device_uuid = prev.amnezia_device_uuid.clone();
                        }
                        if src.amnezia_wg_privkey.trim().is_empty() {
                            src.amnezia_wg_privkey = prev.amnezia_wg_privkey.clone();
                        }
                        if src.amnezia_xray_uuid.trim().is_empty() {
                            src.amnezia_xray_uuid = prev.amnezia_xray_uuid.clone();
                        }
                        if src.amnezia_premium_key.trim() == prev.amnezia_premium_key.trim()
                            && src.amnezia_premium_protocol.trim()
                                == prev.amnezia_premium_protocol.trim()
                            && src.amnezia_premium_countries == prev.amnezia_premium_countries
                            && src.amnezia_premium_endpoint.trim()
                                == prev.amnezia_premium_endpoint.trim()
                        {
                            src.cached_nodes = prev.cached_nodes.clone();
                            src.last_updated_unix = prev.last_updated_unix;
                            src.sub_last_error = prev.sub_last_error.clone();
                            src.sub_expire_unix = prev.sub_expire_unix;
                            src.sub_title = prev.sub_title.clone();
                            if src.amnezia_premium_meta.is_none() {
                                src.amnezia_premium_meta = prev.amnezia_premium_meta.clone();
                            }
                        }
                    }
                    self.outbound_sources.push(src);
                    imported += 1;
                }
                "outbound_group" => {
                    let (detect_server_country, detect_server_country_mode) =
                        parse_detect_server_country_uci(b.opt("detect_server_country"));
                    self.outbound_groups.push(OutboundGroup {
                        id: b.name.clone(),
                        enabled: b.opt("enabled").is_none_or(parse_bool),
                        name: b.opt("name").unwrap_or(&b.name).to_string(),
                        primary_refs: b.list("primary_refs"),
                        backup_refs: b.list("backup_refs"),
                        fail_policy: b.opt("fail_policy").unwrap_or("last_alive").to_string(),
                        source_refs: b.list("source_refs"),
                        filter_mode: b.opt("filter_mode").unwrap_or("include").to_string(),
                        detect_server_country,
                        detect_server_country_mode,
                        include_proxy_parameters: b
                            .opt("include_proxy_parameters")
                            .is_some_and(parse_bool),
                        exclude_proxy_parameters: b
                            .opt("exclude_proxy_parameters")
                            .is_some_and(parse_bool),
                        include_prefixes: b.list("include_prefixes"),
                        include_country_flags: b
                            .merge_lists("include_countries", "include_country_flags"),
                        include_servers: b.merge_raw_lists("include_outbounds", "include_servers"),
                        include_regex: b.raw_list("include_regex"),
                        include_name_regex: b.opt("include_name_regex").unwrap_or("").to_string(),
                        include_protocols: b.list("include_protocols"),
                        include_transports: b.list("include_transports"),
                        include_security_types: b
                            .merge_lists("include_securities", "include_security_types"),
                        include_ports: b.list("include_ports"),
                        exclude_prefixes: b.list("exclude_prefixes"),
                        exclude_country_flags: b
                            .merge_lists("exclude_countries", "exclude_country_flags"),
                        exclude_servers: b.merge_raw_lists("exclude_outbounds", "exclude_servers"),
                        exclude_regex: b.raw_list("exclude_regex"),
                        exclude_name_regex: b.opt("exclude_name_regex").unwrap_or("").to_string(),
                        exclude_protocols: b.list("exclude_protocols"),
                        exclude_transports: b.list("exclude_transports"),
                        exclude_security_types: b
                            .merge_lists("exclude_securities", "exclude_security_types"),
                        exclude_ports: b.list("exclude_ports"),
                    });
                    imported += 1;
                }
                "section" => {
                    let raw_action = b.opt("action").unwrap_or("connection");
                    let out_refs = b.list("outbound_source_refs");
                    let mut sec_refs = b.list("section_refs");
                    for gm in b.list("group_members") {
                        if !sec_refs.contains(&gm) {
                            sec_refs.push(gm);
                        }
                    }
                    let conn_type = match raw_action {
                        "block" | "reject" => "block",
                        "bypass" | "direct" => "direct",
                        "group" => "group",
                        "dns" => "dns",
                        "hosts" => "hosts",
                        "desync" => "desync",
                        "zapret2" => "zapret2",
                        "zapret" => "zapret",
                        "byedpi" => "byedpi",
                        "wdtt" => "wdtt",
                        "csqtt" => "csqtt",
                        "olcrtc" => "olcrtc",
                        "fptn" => "fptn",
                        "awg" => "awg",
                        "warp" => "warp",
                        "tailscale" => "tailscale",
                        "openvpn" => "openvpn",
                        "openconnect" => "openconnect",
                        "tewfai" => "tewfai",
                        _ => {
                            if !sec_refs.is_empty() && out_refs.is_empty() {
                                "group"
                            } else if out_refs.iter().any(|r| {
                                r.to_ascii_lowercase().contains("desync")
                                    || blocks.iter().any(|blk| {
                                        blk.kind == "outbound_source"
                                            && blk.name == *r
                                            && blk.opt("source_type") == Some("desync")
                                    })
                            }) {
                                "desync"
                            } else if b.name.eq_ignore_ascii_case("fptn") {
                                "fptn"
                            } else {
                                "proxy"
                            }
                        }
                    };
                    let domains = b.explicit_domain_tokens();
                    let domains_raw = b.raw_text_with_comments(
                        &[
                            "domain",
                            "domains",
                            "domain_suffix",
                            "domain_suffix_text",
                            "domain_text",
                        ],
                        &domains,
                    );
                    let user_domains = b.clean_tokens(&["user_domains", "user_domains_text"]);
                    let exclude_domains = b.excluded_domain_tokens();
                    let (sec_comm_subnets, sec_extra_comm_lists) = b.community_subnets_and_lists();
                    let mut sec_comm_lists = b.clean_tokens(&["community_lists"]);
                    for c in sec_extra_comm_lists {
                        if !sec_comm_lists.contains(&c) {
                            sec_comm_lists.push(c);
                        }
                    }
                    let user_subnets = b.explicit_subnet_tokens();
                    let user_subnets_raw = b.raw_text_with_comments(
                        &["ip_cidr", "user_subnets", "ip_cidrs", "subnets"],
                        &user_subnets,
                    );
                    let exclude_subnets = b.clean_tokens(&["exclude_subnets", "excluded_ip_cidr"]);
                    let active_sel = b
                        .opt("active_selected_tag")
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .or_else(|| prev_active_selected.get(&b.name).cloned())
                        .or_else(|| selector_state.get(&format!("sel-{}", b.name)).cloned())
                        .or_else(|| {
                            selector_state
                                .get(&b.name)
                                .or_else(|| selector_state.get(&format!("{}-out", b.name)))
                                .cloned()
                        })
                        .unwrap_or_default();

                    let source_ip_tokens = b.clean_tokens(&["source_ip_cidr"]);

                    self.sections.push(RoutingSection {
                        id: b.name.clone(),
                        user_port_rules: Vec::new(),
                        enabled: b.opt("enabled").is_none_or(parse_bool),
                        label: b.opt("label").unwrap_or(&b.name).to_string(),
                        icon: b.opt("icon").unwrap_or("").to_string(),
                        icon_domain: b.opt("icon_domain").unwrap_or("").to_string(),
                        description: b.opt("description").unwrap_or("").to_string(),
                        prefix_text: b.opt("prefix_text").unwrap_or("").to_string(),
                        prefix_bg: b.opt("prefix_bg").unwrap_or("").to_string(),
                        prefix_color: b.opt("prefix_color").unwrap_or("").to_string(),
                        dashboard_filter_mode: b
                            .opt("dashboard_filter_mode")
                            .unwrap_or("")
                            .to_string(),
                        dashboard_detect_server_country: b
                            .opt("dashboard_detect_server_country")
                            .unwrap_or("")
                            .to_string(),
                        dashboard_include_countries: b.list("dashboard_include_countries"),
                        dashboard_include_outbounds: b.raw_list("dashboard_include_outbounds"),
                        dashboard_include_regex: b.raw_list("dashboard_include_regex"),
                        dashboard_include_groups: b.list("dashboard_include_groups"),
                        dashboard_include_proxy_parameters: b
                            .opt("dashboard_include_proxy_parameters")
                            .is_some_and(parse_bool),
                        dashboard_include_protocols: b.list("dashboard_include_protocols"),
                        dashboard_include_transports: b.list("dashboard_include_transports"),
                        dashboard_include_securities: b.list("dashboard_include_securities"),
                        dashboard_include_ports: b.list("dashboard_include_ports"),
                        dashboard_exclude_countries: b.list("dashboard_exclude_countries"),
                        dashboard_exclude_outbounds: b.raw_list("dashboard_exclude_outbounds"),
                        dashboard_exclude_regex: b.raw_list("dashboard_exclude_regex"),
                        dashboard_exclude_groups: b.list("dashboard_exclude_groups"),
                        dashboard_exclude_proxy_parameters: b
                            .opt("dashboard_exclude_proxy_parameters")
                            .is_some_and(parse_bool),
                        dashboard_exclude_protocols: b.list("dashboard_exclude_protocols"),
                        dashboard_exclude_transports: b.list("dashboard_exclude_transports"),
                        dashboard_exclude_securities: b.list("dashboard_exclude_securities"),
                        dashboard_exclude_ports: b.list("dashboard_exclude_ports"),
                        connection_type: conn_type.to_string(),
                        action: raw_action.to_string(),
                        condition_refs: b.list("condition_refs"),
                        condition_operator: b
                            .opt("condition_operator")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("or")
                            .to_string(),
                        condition_expression: b
                            .opt("condition_expression")
                            .unwrap_or("")
                            .to_string(),
                        match_all: b.opt("match_all").is_some_and(parse_bool),
                        outbound_source_refs: out_refs,
                        section_refs: sec_refs,
                        balancer_refs: b.list("balancer_refs"),
                        outbound_group_ref: b.opt("outbound_group_ref").unwrap_or("").to_string(),
                        outbound_group_refs: b.list("outbound_group_refs"),
                        outbound_group_levels: b.list("outbound_group_levels"),
                        section_selection_mode: b
                            .opt("section_selection_mode")
                            .unwrap_or("auto")
                            .to_string(),
                        selector_auto_failover: b
                            .opt("selector_auto_failover")
                            .is_some_and(parse_bool),
                        ignore_order_conflicts: b
                            .opt("ignore_order_conflicts")
                            .is_some_and(parse_bool),
                        section_health_url: b.opt("section_health_url").unwrap_or("").to_string(),
                        interfaces: b.list("interfaces"),
                        output_interface: b.opt("output_interface").unwrap_or("").to_string(),
                        server_domain_rules: b.list("server_domain_rules"),
                        anycast_ip_overrides: b.raw_list("anycast_ip_overrides"),
                        balancer_settings: b.opt("balancer_settings").unwrap_or("").to_string(),
                        section_filter_mode: b
                            .opt("section_filter_mode")
                            .unwrap_or("disabled")
                            .to_string(),
                        section_include_prefixes: b.list("section_include_prefixes"),
                        section_exclude_prefixes: b.list("section_exclude_prefixes"),
                        section_include_countries: b.list("section_include_countries"),
                        section_exclude_countries: b.list("section_exclude_countries"),
                        section_include_regex: b.raw_list("section_include_regex"),
                        section_exclude_regex: b.raw_list("section_exclude_regex"),
                        section_include_outbounds: b.raw_list("section_include_outbounds"),
                        section_exclude_outbounds: b.raw_list("section_exclude_outbounds"),
                        include_countries: b.list("include_countries"),
                        exclude_countries: b.list("exclude_countries"),
                        include_prefixes: b.list("include_prefixes"),
                        exclude_prefixes: b.list("exclude_prefixes"),
                        node_filter_allow: b.opt("node_filter_allow").unwrap_or("").to_string(),
                        node_filter_deny: b.opt("node_filter_deny").unwrap_or("").to_string(),
                        subscription_filter_include_keywords: b
                            .raw_list("subscription_filter_include_keywords"),
                        subscription_filter_exclude_keywords: b
                            .raw_list("subscription_filter_exclude_keywords"),
                        include_protocols: b.list("include_protocols"),
                        exclude_protocols: b.list("exclude_protocols"),
                        include_transports: b.list("include_transports"),
                        exclude_transports: b.list("exclude_transports"),
                        include_securities: b.list("include_securities"),
                        exclude_securities: b.list("exclude_securities"),
                        section_detect_server_country: b
                            .opt("section_detect_server_country")
                            .unwrap_or("")
                            .trim()
                            .to_string(),
                        section_include_proxy_parameters: b
                            .opt("section_include_proxy_parameters")
                            .is_some_and(parse_bool),
                        section_include_protocols: b.list("section_include_protocols"),
                        section_include_transports: b.list("section_include_transports"),
                        section_include_securities: b.list("section_include_securities"),
                        section_include_ports: b.list("section_include_ports"),
                        section_exclude_proxy_parameters: b
                            .opt("section_exclude_proxy_parameters")
                            .is_some_and(parse_bool),
                        section_exclude_protocols: b.list("section_exclude_protocols"),
                        section_exclude_transports: b.list("section_exclude_transports"),
                        section_exclude_securities: b.list("section_exclude_securities"),
                        section_exclude_ports: b.list("section_exclude_ports"),
                        dashboard_hide_na_servers: b
                            .opt("dashboard_hide_na_servers")
                            .is_some_and(parse_bool),
                        hidden: b.opt("hidden").is_some_and(parse_bool),
                        subscription_url_settings: b.list("subscription_url_settings"),
                        community_lists: sec_comm_lists,
                        community_subnets: sec_comm_subnets,
                        rule_set_urls: b.clean_tokens(&[
                            "rule_set",
                            "remote_domain_lists",
                            "local_domain_lists",
                            "rule_set_urls",
                        ]),
                        rule_set_with_subnets: b.clean_tokens(&["rule_set_with_subnets"]),
                        domain_ip_lists: b.clean_tokens(&[
                            "domain_ip_lists",
                            "remote_subnet_lists",
                            "local_subnet_lists",
                        ]),
                        domains,
                        domains_raw,
                        user_domains,
                        exclude_domains,
                        user_subnets,
                        user_subnets_raw,
                        exclude_subnets,
                        asn_list: b.clean_tokens(&["asn_list"]),
                        geoip_codes: {
                            let l = b.clean_tokens(&["geoip_country"]);
                            if l.is_empty() {
                                b.clean_tokens(&["geoip_codes"])
                            } else {
                                l
                            }
                        },
                        geoip_mode: b.opt("geoip_mode").unwrap_or("").to_string(),
                        geosite_codes: {
                            let l = b.clean_tokens(&["geosite_codes"]);
                            if l.is_empty() {
                                b.clean_tokens(&["geosite"])
                            } else {
                                l
                            }
                        },
                        global_rules: b.list("global_rules"),
                        source_ip_cidr: source_ip_tokens
                            .iter()
                            .filter(|t| !is_mac_address(t))
                            .cloned()
                            .collect(),
                        fully_routed_ips: {
                            let l = b.clean_tokens(&["fully_routed_ips"]);
                            if l.is_empty() {
                                b.clean_tokens(&["client_ips"])
                            } else {
                                l
                            }
                        },
                        excluded_ips: b.clean_tokens(&["excluded_ips"]),
                        source_inbounds: b.csv_list("source_inbounds"),
                        default_interface_address: b.list("default_interface_address"),
                        interface_address: b.list("interface_address"),
                        ports: b.list("ports"),
                        source_ports: b.list("source_ports"),
                        exclude_ports: {
                            let l = b.list("exclude_ports");
                            if l.is_empty() {
                                b.list("excluded_ports")
                            } else {
                                l
                            }
                        },
                        protocol: b.list("protocol"),
                        excluded_protocol: b.list("excluded_protocol"),
                        dscp: b.list("dscp"),
                        outbound_detour_enabled: b
                            .opt("outbound_detour_enabled")
                            .is_some_and(parse_bool),
                        outbound_detour_section: b
                            .opt("outbound_detour_section")
                            .unwrap_or("")
                            .to_string(),
                        sort_by_latency: b.opt("sort_by_latency").is_some_and(parse_bool),
                        packet_encoding: b.opt("packet_encoding").unwrap_or("").to_string(),
                        resolve_real_ip_for_routing: b
                            .opt("resolve_real_ip_for_routing")
                            .is_some_and(parse_bool),
                        fail_policy: b.opt("fail_policy").unwrap_or("keep").to_string(),
                        fail_policy_urls: b.list("fail_policy_urls"),
                        fail_policy_timeout: b
                            .opt("fail_policy_timeout")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(3000),
                        fail_policy_threshold: b
                            .opt("fail_policy_threshold")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(3),
                        fail_policy_recover_threshold: b
                            .opt("fail_policy_recover_threshold")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(2),
                        fail_policy_cooldown: b
                            .opt("fail_policy_cooldown")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(60),
                        fail_policy_check_direct: b
                            .opt("fail_policy_check_direct")
                            .is_none_or(parse_bool),
                        fail_policy_check_interval: b
                            .opt("fail_policy_check_interval")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        fail_policy_recover_interval: b
                            .opt("fail_policy_recover_interval")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        fail_policy_expected_status: b
                            .opt("fail_policy_expected_status")
                            .unwrap_or("")
                            .to_string(),
                        mixed_proxy_enabled: b.opt("mixed_proxy_enabled").is_some_and(parse_bool),
                        mixed_proxy_port: b
                            .opt("mixed_proxy_port")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        mixed_proxy_auth_enabled: b
                            .opt("mixed_proxy_auth_enabled")
                            .is_some_and(parse_bool),
                        mixed_proxy_username: b
                            .opt("mixed_proxy_username")
                            .unwrap_or("")
                            .to_string(),
                        mixed_proxy_password: b
                            .opt("mixed_proxy_password")
                            .unwrap_or("")
                            .to_string(),
                        dns_type: b.opt("dns_type").unwrap_or("").to_string(),
                        dns_upstream_mode: b
                            .opt("dns_upstream_mode")
                            .or_else(|| b.opt("dns_query_mode"))
                            .unwrap_or("")
                            .to_string(),
                        routed_dns_enabled: b.opt("routed_dns_enabled").is_some_and(parse_bool),
                        routed_dns_use_global: b
                            .opt("routed_dns_use_global")
                            .is_some_and(parse_bool),
                        routed_dns_type: b.opt("routed_dns_type").unwrap_or("").to_string(),
                        routed_dns_servers: {
                            let l = b.list("routed_dns_server");
                            if l.is_empty() {
                                b.list("routed_dns_servers")
                            } else {
                                l
                            }
                        },
                        dns_servers: {
                            let l = b.list("dns_server");
                            if l.is_empty() {
                                b.list("dns_servers")
                            } else {
                                l
                            }
                        },
                        dns_use_wan: b.opt("dns_use_wan").is_some_and(parse_bool),
                        disable_fakeip: b.opt("disable_fakeip").is_some_and(parse_bool),
                        dns_detour_enabled: b.opt("dns_detour_enabled").is_some_and(parse_bool),
                        dns_detour_section: b.opt("dns_detour_section").unwrap_or("").to_string(),
                        active_selected_tag: active_sel,
                        desync_preset: b.opt("desync_preset").unwrap_or("").to_string(),
                        desync_mode: b.opt("desync_mode").unwrap_or("").to_string(),
                        desync_fooling: b.opt("desync_fooling").unwrap_or("").to_string(),
                        desync_auto_tune: b.opt("desync_auto_tune").is_none_or(parse_bool),
                        desync_split_pos: b.opt("desync_split_pos").unwrap_or("").to_string(),
                        desync_fake_ttl: b
                            .opt("desync_fake_ttl")
                            .or_else(|| b.opt("desync_ttl"))
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_fake_sni: b.opt("desync_fake_sni").unwrap_or("").to_string(),
                        desync_repeats: b
                            .opt("desync_repeats")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_split_delay_ms: b
                            .opt("desync_split_delay_ms")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_tlsrec_first: b.opt("desync_tlsrec_first").is_some_and(parse_bool),
                        desync_seqovl: b
                            .opt("desync_seqovl")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_syndata: b.opt("desync_syndata").is_some_and(parse_bool),
                        desync_wsize: b
                            .opt("desync_wsize")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_ipfrag: b.opt("desync_ipfrag").is_some_and(parse_bool),
                        desync_udp_fake: b
                            .opt("desync_udp_fake")
                            .or_else(|| b.opt("desync_quic_fake"))
                            .is_none_or(parse_bool),
                        desync_udp_repeats: b
                            .opt("desync_udp_repeats")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_udp_fake_ttl: b
                            .opt("desync_udp_fake_ttl")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_udp_fake_payload: b.opt_str("desync_udp_fake_payload"),
                        desync_udp_out_range: b.opt_str("desync_udp_out_range"),
                        desync_udp_keep_socket: b.desync_keep_socket_str(),
                        desync_udplen: b
                            .opt("desync_udplen")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        desync_host_fake: b.opt("desync_host_fake").is_some_and(parse_bool),
                        desync_wscale: b
                            .opt("desync_wscale")
                            .or_else(|| b.opt("desync_scale"))
                            .and_then(|s| s.trim().parse::<u8>().ok())
                            .map(|v| v.min(14)),
                        desync_sni_pool: b.csv_list("desync_sni_pool"),
                        desync_fake_payload: b.opt("desync_fake_payload").unwrap_or("").to_string(),
                        desync_fake_tls: b.opt("desync_fake_tls").unwrap_or("").to_string(),
                        desync_opts: b.opt("desync_opts").unwrap_or("").to_string(),
                        nfqws2_opt: b.opt("nfqws2_opt").unwrap_or("").to_string(),
                        nfqws_opt: b.opt("nfqws_opt").unwrap_or("").to_string(),
                        byedpi_cmd_opts: b.opt("byedpi_cmd_opts").unwrap_or("").to_string(),
                        warp_flow_uri: b.opt("warp_flow_uri").unwrap_or("").to_string(),
                        warp_flow_mode: b.opt("warp_flow_mode").unwrap_or("").to_string(),
                        warp_flow_workers: b.opt("warp_flow_workers").unwrap_or("").to_string(),
                        warp_flow_mtu: b.opt("warp_flow_mtu").unwrap_or("").to_string(),
                        warp_flow_subscription_links: b.list("warp_flow_subscription_links"),
                        olcrtc_provider: b.opt("olcrtc_provider").unwrap_or("jitsi").to_string(),
                        olcrtc_transport: b.opt("olcrtc_transport").unwrap_or("whep").to_string(),
                        olcrtc_room_id: b.opt("olcrtc_room_id").unwrap_or("").to_string(),
                        olcrtc_crypto_key: b.opt("olcrtc_crypto_key").unwrap_or("").to_string(),
                        olcrtc_socks_port: b.opt("olcrtc_socks_port").unwrap_or("1082").to_string(),
                        olcrtc_subscription_links: b.list("olcrtc_subscription_links"),
                        fptn_access_token: b
                            .opt("fptn_access_token")
                            .or_else(|| b.opt("access_token"))
                            .unwrap_or("")
                            .to_string(),
                        fptn_sni: b
                            .opt("fptn_sni")
                            .or_else(|| b.opt("sni"))
                            .unwrap_or("")
                            .to_string(),
                        fptn_bypass_method: b
                            .opt("fptn_bypass_method")
                            .or_else(|| b.opt("bypass_method"))
                            .unwrap_or("")
                            .to_string(),
                        fptn_preferred_server: b
                            .opt("fptn_preferred_server")
                            .or_else(|| b.opt("preferred_server"))
                            .unwrap_or("")
                            .to_string(),
                        warp_flow_device_id: b.opt_str("warp_flow_device_id"),
                        wdtt_native: b.opt("wdtt_native").is_some_and(parse_bool),
                        wdtt_workers: b.opt_u16(&["wdtt_workers"]),
                        wdtt_mtu: b.opt_u16(&["wdtt_mtu"]),
                        csqtt_server: b.opt_str("csqtt_server"),
                        csqtt_server_port: b.opt_u16(&["csqtt_server_port", "csqtt_port"]),
                        csqtt_password: b.opt_str("csqtt_password"),
                        csqtt_mode: b.opt_str("csqtt_mode"),
                        csqtt_obfs: b.opt_str("csqtt_obfs"),
                        csqtt_raw_port: b.opt_u16(&["csqtt_raw_port"]),
                        csqtt_wg_port: b.opt_u16(&["csqtt_wg_port"]),
                        csqtt_local_port: b.opt_u16(&["csqtt_local_port"]),
                        csqtt_hashes: {
                            let list = b.list("csqtt_hashes");
                            parse_csqtt_hashes_tokens(list.iter().map(String::as_str))
                        },
                        csqtt_workers: b.opt_u16(&["csqtt_workers"]),
                        csqtt_turn_transport: b.opt_str("csqtt_turn_transport"),
                        csqtt_turn_server: b.opt_str("csqtt_turn_server"),
                        csqtt_turn_urls: b.list("csqtt_turn_urls"),
                        csqtt_turn_username: b.opt_str("csqtt_turn_username"),
                        csqtt_turn_password: b.opt_str("csqtt_turn_password"),
                        csqtt_vk_auth_mode: b.opt_str("csqtt_vk_auth_mode"),
                        csqtt_vk_cookie: b.opt_str("csqtt_vk_cookie"),
                        csqtt_vk_client_ids: b.list("csqtt_vk_client_ids"),
                        csqtt_mtu: b.opt_u16(&["csqtt_mtu"]),
                        csqtt_device_id: b.opt_str("csqtt_device_id"),
                        csqtt_uri: {
                            let u = b.opt_str("csqtt_uri");
                            if u.is_empty() {
                                b.opt_str("warp_flow_uri")
                            } else {
                                u
                            }
                        },
                        csqtt_chunk1: b.opt("csqtt_chunk1").is_some_and(parse_bool),
                        csqtt_wg_private_key: b.opt_str("csqtt_wg_private_key"),
                        csqtt_wg_peer_public_key: b.opt_str("csqtt_wg_peer_public_key"),
                        csqtt_wg_address: b.opt_str("csqtt_wg_address"),
                        dns_hosts: b.opt("dns_hosts").unwrap_or("").to_string(),
                        hosts_list_urls: b.list("hosts_list_urls"),
                        hosts_list_disabled: b.list("hosts_list_disabled"),
                        hosts_list_auto_update: b
                            .opt("hosts_list_auto_update")
                            .is_some_and(parse_bool),
                        hosts_list_update_interval: b
                            .opt("hosts_list_update_interval")
                            .unwrap_or("24h")
                            .to_string(),
                        bind_interface: b.opt("bind_interface").unwrap_or("").to_string(),
                        tailscale_mode: b.opt("tailscale_mode").unwrap_or("").to_string(),
                        tailscale_auth_key: b.opt("tailscale_auth_key").unwrap_or("").to_string(),
                        tailscale_control_url: b
                            .opt("tailscale_control_url")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_hostname: b.opt("tailscale_hostname").unwrap_or("").to_string(),
                        tailscale_use_exit_node: b
                            .opt("tailscale_exit_node")
                            .or_else(|| b.opt("tailscale_use_exit_node"))
                            .unwrap_or("")
                            .to_string(),
                        tailscale_ephemeral: b.opt("tailscale_ephemeral").is_some_and(parse_bool),
                        tailscale_exit_node_allow_lan_access: b
                            .opt("tailscale_exit_node_allow_lan_access")
                            .is_some_and(parse_bool),
                        tailscale_accept_routes: b
                            .opt("tailscale_accept_routes")
                            .is_none_or(parse_bool),
                        tailscale_advertise_routes: b.csv_list("tailscale_advertise_routes"),
                        tailscale_advertise_exit_node: b
                            .opt("tailscale_advertise_exit_node")
                            .is_some_and(parse_bool),
                        tailscale_accept_dns: b.opt("tailscale_accept_dns").is_none_or(parse_bool),
                        tailscale_accept_default_resolvers: b
                            .opt("tailscale_accept_default_resolvers")
                            .is_none_or(parse_bool),
                        tailscale_relay_server_port: b
                            .opt("tailscale_relay_server_port")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_relay_server_static_endpoints: b
                            .csv_list("tailscale_relay_server_static_endpoints"),
                        tailscale_system_interface: b
                            .opt("tailscale_system_interface")
                            .is_some_and(parse_bool),
                        tailscale_system_interface_name: b
                            .opt("tailscale_system_interface_name")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_system_interface_mtu: b
                            .opt("tailscale_system_interface_mtu")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_udp_timeout: b
                            .opt("tailscale_udp_timeout")
                            .unwrap_or("")
                            .to_string(),
                        ipv6_support: b.opt("ipv6_support").unwrap_or("").trim().to_string(),
                        source_macs: collect_normalized_lladdrs(
                            b.clean_tokens(&["source_macs", "source_mac_address"])
                                .iter()
                                .chain(source_ip_tokens.iter()),
                        ),
                        source_policies: b.clean_tokens(&["source_policies", "source_policy"]),
                        resolved_policy_macs: Vec::new(),
                        unresolved_source_policies: Vec::new(),
                        source_hostnames: b.clean_tokens(&["source_hostnames", "source_hostname"]),
                        override_address: b
                            .opt("override_address")
                            .unwrap_or("")
                            .trim()
                            .to_string(),
                        override_port: b
                            .opt("override_port")
                            .and_then(|s| s.trim().parse::<u16>().ok())
                            .unwrap_or(0),
                        udp_timeout: b.opt("udp_timeout").unwrap_or("").trim().to_string(),
                        clash_modes: b.clean_tokens(&["clash_modes", "clash_mode"]),
                        dns_domains: b.clean_tokens(&["dns_domains", "vpn_dns_domains"]),
                        mode_overrides: {
                            if let Some(raw_ov) = b
                                .opt("mode_overrides_json")
                                .or_else(|| b.opt("mode_overrides"))
                            {
                                parse_section_mode_overrides_json(raw_ov).unwrap_or_default()
                            } else if b.options.contains_key("mode_overrides_json")
                                || b.options.contains_key("mode_overrides")
                                || b.lists.contains_key("mode_overrides")
                            {
                                Vec::new()
                            } else {
                                prev_mode_overrides
                                    .get(&b.name)
                                    .cloned()
                                    .unwrap_or_default()
                            }
                        },
                    });
                    imported += 1;
                }
                #[cfg(feature = "server-inbounds")]
                "server" => {
                    let proto = b.opt("protocol").unwrap_or("vless").to_string();
                    let default_port_str = if proto == "wdtt" {
                        "46000"
                    } else if proto == "tailscale" {
                        "0"
                    } else if matches!(proto.as_str(), "awg" | "wireguard") {
                        "51820"
                    } else {
                        "443"
                    };
                    let default_port_num: u16 = if proto == "wdtt" {
                        46000
                    } else if proto == "tailscale" {
                        0
                    } else if matches!(proto.as_str(), "awg" | "wireguard") {
                        51820
                    } else {
                        443
                    };
                    let explicit_raw_port = b
                        .opt("listen_port")
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .or_else(|| {
                            if matches!(proto.as_str(), "awg" | "wireguard") {
                                b.opt("awg_server_port")
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                            } else {
                                None
                            }
                        });
                    let raw_port = explicit_raw_port.unwrap_or(default_port_str);
                    let listen_port = raw_port
                        .split(['-', ':', ',', ' ', '\t'])
                        .find(|s| !s.is_empty())
                        .and_then(|s| s.parse::<u16>().ok())
                        .unwrap_or(default_port_num);
                    let raw_port_is_multi = explicit_raw_port.is_some_and(|rp| {
                        rp.contains(['-', ':', ',']) || rp.chars().any(char::is_whitespace)
                    });
                    let mut listen_port_range = b
                        .opt("listen_port_range")
                        .map(|s| s.trim().to_string())
                        .unwrap_or_default();
                    if raw_port_is_multi {
                        listen_port_range = raw_port.to_string();
                    } else if proto.eq_ignore_ascii_case("mieru")
                        && explicit_raw_port.is_some()
                        && !listen_port_range.is_empty()
                        && !port_in_range_spec(listen_port, &listen_port_range)
                    {
                        listen_port_range.clear();
                    }
                    let label = b.opt("label").unwrap_or(&b.name).to_string();
                    let srv_uuid = b
                        .opt("server_uuid")
                        .or_else(|| b.opt("tewfai_uuid"))
                        .unwrap_or("")
                        .to_string();
                    let srv_pw = b
                        .opt("server_password")
                        .or_else(|| b.opt("password"))
                        .or_else(|| b.opt("tewfai_password"))
                        .unwrap_or("")
                        .to_string();
                    let flow = b.opt("vless_flow").unwrap_or("none").to_string();
                    let clients_managed = b.opt("clients_managed").is_some_and(parse_bool);

                    let parsed_from_json = b.opt("clients_json").and_then(|raw_c| {
                        crate::store::from_json_str_via_value::<Vec<InboundClient>>(raw_c).ok()
                    });
                    let parsed_clients: Vec<InboundClient> = match parsed_from_json {
                        Some(v) if clients_managed || !v.is_empty() => v,
                        _ if clients_managed => Vec::new(),
                        _ => vec![InboundClient {
                            id: format!("cli-{}", b.name),
                            name: b.opt("server_username").unwrap_or(&label).to_string(),
                            enabled: true,
                            uuid: if srv_uuid.is_empty() {
                                crypto_gen::generate_uuid_v4()
                            } else {
                                srv_uuid.clone()
                            },
                            password: srv_pw.clone(),
                            flow: if flow == "none" {
                                String::new()
                            } else {
                                flow.clone()
                            },
                            sub_id: "default".to_string(),
                            up: 0,
                            down: 0,
                            total_limit_bytes: b
                                .opt("client_limit_bytes")
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(0),
                            expiry_time: b
                                .opt("client_expiry_time")
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(0),
                            ip_limit: b
                                .opt("client_ip_limit")
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(0),
                            wg_public_key: b.opt("awg_peer_public_key").unwrap_or("").to_string(),
                            wg_private_key: b
                                .opt("awg_client_private_key")
                                .unwrap_or("")
                                .to_string(),
                            wg_client_ip: b
                                .csv_any(&[
                                    "awg_client_address",
                                    "awg_peer_allowed_ips",
                                    "awg_allowed_ips",
                                ])
                                .unwrap_or_else(|| "10.8.0.2/32".to_string()),
                        }],
                    };

                    let is_tailscale_proto = proto.eq_ignore_ascii_case("tailscale");
                    let is_json_inbound_proto = proto.eq_ignore_ascii_case("json_inbound");
                    let default_security = match proto.to_ascii_lowercase().as_str() {
                        "vless" => "reality",
                        "trojan" | "hysteria2" | "tuic" | "anytls" | "naive" | "fptn"
                        | "trusttunnel" | "tewfai" | "masque" | "openconnect" => "tls",
                        _ => "none",
                    };
                    let security = b
                        .opt("security")
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(default_security)
                        .to_string();
                    let socks_auth_enabled = match b.opt("socks_auth_enabled") {
                        Some(v) => parse_bool(v),
                        None => proto.eq_ignore_ascii_case("socks"),
                    };
                    let reality_short_id = b.csv_list("reality_short_id").join(",");
                    let awg_version = b
                        .opt("awg_version")
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| {
                            let has_v31 = b
                                .opt_any(&[
                                    "awg_rekey_after_time",
                                    "awg_rekey_timeout",
                                    "awg_reject_after_time",
                                    "awg_keepalive_timeout",
                                    "awg_max_handshake_attempts",
                                ])
                                .is_some()
                                || b.opt("awg_random_trailers").is_some_and(parse_bool)
                                || b.opt("awg_disable_cookies").is_some_and(parse_bool);
                            if has_v31 {
                                "3.1".to_string()
                            } else if b
                                .opt_any(&[
                                    "awg_header_protection_key",
                                    "awg_content_padding_addition",
                                ])
                                .is_some()
                            {
                                "3.0".to_string()
                            } else {
                                "2.0".to_string()
                            }
                        });
                    self.servers.push(InboundServer {
                        id: b.name.clone(),
                        enabled: b.opt("enabled").is_none_or(parse_bool),
                        label,
                        country: b.opt("server_country").unwrap_or("RU").to_string(),
                        protocol: proto,
                        listen: b.opt("listen").unwrap_or("0.0.0.0").to_string(),
                        listen_port,
                        listen_port_range,
                        public_host: b.opt("public_host").unwrap_or("").to_string(),
                        public_port: b
                            .opt("public_port")
                            .or_else(|| b.opt("external_port"))
                            .and_then(|s| s.trim().parse::<u16>().ok())
                            .unwrap_or(0),
                        open_firewall_port: if is_tailscale_proto || is_json_inbound_proto {
                            b.opt("open_firewall_port").is_some_and(parse_bool)
                        } else {
                            b.opt("open_firewall_port").is_none_or(parse_bool)
                        },
                        behind_reverse_proxy: b
                            .opt("behind_reverse_proxy")
                            .or_else(|| b.opt("reverse_proxy"))
                            .is_some_and(parse_bool),
                        routing_mode: b.opt("routing_mode").unwrap_or("rules").to_string(),
                        routing_section: b.opt("routing_section").unwrap_or("").to_string(),
                        security,
                        server_uuid: srv_uuid,
                        server_username: b.opt("server_username").unwrap_or("").to_string(),
                        password: srv_pw,
                        method: b
                            .opt("shadowsocks_method")
                            .or_else(|| b.opt("method"))
                            .unwrap_or("aes-128-gcm")
                            .to_string(),
                        vmess_alter_id: b
                            .opt("vmess_alter_id")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        socks_auth_enabled,
                        vless_flow: flow,
                        tls_server_name: b.opt("tls_server_name").unwrap_or("").to_string(),
                        tls_certificate_path: b
                            .opt("tls_certificate_path")
                            .unwrap_or("")
                            .to_string(),
                        tls_key_path: b.opt("tls_key_path").unwrap_or("").to_string(),
                        tls_alpn: b.list("tls_alpn"),
                        client_fingerprint: b
                            .opt("client_fingerprint")
                            .unwrap_or("chrome")
                            .to_string(),
                        reality_handshake_server: b
                            .opt("reality_handshake_server")
                            .unwrap_or("www.microsoft.com")
                            .to_string(),
                        reality_handshake_server_port: b
                            .opt("reality_handshake_server_port")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(443),
                        reality_private_key: b.opt("reality_private_key").unwrap_or("").to_string(),
                        reality_public_key: b.opt("reality_public_key").unwrap_or("").to_string(),
                        reality_short_id,
                        reality_max_time_difference: b
                            .opt("reality_max_time_difference")
                            .unwrap_or("")
                            .to_string(),
                        transport: b.opt("transport").unwrap_or("tcp").to_string(),
                        transport_path: b.opt("transport_path").unwrap_or("").to_string(),
                        transport_host: b.opt("transport_host").unwrap_or("").to_string(),
                        transport_xhttp_mode: b
                            .opt("transport_xhttp_mode")
                            .unwrap_or("")
                            .to_string(),
                        transport_hosts: b.list("transport_hosts"),
                        transport_service_name: b
                            .opt("transport_service_name")
                            .unwrap_or("")
                            .to_string(),
                        plugin: b.opt("plugin").unwrap_or("").to_string(),
                        plugin_opts: b.opt("plugin_opts").unwrap_or("").to_string(),
                        kcp_header_type: b.opt("kcp_header_type").unwrap_or("").to_string(),
                        kcp_seed: b.opt("kcp_seed").unwrap_or("").to_string(),
                        kcp_mtu: b.opt("kcp_mtu").and_then(|s| s.parse().ok()).unwrap_or(0),
                        kcp_tti: b.opt("kcp_tti").and_then(|s| s.parse().ok()).unwrap_or(0),
                        kcp_uplink_capacity: b
                            .opt("kcp_uplink_capacity")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        kcp_downlink_capacity: b
                            .opt("kcp_downlink_capacity")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        kcp_congestion: b.opt("kcp_congestion").is_some_and(parse_bool),
                        kcp_read_buffer_size: b
                            .opt("kcp_read_buffer_size")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        kcp_write_buffer_size: b
                            .opt("kcp_write_buffer_size")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        kcp_raw: b.opt("kcp_raw").is_some_and(parse_bool),
                        anytls_padding_scheme: b
                            .opt("anytls_padding_scheme")
                            .unwrap_or("")
                            .to_string(),
                        tewfai_uuid: b.opt("tewfai_uuid").unwrap_or("").to_string(),
                        tewfai_password: b.opt("tewfai_password").unwrap_or("").to_string(),
                        tewfai_inbound_transport: b
                            .opt("tewfai_inbound_transport")
                            .unwrap_or("tcp")
                            .to_string(),
                        tewfai_inner_cipher: b
                            .opt("tewfai_inner_cipher")
                            .unwrap_or("aes-256-gcm")
                            .to_string(),
                        tewfai_shaper_profile: b
                            .opt("tewfai_shaper_profile")
                            .unwrap_or("adaptive")
                            .to_string(),
                        tewfai_morph_profile: b
                            .opt("tewfai_morph_profile")
                            .unwrap_or("auto")
                            .to_string(),
                        tewfai_pqc_enabled: b.opt("tewfai_pqc_enabled").is_some_and(parse_bool),
                        tewfai_handover_enabled: b
                            .opt("tewfai_handover_enabled")
                            .is_some_and(parse_bool),
                        tewfai_fec_enabled: b.opt("tewfai_fec_enabled").is_some_and(parse_bool),
                        tewfai_shaper_enabled: b
                            .opt("tewfai_shaper_enabled")
                            .is_some_and(parse_bool),
                        tewfai_mtu: b
                            .opt("tewfai_mtu")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        tewfai_max_streams: b
                            .opt("tewfai_max_streams")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        hysteria2_obfs_type: b.opt("hysteria2_obfs_type").unwrap_or("").to_string(),
                        hysteria2_obfs_password: b
                            .opt("hysteria2_obfs_password")
                            .unwrap_or("")
                            .to_string(),
                        hysteria2_up_mbps: b
                            .opt("hysteria2_up_mbps")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(100),
                        hysteria2_down_mbps: b
                            .opt("hysteria2_down_mbps")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(100),
                        tuic_congestion_control: b
                            .opt("tuic_congestion_control")
                            .unwrap_or("bbr")
                            .to_string(),
                        shadowtls_handshake_server: b
                            .opt("shadowtls_handshake_server")
                            .unwrap_or("www.microsoft.com")
                            .to_string(),
                        shadowtls_handshake_server_port: b
                            .opt("shadowtls_handshake_server_port")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(443),
                        shadowtls_version: b
                            .opt("shadowtls_version")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(3),
                        shadowtls_detour: b.opt("shadowtls_detour").unwrap_or("").to_string(),
                        mieru_transport: b.opt("mieru_transport").unwrap_or("TCP").to_string(),
                        trusttunnel_quic: b.opt("trusttunnel_quic").is_some_and(parse_bool),
                        masque_ipv4_pool: b
                            .opt("masque_ipv4_pool")
                            .unwrap_or("172.16.0.0/24")
                            .to_string(),
                        masque_ipv6_pool: b.opt("masque_ipv6_pool").unwrap_or("").to_string(),
                        masque_mtu: b
                            .opt("masque_mtu")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(1400),
                        openconnect_cookie: b.opt("openconnect_cookie").unwrap_or("").to_string(),
                        openconnect_flavor: b
                            .opt("openconnect_flavor")
                            .unwrap_or("anyconnect")
                            .to_string(),
                        openconnect_user_agent: b
                            .opt("openconnect_user_agent")
                            .unwrap_or("")
                            .to_string(),
                        openconnect_local_hostname: b
                            .opt("openconnect_local_hostname")
                            .unwrap_or("")
                            .to_string(),
                        openconnect_urlpath: b.opt("openconnect_urlpath").unwrap_or("").to_string(),
                        openconnect_address: b
                            .opt("openconnect_address")
                            .unwrap_or("172.16.1.2/24")
                            .to_string(),
                        openconnect_mtu: b
                            .opt("openconnect_mtu")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(1400),
                        openconnect_ip: b.opt("openconnect_ip").is_some_and(parse_bool),
                        openconnect_esp: b.opt("openconnect_esp").is_some_and(parse_bool),
                        openconnect_dtls: b.opt("openconnect_dtls").is_some_and(parse_bool),
                        mtproto_secret: b.opt("mtproto_secret").unwrap_or("").to_string(),
                        mtproto_adtag: b
                            .opt("mtproto_adtag")
                            .or_else(|| b.opt("adtag"))
                            .unwrap_or("")
                            .to_string(),
                        mtproto_faketls: b
                            .opt("mtproto_faketls")
                            .unwrap_or("google.com")
                            .to_string(),
                        mtproto_telegram_ws: b.opt("mtproto_telegram_ws").is_some_and(parse_bool),
                        mtproto_padding: b.opt("mtproto_padding").is_some_and(parse_bool),
                        mtproto_concurrency: b
                            .opt("mtproto_concurrency")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        mtproto_domain_fronting_port: b
                            .opt("mtproto_domain_fronting_port")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        mtproto_domain_fronting_ip: b
                            .opt("mtproto_domain_fronting_ip")
                            .unwrap_or("")
                            .to_string(),
                        mtproto_domain_fronting_proxy_protocol: b
                            .opt("mtproto_domain_fronting_proxy_protocol")
                            .is_some_and(parse_bool),
                        mtproto_prefer_ip: b.opt("mtproto_prefer_ip").unwrap_or("").to_string(),
                        mtproto_auto_update: b.opt("mtproto_auto_update").is_some_and(parse_bool),
                        mtproto_allow_fallback_on_unknown_dc: b
                            .opt("mtproto_allow_fallback_on_unknown_dc")
                            .map(parse_bool)
                            .unwrap_or(true),
                        mtproto_tolerate_time_skewness: b
                            .opt("mtproto_tolerate_time_skewness")
                            .map(|raw| {
                                let t = raw.trim().to_ascii_lowercase();
                                !t.is_empty() && !matches!(t.as_str(), "0" | "false" | "no" | "off")
                            })
                            .unwrap_or(true),
                        mtproto_idle_timeout: b
                            .opt("mtproto_idle_timeout")
                            .unwrap_or("")
                            .to_string(),
                        mtproto_handshake_timeout: b
                            .opt("mtproto_handshake_timeout")
                            .unwrap_or("")
                            .to_string(),
                        awg_version,
                        awg_mtu: b
                            .opt("awg_mtu")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(1280),
                        awg_local_address: b
                            .csv_any(&["awg_local_address"])
                            .unwrap_or_else(|| "10.8.0.1/24".to_string()),
                        awg_client_address: b
                            .csv_any(&[
                                "awg_client_address",
                                "awg_peer_allowed_ips",
                                "awg_allowed_ips",
                            ])
                            .unwrap_or_else(|| "10.8.0.2/32".to_string()),
                        awg_dns: b.opt("awg_dns").unwrap_or("1.1.1.1").to_string(),
                        awg_jc: b.opt("awg_jc").and_then(|s| s.parse().ok()).unwrap_or(4),
                        awg_jmin: b.opt("awg_jmin").and_then(|s| s.parse().ok()).unwrap_or(40),
                        awg_jmax: b.opt("awg_jmax").and_then(|s| s.parse().ok()).unwrap_or(70),
                        awg_s1: b.opt("awg_s1").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_s2: b.opt("awg_s2").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_s3: b.opt("awg_s3").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_s4: b.opt("awg_s4").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_h1: b
                            .opt("awg_h1")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("1")
                            .to_string(),
                        awg_h2: b
                            .opt("awg_h2")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("2")
                            .to_string(),
                        awg_h3: b
                            .opt("awg_h3")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("3")
                            .to_string(),
                        awg_h4: b
                            .opt("awg_h4")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("4")
                            .to_string(),
                        awg_i1: b.opt("awg_i1").unwrap_or("").to_string(),
                        awg_i2: b.opt("awg_i2").unwrap_or("").to_string(),
                        awg_i3: b.opt("awg_i3").unwrap_or("").to_string(),
                        awg_i4: b.opt("awg_i4").unwrap_or("").to_string(),
                        awg_i5: b.opt("awg_i5").unwrap_or("").to_string(),
                        awg_j1: b.opt("awg_j1").unwrap_or("").to_string(),
                        awg_j2: b.opt("awg_j2").unwrap_or("").to_string(),
                        awg_j3: b.opt("awg_j3").unwrap_or("").to_string(),
                        awg_itime: b.opt("awg_itime").and_then(|s| s.parse().ok()).unwrap_or(0),
                        awg_header_protection_key: b
                            .opt("awg_header_protection_key")
                            .unwrap_or("")
                            .to_string(),
                        awg_content_padding_addition: b
                            .opt("awg_content_padding_addition")
                            .unwrap_or("")
                            .to_string(),
                        awg_random_trailers: b.opt("awg_random_trailers").is_some_and(parse_bool),
                        awg_disable_cookies: b.opt("awg_disable_cookies").is_some_and(parse_bool),
                        awg_rekey_after_time: b
                            .opt("awg_rekey_after_time")
                            .unwrap_or("")
                            .to_string(),
                        awg_rekey_timeout: b.opt("awg_rekey_timeout").unwrap_or("").to_string(),
                        awg_reject_after_time: b
                            .opt("awg_reject_after_time")
                            .unwrap_or("")
                            .to_string(),
                        awg_keepalive_timeout: b
                            .opt("awg_keepalive_timeout")
                            .unwrap_or("")
                            .to_string(),
                        awg_max_handshake_attempts: b
                            .opt("awg_max_handshake_attempts")
                            .unwrap_or("")
                            .to_string(),
                        awg_keepalive: b
                            .opt("awg_keepalive")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(25),
                        awg_private_key: b.opt("awg_private_key").unwrap_or("").to_string(),
                        awg_server_public_key: b
                            .opt("awg_server_public_key")
                            .unwrap_or("")
                            .to_string(),
                        awg_client_private_key: b
                            .opt("awg_client_private_key")
                            .unwrap_or("")
                            .to_string(),
                        awg_peer_public_key: b.opt("awg_peer_public_key").unwrap_or("").to_string(),
                        awg_preshared_key: b.opt("awg_preshared_key").unwrap_or("").to_string(),
                        tailscale_auth_key: b.opt("tailscale_auth_key").unwrap_or("").to_string(),
                        tailscale_control_url: b
                            .opt("tailscale_control_url")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_hostname: b.opt("tailscale_hostname").unwrap_or("").to_string(),
                        tailscale_advertise_exit_node: b
                            .opt("tailscale_advertise_exit_node")
                            .is_some_and(parse_bool),
                        tailscale_advertise_routes: b.csv_list("tailscale_advertise_routes"),
                        tailscale_accept_routes: b
                            .opt("tailscale_accept_routes")
                            .is_some_and(parse_bool),
                        tailscale_mode: b.opt("tailscale_mode").unwrap_or("").to_string(),
                        tailscale_auto_firewall: b
                            .opt("tailscale_auto_firewall")
                            .is_some_and(parse_bool),
                        tailscale_masquerade: b.opt("tailscale_masquerade").is_some_and(parse_bool),
                        tailscale_use_exit_node: b
                            .opt("tailscale_use_exit_node")
                            .or_else(|| b.opt("tailscale_exit_node"))
                            .unwrap_or("")
                            .to_string(),
                        tailscale_ephemeral: b.opt("tailscale_ephemeral").is_some_and(parse_bool),
                        tailscale_exit_node_allow_lan_access: b
                            .opt("tailscale_exit_node_allow_lan_access")
                            .is_some_and(parse_bool),
                        tailscale_accept_dns: b.opt("tailscale_accept_dns").is_none_or(parse_bool),
                        tailscale_accept_default_resolvers: b
                            .opt("tailscale_accept_default_resolvers")
                            .is_none_or(parse_bool),
                        tailscale_relay_server_port: b
                            .opt("tailscale_relay_server_port")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_relay_server_static_endpoints: b
                            .csv_list("tailscale_relay_server_static_endpoints"),
                        tailscale_system_interface: b
                            .opt("tailscale_system_interface")
                            .is_some_and(parse_bool),
                        tailscale_system_interface_name: b
                            .opt("tailscale_system_interface_name")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_system_interface_mtu: b
                            .opt("tailscale_system_interface_mtu")
                            .unwrap_or("")
                            .to_string(),
                        tailscale_udp_timeout: b
                            .opt("tailscale_udp_timeout")
                            .unwrap_or("")
                            .to_string(),
                        isolate_lan_for_users: b
                            .opt("isolate_lan_for_users")
                            .is_some_and(parse_bool),
                        isolated_users: b.list("isolated_users"),
                        isolated_subnets: b.list("isolated_subnets"),
                        wdtt_mode: b.opt("wdtt_mode").unwrap_or("").to_string(),
                        wdtt_obfs: b.opt("wdtt_obfs").unwrap_or("").to_string(),
                        wdtt_raw_port: b
                            .opt("wdtt_raw_port")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        wdtt_network: b.opt("wdtt_network").unwrap_or("").to_string(),
                        wdtt_ipv4_pool: b.opt("wdtt_ipv4_pool").unwrap_or("").to_string(),
                        wdtt_raw_ipv4_pool: b.opt("wdtt_raw_ipv4_pool").unwrap_or("").to_string(),
                        wdtt_client_dns: b.opt("wdtt_client_dns").unwrap_or("").to_string(),
                        wdtt_mtu: b.opt("wdtt_mtu").and_then(|s| s.parse().ok()).unwrap_or(0),
                        clients_managed,
                        clients: parsed_clients,
                        inbound_json: b.opt("inbound_json").unwrap_or("").to_string(),
                    });
                    imported += 1;
                }
                #[cfg(feature = "parental")]
                "profile" | "parental_profile" => {
                    let mut device_ips = b.list("device_ip");
                    for extra in b.list("device_ips") {
                        if !device_ips.contains(&extra) {
                            device_ips.push(extra);
                        }
                    }
                    for extra in b.list("devices") {
                        if !device_ips.contains(&extra) {
                            device_ips.push(extra);
                        }
                    }
                    self.profiles.push(ParentalProfile {
                        id: b.name.clone(),
                        enabled: b.opt("enabled").is_none_or(parse_bool),
                        label: b
                            .opt("label")
                            .or_else(|| b.opt("name"))
                            .unwrap_or(&b.name)
                            .to_string(),
                        avatar: b.opt("avatar").unwrap_or("").to_string(),
                        device_ips,
                        safe_search: b.opt("safe_search").is_some_and(parse_bool),
                        block_doh: b.opt("block_doh").is_some_and(parse_bool),
                        daily_quota_minutes: b
                            .opt("daily_quota_minutes")
                            .or_else(|| b.opt("daily_limit_minutes"))
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        used_minutes_today: b
                            .opt("used_minutes_today")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        paused_until_unix: b
                            .opt("paused_until_unix")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        blocked_categories: b.list("blocked_categories"),
                        blocked_domains: b.list("blocked_domains"),
                        schedule_ref: b
                            .opt("schedule_ref")
                            .or_else(|| b.opt("schedule"))
                            .unwrap_or("")
                            .to_string(),
                        notify: b.opt("notify").is_some_and(parse_bool),
                    });
                    imported += 1;
                }
                #[cfg(feature = "parental")]
                "schedule" | "parental_schedule" => {
                    let mut profile_refs = b.list("profile");
                    for extra in b.list("profile_refs") {
                        if !profile_refs.contains(&extra) {
                            profile_refs.push(extra);
                        }
                    }
                    let mut device_ips = b.list("device_ip");
                    for extra in b.list("device_ips") {
                        if !device_ips.contains(&extra) {
                            device_ips.push(extra);
                        }
                    }
                    self.schedules.push(ScheduleRule {
                        id: b.name.clone(),
                        enabled: b.opt("enabled").is_none_or(parse_bool),
                        label: b
                            .opt("label")
                            .or_else(|| b.opt("name"))
                            .unwrap_or(&b.name)
                            .to_string(),
                        profile_refs,
                        device_ips,
                        target: b
                            .opt("target")
                            .or_else(|| b.opt("target_id"))
                            .unwrap_or("")
                            .to_string(),
                        sections: b.list("sections"),
                        action: b.opt("action").unwrap_or("block").to_string(),
                        time_mode: b.opt("time_mode").unwrap_or("range").to_string(),
                        start_time: b.opt("start_time").unwrap_or("").to_string(),
                        end_time: b.opt("end_time").unwrap_or("").to_string(),
                        days: b.list("days"),
                        daily_quota_minutes: b
                            .opt("daily_quota_minutes")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        blocked_domains: b.list("blocked_domains"),
                        blocked_categories: b.list("blocked_categories"),
                        mode: b.opt("mode").unwrap_or("").to_string(),
                        dns_level: b.opt("dns_level").unwrap_or("").to_string(),
                        notify: b.opt("notify").is_some_and(parse_bool),
                    });
                    imported += 1;
                }
                #[cfg(feature = "parental")]
                "guest_mode" => {
                    self.guest_mode = GuestModeConfig {
                        enabled: b.opt("enabled").is_some_and(parse_bool),
                        mode: b.opt("mode").unwrap_or("selected").to_string(),
                        guest_devices: b.list("guest_devices"),
                        trusted_devices: b.list("trusted_devices"),
                        isolate_lan: b.opt("isolate_lan").is_none_or(parse_bool),
                        block_router_admin: b.opt("block_router_admin").is_none_or(parse_bool),
                        allow_proxy: b.opt("allow_proxy").is_none_or(parse_bool),
                        daily_time_limit: b
                            .opt("daily_time_limit")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        daily_traffic_limit: b
                            .opt("daily_traffic_limit")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        bandwidth_limit_mbps: b
                            .opt("bandwidth_limit_mbps")
                            .or_else(|| b.opt("bandwidth_limit"))
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0),
                        allowed_ports: b
                            .list("allowed_ports")
                            .into_iter()
                            .filter_map(|p| p.parse::<u16>().ok())
                            .collect(),
                        allowed_domains: b.list("allowed_domains"),
                        landing_url: b.opt("landing_url").unwrap_or("").to_string(),
                        start_time: b.opt("start_time").unwrap_or("").to_string(),
                        end_time: b.opt("end_time").unwrap_or("").to_string(),
                        days: b.list("days"),
                        notify: b.opt("notify").is_some_and(parse_bool),
                    };
                    imported += 1;
                }
                _ => {}
            }
        }
        for b in blocks {
            if b.kind != "section" {
                continue;
            }
            let refs = b.list("outbound_source_refs");
            let allow_generic = refs.len() == 1;
            for ref_id in &refs {
                let Some(src) = self.outbound_sources.iter_mut().find(|s| s.id == *ref_id) else {
                    continue;
                };
                let ref_matches_type = ref_id.starts_with("src_")
                    && ref_id[4..].split('_').next().is_some_and(|prefix| {
                        prefix.eq_ignore_ascii_case(&src.source_type)
                            || (prefix.eq_ignore_ascii_case("wg") && src.source_type == "wireguard")
                    });
                if allow_generic || ref_matches_type {
                    fill_outbound_source_from_uci_block(src, b, true, allow_generic);
                }
            }
        }
        let mut legacy_balancer_aliases: HashMap<String, String> = HashMap::new();
        imported += self.import_balancer_blocks_from_uci(
            blocks,
            &mut balancer_section_links,
            &mut legacy_balancer_aliases,
        );
        imported += self.apply_legacy_priority_and_links_migration(
            blocks,
            &balancer_section_links,
            &legacy_balancer_aliases,
        );
        self.reconcile_masque_node_renames(&prev_sources);
        self.apply_relax_probe_intervals_v1();
        self.apply_fail_closed_auto_defaults();
        self.apply_selective_tproxy_default_v1();
        self.apply_ai_lists_1_8();
        self.apply_strip_redundant_composite_parent_domains_v1();
        self.apply_separate_condition_domains_v1(None);
        self.apply_section_condition_operator_default_or_v1();
        imported
    }

    #[inline(never)]
    pub(super) fn import_balancer_blocks_from_uci(
        &mut self,
        blocks: &[LegacyUciBlock],
        balancer_section_links: &mut Vec<(String, Vec<String>)>,
        legacy_balancer_aliases: &mut HashMap<String, String>,
    ) -> usize {
        let parse_bool = |v: &str| v == "1" || v.eq_ignore_ascii_case("true") || v == "yes";
        let mut imported = 0usize;

        let parse_one = |b: &LegacyUciBlock,
                         bal_id: String,
                         bal_name: String,
                         balancer_type: String| {
            let check_interval = b
                .opt("check_interval")
                .or_else(|| b.opt("interval"))
                .map(parse_duration_secs)
                .unwrap_or(180);
            let default_mode = if balancer_type.eq_ignore_ascii_case("priority") {
                "priority"
            } else {
                "least_test"
            };
            let balancer_mode = if balancer_type.eq_ignore_ascii_case("priority") {
                "priority".to_string()
            } else {
                b.opt("mode").unwrap_or(default_mode).to_string()
            };
            let default_interrupt =
                default_balancer_interrupt_exist_connections(&balancer_type, &balancer_mode);
            let default_pick_fastest = balancer_type.eq_ignore_ascii_case("priority");
            let (detect_server_country, detect_server_country_mode) =
                parse_detect_server_country_uci(b.opt("detect_server_country"));
            Box::new(BalancerConfig {
                id: bal_id,
                enabled: b.opt("enabled").is_none_or(parse_bool),
                name: bal_name,
                balancer_type,
                mode: balancer_mode,
                testing_url: b
                    .opt("testing_url")
                    .or_else(|| b.opt("health_url"))
                    .or_else(|| b.opt("url"))
                    .unwrap_or("https://www.gstatic.com/generate_204")
                    .to_string(),
                testing_urls: b.list("testing_urls"),
                expected_status_by_url: parse_expected_status_by_url_list(
                    &b.list("expected_status_by_url"),
                ),
                multi_url_strategy: b
                    .opt("multi_url_strategy")
                    .or_else(|| b.opt("url_aggregation"))
                    .unwrap_or("")
                    .to_string(),
                check_interval,
                check_interval_jitter: b
                    .opt("check_interval_jitter")
                    .and_then(|s| s.trim().trim_end_matches('%').trim().parse().ok())
                    .unwrap_or(0),
                urltest_active_check_interval: b
                    .opt("urltest_active_check_interval")
                    .or_else(|| {
                        if b.kind == "urltest" {
                            b.opt("interval")
                        } else {
                            None
                        }
                    })
                    .unwrap_or("")
                    .to_string(),
                idle_timeout: b.opt("idle_timeout").unwrap_or("").to_string(),
                tolerance: b
                    .opt("tolerance")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(50),
                sticky_hash: b
                    .opt("sticky_hash")
                    .or_else(|| b.opt("sticky_hash_field"))
                    .unwrap_or("")
                    .to_string(),
                quota_mib: b.opt("quota_mib").and_then(|s| s.parse().ok()).unwrap_or(0),
                fallback_section: b.opt("fallback_section").unwrap_or("").to_string(),
                balancer_pool: b.list("balancer_pool"),
                passive_check: b.opt("passive_check").is_none_or(parse_bool),
                early_abort: b
                    .opt("early_abort")
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty() && s != "auto")
                    .map(|s| parse_bool(&s)),
                early_abort_threshold: b
                    .opt("early_abort_threshold")
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(0),
                early_abort_quarantine: b
                    .opt("early_abort_quarantine")
                    .unwrap_or("")
                    .trim()
                    .to_string(),
                interrupt_exist_connections: b
                    .opt("interrupt_exist_connections")
                    .map(parse_bool)
                    .unwrap_or(default_interrupt),
                health_urls: b.list("health_urls"),
                active_check_interval: if default_pick_fastest {
                    b.opt("active_check_interval").unwrap_or("15s").to_string()
                } else {
                    b.opt("active_check_interval").unwrap_or("").to_string()
                },
                check_timeout: b.opt("check_timeout").unwrap_or("2s").to_string(),
                recovery_check_interval: b
                    .opt("recovery_check_interval")
                    .unwrap_or("30s")
                    .to_string(),
                pick_fastest: b
                    .opt("pick_fastest")
                    .map(parse_bool)
                    .unwrap_or(default_pick_fastest),
                switch_to_faster_same_priority: b
                    .opt("switch_to_faster_same_priority")
                    .is_some_and(parse_bool),
                fastest_check_interval: b
                    .opt("fastest_check_interval")
                    .unwrap_or("10m")
                    .to_string(),
                filter_mode: b.opt("filter_mode").unwrap_or("").to_string(),
                detect_server_country,
                detect_server_country_mode,
                pin_dashboard: b.opt("pin_dashboard").is_some_and(parse_bool),
                include_proxy_parameters: b.opt("include_proxy_parameters").is_some_and(parse_bool),
                exclude_proxy_parameters: b.opt("exclude_proxy_parameters").is_some_and(parse_bool),
                exclude_nested_balancers: b.opt("exclude_nested_balancers").is_some_and(parse_bool),
                include_prefixes: b.list("include_prefixes"),
                include_country_flags: b.merge_lists("include_countries", "include_country_flags"),
                include_servers: b.merge_raw_lists("include_outbounds", "include_servers"),
                include_regex: b.raw_list("include_regex"),
                include_name_regex: b.opt("include_name_regex").unwrap_or("").to_string(),
                include_protocols: b.list("include_protocols"),
                include_transports: b.list("include_transports"),
                include_security_types: b
                    .merge_lists("include_securities", "include_security_types"),
                include_ports: b.list("include_ports"),
                exclude_prefixes: b.list("exclude_prefixes"),
                exclude_country_flags: b.merge_lists("exclude_countries", "exclude_country_flags"),
                exclude_servers: b.merge_raw_lists("exclude_outbounds", "exclude_servers"),
                exclude_regex: b.raw_list("exclude_regex"),
                exclude_name_regex: b.opt("exclude_name_regex").unwrap_or("").to_string(),
                exclude_protocols: b.list("exclude_protocols"),
                exclude_transports: b.list("exclude_transports"),
                exclude_security_types: b
                    .merge_lists("exclude_securities", "exclude_security_types"),
                exclude_ports: b.list("exclude_ports"),
                outbound_group_levels: b.list("outbound_group_levels"),
                ..Default::default()
            })
        };

        // Pass A: import canonical 2.0 `balancer` blocks first so legacy blocks never shadow or duplicate them.
        for b in blocks.iter().filter(|b| b.kind == "balancer") {
            let balancer_type = b.opt("balancer_type").unwrap_or("urltest").to_string();
            let bal_name = b.opt("name").unwrap_or(&b.name).to_string();
            let sec_ref = b.opt("section").unwrap_or("").trim();
            let bal_id = if !b.name.trim().is_empty() {
                b.name.clone()
            } else if sec_ref.is_empty() {
                format!(
                    "bal_{}",
                    bal_name.trim().to_ascii_lowercase().replace(' ', "_")
                )
            } else {
                format!("bal_{sec_ref}_{bal_name}")
            };
            let sec_links = b.list("section");
            if let Some(existing) = self.balancers.iter().find(|e| e.id == bal_id) {
                if !sec_links.is_empty() {
                    balancer_section_links.push((existing.id.clone(), sec_links));
                }
                continue;
            }
            balancer_section_links.push((bal_id.clone(), sec_links));
            self.balancers
                .push(*parse_one(b, bal_id, bal_name, balancer_type));
            imported += 1;
        }

        // Pass B: import legacy `urltest` / `priority_group` only if no equivalent balancer already exists (#731).
        for b in blocks
            .iter()
            .filter(|b| matches!(b.kind.as_str(), "urltest" | "priority_group"))
        {
            let default_btype = if b.kind == "priority_group" {
                "priority"
            } else {
                "urltest"
            };
            let balancer_type = b.opt("balancer_type").unwrap_or(default_btype).to_string();
            let bal_name = b.opt("name").unwrap_or(&b.name).to_string();
            let sec_ref = b.opt("section").unwrap_or("").trim();
            let sec_links = b.list("section");
            let expected_id = if sec_ref.is_empty() {
                format!(
                    "bal_{}",
                    bal_name.trim().to_ascii_lowercase().replace(' ', "_")
                )
            } else {
                format!("bal_{sec_ref}_{bal_name}")
            };
            let norm_name = bal_name.trim();
            let canonical_id = self
                .balancers
                .iter()
                .find(|existing| {
                    (!b.name.is_empty() && existing.id == b.name)
                        || existing.id == expected_id
                        || (existing.balancer_type.eq_ignore_ascii_case(&balancer_type)
                            && !norm_name.is_empty()
                            && existing.name.trim().eq_ignore_ascii_case(norm_name))
                })
                .map(|existing| existing.id.clone());

            if let Some(canon_id) = canonical_id {
                if !b.name.is_empty() && b.name != canon_id {
                    legacy_balancer_aliases.insert(b.name.clone(), canon_id.clone());
                }
                if !sec_links.is_empty() {
                    balancer_section_links.push((canon_id, sec_links));
                }
                continue;
            }

            let bal_id = if b.kind == "urltest" && (b.name.is_empty() || b.name.starts_with("cfg"))
            {
                expected_id
            } else if !b.name.trim().is_empty() {
                b.name.clone()
            } else {
                expected_id
            };
            balancer_section_links.push((bal_id.clone(), sec_links));
            self.balancers
                .push(*parse_one(b, bal_id, bal_name, balancer_type));
            imported += 1;
        }

        imported
    }

    #[inline(never)]
    pub(super) fn apply_legacy_priority_and_links_migration(
        &mut self,
        blocks: &[LegacyUciBlock],
        balancer_section_links: &[(String, Vec<String>)],
        legacy_balancer_aliases: &HashMap<String, String>,
    ) -> usize {
        let mut added = 0usize;
        let push_unique = |vec: &mut Vec<String>, item: String| {
            if !item.is_empty() && !vec.contains(&item) {
                vec.push(item);
            }
        };

        // 1. Migrate inline section `selector_proxy_links` / `proxy_links` into an OutboundSource.
        for b in blocks.iter().filter(|b| b.kind == "section") {
            let mut links: Vec<String> = Vec::new();
            let mut push_lines = |raw: &str| {
                for line in raw.lines() {
                    let t = line.trim();
                    if !t.is_empty() && !t.starts_with('#') {
                        push_unique(&mut links, t.to_string());
                    }
                }
            };
            for key in ["selector_proxy_links", "proxy_links"] {
                for item in b.raw_list(key) {
                    push_lines(&item);
                }
            }
            for key in ["selector_proxy_links_text", "proxy_links_text"] {
                if let Some(raw) = b.opt(key) {
                    push_lines(raw);
                }
            }
            if links.is_empty() {
                continue;
            }
            let Some(sec_idx) = self.sections.iter().position(|s| s.id == b.name) else {
                continue;
            };
            let existing_src_id = self.sections[sec_idx]
                .outbound_source_refs
                .iter()
                .find(|rid| {
                    self.outbound_sources.iter().any(|s| {
                        s.id == **rid && matches!(s.source_type.as_str(), "links" | "selector")
                    })
                })
                .cloned();
            if let Some(src_id) = existing_src_id {
                if let Some(src) = self.outbound_sources.iter_mut().find(|s| s.id == src_id) {
                    for l in links {
                        push_unique(&mut src.proxy_links, l);
                    }
                }
                continue;
            }
            let src_id = format!("src_{}_links", b.name);
            let sec_label = self.sections[sec_idx].label.clone();
            if let Some(src) = self.outbound_sources.iter_mut().find(|s| s.id == src_id) {
                for l in links {
                    push_unique(&mut src.proxy_links, l);
                }
            } else {
                self.outbound_sources.push(OutboundSource {
                    id: src_id.clone(),
                    enabled: true,
                    name: format!("{sec_label} (links)"),
                    source_type: "links".to_string(),
                    proxy_links: links,
                    ..Default::default()
                });
                added += 1;
            }
            push_unique(&mut self.sections[sec_idx].outbound_source_refs, src_id);
        }

        // 1b. Migrate legacy `subscription_url` & `section_interface` blocks + inline section sources.
        for b in blocks.iter().filter(|b| b.kind == "subscription_url") {
            let Some(url) = b.opt("url").map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let sec_id = b.opt("section").map(str::trim).unwrap_or("");
            let sub_name = b
                .opt("name")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(url);
            let sub_enabled = b.opt("enabled").is_none_or(parse_uci_bool);
            let sub_prefix = b.opt("prefix").map(str::trim).unwrap_or("");
            let src_id = if !b.name.is_empty() && b.name != "subscription_url" {
                format!("src_{}", b.name)
            } else {
                format!(
                    "src_sub_{}",
                    sec_id.to_ascii_lowercase().replace([' ', '-'], "_")
                )
            };
            if let Some(existing) = self.outbound_sources.iter_mut().find(|s| {
                s.id == src_id
                    || s.subscription_urls
                        .iter()
                        .any(|u| u.trim().eq_ignore_ascii_case(url))
            }) {
                push_unique(&mut existing.subscription_urls, url.to_string());
                let exist_id = existing.id.clone();
                if let Some(sec) = self.sections.iter_mut().find(|s| s.id == sec_id) {
                    push_unique(&mut sec.outbound_source_refs, exist_id);
                }
            } else {
                self.outbound_sources.push(OutboundSource {
                    id: src_id.clone(),
                    enabled: sub_enabled,
                    name: sub_name.to_string(),
                    source_type: "subscription".to_string(),
                    subscription_urls: vec![url.to_string()],
                    prefix_nodes: !sub_prefix.is_empty(),
                    node_prefix: sub_prefix.to_string(),
                    ..Default::default()
                });
                added += 1;
                if let Some(sec) = self.sections.iter_mut().find(|s| s.id == sec_id) {
                    push_unique(&mut sec.outbound_source_refs, src_id);
                }
            }
        }
        for b in blocks.iter().filter(|b| b.kind == "section_interface") {
            let Some(sec_id) = b.opt("section").map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let Some(iface) = b
                .opt("interface")
                .or_else(|| b.opt("name"))
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            if let Some(sec) = self.sections.iter_mut().find(|s| s.id == sec_id) {
                push_unique(&mut sec.interfaces, iface.to_string());
            }
        }
        for b in blocks.iter().filter(|b| b.kind == "section") {
            let Some(sec_idx) = self.sections.iter().position(|s| s.id == b.name) else {
                continue;
            };
            let sec_label = self.sections[sec_idx].label.clone();
            let sub_urls: Vec<String> = b
                .clean_tokens(&["subscription_urls", "subscription_url", "url"])
                .into_iter()
                .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
                .collect();
            if !sub_urls.is_empty() && self.sections[sec_idx].outbound_source_refs.is_empty() {
                let src_id = format!("src_{}_sub", b.name);
                if !self.outbound_sources.iter().any(|s| s.id == src_id) {
                    self.outbound_sources.push(OutboundSource {
                        id: src_id.clone(),
                        enabled: true,
                        name: format!("{sec_label} (subscription)"),
                        source_type: "subscription".to_string(),
                        subscription_urls: sub_urls,
                        ..Default::default()
                    });
                    added += 1;
                }
                push_unique(&mut self.sections[sec_idx].outbound_source_refs, src_id);
            }
            let raw_ojs = b.raw_list("outbound_jsons");
            if !raw_ojs.is_empty()
                && !self.sections[sec_idx]
                    .outbound_source_refs
                    .iter()
                    .any(|rid| {
                        self.outbound_sources
                            .iter()
                            .any(|s| s.id == *rid && s.source_type == "outbound_json")
                    })
            {
                let src_id = format!("src_{}_json", b.name);
                if !self.outbound_sources.iter().any(|s| s.id == src_id) {
                    self.outbound_sources.push(OutboundSource {
                        id: src_id.clone(),
                        enabled: true,
                        name: format!("{sec_label} (JSON)"),
                        source_type: "outbound_json".to_string(),
                        outbound_jsons: raw_ojs,
                        ..Default::default()
                    });
                    added += 1;
                }
                push_unique(&mut self.sections[sec_idx].outbound_source_refs, src_id);
            }
            let amnezia_raw = b.raw_list("amnezia_configs");
            if !amnezia_raw.is_empty()
                && !self.sections[sec_idx]
                    .outbound_source_refs
                    .iter()
                    .any(|rid| {
                        self.outbound_sources
                            .iter()
                            .any(|s| s.id == *rid && s.source_type == "amnezia")
                    })
            {
                let src_id = format!("src_{}_awg", b.name);
                if !self.outbound_sources.iter().any(|s| s.id == src_id) {
                    self.outbound_sources.push(OutboundSource {
                        id: src_id.clone(),
                        enabled: true,
                        name: format!("{sec_label} (Amnezia)"),
                        source_type: "amnezia".to_string(),
                        amnezia_configs: amnezia_raw,
                        ..Default::default()
                    });
                    added += 1;
                }
                push_unique(&mut self.sections[sec_idx].outbound_source_refs, src_id);
            }
        }

        // 2. Link `balancer` / `urltest` / `priority_group` blocks with `option section` to section.balancer_refs.
        for (bal_id, sec_refs) in balancer_section_links {
            if !self.balancers.iter().any(|bal| bal.id == *bal_id) {
                continue;
            }
            for sec_id in sec_refs {
                if let Some(sec) = self.sections.iter_mut().find(|s| s.id == *sec_id) {
                    push_unique(&mut sec.balancer_refs, bal_id.clone());
                }
            }
        }

        // 3. Import legacy `priority_level` blocks into ordered OutboundGroup + balancer levels (#459).
        let mut levels_by_group: Vec<(usize, i64, &LegacyUciBlock)> = blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| b.kind == "priority_level")
            .map(|(idx, b)| {
                let order = b
                    .opt("order")
                    .and_then(|v| v.trim().parse::<i64>().ok())
                    .unwrap_or(0);
                (idx, order, b)
            })
            .collect();
        levels_by_group.sort_by_key(|(idx, order, _)| (*order, *idx));

        for (_, _, b) in levels_by_group {
            let raw_group_id = b.opt("group").map(str::trim).unwrap_or("");
            if raw_group_id.is_empty() {
                continue;
            }
            let group_id = legacy_balancer_aliases
                .get(raw_group_id)
                .map(String::as_str)
                .unwrap_or(raw_group_id);
            let Some(bal_idx) = self.balancers.iter().position(|bal| bal.id == group_id) else {
                continue;
            };
            let mut linked_sec_ids: Vec<String> = Vec::new();
            for (bid, srefs) in balancer_section_links {
                if bid == group_id || bid == raw_group_id {
                    for sid in srefs {
                        push_unique(&mut linked_sec_ids, sid.clone());
                    }
                }
            }
            for sec in &self.sections {
                if sec.balancer_refs.iter().any(|bid| bid == group_id) {
                    push_unique(&mut linked_sec_ids, sec.id.clone());
                }
            }
            let mut linked_source_refs: Vec<String> = Vec::new();
            for sid in &linked_sec_ids {
                if let Some(sec) = self.sections.iter().find(|s| s.id == *sid) {
                    for sref in &sec.outbound_source_refs {
                        push_unique(&mut linked_source_refs, sref.clone());
                    }
                }
            }

            let lvl_enabled = b.opt("enabled").is_none_or(parse_uci_bool);
            let is_direct = b.opt("direct").is_some_and(parse_uci_bool);
            let lvl_name = b.opt("name").unwrap_or(&b.name).to_string();

            let mut include_countries = b.merge_lists("include_countries", "country");
            for c in b.list("include_country_flags") {
                push_unique(&mut include_countries, c);
            }
            let exclude_countries = b.merge_lists("exclude_countries", "exclude_country_flags");
            let mut include_servers = b.merge_raw_lists("include_outbounds", "server_name");
            for s in b.raw_list("include_servers") {
                push_unique(&mut include_servers, s);
            }
            let exclude_servers = b.merge_raw_lists("exclude_outbounds", "exclude_servers");
            let mut include_regex = b.raw_list("include_regex");
            for r in b.raw_list("regex") {
                push_unique(&mut include_regex, r);
            }
            let exclude_regex = b.raw_list("exclude_regex");
            let include_name_regex = b.opt("include_name_regex").unwrap_or("").to_string();
            let exclude_name_regex = b.opt("exclude_name_regex").unwrap_or("").to_string();
            let include_prefixes = b.list("include_prefixes");
            let exclude_prefixes = b.list("exclude_prefixes");
            let include_protocols = b.list("include_protocols");
            let exclude_protocols = b.list("exclude_protocols");
            let include_transports = b.list("include_transports");
            let exclude_transports = b.list("exclude_transports");
            let include_security_types =
                b.merge_lists("include_securities", "include_security_types");
            let exclude_security_types =
                b.merge_lists("exclude_securities", "exclude_security_types");
            let include_ports = b.list("include_ports");
            let exclude_ports = b.list("exclude_ports");
            let include_proxy_parameters = b
                .opt("include_proxy_parameters")
                .is_some_and(parse_uci_bool);
            let exclude_proxy_parameters = b
                .opt("exclude_proxy_parameters")
                .is_some_and(parse_uci_bool);
            let (detect_server_country, detect_server_country_mode) =
                parse_detect_server_country_uci(b.opt("detect_server_country"));

            let has_inc = !include_countries.is_empty()
                || !include_servers.is_empty()
                || !include_regex.is_empty()
                || !include_name_regex.is_empty()
                || !include_prefixes.is_empty()
                || !include_protocols.is_empty()
                || !include_transports.is_empty()
                || !include_security_types.is_empty()
                || !include_ports.is_empty();
            let has_exc = !exclude_countries.is_empty()
                || !exclude_servers.is_empty()
                || !exclude_regex.is_empty()
                || !exclude_name_regex.is_empty()
                || !exclude_prefixes.is_empty()
                || !exclude_protocols.is_empty()
                || !exclude_transports.is_empty()
                || !exclude_security_types.is_empty()
                || !exclude_ports.is_empty();
            let filter_mode = b
                .opt("filter_mode")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    if has_inc && has_exc {
                        "mixed".to_string()
                    } else if has_exc {
                        "exclude".to_string()
                    } else {
                        "include".to_string()
                    }
                });

            if !self.balancers[bal_idx]
                .priority_levels
                .iter()
                .any(|lvl| lvl.name == lvl_name)
            {
                self.balancers[bal_idx]
                    .priority_levels
                    .push(PriorityLevelConfig {
                        name: lvl_name.clone(),
                        direct: is_direct,
                        filter_mode: filter_mode.clone(),
                        include_countries: include_countries.clone(),
                        exclude_countries: exclude_countries.clone(),
                        include_servers: include_servers.clone(),
                        exclude_servers: exclude_servers.clone(),
                        include_regex: include_regex.join("\n"),
                        exclude_regex: exclude_regex.join("\n"),
                    });
            }

            if is_direct {
                if lvl_enabled {
                    push_unique(
                        &mut self.balancers[bal_idx].outbound_group_levels,
                        "direct".to_string(),
                    );
                }
                added += 1;
                continue;
            }

            let grp = OutboundGroup {
                id: b.name.clone(),
                enabled: lvl_enabled,
                name: lvl_name,
                source_refs: linked_source_refs,
                filter_mode,
                detect_server_country,
                detect_server_country_mode,
                include_proxy_parameters,
                exclude_proxy_parameters,
                include_prefixes,
                include_country_flags: include_countries,
                include_servers,
                include_regex,
                include_name_regex,
                include_protocols,
                include_transports,
                include_security_types,
                include_ports,
                exclude_prefixes,
                exclude_country_flags: exclude_countries,
                exclude_servers,
                exclude_regex,
                exclude_name_regex,
                exclude_protocols,
                exclude_transports,
                exclude_security_types,
                exclude_ports,
                ..Default::default()
            };
            if let Some(existing) = self.outbound_groups.iter_mut().find(|g| g.id == grp.id) {
                *existing = grp;
            } else {
                self.outbound_groups.push(grp);
            }
            if lvl_enabled {
                push_unique(
                    &mut self.balancers[bal_idx].outbound_group_levels,
                    b.name.clone(),
                );
                for sid in &linked_sec_ids {
                    if let Some(sec) = self.sections.iter_mut().find(|s| s.id == *sid) {
                        push_unique(&mut sec.outbound_group_refs, b.name.clone());
                    }
                }
            }
            added += 1;
        }
        added
    }

    /// Propagates MASQUE node renames across section/balancer/group references and persisted
    /// Dashboard selection (`active_selected_tag`) when `masque_configs` entries are renamed.
    pub fn reconcile_masque_node_renames(
        &mut self,
        prev_sources: &HashMap<String, OutboundSource>,
    ) {
        #[derive(Clone)]
        struct MasqueSnapshotEntry {
            raw_name: String,
            eff_tag: String,
            identity_key: String,
        }

        fn norm_key_b64(raw: &str) -> String {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return String::new();
            }
            if trimmed.contains("-----BEGIN") {
                trimmed
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && !l.starts_with("-----"))
                    .collect::<Vec<_>>()
                    .concat()
            } else {
                trimmed.split_whitespace().collect::<Vec<_>>().concat()
            }
        }

        fn extract_snapshot(src: &OutboundSource) -> Vec<MasqueSnapshotEntry> {
            let pfx = if src.prefix_nodes {
                src.node_prefix.trim()
            } else {
                ""
            };
            let mut out = Vec::new();
            for (idx, raw) in src.masque_configs.iter().enumerate() {
                let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(raw.trim()) else {
                    continue;
                };
                let fallback = if idx == 0 {
                    format!("masque-{}", src.id)
                } else {
                    format!("masque-{}-{idx}", src.id)
                };
                let raw_name = obj
                    .get("tag")
                    .or_else(|| obj.get("name"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&fallback)
                    .to_string();
                let eff_tag = if !pfx.is_empty() && !raw_name.starts_with(pfx) {
                    format!("{pfx} {raw_name}")
                } else {
                    raw_name.clone()
                };
                let ep = obj
                    .get("server")
                    .or_else(|| obj.get("endpoint_v4"))
                    .or_else(|| obj.get("endpoint_v6"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                let port = obj
                    .get("server_port")
                    .or_else(|| obj.get("port"))
                    .or_else(|| obj.get("endpoint_port"))
                    .and_then(|v| {
                        v.as_u64()
                            .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
                    })
                    .unwrap_or(443);
                let priv_k = obj
                    .get("private_key")
                    .and_then(Value::as_str)
                    .map(norm_key_b64)
                    .unwrap_or_default();
                let pub_k = obj
                    .get("public_key")
                    .or_else(|| obj.get("endpoint_pub_key"))
                    .and_then(Value::as_str)
                    .map(norm_key_b64)
                    .unwrap_or_default();
                let ip4 = obj
                    .get("ip")
                    .or_else(|| obj.get("ipv4"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let ip6 = obj
                    .get("ipv6")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let identity_key = format!("{ep}|{port}|{priv_k}|{pub_k}|{ip4}|{ip6}");
                out.push(MasqueSnapshotEntry {
                    raw_name,
                    eff_tag,
                    identity_key,
                });
            }
            out
        }

        let mut renames: HashMap<String, String> = HashMap::new();
        for new_src in &self.outbound_sources {
            if new_src.source_type != "masque" || new_src.masque_configs.is_empty() {
                continue;
            }
            let Some(prev_src) = prev_sources.get(&new_src.id) else {
                continue;
            };
            if prev_src.source_type != "masque" || prev_src.masque_configs.is_empty() {
                continue;
            }
            let old_entries = extract_snapshot(prev_src);
            let new_entries = extract_snapshot(new_src);
            if old_entries.is_empty() || new_entries.is_empty() {
                continue;
            }

            let old_eff_set: std::collections::HashSet<&str> =
                old_entries.iter().map(|e| e.eff_tag.as_str()).collect();
            let new_raw_set: std::collections::HashSet<&str> =
                new_entries.iter().map(|e| e.raw_name.as_str()).collect();
            let new_eff_set: std::collections::HashSet<&str> =
                new_entries.iter().map(|e| e.eff_tag.as_str()).collect();

            let mut old_by_id: HashMap<&str, Vec<&MasqueSnapshotEntry>> = HashMap::new();
            for e in &old_entries {
                old_by_id
                    .entry(e.identity_key.as_str())
                    .or_default()
                    .push(e);
            }
            let mut new_by_id: HashMap<&str, Vec<&MasqueSnapshotEntry>> = HashMap::new();
            for e in &new_entries {
                new_by_id
                    .entry(e.identity_key.as_str())
                    .or_default()
                    .push(e);
            }

            let mut record_pair = |o: &MasqueSnapshotEntry, n: &MasqueSnapshotEntry| {
                if o.eff_tag != n.eff_tag
                    && !new_eff_set.contains(o.eff_tag.as_str())
                    && new_eff_set.contains(n.eff_tag.as_str())
                {
                    renames.insert(o.eff_tag.clone(), n.eff_tag.clone());
                }
                if o.raw_name != n.raw_name
                    && !new_raw_set.contains(o.raw_name.as_str())
                    && new_raw_set.contains(n.raw_name.as_str())
                {
                    renames.insert(o.raw_name.clone(), n.raw_name.clone());
                }
            };

            for (id_key, olds) in &old_by_id {
                if olds.len() == 1
                    && let Some(news) = new_by_id.get(id_key)
                    && news.len() == 1
                {
                    record_pair(olds[0], news[0]);
                }
            }

            // Positional fallback when a single entry changed both name and endpoint/key simultaneously.
            if old_entries.len() == new_entries.len() {
                let changed_indices: Vec<usize> = old_entries
                    .iter()
                    .zip(new_entries.iter())
                    .enumerate()
                    .filter(|(_, (o, n))| {
                        o.eff_tag != n.eff_tag
                            && !new_eff_set.contains(o.eff_tag.as_str())
                            && !old_eff_set.contains(n.eff_tag.as_str())
                            && !new_by_id.contains_key(o.identity_key.as_str())
                            && !old_by_id.contains_key(n.identity_key.as_str())
                    })
                    .map(|(i, _)| i)
                    .collect();
                if changed_indices.len() == 1 {
                    let idx = changed_indices[0];
                    record_pair(&old_entries[idx], &new_entries[idx]);
                }
            }
        }

        if renames.is_empty() {
            return;
        }

        let rewrite_ref = |raw: &str| -> Option<String> {
            let trimmed = raw.trim();
            if let Some(inner) = trimmed.strip_prefix("srv:") {
                renames
                    .get(inner.trim())
                    .map(|mapped| format!("srv:{mapped}"))
            } else {
                renames.get(trimmed).cloned()
            }
        };
        let rewrite_vec = |list: &mut Vec<String>| -> bool {
            let mut changed = false;
            for item in list.iter_mut() {
                if let Some(next) = rewrite_ref(item) {
                    *item = next;
                    changed = true;
                }
            }
            changed
        };
        let rewrite_val_list = |val: &mut Value| -> bool {
            match val {
                Value::Array(arr) => {
                    let mut changed = false;
                    for item in arr.iter_mut() {
                        if let Some(s) = item.as_str()
                            && let Some(next) = rewrite_ref(s)
                        {
                            *item = Value::String(next);
                            changed = true;
                        }
                    }
                    changed
                }
                Value::String(s) => {
                    if let Some(next) = rewrite_ref(s) {
                        *s = next;
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            }
        };

        for sec in &mut self.sections {
            if !sec.active_selected_tag.trim().is_empty()
                && let Some(next) = rewrite_ref(&sec.active_selected_tag)
            {
                sec.active_selected_tag = next;
            }
            rewrite_vec(&mut sec.outbound_group_levels);
            rewrite_vec(&mut sec.dashboard_include_outbounds);
            rewrite_vec(&mut sec.dashboard_exclude_outbounds);
            for rule in &mut sec.server_domain_rules {
                if let Some((lhs, rhs)) = rule.split_once('=')
                    && let Some(mapped) = renames.get(lhs.trim())
                {
                    *rule = format!("{mapped}={rhs}");
                }
            }
            if !sec.balancer_settings.trim().is_empty()
                && let Ok(Value::Object(mut root)) =
                    serde_json::from_str::<Value>(sec.balancer_settings.trim())
            {
                let mut changed = false;
                for cfg in root.values_mut() {
                    if let Some(cfg_map) = cfg.as_object_mut() {
                        for key in [
                            "outbound_group_levels",
                            "include_outbounds",
                            "exclude_outbounds",
                            "include_servers",
                            "exclude_servers",
                        ] {
                            if let Some(v) = cfg_map.get_mut(key)
                                && rewrite_val_list(v)
                            {
                                changed = true;
                            }
                        }
                    }
                }
                if changed && let Ok(serialized) = serde_json::to_string(&Value::Object(root)) {
                    sec.balancer_settings = serialized;
                }
            }
        }

        for bal in &mut self.balancers {
            rewrite_vec(&mut bal.outbound_group_levels);
            rewrite_vec(&mut bal.include_servers);
            rewrite_vec(&mut bal.exclude_servers);
            rewrite_vec(&mut bal.balancer_pool);
            for lvl in &mut bal.priority_levels {
                rewrite_vec(&mut lvl.include_servers);
                rewrite_vec(&mut lvl.exclude_servers);
            }
        }

        for grp in &mut self.outbound_groups {
            rewrite_vec(&mut grp.include_servers);
            rewrite_vec(&mut grp.exclude_servers);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn struct_to_json_section<T: Serialize>(
    kind: &str,
    name: &str,
    idx: usize,
    item: &T,
    rename_keys: &[(&str, &str)],
    skip_keys: &[&str],
    extra_omit_existing: &[&str],
    existing_obj: Option<&serde_json::Map<String, Value>>,
    extra_fields: &[(&str, Value)],
) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert(".anonymous".to_string(), json!(false));
    obj.insert(".type".to_string(), json!(kind));
    obj.insert(".name".to_string(), json!(name));
    obj.insert(".index".to_string(), json!(idx));

    let mut owned_keys: std::collections::HashSet<String> = std::collections::HashSet::new();
    owned_keys.insert("id".to_string());
    for &k in skip_keys {
        owned_keys.insert(k.to_string());
    }
    for &k in extra_omit_existing {
        owned_keys.insert(k.to_string());
    }

    if let Ok(Value::Object(raw_map)) = crate::store::to_json_value_via_compact(item) {
        for (k, v) in raw_map {
            owned_keys.insert(k.clone());
            if k == "id" || skip_keys.contains(&k.as_str()) {
                continue;
            }
            let out_key = rename_keys
                .iter()
                .find(|(from, _)| *from == k.as_str())
                .map(|(_, to)| *to)
                .unwrap_or(k.as_str());
            owned_keys.insert(out_key.to_string());

            match v {
                Value::Bool(b) => {
                    obj.insert(
                        out_key.to_string(),
                        Value::String(if b { "1" } else { "0" }.to_string()),
                    );
                }
                Value::Number(n) => {
                    let omit_zero = n.as_u64() == Some(0)
                        && matches!(
                            out_key,
                            "desync_repeats"
                                | "desync_ttl"
                                | "desync_fake_ttl"
                                | "desync_split_delay_ms"
                                | "desync_seqovl"
                                | "desync_wsize"
                                | "desync_udplen"
                                | "desync_udp_repeats"
                                | "desync_udp_fake_ttl"
                                | "server_port"
                                | "quota_mib"
                                | "daily_quota_minutes"
                                | "daily_time_limit"
                                | "daily_traffic_limit"
                                | "bandwidth_limit_mbps"
                                | "wg_mtu"
                                | "warp_mtu"
                                | "awg_itime"
                                | "early_abort_threshold"
                        );
                    if !omit_zero {
                        obj.insert(out_key.to_string(), Value::String(n.to_string()));
                    }
                }
                Value::String(s) => {
                    if !s.is_empty() {
                        obj.insert(out_key.to_string(), Value::String(s));
                    }
                }
                Value::Array(arr) => {
                    if !arr.is_empty() {
                        let all_scalar = arr.iter().all(|el| {
                            matches!(el, Value::String(_) | Value::Bool(_) | Value::Number(_))
                        });
                        if all_scalar {
                            let converted: Vec<Value> = arr
                                .into_iter()
                                .filter_map(|el| match el {
                                    Value::String(s) => Some(Value::String(s)),
                                    Value::Number(n) => Some(Value::String(n.to_string())),
                                    Value::Bool(b) => {
                                        Some(Value::String(if b { "1" } else { "0" }.to_string()))
                                    }
                                    _ => None,
                                })
                                .collect();
                            if !converted.is_empty() {
                                obj.insert(out_key.to_string(), Value::Array(converted));
                            }
                        } else {
                            obj.insert(out_key.to_string(), Value::Array(arr));
                        }
                    }
                }
                Value::Object(m) => {
                    if !m.is_empty() {
                        obj.insert(out_key.to_string(), Value::Object(m));
                    }
                }
                Value::Null => {}
            }
        }
    }

    for (ek, ev) in extra_fields {
        owned_keys.insert((*ek).to_string());
        if !matches!(ev, Value::Null) {
            obj.insert((*ek).to_string(), ev.clone());
        }
    }

    // Preserve frontend-only keys (e.g. `ui_prefs_json`) present in `existing_obj`.
    if let Some(ex) = existing_obj {
        for (ek, ev) in ex {
            if ek.starts_with('.') || owned_keys.contains(ek) {
                continue;
            }
            obj.insert(ek.clone(), ev.clone());
        }
    }

    Value::Object(obj)
}

/// Reverse-converts `RouterStoreData` (`tachyon.json`) back into a UCI-compatible
/// `config_sections.json` map (`Value::Object`), preserving frontend-only fields
/// (such as `ui_prefs_json`) and non-managed custom section types from `existing`.
#[cfg(any(
    not(feature = "server-inbounds"),
    not(feature = "parental"),
    not(feature = "tg-bot")
))]
pub(super) fn json_passthrough_section(
    stype: &str,
    name: &str,
    idx: usize,
    raw: &Value,
    existing: Option<&serde_json::Map<String, Value>>,
) -> Value {
    let mut map = serde_json::Map::new();
    if let Some(ex) = existing {
        for (k, v) in ex {
            map.insert(k.clone(), v.clone());
        }
    }
    if let Some(obj) = raw.as_object() {
        for (k, v) in obj {
            map.insert(k.clone(), v.clone());
        }
    }
    map.insert(".type".to_string(), json!(stype));
    map.insert(".name".to_string(), json!(name));
    map.insert(".index".to_string(), json!(idx));
    map.insert(".anonymous".to_string(), json!(false));
    Value::Object(map)
}

pub fn sync_store_to_json_sections(store: &RouterStoreData, existing: Option<&Value>) -> Value {
    let existing_map = existing.and_then(Value::as_object);
    let mut out = serde_json::Map::new();
    let mut idx = 0usize;

    let existing_obj = |key: &str| -> Option<&serde_json::Map<String, Value>> {
        existing_map
            .and_then(|m| m.get(key))
            .and_then(Value::as_object)
    };

    let has_main_sec = store.sections.iter().any(|s| s.id == "Main");
    let mut settings_extra: Vec<(&str, Value)> = Vec::new();
    if !store.applied_migrations.is_empty() {
        settings_extra.push(("applied_migrations", json!(store.applied_migrations)));
    }
    let quic_mode = store.settings.disable_quic_mode.trim().to_ascii_lowercase();
    let eff_disable_quic = match quic_mode.as_str() {
        "tunneled" | "proxied" => "tunneled",
        "all" => "all",
        _ if store.settings.disable_quic => "all",
        _ => "off",
    };
    settings_extra.push(("disable_quic", json!(eff_disable_quic)));
    let eff_mode = |mode: &str, flag: bool| -> &'static str {
        match mode.trim().to_ascii_lowercase().as_str() {
            "0" | "false" | "no" | "off" => "0",
            "1" | "true" | "yes" | "on" => "1",
            _ if flag => "1",
            _ => "auto",
        }
    };
    settings_extra.push((
        "dns_intercept_all",
        json!(eff_mode(
            &store.settings.dns_intercept_all_mode,
            store.settings.dns_intercept_all,
        )),
    ));
    settings_extra.push((
        "webrtc_leak_protect",
        json!(eff_mode(
            &store.settings.webrtc_leak_protect_mode,
            store.settings.webrtc_leak_protect,
        )),
    ));
    let mut settings_skip: Vec<&str> = vec![
        "admin_pass_hash",
        "admin_pass_salt",
        "session_secret",
        "panel_auth_enabled",
        "panel_auth_mode",
        "dns_intercept_all_mode",
        "webrtc_leak_protect_mode",
        "disable_quic",
        "disable_quic_mode",
        "routing_profiles",
        "webrtc_stun_exceptions",
    ];
    if !store.settings.routing_profiles.is_empty()
        && let Ok(serialized) = serde_json::to_string(&store.settings.routing_profiles)
    {
        settings_extra.push(("routing_profiles_json", Value::String(serialized)));
    } else {
        settings_extra.push(("routing_profiles_json", Value::Null));
    }
    if !store.settings.webrtc_stun_exceptions.is_empty()
        && let Ok(serialized) = serde_json::to_string(&store.settings.webrtc_stun_exceptions)
    {
        settings_extra.push(("webrtc_stun_exceptions_json", Value::String(serialized)));
    } else {
        settings_extra.push(("webrtc_stun_exceptions_json", Value::Null));
    }
    if !has_main_sec {
        if store.settings.download_lists_via_proxy_section == "Main" {
            settings_skip.push("download_lists_via_proxy_section");
        }
        if store.settings.download_components_via_proxy_section == "Main" {
            settings_skip.push("download_components_via_proxy_section");
        }
        if store.settings.default_tunnel_section == "Main" {
            settings_skip.push("default_tunnel_section");
        }
    }
    out.insert(
        "settings".to_string(),
        struct_to_json_section(
            "settings",
            "settings",
            idx,
            &store.settings,
            &[
                ("dns_servers", "dns_server"),
                ("bootstrap_dns_servers", "bootstrap_dns_server"),
                ("dns_fallback_servers", "dns_fallback_server"),
                ("show_tab_server", "show_tab_servers"),
                ("show_tab_profile", "show_tab_profiles"),
                ("show_tab_schedule", "show_tab_parental"),
            ],
            &settings_skip,
            &[],
            existing_obj("settings"),
            &settings_extra,
        ),
    );
    idx += 1;

    #[cfg(feature = "tg-bot")]
    out.insert(
        "telegram".to_string(),
        struct_to_json_section(
            "telegram",
            "telegram",
            idx,
            &store.telegram,
            &[],
            &["managed_routers"],
            &[],
            existing_obj("telegram"),
            &[],
        ),
    );
    #[cfg(not(feature = "tg-bot"))]
    out.insert(
        "telegram".to_string(),
        json_passthrough_section(
            "telegram",
            "telegram",
            idx,
            &store.telegram,
            existing_obj("telegram"),
        ),
    );
    idx += 1;

    #[cfg(feature = "parental")]
    out.insert(
        "guest_mode".to_string(),
        struct_to_json_section(
            "guest_mode",
            "guest_mode",
            idx,
            &store.guest_mode,
            &[],
            &[],
            &[],
            existing_obj("guest_mode"),
            &[],
        ),
    );
    #[cfg(not(feature = "parental"))]
    out.insert(
        "guest_mode".to_string(),
        json_passthrough_section(
            "guest_mode",
            "guest_mode",
            idx,
            &store.guest_mode,
            existing_obj("guest_mode"),
        ),
    );
    idx += 1;

    for sec in &store.sections {
        if sec.id.trim().is_empty() {
            continue;
        }
        let ex_obj = existing_obj(&sec.id);
        let mut domain_extra =
            resolve_json_domain_field(ex_obj, sec.domains_raw.as_deref(), &sec.domains)
                .into_iter()
                .map(|val| ("domain", val))
                .collect::<Vec<_>>();
        if let Some(ip_val) =
            resolve_json_subnet_field(ex_obj, sec.user_subnets_raw.as_deref(), &sec.user_subnets)
        {
            domain_extra.push(("ip_cidr", ip_val));
        }
        if !sec.mode_overrides.is_empty()
            && let Ok(serialized) = serde_json::to_string(&sec.mode_overrides)
        {
            domain_extra.push(("mode_overrides_json", Value::String(serialized)));
        } else {
            domain_extra.push(("mode_overrides_json", Value::Null));
        }
        let is_desync_sec = matches!(
            sec.connection_type.as_str(),
            "desync" | "zapret" | "zapret2"
        ) || matches!(sec.action.as_str(), "desync" | "zapret" | "zapret2");
        let sec_skip: &[&str] = if is_desync_sec {
            &[
                "domains",
                "domains_raw",
                "user_subnets",
                "user_subnets_raw",
                "mode_overrides",
            ]
        } else {
            &[
                "domains",
                "domains_raw",
                "user_subnets",
                "user_subnets_raw",
                "mode_overrides",
                "nfqws2_opt",
                "nfqws_opt",
                "byedpi_cmd_opts",
            ]
        };
        let sec_omit: &[&str] = if is_desync_sec {
            &[
                "domain",
                "domains",
                "domains_raw",
                "user_subnets",
                "user_subnets_raw",
                "ip_cidr",
                "ip_cidr_text",
                "ip_cidrs",
                "subnets",
                "domain_suffix",
                "domain_suffix_text",
                "domain_text",
                "domain_keyword",
                "domain_regex",
                "user_domains_text",
            ]
        } else {
            &[
                "domain",
                "domains",
                "domains_raw",
                "user_subnets",
                "user_subnets_raw",
                "ip_cidr",
                "ip_cidr_text",
                "ip_cidrs",
                "subnets",
                "domain_suffix",
                "domain_suffix_text",
                "domain_text",
                "domain_keyword",
                "domain_regex",
                "user_domains_text",
                "nfqws2_opt",
                "nfqws_opt",
                "byedpi_cmd_opts",
            ]
        };
        out.insert(
            sec.id.clone(),
            struct_to_json_section(
                "section",
                &sec.id,
                idx,
                sec,
                &[
                    ("rule_set_urls", "rule_set"),
                    ("geoip_codes", "geoip_country"),
                    ("routed_dns_servers", "routed_dns_server"),
                    ("dns_servers", "dns_server"),
                    ("exclude_domains", "excluded_domains"),
                    ("fptn_access_token", "access_token"),
                    ("fptn_sni", "sni"),
                    ("fptn_bypass_method", "bypass_method"),
                    ("fptn_preferred_server", "preferred_server"),
                ],
                sec_skip,
                sec_omit,
                ex_obj,
                &domain_extra,
            ),
        );
        idx += 1;
    }

    for cond in &store.conditions {
        if cond.id.trim().is_empty() {
            continue;
        }
        let ex_obj = existing_obj(&cond.id);
        let mut cond_extra =
            resolve_json_domain_field(ex_obj, cond.domains_raw.as_deref(), &cond.domains)
                .into_iter()
                .map(|val| ("domain", val))
                .collect::<Vec<_>>();
        if let Some(ip_val) =
            resolve_json_subnet_field(ex_obj, cond.user_subnets_raw.as_deref(), &cond.user_subnets)
        {
            cond_extra.push(("ip_cidr", ip_val));
        }
        let ctype_lc = cond.condition_type.trim().to_ascii_lowercase();
        let composite_op = match ctype_lc.as_str() {
            "all" | "and" => Some("and"),
            "any" | "or" => Some("or"),
            "not" => Some("not"),
            "composite" => Some(
                ex_obj
                    .and_then(|o| o.get("operator"))
                    .and_then(Value::as_str)
                    .unwrap_or("and"),
            ),
            _ => None,
        };
        if let Some(op) = composite_op {
            cond_extra.push(("condition_type", json!("composite")));
            cond_extra.push(("operator", json!(op)));
        }
        if !cond.children.is_empty() {
            cond_extra.push(("members", json!(cond.children)));
        }
        out.insert(
            cond.id.clone(),
            struct_to_json_section(
                "condition",
                &cond.id,
                idx,
                cond,
                &[
                    ("remote_domain_lists", "rule_set"),
                    ("remote_subnet_lists", "domain_ip_lists"),
                    ("geoip_codes", "geoip_country"),
                    ("client_ips", "source_ip_cidr"),
                    ("exclude_client_ips", "excluded_ips"),
                    ("exclude_domains", "excluded_domains"),
                ],
                &["domains", "domains_raw", "user_subnets", "user_subnets_raw"],
                &[
                    "domain",
                    "domains",
                    "domains_raw",
                    "user_subnets",
                    "user_subnets_raw",
                    "ip_cidr",
                    "ip_cidr_text",
                    "ip_cidrs",
                    "subnets",
                    "domain_suffix",
                    "domain_suffix_text",
                    "domain_text",
                    "domain_keyword",
                    "domain_regex",
                    "user_domains_text",
                    "members",
                    "operator",
                ],
                ex_obj,
                &cond_extra,
            ),
        );
        idx += 1;
    }

    for src in &store.outbound_sources {
        if src.id.trim().is_empty() {
            continue;
        }
        let mut src_extra: Vec<(&str, Value)> = Vec::new();
        if src.source_type == "fptn" && src.sni.trim().is_empty() && !src.fptn_sni.trim().is_empty()
        {
            src_extra.push(("sni", json!(src.fptn_sni.trim())));
        }
        if !src.sni.trim().is_empty() {
            src_extra.push(("sni", json!(src.sni.trim())));
            src_extra.push(("tls_sni", json!(src.sni.trim())));
        } else if !src.tls_sni.trim().is_empty() {
            src_extra.push(("sni", json!(src.tls_sni.trim())));
            src_extra.push(("tls_sni", json!(src.tls_sni.trim())));
        }
        if matches!(
            src.source_type.trim().to_ascii_lowercase().as_str(),
            "custom_json" | "json"
        ) {
            src_extra.push(("source_type", json!("outbound_json")));
            if src.outbound_jsons.is_empty() && !src.custom_json.trim().is_empty() {
                src_extra.push(("outbound_jsons", json!([src.custom_json.trim()])));
            }
        }
        let is_awg_src = src.source_type.eq_ignore_ascii_case("awg")
            || src.source_type.eq_ignore_ascii_case("wireguard");
        let is_warp_src = src.source_type.eq_ignore_ascii_case("warp");
        if is_awg_src {
            let normalized = crate::config_gen::normalize_wg_local_addresses(
                std::slice::from_ref(&src.wg_local_address),
                "",
            );
            let addrs: Vec<Value> = normalized.into_iter().map(|s| json!(s)).collect();
            if !addrs.is_empty() {
                src_extra.push(("awg_local_address", Value::Array(addrs)));
            }
            if !src.wg_reserved.trim().is_empty() {
                src_extra.push(("awg_reserved", json!(src.wg_reserved.trim())));
            }
            if !src.wg_private_key.trim().is_empty() {
                src_extra.push(("awg_private_key", json!(src.wg_private_key.trim())));
            }
            if !src.wg_peer_public_key.trim().is_empty() {
                src_extra.push(("awg_peer_public_key", json!(src.wg_peer_public_key.trim())));
            }
            if !src.wg_preshared_key.trim().is_empty() {
                src_extra.push(("awg_preshared_key", json!(src.wg_preshared_key.trim())));
            }
            let (ep_host, ep_port) = split_wg_endpoint_host_port(&src.wg_endpoint);
            if !ep_host.is_empty() {
                src_extra.push(("awg_server_address", json!(ep_host)));
            }
            if let Some(port) = ep_port {
                src_extra.push(("awg_server_port", json!(port)));
            }
            if src.wg_mtu > 0 {
                src_extra.push(("awg_mtu", json!(src.wg_mtu.to_string())));
            }
        }
        if is_warp_src {
            let normalized = if !src.warp_local_address.trim().is_empty() {
                let mut cand = vec![src.warp_local_address.clone()];
                if !src.warp_local_address.contains(':') && !src.warp_ipv6.trim().is_empty() {
                    cand.push(src.warp_ipv6.clone());
                }
                crate::config_gen::normalize_wg_local_addresses(&cand, "")
            } else if !src.warp_ipv4.trim().is_empty() || !src.warp_ipv6.trim().is_empty() {
                crate::config_gen::normalize_wg_local_addresses(
                    &[src.warp_ipv4.clone(), src.warp_ipv6.clone()],
                    "",
                )
            } else {
                crate::config_gen::normalize_wg_local_addresses(
                    std::slice::from_ref(&src.wg_local_address),
                    "",
                )
            };
            if !normalized.is_empty() {
                src_extra.push((
                    "warp_local_address",
                    Value::Array(normalized.into_iter().map(|s| json!(s)).collect()),
                ));
            }
        }
        let is_desync_src = matches!(
            src.source_type.trim().to_ascii_lowercase().as_str(),
            "desync" | "zapret" | "zapret2"
        );
        let src_skip: &[&str] = if is_desync_src {
            &["cached_nodes", "warp_local_address"]
        } else {
            &[
                "cached_nodes",
                "warp_local_address",
                "nfqws2_opt",
                "nfqws_opt",
                "byedpi_cmd_opts",
            ]
        };
        let src_omit: &[&str] = if is_desync_src {
            &["url", "awg_local_address", "warp_local_address"]
        } else if is_awg_src {
            &[
                "url",
                "nfqws2_opt",
                "nfqws_opt",
                "byedpi_cmd_opts",
                "awg_local_address",
                "awg_reserved",
                "awg_private_key",
                "awg_peer_public_key",
                "awg_preshared_key",
                "awg_server_address",
                "awg_server_port",
                "awg_mtu",
                "warp_local_address",
            ]
        } else if is_warp_src {
            &[
                "url",
                "nfqws2_opt",
                "nfqws_opt",
                "byedpi_cmd_opts",
                "warp_local_address",
                "awg_local_address",
            ]
        } else {
            &[
                "url",
                "nfqws2_opt",
                "nfqws_opt",
                "byedpi_cmd_opts",
                "warp_auto_protocol",
                "warp_auto_count",
                "warp_auto_interval_mins",
                "warp_auto_replace_degraded",
                "warp_auto_scanner",
                "warp_auto_sni",
                "warp_auto_awg_jc",
                "warp_auto_awg_jmin",
                "warp_auto_awg_jmax",
                "warp_auto_awg_s1",
                "warp_auto_awg_s2",
                "warp_auto_awg_s3",
                "warp_auto_awg_s4",
                "warp_auto_awg_h1",
                "warp_auto_awg_h2",
                "warp_auto_awg_h3",
                "warp_auto_awg_h4",
                "warp_auto_awg_mtu",
                "warp_auto_awg_j1",
                "warp_auto_awg_j2",
                "warp_auto_awg_j3",
                "warp_auto_awg_i1",
                "warp_auto_awg_i2",
                "warp_auto_awg_i3",
                "warp_auto_awg_i4",
                "warp_auto_awg_i5",
                "warp_auto_custom_targets",
                "warp_auto_conservative",
                "warp_auto_pinned_slots",
                "warp_auto_include_colos",
                "warp_auto_exclude_colos",
                "warp_auto_include_colo_countries",
                "warp_auto_exclude_colo_countries",
                "warp_auto_include_exit_countries",
                "warp_auto_exclude_exit_countries",
                "warp_auto_min_data_kb",
                "warp_auto_check_youtube",
                "warp_auto_check_discord",
                "warp_auto_check_telegram",
                "warp_auto_check_custom_url",
                "warp_auto_services",
                "warp_auto_match_mode",
                "warp_auto_resource_tier",
                "awg_local_address",
                "warp_local_address",
            ]
        };
        out.insert(
            src.id.clone(),
            struct_to_json_section(
                "outbound_source",
                &src.id,
                idx,
                src,
                &[
                    ("fptn_access_token", "access_token"),
                    ("fptn_bypass_method", "bypass_method"),
                    ("fptn_preferred_server", "preferred_server"),
                    ("desync_ttl", "desync_fake_ttl"),
                    ("desync_quic_fake", "desync_udp_fake"),
                ],
                src_skip,
                src_omit,
                existing_obj(&src.id),
                &src_extra,
            ),
        );
        idx += 1;
    }

    let filter_rename_keys = [
        ("include_country_flags", "include_countries"),
        ("exclude_country_flags", "exclude_countries"),
        ("include_servers", "include_outbounds"),
        ("exclude_servers", "exclude_outbounds"),
        ("include_security_types", "include_securities"),
        ("exclude_security_types", "exclude_securities"),
    ];

    for bal in &store.balancers {
        if bal.id.trim().is_empty() {
            continue;
        }
        let mut bal_extra: Vec<(&str, Value)> = Vec::new();
        if bal.check_interval > 0 {
            let formatted = if bal.check_interval.is_multiple_of(60) {
                format!("{}m", bal.check_interval / 60)
            } else {
                format!("{}s", bal.check_interval)
            };
            bal_extra.push(("check_interval", json!(formatted)));
        }
        if bal.check_interval_jitter > 0 {
            bal_extra.push((
                "check_interval_jitter",
                json!(format!("{}%", bal.check_interval_jitter)),
            ));
        }
        let expected_status_uci = format_expected_status_by_url_uci(&bal.expected_status_by_url);
        if !expected_status_uci.is_empty() {
            bal_extra.push(("expected_status_by_url", json!(expected_status_uci)));
        }
        bal_extra.push((
            "detect_server_country",
            json!(format_detect_server_country_uci(
                bal.detect_server_country,
                &bal.detect_server_country_mode
            )),
        ));
        let is_priority_bal = bal.balancer_type.eq_ignore_ascii_case("priority");
        let bal_skip: &[&str] = if is_priority_bal {
            &[
                "check_interval",
                "check_interval_jitter",
                "detect_server_country",
                "detect_server_country_mode",
                "expected_status_by_url",
            ]
        } else {
            &[
                "check_interval",
                "check_interval_jitter",
                "detect_server_country",
                "detect_server_country_mode",
                "expected_status_by_url",
                "active_check_interval",
            ]
        };
        let bal_omit: &[&str] = if is_priority_bal {
            &["section"]
        } else {
            &["section", "active_check_interval"]
        };
        out.insert(
            bal.id.clone(),
            struct_to_json_section(
                "balancer",
                &bal.id,
                idx,
                bal,
                &filter_rename_keys,
                bal_skip,
                bal_omit,
                existing_obj(&bal.id),
                &bal_extra,
            ),
        );
        idx += 1;
    }

    for grp in &store.outbound_groups {
        if grp.id.trim().is_empty() {
            continue;
        }
        let grp_extra = [(
            "detect_server_country",
            json!(format_detect_server_country_uci(
                grp.detect_server_country,
                &grp.detect_server_country_mode
            )),
        )];
        out.insert(
            grp.id.clone(),
            struct_to_json_section(
                "outbound_group",
                &grp.id,
                idx,
                grp,
                &filter_rename_keys,
                &["detect_server_country", "detect_server_country_mode"],
                &[],
                existing_obj(&grp.id),
                &grp_extra,
            ),
        );
        idx += 1;
    }

    #[cfg(feature = "server-inbounds")]
    for srv in &store.servers {
        if srv.id.trim().is_empty() {
            continue;
        }
        let srv_skip: &[&str] = if srv.public_port == 0 {
            &["public_port", "clients"]
        } else {
            &["clients"]
        };
        let clients_json = serde_json::to_string(&srv.clients).unwrap_or_else(|_| "[]".to_string());
        let srv_extra: Vec<(&str, Value)> = if srv.clients_managed || !srv.clients.is_empty() {
            vec![
                ("clients_json", Value::String(clients_json)),
                (
                    "clients_managed",
                    Value::String(if srv.clients_managed { "1" } else { "0" }.to_string()),
                ),
            ]
        } else {
            Vec::new()
        };
        let srv_rename_keys: &[(&str, &str)] = &[
            ("password", "server_password"),
            ("method", "shadowsocks_method"),
            ("country", "server_country"),
            ("tailscale_use_exit_node", "tailscale_exit_node"),
        ];
        out.insert(
            srv.id.clone(),
            struct_to_json_section(
                "server",
                &srv.id,
                idx,
                srv,
                srv_rename_keys,
                srv_skip,
                &[],
                existing_obj(&srv.id),
                &srv_extra,
            ),
        );
        idx += 1;
    }
    #[cfg(not(feature = "server-inbounds"))]
    for srv in &store.servers {
        let id = srv.get("id").and_then(Value::as_str).unwrap_or("").trim();
        if id.is_empty() {
            continue;
        }
        out.insert(
            id.to_string(),
            json_passthrough_section("server", id, idx, srv, existing_obj(id)),
        );
        idx += 1;
    }

    #[cfg(feature = "parental")]
    for prof in &store.profiles {
        if prof.id.trim().is_empty() {
            continue;
        }
        out.insert(
            prof.id.clone(),
            struct_to_json_section(
                "profile",
                &prof.id,
                idx,
                prof,
                &[],
                &[],
                &[],
                existing_obj(&prof.id),
                &[],
            ),
        );
        idx += 1;
    }
    #[cfg(not(feature = "parental"))]
    for prof in &store.profiles {
        let id = prof.get("id").and_then(Value::as_str).unwrap_or("").trim();
        if id.is_empty() {
            continue;
        }
        out.insert(
            id.to_string(),
            json_passthrough_section("profile", id, idx, prof, existing_obj(id)),
        );
        idx += 1;
    }

    #[cfg(feature = "parental")]
    for sched in &store.schedules {
        if sched.id.trim().is_empty() {
            continue;
        }
        out.insert(
            sched.id.clone(),
            struct_to_json_section(
                "schedule",
                &sched.id,
                idx,
                sched,
                &[],
                &[],
                &[],
                existing_obj(&sched.id),
                &[],
            ),
        );
        idx += 1;
    }
    #[cfg(not(feature = "parental"))]
    for sched in &store.schedules {
        let id = sched.get("id").and_then(Value::as_str).unwrap_or("").trim();
        if id.is_empty() {
            continue;
        }
        out.insert(
            id.to_string(),
            json_passthrough_section("schedule", id, idx, sched, existing_obj(id)),
        );
        idx += 1;
    }

    if let Some(ex_map) = existing_map {
        for (k, v) in ex_map {
            if out.contains_key(k) {
                continue;
            }
            let Some(obj) = v.as_object() else {
                continue;
            };
            let stype = obj.get(".type").and_then(Value::as_str).unwrap_or("");
            let is_managed = matches!(
                stype,
                "settings"
                    | "telegram"
                    | "guest_mode"
                    | "section"
                    | "condition"
                    | "outbound_source"
                    | "balancer"
                    | "urltest"
                    | "priority_group"
                    | "priority_level"
                    | "outbound_group"
                    | "server"
                    | "profile"
                    | "schedule"
                    | "parental_schedule"
            );
            if !is_managed && !stype.is_empty() {
                let mut cloned = obj.clone();
                cloned.insert(".index".to_string(), json!(idx));
                out.insert(k.clone(), Value::Object(cloned));
                idx += 1;
            }
        }
    }

    Value::Object(out)
}
