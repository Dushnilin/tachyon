use super::io::*;
use super::migrations::*;
use super::schema::*;
use super::uci_parser::*;
use super::uci_sync::*;
use super::*;

#[test]
fn test_import_legacy_falls_back_to_backup_uci_when_primary_missing() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_dir =
        std::env::temp_dir().join(format!("tachyon-store-test-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).expect("create temp test dir");

    let missing_primary = tmp_dir.join("missing.uci");
    let backup_uci = tmp_dir.join("tachyon.uci");
    let uci_content = r#"
config settings 'settings'
	option proxy_mode 'tun'
	option dns_type 'dot'

config outbound_source 'sub_main'
	option name 'MainSub'
	option source_type 'subscription'
	list subscription_urls 'https://example.org/sub.txt'

config section 'Main'
	option label 'Main Section'
	option enabled '1'
	option action 'proxy'
	list outbound_source_refs 'sub_main'

config server 'srv_vless'
	option label 'Router VLESS'
	option protocol 'vless'
	option listen_port '8443'

config telegram 'telegram'
	option enabled '1'
	option bot_token '123456:TESTTOKEN'
	option admin_ids '1001,1002'
	option router_name 'BackupRouter'
	option poll_interval '7'
"#;
    std::fs::write(&backup_uci, uci_content).expect("write backup uci");

    let mut store = RouterStoreData::empty_base();

    let imported = store.import_legacy_router_files_from(&missing_primary, &backup_uci);
    let _ = std::fs::remove_dir_all(&tmp_dir);

    assert!(imported >= 3);
    assert_eq!(store.settings.proxy_mode, "tun");
    assert_eq!(store.settings.dns_type, "dot");
    assert_eq!(store.outbound_sources.len(), 1);
    assert_eq!(store.outbound_sources[0].id, "sub_main");
    assert_eq!(store.sections.len(), 1);
    assert_eq!(store.sections[0].id, "Main");
    assert_eq!(store.sections[0].label, "Main Section");
    #[cfg(feature = "server-inbounds")]
    {
        assert_eq!(store.servers.len(), 1);
        assert_eq!(store.servers[0].id, "srv_vless");
        assert_eq!(store.servers[0].listen_port, 8443);
    }
    #[cfg(feature = "tg-bot")]
    {
        assert!(store.telegram.enabled);
        assert_eq!(store.telegram.bot_token, "123456:TESTTOKEN");
        assert_eq!(store.telegram.admin_ids, vec![1001, 1002]);
        assert_eq!(store.telegram.router_name, "BackupRouter");
        assert_eq!(store.telegram.poll_interval, 7);
    }
}

#[test]
fn test_legacy_migration_comments_subscriptions_and_balancers() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "tachyon-mig-full-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let sub_dir = tmp_dir.join("subscription-cache");
    let _ = std::fs::create_dir_all(&sub_dir);
    let uci_path = tmp_dir.join("tachyon");

    std::fs::write(
        sub_dir.join("aaa111.url"),
        "https://sub.example.test/clouds\n",
    )
    .expect("write url 1");
    std::fs::write(
        sub_dir.join("aaa111.json"),
        serde_json::json!({
            "outbounds": [
                {
                    "tag": "DE One",
                    "type": "vless",
                    "server": "198.51.100.10",
                    "server_port": 443,
                    "uuid": "11111111-1111-1111-1111-111111111111"
                },
                {
                    "tag": "DE One",
                    "type": "vless",
                    "server": "198.51.100.11",
                    "server_port": 443,
                    "uuid": "11111111-1111-1111-1111-111111111112"
                }
            ]
        })
        .to_string(),
    )
    .expect("write cache 1");
    std::fs::write(
        sub_dir.join("bbb222.url"),
        "https://sub.example.test/soft\n",
    )
    .expect("write url 2");
    std::fs::write(
        sub_dir.join("bbb222.json"),
        serde_json::json!({
            "outbounds": [
                {
                    "tag": "DE DOUBLE HOPE #10",
                    "type": "vless",
                    "server": "198.51.100.20",
                    "server_port": 443,
                    "uuid": "22222222-2222-2222-2222-222222222222"
                }
            ]
        })
        .to_string(),
    )
    .expect("write cache 2");

    let uci_content = r#"config settings 'settings'
	option proxy_mode 'tproxy'
	option cache_path '/etc/tachyon-core/cache.db'
	list excluded_ips '192.168.1.99 # livingroom TV'

config outbound_source 'Clouds'
	option type 'subscription'
	option enabled '1'
	option name 'Clouds'
	option url 'https://sub.example.test/clouds'

config outbound_source 'SoftPortal'
	option type 'subscription'
	option enabled '1'
	option name 'SoftPortal'
	option url 'https://sub.example.test/soft'

config urltest
	option tag 'anon_skip'
	option interval '3m'

config balancer 'Stability'
	option type 'urltest'
	option check_interval_jitter '15%'
	option tolerance '80'

config priority_group 'Priority'
	option label 'Priority'

config outbound_group 'Germany'
	option flag_emoji '0'
	list include_outbounds '[Clouds] DE One'
	list include_outbounds 'DE DOUBLE HOPE #10'

config condition 'cond_ByPass'
	option enabled '1'
	option type 'atomic'
	list community_lists 'russia_outside'
	list client_ips '192.168.1.0/24 # LAN net'
	list user_domains 'kimi.ai # AI portal'
	list user_domains 'multiline.example
	'
	list user_subnets '192.168.2.0/24 # secondary subnet'

config section 'ByPass'
	option enabled '1'
	option action 'direct'
	list condition_refs 'cond_ByPass'
	list fully_routed_ips '3e:83:67:22:fe:65'
	list excluded_ips '192.168.1.10 # phone'

config section 'Zapret2'
	option enabled '1'
	option action 'desync'
	option source_type 'desync'
	list dashboard_include_countries 'US'

config schedule 'Nahui'
	option enabled '1'
	option name 'Nahui'
	option action 'block'
	option daily_quota_minutes '60'
"#;
    std::fs::write(&uci_path, uci_content).expect("write uci");

    let mut store = RouterStoreData::default();
    let imported = store.import_legacy_router_files_with_cache(&[uci_path.as_path()], &sub_dir);
    let _ = std::fs::remove_dir_all(&tmp_dir);

    assert!(imported >= 8);
    assert_eq!(store.settings.cache_path, "/tmp/tachyon-core/cache.db");
    assert_eq!(store.settings.excluded_ips, vec!["192.168.1.99"]);

    let clouds = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "Clouds")
        .expect("Clouds source");
    assert_eq!(clouds.cached_nodes.len(), 1, "tag dedup + url matching");
    assert_eq!(clouds.cached_nodes[0].server, "198.51.100.10");

    let soft = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "SoftPortal")
        .expect("SoftPortal source");
    assert_eq!(soft.cached_nodes.len(), 1);
    assert_eq!(soft.cached_nodes[0].server, "198.51.100.20");

    assert!(
        !store.balancers.iter().any(|b| b.id == "anon_skip"),
        "anonymous urltest block must not create duplicate balancer"
    );
    let stability = store
        .balancers
        .iter()
        .find(|b| b.id == "Stability")
        .expect("Stability balancer");
    assert_eq!(stability.check_interval_jitter, 15);
    let priority = store
        .balancers
        .iter()
        .find(|b| b.id == "Priority")
        .expect("Priority balancer");
    assert_eq!(priority.mode, "priority");

    let germany = store
        .outbound_groups
        .iter()
        .find(|g| g.id == "Germany")
        .expect("Germany group");
    assert_eq!(
        germany.include_servers,
        vec!["[Clouds] DE One", "DE DOUBLE HOPE #10"]
    );

    let cond_bp = store
        .conditions
        .iter()
        .find(|c| c.id == "cond_ByPass")
        .expect("cond_ByPass");
    assert_eq!(cond_bp.client_ips, vec!["192.168.1.0/24"]);
    assert_eq!(cond_bp.user_domains, vec!["kimi.ai", "multiline.example"]);
    assert_eq!(cond_bp.user_subnets, vec!["192.168.2.0/24"]);

    let sec_bp = store
        .sections
        .iter()
        .find(|s| s.id == "ByPass")
        .expect("ByPass section");
    assert_eq!(sec_bp.fully_routed_ips, vec!["3e:83:67:22:fe:65"]);
    assert_eq!(sec_bp.excluded_ips, vec!["192.168.1.10"]);

    let zapret2 = store
        .sections
        .iter()
        .find(|s| s.id == "Zapret2")
        .expect("Zapret2 section");
    assert_eq!(zapret2.connection_type, "desync");
    assert!(zapret2.include_countries.is_empty());

    #[cfg(feature = "parental")]
    assert!(store.schedules.iter().any(|s| s.id == "Nahui"));
}

#[cfg(feature = "parental")]
#[test]
fn test_nftables_excluded_ips_mac_bypass_and_paused_profile() {
    let mut store = RouterStoreData::default();
    store.settings.excluded_ips = vec!["192.168.1.99".to_string(), "aa:bb:cc:dd:ee:01".to_string()];
    store.sections.clear();
    store.sections.push(RoutingSection {
        id: "ByPass".to_string(),
        enabled: true,
        label: "ByPass".to_string(),
        action: "direct".to_string(),
        fully_routed_ips: vec!["3e:83:67:22:fe:65".to_string()],
        ..Default::default()
    });
    store.profiles.push(ParentalProfile {
        id: "kid_paused".to_string(),
        enabled: true,
        label: "Paused Kid".to_string(),
        device_ips: vec!["aa:bb:cc:dd:ee:02".to_string()],
        paused_until_unix: i64::MAX,
        ..Default::default()
    });

    let nft = crate::net_stack::compile_nftables_ruleset(&store);
    assert!(nft.contains("ip saddr 192.168.1.99 return"));
    assert!(nft.contains("ether saddr aa:bb:cc:dd:ee:01 return"));
    assert!(nft.contains("ether saddr aa:bb:cc:dd:ee:02 drop"));

    let mac_drop_pos = nft
        .find("ether saddr aa:bb:cc:dd:ee:02 drop")
        .expect("paused MAC drop rule must exist");
    let localv4_pos = nft
        .find("ip daddr @localv4 return")
        .expect("@localv4 return must exist");
    let mac_bypass_pos = nft
        .find("ether saddr 3e:83:67:22:fe:65 return")
        .expect("MAC bypass rule must exist");
    assert!(
        mac_drop_pos < mac_bypass_pos && mac_bypass_pos < localv4_pos,
        "direct section MAC bypass must appear after blocked MAC drops and before @localv4 return"
    );
}

#[test]
fn test_tailscale_validation_predicates_and_probe_relax_migration() {
    assert!(validate_tailscale_network_options("", "", "ts").is_ok());
    assert!(validate_tailscale_network_options("41641", "1280", "ts").is_ok());
    for bad_port in ["0", "70000", "abc"] {
        assert!(
            validate_tailscale_network_options(bad_port, "", "ts").is_err(),
            "port {bad_port} must be rejected"
        );
    }
    for bad_mtu in ["400", "70000", "abc"] {
        assert!(
            validate_tailscale_network_options("", bad_mtu, "ts").is_err(),
            "mtu {bad_mtu} must be rejected"
        );
    }

    let src_default = OutboundSource {
        source_type: "tailscale".to_string(),
        ..Default::default()
    };
    assert!(src_default.is_tailscale());
    assert!(src_default.is_embedded_tailscale());
    assert!(!src_default.is_native_tailscale());

    let src_singbox = OutboundSource {
        source_type: "tailscale".to_string(),
        tailscale_mode: "singbox".to_string(),
        ..Default::default()
    };
    assert!(src_singbox.is_tailscale());
    assert!(src_singbox.is_embedded_tailscale());
    assert!(!src_singbox.is_native_tailscale());

    let src_native = OutboundSource {
        source_type: "tailscale".to_string(),
        tailscale_mode: "native".to_string(),
        ..Default::default()
    };
    assert!(src_native.is_tailscale());
    assert!(!src_native.is_embedded_tailscale());
    assert!(src_native.is_native_tailscale());

    #[cfg(feature = "server-inbounds")]
    {
        let srv_singbox = InboundServer {
            protocol: "tailscale".to_string(),
            tailscale_mode: "singbox".to_string(),
            ..Default::default()
        };
        assert!(srv_singbox.is_tailscale());
        assert!(srv_singbox.is_embedded_tailscale());
        assert!(!srv_singbox.is_native_tailscale());

        let srv_native = InboundServer {
            protocol: "tailscale".to_string(),
            tailscale_mode: "native".to_string(),
            ..Default::default()
        };
        assert!(srv_native.is_tailscale());
        assert!(!srv_native.is_embedded_tailscale());
        assert!(srv_native.is_native_tailscale());
    }

    let sec_singbox = RoutingSection {
        action: "tailscale".to_string(),
        tailscale_mode: "singbox".to_string(),
        ..Default::default()
    };
    assert!(sec_singbox.is_tailscale());
    assert!(sec_singbox.is_embedded_tailscale());
    assert!(!sec_singbox.is_native_tailscale());

    let sec_native = RoutingSection {
        action: "tailscale".to_string(),
        tailscale_mode: "native".to_string(),
        ..Default::default()
    };
    assert!(sec_native.is_tailscale());
    assert!(!sec_native.is_embedded_tailscale());
    assert!(sec_native.is_native_tailscale());

    let mut store = RouterStoreData::default();
    store.applied_migrations.clear();
    store.balancers.clear();
    store.settings.dns_check_interval = "10s".to_string();
    store.settings.ai_proxy_health_interval = 30;
    store.settings.ai_dns_interval = 60;
    store.balancers.push(BalancerConfig {
        id: "bal_1".to_string(),
        name: "Bal 1".to_string(),
        active_check_interval: "5s".to_string(),
        recovery_check_interval: "15s".to_string(),
        urltest_active_check_interval: "10s".to_string(),
        check_interval: 10,
        ..Default::default()
    });

    assert!(store.apply_relax_probe_intervals_v1());
    assert_eq!(store.settings.dns_check_interval, "30s");
    assert_eq!(store.settings.ai_proxy_health_interval, 60);
    assert_eq!(store.settings.ai_dns_interval, 180);
    assert_eq!(store.balancers[0].active_check_interval, "15s");
    assert_eq!(store.balancers[0].recovery_check_interval, "30s");
    assert_eq!(store.balancers[0].urltest_active_check_interval, "30s");
    assert_eq!(store.balancers[0].check_interval, 30);

    // Repeat call must be idempotent and leave manual overrides untouched.
    store.settings.dns_check_interval = "15s".to_string();
    assert!(!store.apply_relax_probe_intervals_v1());
    assert_eq!(store.settings.dns_check_interval, "15s");
}

#[test]
fn test_canonical_ipv6_ui_mode_cache_path_and_nand_guard() {
    assert_eq!(normalize_ui_mode("basic"), "simple");
    assert_eq!(normalize_ui_mode("SIMPLE"), "simple");
    assert_eq!(normalize_ui_mode("advanced"), "advanced");
    assert_eq!(normalize_ui_mode("anything_else"), "simple");

    assert_eq!(normalize_ipv6_mode("dual_stack"), "dual_stack");
    assert_eq!(normalize_ipv6_mode("ipv4_ipv6"), "dual_stack");
    assert_eq!(normalize_ipv6_mode("on"), "dual_stack");
    assert_eq!(normalize_ipv6_mode("full"), "dual_stack");
    assert_eq!(normalize_ipv6_mode("tunnel_over_v4"), "tunnel_over_v4");
    assert_eq!(normalize_ipv6_mode("v6_over_v4"), "tunnel_over_v4");
    assert_eq!(normalize_ipv6_mode("off"), "off");
    assert_eq!(normalize_ipv6_mode("ipv4_only"), "off");
    assert_eq!(normalize_ipv6_mode("ipv4"), "off");
    assert_eq!(normalize_ipv6_mode("unknown"), "auto");

    assert_eq!(normalize_dns_strategy("prefer_ipv6"), "prefer_ipv6");
    assert_eq!(normalize_dns_strategy("ipv6_only"), "ipv6_only");
    assert_eq!(normalize_dns_strategy("bogus"), "prefer_ipv4");

    // NAND protection: never allow flash paths for cache.db
    assert_eq!(
        sanitize_cache_path("/usr/share/tachyon-core/cache.db"),
        "/tmp/tachyon-core/cache.db"
    );
    assert_eq!(
        sanitize_cache_path("/etc/tachyon/cache.db"),
        "/tmp/tachyon-core/cache.db"
    );
    assert_eq!(
        sanitize_cache_path("/var/run/tachyon/cache.db"),
        "/var/run/tachyon/cache.db"
    );
    assert_eq!(
        sanitize_cache_path("/tmp/custom-cache.db"),
        "/tmp/custom-cache.db"
    );

    let mut s = GlobalSettings {
        ipv6_mode: "auto".to_string(),
        ipv6_leak_guard: true,
        enable_ipv6: false,
        dns_strategy: "prefer_ipv6".to_string(),
        ..Default::default()
    };

    let state_guard = resolve_effective_ipv6_state(&s, false);
    assert_eq!(state_guard, EffectiveIpv6State::LeakGuard);
    assert!(!state_guard.is_active());
    assert!(state_guard.is_leak_guard());
    assert_eq!(effective_dns_strategy(&s, state_guard), "ipv4_only");
    assert_eq!(effective_tun_inet6(&s, state_guard), None);

    s.ipv6_leak_guard = false;
    let state_off = resolve_effective_ipv6_state(&s, false);
    assert_eq!(state_off, EffectiveIpv6State::Disabled);
    assert_eq!(effective_dns_strategy(&s, state_off), "ipv4_only");

    let state_full = resolve_effective_ipv6_state(&s, true);
    assert_eq!(state_full, EffectiveIpv6State::Full);
    assert!(state_full.is_active());
    assert_eq!(effective_dns_strategy(&s, state_full), "prefer_ipv6");

    s.ipv6_mode = "tunnel_over_v4".to_string();
    let state_tov4 = resolve_effective_ipv6_state(&s, false);
    assert_eq!(state_tov4, EffectiveIpv6State::TunnelOverV4);
    assert!(state_tov4.is_active());
    assert!(state_tov4.is_tunnel_over_v4());

    // Overlapping tun_inet6 vs fakeip_inet6_range must fall back safely
    s.fakeip_inet6_range = "fc00::/18".to_string();
    s.tun_inet6 = "fc00:1::1/126".to_string();
    let non_overlapping = effective_tun_inet6(&s, state_full).expect("tun_inet6 fallback");
    assert!(!cidr_v6_overlaps(&non_overlapping, "fc00::/18"));

    // NAND write_json_if_changed skips identical rewrites
    let tmp_dir = std::env::temp_dir().join(format!("tachyon_nand_{}", unix_now_secs()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let test_file = tmp_dir.join("state.json");
    let payload = serde_json::json!({"ok": true, "mode": "simple"});
    assert!(crate::crypto_gen::write_json_if_changed(&test_file, &payload).unwrap());
    assert!(!crate::crypto_gen::write_json_if_changed(&test_file, &payload).unwrap());
    let payload2 = serde_json::json!({"ok": true, "mode": "advanced"});
    assert!(crate::crypto_gen::write_json_if_changed(&test_file, &payload2).unwrap());
    let _ = std::fs::remove_dir_all(&tmp_dir);

    // Migration test via temp store JSON lacking ipv6_mode with ui_mode="basic"
    let mig_dir = std::env::temp_dir().join(format!("tachyon_mig_{}", unix_now_secs()));
    let _ = std::fs::create_dir_all(&mig_dir);
    let store_path = mig_dir.join("store.json");
    let mut legacy_doc = serde_json::to_value(RouterStoreData::default()).unwrap();
    if let Some(st) = legacy_doc
        .get_mut("settings")
        .and_then(|v| v.as_object_mut())
    {
        st.remove("ipv6_mode");
        st.insert("ui_mode".to_string(), serde_json::json!("basic"));
        st.insert("enable_ipv6".to_string(), serde_json::json!(true));
        st.insert(
            "cache_path".to_string(),
            serde_json::json!("/usr/share/tachyon-core/cache.db"),
        );
    }
    std::fs::write(&store_path, legacy_doc.to_string()).unwrap();
    let state = AppState::load_or_create(&store_path).expect("load_or_create");
    let loaded = state.data.blocking_read();
    assert_eq!(loaded.settings.ui_mode, "simple");
    assert_eq!(loaded.settings.ipv6_mode, "dual_stack");
    assert_eq!(loaded.settings.cache_path, "/tmp/tachyon-core/cache.db");
    drop(loaded);
    let _ = std::fs::remove_dir_all(&mig_dir);
}

#[test]
fn test_ip_cidr_and_zone_helpers() {
    assert_eq!(parse_ipv4_cidr("192.168.1.55/24"), Some((0xC0A8_0100, 24)));
    assert_eq!(parse_ipv4_cidr("10.0.0.1"), Some((0x0A00_0001, 32)));
    assert_eq!(parse_ipv4_cidr("0.0.0.0/0"), Some((0, 0)));
    assert_eq!(parse_ipv4_cidr("192.168.1.0/33"), None);
    assert_eq!(parse_ipv4_cidr("192.168.1.0/+24"), None);
    assert_eq!(parse_ipv4_cidr(""), None);

    assert!(cidr_v4_overlaps("172.19.0.1/30", "172.19.0.0/24"));
    assert!(cidrs_overlap("198.18.0.0/15", "198.19.0.1/30"));
    assert!(!cidrs_overlap("172.19.0.1/30", "198.18.0.0/15"));
    assert!(cidrs_overlap("fc00::/18", "fc00:100::1/126"));
    assert!(!cidrs_overlap("fc00::/18", "fdfe:dcba:9876::1/126"));
    assert!(!cidrs_overlap("198.18.0.0/15", "fc00::/18"));
    assert!(cidrs_overlap("2001:2::/48", "2001:2:0:1::1/126"));
    assert!(!cidrs_overlap("2001:2::/48", "fdfe:dcba:9876::1/126"));
    assert!(!cidrs_overlap("2001:2::/48", "fc00::/7"));
    assert!(!cidrs_overlap("2001:2::/48", "2001:db8::/32"));

    assert_eq!(
        GlobalSettings::default().fakeip_inet6_range,
        DEFAULT_FAKEIP_V6
    );
    let mut legacy_val = serde_json::to_value(GlobalSettings::default()).unwrap();
    legacy_val["fakeip_inet6_range"] = serde_json::json!(LEGACY_FAKEIP_V6);
    let legacy: GlobalSettings = serde_json::from_value(legacy_val).unwrap();
    assert_eq!(legacy.fakeip_inet6_range, LEGACY_FAKEIP_V6);

    let mut omitted_val = serde_json::to_value(GlobalSettings::default()).unwrap();
    omitted_val
        .as_object_mut()
        .unwrap()
        .remove("fakeip_inet6_range");
    let omitted: GlobalSettings = serde_json::from_value(omitted_val).unwrap();
    assert_eq!(omitted.fakeip_inet6_range, DEFAULT_FAKEIP_V6);

    assert_eq!(
        mask_cidr("192.168.1.99/24").as_deref(),
        Some("192.168.1.0/24")
    );
    assert_eq!(mask_cidr("10.0.0.1").as_deref(), Some("10.0.0.1/32"));
    assert_eq!(
        mask_cidr("2001:0db8:0000::1/32").as_deref(),
        Some("2001:db8::/32")
    );
    assert_eq!(mask_cidr("::1/0").as_deref(), Some("::/0"));
    assert_eq!(mask_cidr("not-a-cidr"), None);

    assert!(valid_ip_with_zone("192.168.1.1"));
    assert!(valid_ip_with_zone("2001:db8::1"));
    assert!(valid_ip_with_zone("fe80::1%eth0"));
    assert!(valid_ip_with_zone("fe80::1%br-lan.10"));
    assert!(!valid_ip_with_zone("192.168.1.1%eth0"));
    assert!(!valid_ip_with_zone("fe80::1%"));
    assert!(!valid_ip_with_zone("fe80::1%bad zone"));
    assert!(!valid_ip_with_zone("fe80::1/64"));
    assert!(!valid_ip_with_zone(""));

    assert!(ip_in_cidr("192.168.1.42", "192.168.1.0/24"));
    assert!(!ip_in_cidr("192.168.2.42", "192.168.1.0/24"));
    assert!(ip_in_cidr("2001:db8:abcd::5", "2001:db8::/32"));
    assert!(ip_in_cidr("fe80::1%eth0", "fe80::/10"));
    assert!(!ip_in_cidr("fe80::1%bad zone", "fe80::/10"));
    assert!(!ip_in_cidr("192.168.1.1", "fe80::/10"));
}

#[test]
fn test_wan6_cache_file_skips_identical_probe_results() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon-wan6-cache-{}-{}",
        std::process::id(),
        unix_now_secs()
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let path = dir.join("ipv6-state.json");

    let mut first = RuntimeIpv6Cache {
        wan6_available: true,
        wan_ipv6: vec!["2001:db8::5".to_string()],
        lan_ipv6: vec!["2001:db8:1::1".to_string()],
        wan6_prefixes: vec!["2001:db8:1::/64".to_string()],
        updated_at: 1_700_000_000,
    };
    persist_wan6_runtime_cache(&path, &mut first);
    let stored = std::fs::read_to_string(&path).expect("state written");

    let mut second = RuntimeIpv6Cache {
        updated_at: 1_700_000_015,
        ..first.clone()
    };
    persist_wan6_runtime_cache(&path, &mut second);
    assert_eq!(second.updated_at, 1_700_000_000, "timestamp is kept");
    assert_eq!(
        std::fs::read_to_string(&path).expect("state readable"),
        stored,
        "identical probe results must not rewrite the state file"
    );

    let mut changed = RuntimeIpv6Cache {
        wan6_prefixes: vec!["2001:db8:2::/64".to_string()],
        updated_at: 1_700_000_030,
        ..second.clone()
    };
    persist_wan6_runtime_cache(&path, &mut changed);
    assert_eq!(changed.updated_at, 1_700_000_030);
    assert_ne!(
        std::fs::read_to_string(&path).expect("state readable"),
        stored,
        "changed addresses must be persisted"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_compute_wan6_runtime_state_br_wan_vs_br_lan_and_empty() {
    let if_inet6 = "\
20014860000000000000000000000010 02 80 00 80 br-wan\n\
2a001450000000010000000000000001 03 40 00 80 br-lan\n\
fe800000000000000000000000000001 03 40 20 80 br-lan\n\
00000000000000000000000000000001 01 80 10 80 lo\n";
    let ipv6_route = "\
00000000000000000000000000000000 00 00000000000000000000000000000000 00 fe800000000000000000000000000001 00000400 00000001 00000000 00000003 br-wan\n";

    let st = compute_wan6_runtime_state_from_proc(if_inet6, ipv6_route);
    assert!(st.wan6_available);
    assert_eq!(st.wan_ipv6, vec!["2001:4860::10"]);
    assert_eq!(st.lan_ipv6, vec!["2a00:1450:0:1::1"]);
    assert_eq!(st.wan6_prefixes, vec!["2a00:1450:0:1::/64"]);

    // Non-standard bridge name carrying the IPv6 default route must still be classified as WAN.
    let if_isp = "20014860000000000000000000000020 05 80 00 80 br-isp0\n";
    let rt_isp = "\
00000000000000000000000000000000 00 00000000000000000000000000000000 00 fe800000000000000000000000000001 00000400 00000001 00000000 00000003 br-isp0\n";
    let st_isp = compute_wan6_runtime_state_from_proc(if_isp, rt_isp);
    assert!(st_isp.wan6_available);
    assert_eq!(st_isp.wan_ipv6, vec!["2001:4860::20"]);
    assert!(st_isp.lan_ipv6.is_empty());

    // Link-local / loopback only with no default route -> IPv6 unavailable -> leak_guard + ipv4_only.
    let if_none = "\
fe800000000000000000000000000001 03 40 20 80 br-lan\n\
00000000000000000000000000000001 01 80 10 80 lo\n";
    let st_none = compute_wan6_runtime_state_from_proc(if_none, "");
    assert!(!st_none.wan6_available);
    assert!(st_none.wan_ipv6.is_empty());
    assert!(st_none.lan_ipv6.is_empty());

    let settings = GlobalSettings {
        ipv6_mode: "auto".to_string(),
        enable_ipv6: false,
        ipv6_leak_guard: true,
        dns_strategy: "prefer_ipv4".to_string(),
        ..Default::default()
    };
    let eff = resolve_effective_ipv6_state(&settings, st_none.wan6_available);
    assert_eq!(eff, EffectiveIpv6State::LeakGuard);
    assert_eq!(effective_dns_strategy(&settings, eff), "ipv4_only");
}

#[test]
fn test_guest_mode_defaults_and_uci_import() {
    #[cfg(feature = "parental")]
    {
        let gm = GuestModeConfig::default();
        assert_eq!(gm.mode, "selected");
        assert!(gm.isolate_lan);
        assert!(gm.block_router_admin);
        assert!(gm.allow_proxy);

        let deser: GuestModeConfig =
            serde_json::from_str("{}").expect("empty GuestModeConfig JSON");
        assert!(deser.isolate_lan);
        assert!(deser.block_router_admin);
        assert!(deser.allow_proxy);
    }

    let rt_empty: RuntimeIpv6Cache =
        serde_json::from_str("{}").expect("empty RuntimeIpv6Cache JSON");
    assert!(!rt_empty.wan6_available);
    assert!(rt_empty.wan_ipv6.is_empty());
    let rt_partial: RuntimeIpv6Cache =
        serde_json::from_str(r#"{"wan6_available":true}"#).expect("partial RuntimeIpv6Cache JSON");
    assert!(rt_partial.wan6_available);
    assert_eq!(rt_partial.updated_at, 0);

    let uci_explicit = r#"
config guest_mode 'guest'
option enabled '1'
option mode 'all'
option allow_proxy '0'

config section 'sec_v6'
option label 'Dual Section'
option connection_type 'direct'
option ipv6_support 'auto'
"#;
    let blocks = parse_legacy_uci_blocks(uci_explicit);
    let mut store = RouterStoreData::empty_base();
    store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));
    #[cfg(feature = "parental")]
    {
        assert!(!store.guest_mode.allow_proxy);
        assert_eq!(store.guest_mode.mode, "all");
    }
    assert_eq!(store.sections.len(), 1);
    assert_eq!(store.sections[0].ipv6_support, "auto");

    #[cfg(feature = "parental")]
    {
        let uci_omitted = r#"
config guest_mode 'guest'
option enabled '1'
"#;
        store.import_from_blocks_with_cache(
            &parse_legacy_uci_blocks(uci_omitted),
            Path::new("/nonexistent"),
        );
        assert!(store.guest_mode.allow_proxy);
    }
}

#[test]
fn test_deduplicate_cloned_conditions_and_token_boundaries() {
    let base_cond = TrafficCondition {
        id: "cond_media".to_string(),
        enabled: true,
        name: "Media Rules".to_string(),
        condition_type: "atomic".to_string(),
        user_domains: vec!["youtube.com".to_string(), "googlevideo.com".to_string()],
        community_subnets: true,
        ..Default::default()
    };

    let mut conditions = vec![base_cond];
    for i in 1..=50 {
        let id = if i == 1 {
            "cond_media_copy".to_string()
        } else if i <= 15 {
            format!("cond_media_copy_{i}")
        } else if i <= 30 {
            format!("cond_media_{i}")
        } else {
            format!("cond_media_copy{i}")
        };
        conditions.push(TrafficCondition {
            id,
            enabled: true,
            name: format!("Clone {i}"),
            condition_type: "atomic".to_string(),
            user_domains: vec!["googlevideo.com\nyoutube.com".to_string()],
            community_subnets: true,
            ..Default::default()
        });
    }

    // Different ID family but matching "<X> Rules" name and identical signature
    conditions.push(TrafficCondition {
        id: "cond_z_99".to_string(),
        enabled: true,
        name: "Media Rules".to_string(),
        condition_type: "atomic".to_string(),
        user_domains: vec!["youtube.com".to_string(), "googlevideo.com".to_string()],
        community_subnets: true,
        ..Default::default()
    });

    // Distinct rule content under clone-like ID must survive
    conditions.push(TrafficCondition {
        id: "cond_media_diff".to_string(),
        enabled: true,
        name: "Media Diff".to_string(),
        condition_type: "atomic".to_string(),
        user_domains: vec!["youtube.com".to_string(), "vimeo.com".to_string()],
        community_subnets: true,
        ..Default::default()
    });

    // Token-boundary trap: `cond_media_copy_extra` starts with `cond_media_copy`
    conditions.push(TrafficCondition {
        id: "cond_media_copy_extra".to_string(),
        enabled: true,
        name: "Extra Stream".to_string(),
        condition_type: "atomic".to_string(),
        user_domains: vec!["twitch.tv".to_string()],
        community_subnets: true,
        ..Default::default()
    });

    // Disabled variant and differing `community_subnets` must not collapse
    conditions.push(TrafficCondition {
        id: "cond_media_copy_200".to_string(),
        enabled: false,
        name: "Disabled Copy".to_string(),
        condition_type: "atomic".to_string(),
        user_domains: vec!["youtube.com".to_string(), "googlevideo.com".to_string()],
        community_subnets: true,
        ..Default::default()
    });
    conditions.push(TrafficCondition {
        id: "cond_media_copy_201".to_string(),
        enabled: true,
        name: "No Subnets".to_string(),
        condition_type: "atomic".to_string(),
        user_domains: vec!["youtube.com".to_string(), "googlevideo.com".to_string()],
        community_subnets: false,
        ..Default::default()
    });

    // Composite conditions must never be collapsed even with identical children
    for comp_id in ["cond_comp_1", "cond_comp_2"] {
        conditions.push(TrafficCondition {
            id: comp_id.to_string(),
            enabled: true,
            name: comp_id.to_string(),
            condition_type: "all".to_string(),
            children: vec![
                "cond_media_copy_2".to_string(),
                "cond_media_copy_extra".to_string(),
                "cond_media_copy".to_string(),
            ],
            expression: "cond_media_copy && (cond_media_copy_extra || !cond_media_copy_2)"
                .to_string(),
            ..Default::default()
        });
    }

    let mut store = RouterStoreData {
        sections: vec![RoutingSection {
            id: "sec_1".to_string(),
            enabled: true,
            label: "Main".to_string(),
            connection_type: "proxy".to_string(),
            condition_refs: vec![
                "cond_media_copy".to_string(),
                "cond_z_99".to_string(),
                "cond_media_copy_extra".to_string(),
            ],
            condition_expression: "cond_media_copy || cond_media_copy_extra && !cond_z_99"
                .to_string(),
            ..Default::default()
        }],
        conditions,
        ..RouterStoreData::empty_base()
    };

    let removed = store.deduplicate_cloned_conditions();
    assert_eq!(removed, 51);
    assert!(store.conditions.iter().any(|c| c.id == "cond_media"));
    assert!(store.conditions.iter().any(|c| c.id == "cond_media_diff"));
    assert!(
        store
            .conditions
            .iter()
            .any(|c| c.id == "cond_media_copy_extra")
    );
    assert!(
        store
            .conditions
            .iter()
            .any(|c| c.id == "cond_media_copy_200")
    );
    assert!(
        store
            .conditions
            .iter()
            .any(|c| c.id == "cond_media_copy_201")
    );
    assert!(store.conditions.iter().any(|c| c.id == "cond_comp_1"));
    assert!(store.conditions.iter().any(|c| c.id == "cond_comp_2"));

    assert_eq!(
        store.sections[0].condition_refs,
        vec!["cond_media", "cond_media_copy_extra"]
    );
    assert_eq!(
        store.sections[0].condition_expression,
        "cond_media || cond_media_copy_extra && !cond_media"
    );

    let comp1 = store
        .conditions
        .iter()
        .find(|c| c.id == "cond_comp_1")
        .unwrap();
    assert_eq!(comp1.children, vec!["cond_media", "cond_media_copy_extra"]);
    assert_eq!(
        comp1.expression,
        "cond_media && (cond_media_copy_extra || !cond_media)"
    );

    assert_eq!(store.deduplicate_cloned_conditions(), 0);
}

#[test]
fn test_normalize_tcp_profile_and_ai_lists_1_8_migration() {
    assert_eq!(normalize_tcp_profile("low_latency"), "");
    assert_eq!(normalize_tcp_profile("throughput"), "");
    assert_eq!(normalize_tcp_profile("conservative"), "");
    assert_eq!(normalize_tcp_profile("Windows"), "windows");
    assert_eq!(normalize_tcp_profile("default"), "default");

    let mut store = RouterStoreData {
        sections: vec![
            RoutingSection {
                id: "sec_proxy".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                condition_refs: vec!["cond_a".to_string(), "cond_b".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_direct".to_string(),
                enabled: true,
                action: "direct".to_string(),
                condition_refs: vec!["cond_direct".to_string()],
                ..Default::default()
            },
        ],
        conditions: vec![
            TrafficCondition {
                id: "cond_a".to_string(),
                enabled: true,
                condition_type: "atomic".to_string(),
                community_lists: vec!["openai".to_string(), "anthropic".to_string()],
                ..Default::default()
            },
            TrafficCondition {
                id: "cond_b".to_string(),
                enabled: true,
                condition_type: "atomic".to_string(),
                community_lists: vec!["ai_all".to_string(), "google_ai".to_string()],
                ..Default::default()
            },
            TrafficCondition {
                id: "cond_direct".to_string(),
                enabled: true,
                condition_type: "atomic".to_string(),
                community_lists: vec!["openai".to_string(), "google_ai".to_string()],
                ..Default::default()
            },
        ],
        applied_migrations: Vec::new(),
        ..Default::default()
    };

    assert!(store.apply_ai_lists_1_8());
    let cond_a = store.conditions.iter().find(|c| c.id == "cond_a").unwrap();
    assert!(cond_a.community_lists.iter().any(|x| x == "qwen"));
    assert!(cond_a.community_lists.iter().any(|x| x == "kimi"));

    let cond_b = store.conditions.iter().find(|c| c.id == "cond_b").unwrap();
    assert!(
        cond_b
            .community_lists
            .iter()
            .any(|x| x == "google_services")
    );

    // Non-proxy condition must remain untouched
    let cond_direct = store
        .conditions
        .iter()
        .find(|c| c.id == "cond_direct")
        .unwrap();
    assert!(!cond_direct.community_lists.iter().any(|x| x == "qwen"));
    assert!(!cond_direct.community_lists.iter().any(|x| x == "kimi"));

    // Repeat call must be idempotent
    assert!(!store.apply_ai_lists_1_8());

    // Split case: ai_all and google_ai in separate proxy-only conditions
    let mut split_store = RouterStoreData {
        sections: vec![RoutingSection {
            id: "sec_proxy".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            condition_refs: vec!["c_all".to_string(), "c_google".to_string()],
            ..Default::default()
        }],
        conditions: vec![
            TrafficCondition {
                id: "c_all".to_string(),
                enabled: true,
                condition_type: "atomic".to_string(),
                community_lists: vec!["ai_all".to_string()],
                ..Default::default()
            },
            TrafficCondition {
                id: "c_google".to_string(),
                enabled: true,
                condition_type: "atomic".to_string(),
                community_lists: vec!["google_ai".to_string()],
                ..Default::default()
            },
        ],
        applied_migrations: Vec::new(),
        ..Default::default()
    };
    assert!(split_store.apply_ai_lists_1_8());
    let c_google = split_store
        .conditions
        .iter()
        .find(|c| c.id == "c_google")
        .unwrap();
    assert!(
        c_google
            .community_lists
            .iter()
            .any(|x| x == "google_services")
    );
}

#[test]
fn test_portable_and_fallback_atomic_u64() {
    let p = PortableAtomicU64::default();
    assert_eq!(p.load(Ordering::Acquire), 0);
    p.store(42, Ordering::Release);
    assert_eq!(p.load(Ordering::Acquire), 42);
    assert_eq!(p.fetch_add(8, Ordering::AcqRel), 42);
    assert_eq!(p.load(Ordering::Acquire), 50);

    let fb = FallbackAtomicU64::new(u64::MAX - 1);
    assert_eq!(fb.load(Ordering::Acquire), u64::MAX - 1);
    assert_eq!(fb.fetch_add(1, Ordering::AcqRel), u64::MAX - 1);
    assert_eq!(fb.load(Ordering::Acquire), u64::MAX);
    assert_eq!(fb.fetch_add(2, Ordering::AcqRel), u64::MAX);
    assert_eq!(fb.load(Ordering::Acquire), 1);
    fb.store(99, Ordering::Release);
    assert_eq!(fb.load(Ordering::Acquire), 99);
}

#[cfg(unix)]
#[test]
fn test_store_write_preserves_private_mode_and_skips_identical_bytes() {
    use std::os::unix::fs::MetadataExt;

    let dir = std::env::temp_dir().join(format!(
        "tachyon-store-write-{}-{}",
        std::process::id(),
        crate::crypto_gen::generate_hex(4)
    ));
    let path = dir.join("tachyon.json");
    let mut data = RouterStoreData::default();
    assert!(write_store_json_if_changed(&path, &data).expect("initial write"));
    let original = std::fs::metadata(&path).expect("metadata");
    assert_eq!(original.mode() & 0o777, 0o600);
    assert!(!write_store_json_if_changed(&path, &data).expect("identical write"));
    assert_eq!(std::fs::metadata(&path).unwrap().ino(), original.ino());

    assert_ne!(data.settings.log_level, "info");
    data.settings.log_level = "info".into();
    assert!(write_store_json_if_changed(&path, &data).expect("changed write"));
    let actual: RouterStoreData =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).expect("read store");
    assert_eq!(actual.settings.log_level, "info");
    assert_eq!(std::fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
    std::fs::remove_dir_all(dir).expect("clean test files");
}

#[test]
fn test_legacy_uci_import_marks_migration_and_does_not_overwrite_edits() {
    let mut seeded = RouterStoreData {
        settings: GlobalSettings::default(),
        ..Default::default()
    };
    seeded.sections.clear();
    seeded.outbound_sources.clear();
    seeded.conditions.clear();
    seeded.balancers.clear();
    seeded.seed_defaults();
    assert!(seeded.is_seeded_default_store());

    // Deleting default entries or editing user 1-section setup must not look like unedited seed
    let mut user_single_section = seeded.clone();
    user_single_section.sections[0].id = "custom_main".to_string();
    assert!(!user_single_section.is_seeded_default_store());

    let tmp = std::env::temp_dir().join(format!(
        "tachyon_legacy_import_marker_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let uci_path = tmp.join("tachyon.uci");
    let missing_primary = tmp.join("missing.uci");

    std::fs::write(
        &uci_path,
        r#"
config settings 'settings'
    option proxy_mode 'tproxy'
    option show_tab_sections '0'
    option show_tab_servers '0'
    option show_tab_profiles '0'

config condition 'cond_refilter'
    option name 'Refilter Subnets'
    list rule_set_with_subnets 'refilter'

config section 'sec_user'
    option label 'User Proxy'
    option action 'proxy'
    list rule_set_with_subnets 'telegram'
"#,
    )
    .unwrap();

    let mut store = RouterStoreData {
        settings: GlobalSettings::default(),
        ..Default::default()
    };
    let imported = store.import_legacy_router_files_from(&missing_primary, &uci_path);
    assert!(imported >= 3);
    assert!(
        store
            .applied_migrations
            .iter()
            .any(|m| m == LEGACY_UCI_IMPORTED_MIGRATION),
        "legacy import must set {LEGACY_UCI_IMPORTED_MIGRATION} marker"
    );
    assert!(!store.settings.show_tab_section);
    assert!(!store.settings.show_tab_server);
    assert!(!store.settings.show_tab_profile);
    let cond = store
        .conditions
        .iter()
        .find(|c| c.id == "cond_refilter")
        .unwrap();
    assert_eq!(cond.rule_set_with_subnets, vec!["refilter".to_string()]);
    let sec = store.sections.iter().find(|s| s.id == "sec_user").unwrap();
    assert_eq!(sec.rule_set_with_subnets, vec!["telegram".to_string()]);
    assert!(!store.is_seeded_default_store());

    // Subsequent Web UI JSON sections sync must preserve the legacy import marker
    let mut json_sec = serde_json::Map::new();
    json_sec.insert(
        "settings".to_string(),
        serde_json::json!({
            ".type": "settings",
            ".name": "settings",
            ".index": 0,
            "proxy_mode": "tun"
        }),
    );
    store.import_from_json_sections(&json_sec);
    assert!(
        store
            .applied_migrations
            .iter()
            .any(|m| m == LEGACY_UCI_IMPORTED_MIGRATION)
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_show_tab_options_prefer_plural_over_legacy_singular() {
    let sections = serde_json::json!({
        "settings": {
            ".type": "settings",
            ".name": "settings",
            ".index": 0,
            "show_tab_servers": "1",
            "show_tab_server": "0",
            "show_tab_profiles": "1",
            "show_tab_profile": "0",
            "show_tab_parental": "1",
            "show_tab_schedule": "0"
        }
    });
    let mut store = RouterStoreData::default();
    store.import_from_json_sections(sections.as_object().unwrap());
    assert!(store.settings.show_tab_server);
    assert!(store.settings.show_tab_profile);
    assert!(store.settings.show_tab_schedule);

    // Export writes only the canonical plural option, so the core stops
    // recreating a stale legacy value next to the settings page's one.
    let exported = sync_store_to_json_sections(&store, Some(&sections));
    let settings = exported
        .get("settings")
        .and_then(Value::as_object)
        .expect("settings section");
    assert_eq!(
        settings.get("show_tab_servers").and_then(Value::as_str),
        Some("1")
    );
    assert_eq!(
        settings.get("show_tab_profiles").and_then(Value::as_str),
        Some("1")
    );
    assert_eq!(
        settings.get("show_tab_parental").and_then(Value::as_str),
        Some("1")
    );
    assert!(settings.get("show_tab_server").is_none());
    assert!(settings.get("show_tab_profile").is_none());
    assert!(settings.get("show_tab_schedule").is_none());

    // Singular-only configs (older builds) keep working.
    let mut legacy = RouterStoreData::default();
    legacy.import_from_json_sections(
        serde_json::json!({
            "settings": {
                ".type": "settings",
                ".name": "settings",
                ".index": 0,
                "show_tab_server": "0",
                "show_tab_profile": "0",
                "show_tab_schedule": "0"
            }
        })
        .as_object()
        .unwrap(),
    );
    assert!(!legacy.settings.show_tab_server);
    assert!(!legacy.settings.show_tab_profile);
    assert!(!legacy.settings.show_tab_schedule);

    // An explicit plural "0" wins over a stale singular "1".
    let mut disabled = RouterStoreData::default();
    disabled.import_from_json_sections(
        serde_json::json!({
            "settings": {
                ".type": "settings",
                ".name": "settings",
                ".index": 0,
                "show_tab_servers": "0",
                "show_tab_server": "1"
            }
        })
        .as_object()
        .unwrap(),
    );
    assert!(!disabled.settings.show_tab_server);
}

#[test]
fn test_uci_migration_protocol_specific_source_and_section_fallback_fields() {
    let uci = r#"
config outbound_source 'src_mieru_DeluxHost_Miery'
	option name 'DeluxHost Miery'
	option enabled '1'
	option source_type 'mieru'
	option mieru_server '198.51.100.10'
	option mieru_server_port '2012-2022'
	option mieru_username 'm_user'
	option mieru_password 'm_pass'
	option mieru_transport 'TCP'

config outbound_source 'src_tewfai_DeluxHost2_TewFai'
	option name 'DeluxHost2 TewFai'
	option enabled '1'
	option source_type 'tewfai'
	option tewfai_server 'tw.example.org'
	option tewfai_port '8443'
	option tewfai_uuid '11111111-2222-3333-4444-555555555555'
	list tewfai_transport 'raw_tls'
	option tewfai_inner_cipher 'aes-256-gcm'
	option tewfai_morph_profile 'video'
	option tewfai_desync_enabled '1'

config outbound_source 'src_trusttunnel_TrustTunnel'
	option name 'TrustTunnel'
	option enabled '1'
	option source_type 'trusttunnel'
	option trusttunnel_server 'tt.example.org'
	option trusttunnel_port '443'
	option trusttunnel_sni 'cdn.example.org'
	option trusttunnel_quic '1'

config outbound_source 'src_naive_DeluxHost_Naive'
	option name 'DeluxHost Naive'
	option enabled '1'
	option source_type 'naive'
	option naive_server 'nv.example.org'
	option naive_server_port '443'
	option naive_username 'nv_user'
	option naive_password 'nv_pass'
	option naive_uot '1'

config outbound_source 'src_awg_Servitro_AWG'
	option name 'Servitro AWG'
	option enabled '1'
	option source_type 'awg'
	option awg_server_address '203.0.113.55'
	option awg_server_port '51820'
	option awg_private_key 'PRIVKEY'
	option awg_peer_public_key 'PUBKEY'
	option awg_address '10.9.0.2/32'

config section 'Main'
	option enabled '1'
	option action 'connection'
	list outbound_source_refs 'src_trusttunnel_TrustTunnel'
	list outbound_source_refs 'src_mieru_DeluxHost_Miery'
	option trusttunnel_username 'tt_sec_user'
	option trusttunnel_password 'tt_sec_pass'

config section 'sec_tt_only'
	option enabled '1'
	option action 'connection'
	list outbound_source_refs 'src_trusttunnel_Only'
	option username 'single_user'
	option password 'single_pass'

config outbound_source 'src_trusttunnel_Only'
	option enabled '1'
	option source_type 'trusttunnel'
	option trusttunnel_server 'tt2.example.org'
"#;
    let mut store = RouterStoreData::default();
    let blocks = parse_legacy_uci_blocks(uci);
    store.import_from_blocks_with_cache(&blocks, std::path::Path::new("/nonexistent-cache"));

    let mieru = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "src_mieru_DeluxHost_Miery")
        .expect("mieru source imported");
    assert_eq!(mieru.server, "198.51.100.10");
    assert_eq!(mieru.server_port, 0);
    assert_eq!(mieru.server_ports, vec!["2012-2022"]);
    assert_eq!(mieru.username, "m_user");
    assert_eq!(mieru.password, "m_pass");
    assert_eq!(mieru.mieru_transport, "TCP");

    let tewfai = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "src_tewfai_DeluxHost2_TewFai")
        .expect("tewfai source imported");
    assert_eq!(tewfai.server, "tw.example.org");
    assert_eq!(tewfai.server_port, 8443);
    assert_eq!(tewfai.uuid, "11111111-2222-3333-4444-555555555555");
    assert_eq!(tewfai.tewfai_transport, "raw_tls");
    assert_eq!(tewfai.tewfai_inner_cipher, "aes-256-gcm");
    assert_eq!(tewfai.tewfai_morph_profile, "video");
    assert!(tewfai.tewfai_desync_enabled);

    let tt = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "src_trusttunnel_TrustTunnel")
        .expect("trusttunnel source imported");
    assert_eq!(tt.server, "tt.example.org");
    assert_eq!(tt.server_port, 443);
    assert_eq!(tt.tls_sni, "cdn.example.org");
    assert_eq!(tt.username, "tt_sec_user");
    assert_eq!(tt.password, "tt_sec_pass");
    assert!(tt.trusttunnel_quic);

    let naive = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "src_naive_DeluxHost_Naive")
        .expect("naive source imported");
    assert_eq!(naive.server, "nv.example.org");
    assert_eq!(naive.server_port, 443);
    assert_eq!(naive.username, "nv_user");
    assert_eq!(naive.password, "nv_pass");
    assert!(naive.naive_udp_over_tcp);

    let awg = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "src_awg_Servitro_AWG")
        .expect("awg source imported");
    assert_eq!(awg.wg_endpoint, "203.0.113.55:51820");
    assert_eq!(awg.wg_private_key, "PRIVKEY");
    assert_eq!(awg.wg_peer_public_key, "PUBKEY");
    assert_eq!(awg.wg_local_address, "10.9.0.2/32");

    let tt_only = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "src_trusttunnel_Only")
        .expect("single-ref section fallback");
    assert_eq!(tt_only.server, "tt2.example.org");
    assert_eq!(tt_only.username, "single_user");
    assert_eq!(tt_only.password, "single_pass");
}

#[test]
fn test_tewfai_legacy_username_migrates_to_uuid_and_clears_username() {
    let uci = r#"
config outbound_source 'src_DeluxHost2_TewFai'
	option name 'DeluxHost2 TewFai'
	option enabled '1'
	option source_type 'tewfai'
	option server 'tw2.example.org'
	option server_port '8443'
	option username 'aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee'
	option password 'secret-psk'
"#;
    let blocks = parse_legacy_uci_blocks(uci);
    let mut store = RouterStoreData::default();
    store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));
    let tw = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "src_DeluxHost2_TewFai")
        .expect("tewfai source imported");
    assert_eq!(tw.uuid, "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee");
    assert!(tw.username.is_empty(), "tewfai must not keep username");
    assert_eq!(tw.password, "secret-psk");

    // Also verify AppState::load_or_create auto-repairs pre-existing tachyon.json with username on tewfai
    let dir = std::env::temp_dir().join(format!("tachyon-tewfai-norm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store_path = dir.join("tachyon.json");
    let mut broken = RouterStoreData::default();
    broken.outbound_sources.push(OutboundSource {
        id: "src_DeluxHost2_TewFai".to_string(),
        enabled: true,
        source_type: "tewfai".to_string(),
        server: "tw2.example.org".to_string(),
        server_port: 8443,
        username: "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee".to_string(),
        password: "secret-psk".to_string(),
        ..Default::default()
    });
    std::fs::write(&store_path, serde_json::to_string(&broken).unwrap()).unwrap();
    let loaded = AppState::load_or_create(&store_path).expect("load repaired store");
    let guard = loaded.data.blocking_read();
    let repaired = guard
        .outbound_sources
        .iter()
        .find(|s| s.id == "src_DeluxHost2_TewFai")
        .expect("repaired tewfai source");
    assert_eq!(repaired.uuid, "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee");
    assert!(repaired.username.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_json_sections_round_trip_balancer_settings_and_filter_renames() {
    let bal_settings_json = serde_json::json!({
        "bal_auto_Main": {
            "filter_mode": "exclude",
            "detect_server_country": "flag_emoji",
            "exclude_countries": ["RU", "BY", "UA"],
            "exclude_regex": ["LTE", "lte"]
        }
    })
    .to_string();

    let initial_sections = serde_json::json!({
        "Main": {
            ".type": "section",
            ".name": "Main",
            ".index": 0,
            "action": "proxy",
            "balancer_refs": ["bal_auto_Main"],
            "balancer_settings": bal_settings_json,
            "section_include_regex": ["^🇫🇮", "VK|OZON"],
            "section_exclude_regex": ["0\\.1X.*LTE"]
        },
        "bal_auto_Main": {
            ".type": "balancer",
            ".name": "bal_auto_Main",
            ".index": 1,
            "name": "Основная подписка",
            "balancer_type": "urltest",
            "filter_mode": "exclude",
            "exclude_countries": ["RU", "BY"],
            "exclude_regex": ["LTE", "lte"]
        },
        "grp_custom": {
            ".type": "outbound_group",
            ".name": "grp_custom",
            ".index": 2,
            "name": "Custom",
            "filter_mode": "exclude",
            "exclude_countries": ["CN"],
            "exclude_outbounds": ["bad-node"],
            "exclude_regex": ["slow"]
        }
    });

    let mut store = RouterStoreData::default();
    store.import_from_json_sections(initial_sections.as_object().expect("sections map"));

    let sec_main = store
        .sections
        .iter()
        .find(|s| s.id == "Main")
        .expect("Main section");
    assert_eq!(sec_main.balancer_settings, bal_settings_json);
    assert_eq!(
        sec_main.section_include_regex,
        vec!["^🇫🇮".to_string(), "VK|OZON".to_string()]
    );
    assert_eq!(
        sec_main.section_exclude_regex,
        vec!["0\\.1X.*LTE".to_string()]
    );

    let bal = store
        .balancers
        .iter()
        .find(|b| b.id == "bal_auto_Main")
        .expect("balancer");
    assert_eq!(
        bal.exclude_country_flags,
        vec!["RU".to_string(), "BY".to_string()]
    );
    assert_eq!(
        bal.exclude_regex,
        vec!["LTE".to_string(), "lte".to_string()]
    );

    let grp = store
        .outbound_groups
        .iter()
        .find(|g| g.id == "grp_custom")
        .expect("group");
    assert_eq!(grp.exclude_country_flags, vec!["CN".to_string()]);
    assert_eq!(grp.exclude_servers, vec!["bad-node".to_string()]);
    assert_eq!(grp.exclude_regex, vec!["slow".to_string()]);

    let exported = store.to_json_sections(Some(&initial_sections));
    assert_eq!(exported["Main"]["balancer_settings"], bal_settings_json);
    assert_eq!(
        exported["bal_auto_Main"]["exclude_countries"],
        json!(["RU", "BY"])
    );
    assert!(
        exported["bal_auto_Main"]
            .get("exclude_country_flags")
            .is_none()
    );

    // Clearing filters on the store must not resurrect stale legacy keys from `existing`.
    store.balancers[0].exclude_country_flags.clear();
    store.balancers[0].exclude_servers.clear();
    store.outbound_groups[0].exclude_country_flags.clear();
    store.outbound_groups[0].exclude_servers.clear();

    let existing_with_legacy = serde_json::json!({
        "bal_auto_Main": {
            ".type": "balancer",
            ".name": "bal_auto_Main",
            "exclude_country_flags": ["RU"],
            "exclude_countries": ["RU"],
            "exclude_servers": ["old-srv"],
            "exclude_outbounds": ["old-srv"]
        },
        "grp_custom": {
            ".type": "outbound_group",
            ".name": "grp_custom",
            "exclude_country_flags": ["CN"],
            "exclude_countries": ["CN"],
            "exclude_servers": ["old-srv"],
            "exclude_outbounds": ["old-srv"]
        }
    });
    let exported_cleared = store.to_json_sections(Some(&existing_with_legacy));
    assert!(
        exported_cleared["bal_auto_Main"]
            .get("exclude_countries")
            .is_none()
    );
    assert!(
        exported_cleared["bal_auto_Main"]
            .get("exclude_country_flags")
            .is_none()
    );
    assert!(
        exported_cleared["bal_auto_Main"]
            .get("exclude_servers")
            .is_none()
    );
    assert!(
        exported_cleared["grp_custom"]
            .get("exclude_countries")
            .is_none()
    );
    assert!(
        exported_cleared["grp_custom"]
            .get("exclude_country_flags")
            .is_none()
    );
    assert!(
        exported_cleared["grp_custom"]
            .get("exclude_outbounds")
            .is_none()
    );
}

#[test]
fn test_subscription_keyword_filters_uci_and_json_round_trip() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_dir = std::env::temp_dir().join(format!(
        "tachyon-sub-kw-test-{}-{nonce}",
        std::process::id()
    ));
    std::fs::create_dir_all(&tmp_dir).expect("create temp test dir");
    let uci_path = tmp_dir.join("tachyon");
    let missing = tmp_dir.join("missing.uci");

    let uci_content = r#"
config outbound_source 'wpn_me'
	option name 'WPN.ME'
	option source_type 'subscription'
	option subscription_filter_exclude_keywords 'Только LTE'
	list subscription_filter_include_keywords 'Финляндия'
	list subscription_filter_include_keywords 'DE Berlin'

config section 'TEST'
	option label 'TEST'
	option enabled '1'
	option action 'proxy'
	list outbound_source_refs 'wpn_me'
	option subscription_filter_include_keywords 'Только VIP'
	list subscription_filter_exclude_keywords 'LTE'
	list subscription_filter_exclude_keywords 'Mobile Only'
"#;
    std::fs::write(&uci_path, uci_content).expect("write uci");

    let mut store = RouterStoreData::default();
    store.outbound_sources.clear();
    store.sections.clear();
    store.import_legacy_router_files_from(&uci_path, &missing);
    let _ = std::fs::remove_dir_all(&tmp_dir);

    let src = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "wpn_me")
        .expect("wpn_me source");
    assert_eq!(
        src.subscription_filter_exclude_keywords,
        vec!["Только LTE".to_string()]
    );
    assert_eq!(
        src.subscription_filter_include_keywords,
        vec!["Финляндия".to_string(), "DE Berlin".to_string()]
    );

    let sec = store
        .sections
        .iter()
        .find(|s| s.id == "TEST")
        .expect("TEST section");
    assert_eq!(
        sec.subscription_filter_include_keywords,
        vec!["Только VIP".to_string()]
    );
    assert_eq!(
        sec.subscription_filter_exclude_keywords,
        vec!["LTE".to_string(), "Mobile Only".to_string()]
    );

    let exported = store.to_json_sections(None);
    let mut reimported = RouterStoreData::default();
    reimported.outbound_sources.clear();
    reimported.sections.clear();
    reimported.import_from_json_sections(exported.as_object().expect("exported map"));

    let src2 = reimported
        .outbound_sources
        .iter()
        .find(|s| s.id == "wpn_me")
        .expect("reimported wpn_me");
    assert_eq!(
        src2.subscription_filter_exclude_keywords,
        vec!["Только LTE".to_string()]
    );
    assert_eq!(
        src2.subscription_filter_include_keywords,
        vec!["Финляндия".to_string(), "DE Berlin".to_string()]
    );

    let sec2 = reimported
        .sections
        .iter()
        .find(|s| s.id == "TEST")
        .expect("reimported TEST");
    assert_eq!(
        sec2.subscription_filter_include_keywords,
        vec!["Только VIP".to_string()]
    );
    assert_eq!(
        sec2.subscription_filter_exclude_keywords,
        vec!["LTE".to_string(), "Mobile Only".to_string()]
    );
}

#[test]
fn test_normalize_core_log_level_maps_legacy_values() {
    assert_eq!(normalize_core_log_level("trace"), "trace");
    assert_eq!(normalize_core_log_level("DEBUG"), "debug");
    assert_eq!(normalize_core_log_level("info"), "info");
    assert_eq!(normalize_core_log_level("warn"), "warn");
    assert_eq!(normalize_core_log_level("warning"), "warn");
    assert_eq!(normalize_core_log_level("error"), "error");
    assert_eq!(normalize_core_log_level("err"), "error");
    assert_eq!(normalize_core_log_level("fatal"), "fatal");
    assert_eq!(normalize_core_log_level("panic"), "fatal");
    assert_eq!(normalize_core_log_level("off"), "warn");
    assert_eq!(normalize_core_log_level(""), "warn");
}

#[test]
fn test_import_from_json_sections_resets_cleared_settings_and_telegram_fields() {
    let mut store = RouterStoreData::default();
    store.settings.admin_pass_hash = "keep-hash".to_string();
    store.settings.session_secret = "keep-secret".to_string();
    store.settings.block_doh = true;
    store.settings.disable_quic = true;
    store.settings.log_level = "panic".to_string();
    store.settings.excluded_ips = vec!["192.168.1.50".to_string()];
    store.settings.dns_fallback_servers = vec!["9.9.9.9".to_string()];
    #[cfg(feature = "tg-bot")]
    {
        store.telegram.notify_crash = false;
        store.telegram.quiet_hours_start = "22:00".to_string();
    }

    // Simulate UI `uci delete` (resetting options back to default / clearing DynamicList)
    let sections = serde_json::json!({
        "settings": {
            ".type": "settings",
            ".name": "settings",
            ".index": 0,
            "log_level": "error",
            "dns_fallback_server": []
        },
        "telegram": {
            ".type": "telegram",
            ".name": "telegram",
            ".index": 1,
            "enabled": "1"
        }
    });

    let imported = store.import_from_json_sections(sections.as_object().unwrap());
    assert_eq!(imported, if cfg!(feature = "tg-bot") { 2 } else { 1 });
    assert_eq!(store.settings.log_level, "error");
    assert!(!store.settings.block_doh);
    assert!(!store.settings.disable_quic);
    assert!(store.settings.excluded_ips.is_empty());
    assert!(store.settings.dns_fallback_servers.is_empty());
    assert_eq!(store.settings.admin_pass_hash, "keep-hash");
    assert_eq!(store.settings.session_secret, "keep-secret");
    #[cfg(feature = "tg-bot")]
    {
        assert!(store.telegram.enabled);
        assert!(store.telegram.notify_crash);
        assert_eq!(store.telegram.quiet_hours_start, "23:00");
    }
}

#[test]
fn test_legacy_uci_migrates_selector_links_and_priority_levels_in_order() {
    let tmp_dir = std::env::temp_dir().join(format!("tachyon_legacy_prio_{}", std::process::id()));
    let sub_dir = tmp_dir.join("subscriptions");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&sub_dir).expect("mkdir sub");
    let uci_path = tmp_dir.join("tachyon");
    let uci_content = r#"
config section 'proxy'
	option enabled '1'
	option action 'proxy'
	list selector_proxy_links 'vless://00000000-0000-4000-8000-000000000001@alpha.example:443?encryption=none&security=tls&sni=alpha.example#Alpha'
	list selector_proxy_links 'vless://00000000-0000-4000-8000-000000000002@beta.example:443?encryption=none&security=tls&sni=beta.example#Beta'
	list selector_proxy_links 'vless://00000000-0000-4000-8000-000000000003@gamma.example:443?encryption=none&security=tls&sni=gamma.example#Gamma'

config priority_group 'pg_main'
	option section 'proxy'
	option name 'Main priority'
	option health_url 'https://health.example/generate_204'
	option active_check_interval '5s'
	option check_timeout '2s'
	option recovery_check_interval '15s'
	option pick_fastest '1'
	option switch_to_faster_same_priority '1'
	option fastest_check_interval '3m'

config priority_level 'pl_lower'
	option group 'pg_main'
	option name 'Lower level'
	option order '10'
	list regex 'Beta|Gamma'

config priority_level 'pl_upper'
	option group 'pg_main'
	option name 'Upper level'
	option order '0'
	option detect_server_country 'country_is'
	list server_name 'Beta'

config priority_level 'pl_direct'
	option group 'pg_main'
	option name 'Direct fallback'
	option order '20'
	option direct '1'
"#;
    std::fs::write(&uci_path, uci_content).expect("write uci");

    let mut store = RouterStoreData::default();
    let imported = store.import_legacy_router_files_with_cache(&[uci_path.as_path()], &sub_dir);
    let _ = std::fs::remove_dir_all(&tmp_dir);
    assert!(imported >= 5);

    let sec = store
        .sections
        .iter()
        .find(|s| s.id == "proxy")
        .expect("proxy section");
    assert_eq!(sec.outbound_source_refs, vec!["src_proxy_links"]);
    assert_eq!(sec.balancer_refs, vec!["pg_main"]);
    assert_eq!(sec.outbound_group_refs, vec!["pl_upper", "pl_lower"]);

    let src = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "src_proxy_links")
        .expect("synthesized links source");
    assert_eq!(src.source_type, "links");
    assert_eq!(src.proxy_links.len(), 3);
    // Populate cached_nodes as CoreManager::resolve_uncached_sources_via_core does at runtime.
    let mut cached = Vec::new();
    for (tag, host, uuid) in [
        (
            "Alpha",
            "alpha.example",
            "00000000-0000-4000-8000-000000000001",
        ),
        (
            "Beta",
            "beta.example",
            "00000000-0000-4000-8000-000000000002",
        ),
        (
            "Gamma",
            "gamma.example",
            "00000000-0000-4000-8000-000000000003",
        ),
    ] {
        cached.push(crate::store::ParsedProxyNode {
            tag: tag.to_string(),
            protocol: "vless".to_string(),
            server: host.to_string(),
            server_port: 443,
            outbound_json: serde_json::json!({
                "type": "vless",
                "tag": tag,
                "server": host,
                "server_port": 443,
                "uuid": uuid,
                "tls": { "enabled": true, "server_name": host }
            }),
            ..Default::default()
        });
    }
    store
        .outbound_sources
        .iter_mut()
        .find(|s| s.id == "src_proxy_links")
        .unwrap()
        .cached_nodes = cached;

    let pg = store
        .balancers
        .iter()
        .find(|b| b.id == "pg_main")
        .expect("pg_main balancer");
    assert_eq!(pg.balancer_type, "priority");
    assert_eq!(pg.mode, "priority");
    assert_eq!(
        pg.outbound_group_levels,
        vec!["pl_upper", "pl_lower", "direct"]
    );

    let compiled = crate::config_gen::compile_core_config(&store).expect("compile");
    let bal = compiled["outbounds"]
        .as_array()
        .expect("outbounds array")
        .iter()
        .find(|o| o["tag"] == "bal-proxy-pg_main")
        .expect("bal-proxy-pg_main outbound");
    assert_eq!(bal["type"], "urltest");
    assert_eq!(bal["mode"], "least_test");
    assert_eq!(bal["tolerance"], 50);
    let tiers = bal["balancer"]["tiers"].as_array().expect("priority tiers");
    assert_eq!(tiers.len(), 3);
    let tier0: Vec<&str> = tiers[0]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    let tier1: Vec<&str> = tiers[1]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    let tier2: Vec<&str> = tiers[2]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert_eq!(tier0, vec!["Beta"]);
    assert_eq!(tier1, vec!["Beta", "Gamma"]);
    assert_eq!(tier2, vec!["direct"]);
}

#[test]
fn test_balancer_tolerance_defaults_and_explicit_values() {
    let omitted: BalancerConfig =
        serde_json::from_str(r#"{"id":"b1","name":"Fast"}"#).expect("omitted tolerance");
    assert_eq!(omitted.tolerance, 50);

    let explicit_zero: BalancerConfig =
        serde_json::from_str(r#"{"id":"b2","name":"Zero","tolerance":0}"#).expect("zero tolerance");
    assert_eq!(explicit_zero.tolerance, 0);

    let explicit_low: BalancerConfig =
        serde_json::from_str(r#"{"id":"b3","name":"Low","tolerance":30}"#).expect("low tolerance");
    assert_eq!(explicit_low.tolerance, 30);

    assert_eq!(BalancerConfig::default().tolerance, 50);

    let tmp_dir = std::env::temp_dir().join(format!(
        "tachyon_bal_tol_test_{}",
        crate::crypto_gen::generate_hex(4)
    ));
    let sub_dir = tmp_dir.join("subs");
    let _ = std::fs::create_dir_all(&sub_dir);
    let uci_path = tmp_dir.join("tachyon");
    std::fs::write(
        &uci_path,
        "config urltest 'b_default'\n\toption label 'Default'\n\n\
         config urltest 'b_zero'\n\toption label 'Zero'\n\toption tolerance '0'\n\n\
         config urltest 'b_low'\n\toption label 'Low'\n\toption tolerance '30'\n",
    )
    .unwrap();

    let mut store = RouterStoreData::empty_base();
    let imported = store.import_legacy_router_files_with_cache(&[uci_path.as_path()], &sub_dir);
    let _ = std::fs::remove_dir_all(&tmp_dir);
    assert!(imported >= 3);

    let find_tol = |id: &str| {
        store
            .balancers
            .iter()
            .find(|b| b.id == id)
            .expect("balancer")
            .tolerance
    };
    assert_eq!(find_tol("b_default"), 50);
    assert_eq!(find_tol("b_zero"), 0);
    assert_eq!(find_tol("b_low"), 30);
}

#[test]
fn test_traffic_condition_is_composite() {
    let mut cond = TrafficCondition {
        id: "c_test".to_string(),
        condition_type: "atomic".to_string(),
        ..Default::default()
    };
    assert!(!cond.is_composite());

    for ctype in [
        "all",
        "any",
        "not",
        "composite",
        "and",
        "or",
        "ALL",
        "Composite",
    ] {
        cond.condition_type = ctype.to_string();
        assert!(cond.is_composite(), "{ctype} must be composite");
    }

    cond.condition_type = "atomic".to_string();
    cond.children = vec!["child_a".to_string()];
    assert!(cond.is_composite());

    cond.children.clear();
    cond.expression = "a AND b".to_string();
    assert!(cond.is_composite());
}

#[test]
fn test_strip_redundant_composite_parent_domains_v1_idempotent_and_preserves_intentional() {
    let mut store = RouterStoreData::empty_base();
    store.applied_migrations.clear();
    store.sections.push(RoutingSection {
        id: "vpn".to_string(),
        enabled: true,
        action: "proxy".to_string(),
        condition_refs: vec!["cond_vpn_policy".to_string()],
        user_domains: vec!["catalog.example".to_string(), "extra.example".to_string()],
        ..Default::default()
    });
    store.sections.push(RoutingSection {
        id: "sec_intent".to_string(),
        enabled: true,
        action: "proxy".to_string(),
        condition_refs: vec!["cond_intent".to_string()],
        user_domains: vec!["catalog.example".to_string()],
        ..Default::default()
    });
    store.conditions.push(TrafficCondition {
        id: "c_discord".to_string(),
        enabled: true,
        condition_type: "atomic".to_string(),
        user_domains: vec!["discord.com".to_string()],
        ..Default::default()
    });
    store.conditions.push(TrafficCondition {
        id: "cond_vpn_policy".to_string(),
        enabled: true,
        condition_type: "all".to_string(),
        children: vec!["c_discord".to_string()],
        // Duplicated subset of sections["vpn"].user_domains
        user_domains: vec!["CATALOG.example".to_string()],
        ..Default::default()
    });
    store.conditions.push(TrafficCondition {
        id: "cond_intent".to_string(),
        enabled: true,
        condition_type: "all".to_string(),
        children: vec!["c_discord".to_string()],
        // Intentional parent criterion NOT present on referencing section
        user_domains: vec!["intentional-parent.example".to_string()],
        ..Default::default()
    });

    assert!(store.apply_strip_redundant_composite_parent_domains_v1());

    let vpn_cond = store
        .conditions
        .iter()
        .find(|c| c.id == "cond_vpn_policy")
        .unwrap();
    assert!(
        vpn_cond.user_domains.is_empty(),
        "redundant duplicated user_domains on composite condition must be cleared"
    );

    let intent_cond = store
        .conditions
        .iter()
        .find(|c| c.id == "cond_intent")
        .unwrap();
    assert_eq!(
        intent_cond.user_domains,
        vec!["intentional-parent.example".to_string()],
        "intentional non-duplicated parent criterion must be preserved"
    );

    // Idempotent second run returns false and leaves subsequent manual edits intact
    store
        .conditions
        .iter_mut()
        .find(|c| c.id == "cond_vpn_policy")
        .unwrap()
        .user_domains
        .push("catalog.example".to_string());
    assert!(!store.apply_strip_redundant_composite_parent_domains_v1());
    assert_eq!(
        store
            .conditions
            .iter()
            .find(|c| c.id == "cond_vpn_policy")
            .unwrap()
            .user_domains,
        vec!["catalog.example".to_string()]
    );
}

#[test]
fn condition_domain_round_trip_preserves_comments_and_never_populates_user_domains() {
    let mut store = RouterStoreData::factory_defaults();
    let initial_sections = serde_json::json!({
        "cond_rules": {
            ".type": "condition",
            ".name": "cond_rules",
            ".index": 0,
            "name": "Rules",
            "condition_type": "atomic",
            "domain": "// Streaming\nyoutube.com\ntwitch.tv // gaming",
            "user_domains": []
        }
    });
    let map = initial_sections.as_object().unwrap();
    store.import_from_json_sections(map);

    let cond = store
        .conditions
        .iter()
        .find(|c| c.id == "cond_rules")
        .unwrap();
    assert_eq!(
        cond.domains,
        vec!["youtube.com".to_string(), "twitch.tv".to_string()]
    );
    assert!(cond.user_domains.is_empty());

    let synced = sync_store_to_json_sections(&store, Some(&initial_sections));
    let synced_cond = synced.get("cond_rules").and_then(Value::as_object).unwrap();
    assert_eq!(
        synced_cond.get("domain").and_then(Value::as_str),
        Some("// Streaming\nyoutube.com\ntwitch.tv // gaming")
    );
    assert!(
        synced_cond.get("user_domains").is_none(),
        "empty user_domains must be omitted from config_sections.json"
    );
}

#[test]
fn deleting_condition_user_domains_stays_deleted_on_reimport() {
    let mut store = RouterStoreData::factory_defaults();
    let with_auto = serde_json::json!({
        "cond_rules": {
            ".type": "condition",
            ".name": "cond_rules",
            ".index": 0,
            "name": "Rules",
            "condition_type": "atomic",
            "domain": "example.com",
            "user_domains": ["auto-discovered.example"]
        }
    });
    let map1 = with_auto.as_object().unwrap();
    store.import_from_json_sections(map1);
    assert_eq!(
        store
            .conditions
            .iter()
            .find(|c| c.id == "cond_rules")
            .unwrap()
            .user_domains,
        vec!["auto-discovered.example".to_string()]
    );

    // User deletes all auto-detected domains from the textarea (key omitted/cleared in UI)
    let after_clear = serde_json::json!({
        "cond_rules": {
            ".type": "condition",
            ".name": "cond_rules",
            ".index": 0,
            "name": "Rules",
            "condition_type": "atomic",
            "domain": "example.com"
        }
    });
    let map2 = after_clear.as_object().unwrap();
    store.import_from_json_sections(map2);
    let cond = store
        .conditions
        .iter()
        .find(|c| c.id == "cond_rules")
        .unwrap();
    assert_eq!(cond.domains, vec!["example.com".to_string()]);
    assert!(cond.user_domains.is_empty());

    let synced = sync_store_to_json_sections(&store, Some(&with_auto));
    let synced_obj = synced.get("cond_rules").and_then(Value::as_object).unwrap();
    assert!(synced_obj.get("user_domains").is_none());
    assert_eq!(
        synced_obj.get("domain").and_then(Value::as_str),
        Some("example.com")
    );

    let mut reloaded = RouterStoreData::factory_defaults();
    reloaded.import_from_json_sections(synced.as_object().unwrap());
    let reloaded_cond = reloaded
        .conditions
        .iter()
        .find(|c| c.id == "cond_rules")
        .unwrap();
    assert_eq!(reloaded_cond.domains, vec!["example.com".to_string()]);
    assert!(reloaded_cond.user_domains.is_empty());
}

#[test]
fn separate_condition_domains_migration_cleans_beta17_duplicates() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_sep_dom_mig_{}_{}",
        std::process::id(),
        unix_now_secs()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sections_path = dir.join("config_sections.json");
    let state_path = dir.join("tachyon-state.json");

    std::fs::write(
        &sections_path,
        serde_json::to_string_pretty(&serde_json::json!({
            "cond_custom": {
                ".type": "condition",
                ".name": "cond_custom",
                ".index": 0,
                "domain": "// keep this comment\nyoutube.com\ntwitch.tv",
                "user_domains": ["youtube.com", "twitch.tv", "extra-auto.example"]
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let mut beta17_store = RouterStoreData::factory_defaults();
    beta17_store
        .applied_migrations
        .retain(|m| m != "separate_condition_domains_v1");
    beta17_store.conditions.push(TrafficCondition {
        id: "cond_custom".to_string(),
        enabled: true,
        name: "Custom".to_string(),
        condition_type: "atomic".to_string(),
        user_domains: vec![
            "youtube.com".to_string(),
            "twitch.tv".to_string(),
            "extra-auto.example".to_string(),
        ],
        ..Default::default()
    });
    std::fs::write(
        &state_path,
        serde_json::to_string_pretty(&beta17_store).unwrap(),
    )
    .unwrap();

    let app = AppState::load_or_create(&state_path).expect("load and migrate store");
    let loaded = app.data.blocking_read();
    let cond = loaded
        .conditions
        .iter()
        .find(|c| c.id == "cond_custom")
        .unwrap();
    assert_eq!(
        cond.domains,
        vec!["youtube.com".to_string(), "twitch.tv".to_string()]
    );
    assert_eq!(cond.user_domains, vec!["extra-auto.example".to_string()]);
    assert!(
        loaded
            .applied_migrations
            .iter()
            .any(|m| m == "separate_condition_domains_v1")
    );

    let updated_json: Value =
        serde_json::from_str(&std::fs::read_to_string(&sections_path).unwrap()).unwrap();
    let updated_cond = updated_json["cond_custom"].as_object().unwrap();
    assert_eq!(
        updated_cond.get("domain").and_then(Value::as_str),
        Some("// keep this comment\nyoutube.com\ntwitch.tv")
    );
    assert_eq!(
        updated_cond.get("user_domains"),
        Some(&serde_json::json!(["extra-auto.example"]))
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_outbound_source_awg31_deser_legacy_numbers_and_uci_import() {
    let legacy_json = serde_json::json!({
        "id": "src_legacy_awg",
        "name": "Legacy AWG",
        "source_type": "awg",
        "awg_keepalive": 25,
        "awg_h1": 12345,
        "awg_h2": 22345,
        "awg_h3": 32345,
        "awg_h4": 42345
    });
    let legacy: OutboundSource =
        serde_json::from_value(legacy_json).expect("deserialize legacy numeric AWG fields");
    assert_eq!(legacy.awg_keepalive, "25");
    assert_eq!(legacy.awg_h1, "12345");
    assert_eq!(legacy.awg_h4, "42345");
    assert!(legacy.awg_header_protection_key.is_empty());
    assert!(!legacy.awg_random_trailers);

    let uci = "\
config outbound_source 'awg31_src'
\toption enabled '1'
\toption source_type 'awg'
\toption wg_endpoint '198.51.100.77:51820'
\toption wg_private_key 'cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ='
\toption wg_peer_public_key 'QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI='
\toption wg_local_address '10.8.0.2/32, fd00::2/128'
\toption awg_version '3.1'
\toption awg_keepalive '25-35'
\toption awg_h1 '100-200'
\toption awg_h2 '300-400'
\toption awg_h3 '500-600'
\toption awg_h4 '700-800'
\toption awg_header_protection_key 'QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE='
\toption awg_content_padding_addition '10-100'
\toption awg_random_trailers '1'
\toption awg_disable_cookies '1'
\toption awg_rekey_after_time '100-120'
\toption awg_rekey_timeout '3-7'
\toption awg_reject_after_time '150-180'
\toption awg_keepalive_timeout '5-15'
\toption awg_max_handshake_attempts '15-20'
";
    let mut store = RouterStoreData::default();
    let blocks = parse_legacy_uci_blocks(uci);
    let imported = store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));
    assert!(imported >= 1);
    let src = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "awg31_src")
        .expect("imported awg31 source");
    assert_eq!(src.awg_keepalive, "25-35");
    assert_eq!(src.awg_h1, "100-200");
    assert_eq!(
        src.awg_header_protection_key,
        "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE="
    );
    assert_eq!(src.awg_content_padding_addition, "10-100");
    assert!(src.awg_random_trailers);
    assert!(src.awg_disable_cookies);
    assert_eq!(src.awg_rekey_after_time, "100-120");
    assert_eq!(src.awg_rekey_timeout, "3-7");
    assert_eq!(src.awg_reject_after_time, "150-180");
    assert_eq!(src.awg_keepalive_timeout, "5-15");
    assert_eq!(src.awg_max_handshake_attempts, "15-20");
}

#[test]
fn test_load_or_create_recovers_from_corrupt_store_using_lkg() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_lkg_recover_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let store_path = dir.join("tachyon.json");
    let lkg_path = dir.join("tachyon.known_good.json");

    let mut lkg_data = RouterStoreData::default();
    lkg_data.settings.listen_port = 1777;
    let lkg_raw = serde_json::to_string_pretty(&lkg_data).unwrap();
    std::fs::write(&lkg_path, &lkg_raw).unwrap();
    std::fs::write(&store_path, "{corrupt json").unwrap();

    let state = AppState::load_or_create(&store_path).expect("should recover from LKG");
    let guard = state.data.blocking_read();
    assert_eq!(guard.settings.listen_port, 1777);
    assert!(dir.join("tachyon.json.corrupt").exists());
    let healed_raw = std::fs::read_to_string(&store_path).unwrap();
    let healed: RouterStoreData = serde_json::from_str(&healed_raw).unwrap();
    assert_eq!(healed.settings.listen_port, 1777);

    drop(guard);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_load_or_create_recovers_missing_store_without_overwriting_invalid_backup() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_lkg_missing_primary_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let store_path = dir.join("tachyon.json");
    let lkg_path = dir.join("tachyon.known_good.json");

    let broken_backup = "{corrupt json";
    std::fs::write(&lkg_path, broken_backup).unwrap();
    assert!(AppState::load_or_create(&store_path).is_err());
    assert!(!store_path.exists());
    assert_eq!(std::fs::read_to_string(&lkg_path).unwrap(), broken_backup);

    let mut backup = RouterStoreData::default();
    backup.settings.listen_port = 1777;
    let backup_json = serde_json::to_string_pretty(&backup).unwrap();
    std::fs::write(&lkg_path, &backup_json).unwrap();

    let state = AppState::load_or_create(&store_path).expect("restore missing store");
    assert_eq!(state.data.blocking_read().settings.listen_port, 1777);
    assert!(
        state
            .live
            .blocking_read()
            .last_store_recovery_warning
            .is_some()
    );
    assert!(!dir.join("tachyon.json.corrupt").exists());
    let restored: RouterStoreData =
        serde_json::from_slice(&std::fs::read(&store_path).unwrap()).unwrap();
    assert_eq!(restored.settings.listen_port, 1777);
    assert_eq!(std::fs::read_to_string(&lkg_path).unwrap(), backup_json);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_fptn_access_token_uci_json_roundtrip_section_and_source() {
    let store = RouterStoreData {
        sections: vec![RoutingSection {
            id: "fptn_sec".to_string(),
            enabled: true,
            label: "FPTN Sec".to_string(),
            action: "fptn".to_string(),
            connection_type: "fptn".to_string(),
            fptn_access_token: "fptn:sec_tok_123".to_string(),
            fptn_sni: "sec.example.com".to_string(),
            fptn_bypass_method: "obfs".to_string(),
            fptn_preferred_server: "DE-1".to_string(),
            ..Default::default()
        }],
        outbound_sources: vec![OutboundSource {
            id: "fptn_src".to_string(),
            enabled: true,
            name: "FPTN Src".to_string(),
            source_type: "fptn".to_string(),
            fptn_access_token: "fptnb:src_tok_456".to_string(),
            fptn_sni: "src.example.com".to_string(),
            fptn_bypass_method: "sni".to_string(),
            fptn_preferred_server: "NL-1".to_string(),
            ..Default::default()
        }],
        ..Default::default()
    };

    let uci_json = sync_store_to_json_sections(&store, None);
    assert_eq!(uci_json["fptn_sec"]["access_token"], "fptn:sec_tok_123");
    assert_eq!(uci_json["fptn_sec"]["sni"], "sec.example.com");
    assert_eq!(uci_json["fptn_sec"]["bypass_method"], "obfs");
    assert_eq!(uci_json["fptn_sec"]["preferred_server"], "DE-1");
    assert_eq!(uci_json["fptn_src"]["access_token"], "fptnb:src_tok_456");
    assert_eq!(uci_json["fptn_src"]["sni"], "src.example.com");
    assert_eq!(uci_json["fptn_src"]["bypass_method"], "sni");
    assert_eq!(uci_json["fptn_src"]["preferred_server"], "NL-1");

    let mut blocks = Vec::new();
    for (sec_name, val) in uci_json.as_object().unwrap() {
        let obj = val.as_object().unwrap();
        let kind = obj
            .get(".type")
            .and_then(Value::as_str)
            .unwrap()
            .to_string();
        let mut blk = LegacyUciBlock {
            kind,
            name: sec_name.clone(),
            options: HashMap::new(),
            lists: HashMap::new(),
        };
        for (k, v) in obj {
            if k.starts_with('.') {
                continue;
            }
            match v {
                Value::String(s) => {
                    blk.options.insert(k.clone(), s.clone());
                }
                Value::Array(arr) => {
                    let list: Vec<String> = arr
                        .iter()
                        .filter_map(Value::as_str)
                        .map(String::from)
                        .collect();
                    blk.lists.insert(k.clone(), list);
                }
                _ => {}
            }
        }
        blocks.push(blk);
    }

    let mut restored = RouterStoreData::default();
    restored.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));
    let r_sec = restored
        .sections
        .iter()
        .find(|s| s.id == "fptn_sec")
        .expect("restored fptn_sec");
    assert_eq!(r_sec.fptn_access_token, "fptn:sec_tok_123");
    assert_eq!(r_sec.fptn_sni, "sec.example.com");
    assert_eq!(r_sec.fptn_bypass_method, "obfs");
    assert_eq!(r_sec.fptn_preferred_server, "DE-1");

    let r_src = restored
        .outbound_sources
        .iter()
        .find(|s| s.id == "fptn_src")
        .expect("restored fptn_src");
    assert_eq!(r_src.fptn_access_token, "fptnb:src_tok_456");
    assert_eq!(r_src.fptn_sni, "src.example.com");
    assert_eq!(r_src.fptn_bypass_method, "sni");
    assert_eq!(r_src.fptn_preferred_server, "NL-1");
}

#[test]
fn test_routed_dns_server_and_dns_type_json_sections_roundtrip() {
    let mut store = RouterStoreData::factory_defaults();
    let scalar_json = serde_json::json!({
        "bypass_routed": {
            ".type": "section",
            ".name": "bypass_routed",
            ".index": 0,
            "label": "Bypass LAN DoH",
            "action": "bypass",
            "connection_type": "bypass",
            "enabled": "1",
            "source_ip_cidr": ["192.168.1.50"],
            "routed_dns_enabled": "1",
            "routed_dns_use_global": "1",
            "routed_dns_type": "doh",
            "routed_dns_server": "https://dns.google/dns-query"
        },
        "custom_dot": {
            ".type": "section",
            ".name": "custom_dot",
            ".index": 1,
            "label": "Custom DoT",
            "action": "dns",
            "connection_type": "dns",
            "enabled": "1",
            "dns_type": "dot",
            "dns_upstream_mode": "parallel",
            "dns_server": ["1.1.1.1"]
        }
    });

    store.import_from_json_sections(scalar_json.as_object().unwrap());

    let sec_bypass = store
        .sections
        .iter()
        .find(|s| s.id == "bypass_routed")
        .expect("bypass_routed section");
    assert!(sec_bypass.routed_dns_enabled);
    assert!(sec_bypass.routed_dns_use_global);
    assert_eq!(sec_bypass.routed_dns_type, "doh");
    assert_eq!(
        sec_bypass.routed_dns_servers,
        vec!["https://dns.google/dns-query".to_string()]
    );

    let sec_dot = store
        .sections
        .iter()
        .find(|s| s.id == "custom_dot")
        .expect("custom_dot section");
    assert_eq!(sec_dot.dns_type, "dot");
    assert_eq!(sec_dot.dns_upstream_mode, "parallel");
    assert_eq!(sec_dot.dns_servers, vec!["1.1.1.1".to_string()]);

    let synced_scalar = sync_store_to_json_sections(&store, Some(&scalar_json));
    assert_eq!(
        synced_scalar["bypass_routed"]["routed_dns_server"],
        serde_json::json!(["https://dns.google/dns-query"])
    );
    assert_eq!(synced_scalar["custom_dot"]["dns_type"], "dot");
    assert_eq!(synced_scalar["custom_dot"]["dns_upstream_mode"], "parallel");
    assert_eq!(
        synced_scalar["custom_dot"]["dns_server"],
        serde_json::json!(["1.1.1.1"])
    );

    let multi_json = serde_json::json!({
        "bypass_routed": {
            ".type": "section",
            ".name": "bypass_routed",
            ".index": 0,
            "label": "Bypass LAN DoH",
            "action": "bypass",
            "connection_type": "bypass",
            "enabled": "1",
            "source_ip_cidr": ["192.168.1.50"],
            "routed_dns_enabled": "1",
            "routed_dns_type": "doh",
            "routed_dns_server": [
                "https://dns.google/dns-query",
                "https://1.1.1.1/dns-query"
            ]
        }
    });
    store.import_from_json_sections(multi_json.as_object().unwrap());
    let sec_multi = store
        .sections
        .iter()
        .find(|s| s.id == "bypass_routed")
        .expect("bypass_routed multi");
    assert_eq!(
        sec_multi.routed_dns_servers,
        vec![
            "https://dns.google/dns-query".to_string(),
            "https://1.1.1.1/dns-query".to_string()
        ]
    );
    let synced_multi = sync_store_to_json_sections(&store, Some(&multi_json));
    assert_eq!(
        synced_multi["bypass_routed"]["routed_dns_server"],
        serde_json::json!(["https://dns.google/dns-query", "https://1.1.1.1/dns-query"])
    );

    let cleared_json = serde_json::json!({
        "bypass_routed": {
            ".type": "section",
            ".name": "bypass_routed",
            ".index": 0,
            "label": "Bypass LAN DoH",
            "action": "bypass",
            "connection_type": "bypass",
            "enabled": "1",
            "source_ip_cidr": ["192.168.1.50"],
            "routed_dns_enabled": "0"
        }
    });
    store.import_from_json_sections(cleared_json.as_object().unwrap());
    let sec_cleared = store
        .sections
        .iter()
        .find(|s| s.id == "bypass_routed")
        .expect("bypass_routed cleared");
    assert!(sec_cleared.routed_dns_servers.is_empty());
    assert!(!sec_cleared.routed_dns_use_global);
    let synced_cleared = sync_store_to_json_sections(&store, Some(&multi_json));
    assert!(
        synced_cleared["bypass_routed"]
            .get("routed_dns_server")
            .is_none(),
        "cleared routed_dns_server must not resurrect from existing sections"
    );
}

#[test]
fn test_balancer_interrupt_and_pick_fastest_persistence_and_defaults() {
    let mut store = RouterStoreData::default();
    let initial_json = serde_json::json!({
        "bal_least_on": {
            ".type": "balancer",
            ".name": "bal_least_on",
            ".index": 0,
            "name": "Least On",
            "balancer_type": "urltest",
            "mode": "least_test",
            "enabled": "1",
            "interrupt_exist_connections": "1"
        },
        "bal_stability_on": {
            ".type": "balancer",
            ".name": "bal_stability_on",
            ".index": 1,
            "name": "Stability On",
            "balancer_type": "urltest",
            "mode": "stability",
            "enabled": "1",
            "interrupt_exist_connections": "1"
        },
        "bal_least_off": {
            ".type": "balancer",
            ".name": "bal_least_off",
            ".index": 2,
            "name": "Least Off",
            "balancer_type": "urltest",
            "mode": "least_test",
            "enabled": "1",
            "interrupt_exist_connections": "0"
        },
        "bal_prio_explicit": {
            ".type": "balancer",
            ".name": "bal_prio_explicit",
            ".index": 3,
            "name": "Priority Explicit",
            "balancer_type": "priority",
            "enabled": "1",
            "pick_fastest": "0",
            "interrupt_exist_connections": "1"
        },
        "bal_stability_default": {
            ".type": "balancer",
            ".name": "bal_stability_default",
            ".index": 4,
            "name": "Stability Default",
            "balancer_type": "urltest",
            "mode": "stability",
            "enabled": "1"
        },
        "bal_least_default": {
            ".type": "balancer",
            ".name": "bal_least_default",
            ".index": 5,
            "name": "Least Default",
            "balancer_type": "urltest",
            "mode": "least_test",
            "enabled": "1"
        },
        "bal_prio_default": {
            ".type": "balancer",
            ".name": "bal_prio_default",
            ".index": 6,
            "name": "Priority Default",
            "balancer_type": "priority",
            "enabled": "1"
        }
    });

    let imported = store.import_from_json_sections(initial_json.as_object().unwrap());
    assert!(imported >= 7);

    fn find<'a>(s: &'a RouterStoreData, id: &str) -> &'a BalancerConfig {
        s.balancers
            .iter()
            .find(|b| b.id == id)
            .unwrap_or_else(|| panic!("missing balancer {id}"))
    }

    assert!(find(&store, "bal_least_on").interrupt_exist_connections);
    assert!(find(&store, "bal_stability_on").interrupt_exist_connections);
    assert!(!find(&store, "bal_least_off").interrupt_exist_connections);
    assert!(find(&store, "bal_prio_explicit").interrupt_exist_connections);
    assert!(!find(&store, "bal_prio_explicit").pick_fastest);
    assert!(!find(&store, "bal_stability_default").interrupt_exist_connections);
    assert!(find(&store, "bal_least_default").interrupt_exist_connections);
    assert!(find(&store, "bal_prio_default").interrupt_exist_connections);
    assert!(find(&store, "bal_prio_default").pick_fastest);

    let synced = sync_store_to_json_sections(&store, Some(&initial_json));
    assert_eq!(synced["bal_least_on"]["interrupt_exist_connections"], "1");
    assert_eq!(
        synced["bal_stability_on"]["interrupt_exist_connections"],
        "1"
    );
    assert_eq!(synced["bal_least_off"]["interrupt_exist_connections"], "0");
    assert_eq!(
        synced["bal_prio_explicit"]["interrupt_exist_connections"],
        "1"
    );
    assert_eq!(synced["bal_prio_explicit"]["pick_fastest"], "0");
    assert_eq!(
        synced["bal_stability_default"]["interrupt_exist_connections"],
        "0"
    );
    assert_eq!(
        synced["bal_least_default"]["interrupt_exist_connections"],
        "1"
    );
    assert_eq!(
        synced["bal_prio_default"]["interrupt_exist_connections"],
        "1"
    );
    assert_eq!(synced["bal_prio_default"]["pick_fastest"], "1");

    let mut reimported = RouterStoreData::default();
    reimported.import_from_json_sections(synced.as_object().unwrap());
    assert!(find(&reimported, "bal_least_on").interrupt_exist_connections);
    assert!(find(&reimported, "bal_stability_on").interrupt_exist_connections);
    assert!(!find(&reimported, "bal_least_off").interrupt_exist_connections);
    assert!(find(&reimported, "bal_prio_explicit").interrupt_exist_connections);
    assert!(!find(&reimported, "bal_prio_explicit").pick_fastest);
}

#[test]
fn test_yacd_secret_key_cleared_on_reset_omitted_fields() {
    let mut store = RouterStoreData::default();
    store.settings.enable_yacd = true;
    store.settings.enable_yacd_wan_access = false;
    store.settings.yacd_secret_key = "legacy-secret".to_string();

    let payload = serde_json::json!({
        "settings": {
            ".type": "settings",
            ".name": "settings",
            "enable_yacd": "1",
            "enable_yacd_wan_access": "0"
        }
    });
    let imported = store.import_from_json_sections(payload.as_object().unwrap());
    assert!(imported >= 1);
    assert!(store.settings.enable_yacd);
    assert!(!store.settings.enable_yacd_wan_access);
    assert!(
        store.settings.yacd_secret_key.is_empty(),
        "omitted yacd_secret_key must be cleared during JSON sections save"
    );
}

#[cfg(feature = "tg-bot")]
#[test]
fn test_telegram_marker_style_imported_and_cleared_when_omitted() {
    let mut store = RouterStoreData::default();

    let with_style = serde_json::json!({
        "telegram": {
            ".type": "telegram",
            ".name": "telegram",
            "enabled": "1",
            "marker_style": " emoji "
        }
    });
    let imported = store.import_from_json_sections(with_style.as_object().unwrap());
    assert!(imported >= 1);
    assert_eq!(store.telegram.marker_style, "emoji");

    let without_style = serde_json::json!({
        "telegram": {
            ".type": "telegram",
            ".name": "telegram",
            "enabled": "1"
        }
    });
    let imported = store.import_from_json_sections(without_style.as_object().unwrap());
    assert!(imported >= 1);
    assert!(
        store.telegram.marker_style.is_empty(),
        "omitted marker_style must fall back to text markers"
    );
}

#[test]
fn test_section_failover_toggle_omitted_dns_fallback_and_dashboard_filter_roundtrip() {
    let mut store = RouterStoreData::default();
    store.settings.section_failover_enabled = true;
    store.settings.section_failover_threshold = 3;
    store.settings.dns_fallback_servers = vec!["1.0.0.1".to_string(), "77.88.8.1".to_string()];
    store.settings.fallback_dns_server = "1.0.0.1".to_string();

    let payload = serde_json::json!({
        "settings": {
            ".type": "settings",
            ".name": "settings",
            "section_failover_enabled": "0",
            "section_failover_threshold": "5",
            "wan_failover_failure_threshold": "4",
            "wan_failover_recovery_threshold": "6"
        },
        "main": {
            ".type": "section",
            ".name": "main",
            "label": "Main",
            "action": "connection",
            "dashboard_filter_mode": "include",
            "dashboard_include_outbounds": ["DE #1", "NL #2"]
        }
    });

    let imported = store.import_from_json_sections(payload.as_object().unwrap());
    assert_eq!(imported, 2);
    assert!(!store.settings.section_failover_enabled);
    assert_eq!(store.settings.section_failover_threshold, 5);
    assert_eq!(store.settings.wan_failover_failure_threshold, 4);
    assert_eq!(store.settings.wan_failover_recovery_threshold, 6);
    assert!(
        store.settings.dns_fallback_servers.is_empty(),
        "omitted dns_fallback_server must stay empty after reset_omitted_fields save"
    );
    assert!(store.settings.fallback_dns_server.is_empty());

    let main_sec = store
        .sections
        .iter()
        .find(|s| s.id == "main")
        .expect("main section");
    assert_eq!(main_sec.dashboard_filter_mode, "include");
    assert_eq!(
        main_sec.dashboard_include_outbounds,
        vec!["DE #1".to_string(), "NL #2".to_string()]
    );

    let exported = store.to_json_sections(None);
    assert_eq!(exported["main"]["dashboard_filter_mode"], "include");
    assert_eq!(
        exported["main"]["dashboard_include_outbounds"],
        serde_json::json!(["DE #1", "NL #2"])
    );
}

#[test]
fn test_ai_watchdog_settings_and_log_level_json_sections_roundtrip() {
    let mut store = RouterStoreData::default();
    assert!(!store.settings.ai_adaptive_intervals_enabled);
    assert!(!store.settings.ai_anomaly_detection_enabled);

    let payload = serde_json::json!({
        "settings": {
            ".type": "settings",
            ".name": "settings",
            "log_level": "error",
            "ai_adaptive_intervals_enabled": "1",
            "ai_anomaly_detection_enabled": "1",
            "ai_anomaly_reconnect_threshold": "12",
            "ai_reload_dedup_enabled": "0",
            "qos_priority_engine": "cake"
        }
    });

    store.import_from_json_sections(payload.as_object().unwrap());
    assert_eq!(store.settings.log_level, "error");
    assert!(store.settings.ai_adaptive_intervals_enabled);
    assert!(store.settings.ai_anomaly_detection_enabled);
    assert_eq!(store.settings.ai_anomaly_reconnect_threshold, 12);
    assert!(!store.settings.ai_reload_dedup_enabled);
    assert_eq!(store.settings.qos_priority_engine, "cake");

    let exported = store.to_json_sections(None);
    let mut reloaded = RouterStoreData::default();
    reloaded.import_from_json_sections(exported.as_object().unwrap());
    assert_eq!(reloaded.settings.log_level, "error");
    assert!(reloaded.settings.ai_adaptive_intervals_enabled);
    assert!(reloaded.settings.ai_anomaly_detection_enabled);
    assert_eq!(reloaded.settings.ai_anomaly_reconnect_threshold, 12);
    assert!(!reloaded.settings.ai_reload_dedup_enabled);
    assert_eq!(reloaded.settings.qos_priority_engine, "cake");
}

#[test]
fn test_tolerant_load_dedups_conflicting_alias_keys_without_lkg_fallback() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_dir = std::env::temp_dir().join(format!(
        "tachyon-alias-dedup-{}-{nonce}",
        std::process::id()
    ));
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");
    let store_path = tmp_dir.join("tachyon.json");
    let lkg_path = tmp_dir.join("tachyon.known_good.json");

    // `known_good` has older section list; primary store has new UI edits + duplicate `label` & `name`.
    let lkg_store = RouterStoreData::default();
    std::fs::write(&lkg_path, serde_json::to_string_pretty(&lkg_store).unwrap())
        .expect("write known_good");

    let mut primary_val = serde_json::to_value(RouterStoreData::default()).unwrap();
    let mut custom_sec = serde_json::to_value(RoutingSection {
        id: "CustomUI".to_string(),
        enabled: true,
        label: "New UI Section".to_string(),
        connection_type: "desync".to_string(),
        action: "desync".to_string(),
        ..Default::default()
    })
    .unwrap();
    custom_sec
        .as_object_mut()
        .unwrap()
        .insert("name".to_string(), serde_json::json!("Legacy Name"));
    primary_val["sections"]
        .as_array_mut()
        .unwrap()
        .push(custom_sec);

    let mut custom_cond = serde_json::to_value(TrafficCondition {
        id: "cond_ui".to_string(),
        enabled: true,
        name: "UI Cond".to_string(),
        condition_type: "atomic".to_string(),
        community_lists: vec!["youtube".to_string()],
        ..Default::default()
    })
    .unwrap();
    custom_cond
        .as_object_mut()
        .unwrap()
        .insert("label".to_string(), serde_json::json!("Old Label"));
    primary_val["conditions"]
        .as_array_mut()
        .unwrap()
        .push(custom_cond);

    let mut custom_bal = serde_json::to_value(BalancerConfig {
        id: "bal_ui".to_string(),
        enabled: true,
        name: "Sticky Bal".to_string(),
        balancer_type: "urltest".to_string(),
        mode: "sticky".to_string(),
        ..Default::default()
    })
    .unwrap();
    custom_bal
        .as_object_mut()
        .unwrap()
        .insert("label".to_string(), serde_json::json!("Sticky Label"));
    primary_val["balancers"]
        .as_array_mut()
        .unwrap()
        .push(custom_bal);

    std::fs::write(&store_path, serde_json::to_string(&primary_val).unwrap())
        .expect("write primary store");

    let state = AppState::load_or_create(&store_path).expect("load_or_create must recover aliases");
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    rt.block_on(async {
        let d = state.data.read().await;
        assert!(
            d.sections
                .iter()
                .any(|s| s.id == "CustomUI" && s.label == "New UI Section"),
            "new UI section must be preserved without rolling back to known_good"
        );
        assert!(
            d.conditions
                .iter()
                .any(|c| c.id == "cond_ui" && c.community_lists == vec!["youtube"]),
            "new UI condition must be preserved"
        );
        assert!(
            d.balancers
                .iter()
                .any(|b| b.id == "bal_ui" && b.name == "Sticky Bal"),
            "new UI balancer must be preserved"
        );
        let live = state.live.read().await;
        assert!(live.last_store_recovery_warning.is_none());
    });

    let cleaned_raw = std::fs::read_to_string(&store_path).expect("read normalized file");
    serde_json::from_str::<RouterStoreData>(&cleaned_raw)
        .expect("rewritten store must parse cleanly in strict mode");
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_load_or_create_heals_ui_disable_quic_enum_without_lkg_rollback() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_dir =
        std::env::temp_dir().join(format!("tachyon-quic-heal-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");
    let store_path = tmp_dir.join("tachyon.json");
    let lkg_path = tmp_dir.join("tachyon.known_good.json");

    // known_good is older and differs from the primary store; the primary carries
    // the UI enum string under the boolean `disable_quic` field.
    let mut lkg_store = RouterStoreData::default();
    lkg_store.sections[0].label = "stale known_good".to_string();
    std::fs::write(&lkg_path, serde_json::to_string_pretty(&lkg_store).unwrap())
        .expect("write known_good");

    let mut primary_val = serde_json::to_value(RouterStoreData::default()).unwrap();
    primary_val["sections"][0]["label"] = json!("primary edit kept");
    primary_val["settings"]["disable_quic"] = json!("tunneled");
    std::fs::write(&store_path, serde_json::to_string(&primary_val).unwrap())
        .expect("write primary store");
    let lkg_before = std::fs::read(&lkg_path).unwrap();

    let state =
        AppState::load_or_create(&store_path).expect("store with UI disable_quic enum must load");
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    rt.block_on(async {
        let d = state.data.read().await;
        assert_eq!(
            d.sections[0].label, "primary edit kept",
            "UI enum value must not trigger a known_good rollback"
        );
        assert!(d.settings.disable_quic);
        assert_eq!(d.settings.disable_quic_mode, "tunneled");
        let live = state.live.read().await;
        assert!(live.last_store_recovery_warning.is_none());
    });
    assert_eq!(
        std::fs::read(&lkg_path).unwrap(),
        lkg_before,
        "known_good must stay untouched"
    );
    let healed = std::fs::read_to_string(&store_path).expect("read healed store");
    let typed: RouterStoreData =
        serde_json::from_str(&healed).expect("healed store must parse strictly");
    assert!(typed.settings.disable_quic);
    assert_eq!(typed.settings.disable_quic_mode, "tunneled");

    // Same heal without any known_good at all: startup must not fail.
    let store_only = tmp_dir.join("no-lkg").join("tachyon.json");
    std::fs::create_dir_all(store_only.parent().unwrap()).expect("create dir");
    let mut off_val = serde_json::to_value(RouterStoreData::default()).unwrap();
    off_val["settings"]["disable_quic"] = json!("off");
    std::fs::write(&store_only, serde_json::to_string(&off_val).unwrap())
        .expect("write store without lkg");
    let state2 =
        AppState::load_or_create(&store_only).expect("enum store without known_good must load");
    let rt2 = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    rt2.block_on(async {
        let d = state2.data.read().await;
        assert!(!d.settings.disable_quic);
        assert_eq!(d.settings.disable_quic_mode, "off");
    });
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_corrupt_store_preserves_rejected_backup_and_sets_recovery_warning() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_dir = std::env::temp_dir().join(format!(
        "tachyon-corrupt-backup-{}-{nonce}",
        std::process::id()
    ));
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");
    let store_path = tmp_dir.join("tachyon.json");
    let lkg_path = tmp_dir.join("tachyon.known_good.json");

    std::fs::write(
        &lkg_path,
        serde_json::to_string(&RouterStoreData::default()).unwrap(),
    )
    .expect("write known_good");
    std::fs::write(&store_path, "{broken json").expect("write broken store");

    let state = AppState::load_or_create(&store_path).expect("recover from known_good");
    assert!(tmp_dir.join("tachyon.json.corrupt").exists());
    let has_rejected = std::fs::read_dir(&tmp_dir).unwrap().flatten().any(|e| {
        e.file_name()
            .to_string_lossy()
            .starts_with("tachyon.json.rejected.")
    });
    assert!(has_rejected, "rejected store snapshot must be preserved");
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    rt.block_on(async {
        let live = state.live.read().await;
        assert!(live.last_store_recovery_warning.is_some());
    });
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_external_disk_edit_detection_and_reload_from_disk() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_dir =
        std::env::temp_dir().join(format!("tachyon-ext-edit-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");
    let store_path = tmp_dir.join("tachyon.json");

    let state = AppState::load_or_create(&store_path).expect("init store");
    assert!(!state.is_disk_modified_externally());

    let raw = std::fs::read_to_string(&store_path).expect("read initial store");
    let mut parsed: RouterStoreData = serde_json::from_str(&raw).expect("parse initial");
    parsed.settings.log_level = "debug".to_string();
    std::fs::write(&store_path, serde_json::to_string_pretty(&parsed).unwrap())
        .expect("write external edit");

    assert!(
        state.is_disk_modified_externally(),
        "external modification on disk must be detected"
    );
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    rt.block_on(async {
        let reloaded = state
            .reload_from_disk()
            .await
            .expect("reload_from_disk succeeds");
        assert!(reloaded);
        assert!(!state.is_disk_modified_externally());
        let d = state.data.read().await;
        assert_eq!(d.settings.log_level, "debug");
    });
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_store_reload_reads_disk_after_pending_writer_finishes() {
    use std::future::{Future, poll_fn};
    use std::task::Poll;

    let tmp_dir = std::env::temp_dir().join(format!(
        "tachyon-reload-order-{}-{}",
        std::process::id(),
        crate::crypto_gen::generate_hex(4)
    ));
    let state = AppState::load_or_create(tmp_dir.join("tachyon.json")).expect("init store");

    let mut writer = state.data.write().await;
    writer.settings.log_level = "debug".to_owned();
    write_store_json_if_changed(&state.path, &writer).expect("save first version");

    // Poll while the writer holds the lock, so the ordering is deterministic.
    let mut reload = std::pin::pin!(state.reload_from_disk());
    poll_fn(|cx| {
        assert!(reload.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;

    writer.settings.log_level = "warn".to_owned();
    write_store_json_if_changed(&state.path, &writer).expect("save newer version");
    drop(writer);

    assert!(reload.await.expect("reload"));
    assert_eq!(state.data.read().await.settings.log_level, "warn");
    assert!(!state.is_disk_modified_externally());
    std::fs::remove_dir_all(tmp_dir).expect("clean test files");
}

#[tokio::test]
async fn test_reload_from_disk_skips_unchanged_file_without_write_lock_or_gen_bump() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "tachyon-reload-noop-{}-{}",
        std::process::id(),
        crate::crypto_gen::generate_hex(4)
    ));
    let store_path = tmp_dir.join("tachyon.yaml");
    let state = AppState::load_or_create(&store_path).expect("init yaml store");
    let gen0 = state.store_generation();

    // Hold a shared read lock: if reload_from_disk tries to take data.write(), it will deadlock/timeout.
    let read_guard = state.data.read().await;
    let reloaded = tokio::time::timeout(
        std::time::Duration::from_millis(200),
        state.reload_from_disk(),
    )
    .await
    .expect("unchanged reload_from_disk must return before taking write lock")
    .expect("reload_from_disk succeeds");
    assert!(!reloaded, "unchanged file must return Ok(false)");
    assert_eq!(
        state.store_generation(),
        gen0,
        "unchanged reload_from_disk must not bump store_generation"
    );
    drop(read_guard);

    // External edit must still be detected and reloaded.
    let raw = std::fs::read_to_string(&store_path).expect("read yaml");
    let updated = format!("# external edit marker\n{raw}");
    std::fs::write(&store_path, updated).expect("write external edit");
    let reloaded_after_edit = state
        .reload_from_disk()
        .await
        .expect("reload after external edit");
    assert!(reloaded_after_edit);
    assert_eq!(state.store_generation(), gen0 + 1);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_entware_dns_defaults_and_backward_compat_deserialization() {
    let defaults = GlobalSettings::default();
    assert_eq!(defaults.entware_dns_mode, "redirect");
    assert_eq!(defaults.entware_dns_port, 1053);

    let mut val = serde_json::to_value(&defaults).expect("serialize settings");
    let obj = val.as_object_mut().expect("settings object");
    obj.remove("entware_dns_mode");
    obj.remove("entware_dns_port");

    let restored: GlobalSettings =
        serde_json::from_value(val).expect("deserialize legacy settings without entware fields");
    assert_eq!(restored.entware_dns_mode, "redirect");
    assert_eq!(restored.entware_dns_port, 1053);
}

#[test]
fn test_priority_balancer_import_and_outbound_jsons_roundtrip() {
    let uci = concat!(
        "config balancer 'bal_prio'\n",
        "\toption enabled '1'\n",
        "\toption name 'Priority'\n",
        "\toption balancer_type 'priority'\n",
        "\toption mode 'least_test'\n",
        "\tlist outbound_group_levels 'src_a'\n",
        "\n",
        "config outbound_source 'src_oj'\n",
        "\toption enabled '1'\n",
        "\toption name 'RawOutbounds'\n",
        "\toption source_type 'outbound_json'\n",
        "\tlist outbound_jsons '{\"type\":\"socks\",\"tag\":\"s1\",\"server\":\"127.0.0.1\",\"server_port\":1080}'\n",
        "\n",
        "config outbound_source 'src_mq'\n",
        "\toption enabled '1'\n",
        "\toption name 'MasqueNode'\n",
        "\toption source_type 'masque'\n",
        "\toption server '162.159.198.1'\n",
        "\toption masque_profile 'cloudflare'\n",
        "\toption masque_private_key 'PRIV_KEY_VAL'\n",
        "\toption masque_vhttp_mode 'auto'\n",
        "\toption masque_sni 'www.apple.com'\n",
    );

    let tmp_dir = std::env::temp_dir().join(format!("tachyon_prio_masque_{}", std::process::id()));
    let sub_dir = tmp_dir.join("subscriptions");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&sub_dir).expect("mkdir sub");
    let uci_path = tmp_dir.join("tachyon");
    std::fs::write(&uci_path, uci).expect("write uci");

    let mut data = RouterStoreData::default();
    let imported = data.import_legacy_router_files_with_cache(&[uci_path.as_path()], &sub_dir);
    let _ = std::fs::remove_dir_all(&tmp_dir);
    assert_eq!(imported, 3);
    let bal = data
        .balancers
        .iter()
        .find(|b| b.id == "bal_prio")
        .expect("priority balancer");
    assert_eq!(bal.balancer_type, "priority");
    assert_eq!(bal.mode, "priority");

    let oj = data
        .outbound_sources
        .iter()
        .find(|s| s.id == "src_oj")
        .expect("outbound_json source");
    assert_eq!(oj.outbound_jsons.len(), 1);

    let mq = data
        .outbound_sources
        .iter()
        .find(|s| s.id == "src_mq")
        .expect("masque source");
    assert_eq!(mq.masque_profile, "cloudflare");
    assert_eq!(mq.masque_private_key, "PRIV_KEY_VAL");
    assert_eq!(mq.masque_vhttp_mode, "auto");
    assert_eq!(mq.masque_sni, "www.apple.com");
    assert!(mq.masque_vhttp);

    let uci_json = sync_store_to_json_sections(&data, None);
    assert_eq!(
        uci_json["src_oj"]["outbound_jsons"],
        json!([r#"{"type":"socks","tag":"s1","server":"127.0.0.1","server_port":1080}"#])
    );
    assert_eq!(uci_json["src_mq"]["masque_private_key"], "PRIV_KEY_VAL");
    assert_eq!(uci_json["src_mq"]["masque_vhttp_mode"], "auto");
    assert_eq!(uci_json["src_mq"]["masque_sni"], "www.apple.com");

    let mut reimported = RouterStoreData::default();
    reimported.import_from_json_sections(uci_json.as_object().expect("uci_json object"));
    let oj2 = reimported
        .outbound_sources
        .iter()
        .find(|s| s.id == "src_oj")
        .expect("reimported oj");
    assert_eq!(oj2.outbound_jsons.len(), 1);
    let mq2 = reimported
        .outbound_sources
        .iter()
        .find(|s| s.id == "src_mq")
        .expect("reimported mq");
    assert_eq!(mq2.masque_private_key, "PRIV_KEY_VAL");
    assert_eq!(mq2.masque_sni, "www.apple.com");
}

#[test]
fn test_masque_configs_batch_uci_and_json_roundtrip() {
    let mut entries_uci = String::new();
    for i in 0..20 {
        let entry = serde_json::json!({
            "name": format!("Warp AMS #{i} (node)"),
            "server": format!("162.159.198.{}", 1 + (i % 4)),
            "server_port": 4443 + i,
            "profile": "cloudflare",
            "private_key": format!("SYNTH_PRIV_{i}"),
            "public_key": "SYNTH_PUB",
            "ip": "172.16.0.2/32",
            "mtu": 1280,
            "vhttp": "auto",
            "sni": "www.apple.com"
        })
        .to_string();
        entries_uci.push_str(&format!("\tlist masque_configs '{entry}'\n"));
    }
    let uci = format!(
        "config outbound_source 'src_mq_batch'\n\
         \toption enabled '1'\n\
         \toption name 'Warp Batch'\n\
         \toption source_type 'masque'\n\
         {entries_uci}\n\
         config outbound_source 'src_mq_single'\n\
         \toption enabled '1'\n\
         \toption name 'Single Masque'\n\
         \toption source_type 'masque'\n\
         \toption server '162.159.198.10'\n\
         \toption server_port '443'\n\
         \toption masque_private_key 'SYNTH_SINGLE_PRIV'\n"
    );

    let tmp_dir =
        std::env::temp_dir().join(format!("tachyon_masque_configs_rt_{}", std::process::id()));
    let sub_dir = tmp_dir.join("subscriptions");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&sub_dir).expect("mkdir sub");
    let uci_path = tmp_dir.join("tachyon");
    std::fs::write(&uci_path, &uci).expect("write uci");

    let mut data = RouterStoreData::default();
    let imported = data.import_legacy_router_files_with_cache(&[uci_path.as_path()], &sub_dir);
    let _ = std::fs::remove_dir_all(&tmp_dir);
    assert_eq!(imported, 2);

    let batch = data
        .outbound_sources
        .iter()
        .find(|s| s.id == "src_mq_batch")
        .expect("batch source");
    assert_eq!(batch.masque_configs.len(), 20);
    assert!(batch.masque_configs[0].contains("Warp AMS #0 (node)"));

    let single = data
        .outbound_sources
        .iter()
        .find(|s| s.id == "src_mq_single")
        .expect("single source");
    assert!(single.masque_configs.is_empty());
    assert_eq!(single.server, "162.159.198.10");

    let uci_json = sync_store_to_json_sections(&data, None);
    assert_eq!(
        uci_json["src_mq_batch"]["masque_configs"]
            .as_array()
            .map(Vec::len),
        Some(20)
    );
    let mut reimported = RouterStoreData::default();
    reimported.import_from_json_sections(uci_json.as_object().expect("uci_json object"));
    let batch2 = reimported
        .outbound_sources
        .iter()
        .find(|s| s.id == "src_mq_batch")
        .expect("reimported batch");
    assert_eq!(batch2.masque_configs.len(), 20);
    assert_eq!(batch2.masque_configs, batch.masque_configs);

    let serialized = serde_json::to_string(&reimported).expect("json serialize");
    let reparsed: RouterStoreData = serde_json::from_str(&serialized).expect("json deserialize");
    let batch3 = reparsed
        .outbound_sources
        .iter()
        .find(|s| s.id == "src_mq_batch")
        .expect("reparsed batch");
    assert_eq!(batch3.masque_configs.len(), 20);
}

#[test]
fn masque_rename_identity_takes_precedence_after_reordering() {
    let entry = |name: &str, server: &str| {
        serde_json::json!({"name": name, "server": server, "profile": "standard"}).to_string()
    };
    let old_source = OutboundSource {
        id: "masque".into(),
        source_type: "masque".into(),
        masque_configs: vec![
            entry("Old", "192.0.2.1"),
            entry("Removed", "192.0.2.2"),
            entry("Kept", "192.0.2.3"),
        ],
        ..Default::default()
    };
    let mut store = RouterStoreData {
        outbound_sources: vec![OutboundSource {
            masque_configs: vec![
                entry("New", "192.0.2.4"),
                entry("Kept", "192.0.2.3"),
                entry("Renamed", "192.0.2.1"),
            ],
            ..old_source.clone()
        }],
        sections: vec![RoutingSection {
            outbound_source_refs: vec![old_source.id.clone()],
            active_selected_tag: "Old".into(),
            outbound_group_levels: vec!["srv:Old".into()],
            ..Default::default()
        }],
        ..Default::default()
    };

    store.reconcile_masque_node_renames(&HashMap::from([(old_source.id.clone(), old_source)]));
    assert_eq!(store.sections[0].active_selected_tag, "Renamed");
    assert_eq!(store.sections[0].outbound_group_levels, ["srv:Renamed"]);
}

#[test]
fn test_masque_node_rename_preserves_section_priority_and_active_selected_tag() {
    const PRIV1: &str = "MHcCAQEEIOd1qcwKASKZvJb1uDMVnmaIysWqdGoALfrCSnbKcuDIoAoGCCqGSM49AwEHoUQDQgAE2GhRYmZqGqYy6FMv1Lm8GFLFFP3wiGLd81r8+JguIDITzOL293GUkdrLQdBAdu43GY89iH40I/Me72aCh8GKQw==";
    const PUB1: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE2GhRYmZqGqYy6FMv1Lm8GFLFFP3wiGLd81r8+JguIDITzOL293GUkdrLQdBAdu43GY89iH40I/Me72aCh8GKQw==";
    const PRIV2: &str = "MHcCAQEEIMNOrLCYlFD7TROC2drDrarmI6DnrLDCzqJJ7zYlIBGcoAoGCCqGSM49AwEHoUQDQgAEY2H4RoLQA0qtqxrrSYcx8OqFI6wpLm2ecrC/zRzftjh/tzMatJ3j8IcQ73OgGlz0/sxZIfAonBZ2FvKGDZwpxA==";
    const PUB2: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEY2H4RoLQA0qtqxrrSYcx8OqFI6wpLm2ecrC/zRzftjh/tzMatJ3j8IcQ73OgGlz0/sxZIfAonBZ2FvKGDZwpxA==";

    let mk_entry = |name: &str, ip: &str, port: u16, priv_k: &str, pub_k: &str| {
        serde_json::json!({
            "name": name,
            "server": ip,
            "server_port": port,
            "profile": "cloudflare",
            "private_key": priv_k,
            "public_key": pub_k,
            "ip": "172.16.0.2/32",
            "mtu": 1280,
            "vhttp": "auto"
        })
        .to_string()
    };

    let make_uci = |n1: &str, n2: &str, port1: u16, include_old_refs: bool| {
        let e1 = mk_entry(n1, "162.159.198.1", port1, PRIV1, PUB1);
        let e2 = mk_entry(n2, "162.159.198.2", 8443, PRIV2, PUB2);
        let ref_n1 = if include_old_refs { "warp-AMS-old" } else { n1 };
        let bs = serde_json::json!({
            "bal_prio": {
                "outbound_group_levels": [format!("srv:{ref_n1}"), format!("srv:{n2}"), "direct"]
            }
        })
        .to_string();
        format!(
            "config outbound_source 'src_mq_ren'\n\
             \toption enabled '1'\n\
             \toption name 'WarpRename'\n\
             \toption source_type 'masque'\n\
             \tlist masque_configs '{e1}'\n\
             \tlist masque_configs '{e2}'\n\n\
             config balancer 'bal_prio'\n\
             \toption enabled '1'\n\
             \toption name 'Failover'\n\
             \toption balancer_type 'priority'\n\
             \toption mode 'priority'\n\
             \tlist outbound_group_levels 'srv:{ref_n1}'\n\
             \tlist outbound_group_levels 'srv:{n2}'\n\n\
             config section 'Main'\n\
             \toption enabled '1'\n\
             \toption label 'Main'\n\
             \toption action 'proxy'\n\
             \tlist outbound_source_refs 'src_mq_ren'\n\
             \tlist balancer_refs 'bal_prio'\n\
             \toption balancer_settings '{bs}'\n\
             \tlist server_domain_rules '{ref_n1}=2ip.ru'\n"
        )
    };

    let tmp_dir =
        std::env::temp_dir().join(format!("tachyon_masque_rename_rt_{}", std::process::id()));
    let sub_dir = tmp_dir.join("subscriptions");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&sub_dir).expect("mkdir sub");
    let uci_path = tmp_dir.join("tachyon");

    std::fs::write(&uci_path, make_uci("warp-AMS-old", "warp-FRA", 4443, false))
        .expect("write initial uci");
    let mut store = RouterStoreData::default();
    store.import_legacy_router_files_with_cache(&[uci_path.as_path()], &sub_dir);
    // Simulate Dashboard manual node selection persisted in memory/store (not written to UCI)
    store.sections[0].active_selected_tag = "warp-AMS-old".to_string();

    // Now rename node #1 AND change its port, simulating Save & Apply from Outbounds
    // while UCI still didn't contain active_selected_tag and referenced old name in one place.
    std::fs::write(&uci_path, make_uci("AMS-Edge-New", "warp-FRA", 9443, true))
        .expect("write renamed uci");
    store.import_legacy_router_files_with_cache(&[uci_path.as_path()], &sub_dir);
    let _ = std::fs::remove_dir_all(&tmp_dir);

    assert_eq!(store.sections[0].active_selected_tag, "AMS-Edge-New");
    assert_eq!(
        store.balancers[0].outbound_group_levels,
        vec!["srv:AMS-Edge-New", "srv:warp-FRA"]
    );
    assert_eq!(
        store.sections[0].server_domain_rules,
        vec!["AMS-Edge-New=2ip.ru"]
    );
    let bs_val: serde_json::Value =
        serde_json::from_str(&store.sections[0].balancer_settings).expect("bs json");
    assert_eq!(
        bs_val["bal_prio"]["outbound_group_levels"],
        serde_json::json!(["srv:AMS-Edge-New", "srv:warp-FRA", "direct"])
    );

    let compiled = crate::config_gen::compile_core_config(&store).expect("compile after rename");
    let obs = compiled["outbounds"].as_array().expect("outbounds");
    let sel = obs
        .iter()
        .find(|o| o["tag"] == "sel-Main")
        .expect("sel-Main");
    assert_eq!(sel["default"], "AMS-Edge-New");
    let prio = obs
        .iter()
        .find(|o| o["tag"] == "bal-Main-bal_prio")
        .expect("priority balancer");
    assert_eq!(
        prio["outbounds"],
        serde_json::json!(["AMS-Edge-New", "warp-FRA", "direct"])
    );
}

#[test]
fn test_detect_server_country_rc3_bool_rollback_and_mode_roundtrip() {
    let rc3_bal: BalancerConfig = serde_json::from_value(json!({
        "id": "b1",
        "detect_server_country": false
    }))
    .expect("rc3 false");
    assert!(!rc3_bal.detect_server_country);
    assert_eq!(rc3_bal.effective_detect_server_country(), "none");
    assert!(
        rc3_bal.passive_check,
        "omitted passive_check must default true"
    );

    let rc4_grp: OutboundGroup = serde_json::from_value(json!({
        "id": "g1",
        "detect_server_country": "flag_emoji"
    }))
    .expect("rc4 string");
    assert!(rc4_grp.detect_server_country);
    assert_eq!(rc4_grp.effective_detect_server_country(), "");

    let rc4_none: BalancerConfig = serde_json::from_value(json!({
        "id": "b2",
        "detect_server_country": "none"
    }))
    .expect("rc4 none string");
    assert!(!rc4_none.detect_server_country);
    assert_eq!(rc4_none.effective_detect_server_country(), "none");

    let serialized = serde_json::to_value(&rc4_grp).expect("serialize rc3-compat");
    assert_eq!(serialized["detect_server_country"], json!(true));
    assert!(serialized.get("detect_server_country_mode").is_none());

    assert!(BalancerConfig::default().detect_server_country);
    assert!(OutboundGroup::default().detect_server_country);

    let uci = json!({
        "b_flag": {
            ".type": "balancer",
            ".name": "b_flag",
            "detect_server_country": "flag_emoji"
        },
        "g_off": {
            ".type": "outbound_group",
            ".name": "g_off",
            "detect_server_country": "none"
        },
        "g_cis": {
            ".type": "outbound_group",
            ".name": "g_cis",
            "detect_server_country": "country_is"
        }
    });
    let mut store = RouterStoreData::default();
    store.import_from_json_sections(uci.as_object().unwrap());

    let b_flag = store.balancers.iter().find(|b| b.id == "b_flag").unwrap();
    assert!(b_flag.detect_server_country);
    assert_eq!(b_flag.detect_server_country_mode, "flag_emoji");
    assert_eq!(b_flag.effective_detect_server_country(), "flag_emoji");

    let g_off = store
        .outbound_groups
        .iter()
        .find(|g| g.id == "g_off")
        .unwrap();
    assert!(!g_off.detect_server_country);
    assert_eq!(g_off.effective_detect_server_country(), "none");

    let g_cis = store
        .outbound_groups
        .iter()
        .find(|g| g.id == "g_cis")
        .unwrap();
    assert!(g_cis.detect_server_country);
    assert_eq!(g_cis.effective_detect_server_country(), "country_is");

    let exported = sync_store_to_json_sections(&store, None);
    assert_eq!(exported["b_flag"]["detect_server_country"], "flag_emoji");
    assert_eq!(exported["g_off"]["detect_server_country"], "none");
    assert_eq!(exported["g_cis"]["detect_server_country"], "country_is");
    assert!(
        exported["b_flag"]
            .get("detect_server_country_mode")
            .is_none()
    );
}

#[test]
fn test_partial_uci_preserves_omitted_fallback_dns_and_list_proxy_and_defaults() {
    let mut store = RouterStoreData::default();
    store.settings.dns_fallback_servers = vec!["9.9.9.9".to_string()];
    store.settings.fallback_dns_server = "1.0.0.1".to_string();
    store.settings.download_lists_via_proxy = true;
    store.settings.download_lists_via_proxy_section = "Main".to_string();

    let partial_blocks = vec![
        LegacyUciBlock {
            kind: "settings".to_string(),
            name: "settings".to_string(),
            options: HashMap::from([("disable_quic".to_string(), "1".to_string())]),
            lists: HashMap::new(),
        },
        LegacyUciBlock {
            kind: "condition".to_string(),
            name: "cond_default".to_string(),
            options: HashMap::from([("name".to_string(), "Geo".to_string())]),
            lists: HashMap::from([("geoip_country".to_string(), vec!["ru".to_string()])]),
        },
        LegacyUciBlock {
            kind: "section".to_string(),
            name: "sec_default".to_string(),
            options: HashMap::from([("action".to_string(), "proxy".to_string())]),
            lists: HashMap::new(),
        },
    ];
    store.import_from_blocks_with_cache(&partial_blocks, Path::new("/nonexistent"));

    assert_eq!(
        store.settings.dns_fallback_servers,
        vec!["9.9.9.9".to_string()]
    );
    assert_eq!(store.settings.fallback_dns_server, "1.0.0.1");
    assert!(store.settings.download_lists_via_proxy);
    assert_eq!(store.settings.download_lists_via_proxy_section, "Main");
    assert!(store.settings.disable_quic);
    assert_eq!(store.settings.disable_quic_mode, "all");

    let cond = store
        .conditions
        .iter()
        .find(|c| c.id == "cond_default")
        .unwrap();
    assert_eq!(cond.geoip_mode, "include");
    let sec = store
        .sections
        .iter()
        .find(|s| s.id == "sec_default")
        .unwrap();
    assert_eq!(sec.section_filter_mode, "disabled");
}

#[test]
fn test_condition_client_ips_removal_survives_uci_roundtrip() {
    let mut store = RouterStoreData::default();
    let initial = serde_json::json!({
        "cond_lan": {
            ".type": "condition",
            ".name": "cond_lan",
            ".index": 0,
            "name": "LAN clients",
            "condition_type": "atomic",
            "source_ip_cidr": ["192.168.10.240", "192.168.10.122"]
        }
    });
    store.import_from_json_sections(initial.as_object().unwrap());
    let cond = |s: &RouterStoreData| {
        s.conditions
            .iter()
            .find(|c| c.id == "cond_lan")
            .expect("cond_lan")
            .client_ips
            .clone()
    };
    assert_eq!(
        cond(&store),
        vec!["192.168.10.240".to_string(), "192.168.10.122".to_string()]
    );

    let exported = sync_store_to_json_sections(&store, Some(&initial));
    assert_eq!(
        exported["cond_lan"]["source_ip_cidr"],
        serde_json::json!(["192.168.10.240", "192.168.10.122"])
    );
    assert!(
        exported["cond_lan"].get("client_ips").is_none(),
        "UCI mirror must not emit the store-only client_ips key"
    );

    // The UI rewrites the whole list, removing one address. An older build
    // may have left `client_ips` in the mirror; it must not win.
    let mut edited = exported.clone();
    edited["cond_lan"]["source_ip_cidr"] = serde_json::json!(["192.168.10.122"]);
    edited["cond_lan"]["client_ips"] = serde_json::json!(["192.168.10.240", "192.168.10.122"]);
    store.import_from_json_sections(edited.as_object().unwrap());
    assert_eq!(cond(&store), vec!["192.168.10.122".to_string()]);

    let reexported = sync_store_to_json_sections(&store, Some(&edited));
    assert_eq!(
        reexported["cond_lan"]["source_ip_cidr"],
        serde_json::json!(["192.168.10.122"])
    );
    assert!(reexported["cond_lan"].get("client_ips").is_none());

    // Clearing the list must stay cleared even with a stale `client_ips` key.
    let mut cleared = edited.clone();
    cleared["cond_lan"]["source_ip_cidr"] = serde_json::json!([]);
    store.import_from_json_sections(cleared.as_object().unwrap());
    assert!(cond(&store).is_empty());
}

#[test]
fn test_show_router_connections_defaults_off_and_roundtrips_uci() {
    let store = RouterStoreData::default();
    assert!(!store.settings.show_router_connections);

    let mut legacy = serde_json::to_value(&store).unwrap();
    legacy["settings"]
        .as_object_mut()
        .unwrap()
        .remove("show_router_connections");
    let restored: RouterStoreData = serde_json::from_value(legacy).unwrap();
    assert!(!restored.settings.show_router_connections);

    let exported = sync_store_to_json_sections(&store, None);
    assert_eq!(
        exported["settings"]["show_router_connections"], "0",
        "default must stay disabled so existing behaviour is unchanged"
    );

    let mut enabled = store;
    enabled.settings.show_router_connections = true;
    let exported = sync_store_to_json_sections(&enabled, None);
    assert_eq!(exported["settings"]["show_router_connections"], "1");

    let mut imported = RouterStoreData::default();
    imported.import_from_json_sections(exported.as_object().unwrap());
    assert!(imported.settings.show_router_connections);
}

#[test]
fn test_sync_store_to_json_sections_disable_quic_rc3_upgrade_consistency() {
    let mut store = RouterStoreData::default();
    store.settings.disable_quic = true;
    store.settings.disable_quic_mode = "off".to_string();
    let exported = sync_store_to_json_sections(&store, None);
    assert_eq!(exported["settings"]["disable_quic"], "all");

    store.settings.disable_quic_mode = "tunneled".to_string();
    let exported_tunneled = sync_store_to_json_sections(&store, None);
    assert_eq!(exported_tunneled["settings"]["disable_quic"], "tunneled");
}

#[test]
fn test_uci_disable_quic_overrides_stale_disable_quic_mode() {
    for (quic_val, mode_val, exp_flag, exp_mode) in [
        ("tunneled", "off", true, "tunneled"),
        ("all", "off", true, "all"),
        ("1", "off", true, "all"),
        ("1", "tunneled", true, "tunneled"),
        ("0", "tunneled", false, "off"),
    ] {
        let mut store = RouterStoreData::default();
        let uci = json!({
            "settings": {
                ".type": "settings",
                ".name": "settings",
                "disable_quic": quic_val,
                "disable_quic_mode": mode_val
            }
        });
        store.import_from_json_sections(uci.as_object().unwrap());
        assert_eq!(
            store.settings.disable_quic, exp_flag,
            "case ({quic_val}, {mode_val})"
        );
        assert_eq!(
            store.settings.disable_quic_mode, exp_mode,
            "case ({quic_val}, {mode_val})"
        );
    }
}

#[test]
fn test_outbound_group_include_outbounds_preserves_spaces() {
    let mut store = RouterStoreData::default();
    let uci = json!({
        "Ai_eu": {
            ".type": "outbound_group",
            ".name": "Ai_eu",
            "name": "Ai EU",
            "source_refs": ["sub_main"],
            "filter_mode": "include",
            "include_outbounds": "🇩🇪 Germany #1"
        }
    });
    store.import_from_json_sections(uci.as_object().unwrap());
    let grp = store
        .outbound_groups
        .iter()
        .find(|g| g.id == "Ai_eu")
        .expect("Ai_eu group");
    assert_eq!(grp.include_servers, vec!["🇩🇪 Germany #1".to_string()]);
}

#[test]
fn test_priority_level_include_and_exclude_outbounds_preserve_spaces() {
    let mut store = RouterStoreData::default();
    let blocks = vec![
        LegacyUciBlock {
            kind: "balancer".to_string(),
            name: "bal_discord".to_string(),
            options: HashMap::from([
                ("enabled".to_string(), "1".to_string()),
                ("name".to_string(), "Discord Prio".to_string()),
                ("mode".to_string(), "priority".to_string()),
            ]),
            lists: HashMap::new(),
        },
        LegacyUciBlock {
            kind: "priority_level".to_string(),
            name: "dc_ee".to_string(),
            options: HashMap::from([
                ("enabled".to_string(), "1".to_string()),
                ("group".to_string(), "bal_discord".to_string()),
                ("name".to_string(), "Финляндия".to_string()),
                ("filter_mode".to_string(), "include".to_string()),
                (
                    "include_outbounds".to_string(),
                    "🇫🇮 🚀 Финляндия".to_string(),
                ),
                ("exclude_outbounds".to_string(), "🇩🇪 Slow Node".to_string()),
            ]),
            lists: HashMap::new(),
        },
        LegacyUciBlock {
            kind: "priority_level".to_string(),
            name: "dc_nl".to_string(),
            options: HashMap::from([
                ("enabled".to_string(), "1".to_string()),
                ("group".to_string(), "bal_discord".to_string()),
                ("name".to_string(), "Нидерланды".to_string()),
                ("server_name".to_string(), "🇳🇱 Game Node".to_string()),
                ("exclude_servers".to_string(), "🇸🇪 Legacy Node".to_string()),
            ]),
            lists: HashMap::new(),
        },
    ];
    store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));
    let grp_ee = store
        .outbound_groups
        .iter()
        .find(|g| g.id == "dc_ee")
        .expect("dc_ee outbound_group");
    assert_eq!(grp_ee.include_servers, vec!["🇫🇮 🚀 Финляндия".to_string()]);
    assert_eq!(grp_ee.exclude_servers, vec!["🇩🇪 Slow Node".to_string()]);

    let grp_nl = store
        .outbound_groups
        .iter()
        .find(|g| g.id == "dc_nl")
        .expect("dc_nl outbound_group");
    assert_eq!(grp_nl.include_servers, vec!["🇳🇱 Game Node".to_string()]);
    assert_eq!(grp_nl.exclude_servers, vec!["🇸🇪 Legacy Node".to_string()]);
}

#[test]
fn test_import_preserves_active_selected_tag_over_legacy_selector_state() {
    let mut store = RouterStoreData {
        sections: vec![
            RoutingSection {
                id: "SecA".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "vless".to_string(),
                section_selection_mode: "default".to_string(),
                active_selected_tag: "Node A".to_string(),
                ..Default::default()
            },
            RoutingSection {
                id: "SecB".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "vless".to_string(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let blocks = vec![
        LegacyUciBlock {
            kind: "section".to_string(),
            name: "SecA".to_string(),
            options: HashMap::from([
                ("enabled".to_string(), "1".to_string()),
                ("action".to_string(), "proxy".to_string()),
                ("connection_type".to_string(), "vless".to_string()),
                ("section_selection_mode".to_string(), "default".to_string()),
            ]),
            lists: HashMap::new(),
        },
        LegacyUciBlock {
            kind: "section".to_string(),
            name: "SecB".to_string(),
            options: HashMap::from([
                ("enabled".to_string(), "1".to_string()),
                ("action".to_string(), "proxy".to_string()),
                ("connection_type".to_string(), "vless".to_string()),
            ]),
            lists: HashMap::new(),
        },
    ];

    store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));
    let sec_a = store.sections.iter().find(|s| s.id == "SecA").unwrap();
    assert_eq!(sec_a.active_selected_tag, "Node A");

    let explicit_blocks = vec![LegacyUciBlock {
        kind: "section".to_string(),
        name: "SecA".to_string(),
        options: HashMap::from([
            ("enabled".to_string(), "1".to_string()),
            ("action".to_string(), "proxy".to_string()),
            ("connection_type".to_string(), "vless".to_string()),
            ("active_selected_tag".to_string(), "Node C".to_string()),
        ]),
        lists: HashMap::new(),
    }];
    store.import_from_blocks_with_cache(&explicit_blocks, Path::new("/nonexistent"));
    let sec_a_updated = store.sections.iter().find(|s| s.id == "SecA").unwrap();
    assert_eq!(sec_a_updated.active_selected_tag, "Node C");
}

#[test]
fn test_warp_proxy_section_uci_sync_partial_and_full_reset() {
    let mut store = RouterStoreData::default();
    let initial_blocks = vec![LegacyUciBlock {
        kind: "settings".to_string(),
        name: "settings".to_string(),
        options: HashMap::from([("warp_proxy_section".to_string(), " sec_vpn ".to_string())]),
        lists: HashMap::new(),
    }];
    store.import_from_blocks_with_cache(&initial_blocks, Path::new("/nonexistent"));
    assert_eq!(store.settings.warp_proxy_section, "sec_vpn");

    // Partial update without warp_proxy_section key preserves it.
    let partial_blocks = vec![
        LegacyUciBlock {
            kind: "settings".to_string(),
            name: "settings".to_string(),
            options: HashMap::from([("disable_quic".to_string(), "1".to_string())]),
            lists: HashMap::new(),
        },
        LegacyUciBlock {
            kind: "section".to_string(),
            name: "sec_vpn".to_string(),
            options: HashMap::from([("action".to_string(), "proxy".to_string())]),
            lists: HashMap::new(),
        },
    ];
    store.import_from_blocks_with_cache(&partial_blocks, Path::new("/nonexistent"));
    assert_eq!(store.settings.warp_proxy_section, "sec_vpn");

    // Full snapshot reset with omitted warp_proxy_section clears it to empty string.
    let reset_blocks = vec![
        LegacyUciBlock {
            kind: "settings".to_string(),
            name: "settings".to_string(),
            options: HashMap::from([("proxy_mode".to_string(), "tproxy".to_string())]),
            lists: HashMap::new(),
        },
        LegacyUciBlock {
            kind: "section".to_string(),
            name: "sec_vpn".to_string(),
            options: HashMap::from([("action".to_string(), "proxy".to_string())]),
            lists: HashMap::new(),
        },
    ];
    store.import_from_blocks_impl(&reset_blocks, Path::new("/nonexistent"), true);
    assert_eq!(store.settings.warp_proxy_section, "");
}

#[test]
fn test_issue_540_multiline_regex_with_commas_and_quantifiers() {
    let raw = r#"
config condition 'media_tv'
	option community_subnets '1'
	option condition_type 'atomic'
	option domain 'regex:(^|\.)kinovibe[0-9]*\.[a-z]+$,
regex:(^|\.)google\.com$,
regex:(^|\.)example[0-9]{1,3}\.com$,
regex:(^|\.)(browserleaks)\.com$'
	option enabled '1'
	option name 'Media TV'
"#;
    let blocks = parse_legacy_uci_blocks(raw);
    let mut store = RouterStoreData::default();
    store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));
    let cond = store
        .conditions
        .iter()
        .find(|c| c.id == "media_tv")
        .expect("media_tv imported");
    assert_eq!(
        cond.domains,
        vec![
            r"regex:(^|\.)kinovibe[0-9]*\.[a-z]+$",
            r"regex:(^|\.)google\.com$",
            r"regex:(^|\.)example[0-9]{1,3}\.com$",
            r"regex:(^|\.)(browserleaks)\.com$",
        ]
    );
}

#[test]
fn test_issue_534_and_538_tor_default_port_and_ncsi_fakeip_exclude() {
    let store = RouterStoreData::default();
    assert!(
        store
            .settings
            .fakeip_exclude
            .iter()
            .any(|d| d == "dns.msftncsi.com")
    );
    assert!(
        store
            .settings
            .fakeip_exclude
            .iter()
            .any(|d| d == "network-test.debian.org")
    );
    assert!(
        store
            .settings
            .fakeip_exclude
            .iter()
            .any(|d| d == "captive.apple.com")
    );

    let payload = serde_json::json!({
        "src_tor": {
            ".type": "outbound_source",
            ".name": "src_tor",
            "enabled": "1",
            "name": "Tor Local",
            "source_type": "tor"
        }
    });
    let mut s2 = RouterStoreData::default();
    s2.import_from_json_sections(payload.as_object().unwrap());
    let tor = s2
        .outbound_sources
        .iter()
        .find(|s| s.id == "src_tor")
        .expect("src_tor preserved");
    assert_eq!(tor.source_type, "tor");
    assert_eq!(tor.tor_socks_port, 9050);

    let roundtrip = sync_store_to_json_sections(&s2, None);
    let rt_map = roundtrip.as_object().unwrap();
    assert_eq!(rt_map["src_tor"]["source_type"], "tor");
    assert_eq!(rt_map["src_tor"]["tor_socks_port"], "9050");
}

#[test]
fn test_issue_567_uci_import_remote_and_local_list_aliases_on_section_and_condition() {
    let raw = r#"
config condition 'cond_discord'
	option name 'Discord Condition'
	list remote_domain_lists 'https://example.test/remote-domains.lst'
	list local_domain_lists '/etc/tachyon/local-domains.lst'
	list remote_subnet_lists 'https://example.test/remote-subnets.lst'
	list local_subnet_lists '/etc/tachyon/local-subnets.lst'

config section 'Discord'
	option enabled '1'
	option action 'connection'
	list remote_domain_lists 'https://example.test/sec-remote-domains.lst'
	list local_domain_lists '/etc/tachyon/sec-local-domains.lst'
	list remote_subnet_lists 'https://example.test/sec-remote-subnets.lst'
	list local_subnet_lists '/etc/tachyon/sec-local-subnets.lst'
"#;
    let blocks = parse_legacy_uci_blocks(raw);
    let mut store = RouterStoreData::default();
    store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));

    let cond = store
        .conditions
        .iter()
        .find(|c| c.id == "cond_discord")
        .expect("cond_discord imported");
    assert_eq!(
        cond.rule_set,
        vec![
            "https://example.test/remote-domains.lst",
            "/etc/tachyon/local-domains.lst"
        ]
    );
    assert_eq!(
        cond.domain_ip_lists,
        vec![
            "https://example.test/remote-subnets.lst",
            "/etc/tachyon/local-subnets.lst"
        ]
    );

    let sec = store
        .sections
        .iter()
        .find(|s| s.id == "Discord")
        .expect("Discord section imported");
    assert_eq!(
        sec.rule_set_urls,
        vec![
            "https://example.test/sec-remote-domains.lst",
            "/etc/tachyon/sec-local-domains.lst"
        ]
    );
    assert_eq!(
        sec.domain_ip_lists,
        vec![
            "https://example.test/sec-remote-subnets.lst",
            "/etc/tachyon/sec-local-subnets.lst"
        ]
    );
}

#[test]
fn test_anycast_ip_overrides_uci_json_roundtrip() {
    let raw = r#"
config section 'discord_tcp'
	option enabled '1'
	option action 'desync'
	list anycast_ip_overrides 'media.discordapp.net=162.159.135.232'
	list anycast_ip_overrides '162.159.135.233 cdn.discordapp.com'
"#;
    let blocks = parse_legacy_uci_blocks(raw);
    let mut store = RouterStoreData::default();
    store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));
    let sec = store
        .sections
        .iter()
        .find(|s| s.id == "discord_tcp")
        .expect("discord_tcp section");
    assert_eq!(
        sec.anycast_ip_overrides,
        vec![
            "media.discordapp.net=162.159.135.232",
            "162.159.135.233 cdn.discordapp.com",
        ]
    );

    let exported = sync_store_to_json_sections(&store, None);
    let sec_json = exported
        .get("discord_tcp")
        .and_then(|v| v.as_object())
        .expect("exported discord_tcp");
    assert_eq!(
        sec_json.get("anycast_ip_overrides"),
        Some(&json!([
            "media.discordapp.net=162.159.135.232",
            "162.159.135.233 cdn.discordapp.com",
        ]))
    );
}

#[test]
fn test_component_backup_disabled_by_default() {
    assert!(!GlobalSettings::default().component_backup_enabled);
    let mut obj =
        serde_json::to_value(GlobalSettings::default()).expect("serialize default GlobalSettings");
    obj.as_object_mut()
        .expect("settings json object")
        .remove("component_backup_enabled");
    let parsed: GlobalSettings =
        serde_json::from_value(obj).expect("deserialize GlobalSettings without backup key");
    assert!(!parsed.component_backup_enabled);
}

#[test]
fn test_web_sessions_tmpfs_persist_and_load_roundtrip() {
    let dir = std::env::temp_dir().join(format!("tachyon_web_sess_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let now = 1_700_000_000i64;
    let mut sessions = HashMap::new();
    sessions.insert("valid-tok".to_string(), now + 3600);
    sessions.insert("expired-tok".to_string(), now - 10);
    let mut users = HashMap::new();
    users.insert("valid-tok".to_string(), "root".to_string());
    users.insert("expired-tok".to_string(), "old".to_string());

    persist_web_sessions_in(&dir, &sessions, &users, now);
    assert!(web_sessions_path_in(&dir).is_file());

    let (loaded_s, loaded_u) = load_web_sessions_in(&dir, now);
    assert_eq!(loaded_s.get("valid-tok"), Some(&(now + 3600)));
    assert_eq!(loaded_u.get("valid-tok").map(String::as_str), Some("root"));
    assert!(!loaded_s.contains_key("expired-tok"));
    assert!(!loaded_u.contains_key("expired-tok"));

    // Clearing active sessions removes the file.
    persist_web_sessions_in(&dir, &HashMap::new(), &HashMap::new(), now);
    assert!(!web_sessions_path_in(&dir).exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_light_lossless_store_roundtrip() {
    let mut settings_val = serde_json::to_value(GlobalSettings::default()).unwrap();
    settings_val["preferred_edition"] = Value::String("light".to_string());
    settings_val["preferred_core_edition"] = Value::String("light".to_string());
    let full_json = serde_json::json!({
        "settings": settings_val,
        "servers": [{
            "id": "srv_1",
            "enabled": true,
            "label": "Home VLESS",
            "protocol": "vless",
            "listen_port": 8443
        }],
        "profiles": [{
            "id": "prof_kids",
            "enabled": true,
            "label": "Kids"
        }],
        "schedules": [{
            "id": "sched_1",
            "enabled": true,
            "label": "Bedtime"
        }],
        "guest_mode": {
            "enabled": true,
            "mode": "isolated"
        },
        "telegram": {
            "enabled": true,
            "bot_token": "123:ABC",
            "router_name": "LivingRoom"
        },
        "device_registry": {
            "aa:bb:cc:dd:ee:ff": {
                "custom_name": "phone"
            }
        }
    })
    .to_string();

    let mut loaded: RouterStoreData =
        serde_json::from_str(&full_json).expect("deserialize full json into current edition");
    assert_eq!(loaded.preserved_servers_counts(), (1, 1));
    assert_eq!(loaded.preserved_profiles_count(), 1);
    assert_eq!(loaded.preserved_schedules_count(), 1);
    assert!(loaded.is_guest_mode_enabled());
    assert!(loaded.is_telegram_enabled());
    assert_eq!(loaded.preserved_telegram_router_name(), "LivingRoom");

    loaded.outbound_sources.push(OutboundSource {
        id: "src_1".to_string(),
        name: "My Node".to_string(),
        ..Default::default()
    });
    let saved_from_light = serde_json::to_string(&loaded).expect("serialize after light edit");
    let reloaded_val: Value =
        serde_json::from_str(&saved_from_light).expect("parse back as generic json");

    assert_eq!(
        reloaded_val["outbound_sources"].as_array().unwrap().len(),
        1
    );
    assert_eq!(reloaded_val["outbound_sources"][0]["name"], "My Node");
    assert_eq!(reloaded_val["servers"][0]["id"], "srv_1");
    assert_eq!(reloaded_val["servers"][0]["label"], "Home VLESS");
    assert_eq!(reloaded_val["servers"][0]["listen_port"], 8443);
    assert_eq!(reloaded_val["profiles"][0]["id"], "prof_kids");
    assert_eq!(reloaded_val["schedules"][0]["id"], "sched_1");
    assert_eq!(reloaded_val["guest_mode"]["enabled"], true);
    assert_eq!(reloaded_val["guest_mode"]["mode"], "isolated");
    assert_eq!(reloaded_val["telegram"]["enabled"], true);
    assert_eq!(reloaded_val["telegram"]["bot_token"], "123:ABC");
    assert_eq!(reloaded_val["telegram"]["router_name"], "LivingRoom");
    assert_eq!(
        reloaded_val["device_registry"]["aa:bb:cc:dd:ee:ff"]["custom_name"],
        "phone"
    );
    assert_eq!(reloaded_val["settings"]["preferred_edition"], "light");
    assert_eq!(reloaded_val["settings"]["preferred_core_edition"], "light");
}

#[test]
fn test_apply_selective_tproxy_default_v1_migrates_once_and_respects_manual_off() {
    let mut store = RouterStoreData::factory_defaults();
    store
        .applied_migrations
        .retain(|m| m != "selective_tproxy_default_v1");
    store.settings.selective_tproxy = false;

    assert!(store.apply_selective_tproxy_default_v1());
    assert!(store.settings.selective_tproxy);
    assert!(
        store
            .applied_migrations
            .iter()
            .any(|m| m == "selective_tproxy_default_v1")
    );

    // User explicitly disables selective_tproxy afterwards: migration must not override it again.
    store.settings.selective_tproxy = false;
    assert!(!store.apply_selective_tproxy_default_v1());
    assert!(!store.settings.selective_tproxy);
}

#[test]
fn test_apply_disable_luci_launcher_auto_open_v1_migrates_once_and_respects_manual_on() {
    let mut store = RouterStoreData::factory_defaults();
    store
        .applied_migrations
        .retain(|m| m != "disable_luci_launcher_auto_open_v1");
    store.settings.luci_launcher_auto_open = true;

    assert!(store.apply_disable_luci_launcher_auto_open_v1());
    assert!(!store.settings.luci_launcher_auto_open);
    assert!(
        store
            .applied_migrations
            .iter()
            .any(|m| m == "disable_luci_launcher_auto_open_v1")
    );

    // User explicitly re-enables auto-open afterwards: migration must not override it again.
    store.settings.luci_launcher_auto_open = true;
    assert!(!store.apply_disable_luci_launcher_auto_open_v1());
    assert!(store.settings.luci_launcher_auto_open);
}

#[test]
fn test_awg_multi_address_and_reserved_uci_json_roundtrip() {
    let uci = "\
config outbound_source 'awg_warp'
\toption enabled '1'
\toption name 'AWG WARP'
\toption source_type 'awg'
\toption wg_endpoint '162.159.192.1:2408'
\toption wg_private_key 'PRIV=='
\toption wg_peer_public_key 'PUB=='
\tlist awg_local_address '172.16.0.2/32'
\tlist awg_local_address '2606:4700:110:8a36::1/128'
\toption awg_reserved '12,34,56'
\toption awg_jc '4'
\toption awg_jmin '40'
\toption awg_jmax '70'
";
    let parsed = parse_uci_text_to_json_sections(uci);
    let mut store = RouterStoreData::default();
    store.import_from_json_sections(&parsed);
    let awg = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "awg_warp")
        .expect("awg_warp source");
    assert_eq!(
        awg.wg_local_address,
        "172.16.0.2/32, 2606:4700:110:8a36::1/128"
    );
    assert_eq!(awg.wg_reserved, "12, 34, 56");

    let exported = sync_store_to_json_sections(&store, None);
    assert_eq!(
        exported["awg_warp"]["awg_local_address"],
        serde_json::json!(["172.16.0.2/32", "2606:4700:110:8a36::1/128"])
    );
    assert_eq!(exported["awg_warp"]["awg_reserved"], "12, 34, 56");
    assert_eq!(exported["awg_warp"]["wg_reserved"], "12, 34, 56");

    // Re-import from exported JSON sections: both IPv4+IPv6 and reserved must survive.
    let mut reimported = RouterStoreData::default();
    reimported.import_from_json_sections(exported.as_object().unwrap());
    let awg2 = reimported
        .outbound_sources
        .iter()
        .find(|s| s.id == "awg_warp")
        .expect("reimported awg_warp");
    assert_eq!(
        awg2.wg_local_address,
        "172.16.0.2/32, 2606:4700:110:8a36::1/128"
    );
    assert_eq!(awg2.wg_reserved, "12, 34, 56");

    // Clearing awg_reserved / awg_local_address explicitly must not resurrect stale wg_* keys.
    let mut cleared = exported.clone();
    cleared["awg_warp"]["awg_reserved"] = serde_json::json!("");
    cleared["awg_warp"]["awg_local_address"] = serde_json::json!([]);
    let mut cleared_store = RouterStoreData::default();
    cleared_store.import_from_json_sections(cleared.as_object().unwrap());
    let awg_cleared = cleared_store
        .outbound_sources
        .iter()
        .find(|s| s.id == "awg_warp")
        .expect("cleared awg_warp");
    assert!(awg_cleared.wg_reserved.is_empty());
    assert!(awg_cleared.wg_local_address.is_empty());
    let cleared_exported = sync_store_to_json_sections(&cleared_store, Some(&cleared));
    assert!(cleared_exported["awg_warp"].get("awg_reserved").is_none());
    assert!(cleared_exported["awg_warp"].get("wg_reserved").is_none());
    assert!(
        cleared_exported["awg_warp"]
            .get("awg_local_address")
            .is_none()
    );
    assert!(
        cleared_exported["awg_warp"]
            .get("wg_local_address")
            .is_none()
    );
}

#[test]
fn test_warp_local_address_uci_json_roundtrip() {
    let uci = "\
config outbound_source 'warp_ui'
\toption enabled '1'
\toption name 'WARP UI'
\toption source_type 'warp'
\toption warp_server '162.159.192.1'
\toption warp_server_port '2408'
\toption warp_private_key 'WPRIV=='
\toption warp_peer_public_key 'WPUB=='
\tlist warp_local_address '172.16.0.2/32'
\tlist warp_local_address '2606:4700:110:8a36::2/128'
\toption warp_reserved '7,8,9'
";
    let parsed = parse_uci_text_to_json_sections(uci);
    let mut store = RouterStoreData::default();
    store.import_from_json_sections(&parsed);

    let warp = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "warp_ui")
        .expect("warp_ui source");
    assert_eq!(warp.warp_ipv4, "172.16.0.2/32");
    assert_eq!(warp.warp_ipv6, "2606:4700:110:8a36::2/128");
    assert_eq!(
        warp.wg_local_address,
        "172.16.0.2/32, 2606:4700:110:8a36::2/128"
    );

    let exported = sync_store_to_json_sections(&store, None);
    assert_eq!(
        exported["warp_ui"]["warp_local_address"],
        serde_json::json!(["172.16.0.2/32", "2606:4700:110:8a36::2/128"])
    );

    // Editing warp_local_address to IPv4-only must override stale warp_ipv4/warp_ipv6.
    let mut edited = exported.clone();
    edited["warp_ui"]["warp_local_address"] = serde_json::json!(["172.16.0.9/32"]);
    edited["warp_ui"]["warp_ipv4"] = serde_json::json!("172.16.0.2/32");
    edited["warp_ui"]["warp_ipv6"] = serde_json::json!("2606:4700:110:8a36::2/128");
    let mut store2 = RouterStoreData::default();
    store2.import_from_json_sections(edited.as_object().unwrap());
    let warp2 = store2
        .outbound_sources
        .iter()
        .find(|s| s.id == "warp_ui")
        .expect("warp_ui after edit");
    assert_eq!(warp2.warp_ipv4, "172.16.0.9/32");
    assert!(warp2.warp_ipv6.is_empty());
    assert_eq!(warp2.wg_local_address, "172.16.0.9/32");

    let reexported = sync_store_to_json_sections(&store2, Some(&edited));
    assert_eq!(
        reexported["warp_ui"]["warp_local_address"],
        serde_json::json!(["172.16.0.9/32"])
    );

    // Clearing warp_local_address must clear all tunnel addresses and omit stale key.
    let mut cleared = reexported.clone();
    cleared["warp_ui"]["warp_local_address"] = serde_json::json!([]);
    let mut store3 = RouterStoreData::default();
    store3.import_from_json_sections(cleared.as_object().unwrap());
    let warp3 = store3
        .outbound_sources
        .iter()
        .find(|s| s.id == "warp_ui")
        .expect("warp_ui after clear");
    assert!(warp3.warp_ipv4.is_empty());
    assert!(warp3.warp_ipv6.is_empty());
    assert!(warp3.wg_local_address.is_empty());
    let cleared_exported = sync_store_to_json_sections(&store3, Some(&cleared));
    assert!(
        cleared_exported["warp_ui"]
            .get("warp_local_address")
            .is_none()
    );

    // Connection wizard scalar `option warp_local_address` (IPv4) + separate `option warp_ipv6`
    // (without `warp_ipv4` or list form) must preserve IPv6.
    let wizard_uci = "\
config outbound_source 'warp_wizard'
\toption enabled '1'
\toption name 'WARP Wizard'
\toption source_type 'warp'
\toption warp_server '162.159.192.1'
\toption warp_server_port '2408'
\toption warp_private_key 'WPRIV=='
\toption warp_peer_public_key 'WPUB=='
\toption warp_local_address '172.16.0.2/32'
\toption warp_ipv6 '2606:4700:110:8a36::5/128'
";
    let wizard_parsed = parse_uci_text_to_json_sections(wizard_uci);
    let mut wizard_store = RouterStoreData::default();
    wizard_store.import_from_json_sections(&wizard_parsed);
    let warp_wiz = wizard_store
        .outbound_sources
        .iter()
        .find(|s| s.id == "warp_wizard")
        .expect("warp_wizard source");
    assert_eq!(warp_wiz.warp_ipv4, "172.16.0.2/32");
    assert_eq!(warp_wiz.warp_ipv6, "2606:4700:110:8a36::5/128");
    assert_eq!(
        warp_wiz.wg_local_address,
        "172.16.0.2/32, 2606:4700:110:8a36::5/128"
    );
}

#[test]
fn test_condition_members_and_source_inbounds_uci_json_roundtrip() {
    let initial = serde_json::json!({
        "cond_inb": {
            ".type": "condition",
            ".name": "cond_inb",
            ".index": 0,
            "enabled": "1",
            "name": "Inbound Servers",
            "condition_type": "atomic",
            "source_inbounds": ["srv_vless", "srv_hy2"]
        },
        "cond_dom": {
            ".type": "condition",
            ".name": "cond_dom",
            ".index": 1,
            "enabled": "1",
            "name": "Domains",
            "condition_type": "atomic",
            "domain": ["example.org"]
        },
        "cond_comp": {
            ".type": "condition",
            ".name": "cond_comp",
            ".index": 2,
            "enabled": "1",
            "name": "Composite OR",
            "condition_type": "composite",
            "operator": "or",
            "members": ["cond_inb", "cond_dom", "cond_inb"]
        }
    });

    let mut store = RouterStoreData::default();
    store.import_from_json_sections(initial.as_object().unwrap());

    let inb = store
        .conditions
        .iter()
        .find(|c| c.id == "cond_inb")
        .expect("cond_inb");
    assert_eq!(
        inb.source_inbounds,
        vec!["srv_vless".to_string(), "srv_hy2".to_string()]
    );

    let comp = store
        .conditions
        .iter()
        .find(|c| c.id == "cond_comp")
        .expect("cond_comp");
    assert_eq!(comp.condition_type, "any");
    assert_eq!(
        comp.children,
        vec!["cond_inb".to_string(), "cond_dom".to_string()]
    );

    // Export back to JSON sections and verify UI keys (`condition_type=composite`, `operator=or`, `members`, `source_inbounds`).
    let exported = sync_store_to_json_sections(&store, Some(&initial));
    assert_eq!(
        exported["cond_inb"]["source_inbounds"],
        serde_json::json!(["srv_vless", "srv_hy2"])
    );
    assert_eq!(exported["cond_comp"]["condition_type"], "composite");
    assert_eq!(exported["cond_comp"]["operator"], "or");
    assert_eq!(
        exported["cond_comp"]["members"],
        serde_json::json!(["cond_inb", "cond_dom"])
    );
    assert_eq!(
        exported["cond_comp"]["children"],
        serde_json::json!(["cond_inb", "cond_dom"])
    );

    // Re-import edited members where UI removed one child (even if stale `children` remained).
    let mut edited = exported.clone();
    edited["cond_comp"]["members"] = serde_json::json!(["cond_inb"]);
    let mut store2 = RouterStoreData::default();
    store2.import_from_json_sections(edited.as_object().unwrap());
    let comp2 = store2
        .conditions
        .iter()
        .find(|c| c.id == "cond_comp")
        .expect("cond_comp after edit");
    assert_eq!(comp2.children, vec!["cond_inb".to_string()]);
    assert_eq!(comp2.condition_type, "any");
}

#[test]
fn test_luci_launcher_settings_validation_and_roundtrip() {
    assert_eq!(validate_luci_launcher_url("").unwrap(), "");
    assert_eq!(validate_luci_launcher_url("   ").unwrap(), "");
    assert_eq!(
        validate_luci_launcher_url("HTTPS://panel.example.com:8443/ui").unwrap(),
        "https://panel.example.com:8443/ui"
    );
    assert_eq!(
        validate_luci_launcher_url("http://192.168.1.1:1680/").unwrap(),
        "http://192.168.1.1:1680/"
    );
    assert!(validate_luci_launcher_url("javascript:alert(1)").is_err());
    assert!(validate_luci_launcher_url("ftp://example.com").is_err());
    assert!(validate_luci_launcher_url("https://bad host.example").is_err());
    assert!(validate_luci_launcher_url("https://").is_err());

    let initial = serde_json::json!({
        "settings": {
            ".type": "settings",
            ".name": "settings",
            ".index": 0,
            "luci_launcher_url": "HTTPS://tachyon.example.com/panel",
            "luci_launcher_auto_open": "0"
        }
    });
    let mut store = RouterStoreData::default();
    store.import_from_json_sections(initial.as_object().unwrap());
    assert_eq!(
        store.settings.luci_launcher_url,
        "https://tachyon.example.com/panel"
    );
    assert!(!store.settings.luci_launcher_auto_open);

    let exported = sync_store_to_json_sections(&store, Some(&initial));
    assert_eq!(
        exported["settings"]["luci_launcher_url"],
        "https://tachyon.example.com/panel"
    );
    assert_eq!(exported["settings"]["luci_launcher_auto_open"], "0");

    // Clearing `luci_launcher_url` and re-enabling auto-open in config_sections.json resets them cleanly.
    let mut cleared = exported.clone();
    cleared["settings"]
        .as_object_mut()
        .unwrap()
        .remove("luci_launcher_url");
    cleared["settings"]["luci_launcher_auto_open"] = serde_json::json!("1");
    let mut store_cleared = RouterStoreData::default();
    store_cleared.import_from_json_sections(cleared.as_object().unwrap());
    assert_eq!(store_cleared.settings.luci_launcher_url, "");
    assert!(store_cleared.settings.luci_launcher_auto_open);
    assert!(!GlobalSettings::default().luci_launcher_auto_open);
}

#[cfg(feature = "server-inbounds")]
#[test]
fn test_inbound_reverse_proxy_fields_aliases_and_roundtrip() {
    let mut srv_rp: InboundServer = serde_json::from_value(serde_json::json!({
        "id": "srv_rp",
        "protocol": "vless",
        "listen": "127.0.0.1",
        "listen_port": 9443,
        "public_host": "vpn.example.com",
        "external_port": 443,
        "open_firewall_port": false,
        "reverse_proxy": true
    }))
    .expect("deserialize InboundServer aliases");
    assert_eq!(srv_rp.public_port, 443);
    assert!(srv_rp.behind_reverse_proxy);
    assert!(!srv_rp.open_firewall_port);
    assert!(srv_rp.is_loopback_listen());
    assert_eq!(srv_rp.effective_public_port(), 443);

    srv_rp.listen = "::1".to_string();
    assert!(srv_rp.is_loopback_listen());
    srv_rp.listen = "0.0.0.0".to_string();
    assert!(!srv_rp.is_loopback_listen());

    let mut store = RouterStoreData::default();
    store.servers.push(srv_rp);
    store.servers.push(InboundServer {
        id: "srv_direct".to_string(),
        enabled: true,
        protocol: "vless".to_string(),
        listen: "0.0.0.0".to_string(),
        listen_port: 8443,
        public_port: 0,
        open_firewall_port: true,
        behind_reverse_proxy: false,
        ..Default::default()
    });
    assert_eq!(store.servers[1].effective_public_port(), 8443);

    let exported = sync_store_to_json_sections(&store, None);
    assert_eq!(exported["srv_rp"]["public_port"], "443");
    assert_eq!(exported["srv_rp"]["behind_reverse_proxy"], "1");
    assert_eq!(exported["srv_rp"]["open_firewall_port"], "0");
    assert!(
        exported["srv_direct"].get("public_port").is_none(),
        "public_port=0 must not be serialized as \"0\" into config_sections.json"
    );

    let mut reimported = RouterStoreData::default();
    reimported.import_from_json_sections(exported.as_object().unwrap());
    let re_rp = reimported
        .servers
        .iter()
        .find(|s| s.id == "srv_rp")
        .expect("srv_rp reimported");
    assert_eq!(re_rp.public_port, 443);
    assert!(re_rp.behind_reverse_proxy);
    assert!(!re_rp.open_firewall_port);
}

#[cfg(feature = "server-inbounds")]
#[test]
fn test_json_inbound_defaults_open_firewall_port_false_across_reimport_issue_631() {
    let mut store = RouterStoreData::default();
    let sections = json!({
        "srv_lan_proxy": {
            ".type": "server",
            ".name": "srv_lan_proxy",
            "enabled": "1",
            "label": "LAN HTTPS Proxy",
            "protocol": "json_inbound",
            "listen": "0.0.0.0",
            "listen_port": "443",
            "inbound_json": "{\"type\":\"http\",\"tag\":\"srv-lan\",\"listen\":\"192.168.10.1\",\"listen_port\":8443}"
        }
    });
    store.import_from_json_sections(sections.as_object().unwrap());
    let srv = store
        .servers
        .iter()
        .find(|s| s.id == "srv_lan_proxy")
        .expect("json_inbound server");
    assert!(
        !srv.open_firewall_port,
        "json_inbound without explicit open_firewall_port must default to false"
    );
    let (eff_listen, eff_port, eff_proto) = srv.effective_firewall_listen_port_proto();
    assert_eq!(eff_listen, "192.168.10.1");
    assert_eq!(eff_port, 8443);
    assert_eq!(eff_proto, "http");
    assert!(InboundServer::is_non_wan_listen_addr(&eff_listen));
    assert!(InboundServer::is_non_wan_listen_addr("127.0.0.1"));
    assert!(InboundServer::is_non_wan_listen_addr("fd00::1"));
    assert!(!InboundServer::is_non_wan_listen_addr("0.0.0.0"));

    let exported = sync_store_to_json_sections(&store, None);
    assert_eq!(exported["srv_lan_proxy"]["open_firewall_port"], "0");
    let mut reimported = RouterStoreData::default();
    reimported.import_from_json_sections(exported.as_object().unwrap());
    let srv2 = reimported
        .servers
        .iter()
        .find(|s| s.id == "srv_lan_proxy")
        .expect("reimported json_inbound");
    assert!(!srv2.open_firewall_port);
}

#[tokio::test]
async fn test_yaml_store_single_file_preserves_sub_nodes_comments_and_dataplane() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon-yaml-store-test-{}-{}",
        std::process::id(),
        unix_now_secs()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    // 1. Seed legacy tachyon.json (with cached_nodes) + stale tachyon.known_good.json
    //    and verify live tachyon.json wins migration into a single tachyon.yaml without extra sub_cache files.
    let legacy_json_path = dir.join("tachyon.json");
    let legacy_lkg_path = dir.join("tachyon.known_good.json");
    let mut stale_lkg = RouterStoreData::factory_defaults();
    stale_lkg.settings.tun_mtu = 1280;
    std::fs::write(
        &legacy_lkg_path,
        serde_json::to_vec_pretty(&stale_lkg).unwrap(),
    )
    .unwrap();
    let mut seed = RouterStoreData::factory_defaults();
    seed.settings.tun_mtu = 1420;
    if let Some(src) = seed.outbound_sources.first_mut() {
        src.cached_nodes.push(ParsedProxyNode {
            tag: "sub-node-1".to_string(),
            protocol: "vless".to_string(),
            server: "1.2.3.4".to_string(),
            server_port: 443,
            country: "DE".to_string(),
            raw_uri: "vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443".to_string(),
            outbound_json: serde_json::json!({
                "type": "vless",
                "tag": "sub-node-1",
                "server": "1.2.3.4",
                "server_port": 443,
                "uuid": "11111111-1111-1111-1111-111111111111"
            }),
        });
    }
    std::fs::write(&legacy_json_path, serde_json::to_vec_pretty(&seed).unwrap()).unwrap();

    let yaml_path = dir.join("tachyon.yaml");
    let state = AppState::load_or_create(&yaml_path).expect("migrate legacy json to yaml");
    assert!(yaml_path.exists());
    assert!(dir.join("backup-pre-yaml").join("tachyon.json").exists());
    assert!(
        dir.join("backup-pre-yaml")
            .join("tachyon.known_good.json")
            .exists()
    );
    assert!(
        !dir.join(".tachyon.sub_cache.json").exists(),
        "cached_nodes must live inside unified tachyon.yaml without extra sub_cache files"
    );
    assert!(
        !legacy_json_path.exists(),
        "legacy tachyon.json must be removed after backup & migration"
    );
    assert!(
        !legacy_lkg_path.exists(),
        "legacy tachyon.known_good.json must be removed after backup & migration"
    );
    assert!(dir.join("tachyon.known_good.yaml").exists());
    assert!(state.lkg_path.ends_with("tachyon.known_good.yaml"));
    assert_eq!(state.data.read().await.settings.tun_mtu, 1420);

    let yaml_raw = std::fs::read_to_string(&yaml_path).unwrap();
    assert!(yaml_raw.contains("schema: tachyon/v1"));
    assert!(yaml_raw.contains("router:"));
    assert!(yaml_raw.contains("routing:"));
    assert!(
        yaml_raw.contains("sub-node-1"),
        "cached_nodes must be persisted inside tachyon.yaml"
    );

    // 2. Cold reload from tachyon.yaml must keep cached_nodes directly from unified file
    let reloaded = AppState::load_or_create(&yaml_path).expect("cold load yaml");
    assert!(
        reloaded
            .data
            .read()
            .await
            .outbound_sources
            .first()
            .is_some_and(|s| s.cached_nodes.iter().any(|n| n.tag == "sub-node-1"))
    );

    // 3. Inject user comment + x-* extension, simulate CoreManager DP update + refresh_disk_fingerprint,
    //    then call state.save() and verify neither DP nor comments/x-* nor cached_nodes are clobbered.
    let annotated = format!("# User header comment\n{yaml_raw}\nx-user-meta:\n  note: keep\n");
    std::fs::write(&yaml_path, &annotated).unwrap();

    let dp_cfg = serde_json::json!({
        "log": { "level": "warn" },
        "outbounds": [
            { "type": "direct", "tag": "direct" },
            { "type": "vless", "tag": "dp-preserved-node", "server": "203.0.113.10", "server_port": 443, "uuid": "22222222-2222-2222-2222-222222222222" }
        ],
        "route": { "final": "direct" }
    });
    assert!(
        crate::core_mgr::CoreManager::write_core_runtime_config_if_changed(&yaml_path, &dp_cfg)
            .expect("write dp sections into unified yaml")
    );
    reloaded.refresh_disk_fingerprint();
    assert!(
        !reloaded.is_disk_modified_externally(),
        "in-process fingerprint refresh must avoid false external-edit detection"
    );

    {
        let mut d = reloaded.data.write().await;
        d.settings.tun_mtu = 1408;
    }
    assert!(reloaded.save().await.unwrap());
    let saved_raw = std::fs::read_to_string(&yaml_path).unwrap();
    assert!(saved_raw.contains("# User header comment"));
    assert!(saved_raw.contains("x-user-meta:"));
    assert!(saved_raw.contains("tun_mtu: 1408"));
    assert!(
        saved_raw.contains("dp-preserved-node"),
        "store.save() must patch Control Plane only and not clobber Data Plane"
    );
    assert!(
        saved_raw.contains("sub-node-1"),
        "store.save() must keep cached_nodes in unified tachyon.yaml"
    );

    // 4. External comment edit marks disk modified; reload_from_disk preserves cached_nodes even if wiped on disk
    let with_ext_comment = format!("# External admin note\n{saved_raw}");
    std::fs::write(&yaml_path, &with_ext_comment).unwrap();
    assert!(reloaded.is_disk_modified_externally());
    reloaded.reload_from_disk().await.unwrap();
    assert!(
        reloaded
            .data
            .read()
            .await
            .outbound_sources
            .first()
            .is_some_and(|s| s.cached_nodes.iter().any(|n| n.tag == "sub-node-1"))
    );

    // 5. effective_core_config_path_for with default legacy path resolves directly to unified tachyon.yaml
    let eff_path = crate::core_mgr::CoreManager::effective_core_config_path_for(
        &reloaded,
        &reloaded.data.read().await.settings,
    );
    assert_eq!(
        eff_path.file_name().and_then(|s| s.to_str()),
        Some("tachyon.yaml")
    );

    // 6. Newer legacy tachyon.json appearing over older tachyon.yaml (temporary rollback scenario)
    //    must migrate cleanly into tachyon.yaml and preserve prior yaml in backup-pre-yaml/tachyon.yaml.prev
    std::thread::sleep(std::time::Duration::from_millis(30));
    let mut rollback_seed = RouterStoreData::factory_defaults();
    rollback_seed.settings.tun_mtu = 1492;
    std::fs::write(
        &legacy_json_path,
        serde_json::to_vec_pretty(&rollback_seed).unwrap(),
    )
    .unwrap();
    let remigrated =
        AppState::load_or_create(&yaml_path).expect("re-migrate newer tachyon.json over yaml");
    assert_eq!(remigrated.data.read().await.settings.tun_mtu, 1492);
    assert!(
        dir.join("backup-pre-yaml")
            .join("tachyon.yaml.prev")
            .exists(),
        "old tachyon.yaml must be backed up as tachyon.yaml.prev on newer json re-migration"
    );
    assert!(!legacy_json_path.exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_safe_update_and_desync_failover_settings_roundtrip() {
    let def = GlobalSettings::default();
    assert!(!def.safe_update_enabled);
    assert_eq!(def.safe_update_confirm_mins, 10);
    assert!(!def.priority_desync_degradation_failover);

    assert_eq!(normalize_safe_update_confirm_mins(0), 10);
    assert_eq!(normalize_safe_update_confirm_mins(3), 5);
    assert_eq!(normalize_safe_update_confirm_mins(5), 5);
    assert_eq!(normalize_safe_update_confirm_mins(9), 10);
    assert_eq!(normalize_safe_update_confirm_mins(10), 10);
    assert_eq!(normalize_safe_update_confirm_mins(15), 15);
    assert_eq!(normalize_safe_update_confirm_mins(99), 15);

    let mut store = RouterStoreData::factory_defaults();
    let sections = serde_json::json!({
        "settings": {
            ".type": "settings",
            ".name": "settings",
            "safe_update_enabled": "1",
            "safe_update_confirm_mins": "15",
            "priority_desync_degradation_failover": "1"
        }
    });
    assert!(store.import_from_json_sections(sections.as_object().unwrap()) > 0);
    assert!(store.settings.safe_update_enabled);
    assert_eq!(store.settings.safe_update_confirm_mins, 15);
    assert!(store.settings.priority_desync_degradation_failover);

    let dir =
        std::env::temp_dir().join(format!("tachyon-safe-upd-settings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let yaml_path = dir.join("tachyon.yaml");
    let app = AppState::load_or_create(&yaml_path).unwrap();
    {
        let mut d = app.data.blocking_write();
        d.settings.safe_update_enabled = true;
        d.settings.safe_update_confirm_mins = 5;
        d.settings.priority_desync_degradation_failover = true;
        app.save_locked(&d).unwrap();
    }
    let reloaded = AppState::load_or_create(&yaml_path).unwrap();
    let d2 = reloaded.data.blocking_read();
    assert!(d2.settings.safe_update_enabled);
    assert_eq!(d2.settings.safe_update_confirm_mins, 5);
    assert!(d2.settings.priority_desync_degradation_failover);
    drop(d2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_warp_auto_edition_capability_and_preserved_counts() {
    let caps = edition_capabilities_json();
    assert_eq!(caps["warp_auto"], json!(cfg!(feature = "warp-auto")));
    let mut store = RouterStoreData::factory_defaults();
    store.outbound_sources.push(OutboundSource {
        id: "wa_1".to_string(),
        enabled: true,
        source_type: "warp_auto".to_string(),
        ..Default::default()
    });
    store.outbound_sources.push(OutboundSource {
        id: "wa_2".to_string(),
        enabled: false,
        source_type: "warp_auto".to_string(),
        ..Default::default()
    });
    assert_eq!(store.preserved_warp_auto_sources_counts(), (2, 1));
}

#[tokio::test]
async fn test_yaml_store_preserves_awg_and_warp_auto_across_full_light_full() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon-yaml-awg-wa-roundtrip-{}-{}",
        std::process::id(),
        unix_now_secs()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let yaml_path = dir.join("tachyon.yaml");

    // 1. Seed a Full RouterStoreData with both AWG and WARP Auto + Full-only sections, save to tachyon.yaml.
    let mut full_store = RouterStoreData::factory_defaults();
    full_store.settings.preferred_edition = "full".to_string();
    full_store.settings.preferred_core_edition = "full".to_string();
    full_store.settings.tun_mtu = 1420;
    full_store.outbound_sources = vec![
        OutboundSource {
            id: "awg_yaml".to_string(),
            enabled: true,
            name: "AWG YAML".to_string(),
            source_type: "awg".to_string(),
            server: "198.51.100.70".to_string(),
            server_port: 51820,
            wg_local_address: "10.200.0.2/32, fd00::2/128".to_string(),
            wg_private_key: "PRIV_AWG".to_string(),
            wg_peer_public_key: "PUB_AWG".to_string(),
            wg_reserved: "12, 34, 56".to_string(),
            wg_mtu: 1380,
            awg_jc: 4,
            awg_jmin: 40,
            awg_jmax: 70,
            awg_s1: 15,
            awg_s2: 25,
            awg_h1: "100-200".to_string(),
            awg_i1: "<b 0xc700000001>".to_string(),
            ..Default::default()
        },
        OutboundSource {
            id: "wa_yaml".to_string(),
            enabled: true,
            name: "WARP Auto YAML".to_string(),
            source_type: "warp_auto".to_string(),
            warp_auto_protocol: "masque".to_string(),
            warp_auto_count: 4,
            warp_auto_interval_mins: Some(180),
            warp_auto_replace_degraded: true,
            warp_auto_scanner: "builtin".to_string(),
            warp_auto_sni: Some("consumer-masque.cloudflareclient.com".to_string()),
            warp_auto_awg_jc: Some(0),
            warp_auto_awg_s3: Some(12),
            warp_auto_awg_h1: Some("100-200".to_string()),
            warp_auto_awg_mtu: Some(1360),
            warp_auto_awg_j1: Some("<r 16>".to_string()),
            warp_auto_awg_i1: Some("<b 0x112233>".to_string()),
            warp_auto_awg_i5: Some("<c>".to_string()),
            warp_auto_custom_targets: vec!["https://example.com/probe".to_string()],
            warp_auto_conservative: Some(false),
            warp_auto_pinned_slots: vec![1, 3],
            warp_auto_include_colos: vec!["FRA".to_string(), "AMS".to_string()],
            warp_auto_exclude_colos: vec!["DME".to_string()],
            warp_auto_include_colo_countries: vec!["DE".to_string()],
            warp_auto_exclude_colo_countries: vec!["RU".to_string()],
            warp_auto_include_exit_countries: vec!["NL".to_string()],
            warp_auto_exclude_exit_countries: vec!["US".to_string()],
            warp_auto_min_data_kb: 2048,
            warp_auto_check_youtube: true,
            warp_auto_check_discord: true,
            warp_auto_check_telegram: false,
            warp_auto_check_custom_url: "https://example.org/app".to_string(),
            warp_auto_services: vec!["telegram".to_string(), "youtube".to_string()],
            warp_auto_match_mode: "and".to_string(),
            warp_auto_resource_tier: "low".to_string(),
            cached_nodes: vec![ParsedProxyNode {
                tag: "warp-auto-wa_yaml-1".to_string(),
                protocol: "masque".to_string(),
                server: "162.159.198.1".to_string(),
                server_port: 8095,
                outbound_json: serde_json::json!({
                    "type": "masque",
                    "tag": "warp-auto-wa_yaml-1",
                    "server": "162.159.198.1",
                    "server_port": 8095
                }),
                ..Default::default()
            }],
            ..Default::default()
        },
    ];

    // Also seed a Full-only section in legacy tachyon.json, then migrate to unified tachyon.yaml
    // and inject user YAML comments + Data Plane keys before Light transition.
    let mut seeded_val = serde_json::to_value(&full_store).unwrap();
    seeded_val["servers"] = serde_json::json!([{
        "id": "srv_yaml_keep",
        "enabled": true,
        "label": "YAML Full Server",
        "protocol": "vless",
        "listen_port": 8443
    }]);
    let seeded_store: RouterStoreData = serde_json::from_value(seeded_val).unwrap();
    std::fs::write(
        dir.join("tachyon.json"),
        serde_json::to_vec_pretty(&seeded_store).unwrap(),
    )
    .unwrap();
    let initial_yaml_state =
        AppState::load_or_create(&yaml_path).expect("migrate seeded store to tachyon.yaml");
    let dp_cfg = serde_json::json!({
        "log": { "level": "warn" },
        "outbounds": [{ "type": "direct", "tag": "direct" }],
        "route": { "final": "direct" }
    });
    assert!(
        crate::core_mgr::CoreManager::write_core_runtime_config_if_changed(&yaml_path, &dp_cfg)
            .unwrap()
    );
    let with_comment = format!(
        "# Full->Light->Full YAML preserve\n{}",
        std::fs::read_to_string(&yaml_path).unwrap()
    );
    std::fs::write(&yaml_path, with_comment).unwrap();
    drop(initial_yaml_state);

    // 2. Load into Light-mode edition settings, perform a config edit & save to tachyon.yaml.
    let light_state = AppState::load_or_create(&yaml_path).unwrap();
    {
        let mut d = light_state.data.write().await;
        d.settings.preferred_edition = "light".to_string();
        d.settings.preferred_core_edition = "light".to_string();
        d.settings.tun_mtu = 1408;
    }
    assert!(light_state.save().await.unwrap());

    // 3. Reload from tachyon.yaml back to Full, verifying every AWG/WARP Auto/cached_node/server survives.
    let restored_state = AppState::load_or_create(&yaml_path).unwrap();
    {
        let mut d = restored_state.data.write().await;
        d.settings.preferred_edition = "full".to_string();
        d.settings.preferred_core_edition = "full".to_string();
    }
    assert!(restored_state.save().await.unwrap());

    let d = restored_state.data.read().await;
    assert_eq!(d.settings.tun_mtu, 1408);
    assert_eq!(d.preserved_servers_counts(), (1, 1));
    assert_eq!(
        d.outbound_sources
            .iter()
            .filter(|s| s.source_type == "warp_auto" && s.enabled)
            .count(),
        1
    );
    let awg = d
        .outbound_sources
        .iter()
        .find(|s| s.id == "awg_yaml")
        .expect("awg_yaml preserved");
    assert_eq!(awg.awg_i1, "<b 0xc700000001>");
    assert_eq!(awg.wg_reserved, "12, 34, 56");
    assert_eq!(awg.wg_local_address, "10.200.0.2/32, fd00::2/128");
    assert_eq!(awg.wg_mtu, 1380);

    let wa = d
        .outbound_sources
        .iter()
        .find(|s| s.id == "wa_yaml")
        .expect("wa_yaml preserved");
    assert_eq!(wa.warp_auto_protocol, "masque");
    assert_eq!(wa.warp_auto_count, 4);
    assert_eq!(wa.warp_auto_interval_mins, Some(180));
    assert!(wa.warp_auto_replace_degraded);
    assert_eq!(wa.warp_auto_scanner, "builtin");
    assert_eq!(
        wa.warp_auto_sni.as_deref(),
        Some("consumer-masque.cloudflareclient.com")
    );
    assert_eq!(wa.warp_auto_awg_jc, Some(0));
    assert_eq!(wa.warp_auto_awg_jmin, None);
    assert_eq!(wa.warp_auto_awg_s3, Some(12));
    assert_eq!(wa.warp_auto_awg_h1.as_deref(), Some("100-200"));
    assert_eq!(wa.warp_auto_awg_mtu, Some(1360));
    assert_eq!(wa.warp_auto_awg_j1.as_deref(), Some("<r 16>"));
    assert_eq!(wa.warp_auto_awg_i1.as_deref(), Some("<b 0x112233>"));
    assert_eq!(wa.warp_auto_awg_i5.as_deref(), Some("<c>"));
    assert_eq!(
        wa.warp_auto_custom_targets,
        vec!["https://example.com/probe".to_string()]
    );
    assert_eq!(wa.warp_auto_conservative, Some(false));
    assert_eq!(wa.warp_auto_pinned_slots, vec![1, 3]);
    assert_eq!(wa.warp_auto_include_colos, vec!["FRA", "AMS"]);
    assert_eq!(wa.warp_auto_exclude_colos, vec!["DME"]);
    assert_eq!(wa.warp_auto_min_data_kb, 2048);
    assert!(wa.warp_auto_check_youtube && wa.warp_auto_check_discord);
    assert!(!wa.warp_auto_check_telegram);
    assert_eq!(wa.warp_auto_check_custom_url, "https://example.org/app");
    assert_eq!(
        wa.warp_auto_services,
        vec!["telegram".to_string(), "youtube".to_string()]
    );
    assert_eq!(wa.warp_auto_match_mode, "and");
    assert_eq!(wa.warp_auto_resource_tier, "low");
    assert_eq!(wa.cached_nodes.len(), 1);
    assert_eq!(wa.cached_nodes[0].tag, "warp-auto-wa_yaml-1");

    // 4. Verify sync_store_to_json_sections <-> import_from_blocks_impl roundtrip for both awg_* and warp_auto_*.
    let exported = sync_store_to_json_sections(&d, None);
    assert_eq!(exported["wa_yaml"]["warp_auto_protocol"], "masque");
    assert_eq!(exported["wa_yaml"]["warp_auto_count"], "4");
    assert_eq!(
        exported["wa_yaml"]["warp_auto_pinned_slots"],
        serde_json::json!(["1", "3"])
    );
    assert_eq!(
        exported["wa_yaml"]["warp_auto_include_colos"],
        serde_json::json!(["FRA", "AMS"])
    );
    assert_eq!(
        exported["wa_yaml"]["warp_auto_services"],
        serde_json::json!(["telegram", "youtube"])
    );
    assert_eq!(exported["wa_yaml"]["warp_auto_match_mode"], "and");
    assert_eq!(exported["wa_yaml"]["warp_auto_resource_tier"], "low");
    assert_eq!(exported["wa_yaml"]["warp_auto_scanner"], "builtin");
    assert_eq!(exported["wa_yaml"]["warp_auto_awg_jc"], "0");
    assert!(exported["wa_yaml"].get("warp_auto_awg_jmin").is_none());
    assert_eq!(exported["awg_yaml"]["awg_i1"], "<b 0xc700000001>");

    let mut via_sections = RouterStoreData::default();
    via_sections.import_from_json_sections(exported.as_object().unwrap());
    let wa_sec = via_sections
        .outbound_sources
        .iter()
        .find(|s| s.id == "wa_yaml")
        .unwrap();
    assert_eq!(wa_sec.warp_auto_pinned_slots, vec![1, 3]);
    assert_eq!(wa_sec.warp_auto_conservative, Some(false));
    assert_eq!(wa_sec.warp_auto_interval_mins, Some(180));
    assert_eq!(wa_sec.warp_auto_min_data_kb, 2048);
    assert_eq!(
        wa_sec.warp_auto_services,
        vec!["telegram".to_string(), "youtube".to_string()]
    );
    assert_eq!(wa_sec.warp_auto_match_mode, "and");
    assert_eq!(wa_sec.warp_auto_resource_tier, "low");
    assert_eq!(wa_sec.warp_auto_scanner, "builtin");
    assert_eq!(wa_sec.warp_auto_awg_jc, Some(0));
    assert_eq!(wa_sec.warp_auto_awg_jmin, None);
    assert_eq!(wa_sec.warp_auto_awg_s3, Some(12));
    assert_eq!(wa_sec.warp_auto_awg_h1.as_deref(), Some("100-200"));
    assert_eq!(wa_sec.warp_auto_awg_mtu, Some(1360));
    assert_eq!(wa_sec.warp_auto_awg_j1.as_deref(), Some("<r 16>"));
    assert_eq!(wa_sec.warp_auto_awg_i1.as_deref(), Some("<b 0x112233>"));
    assert_eq!(wa_sec.warp_auto_awg_i5.as_deref(), Some("<c>"));

    let mut cleared_store = d.clone();
    if let Some(wa_mut) = cleared_store
        .outbound_sources
        .iter_mut()
        .find(|s| s.id == "wa_yaml")
    {
        wa_mut.warp_auto_sni = None;
        wa_mut.warp_auto_awg_jc = None;
        wa_mut.warp_auto_awg_s3 = None;
        wa_mut.warp_auto_awg_h1 = None;
        wa_mut.warp_auto_awg_mtu = None;
        wa_mut.warp_auto_awg_j1 = None;
        wa_mut.warp_auto_awg_i1 = None;
        wa_mut.warp_auto_awg_i5 = None;
    }
    let cleared_exported = sync_store_to_json_sections(&cleared_store, Some(&exported));
    for omitted_key in [
        "warp_auto_sni",
        "warp_auto_awg_jc",
        "warp_auto_awg_s3",
        "warp_auto_awg_h1",
        "warp_auto_awg_mtu",
        "warp_auto_awg_j1",
        "warp_auto_awg_i1",
        "warp_auto_awg_i5",
    ] {
        assert!(
            cleared_exported["wa_yaml"].get(omitted_key).is_none(),
            "clearing {omitted_key} must omit it from config_sections instead of keeping stale value"
        );
    }
    let serialized_json = serde_json::to_value(&cleared_store.outbound_sources[1]).unwrap();
    assert!(serialized_json.get("warp_auto_sni").is_none());
    assert!(serialized_json.get("warp_auto_awg_jc").is_none());
    assert!(serialized_json.get("warp_auto_awg_i1").is_none());
    let empty_parsed: OutboundSource = serde_json::from_value(serde_json::json!({
        "id": "wa_empty_strings",
        "name": "WA Empty",
        "source_type": "warp_auto",
        "warp_auto_sni": "   ",
        "warp_auto_awg_jc": "",
        "warp_auto_awg_mtu": null,
        "warp_auto_awg_i1": "  "
    }))
    .unwrap();
    assert_eq!(empty_parsed.warp_auto_sni, None);
    assert_eq!(empty_parsed.warp_auto_awg_jc, None);
    assert_eq!(empty_parsed.warp_auto_awg_mtu, None);
    assert_eq!(empty_parsed.warp_auto_awg_i1, None);

    drop(d);
    let raw_yaml = std::fs::read_to_string(&yaml_path).unwrap();
    assert!(raw_yaml.contains("# Full->Light->Full YAML preserve"));
    assert!(raw_yaml.contains("srv_yaml_keep"));
    assert!(raw_yaml.contains("warp-auto-wa_yaml-1"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_issue689_multi_address_uci_roundtrip_and_wg_mtu_shadowing() {
    let uci = r#"
config outbound_source 'SenkoDigitalDE'
	option name 'SenkoDigitalDE'
	option enabled '1'
	option source_type 'awg'
	option awg_version '3.0'
	option awg_server_address '198.51.100.10'
	option awg_server_port '51820'
	option awg_private_key 'cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ='
	option awg_peer_public_key 'QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI='
	list awg_local_address '10.200.0.6/32'
	list awg_local_address '2001:db8:cafe:1f8e:10:200:0:6/128'
	option awg_mtu '1420'
	option wg_local_address '10.200.0.6/32'
	option wg_mtu '1420'

config outbound_source 'WARP'
	option name 'WARP'
	option enabled '1'
	option source_type 'awg'
	option awg_version '3.1'
	option awg_server_address '198.51.100.20'
	option awg_server_port '2408'
	option awg_private_key 'cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ='
	option awg_peer_public_key 'QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI='
	list awg_local_address '172.16.0.2/32'
	list awg_local_address '2606:4700:110:8000::6131/128'
	list awg_local_address '10.8.1.2/32'
	option awg_mtu '1280'
	option wg_endpoint '198.51.100.20:2408'
	option wg_local_address '172.16.0.2/32'
	option wg_mtu '0'

config outbound_source 'test_warp'
	option name 'test-warp'
	option enabled '1'
	option source_type 'warp'
	list warp_local_address '172.16.0.2/32'
	list warp_local_address 'fd00:4700:110:8000::8443/128'
	option warp_private_key 'cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ='
	option warp_peer_public_key 'bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo='
	option warp_server '198.51.100.30'
	option warp_server_port '2408'
	option warp_reserved '98,154,54'
	option warp_mtu '1280'
"#;
    let blocks = parse_legacy_uci_blocks(uci);
    let mut store = RouterStoreData::default();
    store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));

    let senko = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "SenkoDigitalDE")
        .expect("SenkoDigitalDE");
    assert!(
        senko.wg_local_address.contains("10.200.0.6/32")
            && senko
                .wg_local_address
                .contains("2001:db8:cafe:1f8e:10:200:0:6/128"),
        "SenkoDigitalDE must preserve both IPv4 and IPv6 addresses, got: {}",
        senko.wg_local_address
    );
    assert!(
        senko.warp_private_key.is_empty(),
        "awg source must not copy awg_private_key into warp_private_key"
    );

    let warp_awg = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "WARP")
        .expect("WARP");
    assert!(
        warp_awg.wg_local_address.contains("172.16.0.2/32")
            && warp_awg
                .wg_local_address
                .contains("2606:4700:110:8000::6131/128")
            && warp_awg.wg_local_address.contains("10.8.1.2/32"),
        "WARP awg source must preserve all 3 addresses, got: {}",
        warp_awg.wg_local_address
    );
    assert_eq!(
        warp_awg.wg_mtu, 1280,
        "wg_mtu='0' must not shadow awg_mtu='1280'"
    );

    let test_warp = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "test_warp")
        .expect("test_warp");
    assert_eq!(test_warp.warp_ipv4, "172.16.0.2/32");
    assert_eq!(test_warp.warp_ipv6, "fd00:4700:110:8000::8443/128");

    let sections = sync_store_to_json_sections(&store, None);
    assert_eq!(
        sections["WARP"]["wg_mtu"], "1280",
        "WARP must export resolved non-zero mtu instead of 0"
    );
    assert!(
        sections["test_warp"].get("wg_mtu").is_none(),
        "zero wg_mtu must be omitted on export"
    );
    assert_eq!(
        sections["SenkoDigitalDE"]["awg_local_address"],
        serde_json::json!(["10.200.0.6/32", "2001:db8:cafe:1f8e:10:200:0:6/128"])
    );
    assert_eq!(
        sections["test_warp"]["warp_local_address"],
        serde_json::json!(["172.16.0.2/32", "fd00:4700:110:8000::8443/128"])
    );

    let mut store_reimported = RouterStoreData::default();
    store_reimported.import_from_json_sections(sections.as_object().unwrap());
    let warp2 = store_reimported
        .outbound_sources
        .iter()
        .find(|s| s.id == "WARP")
        .unwrap();
    assert!(
        warp2
            .wg_local_address
            .contains("2606:4700:110:8000::6131/128")
    );
    assert_eq!(warp2.wg_mtu, 1280);

    let arr_src: OutboundSource = serde_json::from_value(serde_json::json!({
        "id": "legacy_arr",
        "name": "Legacy Arr",
        "source_type": "awg",
        "wg_local_address": ["10.8.0.2/32", "fd00::2/128"]
    }))
    .expect("deserialize array wg_local_address");
    assert_eq!(arr_src.wg_local_address, "10.8.0.2/32, fd00::2/128");
}

#[test]
fn test_issue689_awg_reserved_and_warp_uci_roundtrip() {
    let uci = r#"
config outbound_source 'awg_res'
	option name 'AWG Reserved'
	option enabled '1'
	option source_type 'awg'
	option awg_server_address '198.51.100.10'
	option awg_server_port '51820'
	option awg_private_key 'PRIV'
	option awg_peer_public_key 'PUB'
	list awg_local_address '172.16.0.2/32'
	option awg_reserved '98,154,54'

config outbound_source 'awg_legacy_res'
	option name 'AWG Legacy Reserved'
	option enabled '1'
	option source_type 'awg'
	option awg_server_address '198.51.100.11'
	option awg_server_port '51820'
	option awg_private_key 'PRIV2'
	option awg_peer_public_key 'PUB2'
	list awg_local_address '172.16.0.3/32'
	option reserved 'Ypo2'
"#;
    let blocks = parse_legacy_uci_blocks(uci);
    let mut store = RouterStoreData::default();
    store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent"));

    let s1 = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "awg_res")
        .expect("awg_res");
    assert_eq!(s1.wg_reserved, "98, 154, 54");

    let s2 = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "awg_legacy_res")
        .expect("awg_legacy_res");
    assert_eq!(s2.wg_reserved, "Ypo2");

    let sections = sync_store_to_json_sections(&store, None);
    assert_eq!(sections["awg_res"]["awg_reserved"], "98, 154, 54");

    let mut reimported = RouterStoreData::default();
    reimported.import_from_json_sections(sections.as_object().unwrap());
    let s1_re = reimported
        .outbound_sources
        .iter()
        .find(|s| s.id == "awg_res")
        .unwrap();
    assert_eq!(s1_re.wg_reserved, "98, 154, 54");
}

#[tokio::test]
async fn test_yaml_sub_guard_fields_persist_across_full_light_full_roundtrip() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon-yaml-sub-guard-flf-{}-{}",
        std::process::id(),
        unix_now_secs()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let yaml_path = dir.join("tachyon.yaml");

    // Seed a Full-authored unified tachyon.yaml containing sub_guard_* metadata,
    // cached_nodes, Data Plane sections, and Full-only sections (`servers`, `profiles`, `telegram`).
    let mut seed = RouterStoreData::factory_defaults();
    seed.settings.tun_mtu = 1420;
    seed.outbound_sources.push(OutboundSource {
        id: "sub_guard".to_string(),
        enabled: true,
        name: "MainSub".to_string(),
        source_type: "subscription".to_string(),
        subscription_urls: vec!["https://example.invalid/sub".to_string()],
        sub_title: "LKG Feed".to_string(),
        sub_guard_status: "kept_lkg_partial_shrink".to_string(),
        sub_guard_reason: "Kept 6 cached LKG nodes instead of 1 partial/corrupt nodes".to_string(),
        sub_impacted_sections: vec!["Main".to_string(), "Streaming".to_string()],
        cached_nodes: vec![ParsedProxyNode {
            tag: "sub-node-1".to_string(),
            protocol: "vless".to_string(),
            server: "203.0.113.10".to_string(),
            server_port: 443,
            country: "DE".to_string(),
            raw_uri: "vless://11111111-1111-1111-1111-111111111111@203.0.113.10:443#sub-node-1"
                .to_string(),
            outbound_json: serde_json::json!({
                "type": "vless",
                "tag": "sub-node-1",
                "server": "203.0.113.10",
                "server_port": 443,
                "uuid": "11111111-1111-1111-1111-111111111111"
            }),
        }],
        ..Default::default()
    });
    if let Some(main_sec) = seed.sections.first_mut() {
        main_sec.enabled = true;
        main_sec.outbound_source_refs = vec!["sub_guard".to_string()];
    }
    let mut doc = build_unified_tachyon_yaml_map(&seed);
    doc.insert(
        "upstreams".to_string(),
        serde_json::json!([{ "id": "dp-preserved-node", "type": "direct" }]),
    );
    if let Some(router_obj) = doc.get_mut("router").and_then(Value::as_object_mut) {
        router_obj.insert(
            "servers".to_string(),
            serde_json::json!([{
                "id": "srv-full-only",
                "enabled": true,
                "label": "Full Inbound",
                "protocol": "vless",
                "listen_port": 8443
            }]),
        );
    }
    if let Some(policies_obj) = doc.get_mut("policies").and_then(Value::as_object_mut) {
        policies_obj.insert(
            "profiles".to_string(),
            serde_json::json!([{
                "id": "prof-full-only",
                "enabled": true,
                "name": "Kids"
            }]),
        );
    }
    doc.insert(
        "telegram".to_string(),
        serde_json::json!({ "enabled": true, "router_name": "TestRouter" }),
    );
    let full_yaml = crate::yaml_codec::to_yaml_string(&Value::Object(doc));
    std::fs::write(&yaml_path, full_yaml).unwrap();

    let state = AppState::load_or_create(&yaml_path).expect("load unified yaml");
    {
        let mut d = state.data.write().await;
        let src = d
            .outbound_sources
            .iter()
            .find(|s| s.id == "sub_guard")
            .expect("sub_guard source");
        assert_eq!(src.sub_guard_status, "kept_lkg_partial_shrink");
        assert!(src.sub_guard_reason.contains("Kept 6 cached LKG nodes"));
        assert_eq!(
            src.sub_impacted_sections,
            vec!["Main".to_string(), "Streaming".to_string()]
        );
        assert_eq!(src.cached_nodes.len(), 1);
        assert_eq!(d.preserved_servers_counts().0, 1);
        assert_eq!(d.preserved_profiles_count(), 1);
        assert!(d.is_telegram_enabled());
        d.settings.tun_mtu = 1408;
    }
    assert!(state.save().await.unwrap());

    let saved_raw = std::fs::read_to_string(&yaml_path).unwrap();
    assert!(saved_raw.contains("dp-preserved-node"));
    assert!(saved_raw.contains("srv-full-only"));
    assert!(saved_raw.contains("prof-full-only"));
    assert!(saved_raw.contains("kept_lkg_partial_shrink"));
    assert!(saved_raw.contains("Streaming"));

    let reloaded = AppState::load_or_create(&yaml_path).expect("reload after save");
    {
        let mut d = reloaded.data.write().await;
        let src = d
            .outbound_sources
            .iter_mut()
            .find(|s| s.id == "sub_guard")
            .expect("reloaded sub_guard source");
        assert_eq!(src.sub_guard_status, "kept_lkg_partial_shrink");
        assert_eq!(
            src.sub_impacted_sections,
            vec!["Main".to_string(), "Streaming".to_string()]
        );
        assert_eq!(src.cached_nodes[0].tag, "sub-node-1");

        // Clearing guard fields omits them cleanly from tachyon.yaml without touching other fields.
        src.sub_guard_status.clear();
        src.sub_guard_reason.clear();
        src.sub_impacted_sections.clear();
    }
    assert!(reloaded.save().await.unwrap());
    let cleared_raw = std::fs::read_to_string(&yaml_path).unwrap();
    assert!(!cleared_raw.contains("sub_guard_status"));
    assert!(!cleared_raw.contains("sub_guard_reason"));
    assert!(!cleared_raw.contains("sub_impacted_sections"));
    assert!(cleared_raw.contains("dp-preserved-node"));
    assert!(cleared_raw.contains("srv-full-only"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_entware_default_panel_auth_seeds_admin_admin_and_preserves_custom() {
    // OpenWrt (is_entware = false) leaves LuCI defaults and empty custom hash untouched.
    let mut openwrt_settings = GlobalSettings {
        panel_auth_mode: "luci".to_string(),
        admin_user: "admin".to_string(),
        ..Default::default()
    };
    openwrt_settings.admin_pass_hash.clear();
    openwrt_settings.admin_pass_salt.clear();
    assert!(!ensure_entware_default_panel_auth_for(
        &mut openwrt_settings,
        false
    ));
    assert_eq!(openwrt_settings.panel_auth_mode, "luci");
    assert!(openwrt_settings.admin_pass_hash.is_empty());
    assert!(openwrt_settings.admin_pass_salt.is_empty());

    // Broken/fresh Entware config (luci mode, empty user/hash/salt) gets repaired to admin/admin + custom.
    let mut entware_settings = GlobalSettings {
        panel_auth_mode: "luci".to_string(),
        ..Default::default()
    };
    entware_settings.admin_user.clear();
    entware_settings.admin_pass_hash.clear();
    entware_settings.admin_pass_salt.clear();
    assert!(ensure_entware_default_panel_auth_for(
        &mut entware_settings,
        true
    ));
    assert_eq!(entware_settings.panel_auth_mode, "custom");
    assert_eq!(entware_settings.admin_user, "admin");
    assert!(!entware_settings.admin_pass_salt.is_empty());
    assert!(!entware_settings.admin_pass_hash.is_empty());
    assert!(crypto_gen::verify_password(
        "admin",
        &entware_settings.admin_pass_salt,
        &entware_settings.admin_pass_hash,
    ));

    // Second call is idempotent and preserves user-configured credentials.
    let salt = crypto_gen::generate_hex(8);
    let hash = crypto_gen::hash_password("my-secret-pass", &salt);
    entware_settings.admin_user = "routerop".to_string();
    entware_settings.admin_pass_salt = salt.clone();
    entware_settings.admin_pass_hash = hash.clone();
    assert!(!ensure_entware_default_panel_auth_for(
        &mut entware_settings,
        true
    ));
    assert_eq!(entware_settings.admin_user, "routerop");
    assert_eq!(entware_settings.admin_pass_salt, salt);
    assert_eq!(entware_settings.admin_pass_hash, hash);
    assert!(crypto_gen::verify_password(
        "my-secret-pass",
        &entware_settings.admin_pass_salt,
        &entware_settings.admin_pass_hash,
    ));
}

#[test]
fn test_effective_panel_auth_mode_for_platform() {
    assert_eq!(effective_panel_auth_mode_for("luci", true), "custom");
    assert_eq!(effective_panel_auth_mode_for("luci", false), "luci");
    assert_eq!(effective_panel_auth_mode_for("custom", false), "custom");
}

#[test]
fn test_server_subscription_selection_uci_roundtrip() {
    let mut store = RouterStoreData::default();
    store.settings.server_subscription_mode = "selected".to_string();
    store.settings.server_subscription_servers = vec!["srv_a".to_string()];
    store.settings.server_subscription_scheme = "http".to_string();
    store.settings.server_subscription_port = 8443;

    let synced = sync_store_to_json_sections(&store, None);
    let mut reimported = RouterStoreData::default();
    reimported.import_from_json_sections(synced.as_object().expect("sections object"));
    assert_eq!(reimported.settings.server_subscription_mode, "selected");
    assert_eq!(
        reimported.settings.server_subscription_servers,
        vec!["srv_a".to_string()]
    );
    assert_eq!(reimported.settings.server_subscription_scheme, "http");
    assert_eq!(reimported.settings.server_subscription_port, 8443);

    // Incremental UCI update with selected mode and cleared list must empty server_subscription_servers.
    let incremental_uci = r#"
config settings 'settings'
	option server_subscription_mode 'selected'
"#;
    let blocks = parse_legacy_uci_blocks(incremental_uci);
    reimported.import_from_blocks_impl(&blocks, std::path::Path::new("/nonexistent"), false);
    assert_eq!(reimported.settings.server_subscription_mode, "selected");
    assert!(reimported.settings.server_subscription_servers.is_empty());
}

#[test]
fn test_expected_status_by_url_and_adaptive_checkpoint_uci_roundtrip() {
    let mut store = RouterStoreData::default();
    store.settings.adaptive_checkpoint_enabled = true;
    store.settings.adaptive_checkpoint_dir = "/mnt/usb/tachyon-adaptive".to_string();
    store.settings.adaptive_checkpoint_interval_secs = 900;
    store.settings.server_sub_wan_enabled = true;
    store.settings.server_sub_wan_port = 8450;
    store.settings.server_sub_wan_domain = "sub.example.com".to_string();
    store.balancers.push(BalancerConfig {
        id: "bal_http_codes".into(),
        enabled: true,
        name: "HTTP Status Balancer".into(),
        balancer_type: "priority".into(),
        mode: "priority".into(),
        testing_url: "https://www.gstatic.com/generate_204".into(),
        health_urls: vec!["https://sentry.io".into()],
        expected_status_by_url: BTreeMap::from([
            ("https://sentry.io".to_string(), vec![200, 302]),
            (
                "https://www.gstatic.com/generate_204".to_string(),
                vec![204],
            ),
        ]),
        ..Default::default()
    });

    let synced = sync_store_to_json_sections(&store, None);
    let mut reimported = RouterStoreData::default();
    reimported.import_from_json_sections(synced.as_object().expect("sections object"));
    assert!(reimported.settings.adaptive_checkpoint_enabled);
    assert_eq!(
        reimported.settings.adaptive_checkpoint_dir,
        "/mnt/usb/tachyon-adaptive"
    );
    assert_eq!(reimported.settings.adaptive_checkpoint_interval_secs, 900);
    assert!(reimported.settings.server_sub_wan_enabled);
    assert_eq!(reimported.settings.server_sub_wan_port, 8450);
    assert_eq!(reimported.settings.server_sub_wan_domain, "sub.example.com");
    let bal = reimported
        .balancers
        .iter()
        .find(|b| b.id == "bal_http_codes")
        .expect("reimported balancer");
    assert_eq!(
        bal.expected_status_by_url.get("https://sentry.io"),
        Some(&vec![200, 302])
    );
    assert_eq!(
        bal.expected_status_by_url
            .get("https://www.gstatic.com/generate_204"),
        Some(&vec![204])
    );
}

#[test]
fn test_uci_migration_dedups_legacy_priority_and_urltest_against_balancer() {
    let uci_legacy_first = r#"
config section 'Main'
	option enabled '1'
	option label 'Main'
	option action 'proxy'

config priority_group 'pg_main'
	option name 'Priority Main'
	option section 'Main'

config priority_level 'lvl_1'
	option group 'pg_main'
	option order '1'
	option name 'Tier 1'
	list include_countries 'NL'

config urltest 'legacy_auto'
	option name 'Auto Main'
	option section 'Main'
	option interval '3m'

config balancer 'bal_Main_prio'
	option name 'Priority Main'
	option balancer_type 'priority'
	option mode 'priority'
	list section 'Main'

config balancer 'bal_Main_auto'
	option name 'Auto Main'
	option balancer_type 'urltest'
	option mode 'least_test'
	list section 'Main'
"#;
    let mut s1 = RouterStoreData::default();
    let blocks1 = parse_legacy_uci_blocks(uci_legacy_first);
    s1.import_from_blocks_with_cache(&blocks1, std::path::Path::new("/nonexistent"));
    assert_eq!(
        s1.balancers.len(),
        2,
        "legacy before balancer must not create duplicate balancers: {:?}",
        s1.balancers
            .iter()
            .map(|b| (&b.id, &b.name, &b.balancer_type))
            .collect::<Vec<_>>()
    );
    let prio1 = s1
        .balancers
        .iter()
        .find(|b| b.id == "bal_Main_prio")
        .expect("canonical priority");
    assert_eq!(prio1.priority_levels.len(), 1);
    assert_eq!(prio1.outbound_group_levels, vec!["lvl_1".to_string()]);
    let main1 = s1.sections.iter().find(|s| s.id == "Main").unwrap();
    assert_eq!(
        main1.balancer_refs,
        vec!["bal_Main_prio".to_string(), "bal_Main_auto".to_string()]
    );

    let uci_balancer_first = r#"
config section 'Main'
	option enabled '1'
	option label 'Main'
	option action 'proxy'

config balancer 'bal_Main_prio'
	option name 'Priority Main'
	option balancer_type 'priority'
	option mode 'priority'
	list section 'Main'

config balancer 'bal_Main_auto'
	option name 'Auto Main'
	option balancer_type 'urltest'
	option mode 'least_test'
	list section 'Main'

config priority_group 'pg_main'
	option name 'Priority Main'
	option section 'Main'

config priority_level 'lvl_1'
	option group 'pg_main'
	option order '1'
	option name 'Tier 1'
	list include_countries 'NL'

config urltest 'legacy_auto'
	option name 'Auto Main'
	option section 'Main'
	option interval '3m'
"#;
    let mut s2 = RouterStoreData::default();
    let blocks2 = parse_legacy_uci_blocks(uci_balancer_first);
    s2.import_from_blocks_with_cache(&blocks2, std::path::Path::new("/nonexistent"));
    assert_eq!(
        s2.balancers.len(),
        2,
        "balancer before legacy must not create duplicate balancers: {:?}",
        s2.balancers
            .iter()
            .map(|b| (&b.id, &b.name, &b.balancer_type))
            .collect::<Vec<_>>()
    );
    let main2 = s2.sections.iter().find(|s| s.id == "Main").unwrap();
    assert_eq!(
        main2.balancer_refs,
        vec!["bal_Main_prio".to_string(), "bal_Main_auto".to_string()]
    );
}

#[test]
fn test_effective_custom_router_name_prefers_settings_and_ignores_factory_default() {
    let mut store = RouterStoreData::factory_defaults();
    assert_eq!(store.effective_custom_router_name(), "");

    #[cfg(feature = "tg-bot")]
    {
        store.telegram.router_name = "DachaGW".to_string();
    }
    #[cfg(not(feature = "tg-bot"))]
    {
        store.telegram["router_name"] = json!("DachaGW");
    }
    assert_eq!(store.effective_custom_router_name(), "DachaGW");

    store.settings.router_name = "MainHomeRouter".to_string();
    assert_eq!(store.effective_custom_router_name(), "MainHomeRouter");
}

#[test]
fn hash_heading_comments_persist_across_reboot_without_existing_issue_761() {
    let dom_raw = "#### 4pda ####\n4pda.ws\n4pda.to\n#### Gemini / Google AI ####\nai.google.dev\naida.googleapis.com";
    let ip_raw = "#### Cloud ####\n1.1.1.0/24\n#### Home ####\n10.10.0.0/16";
    let initial_sections = serde_json::json!({
        "settings": {
            ".type": "settings",
            ".name": "settings",
            ".index": 0,
            "show_tab_outbounds": "0",
            "show_tab_settings_advanced": "0",
            "show_tab_settings_ai": "0"
        },
        "sec_custom": {
            ".type": "section",
            ".name": "sec_custom",
            ".index": 1,
            "label": "Custom",
            "enabled": "1",
            "action": "proxy",
            "connection_type": "proxy",
            "domain": dom_raw,
            "ip_cidr": ip_raw
        },
        "cond_custom": {
            ".type": "condition",
            ".name": "cond_custom",
            ".index": 2,
            "name": "Grouped",
            "condition_type": "atomic",
            "domain": dom_raw,
            "ip_cidr": ip_raw
        }
    });

    let mut store = RouterStoreData::factory_defaults();
    store.import_from_json_sections(initial_sections.as_object().unwrap());

    assert!(!store.settings.show_tab_outbounds);
    assert!(!store.settings.show_tab_settings_advanced);
    assert!(!store.settings.show_tab_settings_ai);

    // Simulate reboot: persist RouterStoreData (`tachyon.json`), reload it, and rebuild
    // `config_sections.json` with `existing = None`.
    let serialized_store = serde_json::to_string(&store).unwrap();
    let reloaded_store: RouterStoreData = serde_json::from_str(&serialized_store).unwrap();

    let rebuilt = sync_store_to_json_sections(&reloaded_store, None);
    assert_eq!(
        rebuilt["settings"]["show_tab_outbounds"].as_str(),
        Some("0")
    );
    assert_eq!(
        rebuilt["settings"]["show_tab_settings_advanced"].as_str(),
        Some("0")
    );
    assert_eq!(
        rebuilt["settings"]["show_tab_settings_ai"].as_str(),
        Some("0")
    );
    assert_eq!(rebuilt["sec_custom"]["domain"].as_str(), Some(dom_raw));
    assert_eq!(rebuilt["sec_custom"]["ip_cidr"].as_str(), Some(ip_raw));
    assert_eq!(rebuilt["cond_custom"]["domain"].as_str(), Some(dom_raw));
    assert_eq!(rebuilt["cond_custom"]["ip_cidr"].as_str(), Some(ip_raw));
    assert!(rebuilt["sec_custom"].get("domains_raw").is_none());
    assert!(rebuilt["sec_custom"].get("user_subnets_raw").is_none());

    // Core config compilation must use only cleaned tokens without any `#` heading lines.
    let compiled = crate::config_gen::compile_core_config(&reloaded_store).unwrap();
    let compiled_str = compiled.to_string();
    assert!(!compiled_str.contains("4pda ####"));
    assert!(compiled_str.contains("4pda.ws"));
    assert!(compiled_str.contains("1.1.1.0/24"));
}

#[test]
fn test_routing_profiles_and_section_mode_overrides_json_roundtrip() {
    let initial_sections = json!({
        "settings": {
            ".type": "settings",
            ".index": 0,
            "routing_profile_mode": "auto",
            "active_routing_profile": "Backup_WAN",
            "routing_profiles": [
                {
                    "id": "Backup_WAN",
                    "name": "Резервный WAN",
                    "trigger_mode": "wan_iface",
                    "trigger_ifaces": ["wanb", "wanb", "wwan0"],
                    "routing_strategy_override": "full_tunnel",
                    "default_tunnel_section": "sec_vpn",
                    "kick_connections": "affected",
                    "priority": 200
                }
            ]
        },
        "sec_vpn": {
            ".type": "section",
            ".index": 1,
            "label": "VPN",
            "connection_type": "proxy",
            "action": "connection",
            "mode_overrides": [
                {
                    "mode": "backup_wan",
                    "behavior": "section",
                    "target_section_id": "sec_backup"
                },
                {
                    "mode": "whitelist",
                    "behavior": "inherit"
                }
            ]
        }
    });

    let mut store = RouterStoreData::factory_defaults();
    store.import_from_json_sections(initial_sections.as_object().unwrap());

    assert_eq!(store.settings.routing_profile_mode, "auto");
    assert_eq!(store.settings.active_routing_profile, "backup_wan");
    assert_eq!(store.settings.routing_profiles.len(), 1);
    assert_eq!(store.settings.routing_profiles[0].id, "backup_wan");
    assert_eq!(
        store.settings.routing_profiles[0].trigger_ifaces,
        vec!["wanb".to_string(), "wwan0".to_string()]
    );

    let sec = store
        .sections
        .iter()
        .find(|s| s.id == "sec_vpn")
        .unwrap()
        .clone();
    assert_eq!(sec.mode_overrides.len(), 1);
    assert_eq!(sec.mode_overrides[0].mode, "backup_wan");
    assert_eq!(sec.mode_overrides[0].behavior, "section");
    assert_eq!(sec.mode_overrides[0].target_section_id, "sec_backup");

    // Re-import settings without profile keys (simulating another settings tab save)
    let partial_settings = json!({
        "settings": {
            ".type": "settings",
            ".index": 0,
            "router_name": "TestRouter"
        },
        "sec_vpn": {
            ".type": "section",
            ".index": 1,
            "label": "VPN Updated"
        }
    });
    store.import_from_json_sections(partial_settings.as_object().unwrap());
    assert_eq!(store.settings.routing_profiles.len(), 1);
    assert_eq!(store.settings.active_routing_profile, "backup_wan");
    assert_eq!(
        store
            .sections
            .iter()
            .find(|s| s.id == "sec_vpn")
            .unwrap()
            .mode_overrides
            .len(),
        1
    );

    let exported = sync_store_to_json_sections(&store, None);
    assert!(exported["settings"]["routing_profiles_json"].is_string());
    assert!(exported["sec_vpn"]["mode_overrides_json"].is_string());
    assert!(exported["settings"].get("routing_profiles").is_none());
    assert!(exported["sec_vpn"].get("mode_overrides").is_none());

    let mut roundtrip = RouterStoreData::factory_defaults();
    roundtrip.import_from_json_sections(exported.as_object().unwrap());
    assert_eq!(
        roundtrip.settings.routing_profiles,
        store.settings.routing_profiles
    );
    assert_eq!(
        roundtrip
            .sections
            .iter()
            .find(|s| s.id == "sec_vpn")
            .unwrap()
            .mode_overrides,
        sec.mode_overrides
    );
}

#[test]
fn test_validate_webrtc_stun_exception_rules() {
    let valid_v4 = WebrtcStunException {
        id: "pc_ts".into(),
        enabled: true,
        label: "PC".into(),
        source: "192.168.1.50".into(),
        target_mode: "cidr".into(),
        target_cidrs: vec!["203.0.113.0/24".into()],
        udp_ports: vec![3478],
    };
    assert!(validate_webrtc_stun_exception(&valid_v4).is_ok());

    let valid_mac = WebrtcStunException {
        source: "aa:bb:cc:dd:ee:ff".into(),
        target_mode: "tailscale_derp".into(),
        target_cidrs: Vec::new(),
        ..valid_v4.clone()
    };
    assert!(validate_webrtc_stun_exception(&valid_mac).is_ok());

    let bad_empty_src = WebrtcStunException {
        source: "".into(),
        ..valid_v4.clone()
    };
    assert!(validate_webrtc_stun_exception(&bad_empty_src).is_err());

    let bad_wild_src = WebrtcStunException {
        source: "0.0.0.0/0".into(),
        ..valid_v4.clone()
    };
    assert!(validate_webrtc_stun_exception(&bad_wild_src).is_err());

    let bad_wild_dst = WebrtcStunException {
        target_cidrs: vec!["::/0".into()],
        ..valid_v4.clone()
    };
    assert!(validate_webrtc_stun_exception(&bad_wild_dst).is_err());

    let bad_empty_dst = WebrtcStunException {
        target_cidrs: Vec::new(),
        ..valid_v4.clone()
    };
    assert!(validate_webrtc_stun_exception(&bad_empty_dst).is_err());

    let bad_port = WebrtcStunException {
        udp_ports: vec![0],
        ..valid_v4
    };
    assert!(validate_webrtc_stun_exception(&bad_port).is_err());
}

#[test]
fn test_user_subnets_edit_and_clear_survives_uci_roundtrip() {
    let mut store = RouterStoreData::default();
    let initial = serde_json::json!({
        "cond_ips": {
            ".type": "condition",
            ".name": "cond_ips",
            ".index": 0,
            "name": "Test IPs",
            "condition_type": "atomic",
            "ip_cidr": "162.159.207.0/32"
        },
        "sec_vpn": {
            ".type": "section",
            ".name": "sec_vpn",
            ".index": 1,
            "label": "VPN",
            "action": "proxy",
            "connection_type": "vless",
            "ip_cidr": "162.159.207.0/32"
        }
    });
    store.import_from_json_sections(initial.as_object().unwrap());

    let cond_subnets = |s: &RouterStoreData| {
        s.conditions
            .iter()
            .find(|c| c.id == "cond_ips")
            .expect("cond_ips")
            .user_subnets
            .clone()
    };
    let sec_subnets = |s: &RouterStoreData| {
        s.sections
            .iter()
            .find(|sec| sec.id == "sec_vpn")
            .expect("sec_vpn")
            .user_subnets
            .clone()
    };

    assert_eq!(cond_subnets(&store), vec!["162.159.207.0/32".to_string()]);
    assert_eq!(sec_subnets(&store), vec!["162.159.207.0/32".to_string()]);

    let exported = sync_store_to_json_sections(&store, Some(&initial));
    assert_eq!(exported["cond_ips"]["ip_cidr"], "162.159.207.0/32");
    assert_eq!(exported["sec_vpn"]["ip_cidr"], "162.159.207.0/32");
    assert!(exported["cond_ips"].get("user_subnets").is_none());
    assert!(exported["sec_vpn"].get("user_subnets").is_none());

    // Simulate replacing the IP in the UI even if a stale `user_subnets` key stayed in the mirror.
    let mut replaced = exported.clone();
    replaced["cond_ips"]["ip_cidr"] = serde_json::json!("104.20.26.136/32");
    replaced["cond_ips"]["user_subnets"] = serde_json::json!(["162.159.207.0/32"]);
    replaced["sec_vpn"]["ip_cidr"] = serde_json::json!("104.20.26.136/32");
    replaced["sec_vpn"]["user_subnets"] = serde_json::json!(["162.159.207.0/32"]);
    store.import_from_json_sections(replaced.as_object().unwrap());
    assert_eq!(cond_subnets(&store), vec!["104.20.26.136/32".to_string()]);
    assert_eq!(sec_subnets(&store), vec!["104.20.26.136/32".to_string()]);

    let reexported = sync_store_to_json_sections(&store, Some(&replaced));
    assert_eq!(reexported["cond_ips"]["ip_cidr"], "104.20.26.136/32");
    assert_eq!(reexported["sec_vpn"]["ip_cidr"], "104.20.26.136/32");
    assert!(reexported["cond_ips"].get("user_subnets").is_none());
    assert!(reexported["sec_vpn"].get("user_subnets").is_none());

    // Clearing `ip_cidr` (removal after re-export or empty string) must completely empty `user_subnets`.
    let mut cleared = reexported.clone();
    cleared["cond_ips"]
        .as_object_mut()
        .unwrap()
        .remove("ip_cidr");
    cleared["sec_vpn"]["ip_cidr"] = serde_json::json!("");
    cleared["sec_vpn"]["user_subnets"] = serde_json::json!(["104.20.26.136/32"]);
    store.import_from_json_sections(cleared.as_object().unwrap());
    assert!(cond_subnets(&store).is_empty());
    assert!(sec_subnets(&store).is_empty());

    let final_export = sync_store_to_json_sections(&store, Some(&cleared));
    assert!(final_export["cond_ips"].get("ip_cidr").is_none());
    assert!(final_export["cond_ips"].get("user_subnets").is_none());
    assert!(final_export["sec_vpn"].get("ip_cidr").is_none());
    assert!(final_export["sec_vpn"].get("user_subnets").is_none());
}

#[test]
fn test_routing_section_mac_in_source_ip_cidr_survives_uci_and_json_roundtrip() {
    let mut store = RouterStoreData::default();
    let initial = serde_json::json!({
        "sec_tv": {
            ".type": "section",
            ".name": "sec_tv",
            ".index": 0,
            "label": "TV",
            "enabled": "1",
            "action": "connection",
            "source_ip_cidr": ["192.168.1.50", "aa:bb:cc:dd:ee:ff", "11-22-33-44-55-66"]
        }
    });
    store.import_from_json_sections(initial.as_object().unwrap());

    let sec = store
        .sections
        .iter()
        .find(|s| s.id == "sec_tv")
        .expect("sec_tv");
    assert_eq!(sec.source_ip_cidr, vec!["192.168.1.50".to_string()]);
    assert_eq!(
        sec.source_macs,
        vec![
            "aa:bb:cc:dd:ee:ff".to_string(),
            "11:22:33:44:55:66".to_string()
        ]
    );

    let exported = sync_store_to_json_sections(&store, Some(&initial));
    assert_eq!(
        exported["sec_tv"]["source_ip_cidr"],
        serde_json::json!(["192.168.1.50"])
    );
    assert_eq!(
        exported["sec_tv"]["source_macs"],
        serde_json::json!(["aa:bb:cc:dd:ee:ff", "11:22:33:44:55:66"])
    );

    let mut store_reimported = RouterStoreData::default();
    store_reimported.import_from_json_sections(exported.as_object().unwrap());
    let sec2 = store_reimported
        .sections
        .iter()
        .find(|s| s.id == "sec_tv")
        .expect("sec_tv after roundtrip");
    assert_eq!(sec2.source_ip_cidr, vec!["192.168.1.50".to_string()]);
    assert_eq!(
        sec2.source_macs,
        vec![
            "aa:bb:cc:dd:ee:ff".to_string(),
            "11:22:33:44:55:66".to_string()
        ]
    );
}

#[cfg(feature = "server-inbounds")]
#[test]
fn test_uci_import_mieru_listen_port_range_clears_stale_and_updates_multi_spec() {
    let mut store = RouterStoreData::empty_base();
    let sections = serde_json::json!({
        "srv_stale": {
            ".type": "server",
            ".name": "srv_stale",
            ".index": 0,
            "protocol": "mieru",
            "listen_port": "8443",
            "listen_port_range": "2012-2022"
        },
        "srv_new_range": {
            ".type": "server",
            ".name": "srv_new_range",
            ".index": 1,
            "protocol": "mieru",
            "listen_port": "3000-3010",
            "listen_port_range": "2012-2022"
        },
        "srv_list": {
            ".type": "server",
            ".name": "srv_list",
            ".index": 2,
            "protocol": "mieru",
            "listen_port": "4010, 4020"
        },
        "srv_valid_range": {
            ".type": "server",
            ".name": "srv_valid_range",
            ".index": 3,
            "protocol": "mieru",
            "listen_port": "2012",
            "listen_port_range": "2012-2022"
        }
    });
    store.import_from_json_sections(sections.as_object().unwrap());

    let stale = store
        .servers
        .iter()
        .find(|s| s.id == "srv_stale")
        .expect("srv_stale");
    assert_eq!(stale.listen_port, 8443);
    assert_eq!(stale.listen_port_range, "");

    let new_range = store
        .servers
        .iter()
        .find(|s| s.id == "srv_new_range")
        .expect("srv_new_range");
    assert_eq!(new_range.listen_port, 3000);
    assert_eq!(new_range.listen_port_range, "3000-3010");

    let list = store
        .servers
        .iter()
        .find(|s| s.id == "srv_list")
        .expect("srv_list");
    assert_eq!(list.listen_port, 4010);
    assert_eq!(list.listen_port_range, "4010, 4020");

    let valid = store
        .servers
        .iter()
        .find(|s| s.id == "srv_valid_range")
        .expect("srv_valid_range");
    assert_eq!(valid.listen_port, 2012);
    assert_eq!(valid.listen_port_range, "2012-2022");
}

#[test]
fn test_issue_804_uci_import_and_migration_condition_operator_default_or_v1() {
    // 1. UCI import without condition_operator or with empty condition_operator defaults to "or"
    let uci_raw = "\
config condition 'cond_one'
\toption enabled '1'
\toption name 'Set One'
\tlist user_domains 'one.example'

config condition 'cond_two'
\toption enabled '1'
\toption name 'Set Two'
\tlist user_domains 'two.example'

config section 'sec_two_sets'
\toption enabled '1'
\toption label 'Two Pool Sets'
\toption action 'proxy'
\tlist condition_refs 'cond_one'
\tlist condition_refs 'cond_two'

config section 'sec_empty_op'
\toption enabled '1'
\toption label 'Empty Op'
\toption action 'proxy'
\toption condition_operator ''
\tlist condition_refs 'cond_one'
";
    let blocks = parse_legacy_uci_blocks(uci_raw);
    let mut imported_store = RouterStoreData::empty_base();
    imported_store.import_from_blocks_with_cache(&blocks, Path::new("/nonexistent-sub-cache"));
    let s1 = imported_store
        .sections
        .iter()
        .find(|s| s.id == "sec_two_sets")
        .expect("sec_two_sets");
    assert_eq!(s1.condition_operator, "or");
    let s2 = imported_store
        .sections
        .iter()
        .find(|s| s.id == "sec_empty_op")
        .expect("sec_empty_op");
    assert_eq!(s2.condition_operator, "or");

    // 2. Migration section_condition_operator_default_or_v1:
    //    - restores wiped empty cond_ai ("AI & Cloud Services")
    //    - migrates <2 refs with "and"/"" to "or"
    //    - migrates >=2 destination-only refs with "and" and empty expression to "or"
    //    - preserves intentional device AND destination and TCP AND port intersections
    //    - is idempotent via applied_migrations
    let mut store = RouterStoreData::empty_base();
    store.conditions = vec![
        TrafficCondition {
            id: "cond_ai".to_string(),
            enabled: true,
            name: "AI & Cloud Services".to_string(),
            condition_type: "atomic".to_string(),
            community_subnets: true,
            ..Default::default()
        },
        TrafficCondition {
            id: "cond_media".to_string(),
            enabled: true,
            name: "YouTube & Media".to_string(),
            condition_type: "atomic".to_string(),
            community_lists: vec!["youtube".to_string()],
            ..Default::default()
        },
        TrafficCondition {
            id: "cond_device".to_string(),
            enabled: true,
            name: "Gaming PC".to_string(),
            condition_type: "atomic".to_string(),
            client_ips: vec!["192.168.1.50/32".to_string()],
            ..Default::default()
        },
        TrafficCondition {
            id: "cond_tcp".to_string(),
            enabled: true,
            name: "TCP Only".to_string(),
            condition_type: "atomic".to_string(),
            l4_proto: "tcp".to_string(),
            ..Default::default()
        },
        TrafficCondition {
            id: "cond_port_443".to_string(),
            enabled: true,
            name: "Port 443".to_string(),
            condition_type: "atomic".to_string(),
            ports: vec!["443".to_string()],
            ..Default::default()
        },
    ];
    store.sections = vec![
        RoutingSection {
            id: "sec_single_and".to_string(),
            enabled: true,
            condition_refs: vec!["cond_media".to_string()],
            condition_operator: "and".to_string(),
            ..Default::default()
        },
        RoutingSection {
            id: "sec_two_dest_and".to_string(),
            enabled: true,
            condition_refs: vec!["cond_ai".to_string(), "cond_media".to_string()],
            condition_operator: "and".to_string(),
            ..Default::default()
        },
        RoutingSection {
            id: "sec_device_and_dest".to_string(),
            enabled: true,
            condition_refs: vec!["cond_device".to_string(), "cond_media".to_string()],
            condition_operator: "and".to_string(),
            ..Default::default()
        },
        RoutingSection {
            id: "sec_tcp_and_port".to_string(),
            enabled: true,
            condition_refs: vec!["cond_tcp".to_string(), "cond_port_443".to_string()],
            condition_operator: "and".to_string(),
            ..Default::default()
        },
        RoutingSection {
            id: "sec_explicit_not".to_string(),
            enabled: true,
            condition_refs: vec!["cond_media".to_string()],
            condition_operator: "not".to_string(),
            ..Default::default()
        },
    ];

    assert!(store.apply_section_condition_operator_default_or_v1());
    assert!(
        store
            .applied_migrations
            .iter()
            .any(|m| m == "section_condition_operator_default_or_v1")
    );

    let restored_ai = store
        .conditions
        .iter()
        .find(|c| c.id == "cond_ai")
        .expect("cond_ai");
    assert_eq!(
        restored_ai.community_lists,
        vec![
            "openai".to_string(),
            "anthropic".to_string(),
            "google_ai".to_string()
        ]
    );

    let by_id = |id: &str| {
        store
            .sections
            .iter()
            .find(|s| s.id == id)
            .expect(id)
            .condition_operator
            .as_str()
    };
    assert_eq!(by_id("sec_single_and"), "or");
    assert_eq!(by_id("sec_two_dest_and"), "or");
    assert_eq!(by_id("sec_device_and_dest"), "and");
    assert_eq!(by_id("sec_tcp_and_port"), "and");
    assert_eq!(by_id("sec_explicit_not"), "not");

    // Idempotency: user can explicitly switch a 2-dest section back to "and" or clear cond_ai later
    store.sections[1].condition_operator = "and".to_string();
    store.conditions[0].community_lists.clear();
    assert!(!store.apply_section_condition_operator_default_or_v1());
    assert_eq!(store.sections[1].condition_operator, "and");
    assert!(store.conditions[0].community_lists.is_empty());

    // Boolean expression parser check
    let expr =
        parse_condition_bool_expr("cond_ai OR (cond_device AND NOT cond_media)").expect("expr");
    assert_eq!(
        expr,
        ConditionBoolExpr::Or(vec![
            ConditionBoolExpr::Cond("cond_ai".to_string()),
            ConditionBoolExpr::And(vec![
                ConditionBoolExpr::Cond("cond_device".to_string()),
                ConditionBoolExpr::Not(Box::new(ConditionBoolExpr::Cond("cond_media".to_string()))),
            ]),
        ])
    );
}

#[test]
fn test_issue839_awg_outbound_fields_survive_yaml_reboot_and_edit_roundtrip() {
    let uci = "\
config outbound_source 'awg_v4'
\toption enabled '1'
\toption name 'AWG IPv4'
\toption source_type 'awg'
\toption awg_version '2.0'
\toption awg_private_key 'PRIVKEY_V4=='
\toption awg_peer_public_key 'PUBKEY_V4=='
\toption awg_preshared_key 'PSK_V4=='
\toption awg_server_address '203.0.113.10'
\toption awg_server_port '51820'
\toption awg_mtu '1408'
\tlist awg_local_address '10.8.0.2/32'

config outbound_source 'awg_v6'
\toption enabled '1'
\toption name 'AWG IPv6'
\toption source_type 'awg'
\toption awg_private_key 'PRIVKEY_V6=='
\toption awg_peer_public_key 'PUBKEY_V6=='
\toption awg_server_address '2001:db8::10'
\toption awg_server_port '2408'
\toption awg_mtu '1280'
\tlist awg_local_address '10.9.0.2/32'
";
    let parsed = parse_uci_text_to_json_sections(uci);
    let mut store = RouterStoreData::default();
    store.import_from_json_sections(&parsed);

    // Simulate router reboot: YAML serialization/deserialization without `existing` UCI sections.
    let store_val = serde_json::to_value(&store).expect("serialize store json");
    let yaml = crate::yaml_codec::to_yaml_string(&store_val);
    let parsed_val = crate::yaml_codec::parse_yaml(&yaml).expect("parse yaml after reboot");
    let rebooted: RouterStoreData =
        serde_json::from_value(parsed_val).expect("deserialize store after reboot");
    let exported = sync_store_to_json_sections(&rebooted, None);

    assert_eq!(exported["awg_v4"]["awg_private_key"], "PRIVKEY_V4==");
    assert_eq!(exported["awg_v4"]["awg_peer_public_key"], "PUBKEY_V4==");
    assert_eq!(exported["awg_v4"]["awg_preshared_key"], "PSK_V4==");
    assert_eq!(exported["awg_v4"]["awg_server_address"], "203.0.113.10");
    assert_eq!(exported["awg_v4"]["awg_server_port"], "51820");
    assert_eq!(exported["awg_v4"]["awg_mtu"], "1408");
    assert_eq!(exported["awg_v4"]["wg_endpoint"], "203.0.113.10:51820");

    assert_eq!(exported["awg_v6"]["awg_private_key"], "PRIVKEY_V6==");
    assert_eq!(exported["awg_v6"]["awg_peer_public_key"], "PUBKEY_V6==");
    assert_eq!(exported["awg_v6"]["awg_server_address"], "2001:db8::10");
    assert_eq!(exported["awg_v6"]["awg_server_port"], "2408");
    assert_eq!(exported["awg_v6"]["awg_mtu"], "1280");
    assert_eq!(exported["awg_v6"]["wg_endpoint"], "[2001:db8::10]:2408");

    // Editing awg_* fields and clearing awg_preshared_key / awg_mtu must not resurrect old wg_* values.
    let mut edited = exported.clone();
    edited["awg_v4"]["awg_private_key"] = serde_json::json!("NEW_PRIV==");
    edited["awg_v4"]["awg_server_address"] = serde_json::json!("198.51.100.77");
    edited["awg_v4"]["awg_server_port"] = serde_json::json!("55555");
    edited["awg_v4"]["awg_preshared_key"] = serde_json::json!("");
    edited["awg_v4"]["awg_mtu"] = serde_json::json!("");

    let mut edited_store = RouterStoreData::default();
    edited_store.import_from_json_sections(edited.as_object().unwrap());
    let src4 = edited_store
        .outbound_sources
        .iter()
        .find(|s| s.id == "awg_v4")
        .unwrap();
    assert_eq!(src4.wg_private_key, "NEW_PRIV==");
    assert_eq!(src4.wg_endpoint, "198.51.100.77:55555");
    assert!(src4.wg_preshared_key.is_empty());
    assert_eq!(src4.wg_mtu, 0);

    let re_exported = sync_store_to_json_sections(&edited_store, Some(&edited));
    assert_eq!(re_exported["awg_v4"]["awg_private_key"], "NEW_PRIV==");
    assert_eq!(re_exported["awg_v4"]["awg_server_address"], "198.51.100.77");
    assert_eq!(re_exported["awg_v4"]["awg_server_port"], "55555");
    assert!(re_exported["awg_v4"].get("awg_preshared_key").is_none());
    assert!(re_exported["awg_v4"].get("awg_mtu").is_none());
}

#[test]
fn test_source_policies_serde_roundtrip_skips_runtime() {
    let cond = TrafficCondition {
        source_macs: vec!["aa:bb:cc:dd:ee:01".into()],
        source_policies: vec!["Policy1".into()],
        resolved_policy_macs: vec!["11:22:33:44:55:66".into()],
        unresolved_source_policies: vec!["Ghost".into()],
        ..Default::default()
    };
    let json = serde_json::to_string(&cond).unwrap();
    assert!(!json.contains("resolved_policy_macs"));
    assert!(!json.contains("unresolved_source_policies"));
    let back: TrafficCondition = serde_json::from_str(&json).unwrap();
    assert_eq!(back.source_policies, vec!["Policy1".to_string()]);
    assert!(back.resolved_policy_macs.is_empty());
}

#[tokio::test]
async fn test_load_or_create_applies_policy_cache() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "tachyon-policy-cache-{}-{nonce}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");

    let mut data = RouterStoreData::empty_base();
    data.conditions.push(TrafficCondition {
        id: "c1".into(),
        source_policies: vec!["Policy1".into()],
        ..Default::default()
    });
    let store_path = dir.join("store.json");
    std::fs::write(&store_path, serde_json::to_string(&data).unwrap()).unwrap();

    let mut snap = crate::keenetic_policy::PolicySnapshot::default();
    snap.policies
        .push(crate::keenetic_policy::PolicyCacheEntry {
            id: "Policy1".into(),
            description: String::new(),
            macs: vec!["aa:bb:cc:dd:ee:01".into()],
        });
    crate::keenetic_policy::save_cache(&dir.join("keenetic-policy-macs.json"), &mut snap).unwrap();

    let state = AppState::load_or_create(&store_path).unwrap();
    let d = state.data.read().await;
    assert_eq!(
        d.conditions[0].resolved_policy_macs,
        vec!["aa:bb:cc:dd:ee:01".to_string()]
    );
    assert!(d.conditions[0].unresolved_source_policies.is_empty());

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn test_effective_source_macs_unions_and_dedups() {
    let mut s = RoutingSection {
        source_macs: vec!["AA:BB:CC:DD:EE:01".into()],
        resolved_policy_macs: vec![
            "aa:bb:cc:dd:ee:01".into(),
            "11:22:33:44:55:66".into(),
            "bogus".into(),
        ],
        ..Default::default()
    };
    let eff = s.effective_source_macs();
    assert_eq!(
        eff,
        vec![
            "aa:bb:cc:dd:ee:01".to_string(),
            "11:22:33:44:55:66".to_string()
        ]
    );
    assert!(!s.source_scope_failed_closed());
    s.source_policies = vec!["Ghost".into()];
    s.unresolved_source_policies = vec!["Ghost".into()];
    assert!(s.source_scope_failed_closed());
}

#[test]
fn test_cleanup_dangling_section_refs_removes_all_links() {
    let mut data = RouterStoreData::default();
    data.settings.default_tunnel_section = "S_YT_copy".to_string();
    data.settings.dns_detour_section = "S_YT_copy".to_string();
    data.settings.routing_profiles.push(RoutingProfile {
        id: "backup".to_string(),
        default_tunnel_section: "S_YT_copy".to_string(),
        ..Default::default()
    });
    data.sections.push(RoutingSection {
        id: "Main".to_string(),
        outbound_detour_enabled: true,
        outbound_detour_section: "S_YT_copy".to_string(),
        dns_detour_section: "S_YT_copy".to_string(),
        mode_overrides: vec![SectionModeOverride {
            mode: "backup".to_string(),
            target_section_id: "S_YT_copy".to_string(),
            ..Default::default()
        }],
        ..Default::default()
    });
    data.balancers.push(BalancerConfig {
        id: "Bl_VPN".to_string(),
        fallback_section: "S_YT_copy".to_string(),
        ..Default::default()
    });
    data.outbound_sources.push(OutboundSource {
        id: "src1".to_string(),
        download_via_proxy_section: "S_YT_copy".to_string(),
        outbound_detour_section: "S_YT_copy".to_string(),
        ..Default::default()
    });

    data.cleanup_dangling_section_refs("S_YT_copy");

    assert!(data.settings.default_tunnel_section.is_empty());
    assert!(data.settings.dns_detour_section.is_empty());
    assert!(
        data.settings.routing_profiles[0]
            .default_tunnel_section
            .is_empty()
    );
    assert!(!data.sections[0].outbound_detour_enabled);
    assert!(data.sections[0].outbound_detour_section.is_empty());
    assert!(data.sections[0].dns_detour_section.is_empty());
    assert!(data.sections[0].mode_overrides.is_empty());
    assert!(data.balancers[0].fallback_section.is_empty());
    assert!(
        data.outbound_sources[0]
            .download_via_proxy_section
            .is_empty()
    );
    assert!(data.outbound_sources[0].outbound_detour_section.is_empty());
}

#[test]
fn test_issues_857_858_sni_custom_json_and_urltest_active_check_sync() {
    let mut data = RouterStoreData::default();
    data.outbound_sources.push(OutboundSource {
        id: "src_naive".to_string(),
        enabled: true,
        source_type: "naive".to_string(),
        server: "new.example.com".to_string(),
        sni: "new.example.com".to_string(),
        tls_sni: "old.example.com".to_string(),
        ..Default::default()
    });
    data.outbound_sources.push(OutboundSource {
        id: "src_legacy_json".to_string(),
        enabled: true,
        source_type: "custom_json".to_string(),
        custom_json:
            r#"{"type":"socks","tag":"legacy-socks","server":"127.0.0.1","server_port":1080}"#
                .to_string(),
        ..Default::default()
    });
    data.balancers.push(BalancerConfig {
        id: "bal_ut".to_string(),
        enabled: true,
        name: "Fast".to_string(),
        balancer_type: "urltest".to_string(),
        check_interval: 180,
        active_check_interval: "15s".to_string(),
        urltest_active_check_interval: String::new(),
        ..Default::default()
    });

    let synced = sync_store_to_json_sections(&data, None);
    assert_eq!(synced["src_naive"]["sni"], "new.example.com");
    assert_eq!(synced["src_naive"]["tls_sni"], "new.example.com");
    assert_eq!(synced["src_legacy_json"]["source_type"], "outbound_json");
    assert_eq!(
        synced["src_legacy_json"]["outbound_jsons"],
        json!([r#"{"type":"socks","tag":"legacy-socks","server":"127.0.0.1","server_port":1080}"#])
    );
    assert!(
        synced["bal_ut"].get("active_check_interval").is_none(),
        "urltest balancer must not export priority active_check_interval=15s"
    );
    assert_eq!(synced["bal_ut"]["check_interval"], "3m");
}

#[test]
fn test_amnezia_premium_source_serde_and_uci_roundtrip() {
    let legacy_json = json!({
        "id": "src_sub",
        "name": "Legacy",
        "source_type": "subscription"
    });
    let legacy: OutboundSource =
        serde_json::from_value(legacy_json).expect("deserialize legacy source");
    assert!(legacy.amnezia_premium_key.is_empty());
    assert!(legacy.amnezia_premium_meta.is_none());
    let serialized = serde_json::to_value(&legacy).expect("serialize legacy");
    assert!(serialized.get("amnezia_premium_key").is_none());
    assert!(serialized.get("amnezia_premium_meta").is_none());

    let mut data = RouterStoreData::default();
    data.outbound_sources.push(OutboundSource {
        id: "amz_prem_1".to_string(),
        enabled: true,
        name: "Amnezia Premium".to_string(),
        source_type: "amnezia_premium".to_string(),
        amnezia_premium_key: "vpn://testkey".to_string(),
        amnezia_premium_endpoint: "https://gw.example.invalid".to_string(),
        amnezia_premium_public_key: "-----BEGIN PUBLIC KEY-----\nTEST\n-----END PUBLIC KEY-----"
            .to_string(),
        amnezia_premium_protocol: "all".to_string(),
        amnezia_device_uuid: "11111111-1111-4111-8111-111111111111".to_string(),
        amnezia_wg_privkey: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".to_string(),
        amnezia_xray_uuid: "22222222-2222-4222-8222-222222222222".to_string(),
        amnezia_premium_meta: Some(Box::new(AmneziaPremiumMeta {
            description: "Premium Plan".to_string(),
            api_endpoint: "https://gw.example.invalid".to_string(),
            service_type: "amnezia-premium".to_string(),
            subscription_status: "active".to_string(),
            end_date: "2027-01-01T00:00:00Z".to_string(),
            expire_unix: 1_798_761_600,
            active_device_count: Some(1),
            max_device_count: Some(5),
            locations: vec![AmneziaPremiumLocation {
                country_code: "DE".to_string(),
                country_name: "Germany".to_string(),
                protocols: vec!["awg".to_string(), "xray".to_string()],
            }],
            active_countries: Vec::new(),
            last_error: String::new(),
            last_sync_unix: 1_750_000_000,
            rate_limited_until_unix: 0,
        })),
        ..Default::default()
    });

    let synced = sync_store_to_json_sections(&data, None);
    let mut reimported = RouterStoreData::default();
    reimported.import_from_json_sections(synced.as_object().expect("sections object"));
    let got = reimported
        .outbound_sources
        .iter()
        .find(|s| s.id == "amz_prem_1")
        .expect("amz_prem_1");
    assert_eq!(got.source_type, "amnezia_premium");
    assert_eq!(got.amnezia_premium_key, "vpn://testkey");
    assert_eq!(got.amnezia_premium_endpoint, "https://gw.example.invalid");
    assert_eq!(got.amnezia_premium_protocol, "all");
    assert_eq!(
        got.amnezia_device_uuid,
        "11111111-1111-4111-8111-111111111111"
    );
    assert_eq!(
        got.amnezia_wg_privkey,
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
    );
    assert_eq!(
        got.amnezia_xray_uuid,
        "22222222-2222-4222-8222-222222222222"
    );
    let meta = got.amnezia_premium_meta.as_ref().expect("meta preserved");
    assert_eq!(meta.subscription_status, "active");
    assert_eq!(meta.locations.len(), 1);
    assert_eq!(meta.locations[0].country_code, "DE");
    assert_eq!(meta.locations[0].protocols, vec!["awg", "xray"]);
}

#[test]
fn test_subscription_fetch_settings_change_clears_preferred_user_agent_and_keeps_cache() {
    let mut store = RouterStoreData::default();
    store.outbound_sources.push(OutboundSource {
        id: "sub_1".to_string(),
        enabled: true,
        name: "Sub 1".to_string(),
        source_type: "subscription".to_string(),
        subscription_urls: vec!["https://example.com/sub".to_string()],
        auto_user_agent: true,
        user_agent: String::new(),
        auto_hwid: true,
        hwid: String::new(),
        sub_preferred_user_agent: "Happ/4.6.2".to_string(),
        cached_nodes: vec![ParsedProxyNode {
            tag: "node-1".to_string(),
            protocol: "vless".to_string(),
            server: "1.example.com".to_string(),
            server_port: 443,
            ..Default::default()
        }],
        ..Default::default()
    });

    // 1. Unchanged fetch settings preserve cached_nodes AND sub_preferred_user_agent.
    let same_sections = sync_store_to_json_sections(&store, None);
    store.import_from_json_sections(same_sections.as_object().unwrap());
    let after_same = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "sub_1")
        .unwrap();
    assert_eq!(after_same.cached_nodes.len(), 1);
    assert_eq!(after_same.sub_preferred_user_agent, "Happ/4.6.2");

    // 2. Switching to manual user_agent clears sub_preferred_user_agent while keeping cached_nodes.
    let mut manual_sections = same_sections.clone();
    manual_sections["sub_1"]["auto_user_agent"] = json!("0");
    manual_sections["sub_1"]["user_agent"] = json!("v2rayNG/2.3.15");
    store.import_from_json_sections(manual_sections.as_object().unwrap());
    let after_manual = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "sub_1")
        .unwrap();
    assert_eq!(after_manual.cached_nodes.len(), 1);
    assert!(after_manual.sub_preferred_user_agent.is_empty());

    // 3. Switching back to auto_user_agent=true even if a stale preferred UA remained clears it.
    store.outbound_sources[0].sub_preferred_user_agent = "StaleManual/1.0".to_string();
    let mut auto_sections = manual_sections.clone();
    auto_sections["sub_1"]["auto_user_agent"] = json!("1");
    store.import_from_json_sections(auto_sections.as_object().unwrap());
    let after_auto = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "sub_1")
        .unwrap();
    assert_eq!(after_auto.cached_nodes.len(), 1);
    assert!(after_auto.sub_preferred_user_agent.is_empty());

    // 4. Changing HWID / device headers / accept_language clears sub_preferred_user_agent.
    store.outbound_sources[0].sub_preferred_user_agent = "Happ/4.6.2".to_string();
    let mut hdr_sections = auto_sections.clone();
    hdr_sections["sub_1"]["accept_language"] = json!("ru-RU");
    store.import_from_json_sections(hdr_sections.as_object().unwrap());
    let after_hdr = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "sub_1")
        .unwrap();
    assert!(after_hdr.sub_preferred_user_agent.is_empty());

    let base = OutboundSource {
        subscription_urls: vec!["https://example.com/sub".to_string()],
        auto_user_agent: true,
        auto_hwid: true,
        ..Default::default()
    };
    let mut changed = base.clone();
    changed.device_os = "Android".to_string();
    assert!(subscription_fetch_settings_changed(&base, &changed));
    assert!(!subscription_fetch_settings_changed(&base, &base));
}

#[test]
fn test_load_cached_subscription_nodes_preserves_urltest_groups() {
    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let cache_dir = std::env::temp_dir().join(format!("tachyon_uci_ut_{uniq}"));
    std::fs::create_dir_all(&cache_dir).expect("mkdir");
    let cache_file = cache_dir.join("sub_legacy.json");
    let payload = json!({
        "outbounds": [
            {
                "type": "urltest",
                "tag": "auto-nl",
                "remark": "🇳🇱 Netherlands Auto",
                "outbounds": ["proxy-t1-nl-103", "proxy-t1-nl-104"]
            },
            {
                "type": "vless",
                "tag": "proxy-t1-nl-103",
                "server": "198.51.100.10",
                "server_port": 443,
                "__tachyon_hidden": true
            }
        ]
    });
    std::fs::write(&cache_file, payload.to_string()).expect("write cache");

    let mut src = OutboundSource {
        id: "sub_legacy".to_string(),
        source_type: "subscription".to_string(),
        ..Default::default()
    };
    load_cached_subscription_nodes_from(&mut src, &cache_dir);
    let _ = std::fs::remove_dir_all(&cache_dir);

    assert_eq!(src.cached_nodes.len(), 2);
    let ut = src
        .cached_nodes
        .iter()
        .find(|n| n.tag == "auto-nl")
        .expect("urltest group must be preserved");
    assert_eq!(ut.protocol, "urltest");
    assert_eq!(ut.server_port, 0);
    assert_eq!(ut.raw_uri, "json:urltest|🇳🇱 Netherlands Auto");

    let member = src
        .cached_nodes
        .iter()
        .find(|n| n.tag == "proxy-t1-nl-103")
        .expect("member node preserved");
    assert_eq!(member.raw_uri, "json:hidden|🇳🇱 Netherlands Auto");
    assert_eq!(member.country, "NL");
}

#[test]
fn test_section_dns_server_legacy_alias_deserializes() {
    let legacy: RoutingSection = serde_json::from_value(json!({
        "id": "sec_dns_legacy",
        "dns_server": ["https://1.1.1.1/dns-query"]
    }))
    .expect("deserialize legacy dns_server alias");
    assert_eq!(legacy.dns_servers, vec!["https://1.1.1.1/dns-query"]);

    let canonical: RoutingSection = serde_json::from_value(json!({
        "id": "sec_dns_canon",
        "dns_servers": ["https://8.8.8.8/dns-query"]
    }))
    .expect("deserialize canonical dns_servers");
    assert_eq!(canonical.dns_servers, vec!["https://8.8.8.8/dns-query"]);
}

#[test]
fn test_effective_auto_flag_explicit_off_overrides_legacy_true() {
    assert!(!effective_auto_flag(true, "0", true));
    assert!(!effective_auto_flag(true, "false", true));
    assert!(!effective_auto_flag(true, "off", true));
    assert!(effective_auto_flag(false, "1", false));
    assert!(effective_auto_flag(false, "auto", true));
    assert!(!effective_auto_flag(false, "auto", false));
}

fn build_populated_yaml_test_store() -> RouterStoreData {
    let mut store = RouterStoreData::factory_defaults();
    store.sections = vec![RoutingSection {
        id: "VPN-Test".to_string(),
        enabled: true,
        label: "VPN Test Section".to_string(),
        action: "connection".to_string(),
        connection_type: "proxy".to_string(),
        condition_refs: vec!["Cond-Test".to_string()],
        outbound_source_refs: vec!["Sub-Test".to_string()],
        ..Default::default()
    }];
    store.conditions = vec![TrafficCondition {
        id: "Cond-Test".to_string(),
        enabled: true,
        name: "Test Condition".to_string(),
        condition_type: "atomic".to_string(),
        domains: vec!["example.org".to_string()],
        ..Default::default()
    }];
    store.outbound_sources = vec![OutboundSource {
        id: "Sub-Test".to_string(),
        enabled: true,
        name: "Test Subscription".to_string(),
        source_type: "subscription".to_string(),
        subscription_urls: vec!["https://example.org/sub".to_string()],
        ..Default::default()
    }];
    store
}

#[tokio::test]
async fn test_empty_or_whitespace_yaml_store_recovers_from_known_good() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_empty_yaml_lkg_{}_{}",
        std::process::id(),
        crate::crypto_gen::generate_hex(4)
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let yaml_path = dir.join("tachyon.yaml");
    let lkg_path = dir.join("tachyon.known_good.yaml");

    let populated = build_populated_yaml_test_store();
    write_store_json_if_changed(&yaml_path, &populated).expect("write yaml");
    write_store_json_if_changed(&lkg_path, &populated).expect("write lkg");

    for empty_payload in ["", "   \n# truncated after sudden reboot\n  \n"] {
        std::fs::write(&yaml_path, empty_payload.as_bytes()).expect("truncate yaml");
        let state = AppState::load_or_create(&yaml_path).expect("recover from LKG");
        let guard = state.data.read().await;
        assert_eq!(guard.sections.len(), 1);
        assert_eq!(guard.sections[0].id, "VPN-Test");
        assert_eq!(guard.conditions.len(), 1);
        assert_eq!(guard.conditions[0].id, "Cond-Test");
        assert_eq!(guard.outbound_sources.len(), 1);
        assert_eq!(guard.outbound_sources[0].id, "Sub-Test");
        drop(guard);
        assert!(
            state
                .live
                .read()
                .await
                .last_store_recovery_warning
                .is_some(),
            "recovery warning expected for payload {empty_payload:?}"
        );
        let restored_raw = std::fs::read_to_string(&yaml_path).expect("read restored yaml");
        assert!(restored_raw.contains("VPN-Test"));
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_truncated_data_plane_only_yaml_recovers_control_plane_from_known_good() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_dp_only_yaml_lkg_{}_{}",
        std::process::id(),
        crate::crypto_gen::generate_hex(4)
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let yaml_path = dir.join("tachyon.yaml");
    let lkg_path = dir.join("tachyon.known_good.yaml");

    let populated = build_populated_yaml_test_store();
    write_store_json_if_changed(&yaml_path, &populated).expect("write yaml");
    write_store_json_if_changed(&lkg_path, &populated).expect("write lkg");

    let dp_only = "schema: tachyon/v1\nupstreams:\n  - id: direct\n    type: direct\n";
    std::fs::write(&yaml_path, dp_only.as_bytes()).expect("write dp-only yaml");

    let state = AppState::load_or_create(&yaml_path).expect("recover control plane from LKG");
    {
        let guard = state.data.read().await;
        assert_eq!(guard.sections.len(), 1);
        assert_eq!(guard.sections[0].id, "VPN-Test");
        assert_eq!(guard.conditions[0].id, "Cond-Test");
        assert_eq!(guard.outbound_sources[0].id, "Sub-Test");
    }

    // External loss of `router:` on disk while AppState is running must be rejected by reload_from_disk
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&yaml_path, dp_only.as_bytes()).expect("overwrite live yaml with dp-only");
    assert!(
        state.reload_from_disk().await.is_err(),
        "reload_from_disk must reject sudden loss of router control plane when in-memory store is populated"
    );
    assert_eq!(state.data.read().await.sections[0].id, "VPN-Test");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_write_core_runtime_config_never_strips_control_plane_from_store_yaml() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_core_write_cp_{}_{}",
        std::process::id(),
        crate::crypto_gen::generate_hex(4)
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let yaml_path = dir.join("tachyon.yaml");
    let lkg_path = dir.join("tachyon.known_good.yaml");

    let populated = build_populated_yaml_test_store();
    write_store_json_if_changed(&yaml_path, &populated).expect("write yaml");
    write_store_json_if_changed(&lkg_path, &populated).expect("write lkg");

    let dp_cfg = serde_json::json!({
        "log": { "level": "warn" },
        "outbounds": [{ "type": "direct", "tag": "direct" }],
        "route": { "final": "direct" }
    });

    // Even if tachyon.yaml was momentarily emptied on disk, LKG control-plane must be preserved
    std::fs::write(&yaml_path, b"").expect("empty yaml");
    crate::core_mgr::CoreManager::write_core_runtime_config_if_changed(&yaml_path, &dp_cfg)
        .expect("write runtime config preserving LKG control plane");
    let after_raw = std::fs::read_to_string(&yaml_path).expect("read yaml");
    let (reloaded, _) = parse_store_from_str_tolerant(&after_raw).expect("parse unified yaml");
    assert_eq!(reloaded.sections.len(), 1);
    assert_eq!(reloaded.sections[0].id, "VPN-Test");
    assert_eq!(reloaded.conditions[0].id, "Cond-Test");
    assert_eq!(reloaded.outbound_sources[0].id, "Sub-Test");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_promote_to_known_good_refuses_to_clobber_populated_lkg_with_empty_store() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_lkg_guard_{}_{}",
        std::process::id(),
        crate::crypto_gen::generate_hex(4)
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let lkg_path = dir.join("tachyon.known_good.yaml");

    let populated = build_populated_yaml_test_store();
    write_store_json_if_changed(&lkg_path, &populated).expect("seed lkg");

    let empty = RouterStoreData::empty_base();
    let written =
        crate::transaction::promote_to_known_good(&lkg_path, &empty).expect("promote guard");
    assert!(!written, "empty store must not clobber populated LKG");

    let preserved = crate::transaction::load_known_good(&lkg_path).expect("load lkg");
    assert_eq!(preserved.sections.len(), 1);
    assert_eq!(preserved.sections[0].id, "VPN-Test");
    assert_eq!(preserved.conditions[0].id, "Cond-Test");
    assert_eq!(preserved.outbound_sources[0].id, "Sub-Test");

    let _ = std::fs::remove_dir_all(&dir);
}
