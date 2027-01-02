use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlobalSettings {
    pub config_version: String,
    pub listen_addr: String,
    pub listen_port: u16,
    pub web_base_path: String,
    #[serde(default)]
    pub luci_launcher_url: String,
    #[serde(default)]
    pub luci_launcher_auto_open: bool,
    pub admin_user: String,
    #[serde(default)]
    pub admin_pass_hash: String,
    #[serde(default)]
    pub admin_pass_salt: String,
    #[serde(default)]
    pub session_secret: String,
    #[serde(default = "default_true")]
    pub panel_auth_enabled: bool,
    #[serde(default = "default_panel_auth_mode")]
    pub panel_auth_mode: String,
    #[serde(default = "default_ui_mode")]
    pub ui_mode: String,
    #[serde(default)]
    pub lite_mode: bool,
    #[serde(default = "default_sidebar_pos")]
    pub sidebar_pos: String,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default = "default_accent_theme", alias = "theme_accent")]
    pub accent_theme: String,
    #[serde(default = "default_lang")]
    pub lang: String,
    #[serde(default = "default_tab_name")]
    pub default_tab: String,
    #[serde(default = "default_dashboard_preset")]
    pub dashboard_preset: String,
    #[serde(default)]
    pub dashboard_widgets_json: String,
    #[serde(default)]
    pub studio_views_json: String,
    #[serde(default)]
    pub tab_order: Vec<String>,
    #[serde(default)]
    pub hidden_tabs: Vec<String>,
    #[serde(default = "default_true")]
    pub show_tab_dashboard: bool,
    #[serde(default = "default_true")]
    pub show_tab_section: bool,
    #[serde(default = "default_true")]
    pub show_tab_server: bool,
    #[serde(default = "default_true")]
    pub show_tab_profile: bool,
    #[serde(default = "default_true")]
    pub show_tab_schedule: bool,
    #[serde(default = "default_true")]
    pub show_tab_guest_mode: bool,
    #[serde(default = "default_true")]
    pub show_tab_local_devices: bool,
    #[serde(default = "default_true")]
    pub show_tab_monitoring: bool,
    #[serde(default = "default_true")]
    pub show_tab_diagnostic: bool,
    #[serde(default = "default_true")]
    pub show_tab_updates: bool,
    #[serde(default = "default_true")]
    pub show_tab_telegram: bool,
    #[serde(default = "default_true")]
    pub show_tab_outbounds: bool,
    #[serde(default = "default_true")]
    pub show_tab_conditions: bool,
    #[serde(default = "default_true")]
    pub show_tab_balancers: bool,
    #[serde(default = "default_true")]
    pub show_tab_settings_dns: bool,
    #[serde(default = "default_true")]
    pub show_tab_settings_network: bool,
    #[serde(default = "default_true")]
    pub show_tab_settings_services: bool,
    #[serde(default = "default_true")]
    pub show_tab_settings_advanced: bool,
    #[serde(default = "default_true")]
    pub show_tab_settings_ai: bool,
    #[serde(default = "default_true")]
    pub show_tab_settings_updates: bool,

    pub core_bin_path: String,
    pub core_config_path: String,
    pub cache_path: String,
    pub rulesets_dir: String,
    pub clash_api_addr: String,
    pub clash_api_secret: String,
    #[serde(default)]
    pub agent_api_token: String,

    #[serde(default = "default_routing_strategy")]
    pub routing_strategy: String,
    #[serde(default = "default_tunnel_section_name")]
    pub default_tunnel_section: String,
    #[serde(default = "default_proxy_mode")]
    pub proxy_mode: String,
    #[serde(default = "default_true")]
    pub selective_tproxy: bool,
    #[serde(default)]
    pub selective_full_intercept_clients: Vec<String>,
    #[serde(default)]
    pub ebpf_interfaces: Vec<String>,
    #[serde(default = "default_true")]
    pub ebpf_auto_fallback_tproxy: bool,
    #[serde(default = "default_true")]
    pub ebpf_stats_enabled: bool,
    #[serde(default)]
    pub ebpf_dscp_enabled: bool,
    #[serde(default)]
    pub ebpf_default_dscp: String,
    #[serde(default)]
    pub ebpf_dscp_rules: Vec<EbpfDscpRule>,
    #[serde(default = "default_tun_iface")]
    pub tun_interface: String,
    #[serde(default = "default_tun_stack")]
    pub tun_stack: String,
    #[serde(default = "default_true")]
    pub tun_auto_route: bool,
    #[serde(default = "default_tun_mtu")]
    pub tun_mtu: u16,
    #[serde(default = "default_tun_inet4")]
    pub tun_inet4: String,
    #[serde(default)]
    pub tun_inet6: String,
    #[serde(default)]
    pub tun_gso: bool,
    #[serde(default = "default_true")]
    pub tun_endpoint_independent_nat: bool,
    #[serde(default = "default_tun_udp_timeout")]
    pub tun_udp_timeout: String,
    #[serde(default = "default_true")]
    pub tun_kill_switch: bool,
    #[serde(default, alias = "sqm_enabled")]
    pub smart_queue: bool,
    #[serde(default)]
    pub sqm_download_kbps: u32,
    #[serde(default)]
    pub sqm_upload_kbps: u32,
    #[serde(default)]
    pub sqm_interface: String,
    #[serde(default)]
    pub qos_cake_diffserv: bool,
    #[serde(default)]
    pub qos_inbound_limit_kbps: u32,
    #[serde(default = "default_tcp_profile")]
    pub tcp_profile: String,
    #[serde(default = "default_true")]
    pub tcp_bbr: bool,
    #[serde(default = "default_true")]
    pub selector_auto_failover: bool,
    pub source_network_interfaces: Vec<String>,
    #[serde(default = "crate::keenetic_policy::default_mode")]
    pub keenetic_policy_mode: String,
    #[serde(default)]
    pub keenetic_policy_ids: Vec<String>,
    // Resolved only for the firewall compiler, never accepted from YAML or RPC.
    #[serde(skip)]
    pub(crate) keenetic_scope: Option<crate::keenetic_policy::Scope>,
    #[serde(default)]
    pub enable_output_network_interface: bool,
    #[serde(default)]
    pub excluded_ips: Vec<String>,
    #[serde(default)]
    pub output_network_interface: String,
    #[serde(default)]
    pub enable_badwan_interface_monitoring: bool,
    #[serde(default)]
    pub show_router_connections: bool,
    #[serde(default)]
    pub badwan_monitored_interfaces: Vec<String>,
    #[serde(default = "default_threshold_5")]
    pub badwan_reload_delay: u32,
    #[serde(default = "default_ipv6_mode")]
    pub ipv6_mode: String,
    #[serde(default = "default_true")]
    pub ipv6_leak_guard: bool,
    #[serde(default)]
    pub enable_ipv6: bool,
    #[serde(default = "default_true")]
    pub enable_yacd: bool,
    #[serde(default)]
    pub enable_yacd_wan_access: bool,
    #[serde(default)]
    pub yacd_secret_key: String,
    #[serde(default)]
    pub disable_quic: bool,
    #[serde(default = "default_off_str")]
    pub disable_quic_mode: String,
    #[serde(default)]
    pub block_doh: bool,
    #[serde(default)]
    pub dns_intercept_all: bool,
    #[serde(default = "default_auto_str")]
    pub dns_intercept_all_mode: String,
    #[serde(default)]
    pub webrtc_leak_protect: bool,
    #[serde(default = "default_auto_str")]
    pub webrtc_leak_protect_mode: String,
    #[serde(default)]
    pub webrtc_stun_exceptions: Vec<WebrtcStunException>,
    #[serde(default)]
    pub route_router_traffic: bool,
    #[serde(default)]
    pub route_router_traffic_section: String,
    #[serde(default)]
    pub wifi_calling_direct: bool,
    #[serde(default)]
    pub corporate_vpn_direct: bool,
    #[serde(default)]
    pub corporate_vpn_gateways: Vec<String>,
    #[serde(default, alias = "torrent_isolation")]
    pub isolate_p2p: bool,
    #[serde(default = "default_off_str")]
    pub bittorrent_policy: String,
    #[serde(default)]
    pub p2p_ports: String,
    #[serde(default)]
    pub direct_bypass_enabled: bool,
    #[serde(default)]
    pub direct_bypass_port: u16,
    #[serde(default, alias = "console_gaming_mode")]
    pub game_console_optimizer: bool,
    #[serde(default)]
    pub game_console_ips: Vec<String>,
    #[serde(default)]
    pub exclude_ntp: bool,
    #[serde(default)]
    pub dont_touch_dhcp: bool,
    #[serde(default, alias = "torrserver_direct")]
    pub torrserver_direct_enabled: bool,
    #[serde(default)]
    pub torrserver_ports: Vec<u16>,
    #[serde(default)]
    pub tailscale_enabled: bool,
    #[serde(default = "default_auto_str")]
    pub tailscale_web_access: String,

    #[serde(default = "default_dns_type")]
    pub dns_type: String,
    pub dns_servers: Vec<String>,
    pub bootstrap_dns_servers: Vec<String>,
    #[serde(default)]
    pub fallback_dns_server: String,
    #[serde(default)]
    pub dns_fallback_servers: Vec<String>,
    #[serde(default)]
    pub fallback_wan_main: bool,
    #[serde(default)]
    pub fallback_wan_bootstrap: bool,
    #[serde(default = "default_dns_check_interval")]
    pub dns_check_interval: String,
    #[serde(default = "default_dns_rec_interval")]
    pub dns_recovery_check_interval: String,
    #[serde(default = "default_dns_check_timeout")]
    pub dns_check_timeout: String,
    #[serde(default = "default_threshold_3")]
    pub dns_failure_threshold: u32,
    #[serde(default = "default_threshold_2")]
    pub dns_recovery_threshold: u32,
    #[serde(default)]
    pub dns_upstream_mode: String,
    #[serde(default = "default_dns_ttl")]
    pub dns_rewrite_ttl: u32,
    #[serde(default = "default_dns_strategy")]
    pub dns_strategy: String,
    #[serde(default)]
    pub dns_detour_enabled: bool,
    #[serde(default)]
    pub dns_detour_section: String,
    #[serde(default = "default_true")]
    pub dns_local_cache: bool,
    #[serde(default = "default_true")]
    pub dns_turbo_cache: bool,
    #[serde(default)]
    pub dns_cache_size: u32,
    #[serde(default = "default_true")]
    pub dns_strip_svcb_hints: bool,
    #[serde(default)]
    pub dns_desync_doh_dot: bool,
    #[serde(default = "default_true")]
    pub fakeip_enabled: bool,
    #[serde(default = "default_fakeip_v4")]
    pub fakeip_inet4_range: String,
    #[serde(default = "default_fakeip_v6")]
    pub fakeip_inet6_range: String,
    #[serde(default = "default_fakeip_exclude")]
    pub fakeip_exclude: Vec<String>,

    #[serde(default)]
    pub hosts_enabled: bool,
    #[serde(default)]
    pub hosts_list_urls: Vec<String>,
    #[serde(default)]
    pub hosts_list_auto_update: bool,
    #[serde(default)]
    pub hosts_list_update_interval: String,
    #[serde(default)]
    pub static_hosts: Vec<String>,
    #[serde(default)]
    pub github_mirror: String,
    #[serde(default)]
    pub github_token: String,

    #[serde(default = "default_true")]
    pub enable_watchdog: bool,
    #[serde(default = "default_true")]
    pub emergency_direct_bypass: bool,
    #[serde(default)]
    pub wan_failover_enabled: bool,
    #[serde(default)]
    pub wan_failover_primary: String,
    #[serde(default)]
    pub wan_failover_backup: String,
    #[serde(default)]
    pub wan_failover_probe_hosts: Vec<String>,
    #[serde(default = "default_threshold_3")]
    pub wan_failover_failure_threshold: u32,
    #[serde(default = "default_threshold_3")]
    pub wan_failover_recovery_threshold: u32,
    #[serde(default)]
    pub recovery_bypass: bool,
    #[serde(default)]
    pub router_name: String,
    #[serde(default)]
    pub memory_limit_mb: u32,
    #[serde(default = "default_log_level")]
    pub log_level: String,

    #[serde(default)]
    pub smart_detect: bool,
    #[serde(default)]
    pub smart_detect_mode: String,
    #[serde(default = "default_true")]
    pub smart_detect_expand_to_root: bool,
    #[serde(default)]
    pub smart_detect_sections: Vec<String>,
    #[serde(default)]
    pub smart_detect_section: String,
    #[serde(default)]
    pub smart_detect_exclude: Vec<String>,
    #[serde(default)]
    pub smart_detect_exclude_lists: Vec<String>,
    #[serde(default)]
    pub smart_detect_exclude_clients: Vec<String>,
    #[serde(default)]
    pub smart_detect_exclude_ips: Vec<String>,
    #[serde(default)]
    pub smart_detect_tcp_ports_enabled: bool,
    #[serde(
        default = "default_smart_detect_tcp_ports",
        deserialize_with = "deserialize_smart_detect_tcp_ports"
    )]
    pub smart_detect_tcp_ports: Vec<u16>,
    #[serde(default)]
    pub smart_detect_ip_port_rules: bool,

    #[serde(default = "default_sub_engine")]
    pub subscription_engine: String,
    #[serde(default = "default_true")]
    pub list_update_enabled: bool,
    #[serde(default)]
    pub update_interval: String,
    #[serde(default)]
    pub download_all_presets: bool,
    #[serde(default)]
    pub download_lists_via_proxy: bool,
    #[serde(default)]
    pub download_lists_via_proxy_section: String,
    #[serde(default)]
    pub download_components_via_proxy: bool,
    #[serde(default)]
    pub download_components_via_proxy_section: String,
    #[serde(default = "default_update_channel")]
    pub component_update_channel: String,
    #[serde(default = "default_true")]
    pub component_update_check_enabled: bool,
    #[serde(default = "default_comp_check_int")]
    pub component_update_check_interval: String,
    #[serde(default)]
    pub component_auto_update_enabled: bool,
    #[serde(default = "default_auto_upd_mode")]
    pub component_auto_update_mode: String,
    #[serde(default = "default_auto_upd_time")]
    pub component_auto_update_time: String,
    #[serde(default)]
    pub scheduled_core_restart_enabled: bool,
    #[serde(default = "default_scheduled_restart_time")]
    pub scheduled_core_restart_time: String,
    #[serde(default)]
    pub component_auto_update_window_start: String,
    #[serde(default)]
    pub component_auto_update_window_end: String,
    #[serde(default)]
    pub component_auto_update_max_connections: u32,
    #[serde(default)]
    pub component_auto_update_max_clients: u32,
    #[serde(default)]
    pub component_auto_update_targets: Vec<String>,
    #[serde(default)]
    pub component_backup_enabled: bool,
    #[serde(default)]
    pub safe_update_enabled: bool,
    #[serde(default = "default_safe_update_confirm_mins")]
    pub safe_update_confirm_mins: u16,
    #[serde(default = "default_latency_url")]
    pub latency_test_url: String,
    #[serde(default = "default_latency_mode")]
    pub latency_test_mode: String,
    #[serde(default = "default_engine_variant")]
    pub engine_variant: String,

    #[serde(default = "default_true")]
    pub server_subscription_enabled: bool,
    #[serde(default)]
    pub server_subscription_token: String,
    #[serde(default)]
    pub server_subscription_host: String,
    #[serde(default = "default_sub_format")]
    pub server_subscription_format: String,
    #[serde(default = "default_sub_title")]
    pub server_subscription_title: String,
    #[serde(default = "default_sub_mode")]
    pub server_subscription_mode: String,
    #[serde(default)]
    pub server_subscription_servers: Vec<String>,
    #[serde(default = "default_sub_scheme")]
    pub server_subscription_scheme: String,
    #[serde(default)]
    pub server_subscription_port: u16,

    #[serde(default)]
    pub server_sub_wan_enabled: bool,
    #[serde(default = "default_sub_wan_port")]
    pub server_sub_wan_port: u16,
    #[serde(default)]
    pub server_sub_wan_domain: String,
    #[serde(default)]
    pub server_sub_wan_cert: String,
    #[serde(default)]
    pub server_sub_wan_key: String,

    #[serde(default)]
    pub adaptive_checkpoint_enabled: bool,
    #[serde(default)]
    pub adaptive_checkpoint_dir: String,
    #[serde(default = "default_adaptive_checkpoint_interval_secs")]
    pub adaptive_checkpoint_interval_secs: u64,

    #[serde(default = "default_true")]
    pub honeypot_enabled: bool,
    #[serde(default)]
    pub decoy_mode: String,
    #[serde(default)]
    pub auto_heal_enabled: bool,
    #[serde(default)]
    pub auto_heal_interval_mins: u32,

    #[serde(default = "default_true")]
    pub enable_ai_doctor: bool,
    #[serde(default = "default_true")]
    pub enable_rag: bool,
    #[serde(default)]
    pub ai_doctor_provider: String,
    #[serde(default)]
    pub ai_doctor_model: String,
    #[serde(default)]
    pub ai_doctor_api_key: String,
    #[serde(default)]
    pub ai_doctor_custom_url: String,
    #[serde(default)]
    pub ai_doctor_lang: String,
    #[serde(default = "default_true")]
    pub ai_proxy_health_enabled: bool,
    #[serde(default = "default_interval_60")]
    pub ai_proxy_health_interval: u32,
    #[serde(default = "default_threshold_3")]
    pub ai_proxy_health_fail_threshold: u32,
    #[serde(default = "default_latency_url")]
    pub ai_proxy_health_url: String,
    #[serde(default = "default_true")]
    pub ai_dns_continuous_enabled: bool,
    #[serde(default = "default_interval_180")]
    pub ai_dns_interval: u32,
    #[serde(default = "default_true")]
    pub ai_reload_dedup_enabled: bool,
    #[serde(default = "default_true")]
    pub ai_metrics_enabled: bool,
    #[serde(default = "default_retention_24")]
    pub ai_metrics_retention_hours: u32,
    #[serde(default = "default_true")]
    pub ai_smart_cooldowns_enabled: bool,
    #[serde(default = "default_true")]
    pub ai_config_validation_enabled: bool,
    #[serde(default = "default_true")]
    pub ai_graceful_degradation_enabled: bool,
    #[serde(default = "default_true")]
    pub ai_persistent_smart_detect: bool,
    #[serde(default)]
    pub ai_adaptive_intervals_enabled: bool,
    #[serde(default)]
    pub ai_anomaly_detection_enabled: bool,
    #[serde(default = "default_threshold_5")]
    pub ai_anomaly_reconnect_threshold: u32,

    #[serde(default = "default_true")]
    pub section_failover_enabled: bool,
    #[serde(default = "default_threshold_3")]
    pub section_failover_threshold: u32,
    #[serde(default)]
    pub dns_doq_ech: bool,
    #[serde(default = "default_qos_engine")]
    pub qos_priority_engine: String,
    #[serde(default)]
    pub warp_proxy_section: String,
    #[serde(default = "default_true", alias = "snapshot_enable")]
    pub snapshot_enabled: bool,
    #[serde(default = "default_snapshot_max", alias = "snapshot_max")]
    pub snapshot_max_count: u32,
    #[serde(default)]
    pub cors_origins: Vec<String>,
    #[serde(default = "default_session_ttl")]
    pub session_ttl_secs: u32,
    #[serde(default = "default_ai_temp")]
    pub ai_temperature: f32,
    #[serde(default = "default_ai_max_tokens")]
    pub ai_max_tokens: u32,
    #[serde(default = "default_ai_doctor_timeout")]
    pub ai_doctor_timeout: u64,
    #[serde(default)]
    pub dns_fastest_ip: bool,
    #[serde(default = "default_dns_fastest_ip_timeout_ms")]
    pub dns_fastest_ip_timeout_ms: u64,
    #[serde(default = "default_true")]
    pub dns_reverse_mapping: bool,
    #[serde(default)]
    pub sniff_ips_excluded: Vec<String>,
    #[serde(default)]
    pub sniff_domains_excluded: Vec<String>,
    #[serde(default)]
    pub desync_addr_health: bool,
    #[serde(default = "default_desync_addr_fail_threshold")]
    pub desync_addr_fail_threshold: u32,
    #[serde(default = "default_desync_addr_quarantine_secs")]
    pub desync_addr_quarantine_secs: u64,
    #[serde(default = "default_true")]
    pub desync_addr_probe_attribution: bool,
    #[serde(default)]
    pub priority_desync_degradation_failover: bool,
    #[serde(default)]
    pub desync_extra: String,
    #[serde(default = "default_entware_dns_mode")]
    pub entware_dns_mode: String,
    #[serde(default = "default_entware_dns_port")]
    pub entware_dns_port: u16,
    #[serde(default)]
    pub preferred_edition: String,
    #[serde(default)]
    pub preferred_core_edition: String,
    #[serde(default = "default_off_str")]
    pub service_health_mode: String,
    #[serde(default = "default_self_heal_mode")]
    pub self_heal_mode: String,
    #[serde(default)]
    pub adaptive_probes_enabled: bool,
    #[serde(default)]
    pub mwan3_compat: bool,
    #[serde(default)]
    pub stream_enabled: bool,
    #[serde(default = "default_stream_port")]
    pub stream_port: u16,
    #[serde(default = "default_true")]
    pub dns_optimistic: bool,
    #[serde(default)]
    pub dns_optimistic_timeout: String,
    #[serde(default = "default_true")]
    pub dns_serve_stale: bool,
    #[serde(default)]
    pub dns_serve_stale_timeout: String,
    #[serde(default = "default_true")]
    pub store_rdrc: bool,
    #[serde(default = "default_true")]
    pub dns_mdns_enabled: bool,
    #[serde(default = "default_true")]
    pub dns_dhcp_fallback: bool,
    #[serde(default = "default_true")]
    pub dns_response_guard: bool,
    #[serde(default = "default_dns_spoof_rcodes")]
    pub dns_response_spoof_rcodes: Vec<String>,
    #[serde(default)]
    pub dns_response_spoof_answers: Vec<String>,
    #[serde(default)]
    pub core_overlay_path: String,
    #[serde(default = "default_clash_mode")]
    pub clash_mode: String,
    #[serde(default)]
    pub routing_profiles: Vec<RoutingProfile>,
    #[serde(default = "default_routing_profile_mode")]
    pub routing_profile_mode: String,
    #[serde(default)]
    pub active_routing_profile: String,
}

impl Default for GlobalSettings {
    fn default() -> Self {
        #[cfg(target_os = "linux")]
        let (default_core_bin, default_core_cfg, default_rulesets, default_lan) = {
            let p = crate::platform::paths();
            (
                p.bin_dir
                    .join("tachyon-core")
                    .to_string_lossy()
                    .into_owned(),
                p.core_config_dir
                    .join("config.json")
                    .to_string_lossy()
                    .into_owned(),
                p.rulesets_dir.to_string_lossy().into_owned(),
                crate::platform::detect_default_lan_iface(),
            )
        };
        #[cfg(not(target_os = "linux"))]
        let (default_core_bin, default_core_cfg, default_rulesets, default_lan) = (
            "/usr/bin/tachyon-core".to_string(),
            "/etc/tachyon-core/config.json".to_string(),
            "/etc/tachyon/rulesets".to_string(),
            "br-lan".to_string(),
        );
        let mut settings = Self {
            config_version: "2.0.0".to_string(),
            listen_addr: "0.0.0.0".to_string(),
            listen_port: 1680,
            web_base_path: "/".to_string(),
            luci_launcher_url: String::new(),
            luci_launcher_auto_open: false,
            admin_user: "admin".to_string(),
            admin_pass_hash: String::new(),
            admin_pass_salt: String::new(),
            session_secret: crypto_gen::generate_hex(32),
            panel_auth_enabled: true,
            panel_auth_mode: "luci".to_string(),
            ui_mode: "simple".to_string(),
            lite_mode: false,
            sidebar_pos: "left".to_string(),
            sidebar_collapsed: false,
            accent_theme: "blue".to_string(),
            lang: "ru".to_string(),
            default_tab: "dashboard".to_string(),
            dashboard_preset: "standard".to_string(),
            dashboard_widgets_json: String::new(),
            studio_views_json: r#"{"sections":"cards","outbounds":"cards","conditions":"pipeline","balancers":"cards"}"#.to_string(),
            tab_order: vec![
                "dashboard".to_string(),
                "section".to_string(),
                "server".to_string(),
                "profile".to_string(),
                "schedule".to_string(),
                "guest_mode".to_string(),
                "local_devices".to_string(),
                "monitoring".to_string(),
                "diagnostic".to_string(),
                "updates".to_string(),
                "telegram".to_string(),
                "settings".to_string(),
            ],
            hidden_tabs: Vec::new(),
            show_tab_dashboard: true,
            show_tab_section: true,
            show_tab_server: true,
            show_tab_profile: true,
            show_tab_schedule: true,
            show_tab_guest_mode: true,
            show_tab_local_devices: true,
            show_tab_monitoring: true,
            show_tab_diagnostic: true,
            show_tab_updates: true,
            show_tab_telegram: true,
            show_tab_outbounds: true,
            show_tab_conditions: true,
            show_tab_balancers: true,
            show_tab_settings_dns: true,
            show_tab_settings_network: true,
            show_tab_settings_services: true,
            show_tab_settings_advanced: true,
            show_tab_settings_ai: true,
            show_tab_settings_updates: true,
            core_bin_path: default_core_bin,
            core_config_path: default_core_cfg,
            cache_path: "/tmp/tachyon-core/cache.db".to_string(),
            rulesets_dir: default_rulesets,
            clash_api_addr: "127.0.0.1:9090".to_string(),
            clash_api_secret: crypto_gen::generate_alnum(24),
            agent_api_token: crypto_gen::generate_alnum(32),
            routing_strategy: "split".to_string(),
            default_tunnel_section: "Main".to_string(),
            proxy_mode: "tproxy".to_string(),
            selective_tproxy: true,
            selective_full_intercept_clients: Vec::new(),
            ebpf_interfaces: Vec::new(),
            ebpf_auto_fallback_tproxy: true,
            ebpf_stats_enabled: true,
            ebpf_dscp_enabled: false,
            ebpf_default_dscp: String::new(),
            ebpf_dscp_rules: Vec::new(),
            tun_interface: "tun0".to_string(),
            tun_stack: "mixed".to_string(),
            tun_auto_route: true,
            tun_mtu: 1400,
            tun_inet4: "172.19.0.1/30".to_string(),
            tun_inet6: String::new(),
            tun_gso: false,
            tun_endpoint_independent_nat: true,
            tun_udp_timeout: "5m".to_string(),
            tun_kill_switch: true,
            smart_queue: false,
            sqm_download_kbps: 0,
            sqm_upload_kbps: 0,
            sqm_interface: "wan".to_string(),
            qos_cake_diffserv: false,
            qos_inbound_limit_kbps: 0,
            tcp_profile: "default".to_string(),
            tcp_bbr: true,
            selector_auto_failover: true,
            source_network_interfaces: vec![default_lan],
            keenetic_policy_mode:crate::keenetic_policy::default_mode(),
            keenetic_policy_ids: Vec::new(),
            keenetic_scope:None,
            enable_output_network_interface: false,
            excluded_ips: Vec::new(),
            output_network_interface: String::new(),
            enable_badwan_interface_monitoring: false,
            show_router_connections: false,
            badwan_monitored_interfaces: Vec::new(),
            badwan_reload_delay: 2000,
            ipv6_mode: "auto".to_string(),
            ipv6_leak_guard: true,
            enable_ipv6: false,
            enable_yacd: true,
            enable_yacd_wan_access: false,
            yacd_secret_key: String::new(),
            disable_quic: false,
            disable_quic_mode: "off".to_string(),
            block_doh: false,
            dns_intercept_all: false,
            dns_intercept_all_mode: "auto".to_string(),
            webrtc_leak_protect: false,
            webrtc_leak_protect_mode: "auto".to_string(),
            webrtc_stun_exceptions: Vec::new(),
            route_router_traffic: false,
            route_router_traffic_section: String::new(),
            wifi_calling_direct: false,
            corporate_vpn_direct: false,
            corporate_vpn_gateways: Vec::new(),
            isolate_p2p: false,
            bittorrent_policy: "off".to_string(),
            p2p_ports: "tcp:6881,udp:6881-6889".to_string(),
            direct_bypass_enabled: false,
            direct_bypass_port: 2080,
            game_console_optimizer: false,
            game_console_ips: Vec::new(),
            exclude_ntp: false,
            dont_touch_dhcp: false,
            torrserver_direct_enabled: false,
            torrserver_ports: vec![8090],
            tailscale_enabled: false,
            tailscale_web_access: "auto".to_string(),
            dns_type: "udp".to_string(),
            dns_servers: vec!["77.88.8.8".to_string(), "77.88.8.1".to_string(), "9.9.9.9".to_string()],
            bootstrap_dns_servers: vec!["77.88.8.8".to_string(), "1.1.1.1".to_string()],
            fallback_dns_server: "1.0.0.1".to_string(),
            dns_fallback_servers: vec!["1.0.0.1".to_string(), "77.88.8.1".to_string()],
            fallback_wan_main: false,
            fallback_wan_bootstrap: false,
            dns_check_interval: "30s".to_string(),
            dns_recovery_check_interval: "60s".to_string(),
            dns_check_timeout: "5s".to_string(),
            dns_failure_threshold: 3,
            dns_recovery_threshold: 2,
            dns_upstream_mode: "parallel".to_string(),
            dns_rewrite_ttl: 60,
            dns_strategy: "prefer_ipv4".to_string(),
            dns_detour_enabled: false,
            dns_detour_section: String::new(),
            dns_local_cache: true,
            dns_turbo_cache: true,
            dns_cache_size: 10000,
            dns_strip_svcb_hints: true,
            dns_desync_doh_dot: false,
            fakeip_enabled: true,
            fakeip_inet4_range: "198.18.0.0/15".to_string(),
            fakeip_inet6_range: DEFAULT_FAKEIP_V6.to_string(),
            fakeip_exclude: default_fakeip_exclude(),
            hosts_enabled: false,
            hosts_list_urls: Vec::new(),
            hosts_list_auto_update: false,
            hosts_list_update_interval: "24h".to_string(),
            static_hosts: Vec::new(),
            github_mirror: String::new(),
            github_token: String::new(),
            enable_watchdog: true,
            emergency_direct_bypass: true,
            wan_failover_enabled: false,
            wan_failover_primary: "wan".to_string(),
            wan_failover_backup: "wan2".to_string(),
            wan_failover_probe_hosts: vec!["77.88.8.8".to_string(), "1.1.1.1".to_string()],
            wan_failover_failure_threshold: 3,
            wan_failover_recovery_threshold: 3,
            recovery_bypass: false,
            router_name: String::new(),
            memory_limit_mb: 0,
            log_level: "warn".to_string(),
            smart_detect: false,
            smart_detect_mode: "default".to_string(),
            smart_detect_expand_to_root: true,
            smart_detect_sections: Vec::new(),
            smart_detect_section: String::new(),
            smart_detect_exclude: Vec::new(),
            smart_detect_exclude_lists: Vec::new(),
            smart_detect_exclude_clients: Vec::new(),
            smart_detect_exclude_ips: Vec::new(),
            smart_detect_tcp_ports_enabled: false,
            smart_detect_tcp_ports: default_smart_detect_tcp_ports(),
            smart_detect_ip_port_rules: false,
            subscription_engine: "core".to_string(),
            list_update_enabled: true,
            update_interval: "3h".to_string(),
            download_all_presets: false,
            download_lists_via_proxy: false,
            download_lists_via_proxy_section: String::new(),
            download_components_via_proxy: false,
            download_components_via_proxy_section: "Main".to_string(),
            component_update_channel: "auto".to_string(),
            component_update_check_enabled: true,
            component_update_check_interval: "12h".to_string(),
            component_auto_update_enabled: false,
            component_auto_update_mode: "immediate".to_string(),
            component_auto_update_time: "04:00".to_string(),
            scheduled_core_restart_enabled: false,
            scheduled_core_restart_time: "04:30".to_string(),
            component_auto_update_window_start: String::new(),
            component_auto_update_window_end: String::new(),
            component_auto_update_max_connections: 0,
            component_auto_update_max_clients: 0,
            component_auto_update_targets: Vec::new(),
            component_backup_enabled: false,
            safe_update_enabled: false,
            safe_update_confirm_mins: 10,
            latency_test_url: "https://www.gstatic.com/generate_204".to_string(),
            latency_test_mode: "standard".to_string(),
            engine_variant: "tachyon-core".to_string(),
            server_subscription_enabled: true,
            server_subscription_token: crypto_gen::generate_hex(24),
            server_subscription_host: String::new(),
            server_subscription_format: "base64".to_string(),
            server_subscription_title: "Tachyon Router".to_string(),
            server_subscription_mode: "all".to_string(),
            server_subscription_servers: Vec::new(),
            server_subscription_scheme: "https".to_string(),
            server_subscription_port: 0,
            server_sub_wan_enabled: false,
            server_sub_wan_port: default_sub_wan_port(),
            server_sub_wan_domain: String::new(),
            server_sub_wan_cert: String::new(),
            server_sub_wan_key: String::new(),
            adaptive_checkpoint_enabled: false,
            adaptive_checkpoint_dir: String::new(),
            adaptive_checkpoint_interval_secs: default_adaptive_checkpoint_interval_secs(),
            honeypot_enabled: true,
            decoy_mode: "none".to_string(),
            auto_heal_enabled: false,
            auto_heal_interval_mins: 30,
            enable_ai_doctor: true,
            enable_rag: true,
            ai_doctor_provider: "deepseek".to_string(),
            ai_doctor_model: String::new(),
            ai_doctor_api_key: String::new(),
            ai_doctor_custom_url: String::new(),
            ai_doctor_lang: "ru".to_string(),
            ai_proxy_health_enabled: true,
            ai_proxy_health_interval: 60,
            ai_proxy_health_fail_threshold: 3,
            ai_proxy_health_url: "https://www.gstatic.com/generate_204".to_string(),
            ai_dns_continuous_enabled: true,
            ai_dns_interval: 180,
            ai_reload_dedup_enabled: true,
            ai_metrics_enabled: true,
            ai_metrics_retention_hours: 24,
            ai_smart_cooldowns_enabled: true,
            ai_config_validation_enabled: true,
            ai_graceful_degradation_enabled: true,
            ai_persistent_smart_detect: true,
            ai_adaptive_intervals_enabled: false,
            ai_anomaly_detection_enabled: false,
            ai_anomaly_reconnect_threshold: 5,
            section_failover_enabled: true,
            section_failover_threshold: 3,
            dns_doq_ech: false,
            qos_priority_engine: "auto".to_string(),
            warp_proxy_section: String::new(),
            snapshot_enabled: true,
            snapshot_max_count: 10,
            cors_origins: Vec::new(),
            session_ttl_secs: 86_400,
            ai_temperature: 0.3,
            ai_max_tokens: 2048,
            ai_doctor_timeout: 30,
            dns_fastest_ip: false,
            dns_fastest_ip_timeout_ms: 200,
            dns_reverse_mapping: true,
            sniff_ips_excluded: Vec::new(),
            sniff_domains_excluded: Vec::new(),
            desync_addr_health: false,
            desync_addr_fail_threshold: 3,
            desync_addr_quarantine_secs: 600,
            desync_addr_probe_attribution: true,
            priority_desync_degradation_failover: false,
            desync_extra: String::new(),
            entware_dns_mode: default_entware_dns_mode(),
            entware_dns_port: default_entware_dns_port(),
            preferred_edition: String::new(),
            preferred_core_edition: String::new(),
            service_health_mode: default_off_str(),
            self_heal_mode: default_self_heal_mode(),
            adaptive_probes_enabled: false,
            mwan3_compat: false,
            stream_enabled: false,
            stream_port: default_stream_port(),
            dns_optimistic: true,
            dns_optimistic_timeout: String::new(),
            dns_serve_stale: true,
            dns_serve_stale_timeout: String::new(),
            store_rdrc: true,
            dns_mdns_enabled: true,
            dns_dhcp_fallback: true,
            dns_response_guard: true,
            dns_response_spoof_rcodes: default_dns_spoof_rcodes(),
            dns_response_spoof_answers: Vec::new(),
            core_overlay_path: String::new(),
            clash_mode: default_clash_mode(),
            routing_profiles: Vec::new(),
            routing_profile_mode: default_routing_profile_mode(),
            active_routing_profile: String::new(),
        };
        ensure_entware_default_panel_auth(&mut settings);
        settings
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RoutingSection {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, alias = "name")]
    pub label: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub icon_domain: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub prefix_text: String,
    #[serde(default)]
    pub prefix_bg: String,
    #[serde(default)]
    pub prefix_color: String,
    #[serde(default)]
    pub dashboard_filter_mode: String,
    #[serde(default)]
    pub dashboard_detect_server_country: String,
    #[serde(default)]
    pub dashboard_include_countries: Vec<String>,
    #[serde(default)]
    pub dashboard_include_outbounds: Vec<String>,
    #[serde(default)]
    pub dashboard_include_regex: Vec<String>,
    #[serde(default)]
    pub dashboard_include_groups: Vec<String>,
    #[serde(default)]
    pub dashboard_include_proxy_parameters: bool,
    #[serde(default)]
    pub dashboard_include_protocols: Vec<String>,
    #[serde(default)]
    pub dashboard_include_transports: Vec<String>,
    #[serde(default)]
    pub dashboard_include_securities: Vec<String>,
    #[serde(default)]
    pub dashboard_include_ports: Vec<String>,
    #[serde(default)]
    pub dashboard_exclude_countries: Vec<String>,
    #[serde(default)]
    pub dashboard_exclude_outbounds: Vec<String>,
    #[serde(default)]
    pub dashboard_exclude_regex: Vec<String>,
    #[serde(default)]
    pub dashboard_exclude_groups: Vec<String>,
    #[serde(default)]
    pub dashboard_exclude_proxy_parameters: bool,
    #[serde(default)]
    pub dashboard_exclude_protocols: Vec<String>,
    #[serde(default)]
    pub dashboard_exclude_transports: Vec<String>,
    #[serde(default)]
    pub dashboard_exclude_securities: Vec<String>,
    #[serde(default)]
    pub dashboard_exclude_ports: Vec<String>,
    /// `proxy`, `desync`, `zapret2`, `zapret`, `byedpi`, `wdtt`, `olcrtc`, `fptn`, `awg`, `warp`, `tailscale`, `openvpn`, `openconnect`, `tewfai`, `direct`, `block`, `hosts`, `dns`
    #[serde(default, alias = "action_mode")]
    pub connection_type: String,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub condition_refs: Vec<String>,
    #[serde(default)]
    pub condition_operator: String,
    #[serde(default)]
    pub condition_expression: String,
    #[serde(default)]
    pub match_all: bool,
    #[serde(default, alias = "source_refs")]
    pub outbound_source_refs: Vec<String>,
    #[serde(default)]
    pub section_refs: Vec<String>,
    #[serde(default)]
    pub balancer_refs: Vec<String>,
    #[serde(default)]
    pub outbound_group_ref: String,
    #[serde(default)]
    pub outbound_group_refs: Vec<String>,
    #[serde(default)]
    pub outbound_group_levels: Vec<String>,
    #[serde(default)]
    pub section_selection_mode: String,
    #[serde(default)]
    pub selector_auto_failover: bool,
    #[serde(default)]
    pub ignore_order_conflicts: bool,
    #[serde(default)]
    pub section_health_url: String,
    #[serde(default)]
    pub interfaces: Vec<String>,
    #[serde(default)]
    pub output_interface: String,
    #[serde(default)]
    pub server_domain_rules: Vec<String>,
    #[serde(default)]
    pub anycast_ip_overrides: Vec<String>,

    // Section-level server pool narrowing & dashboard filter
    #[serde(default)]
    pub balancer_settings: String,
    #[serde(default)]
    pub section_filter_mode: String,
    #[serde(default)]
    pub section_include_prefixes: Vec<String>,
    #[serde(default)]
    pub section_exclude_prefixes: Vec<String>,
    #[serde(default)]
    pub section_include_countries: Vec<String>,
    #[serde(default)]
    pub section_exclude_countries: Vec<String>,
    #[serde(default)]
    pub section_include_regex: Vec<String>,
    #[serde(default)]
    pub section_exclude_regex: Vec<String>,
    #[serde(default)]
    pub section_include_outbounds: Vec<String>,
    #[serde(default)]
    pub section_exclude_outbounds: Vec<String>,
    #[serde(default)]
    pub include_countries: Vec<String>,
    #[serde(default)]
    pub exclude_countries: Vec<String>,
    #[serde(default)]
    pub include_prefixes: Vec<String>,
    #[serde(default)]
    pub exclude_prefixes: Vec<String>,
    #[serde(default)]
    pub node_filter_allow: String,
    #[serde(default)]
    pub node_filter_deny: String,
    #[serde(default)]
    pub subscription_filter_include_keywords: Vec<String>,
    #[serde(default)]
    pub subscription_filter_exclude_keywords: Vec<String>,
    #[serde(default)]
    pub include_protocols: Vec<String>,
    #[serde(default)]
    pub exclude_protocols: Vec<String>,
    #[serde(default)]
    pub include_transports: Vec<String>,
    #[serde(default)]
    pub exclude_transports: Vec<String>,
    #[serde(default)]
    pub include_securities: Vec<String>,
    #[serde(default)]
    pub exclude_securities: Vec<String>,
    #[serde(default)]
    pub section_detect_server_country: String,
    #[serde(default)]
    pub section_include_proxy_parameters: bool,
    #[serde(default)]
    pub section_include_protocols: Vec<String>,
    #[serde(default)]
    pub section_include_transports: Vec<String>,
    #[serde(default)]
    pub section_include_securities: Vec<String>,
    #[serde(default)]
    pub section_include_ports: Vec<String>,
    #[serde(default)]
    pub section_exclude_proxy_parameters: bool,
    #[serde(default)]
    pub section_exclude_protocols: Vec<String>,
    #[serde(default)]
    pub section_exclude_transports: Vec<String>,
    #[serde(default)]
    pub section_exclude_securities: Vec<String>,
    #[serde(default)]
    pub section_exclude_ports: Vec<String>,
    #[serde(default)]
    pub dashboard_hide_na_servers: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub subscription_url_settings: Vec<String>,

    // Traffic filters (Domains, Lists, Subnets, GeoIP, LAN devices, Ports, Protocols, DSCP)
    #[serde(default)]
    pub community_lists: Vec<String>,
    #[serde(default = "default_true")]
    pub community_subnets: bool,
    #[serde(default)]
    pub rule_set_urls: Vec<String>,
    #[serde(default)]
    pub rule_set_with_subnets: Vec<String>,
    #[serde(default)]
    pub domain_ip_lists: Vec<String>,
    #[serde(default)]
    pub domains: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domains_raw: Option<String>,
    #[serde(default)]
    pub user_domains: Vec<String>,
    #[serde(default, alias = "excluded_domains")]
    pub exclude_domains: Vec<String>,
    #[serde(default)]
    pub user_subnets: Vec<String>,
    #[serde(default)]
    pub user_port_rules: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_subnets_raw: Option<String>,
    #[serde(default)]
    pub exclude_subnets: Vec<String>,
    #[serde(default)]
    pub asn_list: Vec<String>,
    #[serde(default)]
    pub geoip_codes: Vec<String>,
    #[serde(default)]
    pub geoip_mode: String,
    #[serde(default)]
    pub geosite_codes: Vec<String>,
    #[serde(default)]
    pub global_rules: Vec<String>,
    #[serde(default)]
    pub source_ip_cidr: Vec<String>,
    #[serde(default, alias = "client_ips")]
    pub fully_routed_ips: Vec<String>,
    #[serde(default)]
    pub excluded_ips: Vec<String>,
    #[serde(default)]
    pub source_inbounds: Vec<String>,
    #[serde(default)]
    pub default_interface_address: Vec<String>,
    #[serde(default)]
    pub interface_address: Vec<String>,
    #[serde(default)]
    pub ports: Vec<String>,
    #[serde(default)]
    pub source_ports: Vec<String>,
    #[serde(default)]
    pub exclude_ports: Vec<String>,
    #[serde(default)]
    pub protocol: Vec<String>,
    #[serde(default)]
    pub excluded_protocol: Vec<String>,
    #[serde(default)]
    pub dscp: Vec<String>,

    // Cascade Detour, Fail Policy, Packet Encoding, Local Mixed Proxy & Routed DNS
    #[serde(default)]
    pub outbound_detour_enabled: bool,
    #[serde(default)]
    pub outbound_detour_section: String,
    #[serde(default)]
    pub sort_by_latency: bool,
    #[serde(default)]
    pub packet_encoding: String,
    #[serde(default)]
    pub resolve_real_ip_for_routing: bool,
    #[serde(default)]
    pub fail_policy: String,
    #[serde(default)]
    pub fail_policy_urls: Vec<String>,
    #[serde(default)]
    pub fail_policy_timeout: u32,
    #[serde(default)]
    pub fail_policy_threshold: u32,
    #[serde(default)]
    pub fail_policy_recover_threshold: u32,
    #[serde(default)]
    pub fail_policy_cooldown: u32,
    #[serde(default = "default_true")]
    pub fail_policy_check_direct: bool,
    #[serde(default)]
    pub fail_policy_check_interval: u32,
    #[serde(default)]
    pub fail_policy_recover_interval: u32,
    #[serde(default)]
    pub fail_policy_expected_status: String,
    #[serde(default)]
    pub mixed_proxy_enabled: bool,
    #[serde(default)]
    pub mixed_proxy_port: u16,
    #[serde(default)]
    pub mixed_proxy_auth_enabled: bool,
    #[serde(default)]
    pub mixed_proxy_username: String,
    #[serde(default)]
    pub mixed_proxy_password: String,
    #[serde(default)]
    pub dns_type: String,
    #[serde(default, alias = "dns_query_mode")]
    pub dns_upstream_mode: String,
    #[serde(default)]
    pub routed_dns_enabled: bool,
    #[serde(default)]
    pub routed_dns_use_global: bool,
    #[serde(default)]
    pub routed_dns_type: String,
    #[serde(default, alias = "routed_dns_server")]
    pub routed_dns_servers: Vec<String>,
    #[serde(default, alias = "dns_server")]
    pub dns_servers: Vec<String>,
    #[serde(default)]
    pub dns_use_wan: bool,
    #[serde(default)]
    pub disable_fakeip: bool,
    #[serde(default)]
    pub dns_detour_enabled: bool,
    #[serde(default)]
    pub dns_detour_section: String,
    #[serde(default, alias = "selected_node_tag")]
    pub active_selected_tag: String,

    #[serde(default)]
    pub bind_interface: String,
    #[serde(default)]
    pub tailscale_mode: String,
    #[serde(default)]
    pub tailscale_auth_key: String,
    #[serde(default)]
    pub tailscale_control_url: String,
    #[serde(default)]
    pub tailscale_hostname: String,
    #[serde(default, alias = "tailscale_exit_node")]
    pub tailscale_use_exit_node: String,
    #[serde(default)]
    pub tailscale_ephemeral: bool,
    #[serde(default)]
    pub tailscale_exit_node_allow_lan_access: bool,
    #[serde(default = "default_true")]
    pub tailscale_accept_routes: bool,
    #[serde(default)]
    pub tailscale_advertise_routes: Vec<String>,
    #[serde(default)]
    pub tailscale_advertise_exit_node: bool,
    #[serde(default = "default_true")]
    pub tailscale_accept_dns: bool,
    #[serde(default = "default_true")]
    pub tailscale_accept_default_resolvers: bool,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub tailscale_relay_server_port: String,
    #[serde(default)]
    pub tailscale_relay_server_static_endpoints: Vec<String>,
    #[serde(default)]
    pub tailscale_system_interface: bool,
    #[serde(default)]
    pub tailscale_system_interface_name: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub tailscale_system_interface_mtu: String,
    #[serde(default)]
    pub tailscale_udp_timeout: String,

    // Provider-specific inline configuration (Desync 2.0, Zapret2, Zapret, ByeDPI, WDTT, OlcRTC, FPTN, AWG, Hosts)
    #[serde(default)]
    pub desync_preset: String,
    #[serde(default)]
    pub desync_mode: String,
    #[serde(default)]
    pub desync_fooling: String,
    #[serde(default = "default_true")]
    pub desync_auto_tune: bool,
    #[serde(default)]
    pub desync_split_pos: String,
    #[serde(default)]
    pub desync_fake_ttl: u8,
    #[serde(default)]
    pub desync_fake_sni: String,
    #[serde(default)]
    pub desync_repeats: u8,
    #[serde(default)]
    pub desync_split_delay_ms: u32,
    #[serde(default)]
    pub desync_tlsrec_first: bool,
    #[serde(default)]
    pub desync_seqovl: u16,
    #[serde(default)]
    pub desync_syndata: bool,
    #[serde(default)]
    pub desync_wsize: u32,
    #[serde(default)]
    pub desync_ipfrag: bool,
    #[serde(default = "default_true")]
    pub desync_udp_fake: bool,
    #[serde(default)]
    pub desync_udp_repeats: u8,
    #[serde(default)]
    pub desync_udp_fake_ttl: u8,
    #[serde(default)]
    pub desync_udp_fake_payload: String,
    #[serde(default)]
    pub desync_udp_out_range: String,
    #[serde(default)]
    pub desync_udp_keep_socket: String,
    #[serde(default)]
    pub desync_udplen: u16,
    #[serde(default)]
    pub desync_host_fake: bool,
    #[serde(default)]
    pub desync_wscale: Option<u8>,
    #[serde(default)]
    pub desync_sni_pool: Vec<String>,
    #[serde(default)]
    pub desync_fake_payload: String,
    #[serde(default)]
    pub desync_fake_tls: String,
    #[serde(default)]
    pub desync_opts: String,
    #[serde(default)]
    pub nfqws2_opt: String,
    #[serde(default)]
    pub nfqws_opt: String,
    #[serde(default)]
    pub byedpi_cmd_opts: String,
    #[serde(default)]
    pub warp_flow_uri: String,
    #[serde(default)]
    pub warp_flow_mode: String,
    #[serde(default)]
    pub warp_flow_workers: String,
    #[serde(default)]
    pub warp_flow_mtu: String,
    #[serde(default)]
    pub warp_flow_subscription_links: Vec<String>,
    #[serde(default)]
    pub olcrtc_provider: String,
    #[serde(default)]
    pub olcrtc_transport: String,
    #[serde(default)]
    pub olcrtc_room_id: String,
    #[serde(default)]
    pub olcrtc_crypto_key: String,
    #[serde(default)]
    pub olcrtc_socks_port: String,
    #[serde(default)]
    pub olcrtc_subscription_links: Vec<String>,
    #[serde(default)]
    pub fptn_access_token: String,
    #[serde(default)]
    pub fptn_sni: String,
    #[serde(default)]
    pub fptn_bypass_method: String,
    #[serde(default)]
    pub fptn_preferred_server: String,
    #[serde(default)]
    pub dns_hosts: String,
    #[serde(default)]
    pub hosts_list_urls: Vec<String>,
    #[serde(default)]
    pub hosts_list_disabled: Vec<String>,
    /// CSQTT / WDTT v3
    #[serde(default)]
    pub warp_flow_device_id: String,
    #[serde(default)]
    pub wdtt_native: bool,
    #[serde(default)]
    pub wdtt_workers: u16,
    #[serde(default)]
    pub wdtt_mtu: u16,
    #[serde(default)]
    pub csqtt_server: String,
    #[serde(default)]
    pub csqtt_server_port: u16,
    #[serde(default)]
    pub csqtt_password: String,
    #[serde(default)]
    pub csqtt_mode: String,
    #[serde(default)]
    pub csqtt_obfs: String,
    #[serde(default)]
    pub csqtt_raw_port: u16,
    #[serde(default)]
    pub csqtt_wg_port: u16,
    #[serde(default)]
    pub csqtt_local_port: u16,
    #[serde(default)]
    pub csqtt_hashes: Vec<String>,
    #[serde(default)]
    pub csqtt_workers: u16,
    #[serde(default)]
    pub csqtt_turn_transport: String,
    #[serde(default)]
    pub csqtt_turn_server: String,
    #[serde(default)]
    pub csqtt_turn_urls: Vec<String>,
    #[serde(default)]
    pub csqtt_turn_username: String,
    #[serde(default)]
    pub csqtt_turn_password: String,
    #[serde(default)]
    pub csqtt_vk_auth_mode: String,
    #[serde(default)]
    pub csqtt_vk_cookie: String,
    #[serde(default)]
    pub csqtt_vk_client_ids: Vec<String>,
    #[serde(default)]
    pub csqtt_mtu: u16,
    #[serde(default)]
    pub csqtt_device_id: String,
    #[serde(default)]
    pub csqtt_uri: String,
    #[serde(default)]
    pub csqtt_chunk1: bool,
    #[serde(default)]
    pub csqtt_wg_private_key: String,
    #[serde(default)]
    pub csqtt_wg_peer_public_key: String,
    #[serde(default)]
    pub csqtt_wg_address: String,
    #[serde(default)]
    pub hosts_list_auto_update: bool,
    #[serde(default)]
    pub hosts_list_update_interval: String,
    /// Section IPv6 handling: `""` / `"auto"` / `"true"` / `"false"` (or `"1"` / `"0"`).
    #[serde(default)]
    pub ipv6_support: String,
    #[serde(default)]
    pub source_macs: Vec<String>,
    #[serde(default)]
    pub source_policies: Vec<String>,
    #[allow(dead_code)]
    #[serde(default, skip)]
    pub resolved_policy_macs: Vec<String>,
    #[allow(dead_code)]
    #[serde(default, skip)]
    pub unresolved_source_policies: Vec<String>,
    #[serde(default)]
    pub source_hostnames: Vec<String>,
    #[serde(default)]
    pub override_address: String,
    #[serde(default)]
    pub override_port: u16,
    #[serde(default)]
    pub udp_timeout: String,
    #[serde(default)]
    pub clash_modes: Vec<String>,
    #[serde(default)]
    pub dns_domains: Vec<String>,
    #[serde(default)]
    pub mode_overrides: Vec<SectionModeOverride>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrafficCondition {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, alias = "label")]
    pub name: String,
    /// `atomic`, `all`, `any`, or `not`
    #[serde(default, alias = "operator")]
    pub condition_type: String,
    #[serde(default, alias = "members")]
    pub children: Vec<String>,
    #[serde(default)]
    pub community_lists: Vec<String>,
    #[serde(default = "default_true")]
    pub community_subnets: bool,
    #[serde(default)]
    pub domains: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domains_raw: Option<String>,
    #[serde(default)]
    pub user_domains: Vec<String>,
    #[serde(default, alias = "excluded_domains")]
    pub exclude_domains: Vec<String>,
    #[serde(default, alias = "ip_cidrs")]
    pub user_subnets: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_subnets_raw: Option<String>,
    #[serde(default)]
    pub exclude_subnets: Vec<String>,
    #[serde(default)]
    pub asn_list: Vec<String>,
    #[serde(default)]
    pub remote_domain_lists: Vec<String>,
    #[serde(default)]
    pub remote_subnet_lists: Vec<String>,
    #[serde(default)]
    pub geoip_codes: Vec<String>,
    #[serde(default)]
    pub geoip_mode: String,
    #[serde(default)]
    pub geosite_codes: Vec<String>,
    #[serde(default)]
    pub client_ips: Vec<String>,
    #[serde(default)]
    pub exclude_client_ips: Vec<String>,
    #[serde(default)]
    pub ports: Vec<String>,
    #[serde(default)]
    pub source_ports: Vec<String>,
    #[serde(default)]
    pub exclude_ports: Vec<String>,
    #[serde(default)]
    pub l4_proto: String,
    #[serde(default)]
    pub protocol: Vec<String>,
    #[serde(default)]
    pub excluded_protocol: Vec<String>,
    #[serde(default)]
    pub dscp: Vec<String>,
    /// Optional `time_window` schedule (e.g. `22:00-08:00` or `mon,tue,wed,thu,fri 09:00-18:00`).
    #[serde(default)]
    pub time_window: String,
    #[serde(default)]
    pub expression: String,
    #[serde(default)]
    pub invert: bool,
    #[serde(default)]
    pub rule_set: Vec<String>,
    #[serde(default)]
    pub rule_set_with_subnets: Vec<String>,
    #[serde(default)]
    pub domain_ip_lists: Vec<String>,
    #[serde(default)]
    pub fully_routed_ips: Vec<String>,
    #[serde(default)]
    pub source_macs: Vec<String>,
    #[serde(default)]
    pub source_policies: Vec<String>,
    #[allow(dead_code)]
    #[serde(default, skip)]
    pub resolved_policy_macs: Vec<String>,
    #[allow(dead_code)]
    #[serde(default, skip)]
    pub unresolved_source_policies: Vec<String>,
    #[serde(default)]
    pub source_hostnames: Vec<String>,
    #[serde(default)]
    pub source_inbounds: Vec<String>,
    #[serde(default)]
    pub override_address: String,
    #[serde(default)]
    pub override_port: u16,
    #[serde(default)]
    pub udp_timeout: String,
    #[serde(default)]
    pub clash_modes: Vec<String>,
    #[serde(default)]
    pub use_inline_ruleset: bool,
}

impl TrafficCondition {
    /// Returns `true` when this condition combines other conditions (`all` / `any` / `not` /
    /// legacy `composite`, or has non-empty `children` / `expression`) rather than being a plain
    /// atomic predicate.
    pub fn is_composite(&self) -> bool {
        let ctype = self.condition_type.trim().to_ascii_lowercase();
        matches!(
            ctype.as_str(),
            "all" | "any" | "not" | "composite" | "and" | "or"
        ) || self.children.iter().any(|c| !c.trim().is_empty())
            || !self.expression.trim().is_empty()
    }

    /// Union of `source_macs` and `resolved_policy_macs`, normalized to lowercase and
    /// deduplicated (invalid/bogus entries dropped).
    #[allow(dead_code)]
    pub fn effective_source_macs(&self) -> Vec<String> {
        collect_normalized_lladdrs(
            self.source_macs
                .iter()
                .chain(self.resolved_policy_macs.iter()),
        )
    }

    /// Fail-closed: source policies were requested but none resolved to MACs, or some remain
    /// unresolved.
    #[allow(dead_code)]
    pub fn source_scope_failed_closed(&self) -> bool {
        !self.source_policies.is_empty()
            && (self.resolved_policy_macs.is_empty() || !self.unresolved_source_policies.is_empty())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ParsedProxyNode {
    pub tag: String,
    pub protocol: String,
    pub server: String,
    pub server_port: u16,
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub raw_uri: String,
    pub outbound_json: Value,
}

pub(super) fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

pub(super) fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

pub(super) fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

pub(super) fn is_false_bool(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AmneziaPremiumLocation {
    #[serde(default)]
    pub country_code: String,
    #[serde(default)]
    pub country_name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protocols: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AmneziaPremiumMeta {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub api_endpoint: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub service_type: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub subscription_status: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub end_date: String,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub expire_unix: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_device_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_device_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locations: Vec<AmneziaPremiumLocation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub active_countries: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_error: String,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub last_sync_unix: i64,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub rate_limited_until_unix: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OutboundSource {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub name: String,
    /// `subscription`, `proxy_links`, `amnezia_config`, `amnezia_premium`, `awg`, `wireguard`, `warp`, `warp_auto`, `fptn`,
    /// `openvpn`, `anytls`, `naive`, `mieru`, `snell`, `masque`, `openconnect`,
    /// `shadowtls`, `trusttunnel`, `tewfai`, `desync`, `zapret2`, `zapret`, `byedpi`,
    /// `tor`, `tailscale`, `interface`, `custom_json`, `mtproto`
    pub source_type: String,
    #[serde(default)]
    pub subscription_urls: Vec<String>,
    #[serde(default)]
    pub merged_subscription_ids: Vec<String>,
    #[serde(default)]
    pub subscription_update_interval: String,
    #[serde(default)]
    pub subscription_update_jitter: String,
    #[serde(default)]
    pub subscription_engine: String,
    #[serde(default)]
    pub subscription_insecure: bool,
    #[serde(default)]
    pub sub_title: String,
    #[serde(default)]
    pub sub_support_url: String,
    #[serde(default)]
    pub sub_web_page_url: String,
    #[serde(default)]
    pub sub_announce: String,
    #[serde(default)]
    pub proxy_links: Vec<String>,
    #[serde(default)]
    pub outbound_jsons: Vec<String>,
    #[serde(default)]
    pub custom_json: String,
    #[serde(default)]
    pub interface_name: String,

    /// Shared direct protocol endpoint fields
    #[serde(default)]
    pub server: String,
    #[serde(default)]
    pub server_port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub psk: String,
    #[serde(default)]
    pub uuid: String,
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub flow: String,
    #[serde(default)]
    pub transport: String,
    #[serde(default)]
    pub transport_path: String,
    #[serde(default)]
    pub transport_host: String,
    #[serde(default)]
    pub plugin: String,
    #[serde(default)]
    pub plugin_opts: String,
    #[serde(default)]
    pub kcp_header_type: String,
    #[serde(default)]
    pub kcp_seed: String,
    #[serde(default)]
    pub kcp_mtu: u16,
    #[serde(default)]
    pub kcp_tti: u16,
    #[serde(default)]
    pub kcp_uplink_capacity: u32,
    #[serde(default)]
    pub kcp_downlink_capacity: u32,
    #[serde(default)]
    pub kcp_congestion: bool,
    #[serde(default)]
    pub kcp_read_buffer_size: u16,
    #[serde(default)]
    pub kcp_write_buffer_size: u16,
    #[serde(default)]
    pub kcp_raw: bool,
    #[serde(default)]
    pub reality_public_key: String,
    #[serde(default)]
    pub reality_short_id: String,
    #[serde(default)]
    pub tcp_fast_open: bool,
    #[serde(default)]
    pub multiplex_enabled: bool,
    #[serde(default)]
    pub multiplex_protocol: String,
    #[serde(default)]
    pub multiplex_max_connections: u16,
    #[serde(default)]
    pub multiplex_padding: bool,
    #[serde(default)]
    pub sni: String,
    #[serde(default)]
    pub tls_sni: String,
    #[serde(default)]
    pub insecure: bool,
    #[serde(default)]
    pub tls_insecure: bool,

    /// Amnezia .conf
    #[serde(default)]
    pub amnezia_configs: Vec<String>,
    #[serde(default)]
    pub amnezia_conf_text: String,

    /// Native `tachyon-core` Desync settings (`adaptive`, `auto`, `tls_split`, `multisplit`, `disorder`, `fake_split`, `custom`).
    #[serde(default)]
    pub desync_preset: String,
    /// `auto_tune` is enabled only when `desync_preset` is `adaptive`/`auto` or explicitly requested.
    #[serde(default)]
    pub desync_auto_tune: bool,
    #[serde(default)]
    pub desync_fake_sni: String,
    #[serde(default)]
    pub desync_sni_pool: Vec<String>,
    #[serde(default)]
    pub desync_split_pos: String,
    #[serde(default, alias = "desync_fake_ttl")]
    pub desync_ttl: u8,
    #[serde(default)]
    pub desync_fooling: String,
    #[serde(default, alias = "desync_udp_fake")]
    pub desync_quic_fake: bool,
    #[serde(default)]
    pub desync_mode: String,
    #[serde(default)]
    pub desync_repeats: u8,
    #[serde(default)]
    pub desync_split_delay_ms: u16,
    #[serde(default)]
    pub desync_tlsrec_first: bool,
    #[serde(default)]
    pub desync_seqovl: u16,
    #[serde(default)]
    pub desync_syndata: bool,
    #[serde(default)]
    pub desync_wsize: u16,
    #[serde(default)]
    pub desync_ipfrag: bool,
    #[serde(default)]
    pub desync_udplen: u16,
    #[serde(default)]
    pub desync_udp_repeats: u8,
    #[serde(default)]
    pub desync_udp_fake_ttl: u8,
    #[serde(default)]
    pub desync_udp_fake_payload: String,
    #[serde(default)]
    pub desync_udp_out_range: String,
    #[serde(default)]
    pub desync_udp_keep_socket: String,
    #[serde(default)]
    pub desync_host_fake: bool,
    #[serde(default)]
    pub desync_wscale: Option<u8>,
    #[serde(default)]
    pub desync_fake_payload: String,
    #[serde(default)]
    pub desync_fake_tls: String,
    #[serde(default)]
    pub desync_opts: String,

    /// WireGuard / AmneziaWG client & UDP port hopping parameters.
    #[serde(default)]
    pub wg_endpoint: String,
    #[serde(default)]
    pub wg_private_key: String,
    #[serde(default)]
    pub wg_peer_public_key: String,
    #[serde(default)]
    pub wg_preshared_key: String,
    #[serde(default, deserialize_with = "deserialize_string_or_string_list")]
    pub wg_local_address: String,
    #[serde(default, alias = "awg_reserved")]
    pub wg_reserved: String,
    #[serde(default)]
    pub wg_mtu: u16,
    #[serde(default)]
    pub awg_version: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_keepalive: String,
    #[serde(default)]
    pub awg_jc: u16,
    #[serde(default)]
    pub awg_jmin: u16,
    #[serde(default)]
    pub awg_jmax: u16,
    #[serde(default)]
    pub awg_s1: u16,
    #[serde(default)]
    pub awg_s2: u16,
    #[serde(default)]
    pub awg_s3: u16,
    #[serde(default)]
    pub awg_s4: u16,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_h1: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_h2: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_h3: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_h4: String,
    #[serde(default)]
    pub awg_i1: String,
    #[serde(default)]
    pub awg_i2: String,
    #[serde(default)]
    pub awg_i3: String,
    #[serde(default)]
    pub awg_i4: String,
    #[serde(default)]
    pub awg_i5: String,
    #[serde(default)]
    pub awg_j1: String,
    #[serde(default)]
    pub awg_j2: String,
    #[serde(default)]
    pub awg_j3: String,
    #[serde(default)]
    pub awg_itime: u32,
    #[serde(default)]
    pub awg_header_protection_key: String,
    #[serde(default)]
    pub awg_content_padding_addition: String,
    #[serde(default)]
    pub awg_random_trailers: bool,
    #[serde(default)]
    pub awg_disable_cookies: bool,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_rekey_after_time: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_rekey_timeout: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_reject_after_time: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_keepalive_timeout: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_max_handshake_attempts: String,
    #[serde(default)]
    pub server_ports: Vec<String>,
    #[serde(default)]
    pub hop_interval: String,
    #[serde(default)]
    pub hop_interval_max: String,

    /// Cloudflare WARP / MASQUE parameters.
    #[serde(default)]
    pub warp_device_id: String,
    #[serde(default)]
    pub warp_access_token: String,
    #[serde(
        default,
        skip_serializing_if = "String::is_empty",
        deserialize_with = "deserialize_string_or_string_list"
    )]
    pub warp_local_address: String,
    #[serde(default)]
    pub warp_ipv4: String,
    #[serde(default)]
    pub warp_ipv6: String,
    #[serde(default)]
    pub warp_private_key: String,
    #[serde(default)]
    pub warp_peer_public_key: String,
    #[serde(default)]
    pub warp_server: String,
    #[serde(default)]
    pub warp_server_port: u16,
    #[serde(default)]
    pub warp_reserved: String,
    #[serde(default)]
    pub warp_mtu: u16,
    #[serde(default)]
    pub warp_fake_packets: String,
    #[serde(default)]
    pub warp_fake_packets_size: String,
    #[serde(default)]
    pub warp_fake_packets_delay: String,
    #[serde(default)]
    pub warp_fake_packets_mode: String,

    /// Managed WARP Auto pool & verification parameters.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub warp_auto_protocol: String,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub warp_auto_count: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warp_auto_interval_mins: Option<u32>,
    #[serde(default, skip_serializing_if = "is_false_bool")]
    pub warp_auto_replace_degraded: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub warp_auto_scanner: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_sni: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_u16_from_str_or_num"
    )]
    pub warp_auto_awg_jc: Option<u16>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_u16_from_str_or_num"
    )]
    pub warp_auto_awg_jmin: Option<u16>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_u16_from_str_or_num"
    )]
    pub warp_auto_awg_jmax: Option<u16>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_u16_from_str_or_num"
    )]
    pub warp_auto_awg_s1: Option<u16>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_u16_from_str_or_num"
    )]
    pub warp_auto_awg_s2: Option<u16>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_u16_from_str_or_num"
    )]
    pub warp_auto_awg_s3: Option<u16>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_u16_from_str_or_num"
    )]
    pub warp_auto_awg_s4: Option<u16>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_h1: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_h2: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_h3: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_h4: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_u16_from_str_or_num"
    )]
    pub warp_auto_awg_mtu: Option<u16>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_j1: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_j2: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_j3: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_i1: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_i2: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_i3: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_i4: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_non_empty_string"
    )]
    pub warp_auto_awg_i5: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_auto_custom_targets: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warp_auto_conservative: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_auto_pinned_slots: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_auto_include_colos: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_auto_exclude_colos: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_auto_include_colo_countries: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_auto_exclude_colo_countries: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_auto_include_exit_countries: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_auto_exclude_exit_countries: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub warp_auto_min_data_kb: u32,
    #[serde(default, skip_serializing_if = "is_false_bool")]
    pub warp_auto_check_youtube: bool,
    #[serde(default, skip_serializing_if = "is_false_bool")]
    pub warp_auto_check_discord: bool,
    #[serde(default, skip_serializing_if = "is_false_bool")]
    pub warp_auto_check_telegram: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub warp_auto_check_custom_url: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warp_auto_services: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub warp_auto_match_mode: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub warp_auto_resource_tier: String,

    /// FPTN
    #[serde(default)]
    pub fptn_access_token: String,
    #[serde(default)]
    pub fptn_sni: String,
    #[serde(default)]
    pub fptn_bypass_method: String,
    #[serde(default)]
    pub fptn_preferred_server: String,

    /// OpenVPN (15 fields)
    #[serde(default)]
    pub openvpn_proto: String,
    #[serde(default)]
    pub openvpn_cipher: String,
    #[serde(default)]
    pub openvpn_auth: String,
    #[serde(default)]
    pub openvpn_mtu: u16,
    #[serde(default)]
    pub openvpn_ca: String,
    #[serde(default)]
    pub openvpn_cert: String,
    #[serde(default)]
    pub openvpn_key: String,
    #[serde(default)]
    pub openvpn_tls_auth: String,
    #[serde(default)]
    pub openvpn_tls_crypt: String,
    #[serde(default)]
    pub openvpn_key_direction: String,
    #[serde(default)]
    pub openvpn_config: String,

    /// AnyTLS
    #[serde(default)]
    pub anytls_alpn: Vec<String>,
    #[serde(default)]
    pub anytls_idle_session_check_interval: String,
    #[serde(default)]
    pub anytls_idle_session_timeout: String,
    #[serde(default)]
    pub anytls_min_idle_session: u32,

    /// Snell
    #[serde(default)]
    pub snell_version: u8,
    #[serde(default)]
    pub snell_obfs: String,
    #[serde(default)]
    pub snell_obfs_host: String,
    #[serde(default)]
    pub snell_uot: bool,

    /// Mieru
    #[serde(default)]
    pub mieru_transport: String,
    #[serde(default)]
    pub mieru_multiplexing: String,
    #[serde(default)]
    pub mieru_handshake_mode: String,
    #[serde(default)]
    pub mieru_traffic_pattern: String,

    /// NaiveProxy
    #[serde(default)]
    pub naive_quic: bool,
    #[serde(default)]
    pub naive_quic_congestion_control: String,
    #[serde(default)]
    pub naive_insecure_concurrency: u32,
    #[serde(default)]
    pub naive_udp_over_tcp: bool,
    #[serde(default)]
    pub naive_extra_headers: String,

    /// MASQUE
    #[serde(default)]
    pub masque_vhttp: bool,
    #[serde(default)]
    pub masque_vhttp_mode: String,
    #[serde(default)]
    pub masque_profile: String,
    #[serde(default)]
    pub masque_private_key: String,
    #[serde(default)]
    pub masque_public_key: String,
    #[serde(default)]
    pub masque_local_address: String,
    #[serde(default)]
    pub masque_ipv6: String,
    #[serde(default)]
    pub masque_uri: String,
    #[serde(default)]
    pub masque_mtu: u16,
    #[serde(default)]
    pub masque_sni: String,
    #[serde(default)]
    pub masque_configs: Vec<String>,

    /// OpenConnect
    #[serde(default)]
    pub openconnect_protocol: String,
    #[serde(default)]
    pub openconnect_authgroup: String,
    #[serde(default)]
    pub openconnect_servercert: String,
    #[serde(default)]
    pub openconnect_no_dtls: bool,
    #[serde(default)]
    pub openconnect_hip_report: bool,
    /// OpenVPN / OpenConnect split-DNS corporate domains.
    #[serde(default)]
    pub vpn_dns_domains: Vec<String>,
    #[serde(default)]
    pub vpn_disable_default_resolvers: bool,

    /// ShadowTLS
    #[serde(default)]
    pub shadowtls_version: u8,

    /// TrustTunnel
    #[serde(default)]
    pub trusttunnel_quic: bool,
    #[serde(default)]
    pub trusttunnel_health_check: bool,

    /// TewFai
    #[serde(default)]
    pub tewfai_transport: String,
    #[serde(default)]
    pub tewfai_inner_cipher: String,
    #[serde(default)]
    pub tewfai_morph_profile: String,
    #[serde(default)]
    pub tewfai_desync_enabled: bool,

    /// CSQTT / WDTT v3
    #[serde(default)]
    pub csqtt_server: String,
    #[serde(default)]
    pub csqtt_server_port: u16,
    #[serde(default)]
    pub csqtt_password: String,
    #[serde(default)]
    pub csqtt_mode: String,
    #[serde(default)]
    pub csqtt_obfs: String,
    #[serde(default)]
    pub csqtt_raw_port: u16,
    #[serde(default)]
    pub csqtt_wg_port: u16,
    #[serde(default)]
    pub csqtt_local_port: u16,
    #[serde(default)]
    pub csqtt_hashes: Vec<String>,
    #[serde(default)]
    pub csqtt_workers: u16,
    #[serde(default)]
    pub csqtt_turn_transport: String,
    #[serde(default)]
    pub csqtt_turn_server: String,
    #[serde(default)]
    pub csqtt_turn_urls: Vec<String>,
    #[serde(default)]
    pub csqtt_turn_username: String,
    #[serde(default)]
    pub csqtt_turn_password: String,
    #[serde(default)]
    pub csqtt_vk_auth_mode: String,
    #[serde(default)]
    pub csqtt_vk_cookie: String,
    #[serde(default)]
    pub csqtt_vk_client_ids: Vec<String>,
    #[serde(default)]
    pub csqtt_mtu: u16,
    #[serde(default)]
    pub csqtt_device_id: String,
    #[serde(default)]
    pub csqtt_uri: String,
    #[serde(default)]
    pub csqtt_chunk1: bool,
    #[serde(default)]
    pub csqtt_wg_private_key: String,
    #[serde(default)]
    pub csqtt_wg_peer_public_key: String,
    #[serde(default)]
    pub csqtt_wg_address: String,

    /// Tor
    #[serde(default)]
    pub tor_socks_port: u16,
    #[serde(default)]
    pub tor_bridges: Vec<String>,

    /// MTProto `telegram-ws` / `kws` mode.
    #[serde(default)]
    pub mtproto_telegram_ws: bool,
    #[serde(default)]
    pub mtproto_ws_path: String,
    #[serde(default)]
    pub mtproto_ws_fallback: String,
    #[serde(default)]
    pub mtproto_ws_dc_ips: String,
    #[serde(default)]
    pub mtproto_transport: String,

    /// Tailscale native or embedded outbound config.
    #[serde(default)]
    pub tailscale_mode: String,
    #[serde(default)]
    pub tailscale_auth_key: String,
    #[serde(default)]
    pub tailscale_control_url: String,
    #[serde(default)]
    pub tailscale_hostname: String,
    #[serde(default, alias = "tailscale_exit_node")]
    pub tailscale_use_exit_node: String,
    #[serde(default)]
    pub tailscale_ephemeral: bool,
    #[serde(default)]
    pub tailscale_exit_node_allow_lan_access: bool,
    #[serde(default = "default_true")]
    pub tailscale_accept_routes: bool,
    #[serde(default)]
    pub tailscale_advertise_routes: Vec<String>,
    #[serde(default)]
    pub tailscale_advertise_exit_node: bool,
    #[serde(default = "default_true")]
    pub tailscale_accept_dns: bool,
    #[serde(default = "default_true")]
    pub tailscale_accept_default_resolvers: bool,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub tailscale_relay_server_port: String,
    #[serde(default)]
    pub tailscale_relay_server_static_endpoints: Vec<String>,
    #[serde(default)]
    pub tailscale_system_interface: bool,
    #[serde(default)]
    pub tailscale_system_interface_name: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub tailscale_system_interface_mtu: String,
    #[serde(default)]
    pub tailscale_udp_timeout: String,
    #[serde(default)]
    pub fail_policy: String,

    #[serde(default)]
    pub filter_allow_regex: String,
    #[serde(default)]
    pub filter_deny_regex: String,
    #[serde(default)]
    pub subscription_filter_include_keywords: Vec<String>,
    #[serde(default)]
    pub subscription_filter_exclude_keywords: Vec<String>,
    #[serde(default)]
    pub include_countries: Vec<String>,
    #[serde(default)]
    pub exclude_countries: Vec<String>,
    #[serde(default)]
    pub include_protocols: Vec<String>,
    #[serde(default)]
    pub exclude_protocols: Vec<String>,
    #[serde(default = "default_true")]
    pub subscription_update_enabled: bool,
    #[serde(default)]
    pub download_via_proxy_enabled: bool,
    #[serde(default)]
    pub download_via_proxy_section: String,
    #[serde(default)]
    pub download_via_proxy_strict: bool,
    #[serde(default = "default_true")]
    pub auto_user_agent: bool,
    #[serde(default)]
    pub user_agent: String,
    #[serde(default = "default_true")]
    pub auto_hwid: bool,
    #[serde(default)]
    pub hwid: String,
    #[serde(default)]
    pub custom_device_headers: bool,
    #[serde(default)]
    pub device_os: String,
    #[serde(default)]
    pub ver_os: String,
    #[serde(default)]
    pub device_model: String,
    #[serde(default)]
    pub device_locale: String,
    #[serde(default)]
    pub app_version: String,
    #[serde(default)]
    pub accept_language: String,
    #[serde(default)]
    pub sub_preferred_user_agent: String,
    #[serde(default)]
    pub show_dashboard_metadata: bool,
    #[serde(default = "default_true")]
    pub include_urltest_groups: bool,
    #[serde(default = "default_true")]
    pub hide_urltest_group_outbounds: bool,
    #[serde(default)]
    pub urltest_idle_timeout: String,
    #[serde(default)]
    pub hide_detour_outbounds: bool,
    #[serde(default)]
    pub tls_fingerprint: String,
    #[serde(default)]
    pub tls_fragment_mode: String,
    #[serde(default)]
    pub tcp_fragment_length: String,
    #[serde(default)]
    pub tcp_fragment_delay: String,
    #[serde(default)]
    pub outbound_detour_enabled: bool,
    #[serde(default)]
    pub outbound_detour_section: String,
    #[serde(default)]
    pub bind_interface: String,
    #[serde(default)]
    pub server_interfaces: Vec<String>,
    #[serde(default)]
    pub domain_resolver_enabled: bool,
    #[serde(default)]
    pub domain_resolver_dns_type: String,
    #[serde(default)]
    pub domain_resolver_dns_server: String,
    #[serde(default)]
    pub prefix_nodes: bool,
    #[serde(default)]
    pub node_prefix: String,
    #[serde(default)]
    pub node_prefix_bg: String,
    #[serde(default)]
    pub node_prefix_color: String,
    #[serde(default)]
    pub nfqws2_opt: String,
    #[serde(default)]
    pub nfqws_opt: String,
    #[serde(default)]
    pub byedpi_cmd_opts: String,
    #[serde(default)]
    pub sub_upload_bytes: u64,
    #[serde(default)]
    pub sub_download_bytes: u64,
    #[serde(default)]
    pub sub_total_bytes: u64,
    #[serde(default)]
    pub sub_expire_unix: i64,
    #[serde(default)]
    pub sub_last_error: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sub_guard_status: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sub_guard_reason: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sub_impacted_sections: Vec<String>,
    #[serde(default)]
    pub cached_nodes: Vec<ParsedProxyNode>,
    #[serde(default)]
    pub last_updated_unix: i64,
    #[serde(default)]
    pub hidden: bool,

    /// Amnezia Premium Gateway subscription parameters & device credentials.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub amnezia_premium_key: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub amnezia_premium_endpoint: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub amnezia_premium_public_key: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub amnezia_premium_protocol: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub amnezia_premium_countries: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub amnezia_device_uuid: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub amnezia_wg_privkey: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub amnezia_xray_uuid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amnezia_premium_meta: Option<Box<AmneziaPremiumMeta>>,
}

pub(crate) fn subscription_fetch_settings_changed(
    prev: &OutboundSource,
    cur: &OutboundSource,
) -> bool {
    fn norm_urls(src: &OutboundSource) -> impl Iterator<Item = &str> {
        src.subscription_urls
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
    }
    norm_urls(prev).ne(norm_urls(cur))
        || prev.subscription_insecure != cur.subscription_insecure
        || prev.download_via_proxy_enabled != cur.download_via_proxy_enabled
        || prev.download_via_proxy_section.trim() != cur.download_via_proxy_section.trim()
        || prev.download_via_proxy_strict != cur.download_via_proxy_strict
        || prev.auto_user_agent != cur.auto_user_agent
        || prev.user_agent.trim() != cur.user_agent.trim()
        || prev.auto_hwid != cur.auto_hwid
        || prev.hwid.trim() != cur.hwid.trim()
        || prev.custom_device_headers != cur.custom_device_headers
        || prev.device_os.trim() != cur.device_os.trim()
        || prev.ver_os.trim() != cur.ver_os.trim()
        || prev.device_model.trim() != cur.device_model.trim()
        || prev.device_locale.trim() != cur.device_locale.trim()
        || prev.app_version.trim() != cur.app_version.trim()
        || prev.accept_language.trim() != cur.accept_language.trim()
        || prev.amnezia_premium_protocol.trim() != cur.amnezia_premium_protocol.trim()
        || prev.amnezia_premium_countries != cur.amnezia_premium_countries
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PriorityLevelConfig {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub direct: bool,
    /// `include`, `exclude`, `mixed`, or `all_remaining`
    #[serde(default)]
    pub filter_mode: String,
    #[serde(default)]
    pub include_countries: Vec<String>,
    #[serde(default)]
    pub exclude_countries: Vec<String>,
    #[serde(default)]
    pub include_servers: Vec<String>,
    #[serde(default)]
    pub exclude_servers: Vec<String>,
    #[serde(default)]
    pub include_regex: String,
    #[serde(default)]
    pub exclude_regex: String,
}

pub(super) fn default_balancer_interrupt_exist_connections(
    balancer_type: &str,
    mode: &str,
) -> bool {
    let btype = balancer_type.trim();
    if btype.eq_ignore_ascii_case("urltest") {
        let bmode = mode.trim().to_ascii_lowercase();
        !matches!(
            bmode.as_str(),
            "stability"
                | "sticky"
                | "least_load"
                | "weighted"
                | "hedged"
                | "throughput"
                | "round_robin"
        )
    } else {
        true
    }
}

/// Policy-only balancer configuration.
/// Per architectural invariant, candidate outbounds/subscriptions/groups are NEVER stored in the
/// balancer itself — they are always resolved from the `RoutingSection` referencing this balancer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BalancerConfig {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, alias = "label")]
    pub name: String,
    /// `urltest` or `priority`
    #[serde(default)]
    pub balancer_type: String,
    /// `least_test`, `stability`, `sticky`, `round_robin`, `least_load`, `weighted`, `passive`, `priority`, `hedged`, `throughput`, `quota`, `failover`
    #[serde(default)]
    pub mode: String,
    #[serde(default = "default_latency_url", alias = "probe_url")]
    pub testing_url: String,
    #[serde(default)]
    pub testing_urls: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "deserialize_expected_status_by_url"
    )]
    pub expected_status_by_url: BTreeMap<String, Vec<u16>>,
    #[serde(default)]
    pub multi_url_strategy: String,
    /// Probe interval in seconds (default 180).
    #[serde(default, alias = "interval_secs")]
    pub check_interval: u32,
    #[serde(default)]
    pub check_interval_jitter: u32,
    #[serde(default)]
    pub urltest_active_check_interval: String,
    #[serde(default)]
    pub idle_timeout: String,
    /// Latency tolerance in ms (default 50 when omitted).
    #[serde(default = "default_balancer_tolerance", alias = "tolerance_ms")]
    pub tolerance: u32,
    #[serde(default, alias = "sticky_hash_field")]
    pub sticky_hash: String,
    #[serde(default)]
    pub quota_mib: u64,
    #[serde(default)]
    pub fallback_section: String,
    #[serde(default)]
    pub balancer_pool: Vec<String>,
    #[serde(default = "default_true")]
    pub passive_check: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_bool_from_str_or_bool"
    )]
    pub early_abort: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_u32_from_str_or_num")]
    pub early_abort_threshold: u32,
    #[serde(default)]
    pub early_abort_quarantine: String,
    #[serde(default)]
    pub interrupt_exist_connections: bool,
    #[serde(default, deserialize_with = "deserialize_bool_from_str_or_bool")]
    pub exclude_nested_balancers: bool,
    #[serde(default)]
    pub health_urls: Vec<String>,
    #[serde(default)]
    pub active_check_interval: String,
    #[serde(default)]
    pub check_timeout: String,
    #[serde(default)]
    pub recovery_check_interval: String,
    #[serde(default)]
    pub pick_fastest: bool,
    #[serde(default)]
    pub switch_to_faster_same_priority: bool,
    #[serde(default)]
    pub fastest_check_interval: String,
    #[serde(default)]
    pub outbound_group_levels: Vec<String>,
    #[serde(default)]
    pub priority_levels: Vec<PriorityLevelConfig>,
    #[serde(default)]
    pub filter_mode: String,
    #[serde(
        default = "default_true",
        deserialize_with = "deserialize_bool_from_str_or_bool"
    )]
    pub detect_server_country: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detect_server_country_mode: String,
    #[serde(default)]
    pub pin_dashboard: bool,
    #[serde(default)]
    pub include_proxy_parameters: bool,
    #[serde(default)]
    pub exclude_proxy_parameters: bool,
    #[serde(default)]
    pub include_prefixes: Vec<String>,
    #[serde(default)]
    pub include_country_flags: Vec<String>,
    #[serde(default)]
    pub include_servers: Vec<String>,
    #[serde(default)]
    pub include_regex: Vec<String>,
    #[serde(default)]
    pub include_name_regex: String,
    #[serde(default)]
    pub include_protocols: Vec<String>,
    #[serde(default)]
    pub include_transports: Vec<String>,
    #[serde(default)]
    pub include_security_types: Vec<String>,
    #[serde(default)]
    pub include_ports: Vec<String>,
    #[serde(default)]
    pub exclude_prefixes: Vec<String>,
    #[serde(default)]
    pub exclude_country_flags: Vec<String>,
    #[serde(default)]
    pub exclude_servers: Vec<String>,
    #[serde(default)]
    pub exclude_regex: Vec<String>,
    #[serde(default)]
    pub exclude_name_regex: String,
    #[serde(default)]
    pub exclude_protocols: Vec<String>,
    #[serde(default)]
    pub exclude_transports: Vec<String>,
    #[serde(default)]
    pub exclude_security_types: Vec<String>,
    #[serde(default)]
    pub exclude_ports: Vec<String>,
}

impl BalancerConfig {
    pub fn effective_detect_server_country(&self) -> String {
        if !self.detect_server_country {
            "none".to_string()
        } else {
            self.detect_server_country_mode.trim().to_string()
        }
    }
}

impl Default for BalancerConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            enabled: false,
            name: String::new(),
            balancer_type: String::new(),
            mode: String::new(),
            testing_url: String::new(),
            testing_urls: Vec::new(),
            expected_status_by_url: BTreeMap::new(),
            multi_url_strategy: String::new(),
            check_interval: 0,
            check_interval_jitter: 0,
            urltest_active_check_interval: String::new(),
            idle_timeout: String::new(),
            tolerance: default_balancer_tolerance(),
            sticky_hash: String::new(),
            quota_mib: 0,
            fallback_section: String::new(),
            balancer_pool: Vec::new(),
            passive_check: true,
            early_abort: None,
            early_abort_threshold: 0,
            early_abort_quarantine: String::new(),
            interrupt_exist_connections: false,
            exclude_nested_balancers: false,
            health_urls: Vec::new(),
            active_check_interval: String::new(),
            check_timeout: String::new(),
            recovery_check_interval: String::new(),
            pick_fastest: false,
            switch_to_faster_same_priority: false,
            fastest_check_interval: String::new(),
            outbound_group_levels: Vec::new(),
            priority_levels: Vec::new(),
            filter_mode: String::new(),
            detect_server_country: true,
            detect_server_country_mode: String::new(),
            pin_dashboard: false,
            include_proxy_parameters: false,
            exclude_proxy_parameters: false,
            include_prefixes: Vec::new(),
            include_country_flags: Vec::new(),
            include_servers: Vec::new(),
            include_regex: Vec::new(),
            include_name_regex: String::new(),
            include_protocols: Vec::new(),
            include_transports: Vec::new(),
            include_security_types: Vec::new(),
            include_ports: Vec::new(),
            exclude_prefixes: Vec::new(),
            exclude_country_flags: Vec::new(),
            exclude_servers: Vec::new(),
            exclude_regex: Vec::new(),
            exclude_name_regex: String::new(),
            exclude_protocols: Vec::new(),
            exclude_transports: Vec::new(),
            exclude_security_types: Vec::new(),
            exclude_ports: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboundGroup {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, alias = "display_name")]
    pub name: String,
    #[serde(default)]
    pub primary_refs: Vec<String>,
    #[serde(default)]
    pub backup_refs: Vec<String>,
    /// `block`, `direct`, or `last_alive`
    #[serde(default)]
    pub fail_policy: String,
    /// Outbound group filter modal fields (22 fields)
    #[serde(default)]
    pub source_refs: Vec<String>,
    #[serde(default)]
    pub filter_mode: String,
    #[serde(
        default = "default_true",
        deserialize_with = "deserialize_bool_from_str_or_bool"
    )]
    pub detect_server_country: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detect_server_country_mode: String,
    #[serde(default)]
    pub include_proxy_parameters: bool,
    #[serde(default)]
    pub exclude_proxy_parameters: bool,
    #[serde(default)]
    pub include_prefixes: Vec<String>,
    #[serde(default)]
    pub include_country_flags: Vec<String>,
    #[serde(default)]
    pub include_servers: Vec<String>,
    #[serde(default)]
    pub include_regex: Vec<String>,
    #[serde(default)]
    pub include_name_regex: String,
    #[serde(default)]
    pub include_protocols: Vec<String>,
    #[serde(default)]
    pub include_transports: Vec<String>,
    #[serde(default)]
    pub include_security_types: Vec<String>,
    #[serde(default)]
    pub include_ports: Vec<String>,
    #[serde(default)]
    pub exclude_prefixes: Vec<String>,
    #[serde(default)]
    pub exclude_country_flags: Vec<String>,
    #[serde(default)]
    pub exclude_servers: Vec<String>,
    #[serde(default)]
    pub exclude_regex: Vec<String>,
    #[serde(default)]
    pub exclude_name_regex: String,
    #[serde(default)]
    pub exclude_protocols: Vec<String>,
    #[serde(default)]
    pub exclude_transports: Vec<String>,
    #[serde(default)]
    pub exclude_security_types: Vec<String>,
    #[serde(default)]
    pub exclude_ports: Vec<String>,
}

impl OutboundGroup {
    pub fn effective_detect_server_country(&self) -> String {
        if !self.detect_server_country {
            "none".to_string()
        } else {
            self.detect_server_country_mode.trim().to_string()
        }
    }
}

impl Default for OutboundGroup {
    fn default() -> Self {
        Self {
            id: String::new(),
            enabled: false,
            name: String::new(),
            primary_refs: Vec::new(),
            backup_refs: Vec::new(),
            fail_policy: String::new(),
            source_refs: Vec::new(),
            filter_mode: String::new(),
            detect_server_country: true,
            detect_server_country_mode: String::new(),
            include_proxy_parameters: false,
            exclude_proxy_parameters: false,
            include_prefixes: Vec::new(),
            include_country_flags: Vec::new(),
            include_servers: Vec::new(),
            include_regex: Vec::new(),
            include_name_regex: String::new(),
            include_protocols: Vec::new(),
            include_transports: Vec::new(),
            include_security_types: Vec::new(),
            include_ports: Vec::new(),
            exclude_prefixes: Vec::new(),
            exclude_country_flags: Vec::new(),
            exclude_servers: Vec::new(),
            exclude_regex: Vec::new(),
            exclude_name_regex: String::new(),
            exclude_protocols: Vec::new(),
            exclude_transports: Vec::new(),
            exclude_security_types: Vec::new(),
            exclude_ports: Vec::new(),
        }
    }
}

#[cfg(feature = "server-inbounds")]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InboundClient {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub uuid: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub flow: String,
    #[serde(default)]
    pub sub_id: String,
    #[serde(default)]
    pub up: u64,
    #[serde(default)]
    pub down: u64,
    #[serde(default)]
    pub total_limit_bytes: u64,
    #[serde(default)]
    pub expiry_time: i64,
    #[serde(default)]
    pub ip_limit: u32,
    #[serde(default)]
    pub wg_public_key: String,
    #[serde(default)]
    pub wg_private_key: String,
    #[serde(default)]
    pub wg_client_ip: String,
}

#[cfg(feature = "server-inbounds")]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InboundServer {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, alias = "name")]
    pub label: String,
    #[serde(default, alias = "server_country")]
    pub country: String,
    /// `vless`, `vmess`, `shadowsocks`, `trojan`, `hysteria2`, `tuic`, `anytls`, `shadowtls`,
    /// `naive`, `mieru`, `snell`, `tewfai`, `masque`, `trusttunnel`, `mtproto`, `openconnect`,
    /// `fptn`, `wireguard`, `awg`, `tailscale`, `mixed`, `socks`, `http`, `json_inbound`
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub listen: String,
    #[serde(default)]
    pub listen_port: u16,
    #[serde(default, alias = "port_range")]
    pub listen_port_range: String,
    #[serde(default)]
    pub public_host: String,
    #[serde(default, alias = "external_port")]
    pub public_port: u16,
    #[serde(default = "default_true")]
    pub open_firewall_port: bool,
    #[serde(default, alias = "reverse_proxy")]
    pub behind_reverse_proxy: bool,
    /// `rules`, `direct`, or `section`
    #[serde(default)]
    pub routing_mode: String,
    #[serde(default)]
    pub routing_section: String,
    #[serde(default)]
    pub security: String,
    #[serde(default, alias = "client_uuid")]
    pub server_uuid: String,
    #[serde(default)]
    pub server_username: String,
    #[serde(default, alias = "server_password")]
    pub password: String,
    #[serde(default, alias = "ss_method", alias = "shadowsocks_method")]
    pub method: String,
    #[serde(default)]
    pub vmess_alter_id: u16,
    #[serde(default)]
    pub socks_auth_enabled: bool,
    #[serde(default)]
    pub vless_flow: String,
    #[serde(default, alias = "tls_domain")]
    pub tls_server_name: String,
    #[serde(default)]
    pub tls_certificate_path: String,
    #[serde(default)]
    pub tls_key_path: String,
    #[serde(default)]
    pub tls_alpn: Vec<String>,
    #[serde(default)]
    pub client_fingerprint: String,
    #[serde(default, alias = "reality_sni")]
    pub reality_handshake_server: String,
    #[serde(default)]
    pub reality_handshake_server_port: u16,
    #[serde(default)]
    pub reality_private_key: String,
    #[serde(default)]
    pub reality_public_key: String,
    #[serde(default)]
    pub reality_short_id: String,
    #[serde(default)]
    pub reality_max_time_difference: String,
    #[serde(default)]
    pub transport: String,
    #[serde(default)]
    pub transport_path: String,
    #[serde(default)]
    pub transport_host: String,
    #[serde(default)]
    pub transport_xhttp_mode: String,
    #[serde(default)]
    pub transport_hosts: Vec<String>,
    #[serde(default)]
    pub transport_service_name: String,
    #[serde(default)]
    pub plugin: String,
    #[serde(default)]
    pub plugin_opts: String,
    #[serde(default)]
    pub kcp_header_type: String,
    #[serde(default)]
    pub kcp_seed: String,
    #[serde(default)]
    pub kcp_mtu: u16,
    #[serde(default)]
    pub kcp_tti: u16,
    #[serde(default)]
    pub kcp_uplink_capacity: u32,
    #[serde(default)]
    pub kcp_downlink_capacity: u32,
    #[serde(default)]
    pub kcp_congestion: bool,
    #[serde(default)]
    pub kcp_read_buffer_size: u16,
    #[serde(default)]
    pub kcp_write_buffer_size: u16,
    #[serde(default)]
    pub kcp_raw: bool,

    // Protocol-specific fields (TewFai, Hysteria2, TUIC, AnyTLS, ShadowTLS, Mieru, TrustTunnel, MASQUE, OpenConnect, MTProto, AmneziaWG, Tailscale)
    #[serde(default)]
    pub anytls_padding_scheme: String,
    #[serde(default)]
    pub tewfai_uuid: String,
    #[serde(default)]
    pub tewfai_password: String,
    #[serde(default)]
    pub tewfai_inbound_transport: String,
    #[serde(default)]
    pub tewfai_inner_cipher: String,
    #[serde(default)]
    pub tewfai_shaper_profile: String,
    #[serde(default)]
    pub tewfai_morph_profile: String,
    #[serde(default)]
    pub tewfai_pqc_enabled: bool,
    #[serde(default)]
    pub tewfai_handover_enabled: bool,
    #[serde(default)]
    pub tewfai_fec_enabled: bool,
    #[serde(default)]
    pub tewfai_shaper_enabled: bool,
    #[serde(default)]
    pub tewfai_mtu: u16,
    #[serde(default)]
    pub tewfai_max_streams: u32,
    #[serde(default)]
    pub wdtt_mode: String,
    #[serde(default)]
    pub wdtt_obfs: String,
    #[serde(default)]
    pub wdtt_raw_port: u16,
    #[serde(default)]
    pub wdtt_network: String,
    #[serde(default)]
    pub wdtt_ipv4_pool: String,
    #[serde(default)]
    pub wdtt_raw_ipv4_pool: String,
    #[serde(default)]
    pub wdtt_client_dns: String,
    #[serde(default)]
    pub wdtt_mtu: u16,
    #[serde(default)]
    pub hysteria2_obfs_type: String,
    #[serde(default)]
    pub hysteria2_obfs_password: String,
    #[serde(default)]
    pub hysteria2_up_mbps: u64,
    #[serde(default)]
    pub hysteria2_down_mbps: u64,
    #[serde(default)]
    pub tuic_congestion_control: String,
    #[serde(default)]
    pub shadowtls_handshake_server: String,
    #[serde(default)]
    pub shadowtls_handshake_server_port: u16,
    #[serde(default)]
    pub shadowtls_version: u8,
    #[serde(default)]
    pub shadowtls_detour: String,
    #[serde(default)]
    pub mieru_transport: String,
    #[serde(default)]
    pub trusttunnel_quic: bool,
    #[serde(default)]
    pub masque_ipv4_pool: String,
    #[serde(default)]
    pub masque_ipv6_pool: String,
    #[serde(default)]
    pub masque_mtu: u16,
    #[serde(default)]
    pub openconnect_cookie: String,
    #[serde(default)]
    pub openconnect_flavor: String,
    #[serde(default)]
    pub openconnect_user_agent: String,
    #[serde(default)]
    pub openconnect_local_hostname: String,
    #[serde(default)]
    pub openconnect_urlpath: String,
    #[serde(default)]
    pub openconnect_address: String,
    #[serde(default)]
    pub openconnect_mtu: u16,
    #[serde(default)]
    pub openconnect_ip: bool,
    #[serde(default)]
    pub openconnect_esp: bool,
    #[serde(default)]
    pub openconnect_dtls: bool,
    #[serde(default)]
    pub mtproto_secret: String,
    #[serde(default, alias = "adtag")]
    pub mtproto_adtag: String,
    #[serde(default)]
    pub mtproto_faketls: String,
    #[serde(default)]
    pub mtproto_telegram_ws: bool,
    #[serde(default)]
    pub mtproto_padding: bool,
    #[serde(default)]
    pub mtproto_concurrency: u32,
    #[serde(default)]
    pub mtproto_domain_fronting_port: u16,
    #[serde(default)]
    pub mtproto_domain_fronting_ip: String,
    #[serde(default)]
    pub mtproto_domain_fronting_proxy_protocol: bool,
    #[serde(default)]
    pub mtproto_prefer_ip: String,
    #[serde(default)]
    pub mtproto_auto_update: bool,
    #[serde(default)]
    pub mtproto_allow_fallback_on_unknown_dc: bool,
    #[serde(default)]
    pub mtproto_tolerate_time_skewness: bool,
    #[serde(default)]
    pub mtproto_idle_timeout: String,
    #[serde(default)]
    pub mtproto_handshake_timeout: String,
    #[serde(default)]
    pub awg_version: String,
    #[serde(default)]
    pub awg_mtu: u16,
    #[serde(default)]
    pub awg_local_address: String,
    #[serde(default)]
    pub awg_client_address: String,
    #[serde(default)]
    pub awg_dns: String,
    #[serde(default)]
    pub awg_jc: u16,
    #[serde(default)]
    pub awg_jmin: u16,
    #[serde(default)]
    pub awg_jmax: u16,
    #[serde(default)]
    pub awg_s1: u16,
    #[serde(default)]
    pub awg_s2: u16,
    #[serde(default)]
    pub awg_s3: u16,
    #[serde(default)]
    pub awg_s4: u16,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_h1: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_h2: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_h3: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_h4: String,
    #[serde(default)]
    pub awg_i1: String,
    #[serde(default)]
    pub awg_i2: String,
    #[serde(default)]
    pub awg_i3: String,
    #[serde(default)]
    pub awg_i4: String,
    #[serde(default)]
    pub awg_i5: String,
    #[serde(default)]
    pub awg_j1: String,
    #[serde(default)]
    pub awg_j2: String,
    #[serde(default)]
    pub awg_j3: String,
    #[serde(default)]
    pub awg_itime: u32,
    #[serde(default)]
    pub awg_header_protection_key: String,
    #[serde(default)]
    pub awg_content_padding_addition: String,
    #[serde(default)]
    pub awg_random_trailers: bool,
    #[serde(default)]
    pub awg_disable_cookies: bool,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_rekey_after_time: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_rekey_timeout: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_reject_after_time: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_keepalive_timeout: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub awg_max_handshake_attempts: String,
    #[serde(default)]
    pub awg_keepalive: u16,
    #[serde(default)]
    pub awg_private_key: String,
    #[serde(default)]
    pub awg_server_public_key: String,
    #[serde(default)]
    pub awg_client_private_key: String,
    #[serde(default)]
    pub awg_peer_public_key: String,
    #[serde(default)]
    pub awg_preshared_key: String,
    #[serde(default)]
    pub tailscale_auth_key: String,
    #[serde(default)]
    pub tailscale_control_url: String,
    #[serde(default)]
    pub tailscale_hostname: String,
    #[serde(default)]
    pub tailscale_advertise_exit_node: bool,
    #[serde(default)]
    pub tailscale_advertise_routes: Vec<String>,
    #[serde(default)]
    pub tailscale_accept_routes: bool,
    #[serde(default)]
    pub tailscale_mode: String,
    #[serde(default)]
    pub tailscale_auto_firewall: bool,
    #[serde(default)]
    pub tailscale_masquerade: bool,
    #[serde(default, alias = "tailscale_exit_node")]
    pub tailscale_use_exit_node: String,
    #[serde(default)]
    pub tailscale_ephemeral: bool,
    #[serde(default)]
    pub tailscale_exit_node_allow_lan_access: bool,
    #[serde(default = "default_true")]
    pub tailscale_accept_dns: bool,
    #[serde(default = "default_true")]
    pub tailscale_accept_default_resolvers: bool,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub tailscale_relay_server_port: String,
    #[serde(default)]
    pub tailscale_relay_server_static_endpoints: Vec<String>,
    #[serde(default)]
    pub tailscale_system_interface: bool,
    #[serde(default)]
    pub tailscale_system_interface_name: String,
    #[serde(default, deserialize_with = "deserialize_string_or_number")]
    pub tailscale_system_interface_mtu: String,
    #[serde(default)]
    pub tailscale_udp_timeout: String,
    #[serde(default)]
    pub isolate_lan_for_users: bool,
    #[serde(default)]
    pub isolated_users: Vec<String>,
    #[serde(default)]
    pub isolated_subnets: Vec<String>,
    #[serde(default)]
    pub clients_managed: bool,
    #[serde(default)]
    pub clients: Vec<InboundClient>,
    #[serde(default)]
    pub inbound_json: String,
}

#[cfg(feature = "parental")]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ParentalProfile {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, alias = "name")]
    pub label: String,
    #[serde(default)]
    pub avatar: String,
    #[serde(default, alias = "device_macs", alias = "device_ip")]
    pub device_ips: Vec<String>,
    #[serde(default)]
    pub safe_search: bool,
    #[serde(default)]
    pub block_doh: bool,
    #[serde(default)]
    pub daily_quota_minutes: u32,
    #[serde(default)]
    pub used_minutes_today: u32,
    #[serde(default)]
    pub paused_until_unix: i64,
    #[serde(default)]
    pub blocked_categories: Vec<String>,
    #[serde(default, alias = "custom_blocked_domains")]
    pub blocked_domains: Vec<String>,
    #[serde(default, alias = "schedule_window")]
    pub schedule_ref: String,
    #[serde(default)]
    pub notify: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeviceMeta {
    #[serde(default)]
    pub ip: String,
    #[serde(default)]
    pub mac: String,
    #[serde(default)]
    pub custom_name: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub static_lease: bool,
    #[serde(default)]
    pub limit_up_bps: u64,
    #[serde(default)]
    pub limit_down_bps: u64,
    #[serde(default)]
    pub qos_profile: String,
    #[serde(default)]
    pub qos_base_profile: String,
    #[serde(default)]
    pub qos_boost_until: i64,
    #[serde(default)]
    pub qos_boost_duration_mins: u32,
}

#[cfg(feature = "parental")]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScheduleRule {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, alias = "name")]
    pub label: String,
    #[serde(default, alias = "profile")]
    pub profile_refs: Vec<String>,
    #[serde(default, alias = "device_ip")]
    pub device_ips: Vec<String>,
    #[serde(default, alias = "target_id")]
    pub target: String,
    #[serde(default)]
    pub sections: Vec<String>,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub time_mode: String,
    #[serde(default)]
    pub start_time: String,
    #[serde(default)]
    pub end_time: String,
    #[serde(default)]
    pub days: Vec<String>,
    #[serde(default)]
    pub daily_quota_minutes: u32,
    #[serde(default)]
    pub blocked_domains: Vec<String>,
    #[serde(default)]
    pub blocked_categories: Vec<String>,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub dns_level: String,
    #[serde(default)]
    pub notify: bool,
}

#[cfg(feature = "parental")]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuestModeConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub guest_devices: Vec<String>,
    #[serde(default)]
    pub trusted_devices: Vec<String>,
    #[serde(default = "default_true")]
    pub isolate_lan: bool,
    #[serde(default = "default_true")]
    pub block_router_admin: bool,
    #[serde(default = "default_true")]
    pub allow_proxy: bool,
    #[serde(default)]
    pub daily_time_limit: u32,
    #[serde(default)]
    pub daily_traffic_limit: u64,
    #[serde(default)]
    pub bandwidth_limit_mbps: u32,
    #[serde(default)]
    pub allowed_ports: Vec<u16>,
    #[serde(default)]
    pub allowed_domains: Vec<String>,
    #[serde(default)]
    pub landing_url: String,
    #[serde(default)]
    pub start_time: String,
    #[serde(default)]
    pub end_time: String,
    #[serde(default)]
    pub days: Vec<String>,
    #[serde(default)]
    pub notify: bool,
}

#[cfg(feature = "parental")]
impl Default for GuestModeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: "selected".to_string(),
            guest_devices: Vec::new(),
            trusted_devices: Vec::new(),
            isolate_lan: true,
            block_router_admin: true,
            allow_proxy: true,
            daily_time_limit: 0,
            daily_traffic_limit: 0,
            bandwidth_limit_mbps: 0,
            allowed_ports: Vec::new(),
            allowed_domains: Vec::new(),
            landing_url: String::new(),
            start_time: String::new(),
            end_time: String::new(),
            days: Vec::new(),
            notify: false,
        }
    }
}

#[cfg(feature = "tg-bot")]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ManagedRouter {
    pub id: String,
    pub name: String,
    pub url: String,
    pub api_token: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[cfg(feature = "tg-bot")]
pub(super) fn default_daily_report_hour() -> u8 {
    9
}

#[cfg(feature = "tg-bot")]
pub(super) fn default_alert_cooldown_secs() -> u32 {
    300
}

#[cfg(feature = "tg-bot")]
pub(crate) fn dedup_admin_ids(ids: impl IntoIterator<Item = i64>) -> Vec<i64> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for id in ids {
        if id != 0 && seen.insert(id) {
            out.push(id);
        }
    }
    out
}

#[cfg(feature = "tg-bot")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TgBotConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub bot_token: String,
    #[serde(default, alias = "allowed_chat_ids", alias = "admin_id")]
    pub admin_ids: Vec<i64>,
    #[serde(default)]
    pub router_name: String,
    #[serde(default, alias = "polling_interval")]
    pub poll_interval: u32,
    #[serde(
        default = "default_true",
        alias = "notify_on_core_restart",
        alias = "notify_core_crash"
    )]
    pub notify_crash: bool,
    #[serde(default = "default_true")]
    pub notify_restart: bool,
    #[serde(
        default = "default_true",
        alias = "notify_on_wan_drop",
        alias = "notify_wan_failover"
    )]
    pub notify_server_switch: bool,
    #[serde(default = "default_true")]
    pub notify_subscription: bool,
    #[serde(default = "default_true")]
    pub notify_dns_leak: bool,
    #[serde(default)]
    pub notify_cert: bool,
    #[serde(default)]
    pub notify_auto_update: bool,
    #[serde(default = "default_true")]
    pub notify_honeypot: bool,
    #[serde(default = "default_true")]
    pub notify_parental: bool,
    #[serde(default = "default_true")]
    pub notify_smart_detect: bool,
    #[serde(default = "default_true")]
    pub notify_failover: bool,
    #[serde(default = "default_true")]
    pub notify_wan: bool,
    #[serde(default = "default_true")]
    pub notify_update_available: bool,
    #[serde(default = "default_true")]
    pub notify_route_alert: bool,
    #[serde(default = "default_true")]
    pub notify_fleet: bool,
    #[serde(default)]
    pub bot_proxy_section: String,
    #[serde(default = "default_true")]
    pub bot_direct_fallback: bool,
    #[serde(default)]
    pub fallback_socks: String,
    #[serde(default)]
    pub daily_report_enabled: bool,
    #[serde(default = "default_daily_report_hour")]
    pub daily_report_hour: u8,
    #[serde(default = "default_alert_cooldown_secs")]
    pub alert_cooldown_secs: u32,
    #[serde(default = "default_true")]
    pub quiet_hours_critical_bypass: bool,
    #[serde(default)]
    pub language: String,
    /// Status markers in bot messages: "" / "text" = `[OK]`, `[!]`, `[ON]`;
    /// "emoji" = ✅, ⚠️, 🟢. See `tg_bot::markers`.
    #[serde(default)]
    pub marker_style: String,
    #[serde(default)]
    pub quiet_hours_enabled: bool,
    #[serde(default = "default_quiet_start")]
    pub quiet_hours_start: String,
    #[serde(default = "default_quiet_end")]
    pub quiet_hours_end: String,
    #[serde(default)]
    pub webhook_secret: String,
    #[serde(default)]
    pub managed_routers: Vec<ManagedRouter>,
}

#[cfg(feature = "tg-bot")]
impl Default for TgBotConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bot_token: String::new(),
            admin_ids: Vec::new(),
            router_name: "OpenWrt Tachyon".to_string(),
            poll_interval: 5,
            notify_crash: true,
            notify_restart: true,
            notify_server_switch: true,
            notify_subscription: true,
            notify_dns_leak: true,
            notify_cert: false,
            notify_auto_update: true,
            notify_honeypot: true,
            notify_parental: true,
            notify_smart_detect: true,
            notify_failover: true,
            notify_wan: true,
            notify_update_available: true,
            notify_route_alert: true,
            notify_fleet: true,
            bot_proxy_section: String::new(),
            bot_direct_fallback: true,
            fallback_socks: String::new(),
            daily_report_enabled: false,
            daily_report_hour: default_daily_report_hour(),
            alert_cooldown_secs: default_alert_cooldown_secs(),
            quiet_hours_critical_bypass: true,
            language: "ru".to_string(),
            marker_style: String::new(),
            quiet_hours_enabled: false,
            quiet_hours_start: default_quiet_start(),
            quiet_hours_end: default_quiet_end(),
            webhook_secret: String::new(),
            managed_routers: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouterStoreData {
    pub settings: GlobalSettings,
    #[serde(default)]
    pub sections: Vec<RoutingSection>,
    #[serde(default)]
    pub conditions: Vec<TrafficCondition>,
    #[serde(default)]
    pub outbound_sources: Vec<OutboundSource>,
    #[serde(default)]
    pub balancers: Vec<BalancerConfig>,
    #[serde(default)]
    pub outbound_groups: Vec<OutboundGroup>,
    #[cfg(feature = "server-inbounds")]
    #[serde(default)]
    pub servers: Vec<InboundServer>,
    #[cfg(not(feature = "server-inbounds"))]
    #[serde(default)]
    pub servers: Vec<Value>,
    #[cfg(feature = "parental")]
    #[serde(default)]
    pub profiles: Vec<ParentalProfile>,
    #[cfg(not(feature = "parental"))]
    #[serde(default)]
    pub profiles: Vec<Value>,
    #[cfg(feature = "parental")]
    #[serde(default)]
    pub schedules: Vec<ScheduleRule>,
    #[cfg(not(feature = "parental"))]
    #[serde(default)]
    pub schedules: Vec<Value>,
    #[cfg(feature = "parental")]
    #[serde(default)]
    pub guest_mode: GuestModeConfig,
    #[cfg(not(feature = "parental"))]
    #[serde(default)]
    pub guest_mode: Value,
    #[cfg(feature = "tg-bot")]
    #[serde(default)]
    pub telegram: TgBotConfig,
    #[cfg(not(feature = "tg-bot"))]
    #[serde(default)]
    pub telegram: Value,
    #[serde(default)]
    pub device_registry: HashMap<String, DeviceMeta>,
    #[serde(default)]
    pub applied_migrations: Vec<String>,
}

impl RouterStoreData {
    pub fn empty_base() -> Self {
        Self {
            settings: GlobalSettings::default(),
            sections: Vec::new(),
            conditions: Vec::new(),
            outbound_sources: Vec::new(),
            balancers: Vec::new(),
            outbound_groups: Vec::new(),
            servers: Vec::new(),
            profiles: Vec::new(),
            schedules: Vec::new(),
            #[cfg(feature = "parental")]
            guest_mode: GuestModeConfig::default(),
            #[cfg(not(feature = "parental"))]
            guest_mode: Value::Object(serde_json::Map::new()),
            #[cfg(feature = "tg-bot")]
            telegram: TgBotConfig::default(),
            #[cfg(not(feature = "tg-bot"))]
            telegram: Value::Object(serde_json::Map::new()),
            device_registry: HashMap::new(),
            applied_migrations: Vec::new(),
        }
    }

    pub fn preserved_servers_counts(&self) -> (usize, usize) {
        #[cfg(feature = "server-inbounds")]
        {
            (
                self.servers.len(),
                self.servers.iter().filter(|s| s.enabled).count(),
            )
        }
        #[cfg(not(feature = "server-inbounds"))]
        {
            let enabled = self
                .servers
                .iter()
                .filter(|s| s.get("enabled").and_then(Value::as_bool).unwrap_or(true))
                .count();
            (self.servers.len(), enabled)
        }
    }

    pub fn preserved_warp_auto_sources_counts(&self) -> (usize, usize) {
        let total = self
            .outbound_sources
            .iter()
            .filter(|s| s.source_type == "warp_auto")
            .count();
        let enabled = self
            .outbound_sources
            .iter()
            .filter(|s| s.source_type == "warp_auto" && s.enabled)
            .count();
        (total, enabled)
    }

    pub fn preserved_profiles_count(&self) -> usize {
        self.profiles.len()
    }

    pub fn preserved_enabled_profiles_count(&self) -> usize {
        #[cfg(feature = "parental")]
        {
            self.profiles.iter().filter(|p| p.enabled).count()
        }
        #[cfg(not(feature = "parental"))]
        {
            self.profiles
                .iter()
                .filter(|p| p.get("enabled").and_then(Value::as_bool).unwrap_or(true))
                .count()
        }
    }

    pub fn preserved_schedules_count(&self) -> usize {
        self.schedules.len()
    }

    pub fn preserved_enabled_schedules_count(&self) -> usize {
        #[cfg(feature = "parental")]
        {
            self.schedules.iter().filter(|s| s.enabled).count()
        }
        #[cfg(not(feature = "parental"))]
        {
            self.schedules
                .iter()
                .filter(|s| s.get("enabled").and_then(Value::as_bool).unwrap_or(true))
                .count()
        }
    }

    pub fn is_guest_mode_enabled(&self) -> bool {
        #[cfg(feature = "parental")]
        {
            self.guest_mode.enabled
        }
        #[cfg(not(feature = "parental"))]
        {
            self.guest_mode
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        }
    }

    pub fn is_telegram_enabled(&self) -> bool {
        #[cfg(feature = "tg-bot")]
        {
            self.telegram.enabled
        }
        #[cfg(not(feature = "tg-bot"))]
        {
            self.telegram
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        }
    }

    pub fn preserved_telegram_router_name(&self) -> String {
        #[cfg(feature = "tg-bot")]
        {
            self.telegram.router_name.trim().to_string()
        }
        #[cfg(not(feature = "tg-bot"))]
        {
            self.telegram
                .get("router_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string()
        }
    }

    pub fn effective_custom_router_name(&self) -> String {
        let custom = self.settings.router_name.trim();
        if !custom.is_empty() {
            return custom.to_string();
        }
        let tg = self.preserved_telegram_router_name();
        if !tg.is_empty() && !tg.eq_ignore_ascii_case("OpenWrt Tachyon") {
            return tg;
        }
        String::new()
    }

    pub fn factory_defaults() -> Self {
        let mut s = Self::empty_base();
        s.seed_defaults();
        s.apply_relax_probe_intervals_v1();
        s.apply_fail_closed_auto_defaults();
        s.apply_selective_tproxy_default_v1();
        s.apply_disable_luci_launcher_auto_open_v1();
        s.apply_ai_lists_1_8();
        s.apply_strip_redundant_composite_parent_domains_v1();
        s.apply_separate_condition_domains_v1(None);
        s.apply_section_condition_operator_default_or_v1();
        s
    }
}

impl Default for RouterStoreData {
    fn default() -> Self {
        let mut s = Self::empty_base();
        if s.import_legacy_router_files() == 0 {
            s.seed_defaults();
        }
        s.apply_relax_probe_intervals_v1();
        s.apply_fail_closed_auto_defaults();
        s.apply_selective_tproxy_default_v1();
        s.apply_disable_luci_launcher_auto_open_v1();
        s.apply_ai_lists_1_8();
        s.apply_strip_redundant_composite_parent_domains_v1();
        s.apply_separate_condition_domains_v1(None);
        s.apply_section_condition_operator_default_or_v1();
        s
    }
}

pub fn validate_tailscale_network_options(
    relay_port_raw: &str,
    mtu_raw: &str,
    label: &str,
) -> Result<(), String> {
    let rp = relay_port_raw.trim();
    if !rp.is_empty() {
        match rp.parse::<u32>() {
            Ok(p) if (1..=65535).contains(&p) => {}
            _ => {
                return Err(format!(
                    "{label} has invalid tailscale_relay_server_port '{rp}' (expected integer 1..65535). Aborted."
                ));
            }
        }
    }
    let mtu = mtu_raw.trim();
    if !mtu.is_empty() {
        if !mtu.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!(
                "{label} has invalid tailscale_system_interface_mtu '{mtu}' (expected integer 576..65535). Aborted."
            ));
        }
        match mtu.parse::<u32>() {
            Ok(m) if (576..=65535).contains(&m) => {}
            _ => {
                return Err(format!(
                    "{label} has out-of-range tailscale_system_interface_mtu '{mtu}' (expected 576..65535). Aborted."
                ));
            }
        }
    }
    Ok(())
}

impl OutboundSource {
    pub fn is_tailscale(&self) -> bool {
        self.source_type.trim().eq_ignore_ascii_case("tailscale")
    }

    pub fn is_native_tailscale(&self) -> bool {
        self.is_tailscale() && !self.is_embedded_tailscale()
    }

    pub fn is_embedded_tailscale(&self) -> bool {
        if !self.source_type.trim().eq_ignore_ascii_case("tailscale") {
            return false;
        }
        let ts_mode = self.tailscale_mode.trim().to_ascii_lowercase();
        if ts_mode == "native" {
            return false;
        }
        if matches!(ts_mode.as_str(), "singbox" | "embedded" | "tachyon-core") {
            return true;
        }
        let has_ts_cfg = !self.tailscale_auth_key.trim().is_empty()
            || !self.tailscale_control_url.trim().is_empty()
            || !self.tailscale_hostname.trim().is_empty()
            || !self.tailscale_use_exit_node.trim().is_empty()
            || self.tailscale_ephemeral
            || self.tailscale_exit_node_allow_lan_access
            || !self.tailscale_advertise_routes.is_empty()
            || self.tailscale_advertise_exit_node
            || !self.tailscale_relay_server_port.trim().is_empty()
            || !self.tailscale_relay_server_static_endpoints.is_empty()
            || self.tailscale_system_interface
            || !self.tailscale_system_interface_name.trim().is_empty()
            || !self.tailscale_system_interface_mtu.trim().is_empty()
            || !self.tailscale_udp_timeout.trim().is_empty();
        if has_ts_cfg {
            return true;
        }
        self.interface_name.trim().is_empty()
    }
}

impl RoutingSection {
    pub fn is_tailscale(&self) -> bool {
        self.action.trim().eq_ignore_ascii_case("tailscale")
            || self
                .connection_type
                .trim()
                .eq_ignore_ascii_case("tailscale")
            || (self.action.trim().is_empty()
                && (!self.tailscale_auth_key.trim().is_empty()
                    || !self.tailscale_use_exit_node.trim().is_empty()
                    || !self.tailscale_control_url.trim().is_empty()))
    }

    pub fn is_native_tailscale(&self) -> bool {
        self.is_tailscale() && self.tailscale_mode.trim().eq_ignore_ascii_case("native")
    }

    pub fn is_embedded_tailscale(&self) -> bool {
        self.is_tailscale() && !self.is_native_tailscale()
    }

    /// Union of `source_macs` and `resolved_policy_macs`, normalized to lowercase and
    /// deduplicated (invalid/bogus entries dropped).
    #[allow(dead_code)]
    pub fn effective_source_macs(&self) -> Vec<String> {
        collect_normalized_lladdrs(
            self.source_macs
                .iter()
                .chain(self.resolved_policy_macs.iter()),
        )
    }

    /// Fail-closed: source policies were requested but none resolved to MACs, or some remain
    /// unresolved.
    #[allow(dead_code)]
    pub fn source_scope_failed_closed(&self) -> bool {
        !self.source_policies.is_empty()
            && (self.resolved_policy_macs.is_empty() || !self.unresolved_source_policies.is_empty())
    }
}

#[cfg(feature = "server-inbounds")]
impl InboundServer {
    pub fn is_tailscale(&self) -> bool {
        self.protocol.trim().eq_ignore_ascii_case("tailscale")
    }

    pub fn is_native_tailscale(&self) -> bool {
        self.is_tailscale() && self.tailscale_mode.trim().eq_ignore_ascii_case("native")
    }

    pub fn is_embedded_tailscale(&self) -> bool {
        self.is_tailscale() && !self.is_native_tailscale()
    }

    pub fn is_loopback_listen(&self) -> bool {
        matches!(
            self.listen.trim(),
            "127.0.0.1" | "::1" | "[::1]" | "localhost"
        )
    }

    pub fn effective_public_port(&self) -> u16 {
        if self.public_port > 0 {
            self.public_port
        } else {
            self.listen_port
        }
    }

    pub fn is_non_wan_listen_addr(addr: &str) -> bool {
        let clean = addr.trim().trim_start_matches('[').trim_end_matches(']');
        if clean.eq_ignore_ascii_case("localhost") {
            return true;
        }
        let Ok(ip) = clean.parse::<std::net::IpAddr>() else {
            return false;
        };
        match ip {
            std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
            std::net::IpAddr::V6(v6) => {
                let seg0 = v6.segments()[0];
                v6.is_loopback() || (seg0 & 0xfe00) == 0xfc00 || (seg0 & 0xffc0) == 0xfe80
            }
        }
    }

    pub fn effective_firewall_listen_port_proto(&self) -> (String, u16, String) {
        if !self.protocol.trim().eq_ignore_ascii_case("json_inbound") {
            return (self.listen.clone(), self.listen_port, self.protocol.clone());
        }
        let Ok(val) = serde_json::from_str::<Value>(self.inbound_json.trim()) else {
            return (self.listen.clone(), 0, "json_inbound".to_string());
        };
        let listen = val
            .get("listen")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.listen.clone());
        let port = val
            .get("listen_port")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
            .unwrap_or(0);
        let proto = val
            .get("type")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "json_inbound".to_string());
        (listen, port, proto)
    }
}

#[cfg(feature = "server-inbounds")]
pub(crate) fn port_in_range_spec(port: u16, spec: &str) -> bool {
    if port == 0 {
        return false;
    }
    for tok in spec.split([',', ' ', '\t']).filter(|s| !s.is_empty()) {
        if let Some((a, b)) = tok.split_once('-').or_else(|| tok.split_once(':'))
            && let (Ok(lo), Ok(hi)) = (a.trim().parse::<u16>(), b.trim().parse::<u16>())
            && lo <= port
            && port <= hi
        {
            return true;
        } else if tok.trim().parse::<u16>().ok() == Some(port) {
            return true;
        }
    }
    false
}

fn default_smart_detect_tcp_ports() -> Vec<u16> {
    vec![22]
}

pub(crate) fn normalize_smart_detect_tcp_ports(ports: &[u16]) -> Vec<u16> {
    let mut out = Vec::new();
    for &p in ports {
        if matches!(p, 0 | 53 | 80 | 443 | 853) || out.contains(&p) {
            continue;
        }
        out.push(p);
        if out.len() >= 8 {
            break;
        }
    }
    out.sort_unstable();
    out
}

fn deserialize_smart_detect_tcp_ports<'de, D>(deserializer: D) -> Result<Vec<u16>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum PortToken {
        Num(u64),
        Str(String),
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum PortsInput {
        List(Vec<PortToken>),
        Single(String),
    }

    let input = Option::<PortsInput>::deserialize(deserializer)?;
    let mut out = Vec::new();
    let mut push_port = |p: u16| {
        if p > 0 && !out.contains(&p) {
            out.push(p);
        }
    };
    match input {
        None => return Ok(default_smart_detect_tcp_ports()),
        Some(PortsInput::Single(s)) => {
            for tok in s.split([',', ';', ' ']) {
                if let Ok(p) = tok.trim().parse::<u16>() {
                    push_port(p);
                }
            }
        }
        Some(PortsInput::List(items)) => {
            for item in items {
                match item {
                    PortToken::Num(n) => {
                        if let Ok(p) = u16::try_from(n) {
                            push_port(p);
                        }
                    }
                    PortToken::Str(s) => {
                        for tok in s.split([',', ';', ' ']) {
                            if let Ok(p) = tok.trim().parse::<u16>() {
                                push_port(p);
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(out)
}
