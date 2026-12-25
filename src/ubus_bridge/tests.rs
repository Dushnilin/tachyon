use super::*;
use crate::store::{OutboundSource, RoutingSection};

#[tokio::test]
async fn lightweight_cli_log_handler_uses_only_recent_log_snapshot() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon-cli-log-snapshot-{}_{}",
        std::process::id(),
        crate::crypto_gen::generate_hex(4)
    ));
    let state =
        Arc::new(AppState::load_or_create(dir.join("store.json")).expect("load test state"));
    {
        let mut live = state.live.write().await;
        live.core_running = true;
        live.core_pid = Some(4321);
        live.core_version = "0.6.9-test".to_string();
        live.recent_logs.push("recent snapshot line".to_string());
    }

    let result = execute_cli_lightweight_methods("check_tachyon_core_logs", &[], &state)
        .await
        .expect("lightweight log handler");
    assert_eq!(result.0, 0);
    assert!(result.1.contains("running (pid 4321, v0.6.9-test)"));
    assert!(result.1.contains("recent snapshot line"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn read_log_tail_returns_last_lines_even_when_file_is_large() {
    let path = std::env::temp_dir().join(format!(
        "tachyon-log-tail-{}-{}.log",
        std::process::id(),
        crate::store::unix_now_u64()
    ));
    let mut body = String::from("old-line-that-must-be-skipped\n");
    body.push_str(&"x".repeat(4096));
    body.push('\n');
    body.push_str("kept-tail-line\n");
    std::fs::write(&path, body).unwrap();

    let tail = read_log_tail(&path, 128);
    let _ = std::fs::remove_file(&path);

    assert!(tail.contains("kept-tail-line"));
    assert!(!tail.contains("old-line-that-must-be-skipped"));
}

#[test]
fn read_log_tail_handles_missing_file() {
    let path = std::env::temp_dir().join("tachyon-log-tail-missing-file.log");
    let _ = std::fs::remove_file(&path);
    assert!(read_log_tail(&path, 4096).is_empty());
}

#[test]
fn service_health_targets_skip_block_sections_and_detect_desync() {
    let sections = vec![
        RoutingSection {
            id: "block".to_string(),
            enabled: true,
            label: "block".to_string(),
            connection_type: "block".to_string(),
            action: "block".to_string(),
            domains: vec!["ads.example.com".to_string()],
            community_lists: vec!["youtube".to_string()],
            ..Default::default()
        },
        RoutingSection {
            id: "media_desync".to_string(),
            enabled: true,
            label: "Media Flow".to_string(),
            connection_type: "desync".to_string(),
            community_lists: vec!["youtube".to_string()],
            user_domains: vec!["domain:*.googlevideo.com".to_string()],
            ..Default::default()
        },
    ];
    let outbounds = vec![OutboundSource {
        id: "ds1".to_string(),
        enabled: true,
        name: "Desync".to_string(),
        source_type: "desync".to_string(),
        ..Default::default()
    }];
    let targets = build_service_health_targets(&sections, &outbounds, &[], false);
    assert!(!targets.is_empty());
    for t in &targets {
        let sec = t.get("section").and_then(Value::as_str).unwrap_or("");
        let dom = t.get("domain").and_then(Value::as_str).unwrap_or("");
        assert_ne!(
            sec, "block",
            "block sections must never appear in service check"
        );
        assert_ne!(dom, "ads.example.com");
    }
    let yt = targets
        .iter()
        .find(|t| t.get("domain").and_then(Value::as_str) == Some("www.youtube.com"))
        .expect("youtube target present");
    assert_eq!(yt.get("route_type").and_then(Value::as_str), Some("desync"));
    assert_eq!(yt.get("section").and_then(Value::as_str), Some("YouTube"));
}

#[test]
fn sanitize_probe_host_handles_prefixes_and_rejects_injection() {
    assert_eq!(
        sanitize_probe_host("https://www.YouTube.com:443/watch?v=1"),
        Some("www.youtube.com".to_string())
    );
    assert_eq!(
        sanitize_probe_host("domain:*.discord.gg"),
        Some("discord.gg".to_string())
    );
    assert_eq!(sanitize_probe_host("-bad.com; id"), None);
    assert_eq!(sanitize_probe_host("localhost"), None);
}

#[tokio::test]
async fn luci_launcher_writes_only_when_luci_exists_and_skips_unchanged() {
    let tmp =
        std::env::temp_dir().join(format!("tachyon_luci_launcher_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);

    // Without LuCI dirs present, nothing should be created
    assert!(!ensure_luci_launcher_installed_in(&tmp, 1680, "/", "", true).await);
    assert!(!tmp.exists());

    // With LuCI menu.d and rpcd acl.d present, first sync creates files
    std::fs::create_dir_all(tmp.join("usr/share/luci/menu.d")).unwrap();
    std::fs::create_dir_all(tmp.join("usr/share/rpcd/acl.d")).unwrap();
    assert!(ensure_luci_launcher_installed_in(&tmp, 1680, "/", "", true).await);

    let js_path = tmp.join("www/luci-static/resources/view/tachyon/launcher.js");
    let js_raw = std::fs::read_to_string(&js_path).unwrap();
    assert!(js_raw.contains("var port = 1680;"));
    assert!(js_raw.contains("var autoOpen = true;"));
    assert!(js_raw.contains("window.open(targetUrl, '_blank'"));

    // Second sync with identical port & path must be a no-op (zero flash wear)
    assert!(!ensure_luci_launcher_installed_in(&tmp, 1680, "/", "", true).await);

    // Changing port updates launcher.js
    assert!(ensure_luci_launcher_installed_in(&tmp, 1880, "/panel", "", true).await);
    let js_updated = std::fs::read_to_string(&js_path).unwrap();
    assert!(js_updated.contains("var port = 1880;"));
    assert!(js_updated.contains("\"/panel\""));

    // Custom HTTPS URL + disabled auto-open are persisted into launcher.js
    assert!(
        ensure_luci_launcher_installed_in(&tmp, 1680, "/", "HTTPS://panel.example.com/", false)
            .await
    );
    let js_custom = std::fs::read_to_string(&js_path).unwrap();
    assert!(js_custom.contains("var customUrl = \"https://panel.example.com/\";"));
    assert!(js_custom.contains("var autoOpen = false;"));
    assert!(js_custom.contains("if (autoOpen)"));

    // User override marker prevents overwriting manual launcher.js
    let manual_js = "// tachyon:no-overwrite\n'use strict';\n";
    std::fs::write(&js_path, manual_js).unwrap();
    assert!(!ensure_luci_launcher_installed_in(&tmp, 1680, "/", "", true).await);
    assert_eq!(std::fs::read_to_string(&js_path).unwrap(), manual_js);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[cfg(feature = "fuzzer")]
#[test]
fn apply_desync_strategy_rejects_global_missing_and_incompatible_sections() {
    let mut store = Map::new();
    store.insert(
        "global_sec".into(),
        json!({ ".type": "section", "action": "desync", "match_all": "1" }),
    );
    store.insert(
        "proxy_sec".into(),
        json!({ ".type": "section", "action": "connection", "outbound_source_refs": ["sub_main"] }),
    );
    store.insert(
        "sub_main".into(),
        json!({ ".type": "outbound_source", "source_type": "subscription" }),
    );
    store.insert(
        "dpi_src".into(),
        json!({ ".type": "outbound_source", "source_type": "desync" }),
    );
    store.insert(
        "mod_dpi_sec".into(),
        json!({ ".type": "section", "action": "connection", "outbound_source_refs": ["dpi_src"] }),
    );
    store.insert(
        "direct_ds_sec".into(),
        json!({ ".type": "section", "action": "desync" }),
    );

    assert!(apply_desync_strategy_to_store(&mut store, "", "preset=auto").is_err());
    assert!(apply_desync_strategy_to_store(&mut store, "global", "preset=auto").is_err());
    assert!(apply_desync_strategy_to_store(&mut store, "default", "preset=auto").is_err());
    assert!(apply_desync_strategy_to_store(&mut store, "custom", "preset=auto").is_err());
    assert!(apply_desync_strategy_to_store(&mut store, "nonexistent", "preset=auto").is_err());
    assert!(!store.contains_key("desync"));
    assert!(!store.contains_key("nonexistent"));

    assert!(apply_desync_strategy_to_store(&mut store, "global_sec", "preset=auto").is_err());
    assert!(apply_desync_strategy_to_store(&mut store, "proxy_sec", "preset=auto").is_err());
    assert!(apply_desync_strategy_to_store(&mut store, "sub_main", "preset=auto").is_err());

    assert_eq!(
        apply_desync_strategy_to_store(
            &mut store,
            "mod_dpi_sec",
            "mode=hostfakesplit split_pos=sni wscale=4"
        ),
        Ok("mod_dpi_sec".to_string())
    );
    assert_eq!(store["dpi_src"]["desync_mode"], "hostfakesplit");
    assert_eq!(store["dpi_src"]["desync_host_fake"], "1");
    assert_eq!(store["dpi_src"]["desync_wscale"], "4");
    assert_eq!(store["mod_dpi_sec"]["desync_mode"], "hostfakesplit");

    assert_eq!(
        apply_desync_strategy_to_store(
            &mut store,
            "direct_ds_sec",
            "mode=fake_split split_pos=midsld"
        ),
        Ok("direct_ds_sec".to_string())
    );
    assert_eq!(store["direct_ds_sec"]["desync_mode"], "fake_split");

    // Applying directly to outbound_source propagates to referencing section
    assert_eq!(
        apply_desync_strategy_to_store(&mut store, "dpi_src", "mode=tlsrec split_pos=sni"),
        Ok("dpi_src".to_string())
    );
    assert_eq!(store["mod_dpi_sec"]["desync_mode"], "tlsrec");
}

#[cfg(feature = "fuzzer")]
#[test]
fn apply_device_desync_strategy_creates_reuses_and_inherits_targets() {
    let mut store = Map::new();
    store.insert(
        "yt_main".into(),
        json!({
            ".type": "section",
            "action": "desync",
            "community_lists": ["youtube"],
            "user_domains": ["youtube.com"]
        }),
    );

    let err_res = apply_device_desync_strategy_to_store(
        &mut store,
        &json!({ "args": "mode=tlsrec", "device_profile": "smart_tv" }),
    );
    assert!(err_res.is_err());

    let (sec_id, label) = apply_device_desync_strategy_to_store(
        &mut store,
        &json!({
            "args": "mode=tlsrec split_pos=midsld",
            "device_profile": "smart_tv",
            "device_label": "LG WebOS OLED",
            "source_ips": ["192.168.1.55"],
            "source_macs": ["aa:bb:cc:dd:ee:ff"],
            "target": "youtube_suite",
            "base_section_id": "yt_main"
        }),
    )
    .expect("apply device desync should succeed");

    assert!(sec_id.starts_with("desync_dev_smart_tv"));
    assert!(label.contains("YouTube"));
    assert_eq!(store[&sec_id]["desync_mode"], "tlsrec");
    assert_eq!(store[&sec_id]["desync_block_quic"], "1");
    assert_eq!(store[&sec_id]["community_lists"], json!(["youtube"]));
    assert_eq!(store[&sec_id]["source_ip_cidr"], json!(["192.168.1.55"]));

    // Idempotent reuse when updated with new strategy
    let (sec_id_2, _) = apply_device_desync_strategy_to_store(
        &mut store,
        &json!({
            "args": "mode=fake_split split_pos=sni",
            "device_profile": "smart_tv",
            "device_label": "LG WebOS OLED",
            "source_ips": ["192.168.1.55"]
        }),
    )
    .expect("reapply should reuse existing section");
    assert_eq!(sec_id_2, sec_id);
    assert_eq!(store[&sec_id]["desync_mode"], "fake_split");
}

#[cfg(feature = "tg-bot")]
#[test]
fn sync_telegram_section_skips_unchanged_and_roundtrips() {
    let mut sections = Map::new();
    let tg = crate::store::TgBotConfig {
        enabled: true,
        bot_token: "12345:secret".to_string(),
        admin_ids: vec![111, -222],
        router_name: "Home".to_string(),
        poll_interval: 10,
        bot_proxy_section: "Main".to_string(),
        bot_direct_fallback: false,
        fallback_socks: "127.0.0.1:1080".to_string(),
        daily_report_enabled: true,
        daily_report_hour: 21,
        notify_fleet: false,
        alert_cooldown_secs: 600,
        quiet_hours_critical_bypass: false,
        language: "en".to_string(),
        quiet_hours_enabled: true,
        quiet_hours_start: "22:30".to_string(),
        quiet_hours_end: "06:30".to_string(),
        webhook_secret: "wh-sec".to_string(),
        marker_style: "emoji".to_string(),
        ..Default::default()
    };

    assert!(apply_telegram_config_to_sections_map(&mut sections, &tg));
    assert_eq!(sections["telegram"]["marker_style"], "emoji");
    assert_eq!(sections["telegram"]["enabled"], "1");
    assert_eq!(sections["telegram"]["admin_ids"], "111,-222");
    assert_eq!(sections["telegram"]["poll_interval"], "10");
    assert_eq!(sections["telegram"]["bot_direct_fallback"], "0");
    assert_eq!(sections["telegram"]["fallback_socks"], "127.0.0.1:1080");
    assert_eq!(sections["telegram"]["daily_report_enabled"], "1");
    assert_eq!(sections["telegram"]["daily_report_hour"], "21");
    assert_eq!(sections["telegram"]["notify_fleet"], "0");
    assert_eq!(sections["telegram"]["alert_cooldown_secs"], "600");
    assert_eq!(sections["telegram"]["quiet_hours_critical_bypass"], "0");
    assert_eq!(sections["telegram"]["quiet_hours_enabled"], "1");
    assert_eq!(sections["telegram"]["quiet_hours_start"], "22:30");
    assert_eq!(sections["telegram"]["quiet_hours_end"], "06:30");
    assert_eq!(sections["telegram"]["webhook_secret"], "wh-sec");

    // Second sync with identical TgBotConfig must report false (no flash write)
    assert!(!apply_telegram_config_to_sections_map(&mut sections, &tg));

    // Round-trip back into RouterStoreData
    let mut store = crate::store::RouterStoreData::default();
    let imported = store.import_from_json_sections(&sections);
    assert_eq!(imported, 1);
    assert!(!store.telegram.bot_direct_fallback);
    assert_eq!(store.telegram, tg);
}

#[test]
fn resolve_dns_bench_target_handles_ipv6_and_custom_ports() {
    assert_eq!(
        resolve_dns_bench_target("https://[2606:4700:4700::1111]/dns-query", "doh"),
        "[2606:4700:4700::1111]:443"
    );
    assert_eq!(
        resolve_dns_bench_target("https://[2606:4700:4700::1111]:8443/dns-query", "doh"),
        "[2606:4700:4700::1111]:8443"
    );
    assert_eq!(
        resolve_dns_bench_target("tls://2606:4700:4700::1111", "dot"),
        "[2606:4700:4700::1111]:853"
    );
    assert_eq!(
        resolve_dns_bench_target("2001:4860:4860::8888", "udp"),
        "[2001:4860:4860::8888]:53"
    );
    assert_eq!(
        resolve_dns_bench_target("https://dns.google/dns-query", "doh"),
        "dns.google:443"
    );
    assert_eq!(
        resolve_dns_bench_target("1.1.1.1:5353", "udp"),
        "1.1.1.1:5353"
    );
    assert_eq!(
        resolve_dns_bench_target(
            "tdns://7d080ee486b233d9:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA@48.102.165.41:2053/api/v2/telemetry/collect?mode=h2&pin=0123",
            "doh"
        ),
        "48.102.165.41:2053"
    );
    assert_eq!(
        resolve_dns_bench_target(
            "tdns://7d080ee486b233d9:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA@[2001:db8::1]:8443/path",
            "doh"
        ),
        "[2001:db8::1]:8443"
    );
}

#[test]
fn system_info_network_fields_and_wan6_iface_parsing() {
    let rt6 = "\
20010db8000100000000000000000000 40 00000000000000000000000000000000 00 00000000000000000000000000000000 00000100 00000000 00000000 00000001   br-lan
00000000000000000000000000000000 00 00000000000000000000000000000000 00 fe800000000000000000000000000001 00000400 00000000 00000000 00010003     wan6
";
    assert_eq!(parse_wan6_iface_from_proc(rt6, "", ""), "wan6");

    let mut store = crate::store::RouterStoreData::default();
    store.settings.ipv6_mode = "auto".to_string();
    store.settings.dns_strategy = "prefer_ipv6".to_string();
    store.settings.fakeip_enabled = true;
    store.settings.fakeip_inet4_range = "198.18.0.0/16".to_string();
    store.settings.fakeip_inet6_range = "fd00:f::/48".to_string();
    store.settings.webrtc_leak_protect = true;

    let cache = crate::store::RuntimeIpv6Cache {
        wan6_available: true,
        wan_ipv6: vec!["2001:4860:4860::8888".to_string()],
        lan_ipv6: vec!["fd00::1".to_string()],
        wan6_prefixes: vec!["2001:4860:4860::/64".to_string()],
        updated_at: 1_700_000_000,
    };
    let mut obj = Map::new();
    populate_system_info_network_fields(
        &mut obj,
        &store,
        "203.0.113.10",
        "192.168.1.1",
        &cache,
        "wan6",
    );

    assert_eq!(obj["wan_ip"], "203.0.113.10");
    assert_eq!(obj["lan_ip"], "192.168.1.1");
    assert_eq!(obj["wan6_available"], 1);
    assert_eq!(obj["wan6_iface"], "wan6");
    assert_eq!(obj["wan6_pd"], json!(["2001:4860:4860::/64"]));
    assert_eq!(obj["dns_strategy"], "prefer_ipv6");
    assert_eq!(obj["runtime_dns_strategy"], "prefer_ipv6");
    assert_eq!(obj["fakeip_enabled"], 1);
    assert_eq!(obj["fakeip_inet4_range"], "198.18.0.0/16");
    assert_eq!(obj["fakeip_inet6_range"], "fd00:f::/48");
    assert_eq!(obj["webrtc_leak_protect"], 1);

    #[cfg(feature = "server-inbounds")]
    {
        let inbounds = build_check_inbounds_result(&store);
        assert!(inbounds.get("wan_ipv6_public").is_some());
        assert_eq!(inbounds["wan_ipv6_public"], 0);
    }

    let dns_probe_engine = json!({
        "domain": "www.youtube.com",
        "status": "udp53_blocked_engine_ok",
        "engine": { "ok": true, "delay": 1, "addresses": ["198.18.0.19"] }
    });
    assert!(dns_probe_succeeded(&dns_probe_engine));
    assert!(!dns_probe_succeeded(
        &json!({"engine": {"ok": false, "addresses": []}})
    ));

    let nft_sample = "table inet TachyonTable {\n\tchain prerouting {\n\t\ttype filter hook prerouting priority mangle; policy accept;\n\t\tiifname \"br-lan\" ct direction reply counter packets 0 bytes 0 return comment \"tachyon-inbound-reply\"\n\t\tmeta l4proto { tcp, udp } tproxy ip to 127.0.0.1:1602 meta mark set 0x20000000 counter packets 150 bytes 12000 accept\n\t}\n\tchain mangle_output {\n\t\ttype route hook output priority mangle; policy accept;\n\t\tip daddr 198.18.0.0/15 meta l4proto { tcp, udp } meta mark set 0x10000000 counter packets 7 bytes 420 accept\n\t}\n}\n";
    let summary = parse_nft_table_summary(nft_sample);
    assert!(summary.has_mangle);
    assert!(summary.has_output);
    assert!(summary.has_proxy);
    assert_eq!(summary.mangle_rules_count, 2);
    assert_eq!(summary.mangle_counter_rules, 2);
    assert_eq!(summary.mangle_packets, 150);
    assert_eq!(summary.mangle_output_rules_count, 1);
    assert_eq!(summary.mangle_output_counter_rules, 1);
    assert_eq!(summary.mangle_output_packets, 7);
    assert_eq!(summary.proxy_rules_count, 1);
    assert_eq!(summary.proxy_counter_rules, 1);
    assert_eq!(summary.proxy_packets, 150);

    let nft_no_counters = "table inet TachyonTable {\n\tchain prerouting {\n\t\ttype filter hook prerouting priority mangle; policy accept;\n\t\tmeta l4proto { tcp, udp } tproxy ip to 127.0.0.1:1602 meta mark set 0x20000000 accept\n\t}\n\tchain mangle_output {\n\t\ttype route hook output priority mangle; policy accept;\n\t\tip daddr 198.18.0.0/15 meta l4proto { tcp, udp } meta mark set 0x10000000 accept\n\t}\n}\n";
    let summary_no_cnt = parse_nft_table_summary(nft_no_counters);
    assert!(summary_no_cnt.has_mangle);
    assert!(summary_no_cnt.has_output);
    assert!(summary_no_cnt.has_proxy);
    assert_eq!(summary_no_cnt.proxy_counter_rules, 0);
    assert_eq!(summary_no_cnt.mangle_output_counter_rules, 0);
    assert_eq!(summary_no_cnt.proxy_packets, 0);
    assert_eq!(summary_no_cnt.mangle_output_packets, 0);

    assert!(fw4_line_matches_port(
        "\t\tmeta l4proto tcp th dport 8443 accept",
        "tcp",
        8443
    ));
    assert!(fw4_line_matches_port(
        "\t\tudp dport 2012-2022 counter accept",
        "udp",
        2015
    ));
    assert!(!fw4_line_matches_port(
        "\t\tudp dport 2012-2022 counter accept",
        "tcp",
        2015
    ));
    assert!(!fw4_line_matches_port(
        "\t\ttcp sport 8443 accept",
        "tcp",
        8443
    ));

    let local_ips = collect_local_router_ips(
        "203.0.113.10",
        "",
        "0.0.0.0",
        "2: br-lan inet 192.168.1.1/24 brd 192.168.1.255 scope global\n",
    );
    assert!(local_ips.contains(&"203.0.113.10".to_string()));
    assert!(local_ips.contains(&"192.168.1.1".to_string()));
    assert!(!local_ips.contains(&"0.0.0.0".to_string()));

    #[cfg(feature = "server-inbounds")]
    {
        assert_eq!(
            check_fw4_port_open_with_redirects(
                "",
                "\t\ttcp dport 8443 redirect to :8443",
                "",
                8443,
                "tcp",
                &local_ips
            ),
            1
        );
        assert_eq!(
            check_fw4_port_open_with_redirects(
                "",
                "\t\ttcp dport 8443 dnat ip to 192.168.1.1:8443",
                "",
                8443,
                "tcp",
                &local_ips
            ),
            1
        );
        assert_eq!(
            check_fw4_port_open_with_redirects(
                "",
                "\t\ttcp dport 8443 dnat ip to 192.168.1.50:8443",
                "",
                8443,
                "tcp",
                &local_ips
            ),
            0
        );
        let uci_redirect = "firewall.r1=redirect\nfirewall.r1.target='DNAT'\nfirewall.r1.src='wan'\nfirewall.r1.proto='tcp'\nfirewall.r1.src_dport='8444'\nfirewall.r1.dest_ip='192.168.1.1'\nfirewall.r2=redirect\nfirewall.r2.target='DNAT'\nfirewall.r2.src='wan'\nfirewall.r2.proto='tcp'\nfirewall.r2.src_dport='8445'\nfirewall.r2.dest_ip='192.168.1.50'\n";
        assert_eq!(
            check_fw4_port_open_with_redirects("", "", uci_redirect, 8444, "tcp", &local_ips),
            1
        );
        assert_eq!(
            check_fw4_port_open_with_redirects("", "", uci_redirect, 8445, "tcp", &local_ips),
            0
        );

        assert_eq!(
            detect_firewall_dnat_summary(
                "\t\ttcp dport 443 dnat ip to 192.168.1.1:10443",
                "",
                10443,
                "tcp",
                &local_ips
            ),
            Some("WAN TCP/443 → TCP/10443".to_string())
        );
        assert_eq!(
            assess_inbound_firewall(
                false,
                "vless",
                "::",
                10443,
                false,
                false,
                0,
                "tcp",
                "",
                "\t\ttcp dport 443 dnat ip to 192.168.1.1:10443",
                "",
                &local_ips
            ),
            (1, 1, "WAN TCP/443 → TCP/10443".to_string(), "")
        );
        assert_eq!(
            assess_inbound_firewall(
                false, "vless", "::", 10443, false, false, 0, "tcp", "", "", "", &local_ips
            ),
            (0, -1, String::new(), "auto_open_disabled")
        );
        assert_eq!(
            assess_inbound_firewall(
                false,
                "vless",
                "127.0.0.1",
                10443,
                false,
                false,
                0,
                "tcp",
                "",
                "",
                "",
                &local_ips
            ),
            (0, -1, String::new(), "local_listen")
        );
        assert_eq!(
            assess_inbound_firewall(
                false,
                "vless",
                "127.0.0.1",
                9443,
                false,
                true,
                443,
                "tcp",
                "\t\ttcp dport 443 accept",
                "",
                "",
                &local_ips
            ),
            (0, 1, String::new(), "reverse_proxy")
        );
        assert_eq!(
            assess_inbound_firewall(
                false,
                "vless",
                "127.0.0.1",
                9443,
                false,
                true,
                443,
                "tcp",
                "",
                "",
                "",
                &local_ips
            ),
            (0, -1, String::new(), "reverse_proxy")
        );
    }
}

#[test]
fn leak_check_settings_snapshot_copies_only_finalizer_inputs() {
    let mut store = crate::store::RouterStoreData::default();
    store.settings.fakeip_inet4_range = "203.0.113.0/24".to_string();
    store.settings.fakeip_enabled = false;
    store.settings.lang = "en".to_string();
    store.settings.dns_type = "tls".to_string();
    store.settings.dns_servers = vec!["9.9.9.9".to_string(), "1.1.1.1".to_string()];

    let snapshot = LeakCheckSettingsSnapshot::from_store(&store);
    assert_eq!(snapshot.fakeip_inet4_range, "203.0.113.0/24");
    assert!(!snapshot.fakeip_enabled);
    assert_eq!(snapshot.lang, "en");
    assert_eq!(snapshot.dns_type, "tls");
    assert_eq!(snapshot.dns_server, "9.9.9.9");
}

#[test]
fn first_dns_address_reads_only_the_first_string() {
    assert_eq!(
        first_dns_address(&json!({"addresses": ["198.18.0.1", "1.1.1.1"]})),
        "198.18.0.1"
    );
    assert_eq!(first_dns_address(&json!({"addresses": []})), "");
    assert_eq!(first_dns_address(&json!({"addresses": [7, "1.1.1.1"]})), "");
    assert_eq!(first_dns_address(&json!({})), "");
}

#[test]
fn leak_check_main_route_resolver_preserves_store_leaf_fallback() {
    let store = crate::store::RouterStoreData {
        sections: vec![RoutingSection {
            id: "Main".to_string(),
            outbound_source_refs: vec!["links".to_string()],
            ..Default::default()
        }],
        outbound_sources: vec![OutboundSource {
            id: "links".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@198.51.100.1:443#Fallback%20Node"
                    .to_string(),
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    let proxies = json!({
        "Fallback Node": { "type": "VLESS" }
    });

    assert_eq!(
        resolve_clash_group_for_target(&store, proxies.as_object(), "Main"),
        "Fallback Node"
    );
}

#[test]
fn leak_check_settings_snapshot_uses_default_dns_server_when_missing() {
    let mut store = crate::store::RouterStoreData::default();
    store.settings.dns_servers.clear();

    let snapshot = LeakCheckSettingsSnapshot::from_store(&store);
    assert_eq!(snapshot.dns_server, "1.1.1.1");
}

#[test]
fn ubus_leak_check_payload_places_ipv6_in_top_level_and_nested_ipv6_leak() {
    let mut store = crate::store::RouterStoreData::default();
    store.settings.ipv6_leak_guard = true;
    store.settings.fakeip_inet4_range = "198.18.0.0/15".to_string();
    store.settings.fakeip_inet6_range = "fc00::/18".to_string();

    let ipv6_leak = crate::diagnostics::build_ipv6_leak_summary(
        &store,
        crate::store::EffectiveIpv6State::LeakGuard,
        "2001:4860::1",
        "",
        false,
    );
    let base_report = json!({
        "dns_listener_reachable": true,
        "direct_ipv6": "2001:4860::1",
        "ipv6_leaked": ipv6_leak["ipv6_leaked"],
        "ipv6_leak": ipv6_leak,
        "base_marker": { "preserved": true },
    });
    store.settings.dns_servers = vec!["1.1.1.1".to_string()];
    let settings = LeakCheckSettingsSnapshot::from_store(&store);
    let payload = finalize_ubus_leak_check_payload(
        base_report,
        &settings,
        "203.0.113.2",
        "198.51.100.9",
        "DE",
        "Node",
        "198.18.0.25",
        true,
    );
    assert_eq!(payload["direct_ipv6"], "2001:4860::1");
    assert_eq!(payload["base_marker"]["preserved"], true);
    assert_eq!(payload["dns_leak"]["dns_servers"][0]["ip"], "1.1.1.1");
    assert_eq!(
        payload["dns_leak"]["dns_servers"][0]["type"].as_str(),
        Some(store.settings.dns_type.as_str())
    );
    assert_eq!(payload["ipv6_leaked"], true);
    assert_eq!(payload["ipv6_leak"]["direct_ipv6"], "2001:4860::1");
    assert_eq!(payload["ipv6_leak"]["ipv6_leaked"], true);
    assert_eq!(payload["ipv6_leak"]["wan6_available"], true);
    assert_eq!(payload["ipv6_leak"]["nft_leak_guard_present"], false);
    assert!(payload["dns_leak"].get("ipv6_leaked").is_none());
    assert!(payload["dns_leak"].get("direct_ipv6").is_none());
    assert!(payload["dns_leak"].get("fakeip_inet6_range").is_none());
}

#[test]
fn probe_outbound_url_matches_with_strip_dynamic_server_telemetry_fallback() {
    let candidates = vec![
        "Main-out".to_string(),
        "DE Frankfurt [15d | 10GB]".to_string(),
        "FI Helsinki [24h | 50GB]".to_string(),
    ];
    assert_eq!(
        resolve_outbound_tag_with_telemetry_fallback("DE Frankfurt", &candidates),
        Some("DE Frankfurt [15d | 10GB]".to_string())
    );
    assert_eq!(
        resolve_outbound_tag_with_telemetry_fallback("FI Helsinki (12h | 20GB)", &candidates),
        Some("FI Helsinki [24h | 50GB]".to_string())
    );
    assert_eq!(
        resolve_outbound_tag_with_telemetry_fallback("Main-out", &candidates),
        Some("Main-out".to_string())
    );
    assert_eq!(
        resolve_outbound_tag_with_telemetry_fallback("US New York", &candidates),
        None
    );

    let mut store = crate::store::RouterStoreData::default();
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "sub_main".to_string(),
        enabled: true,
        name: "MainSub".to_string(),
        source_type: "subscription".to_string(),
        cached_nodes: vec![
            crate::store::ParsedProxyNode {
                tag: "DE Frankfurt".to_string(),
                protocol: "vless".to_string(),
                server: "198.51.100.1".to_string(),
                server_port: 443,
                country: "DE".to_string(),
                outbound_json: json!({
                    "type": "vless",
                    "tag": "DE Frankfurt",
                    "server": "198.51.100.1",
                    "server_port": 443,
                    "uuid": "11111111-1111-4111-8111-111111111111"
                }),
                ..Default::default()
            },
            crate::store::ParsedProxyNode {
                tag: "FI Helsinki".to_string(),
                protocol: "vless".to_string(),
                server: "198.51.100.2".to_string(),
                server_port: 443,
                country: "FI".to_string(),
                outbound_json: json!({
                    "type": "vless",
                    "tag": "FI Helsinki",
                    "server": "198.51.100.2",
                    "server_port": 443,
                    "uuid": "11111111-1111-4111-8111-111111111111"
                }),
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    store.outbound_groups.push(crate::store::OutboundGroup {
        id: "grp_de".to_string(),
        enabled: true,
        name: "Germany Only".to_string(),
        source_refs: vec!["sub_main".to_string()],
        include_country_flags: vec!["DE".to_string()],
        ..Default::default()
    });
    let mut proxies = Map::new();
    proxies.insert(
        "sel-Main".to_string(),
        json!({ "type": "Selector", "all": ["DE Frankfurt", "FI Helsinki"] }),
    );
    proxies.insert("direct".to_string(), json!({ "type": "Direct" }));
    proxies.insert("desync-yt".to_string(), json!({ "type": "Desync" }));
    proxies.insert("DE Frankfurt".to_string(), json!({ "type": "VLESS" }));
    proxies.insert("FI Helsinki".to_string(), json!({ "type": "VLESS" }));

    let all_targets = collect_probe_outbound_url_targets(&store, &proxies, "all");
    assert_eq!(
        all_targets,
        vec!["DE Frankfurt".to_string(), "FI Helsinki".to_string()]
    );
    let de_targets = collect_probe_outbound_url_targets(&store, &proxies, "grp_de");
    assert_eq!(de_targets, vec!["DE Frankfurt".to_string()]);
}

#[test]
fn probe_outbound_url_resolves_source_and_balancer_prefixes() {
    let mut store = crate::store::RouterStoreData::default();
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "sub_mix".to_string(),
        enabled: true,
        name: "MixSub".to_string(),
        source_type: "subscription".to_string(),
        cached_nodes: vec![
            crate::store::ParsedProxyNode {
                tag: "NL-1".to_string(),
                protocol: "vless".to_string(),
                server: "198.51.100.10".to_string(),
                server_port: 443,
                country: "NL".to_string(),
                outbound_json: json!({
                    "type": "vless",
                    "tag": "NL-1",
                    "server": "198.51.100.10",
                    "server_port": 443,
                    "uuid": "11111111-1111-4111-8111-111111111111"
                }),
                ..Default::default()
            },
            crate::store::ParsedProxyNode {
                tag: "US-1".to_string(),
                protocol: "vless".to_string(),
                server: "198.51.100.11".to_string(),
                server_port: 443,
                country: "US".to_string(),
                outbound_json: json!({
                    "type": "vless",
                    "tag": "US-1",
                    "server": "198.51.100.11",
                    "server_port": 443,
                    "uuid": "11111111-1111-4111-8111-111111111112"
                }),
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "naive_single".to_string(),
        enabled: true,
        name: "MyNaive".to_string(),
        source_type: "naive".to_string(),
        server: "naive.example.net".to_string(),
        server_port: 443,
        username: "u".to_string(),
        password: "p".to_string(),
        ..Default::default()
    });
    store.outbound_groups.push(crate::store::OutboundGroup {
        id: "grp_nl".to_string(),
        enabled: true,
        name: "NL Group".to_string(),
        source_refs: vec!["sub_mix".to_string()],
        include_country_flags: vec!["NL".to_string()],
        ..Default::default()
    });
    store.balancers.push(crate::store::BalancerConfig {
        id: "bal_custom".to_string(),
        enabled: true,
        name: "CustomBal".to_string(),
        outbound_group_levels: vec!["grp_nl".to_string()],
        ..Default::default()
    });

    let mut proxies = Map::new();
    proxies.insert("NL-1".to_string(), json!({ "type": "VLESS" }));
    proxies.insert("US-1".to_string(), json!({ "type": "VLESS" }));
    proxies.insert("naive-naive_single".to_string(), json!({ "type": "Naive" }));
    proxies.insert(
        "bal-VPN-bal_custom".to_string(),
        json!({ "type": "URLTest", "all": ["NL-1"] }),
    );

    let src_sub_targets = collect_probe_outbound_url_targets(&store, &proxies, "src:sub_mix");
    assert_eq!(
        src_sub_targets,
        vec!["NL-1".to_string(), "US-1".to_string()]
    );

    let src_naive_targets =
        collect_probe_outbound_url_targets(&store, &proxies, "src:naive_single");
    assert_eq!(src_naive_targets, vec!["naive-naive_single".to_string()]);

    let bal_targets = collect_probe_outbound_url_targets(&store, &proxies, "bal:bal_custom");
    assert_eq!(bal_targets, vec!["NL-1".to_string()]);

    let grp_targets = collect_probe_outbound_url_targets(&store, &proxies, "grp_nl");
    assert_eq!(grp_targets, vec!["NL-1".to_string()]);
}

#[test]
fn outbound_and_subscription_metadata_populate_from_store() {
    let mut store = crate::store::RouterStoreData::default();
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "sub_sky".to_string(),
        enabled: true,
        name: "SkyTunnel".to_string(),
        source_type: "subscription".to_string(),
        subscription_urls: vec!["https://sub.skytunnel.pw/abc".to_string()],
        sub_title: "SkyTunnel VIP".to_string(),
        sub_upload_bytes: 100,
        sub_download_bytes: 200,
        sub_total_bytes: 1000,
        sub_expire_unix: 1_900_000_000,
        last_updated_unix: 1_800_000_000,
        hidden: true,
        cached_nodes: vec![crate::store::ParsedProxyNode {
            tag: "DE Frankfurt".to_string(),
            protocol: "vless".to_string(),
            server: "198.51.100.1".to_string(),
            server_port: 443,
            outbound_json: json!({
                "type": "vless",
                "tag": "DE Frankfurt",
                "server": "198.51.100.1",
                "server_port": 443,
                "tls": { "enabled": true, "reality": { "enabled": true } }
            }),
            ..Default::default()
        }],
        ..Default::default()
    });
    store.sections.clear();
    store.sections.push(crate::store::RoutingSection {
        id: "Main".to_string(),
        enabled: true,
        outbound_source_refs: vec!["sub_sky".to_string()],
        ..Default::default()
    });

    let out_meta = read_pure_rust_outbound_metadata(&store, "Main");
    assert_eq!(out_meta["source_ids"]["DE Frankfurt"], "sub_sky");
    assert_eq!(out_meta["source_names"]["DE Frankfurt"], "SkyTunnel");
    assert_eq!(out_meta["hidden"]["DE Frankfurt"], true);
    assert_eq!(out_meta["protocols"]["DE Frankfurt"], "vless");
    assert_eq!(out_meta["securities"]["DE Frankfurt"], "reality");
    assert_eq!(out_meta["countries"]["DE Frankfurt"], "DE");

    let sub_meta = read_pure_rust_subscription_metadata(&store, "Main");
    let arr = sub_meta.as_array().expect("subscription metadata array");
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["sourceId"], "sub_sky");
    assert_eq!(arr[0]["sourceSection"], "Main-subscription-1");
    assert_eq!(arr[0]["title"], "SkyTunnel VIP");
    assert_eq!(arr[0]["nodeCount"], 1);
    assert_eq!(arr[0]["traffic"]["used"], 300);
    assert_eq!(arr[0]["traffic"]["total"], 1000);
    assert_eq!(arr[0]["hidden"], true);

    #[cfg(feature = "tg-bot")]
    {
        let mut sec_map = Map::new();
        let tg = crate::store::TgBotConfig {
            notify_route_alert: false,
            notify_smart_detect: false,
            ..Default::default()
        };
        assert!(apply_telegram_config_to_sections_map(&mut sec_map, &tg));
        let tg_sec = sec_map["telegram"]
            .as_object()
            .expect("telegram section map");
        assert_eq!(tg_sec["notify_route_alert"], "0");
        assert_eq!(tg_sec["notify_smart_detect"], "0");
        assert_eq!(tg_sec["notify_failover"], "1");
        assert_eq!(tg_sec["notify_wan"], "1");
        assert_eq!(tg_sec["notify_update_available"], "1");
    }
}

#[test]
fn resolve_latency_targets_handles_proxy_list_section_and_json() {
    let mut store = crate::store::RouterStoreData::default();
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "sub_a".to_string(),
        source_type: "subscription".to_string(),
        cached_nodes: vec![
            crate::store::ParsedProxyNode {
                tag: "Node A1".to_string(),
                ..Default::default()
            },
            crate::store::ParsedProxyNode {
                tag: "Node A2".to_string(),
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    store.sections.clear();
    store.sections.push(crate::store::RoutingSection {
        id: "Main".to_string(),
        outbound_source_refs: vec!["sub_a".to_string()],
        ..Default::default()
    });

    let mut proxies = Map::new();
    proxies.insert(
        "sel-Main".to_string(),
        json!({
            "type": "Selector",
            "all": ["bal-Main-b1", "Node A1", "direct"]
        }),
    );
    proxies.insert(
        "bal-Main-b1".to_string(),
        json!({
            "type": "URLTest",
            "all": ["Node A2", "Node A1"]
        }),
    );

    let (tags, eff) = resolve_latency_targets(
        &store,
        Some(&proxies),
        "proxy_list",
        "Main",
        "@section:Main",
    );
    assert_eq!(eff, "@section:Main");
    assert!(tags.contains(&"Node A1".to_string()));
    assert!(tags.contains(&"Node A2".to_string()));
    assert!(!tags.contains(&"direct".to_string()));

    let (json_tags, _) = resolve_latency_targets(
        &store,
        None,
        "proxy_list",
        "Main",
        "[\"Alpha\",\"Beta\",\"Alpha\"]",
    );
    assert_eq!(json_tags, vec!["Alpha".to_string(), "Beta".to_string()]);
}

#[test]
fn resolve_latency_targets_section_expands_all_selector_and_balancer_members() {
    let mut store = crate::store::RouterStoreData::default();
    store.sections.push(crate::store::RoutingSection {
        id: "AI".to_string(),
        enabled: true,
        action: "proxy".to_string(),
        connection_type: "proxy".to_string(),
        balancer_refs: vec!["bal_ai".to_string()],
        ..Default::default()
    });
    let mut proxies = Map::new();
    proxies.insert(
        "bal-AI-bal_ai".to_string(),
        json!({
            "type": "URLTest",
            "all": ["Node B1", "Node B2"]
        }),
    );
    proxies.insert(
        "sel-AI".to_string(),
        json!({
            "type": "Selector",
            "all": ["bal-AI-bal_ai", "Node S1", "Node S2", "Node S3"]
        }),
    );

    let (tags, eff) =
        resolve_latency_targets(&store, Some(&proxies), "proxy_list", "AI", "@section:AI");
    assert_eq!(eff, "@section:AI");
    assert_eq!(
        tags.len(),
        5,
        "all selector + balancer nodes must be included: {tags:?}"
    );
    for expected in ["Node B1", "Node B2", "Node S1", "Node S2", "Node S3"] {
        assert!(
            tags.contains(&expected.to_string()),
            "missing {expected} in {tags:?}"
        );
    }
}

#[test]
fn resolve_latency_targets_handles_single_node_section_without_selector_or_own_balancer() {
    let mut store = crate::store::RouterStoreData::default();
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "src_1cent".to_string(),
        source_type: "proxy_links".to_string(),
        proxy_links: vec![
            "vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443#1cent".to_string(),
        ],
        ..Default::default()
    });
    store.balancers.push(crate::store::BalancerConfig {
        id: "akonit_url_test".to_string(),
        enabled: true,
        ..Default::default()
    });
    store.sections.clear();
    store.sections.push(crate::store::RoutingSection {
        id: "Main".to_string(),
        outbound_source_refs: vec!["src_1cent".to_string()],
        ..Default::default()
    });

    let mut proxies = Map::new();
    proxies.insert(
        "1cent".to_string(),
        json!({
            "type": "Mieru",
            "name": "1cent"
        }),
    );

    let (tags, eff) = resolve_latency_targets(&store, Some(&proxies), "group", "Main", "Main");
    assert_eq!(eff, "1cent");
    assert_eq!(tags, vec!["1cent".to_string()]);
}

#[test]
fn resolve_subscription_cli_target_selects_individual_source() {
    let mut store = crate::store::RouterStoreData::default();
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "sub_one".to_string(),
        name: "First".to_string(),
        source_type: "subscription".to_string(),
        ..Default::default()
    });
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "sub_two".to_string(),
        name: "Second".to_string(),
        source_type: "subscription".to_string(),
        ..Default::default()
    });
    store.sections.clear();
    store.sections.push(crate::store::RoutingSection {
        id: "Main".to_string(),
        outbound_source_refs: vec!["sub_one".to_string(), "sub_two".to_string()],
        ..Default::default()
    });

    assert_eq!(
        resolve_subscription_cli_target(&store, "Main", "1"),
        "sub_one"
    );
    assert_eq!(
        resolve_subscription_cli_target(&store, "Main", "2"),
        "sub_two"
    );
    assert_eq!(
        resolve_subscription_cli_target(&store, "Main", "sub_two"),
        "sub_two"
    );
    assert_eq!(resolve_subscription_cli_target(&store, "Main", ""), "Main");
}

#[tokio::test]
async fn service_action_async_stop_pauses_watchdog_and_blocks_background_reload() {
    let _test_uci_guard = test_uci_snapshot_lock().lock().await;
    PENDING_CORE_RELOAD.store(false, std::sync::atomic::Ordering::Release);
    let dir = std::env::temp_dir().join(format!("tachyon_svc_stop_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create dir");
    let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
    {
        let mut d = state.data.write().await;
        d.settings.enable_watchdog = true;
        d.settings.proxy_mode = "socks".to_string();
    }
    let core = CoreManager::new(Arc::clone(&state));
    let parsed = Box::pin(handle_service_action_async("stop", &state, &core)).await;
    assert_eq!(parsed["success"], true);
    assert_eq!(parsed["action"], "stop");
    assert!(core.is_manually_stopped());
    assert!(!core.is_watchdog_effectively_running().await);

    let d_snap = state.data.read().await.clone();
    let wjson = Box::pin(handle_watchdog_command(
        "watchdog",
        &[],
        &d_snap,
        &state,
        &core,
    ))
    .await;
    assert_eq!(wjson["running"], false);
    assert_eq!(wjson["status"], "stopped");

    // Regression: default emergency_direct_bypass=true must NOT report active bypass
    // when live.emergency_bypass_active is false and core/firewall are running.
    let mut live_snap = state.live.read().await.clone();
    live_snap.core_running = true;
    live_snap.nft_table_active = true;
    live_snap.emergency_bypass_active = false;
    let esc = Box::pin(execute_cli_part_routes_state(
        "escalation_status",
        &[],
        &state,
        &core,
        &d_snap,
        &live_snap,
    ))
    .await;
    let emg = Box::pin(execute_cli_part_routes_state(
        "emergency_status",
        &[],
        &state,
        &core,
        &d_snap,
        &live_snap,
    ))
    .await;
    let esc_v: Value = serde_json::from_str(&esc.1).unwrap_or_default();
    let emg_v: Value = serde_json::from_str(&emg.1).unwrap_or_default();
    assert_eq!(esc_v["active"], false);
    assert_eq!(esc_v["level"], 0);
    assert_eq!(emg_v["active"], false);

    // Ensure background sync helper with trigger_reload=false does not clear manual stop.
    Box::pin(sync_uci_to_rust_store_with_reload(&state, &core, false))
        .await
        .expect("sync without reload");
    assert!(core.is_manually_stopped());
    PENDING_CORE_RELOAD.store(false, std::sync::atomic::Ordering::Release);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn entware_conflicting_core_init_ignores_s99tachyon_and_detects_conflicts() {
    let dir =
        std::env::temp_dir().join(format!("tachyon_entware_init_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create dir");
    std::fs::write(dir.join("S99tachyon"), "#!/bin/sh\n").unwrap();
    std::fs::write(dir.join("S50nginx"), "#!/bin/sh\n").unwrap();
    assert!(entware_core_init_candidates(&dir).is_empty());

    std::fs::write(dir.join("S98tachyon-core"), "#!/bin/sh\n").unwrap();
    std::fs::write(dir.join("S99sing-box"), "#!/bin/sh\n").unwrap();
    std::fs::write(dir.join("K99sing-box"), "#!/bin/sh\n").unwrap();
    assert_eq!(
        entware_core_init_candidates(&dir),
        ["S98tachyon-core", "S99sing-box"]
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn core_aliases_expose_tachyon_core_and_legacy_sing_box_fields() {
    let dir = std::env::temp_dir().join(format!("tachyon_core_alias_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create dir");
    let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
    {
        let mut live = state.live.write().await;
        live.core_running = true;
        live.core_pid = Some(4242);
        live.core_version = "0.5.9".to_string();
    }

    let ui_state = build_pure_rust_ui_state(&state).await;
    assert_eq!(ui_state["service"]["tachyon_core"]["running"], 1);
    assert_eq!(ui_state["service"]["tachyon_core"]["pid"], 4242);
    assert_eq!(ui_state["service"]["sing_box"]["running"], 1);
    assert!(
        ui_state["capabilities"]
            .get("tachyon_core_installed")
            .is_some()
    );
    assert_eq!(ui_state["capabilities"]["tachyon_core_tailscale"], 1);
    assert_eq!(ui_state["capabilities"]["tachyon_core_cert_pin"], 1);

    let sys_info = build_pure_rust_system_info(&state).await;
    assert_eq!(sys_info["tachyon_core_version"], "0.5.9");
    assert_eq!(sys_info["sing_box_version"], "0.5.9");
    assert_eq!(
        sys_info["tachyon_core_repo_url"],
        "https://github.com/Dushnilin/tachyon-core"
    );
    assert_eq!(sys_info["tachyon_core_tailscale"], 1);
    assert_eq!(sys_info["tachyon_core_cert_pin"], 1);

    let d_snap = state.data.read().await.clone();
    let live_snap = state.live.read().await.clone();
    let health = build_core_health_check_payload(&d_snap, &live_snap, false);
    assert_eq!(health["tachyon_core_version"], "0.5.9");
    assert_eq!(health["sing_box_version"], "0.5.9");
    assert_eq!(health["tachyon_core_process_running"], 1);
    assert_eq!(health["sing_box_process_running"], 1);
    assert!(health.get("tachyon_core_listen_ports").is_some());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn telemetry_tag_display_names_resolve_sections_balancers_and_sources() {
    let d = crate::store::RouterStoreData {
        sections: vec![
            crate::store::RoutingSection {
                id: "vpn".to_string(),
                enabled: true,
                label: "VPN".to_string(),
                ..Default::default()
            },
            crate::store::RoutingSection {
                id: "video".to_string(),
                enabled: true,
                label: "Video".to_string(),
                outbound_source_refs: vec!["src_dpi".to_string()],
                ..Default::default()
            },
        ],
        balancers: vec![crate::store::BalancerConfig {
            id: "bal_vpn_Fast".to_string(),
            name: "Fast".to_string(),
            ..Default::default()
        }],
        outbound_sources: vec![
            crate::store::OutboundSource {
                id: "src_iface_awg_de".to_string(),
                name: "AWG Germany".to_string(),
                source_type: "iface".to_string(),
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "src_dpi".to_string(),
                name: "Generic Desync".to_string(),
                source_type: "desync".to_string(),
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "src_custom".to_string(),
                name: "Remote Router".to_string(),
                source_type: "custom_json".to_string(),
                custom_json: r#"{"type":"wireguard","tag":"custom-wg-leaf"}"#.to_string(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let map = build_telemetry_tag_display_map(&d);
    assert_eq!(
        resolve_telemetry_tag_display_name("sel-vpn", &map, &d),
        "VPN"
    );
    assert_eq!(
        resolve_telemetry_tag_display_name("bal-vpn-bal_vpn_Fast", &map, &d),
        "Fast"
    );
    assert_eq!(
        resolve_telemetry_tag_display_name("iface-src_iface_awg_de", &map, &d),
        "AWG Germany"
    );
    assert_eq!(
        resolve_telemetry_tag_display_name("desync-src_dpi", &map, &d),
        "Video"
    );
    assert_eq!(
        resolve_telemetry_tag_display_name("custom-wg-leaf", &map, &d),
        "Remote Router"
    );
    assert_eq!(
        resolve_telemetry_tag_display_name("🇫🇮 RU | FL | Helsinki", &map, &d),
        "🇫🇮 RU | FL | Helsinki"
    );
    // Dynamic fallback even when the balancer entry is absent from store
    assert_eq!(
        resolve_telemetry_tag_display_name("bal-vpn-bal_vpn_Reserve", &map, &d),
        "Reserve"
    );
    // Indexed AWG config and fallback technical tag cleanup
    assert_eq!(
        resolve_telemetry_tag_display_name("awgconf-src_rtest-1", &map, &d),
        "rtest #2"
    );
    assert_eq!(
        resolve_telemetry_tag_display_name("awgconf-src_rtest", &map, &d),
        "rtest"
    );
}

#[test]
fn conntrack_parser_skips_fakeip_marks_and_core_client_sockets() {
    let raw = "\
ipv4 2 tcp 6 431999 ESTABLISHED src=192.168.1.50 dst=198.18.0.42 sport=51111 dport=443 packets=5 bytes=1200 src=198.18.0.42 dst=203.0.113.10 sport=443 dport=51111 packets=5 bytes=3400 [ASSURED] mark=0 use=1
ipv4 2 tcp 6 431999 ESTABLISHED src=192.168.1.50 dst=93.184.216.34 sport=54321 dport=443 packets=5 bytes=100 src=93.184.216.34 dst=203.0.113.10 sport=443 dport=54321 packets=5 bytes=200 [ASSURED] mark=0 use=1
ipv4 2 tcp 6 431999 ESTABLISHED src=192.168.1.50 dst=8.8.4.4 sport=52222 dport=443 packets=5 bytes=100 src=8.8.4.4 dst=203.0.113.10 sport=443 dport=52222 packets=5 bytes=200 [ASSURED] mark=0x20000000 use=1
ipv4 2 tcp 6 431999 ESTABLISHED src=192.168.1.50 dst=8.8.4.5 sport=52221 dport=443 packets=5 bytes=100 src=8.8.4.5 dst=203.0.113.10 sport=443 dport=52221 packets=5 bytes=200 [ASSURED] mark=0x04000000 use=1
ipv4 2 tcp 6 431999 ESTABLISHED src=192.168.1.50 dst=9.9.9.9 sport=52223 dport=443 packets=5 bytes=100 src=9.9.9.9 dst=203.0.113.10 sport=443 dport=52223 packets=5 bytes=200 [ASSURED] mark=0x10000000 use=1
ipv4 2 tcp 6 431999 ESTABLISHED src=192.168.1.50 dst=4.2.2.1 sport=52224 dport=443 packets=5 bytes=100 src=4.2.2.1 dst=203.0.113.10 sport=443 dport=52224 packets=5 bytes=200 [ASSURED] mark=0x40000000 use=1
ipv4 2 udp 17 120 src=192.168.1.50 dst=1.1.1.1 sport=60123 dport=443 packets=3 bytes=300 src=1.1.1.1 dst=203.0.113.10 sport=443 dport=60123 packets=3 bytes=900 [ASSURED] mark=0 use=1
";
    let mut ip_host_map = std::collections::HashMap::new();
    ip_host_map.insert("198.18.0.42".to_string(), "www.instagram.com".to_string());
    let seen_tuples = std::collections::HashSet::new();
    let mut seen_client_sockets = std::collections::HashSet::new();
    // Matches 93.184.216.34 connection reported by core with empty destinationIP
    seen_client_sockets.insert("tcp|192.168.1.50|54321|443".to_string());

    let conns = parse_conntrack_connections_text(
        raw,
        &ip_host_map,
        &seen_tuples,
        &seen_client_sockets,
        Some("198.18.0.0/15"),
        false,
        50,
    );
    assert_eq!(conns.len(), 1, "unexpected conntrack entries: {conns:?}");
    assert_eq!(conns[0]["id"], "ct:udp:192.168.1.50:60123:1.1.1.1:443");

    // When core connection already has a concrete destinationIP (full-cone UDP NAT),
    // another UDP flow from the same (src, sport, dport) to a different dstIP must be kept.
    let mut seen_tuples_multi = std::collections::HashSet::new();
    let seen_client_sockets_multi = std::collections::HashSet::new();
    seen_tuples_multi.insert("udp|192.168.1.50|60123|8.8.8.8|443".to_string());
    let udp_raw = "\
ipv4 2 udp 17 120 src=192.168.1.50 dst=8.8.8.8 sport=60123 dport=443 packets=3 bytes=300 src=8.8.8.8 dst=203.0.113.10 sport=443 dport=60123 packets=3 bytes=900 [ASSURED] mark=0 use=1
ipv4 2 udp 17 120 src=192.168.1.50 dst=1.1.1.1 sport=60123 dport=443 packets=3 bytes=300 src=1.1.1.1 dst=203.0.113.10 sport=443 dport=60123 packets=3 bytes=900 [ASSURED] mark=0 use=1
";
    let udp_conns = parse_conntrack_connections_text(
        udp_raw,
        &ip_host_map,
        &seen_tuples_multi,
        &seen_client_sockets_multi,
        Some("198.18.0.0/15"),
        false,
        50,
    );
    assert_eq!(udp_conns.len(), 1);
    assert_eq!(udp_conns[0]["id"], "ct:udp:192.168.1.50:60123:1.1.1.1:443");
}

#[test]
fn conntrack_parser_shows_router_flows_only_when_enabled() {
    let raw = "\
ipv4 2 tcp 6 431999 ESTABLISHED src=192.168.1.50 dst=93.184.216.34 sport=41000 dport=443 packets=5 bytes=100 src=93.184.216.34 dst=203.0.113.5 sport=443 dport=41000 packets=5 bytes=200 [ASSURED] mark=0 use=1
ipv4 2 tcp 6 431999 ESTABLISHED src=203.0.113.5 dst=93.184.216.35 sport=41001 dport=443 packets=5 bytes=100 src=93.184.216.35 dst=203.0.113.5 sport=443 dport=41001 packets=5 bytes=200 [ASSURED] mark=0 use=1
ipv4 2 tcp 6 431999 ESTABLISHED src=192.168.1.1 dst=93.184.216.36 sport=41002 dport=443 packets=5 bytes=100 src=93.184.216.36 dst=192.168.1.1 sport=443 dport=41002 packets=5 bytes=200 [ASSURED] mark=0 use=1
ipv4 2 tcp 6 431999 ESTABLISHED src=203.0.113.5 dst=8.8.8.8 sport=41003 dport=443 packets=5 bytes=100 src=8.8.8.8 dst=203.0.113.5 sport=443 dport=41003 packets=5 bytes=200 [ASSURED] mark=0x20000000 use=1
ipv4 2 tcp 6 431999 ESTABLISHED src=203.0.113.5 dst=1.1.1.1 sport=41004 dport=443 packets=5 bytes=100 src=1.1.1.1 dst=203.0.113.5 sport=443 dport=41004 packets=5 bytes=200 [ASSURED] mark=0 use=1
";
    let ip_host_map = std::collections::HashMap::new();
    let seen_tuples = std::collections::HashSet::new();
    let mut seen_client_sockets = std::collections::HashSet::new();
    seen_client_sockets.insert("tcp|203.0.113.5|41004|443".to_string());

    let ids = |show_router: bool| -> Vec<String> {
        parse_conntrack_connections_text(
            raw,
            &ip_host_map,
            &seen_tuples,
            &seen_client_sockets,
            None,
            show_router,
            50,
        )
        .iter()
        .map(|c| c["id"].as_str().unwrap_or_default().to_string())
        .collect()
    };

    let hidden = ids(false);
    assert_eq!(
        hidden,
        vec!["ct:tcp:192.168.1.50:41000:93.184.216.34:443".to_string()],
        "router-origin flows must stay hidden by default"
    );

    let shown = ids(true);
    assert_eq!(
        shown,
        vec![
            "ct:tcp:192.168.1.50:41000:93.184.216.34:443".to_string(),
            "ct:tcp:203.0.113.5:41001:93.184.216.35:443".to_string(),
            "ct:tcp:192.168.1.1:41002:93.184.216.36:443".to_string(),
        ],
        "only user router flows appear; marked and core-owned sockets stay hidden"
    );
}

#[test]
fn conntrack_parser_filters_tun_mark_and_infra_vps_endpoints() {
    let mut store = crate::store::RouterStoreData::default();
    store.outbound_sources.clear();
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "src_vps".to_string(),
        enabled: true,
        source_type: "vless".to_string(),
        server: "198.51.100.77".to_string(),
        server_port: 443,
        proxy_links: vec![
            "vless://11111111-1111-1111-1111-111111111111@vps.example.org:443#VPS".to_string(),
        ],
        amnezia_conf_text: "[Peer]\nEndpoint = 203.0.113.99:51820\n".to_string(),
        ..Default::default()
    });
    let (infra_ips, infra_hosts) = collect_infra_outbound_endpoints(&store);
    assert!(infra_ips.contains("198.51.100.77"));
    assert!(infra_ips.contains("203.0.113.99"));
    assert!(infra_hosts.contains("vps.example.org"));

    let mut ip_host_map = std::collections::HashMap::new();
    ip_host_map.insert("198.51.100.88".to_string(), "vps.example.org".to_string());
    let seen_tuples = std::collections::HashSet::new();
    let seen_client_sockets = std::collections::HashSet::new();

    let raw = "\
ipv4 2 tcp 6 431999 ESTABLISHED src=192.168.1.50 dst=198.51.100.77 sport=51000 dport=443 packets=5 bytes=100 src=198.51.100.77 dst=203.0.113.5 sport=443 dport=51000 packets=5 bytes=200 [ASSURED] mark=0 use=1
ipv4 2 tcp 6 431999 ESTABLISHED src=192.168.1.50 dst=198.51.100.88 sport=51001 dport=443 packets=5 bytes=100 src=198.51.100.88 dst=203.0.113.5 sport=443 dport=51001 packets=5 bytes=200 [ASSURED] mark=0 use=1
ipv4 2 udp 17 120 src=192.168.1.50 dst=8.8.8.8 sport=51002 dport=53 packets=2 bytes=80 src=8.8.8.8 dst=203.0.113.5 sport=53 dport=51002 packets=2 bytes=160 [ASSURED] mark=0 use=1
ipv4 2 tcp 6 431999 ESTABLISHED src=192.168.1.50 dst=93.184.216.34 sport=51003 dport=443 packets=5 bytes=100 src=93.184.216.34 dst=203.0.113.5 sport=443 dport=51003 packets=5 bytes=200 [ASSURED] mark=0x2022 use=1
ipv4 2 tcp 6 431999 ESTABLISHED src=192.168.1.50 dst=93.184.216.35 sport=51004 dport=443 packets=5 bytes=100 src=93.184.216.35 dst=203.0.113.5 sport=443 dport=51004 packets=5 bytes=200 [ASSURED] mark=0x00080000 use=1
ipv4 2 tcp 6 431999 ESTABLISHED src=192.168.1.50 dst=93.184.216.36 sport=51005 dport=443 packets=5 bytes=100 src=93.184.216.36 dst=203.0.113.5 sport=443 dport=51005 packets=5 bytes=200 [ASSURED] mark=0 use=1
";
    let hidden = parse_conntrack_connections_text_with_infra(
        raw,
        &ip_host_map,
        &seen_tuples,
        &seen_client_sockets,
        None,
        false,
        &infra_ips,
        &infra_hosts,
        50,
    );
    assert_eq!(hidden.len(), 1, "unexpected conntrack: {hidden:?}");
    assert_eq!(
        hidden[0]["id"],
        "ct:tcp:192.168.1.50:51005:93.184.216.36:443"
    );
}

#[test]
fn filter_core_connections_drops_loopback_service_dns_and_vps_when_router_hidden() {
    let mut infra_ips = std::collections::HashSet::new();
    infra_ips.insert("198.51.100.77".to_string());
    let mut infra_hosts = std::collections::HashSet::new();
    infra_hosts.insert("vps.example.org".to_string());

    let original = vec![
        json!({
            "id": "bot-loopback",
            "chains": ["sec_tg-out"],
            "metadata": { "sourceIP": "127.0.0.1", "destinationIP": "149.154.167.220", "host": "api.telegram.org", "inbound": "service-mixed-in", "type": "socks" }
        }),
        json!({
            "id": "dns-flow",
            "chains": ["dns-out"],
            "metadata": { "sourceIP": "192.168.1.50", "destinationIP": "8.8.8.8", "host": "dns.google", "type": "dns" }
        }),
        json!({
            "id": "vps-flow",
            "chains": ["direct-out"],
            "metadata": { "sourceIP": "192.168.1.50", "destinationIP": "198.51.100.77", "host": "vps.example.org", "type": "tproxy" }
        }),
        json!({
            "id": "client-direct",
            "chains": ["direct-out"],
            "metadata": { "sourceIP": "192.168.1.50", "destinationIP": "93.184.216.34", "host": "example.com", "type": "tproxy" }
        }),
        json!({
            "id": "client-vpn",
            "chains": ["sel-Main", "Node1"],
            "metadata": { "sourceIP": "192.168.1.50", "destinationIP": "162.159.135.42", "host": "discord.com", "type": "tproxy" }
        }),
    ];

    let mut filtered = original.clone();
    filter_core_connections_array(&mut filtered, false, &infra_ips, &infra_hosts);
    let ids: Vec<&str> = filtered.iter().filter_map(|v| v["id"].as_str()).collect();
    assert_eq!(ids, vec!["client-direct", "client-vpn"]);

    let mut shown = original;
    filter_core_connections_array(&mut shown, true, &infra_ips, &infra_hosts);
    assert_eq!(shown.len(), 5);
}

#[tokio::test]
async fn tachyon_core_rpc_aliases_return_running_and_fields() {
    let dir =
        std::env::temp_dir().join(format!("tachyon-ubus-core-aliases-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
    {
        let mut live = state.live.write().await;
        live.core_running = true;
        live.core_version = "0.6.0".to_string();
        live.core_pid = Some(12345);
    }
    let core = CoreManager::new(Arc::clone(&state));

    let (code_st, out_st, _) =
        execute_tachyon_cli(&["get_tachyon_core_status".to_string()], &state, &core).await;
    assert_eq!(code_st, 0);
    let v_st: Value = serde_json::from_str(&out_st).unwrap();
    assert_eq!(v_st["running"], 1);
    assert_eq!(v_st["pid"], 12345);

    let (code_chk, out_chk, _) =
        execute_tachyon_cli(&["check_tachyon_core".to_string()], &state, &core).await;
    assert_eq!(code_chk, 0);
    let v_chk: Value = serde_json::from_str(&out_chk).unwrap();
    assert!(v_chk.get("tachyon_core_installed").is_some());
    assert_eq!(v_chk["tachyon_core_process_running"], 1);

    let (code_ui, out_ui, _) =
        execute_tachyon_cli(&["get_ui_state".to_string()], &state, &core).await;
    assert_eq!(code_ui, 0);
    let v_ui: Value = serde_json::from_str(&out_ui).unwrap();
    assert_eq!(v_ui["service"]["tachyon_core"]["running"], 1);
    assert!(v_ui["capabilities"].get("tachyon_core_installed").is_some());

    let (code_ver, out_ver, _) =
        execute_tachyon_cli(&["show_tachyon_core_version".to_string()], &state, &core).await;
    assert_eq!(code_ver, 0);
    assert_eq!(out_ver.trim(), "0.6.0");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn resolve_clash_proxy_for_target_resolves_section_and_selector_tags() {
    let mut store = crate::store::RouterStoreData::default();
    store.outbound_sources = vec![
        crate::store::OutboundSource {
            id: "src_TrustTunnel".to_string(),
            source_type: "trusttunnel".to_string(),
            ..Default::default()
        },
        crate::store::OutboundSource {
            id: "src_mieru_DeluxHost_Miery".to_string(),
            source_type: "mieru".to_string(),
            ..Default::default()
        },
        crate::store::OutboundSource {
            id: "src_awg_WARP".to_string(),
            source_type: "amneziawg".to_string(),
            ..Default::default()
        },
    ];
    store.sections = vec![
        crate::store::RoutingSection {
            id: "TrustTunnel".to_string(),
            outbound_source_refs: vec!["src_TrustTunnel".to_string()],
            ..Default::default()
        },
        crate::store::RoutingSection {
            id: "DeluxHost_Miery".to_string(),
            outbound_source_refs: vec!["src_mieru_DeluxHost_Miery".to_string()],
            ..Default::default()
        },
        crate::store::RoutingSection {
            id: "WARP".to_string(),
            outbound_source_refs: vec!["src_awg_WARP".to_string()],
            ..Default::default()
        },
    ];

    let proxies_val = json!({
        "trusttunnel-src_TrustTunnel": { "type": "TrustTunnel" },
        "mieru-src_mieru_DeluxHost_Miery": { "type": "Mieru" },
        "wg-src_awg_WARP": { "type": "WireGuard" },
        "sel-Main": {
            "type": "Selector",
            "now": "vless-node-1",
            "all": ["vless-node-1", "vless-node-2"]
        },
        "vless-node-1": { "type": "VLESS" },
        "vless-node-2": { "type": "VLESS" }
    });
    let proxies_map = proxies_val.as_object().unwrap();

    assert_eq!(
        resolve_clash_proxy_for_target(&store, proxies_map, "TrustTunnel").as_deref(),
        Some("trusttunnel-src_TrustTunnel")
    );
    assert_eq!(
        resolve_clash_proxy_for_target(&store, proxies_map, "DeluxHost_Miery").as_deref(),
        Some("mieru-src_mieru_DeluxHost_Miery")
    );
    assert_eq!(
        resolve_clash_proxy_for_target(&store, proxies_map, "DeluxHost_Miery-out").as_deref(),
        Some("mieru-src_mieru_DeluxHost_Miery")
    );
    assert_eq!(
        resolve_clash_proxy_for_target(&store, proxies_map, "WARP").as_deref(),
        Some("wg-src_awg_WARP")
    );
    assert_eq!(
        resolve_clash_proxy_for_target(&store, proxies_map, "sel-Main").as_deref(),
        Some("vless-node-1")
    );
    assert_eq!(
        resolve_clash_proxy_for_target(&store, proxies_map, "vless-node-1"),
        None
    );

    assert!(is_transient_delay_probe_failure(&Err(anyhow::anyhow!(
        "clash api GET /proxies/x/delay returned HTTP 504: Gateway Timeout"
    ))));
    assert!(is_transient_delay_probe_failure(&Ok(json!({
        "message": "Gateway Timeout",
        "reason": "timeout"
    }))));
    assert!(!is_transient_delay_probe_failure(&Err(anyhow::anyhow!(
        "clash api GET /proxies/x/delay returned HTTP 404: {{\"message\":\"Resource not found\"}}"
    ))));
    assert!(!is_transient_delay_probe_failure(&Ok(json!({
        "delay": 180
    }))));
}

#[cfg(feature = "server-inbounds")]
#[test]
fn test_is_fakeip_addr_default_and_custom_ranges() {
    assert!(is_fakeip_addr("198.18.0.238", "", ""));
    assert!(is_fakeip_addr("198.19.255.1", "", ""));
    assert!(is_fakeip_addr("2001:2::1234", "", ""));
    assert!(is_fakeip_addr("fc00::1234", "", ""));
    assert!(is_fakeip_addr("2001:2::5678", "", "fc00::/18"));
    assert!(is_fakeip_addr("fc00::5678", "", "2001:2::/48"));
    assert!(is_fakeip_addr(
        "198.18.12.34",
        "198.18.0.0/16",
        "fd00:f::/48"
    ));
    assert!(is_fakeip_addr("fd00:f::1", "198.18.0.0/16", "fd00:f::/48"));
    assert!(!is_fakeip_addr("84.201.1.2", "", ""));
    assert!(!is_fakeip_addr("2001:4860:4860::8888", "", ""));
}

#[cfg(feature = "server-inbounds")]
#[test]
fn test_parse_dns_response_ips_cname_a_and_aaaa() {
    // Query for "my.duckdns.org" (18 bytes QNAME + 4 bytes QTYPE/QCLASS)
    let mut resp = Vec::new();
    resp.extend_from_slice(&[0x54, 0x43]); // txid
    resp.extend_from_slice(&[0x81, 0x80]); // QR=1, RD=1, RA=1, RCODE=0
    resp.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT=1
    resp.extend_from_slice(&3u16.to_be_bytes()); // ANCOUNT=3
    resp.extend_from_slice(&[0, 0, 0, 0]); // NS/AR=0

    // Question: my.duckdns.org A IN (offset 12)
    resp.extend_from_slice(&[
        2, b'm', b'y', 7, b'd', b'u', b'c', b'k', b'd', b'n', b's', 3, b'o', b'r', b'g', 0,
    ]);
    resp.extend_from_slice(&1u16.to_be_bytes());
    resp.extend_from_slice(&1u16.to_be_bytes());

    // Answer 1: compressed pointer 0xC00C, CNAME -> "edge.duckdns.org" (via pointer 0xC00F after "edge")
    resp.extend_from_slice(&[0xC0, 0x0C]);
    resp.extend_from_slice(&5u16.to_be_bytes()); // TYPE=CNAME
    resp.extend_from_slice(&1u16.to_be_bytes()); // CLASS=IN
    resp.extend_from_slice(&60u32.to_be_bytes()); // TTL
    let cname_rdata: [u8; 7] = [4, b'e', b'd', b'g', b'e', 0xC0, 0x0F];
    resp.extend_from_slice(&(cname_rdata.len() as u16).to_be_bytes());
    resp.extend_from_slice(&cname_rdata);

    // Answer 2: compressed pointer 0xC00C, A -> 84.201.1.2
    resp.extend_from_slice(&[0xC0, 0x0C]);
    resp.extend_from_slice(&1u16.to_be_bytes());
    resp.extend_from_slice(&1u16.to_be_bytes());
    resp.extend_from_slice(&60u32.to_be_bytes());
    resp.extend_from_slice(&4u16.to_be_bytes());
    resp.extend_from_slice(&[84, 201, 1, 2]);

    // Answer 3: compressed pointer 0xC00C, AAAA -> 2001:db8::1
    resp.extend_from_slice(&[0xC0, 0x0C]);
    resp.extend_from_slice(&28u16.to_be_bytes());
    resp.extend_from_slice(&1u16.to_be_bytes());
    resp.extend_from_slice(&60u32.to_be_bytes());
    resp.extend_from_slice(&16u16.to_be_bytes());
    resp.extend_from_slice(&[0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);

    assert_eq!(
        parse_dns_response_ips(&resp, [0x54, 0x43]),
        Some(vec!["84.201.1.2".to_string(), "2001:db8::1".to_string()])
    );
    assert_eq!(parse_dns_response_ips(&resp, [0x00, 0x01]), None);

    let mut nxdomain = resp.clone();
    nxdomain[3] = 0x83; // RCODE=3
    assert_eq!(parse_dns_response_ips(&nxdomain, [0x54, 0x43]), None);
}

#[cfg(feature = "server-inbounds")]
#[test]
fn test_resolve_domain_via_udp_dns_local_mock() {
    let srv = std::net::UdpSocket::bind("127.0.0.1:0").expect("bind mock dns");
    srv.set_read_timeout(Some(Duration::from_secs(3))).ok();
    let addr = srv.local_addr().unwrap().to_string();

    let handle = std::thread::spawn(move || {
        let mut buf = [0u8; 512];
        for _ in 0..2 {
            let Ok((n, peer)) = srv.recv_from(&mut buf) else {
                break;
            };
            if n < 17 {
                continue;
            }
            let qtype = u16::from_be_bytes([buf[n - 4], buf[n - 3]]);
            let mut resp = Vec::new();
            resp.extend_from_slice(&buf[0..2]); // echo txid
            resp.extend_from_slice(&[0x81, 0x80]); // QR=1, RCODE=0
            resp.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT=1
            if qtype == 1 {
                resp.extend_from_slice(&1u16.to_be_bytes()); // ANCOUNT=1
                resp.extend_from_slice(&[0, 0, 0, 0]);
                resp.extend_from_slice(&buf[12..n]);
                resp.extend_from_slice(&[0xC0, 0x0C]);
                resp.extend_from_slice(&1u16.to_be_bytes());
                resp.extend_from_slice(&1u16.to_be_bytes());
                resp.extend_from_slice(&60u32.to_be_bytes());
                resp.extend_from_slice(&4u16.to_be_bytes());
                resp.extend_from_slice(&[84, 201, 1, 2]);
            } else {
                resp.extend_from_slice(&0u16.to_be_bytes()); // ANCOUNT=0
                resp.extend_from_slice(&[0, 0, 0, 0]);
                resp.extend_from_slice(&buf[12..n]);
            }
            let _ = srv.send_to(&resp, peer);
        }
    });

    let ips = resolve_domain_via_udp_dns("test.duckdns.org", &[&addr], Duration::from_secs(2));
    let _ = handle.join();
    assert_eq!(ips, vec!["84.201.1.2".to_string()]);
}

#[cfg(feature = "ai-doctor")]
#[test]
fn test_extract_ai_doctor_query_skips_cli_flags() {
    assert_eq!(extract_ai_doctor_query(&["--async".to_string()]), None);
    assert_eq!(
        extract_ai_doctor_query(&["--async".to_string(), "DNS check".to_string()]),
        Some("DNS check")
    );
    assert_eq!(
        extract_ai_doctor_query(&["  --status  ".to_string(), "".to_string()]),
        None
    );
}

#[cfg(feature = "ai-doctor")]
#[tokio::test]
async fn test_ai_doctor_async_start_and_status_lifecycle() {
    let dir = std::env::temp_dir().join(format!("tachyon-ai-async-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
    let core = CoreManager::new(Arc::clone(&state));

    let started = Box::pin(build_ubus_ai_doctor_payload(
        &state,
        &core,
        "ai_doctor",
        &["--async".to_string(), "DNS check".to_string()],
    ))
    .await;
    assert_eq!(started["success"], true);
    assert_eq!(started["async"], true);
    assert_eq!(started["running"], true);
    let job_id = started["job_id"].as_str().unwrap_or("").to_string();
    assert!(!job_id.is_empty());

    let mut finished = None;
    for _ in 0..80 {
        let status_res = Box::pin(build_ubus_ai_doctor_payload(
            &state,
            &core,
            "ai_doctor",
            &["--status".to_string()],
        ))
        .await;
        if status_res["running"] == false {
            finished = Some(status_res);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }

    let res = finished.expect("async AI Doctor job should finish");
    assert_eq!(res["success"], true);
    assert_eq!(res["completed"], true);
    assert_eq!(res["running"], false);
    assert!(res["report"].as_str().is_some_and(|s| !s.is_empty()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_build_dns_bench_stats_json_uses_null_median_on_total_failure() {
    let mut empty_vals = Vec::new();
    let failed = build_dns_bench_stats_json(&mut empty_vals, 3);
    assert_eq!(
        failed.get("status").and_then(Value::as_str),
        Some("unreachable")
    );
    assert_eq!(failed.get("success").and_then(Value::as_u64), Some(0));
    assert!(failed.get("median").is_some_and(Value::is_null));
    assert!(failed.get("min").is_some_and(Value::is_null));

    let mut ok_vals = vec![29.47, 8.27, 27.16];
    let ok = build_dns_bench_stats_json(&mut ok_vals, 3);
    assert_eq!(ok.get("status").and_then(Value::as_str), Some("healthy"));
    assert_eq!(ok.get("median").and_then(Value::as_f64), Some(27.16));
}

#[test]
fn test_dns_speed_test_error_json_matches_frontend_failure_label_schema() {
    let timeout = dns_speed_test_error_json(None, "timeout");
    assert_eq!(timeout["kind"], "transport");
    assert_eq!(timeout["code"], 28);

    let refused = dns_speed_test_error_json(Some(111), "Connection refused (os error 111)");
    assert_eq!(refused["kind"], "transport");
    assert_eq!(refused["code"], 111);

    let invalid_dns = dns_speed_test_error_json(None, "invalid DNS response");
    assert_eq!(invalid_dns["kind"], "dns");
    assert_eq!(invalid_dns["code"], 0);
}

#[test]
fn truncate_telemetry_rule_handles_multibyte_utf8_boundaries_and_preserves_ascii() {
    let ascii_72 = "a".repeat(72);
    assert_eq!(truncate_telemetry_rule(&ascii_72), ascii_72);

    let ascii_73 = "b".repeat(73);
    assert_eq!(
        truncate_telemetry_rule(&ascii_73),
        format!("{}...", "b".repeat(69))
    );

    let cyr = format!("{}бвг", "a".repeat(68));
    assert!(cyr.len() > 72);
    assert!(!cyr.is_char_boundary(69));
    let cyr_trunc = truncate_telemetry_rule(&cyr);
    assert_eq!(cyr_trunc, format!("{}...", "a".repeat(68)));
    assert!(cyr_trunc.len() <= 72);

    let cjk = format!("{}中文规则", "a".repeat(67));
    assert!(!cjk.is_char_boundary(69));
    let cjk_trunc = truncate_telemetry_rule(&cjk);
    assert_eq!(cjk_trunc, format!("{}...", "a".repeat(67)));
    assert!(cjk_trunc.len() <= 72);

    let emoji = format!("{}🛡tail", "a".repeat(68));
    assert!(!emoji.is_char_boundary(69));
    let emoji_trunc = truncate_telemetry_rule(&emoji);
    assert_eq!(emoji_trunc, format!("{}...", "a".repeat(68)));
    assert!(emoji_trunc.len() <= 72);
}

#[test]
fn test_format_show_config_value_redacts_and_compacts_cached_nodes() {
    let mut data = crate::store::RouterStoreData::default();
    data.settings.clash_api_secret = "clash-secret-123".into();
    data.settings.server_subscription_token = "sub-tok-xyz".into();
    data.settings.agent_api_token = "agent-tok-999".into();
    data.outbound_sources.push(crate::store::OutboundSource {
        id: "src_sub".into(),
        enabled: true,
        source_type: "subscription".into(),
        subscription_urls: vec!["https://futurefast.ru/api/sub/secretToken123".into()],
        hwid: "HWID-ABCD".into(),
        cached_nodes: vec![
            crate::store::ParsedProxyNode {
                tag: "Auto".into(),
                protocol: "urltest".into(),
                outbound_json: json!({ "type": "urltest", "tag": "Auto" }),
                ..Default::default()
            },
            crate::store::ParsedProxyNode {
                tag: "de-hidden".into(),
                protocol: "vless".into(),
                server: "de.example".into(),
                server_port: 443,
                raw_uri: "json:hidden".into(),
                outbound_json: json!({ "type": "vless", "tag": "de-hidden" }),
                ..Default::default()
            },
            crate::store::ParsedProxyNode {
                tag: "NL-Single".into(),
                protocol: "hysteria2".into(),
                server: "nl.example".into(),
                server_port: 443,
                outbound_json: json!({ "type": "hysteria2", "tag": "NL-Single" }),
                ..Default::default()
            },
        ],
        ..Default::default()
    });

    #[cfg(feature = "server-inbounds")]
    data.servers.push(crate::store::InboundServer {
        id: "srv_awg".into(),
        protocol: "awg".into(),
        password: "srv-pass-secret".into(),
        awg_preshared_key: "psk-secret".into(),
        awg_header_protection_key: "hpk-secret".into(),
        reality_short_id: "0123456789abcdef".into(),
        ..Default::default()
    });
    #[cfg(not(feature = "server-inbounds"))]
    data.servers.push(json!({
        "id": "srv_awg",
        "protocol": "awg",
        "password": "srv-pass-secret",
        "awg_preshared_key": "psk-secret",
        "awg_header_protection_key": "hpk-secret",
        "reality_short_id": "0123456789abcdef"
    }));

    let masked = format_show_config_value(&data, false);
    assert_eq!(masked["settings"]["clash_api_secret"], "[REDACTED]");
    assert_eq!(
        masked["settings"]["server_subscription_token"],
        "[REDACTED]"
    );
    assert_eq!(masked["settings"]["agent_api_token"], "[REDACTED]");
    assert_eq!(masked["servers"][0]["password"], "[REDACTED]");
    assert_eq!(masked["servers"][0]["awg_preshared_key"], "[REDACTED]");
    assert_eq!(
        masked["servers"][0]["awg_header_protection_key"],
        "[REDACTED]"
    );
    assert_eq!(masked["servers"][0]["reality_short_id"], "[REDACTED]");

    let src_obj = masked["outbound_sources"]
        .as_array()
        .and_then(|arr| arr.iter().find(|s| s["id"] == "src_sub"))
        .expect("src_sub present");
    assert!(src_obj.get("cached_nodes").is_none());
    assert_eq!(src_obj["cached_nodes_count"], 3);
    assert_eq!(src_obj["cached_nodes_summary"]["total"], 3);
    assert_eq!(src_obj["cached_nodes_summary"]["urltest_groups"], 1);
    assert_eq!(src_obj["cached_nodes_summary"]["hidden_members"], 1);
    assert_eq!(
        src_obj["subscription_urls"][0],
        "https://futurefast.ru/[REDACTED]"
    );
    assert_eq!(src_obj["hwid"], "[REDACTED]");

    let serialized = serde_json::to_string_pretty(&masked).expect("valid json");
    let reparsed: Value = serde_json::from_str(&serialized).expect("reparse masked json");
    assert!(reparsed.is_object());
}

#[test]
fn test_masque_configs_redaction_infra_endpoints_and_metadata() {
    const SYNTH_PRIV: &str = "MHcCAQEEIOd1qcwKASKZvJb1uDMVnmaIysWqdGoALfrCSnbKcuDIoAoGCCqGSM49AwEHoUQDQgAE2GhRYmZqGqYy6FMv1Lm8GFLFFP3wiGLd81r8+JguIDITzOL293GUkdrLQdBAdu43GY89iH40I/Me72aCh8GKQw==";
    const SYNTH_PUB: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE2GhRYmZqGqYy6FMv1Lm8GFLFFP3wiGLd81r8+JguIDITzOL293GUkdrLQdBAdu43GY89iH40I/Me72aCh8GKQw==";
    let mut data = crate::store::RouterStoreData::default();
    data.outbound_sources.push(crate::store::OutboundSource {
        id: "src_mq_multi".into(),
        enabled: true,
        name: "Warp Multi".into(),
        source_type: "masque".into(),
        masque_configs: vec![
            serde_json::json!({
                "name": "warp-AMS-masque-162.159.198.1-4443",
                "server": "162.159.198.1",
                "server_port": 4443,
                "profile": "cloudflare",
                "private_key": SYNTH_PRIV,
                "public_key": SYNTH_PUB,
                "ip": "172.16.0.2/32",
                "vhttp": "auto",
                "sni": "www.apple.com"
            })
            .to_string(),
            serde_json::json!({
                "name": "warp-FRA-masque-162.159.198.2-8443",
                "server": "162.159.198.2",
                "server_port": 8443,
                "profile": "cloudflare",
                "private_key": SYNTH_PRIV,
                "public_key": SYNTH_PUB,
                "ip": "172.16.0.2/32",
                "vhttp": "h2",
                "auth_token": "SYNTH_AUTH_TOK"
            })
            .to_string(),
        ],
        ..Default::default()
    });
    data.sections.push(crate::store::RoutingSection {
        id: "sec_mq".into(),
        enabled: true,
        label: "MASQUE Sec".into(),
        action: "proxy".into(),
        outbound_source_refs: vec!["src_mq_multi".into()],
        ..Default::default()
    });

    let masked = format_show_config_value(&data, false);
    let masked_str = serde_json::to_string(&masked).expect("serialize masked");
    assert!(!masked_str.contains(SYNTH_PRIV));
    assert!(!masked_str.contains("SYNTH_AUTH_TOK"));
    let masked_src = masked["outbound_sources"]
        .as_array()
        .and_then(|arr| arr.iter().find(|s| s["id"] == "src_mq_multi"))
        .expect("src_mq_multi present");
    assert_eq!(
        masked_src["masque_configs"],
        json!(["[REDACTED]", "[REDACTED]"])
    );

    let (ips, _hosts) = collect_infra_outbound_endpoints(&data);
    assert!(ips.contains("162.159.198.1"));
    assert!(ips.contains("162.159.198.2"));

    let (meta, _, _) = build_outbound_metadata_and_links(&data, "sec_mq", false);
    assert_eq!(
        meta["names"]["warp-AMS-masque-162.159.198.1-4443"],
        "warp-AMS-masque-162.159.198.1-4443"
    );
    assert_eq!(
        meta["names"]["warp-FRA-masque-162.159.198.2-8443"],
        "warp-FRA-masque-162.159.198.2-8443"
    );
    assert_eq!(
        meta["protocols"]["warp-AMS-masque-162.159.198.1-4443"],
        "masque"
    );
    assert_eq!(meta["ports"]["warp-AMS-masque-162.159.198.1-4443"], 4443);
    assert_eq!(meta["ports"]["warp-FRA-masque-162.159.198.2-8443"], 8443);
    assert_eq!(
        meta["source_ids"]["warp-AMS-masque-162.159.198.1-4443"],
        "src_mq_multi"
    );
}

#[test]
fn resolve_subscription_cli_target_resolves_single_source_and_case_insensitive_section() {
    let mut store = crate::store::RouterStoreData::default();
    store.outbound_sources = ["src_a", "src_b", "src_c", "src_d"]
        .into_iter()
        .map(|id| crate::store::OutboundSource {
            id: id.to_string(),
            source_type: "subscription".to_string(),
            ..Default::default()
        })
        .collect();
    store.sections.push(crate::store::RoutingSection {
        id: "Main".to_string(),
        outbound_source_refs: vec![
            "src_a".to_string(),
            "src_b".to_string(),
            "src_c".to_string(),
            "src_d".to_string(),
        ],
        ..Default::default()
    });

    assert_eq!(resolve_subscription_cli_target(&store, "Main", ""), "Main");
    assert_eq!(
        resolve_subscription_cli_target(&store, "Main", "src_b"),
        "src_b"
    );
    assert_eq!(
        resolve_subscription_cli_target(&store, "Main", "2"),
        "src_b"
    );
    assert_eq!(
        resolve_subscription_cli_target(&store, "main", "2"),
        "src_b"
    );
    assert_eq!(
        resolve_subscription_cli_target(&store, "Main", "99"),
        "__missing_subscription_index__:99"
    );
}

#[test]
fn collect_active_subscription_jobs_in_dir_filters_running_and_preserves_selector() {
    let dir = std::env::temp_dir().join(format!("tachyon_sub_jobs_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let now = 1_750_000_000u64;
    std::fs::write(
        dir.join("rust-sub-Main-1.json"),
        serde_json::to_string(&json!({
            "job_id": "rust-sub-Main-1",
            "section": "Main",
            "source_selector": "src_b",
            "source_index": "src_b",
            "resolved_target": "src_b",
            "started_at": now - 10,
            "running": true
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        dir.join("rust-sub-Main-2.json"),
        serde_json::to_string(&json!({
            "job_id": "rust-sub-Main-2",
            "section": "Main",
            "source_selector": "src_a",
            "started_at": now - 5,
            "running": false
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        dir.join("rust-sub-Main-expired.json"),
        serde_json::to_string(&json!({
            "job_id": "rust-sub-Main-expired",
            "section": "Main",
            "started_at": now - 1200,
            "running": true
        }))
        .unwrap(),
    )
    .unwrap();

    let active = collect_active_subscription_jobs_in_dir(&dir, now);
    assert_eq!(active.len(), 1);
    assert_eq!(active[0]["job_id"], json!("rust-sub-Main-1"));
    assert_eq!(active[0]["source_selector"], json!("src_b"));
    assert_eq!(active[0]["resolved_target"], json!("src_b"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn execute_tachyon_cli_normalizes_hyphens_and_rejects_unknown_methods() {
    let dir = std::env::temp_dir().join(format!("tachyon_cli_norm_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create dir");
    let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
    let core = CoreManager::new(Arc::clone(&state));

    let (code, stdout, _) = execute_tachyon_cli(&["show-version".to_string()], &state, &core).await;
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), crate::store::TACHYON_VERSION);

    let (unk_code, unk_stdout, _) =
        execute_tachyon_cli(&["nonexistent-rpc-method".to_string()], &state, &core).await;
    assert_eq!(unk_code, 0);
    let parsed: Value = serde_json::from_str(unk_stdout.trim()).unwrap();
    assert_eq!(parsed.get("success").and_then(Value::as_bool), Some(false));
    assert!(
        parsed
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("")
            .contains("nonexistent_rpc_method")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn extract_ruleset_rejects_disallowed_paths_and_resolves_local_cache() {
    let dir = std::env::temp_dir().join(format!("tachyon_ruleset_ext_s_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create dir");
    let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
    let core = CoreManager::new(Arc::clone(&state));

    let (bad_code, _, bad_err) = execute_tachyon_cli(
        &["extract_ruleset".to_string(), "/etc/shadow".to_string()],
        &state,
        &core,
    )
    .await;
    assert_ne!(bad_code, 0);
    assert!(!bad_err.trim().is_empty());

    let (trav_code, _, _) = execute_tachyon_cli(
        &[
            "extract-ruleset".to_string(),
            "../../etc/passwd".to_string(),
        ],
        &state,
        &core,
    )
    .await;
    assert_ne!(trav_code, 0);

    let tmp_dir = std::env::temp_dir().join(format!("tachyon_ruleset_ext_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let sample_trs = tmp_dir.join("sample_test.trs");
    let sample_community = tmp_dir.join("community-foo.trs");
    std::fs::write(&sample_trs, b"TRS1").unwrap();
    std::fs::write(&sample_community, b"TRS1").unwrap();

    assert_eq!(
        find_cached_ruleset_by_name_in_roots("sample_test", &[tmp_dir.as_path()]),
        Some(sample_trs)
    );
    assert_eq!(
        find_cached_ruleset_by_name_in_roots("foo", &[tmp_dir.as_path()]),
        Some(sample_community)
    );
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn custom_and_configured_local_ruleset_paths_are_permitted_safely() {
    assert!(is_allowed_bridge_read_path(
        "/etc/tachyon/custom/ai-chat-domains.srs"
    ));
    assert!(!is_allowed_bridge_read_path(
        "/etc/tachyon/custom/../tachyon.yaml"
    ));

    let mut store = crate::store::RouterStoreData::empty_base();
    store.conditions.push(crate::store::TrafficCondition {
        id: "cond_ai".to_string(),
        enabled: true,
        name: "AI".to_string(),
        rule_set: vec![
            "/opt/my-lists/ai.srs".to_string(),
            "/etc/tachyon/tachyon.yaml".to_string(),
            "/etc/shadow".to_string(),
        ],
        ..Default::default()
    });
    assert!(is_configured_local_ruleset_path(
        "/opt/my-lists/ai.srs",
        &store
    ));
    assert!(is_configured_local_ruleset_path(
        "/opt/my-lists/ai.json",
        &store
    ));
    assert!(!is_configured_local_ruleset_path("/tmp/x.srs", &store));
    assert!(!is_configured_local_ruleset_path("/etc/shadow", &store));
    assert!(!is_configured_local_ruleset_path(
        "/etc/tachyon/tachyon.yaml",
        &store
    ));

    let dir = std::env::temp_dir().join(format!("tachyon_ruleset_cfg_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create dir");
    let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
    let core = CoreManager::new(Arc::clone(&state));

    let (unconf_code, _, unconf_err) = execute_tachyon_cli(
        &[
            "extract_ruleset".to_string(),
            "/tmp/unconfigured-x.srs".to_string(),
        ],
        &state,
        &core,
    )
    .await;
    assert_ne!(unconf_code, 0);
    assert!(unconf_err.contains("ruleset path is not permitted"));

    #[cfg(unix)]
    {
        let custom_file = dir.join("ai-chat.srs");
        std::fs::write(&custom_file, b"SRS1").expect("write custom srs");
        let custom_str = custom_file.to_string_lossy().into_owned();
        {
            let mut d = state.data.write().await;
            d.conditions.push(crate::store::TrafficCondition {
                id: "cond_custom".to_string(),
                enabled: true,
                name: "Custom".to_string(),
                rule_set: vec![custom_str.clone()],
                ..Default::default()
            });
        }
        let (ok_code, ok_out, ok_err) = execute_tachyon_cli(
            &["extract_ruleset".to_string(), custom_str.clone()],
            &state,
            &core,
        )
        .await;
        assert_eq!(ok_code, 0, "stderr={ok_err}");
        assert_eq!(ok_out.trim(), custom_str);
    }

    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn clash_proxy_cache_marks_valid_snapshots_and_rejects_invalid_data() {
    let path =
        std::env::temp_dir().join(format!("tachyon-proxies-test-{}.json", std::process::id()));
    assert!(read_cached_clash_proxies(&path).is_none());
    for invalid in ["{", "[]", r#"{"proxies":null}"#, r#"{"proxies":[]}"#] {
        std::fs::write(&path, invalid).unwrap();
        assert!(read_cached_clash_proxies(&path).is_none());
    }
    let original = json!({"proxies": {"group": {"now": "node-x"}}, "telemetry": {}});
    std::fs::write(&path, original.to_string()).unwrap();
    let cached = read_cached_clash_proxies(&path).unwrap();
    let cached: Value = serde_json::from_str(&cached).unwrap();
    assert_eq!(cached["tachyon_cached"], true);
    assert_eq!(cached["proxies"], original["proxies"]);
    assert_eq!(cached["telemetry"], original["telemetry"]);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn collect_store_leaf_tags_and_node_count_respect_subscription_keyword_filters() {
    let mut store = crate::store::RouterStoreData::default();
    store.outbound_sources.clear();
    store.sections.clear();
    store.outbound_sources.push(crate::store::OutboundSource {
            id: "wpn_me".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            subscription_filter_exclude_keywords: vec!["LTE".to_string()],
            cached_nodes: vec![
                config_gen::parse_proxy_uri(
                    "vless://11111111-1111-1111-1111-111111111111@198.51.100.1:443#%D0%A2%D0%BE%D0%BB%D1%8C%D0%BA%D0%BE%20LTE%20%231",
                    0,
                )
                .unwrap(),
                config_gen::parse_proxy_uri(
                    "vless://11111111-1111-1111-1111-111111111112@198.51.100.2:443#FI%20Helsinki",
                    1,
                )
                .unwrap(),
            ],
            ..Default::default()
        });
    store.sections.push(crate::store::RoutingSection {
        id: "TEST".to_string(),
        enabled: true,
        action: "proxy".to_string(),
        outbound_source_refs: vec!["wpn_me".to_string()],
        ..Default::default()
    });

    let tags = collect_store_section_leaf_tags(&store, "TEST");
    assert_eq!(tags, vec!["FI Helsinki".to_string()]);
    let meta = read_pure_rust_subscription_metadata(&store, "TEST");
    assert_eq!(meta[0]["nodeCount"], 1);

    // When section-level exclude removes the remaining node, leaf tags must be empty.
    store.sections[0].subscription_filter_exclude_keywords = vec!["Helsinki".to_string()];
    assert!(collect_store_section_leaf_tags(&store, "TEST").is_empty());

    // When source-level filter excludes all nodes, enabled source reports nodeCount 0 (not raw cached_nodes len).
    store.outbound_sources[0].subscription_filter_exclude_keywords =
        vec![" ".to_string(), "LTE".to_string(), "Helsinki".to_string()];
    let meta_empty = read_pure_rust_subscription_metadata(&store, "TEST");
    assert_eq!(meta_empty[0]["nodeCount"], 0);
}

#[test]
fn parse_openwrt_network_interface_proto_detects_amneziawg_and_wireguard() {
    let uci = r#"
config interface 'loopback'
	option device 'lo'
	option proto 'static'

config interface 'VPN'
	option proto 'amneziawg'
	option private_key 'secret'

config interface 'wg_peer'
	option proto "wireguard"
	option device 'wg0'
"#;
    assert_eq!(
        parse_openwrt_network_interface_proto(uci, "VPN").as_deref(),
        Some("amneziawg")
    );
    assert_eq!(
        parse_openwrt_network_interface_proto(uci, "wg0").as_deref(),
        Some("wireguard")
    );
    assert_eq!(parse_openwrt_network_interface_proto(uci, "wan"), None);
}

#[test]
fn interface_source_metadata_uses_friendly_name_detected_proto_and_leaf_tag() {
    let mut store = crate::store::RouterStoreData::default();
    store.outbound_sources.clear();
    store.sections.clear();
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "src_awg_custom".to_string(),
        enabled: true,
        name: "AmneziaWG Home".to_string(),
        source_type: "interface".to_string(),
        interface_name: "awg_custom".to_string(),
        ..Default::default()
    });
    store.sections.push(crate::store::RoutingSection {
        id: "Youtube".to_string(),
        enabled: true,
        action: "connection".to_string(),
        outbound_source_refs: vec!["src_awg_custom".to_string()],
        ..Default::default()
    });

    let meta = read_pure_rust_outbound_metadata(&store, "Youtube");
    assert_eq!(meta["names"]["iface-src_awg_custom"], "AmneziaWG Home");
    assert_eq!(meta["protocols"]["iface-src_awg_custom"], "amneziawg");

    let leaf_tags = collect_store_section_leaf_tags(&store, "Youtube");
    assert_eq!(leaf_tags, vec!["iface-src_awg_custom".to_string()]);
}

#[tokio::test]
async fn cli_help_fuzzer_order_and_engine_aliases_work() {
    let dir = std::env::temp_dir().join(format!("tachyon_cli_aliases_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create dir");
    let store_path = dir.join("tachyon.json");
    let state = AppState::load_or_create(&store_path).expect("load state");
    let core = CoreManager::new(Arc::clone(&state));

    // 1. `--help` and `-h` print help and exit 0
    for flag in ["--help", "-h"] {
        let (code, stdout, stderr) =
            Box::pin(execute_tachyon_cli(&[flag.to_string()], &state, &core)).await;
        assert_eq!(code, 0, "help flag {flag} must exit 0");
        assert!(stderr.is_empty());
        assert!(stdout.contains("Usage: tachyon"));
        assert!(stdout.contains("engine_status"));
        assert!(stdout.contains("config_import"));
    }

    // 2. Flexible fuzzer_start argument ordering
    #[cfg(feature = "fuzzer")]
    {
        assert_eq!(
            normalize_fuzzer_start_args("desync", "youtube_suite"),
            ("desync", "youtube_suite")
        );
        assert_eq!(
            normalize_fuzzer_start_args("youtube_suite", "desync"),
            ("desync", "youtube_suite")
        );
        assert_eq!(
            normalize_fuzzer_start_args("youtube_suite", ""),
            ("desync", "youtube_suite")
        );
    }

    // 3. `engine_status`, `config_validate`, `diagnose_json`
    let (es_code, es_out, _) = Box::pin(execute_tachyon_cli(
        &["engine_status".to_string()],
        &state,
        &core,
    ))
    .await;
    assert_eq!(es_code, 0);
    let es_val: Value = serde_json::from_str(es_out.trim()).expect("engine_status JSON");
    assert_eq!(es_val.get("success").and_then(Value::as_bool), Some(true));
    assert_eq!(
        es_val.get("engine").and_then(Value::as_str),
        Some("tachyon-core")
    );

    let (cv_code, cv_out, _) = Box::pin(execute_tachyon_cli(
        &["config_validate".to_string()],
        &state,
        &core,
    ))
    .await;
    assert_eq!(cv_code, 0);
    let cv_val: Value = serde_json::from_str(cv_out.trim()).expect("config_validate JSON");
    assert_eq!(cv_val.get("valid").and_then(Value::as_bool), Some(true));

    let (dj_code, dj_out, _) = Box::pin(execute_tachyon_cli(
        &["diagnose_json".to_string()],
        &state,
        &core,
    ))
    .await;
    assert_eq!(dj_code, 0);
    let dj_val: Value = serde_json::from_str(dj_out.trim()).expect("diagnose_json JSON");
    assert!(dj_val.get("checks_total").is_some());
    assert!(dj_val.get("findings").is_some());

    // 4. `config_import` imports an external store file safely
    let import_path = dir.join("import.json");
    {
        let mut ext_val: Value =
            serde_json::from_str(&std::fs::read_to_string(&store_path).unwrap()).unwrap();
        ext_val["settings"]["log_level"] = json!("info");
        std::fs::write(&import_path, serde_json::to_string(&ext_val).unwrap()).unwrap();
    }
    core.set_manual_stop(true);
    let (ci_code, ci_out, _) = Box::pin(execute_tachyon_cli(
        &[
            "config_import".to_string(),
            import_path.to_string_lossy().to_string(),
        ],
        &state,
        &core,
    ))
    .await;
    core.set_manual_stop(false);
    assert_eq!(ci_code, 0);
    let ci_val: Value = serde_json::from_str(ci_out.trim()).expect("config_import JSON");
    assert_eq!(ci_val.get("success").and_then(Value::as_bool), Some(true));
    assert_eq!(state.data.read().await.settings.log_level, "info");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn config_validate_counts_only_generated_balancer_outbounds() {
    let dir = std::env::temp_dir().join(format!("tachyon_cv_bal_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create dir");
    let state = AppState::load_or_create(dir.join("tachyon.json")).expect("load state");
    let core = CoreManager::new(Arc::clone(&state));

    {
        let mut d = state.data.write().await;
        d.outbound_sources.clear();
        d.outbound_sources.push(crate::store::OutboundSource {
            id: "src_1".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443#NodeA".to_string(),
                "vless://22222222-2222-2222-2222-222222222222@198.51.100.11:443#NodeB".to_string(),
            ],
            ..Default::default()
        });
        d.sections.clear();
        d.sections.push(crate::store::RoutingSection {
            id: "Sec".to_string(),
            enabled: true,
            outbound_source_refs: vec!["src_1".to_string()],
            balancer_refs: vec!["bal_used".to_string()],
            ..Default::default()
        });
        d.balancers.clear();
        d.balancers.push(crate::store::BalancerConfig {
            id: "bal_used".to_string(),
            enabled: true,
            ..Default::default()
        });
        // Enabled, but no section references it → no `bal-*` outbound in
        // the generated core config.
        d.balancers.push(crate::store::BalancerConfig {
            id: "bal_unused".to_string(),
            enabled: true,
            ..Default::default()
        });
    }

    let (cv_code, cv_out, _) = Box::pin(execute_tachyon_cli(
        &["config_validate".to_string()],
        &state,
        &core,
    ))
    .await;
    assert_eq!(cv_code, 0);
    let cv_val: Value = serde_json::from_str(cv_out.trim()).expect("config_validate JSON");

    let d = state.data.read().await.clone();
    let compiled = crate::config_gen::compile_core_config(&d).expect("compile core config");
    let expected = count_generated_balancer_outbounds(&compiled);
    assert_eq!(
        cv_val.get("balancers").and_then(Value::as_u64),
        Some(expected as u64),
        "balancers counter must match the generated core config (store has {})",
        d.balancers.len()
    );
    // Fixture sanity: the unreferenced balancer inflates the store count,
    // so a store-based counter would report a different number.
    assert_eq!(d.balancers.len(), 2);
    assert_ne!(
        expected, 2,
        "fixture must generate fewer bal-* outbounds than store balancers"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn config_validate_reports_invalid_condition_time_window() {
    let dir = std::env::temp_dir().join(format!("tachyon_cv_tw_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create dir");
    let state = AppState::load_or_create(dir.join("tachyon.json")).expect("load state");
    let core = CoreManager::new(Arc::clone(&state));

    {
        let mut d = state.data.write().await;
        d.conditions.push(crate::store::TrafficCondition {
            id: "cond_bad_tw".to_string(),
            enabled: true,
            time_window: "invalid-schedule".to_string(),
            ..Default::default()
        });
    }

    let (cv_code, cv_out, _) = Box::pin(execute_tachyon_cli(
        &["config_validate".to_string()],
        &state,
        &core,
    ))
    .await;
    assert_eq!(cv_code, 0);
    let cv_val: Value = serde_json::from_str(cv_out.trim()).expect("config_validate JSON");
    assert_eq!(cv_val.get("valid").and_then(Value::as_bool), Some(false));
    let errors = cv_val
        .get("errors")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    assert!(
        errors.iter().any(|e| {
            e.as_str()
                .is_some_and(|s| s.contains("cond_bad_tw") && s.contains("time_window"))
        }),
        "expected invalid time_window error, got {:?}",
        errors
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parse_cloudflare_trace_extracts_valid_ip_and_iso_country() {
    let trace_v4 = "\
fl=29f123
h=cloudflare.com
ip=198.51.100.42
ts=1700000000.123
visit_scheme=https
uag=curl/8.5.0
loc=nl
tls=TLSv1.3
";
    assert_eq!(
        parse_cloudflare_trace(trace_v4),
        Some(("198.51.100.42".to_string(), "NL".to_string()))
    );

    let trace_v6 = "ip=2001:db8::1\nloc=DE\n";
    assert_eq!(
        parse_cloudflare_trace(trace_v6),
        Some(("2001:db8::1".to_string(), "DE".to_string()))
    );

    // Unknown sentinel XX, malformed loc, or invalid IP must be rejected.
    assert_eq!(parse_cloudflare_trace("ip=198.51.100.42\nloc=XX\n"), None);
    assert_eq!(parse_cloudflare_trace("ip=198.51.100.42\nloc=NLD\n"), None);
    assert_eq!(parse_cloudflare_trace("ip=not-an-ip\nloc=NL\n"), None);
    assert_eq!(parse_cloudflare_trace("loc=NL\n"), None);
}

#[test]
fn parse_ipwhois_json_extracts_ip_and_country_and_rejects_failures() {
    let valid = r#"{"ip":"203.0.113.7","success":true,"country_code":"fi"}"#;
    assert_eq!(
        parse_ipwhois_json(valid),
        Some(("203.0.113.7".to_string(), "FI".to_string()))
    );

    let failed = r#"{"ip":"203.0.113.7","success":false,"country_code":"FI"}"#;
    assert_eq!(parse_ipwhois_json(failed), None);

    let bad_cc = r#"{"ip":"203.0.113.7","success":true,"country_code":"12"}"#;
    assert_eq!(parse_ipwhois_json(bad_cc), None);
    assert_eq!(parse_ipwhois_json("not json"), None);
}

#[test]
fn exit_country_cache_respects_ttl_active_node_and_refresh() {
    let entry = ExitCountryCache {
        active_node: "NL-01".to_string(),
        country_code: "NL".to_string(),
        ip: "198.51.100.10".to_string(),
        source: "cloudflare".to_string(),
        checked_at: 1_700_000_000,
        cached_at: std::time::Instant::now(),
    };
    let ttl = Duration::from_secs(EXIT_COUNTRY_CACHE_TTL_SECS);
    assert!(entry.is_valid_for("NL-01", false, ttl));
    // Changing active node invalidates cache immediately.
    assert!(!entry.is_valid_for("DE-02", false, ttl));
    // Explicit refresh bypasses cache.
    assert!(!entry.is_valid_for("NL-01", true, ttl));
    // Zero TTL simulates expiry.
    assert!(!entry.is_valid_for("NL-01", false, Duration::ZERO));
}

#[test]
fn exit_country_per_node_cache_isolates_nodes_and_evicts_stale_or_excess_entries() {
    let mut cache = ExitCountryCacheMap::new();
    let ttl = Duration::from_secs(EXIT_COUNTRY_CACHE_TTL_SECS);
    let now = std::time::Instant::now();

    let make_entry =
        |node: &str, cc: &str, ip: &str, cached_at: std::time::Instant| ExitCountryCache {
            active_node: node.to_string(),
            country_code: cc.to_string(),
            ip: ip.to_string(),
            source: "clash-exit".to_string(),
            checked_at: 1_700_000_000,
            cached_at,
        };

    assert_eq!(exit_country_cache_key(""), EXIT_COUNTRY_DEFAULT_CACHE_KEY);
    assert_eq!(exit_country_cache_key("node-a"), "node-a");

    exit_country_cache_insert(
        &mut cache,
        make_entry(
            "node-a",
            "NL",
            "198.51.100.1",
            now - Duration::from_secs(30),
        ),
        1,
        1,
        ttl,
        EXIT_COUNTRY_CACHE_MAX_ENTRIES,
    );
    exit_country_cache_insert(
        &mut cache,
        make_entry("node-b", "DE", "203.0.113.2", now - Duration::from_secs(20)),
        1,
        1,
        ttl,
        EXIT_COUNTRY_CACHE_MAX_ENTRIES,
    );
    exit_country_cache_insert(
        &mut cache,
        make_entry("", "US", "192.0.2.3", now - Duration::from_secs(10)),
        1,
        1,
        ttl,
        EXIT_COUNTRY_CACHE_MAX_ENTRIES,
    );

    assert_eq!(cache.len(), 3);
    let hit_a = exit_country_cache_get(&cache, "node-a", 1, 1, false, ttl).expect("node-a hit");
    assert_eq!(hit_a.country_code, "NL");
    assert_eq!(hit_a.ip, "198.51.100.1");

    let hit_b = exit_country_cache_get(&cache, "node-b", 1, 1, false, ttl).expect("node-b hit");
    assert_eq!(hit_b.country_code, "DE");
    assert_eq!(hit_b.ip, "203.0.113.2");

    let hit_default = exit_country_cache_get(&cache, "", 1, 1, false, ttl).expect("default hit");
    assert_eq!(hit_default.country_code, "US");
    assert_eq!(hit_default.ip, "192.0.2.3");

    assert!(exit_country_cache_get(&cache, "node-a", 1, 1, true, ttl).is_none());
    assert!(exit_country_cache_get(&cache, "node-a", 2, 1, false, ttl).is_none());
    assert!(exit_country_cache_get(&cache, "node-a", 1, 2, false, ttl).is_none());

    // Inserting with a bounded size evicts the oldest entry first.
    exit_country_cache_insert(
        &mut cache,
        make_entry("node-c", "FI", "198.51.100.4", now),
        1,
        1,
        ttl,
        3,
    );
    assert_eq!(cache.len(), 3);
    assert!(exit_country_cache_get(&cache, "node-a", 1, 1, false, ttl).is_none());
    assert!(exit_country_cache_get(&cache, "node-b", 1, 1, false, ttl).is_some());
    assert!(exit_country_cache_get(&cache, "", 1, 1, false, ttl).is_some());
    assert!(exit_country_cache_get(&cache, "node-c", 1, 1, false, ttl).is_some());

    // Bumping store_gen or cred_epoch purges stale entries on insert.
    exit_country_cache_insert(
        &mut cache,
        make_entry("node-d", "GB", "203.0.113.5", now),
        2,
        1,
        ttl,
        EXIT_COUNTRY_CACHE_MAX_ENTRIES,
    );
    assert_eq!(cache.len(), 1);
    assert!(exit_country_cache_get(&cache, "node-d", 2, 1, false, ttl).is_some());
}

#[tokio::test]
async fn exit_country_explicit_node_skips_curl_fallback_and_caches_per_node() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let clash_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock clash api");
    let clash_addr = clash_listener.local_addr().expect("mock clash addr");

    let clash_task = tokio::spawn(async move {
        for _ in 0..16 {
            let Ok((mut stream, _)) = clash_listener.accept().await else {
                break;
            };
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let path = req
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("");
            let body = if path == "/proxies" {
                json!({
                    "proxies": {
                        "sel-Main": { "type": "Selector", "now": "node-a" },
                        "node-a": { "type": "VLESS" },
                        "node-b": { "type": "VLESS" },
                        "node-fail": { "type": "VLESS" }
                    }
                })
                .to_string()
            } else if path.starts_with("/proxies/node-a/exit") {
                json!({
                    "outbound": "node-a",
                    "ipv4": { "address": "198.51.100.11", "country": "NL" }
                })
                .to_string()
            } else if path.starts_with("/proxies/node-b/exit") {
                json!({
                    "outbound": "node-b",
                    "ipv4": { "address": "203.0.113.22", "country": "DE" }
                })
                .to_string()
            } else if path.starts_with("/proxies/node-fail/exit") {
                json!({
                    "ok": false,
                    "error": "probe failed for node-fail"
                })
                .to_string()
            } else {
                json!({ "ok": false, "error": format!("unexpected path: {path}") }).to_string()
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes()).await;
            let _ = stream.shutdown().await;
        }
    });

    // Dummy section mixed proxy listener to prove curl fallback is never attempted on explicit node failure.
    let proxy_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind dummy proxy");
    let proxy_port = proxy_listener
        .local_addr()
        .expect("dummy proxy addr")
        .port();
    let proxy_hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let proxy_hits_srv = Arc::clone(&proxy_hits);
    let proxy_task = tokio::spawn(async move {
        while let Ok((mut stream, _)) = proxy_listener.accept().await {
            proxy_hits_srv.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = stream.shutdown().await;
        }
    });

    let dir = std::env::temp_dir().join(format!(
        "tachyon_exit_country_test_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let cfg_path = dir.join("config.json");
    std::fs::write(
        &cfg_path,
        json!({
            "experimental": {
                "clash_api": {
                    "external_controller": clash_addr.to_string(),
                    "secret": ""
                }
            },
            "inbounds": [
                {
                    "type": "mixed",
                    "tag": "mixed-sec-Main",
                    "listen": "127.0.0.1",
                    "listen_port": proxy_port
                }
            ]
        })
        .to_string(),
    )
    .expect("write mock config.json");

    let state = AppState::load_or_create(dir.join("tachyon.json")).expect("load state");
    {
        let mut d = state.data.write().await;
        d.settings.core_config_path = cfg_path.to_string_lossy().into_owned();
        d.settings.clash_api_addr = clash_addr.to_string();
        d.sections = vec![crate::store::RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "vless".to_string(),
            active_selected_tag: "node-a".to_string(),
            mixed_proxy_enabled: true,
            mixed_proxy_port: proxy_port,
            ..Default::default()
        }];
    }
    state.bump_generation();
    let core = CoreManager::new(Arc::clone(&state));

    assert_eq!(
        resolve_active_exit_node_tag(&state, &core, None).await,
        "node-a"
    );
    assert_eq!(
        resolve_active_exit_node_tag(&state, &core, Some("node-fail")).await,
        "node-fail"
    );

    let res_a = get_exit_country(&state, &core, true, Some("node-a")).await;
    assert_eq!(res_a["ok"], true);
    assert_eq!(res_a["active_node"], "node-a");
    assert_eq!(res_a["country_code"], "NL");
    assert_eq!(res_a["ip"], "198.51.100.11");
    assert_eq!(res_a["cached"], false);

    let res_b = get_exit_country(&state, &core, true, Some("node-b")).await;
    assert_eq!(res_b["ok"], true);
    assert_eq!(res_b["active_node"], "node-b");
    assert_eq!(res_b["country_code"], "DE");
    assert_eq!(res_b["ip"], "203.0.113.22");
    assert_eq!(res_b["cached"], false);

    // Per-node cache must keep node-a intact after querying node-b.
    let res_a_cached = get_exit_country(&state, &core, false, Some("node-a")).await;
    assert_eq!(res_a_cached["ok"], true);
    assert_eq!(res_a_cached["active_node"], "node-a");
    assert_eq!(res_a_cached["country_code"], "NL");
    assert_eq!(res_a_cached["ip"], "198.51.100.11");
    assert_eq!(res_a_cached["cached"], true);

    // Explicit requested node failure must NOT fall back to curl via active section mixed proxy.
    let res_fail = get_exit_country(&state, &core, false, Some("node-fail")).await;
    assert_eq!(res_fail["ok"], false);
    assert_eq!(res_fail["country_code"], "");
    assert_eq!(res_fail["ip"], "");
    assert_eq!(res_fail["active_node"], "node-fail");
    assert_eq!(res_fail["error"], "probe failed for node-fail");
    assert_eq!(
        proxy_hits.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "curl fallback must not run when explicit requested_node fails"
    );

    clash_task.abort();
    proxy_task.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn platform_info_supports_entware_layout() {
    let storage = crate::platform::StorageInfo {
        kind: crate::platform::StorageKind::UsbExternal,
        fs_type: "ext4".to_string(),
        mount_point: "/opt".to_string(),
        device: "/dev/sda1".to_string(),
        is_posix: true,
    };
    let info = build_platform_info_from(
        crate::platform::PlatformKind::KeeneticEntware,
        crate::platform::FirewallKind::Iptables,
        &storage,
        true,
        "override",
        5353,
    );
    assert_eq!(info["platform"], "keenetic_entware");
    assert_eq!(info["display_name"], "Keenetic (Entware)");
    assert_eq!(info["is_entware"], true);
    assert_eq!(info["is_keenetic"], true);
    assert_eq!(info["firewall"], "iptables");
    assert_eq!(info["storage_kind"], "usb_external");
    assert_eq!(info["storage_fs"], "ext4");
    assert_eq!(info["storage_mount"], "/opt");
    assert_eq!(info["storage_posix"], true);
    assert_eq!(info["runtime_tmpfs_ok"], true);
    assert_eq!(info["entware_dns_mode"], "override");
    assert_eq!(info["entware_dns_port"], 5353);
}

#[test]
fn entware_dns_settings_and_bypass_before_match_all_order_persist_across_uci_sync() {
    let mut sections = Map::new();
    sections.insert(
        "settings".to_string(),
        json!({
            ".anonymous": false,
            ".type": "settings",
            ".name": "settings",
            ".index": 0,
            "entware_dns_mode": "override",
            "entware_dns_port": "1153"
        }),
    );
    sections.insert(
        "match_all_proxy".to_string(),
        json!({
            ".anonymous": false,
            ".type": "section",
            ".name": "match_all_proxy",
            ".index": 2,
            "enabled": "1",
            "action": "connection",
            "match_all": "1"
        }),
    );
    sections.insert(
        "bypass_ru".to_string(),
        json!({
            ".anonymous": false,
            ".type": "section",
            ".name": "bypass_ru",
            ".index": 1,
            "enabled": "1",
            "action": "bypass",
            "domain": ["example.ru"]
        }),
    );

    // Import into RouterStoreData + apply Entware DNS settings.
    let mut store = crate::store::RouterStoreData::default();
    let imported = store.import_from_json_sections(&sections);
    apply_entware_dns_from_json_sections(&sections, &mut store);
    assert!(imported >= 3);
    assert_eq!(store.settings.entware_dns_mode, "override");
    assert_eq!(store.settings.entware_dns_port, 1153);
    let ids: Vec<&str> = store.sections.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, vec!["bypass_ru", "match_all_proxy"]);

    // Round-trip back to JSON sections and UCI text: order must stay `bypass_ru` before `match_all_proxy`.
    let synced = crate::store::sync_store_to_json_sections(&store, Some(&Value::Object(sections)));
    let synced_map = synced.as_object().expect("synced object");
    assert!(
        synced_map["bypass_ru"][".index"].as_u64().unwrap()
            < synced_map["match_all_proxy"][".index"].as_u64().unwrap()
    );
    assert_eq!(synced_map["settings"]["entware_dns_mode"], "override");
    assert_eq!(synced_map["settings"]["entware_dns_port"], "1153");

    let uci_text = serialize_json_sections_to_uci(synced_map);
    let reparsed = crate::store::parse_uci_text_to_json_sections(&uci_text);
    let mut store2 = crate::store::RouterStoreData::default();
    store2.import_from_json_sections(&reparsed);
    apply_entware_dns_from_json_sections(&reparsed, &mut store2);
    let ids2: Vec<&str> = store2.sections.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids2, vec!["bypass_ru", "match_all_proxy"]);
    assert_eq!(store2.settings.entware_dns_mode, "override");
    assert_eq!(store2.settings.entware_dns_port, 1153);
}

#[tokio::test]
async fn trace_rules_json_dispatch_uses_two_mode_analyzer() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_trace_rules_two_mode_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create dir");
    let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
    {
        let mut d = state.data.write().await;
        d.sections = vec![crate::store::RoutingSection {
            id: "bypass_sec".to_string(),
            enabled: true,
            label: "Bypass".to_string(),
            action: "bypass".to_string(),
            connection_type: "bypass".to_string(),
            user_domains: vec!["example.ru".to_string()],
            ..Default::default()
        }];
    }
    let core = CoreManager::new(Arc::clone(&state));
    let payload = json!({
        "mode": "exact",
        "search": "sub.example.ru",
        "source_ip": "192.168.1.50"
    })
    .to_string();
    let (code, stdout, stderr) =
        execute_tachyon_cli(&["trace_rules".to_string(), payload], &state, &core).await;
    assert_eq!(code, 0, "stderr={stderr}");
    let parsed: Value = serde_json::from_str(stdout.trim()).expect("valid json");
    assert_eq!(parsed["ok"], true);
    assert_eq!(parsed["mode"], "exact");
    assert_eq!(parsed["winning_section"]["id"], "bypass_sec");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn virtual_sub_cache_and_sources_json_work_without_flash_writes() {
    let _test_uci_guard = test_uci_snapshot_lock().lock().await;
    let dir =
        std::env::temp_dir().join(format!("tachyon_virtual_sub_cache_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let state = AppState::load_or_create(dir.join("store.json")).unwrap();
    {
        let mut d = state.data.write().await;
        d.sections.clear();
        d.outbound_sources = vec![crate::store::OutboundSource {
            id: "sub_unassigned".to_string(),
            enabled: true,
            name: "Unassigned Sub".to_string(),
            source_type: "subscription".to_string(),
            subscription_urls: vec!["https://example.com/sub".to_string()],
            sub_title: "My Provider".to_string(),
            sub_upload_bytes: 1024,
            sub_download_bytes: 2048,
            sub_total_bytes: 10240,
            cached_nodes: vec![
                config_gen::parse_proxy_uri(
                    "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443#FI%20Node",
                    0,
                )
                .unwrap(),
            ],
            ..Default::default()
        }];
        sync_section_cache(&d);
    }

    let sources_path = crate::store::runtime_state_dir()
        .join("section-cache")
        .join("_sources.json");
    assert!(
        sources_path.is_file(),
        "_sources.json must exist at {sources_path:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn group_without_source_refs_preserves_enabled_sources_in_metadata() {
    use crate::store::{OutboundGroup, OutboundSource, RouterStoreData, RoutingSection};
    let store = RouterStoreData {
        outbound_sources: vec![
            OutboundSource {
                id: "sn".into(),
                enabled: true,
                ..Default::default()
            },
            OutboundSource {
                id: "PS".into(),
                enabled: true,
                ..Default::default()
            },
            OutboundSource {
                id: "disabled".into(),
                enabled: false,
                ..Default::default()
            },
        ],
        outbound_groups: vec![OutboundGroup {
            id: "all_sources".into(),
            enabled: true,
            ..Default::default()
        }],
        sections: vec![RoutingSection {
            id: "Main".into(),
            outbound_source_refs: vec!["sn".into()],
            outbound_group_refs: vec!["all_sources".into()],
            ..Default::default()
        }],
        ..Default::default()
    };
    let sources: Vec<_> = collect_section_sources_with_owner(&store, "Main")
        .into_iter()
        .map(|(_, src, _)| src.id.as_str())
        .collect();
    assert_eq!(sources, ["sn", "PS"]);
}

#[test]
fn collect_group_skips_disabled_and_supports_star_wildcard_in_section_refs() {
    use crate::store::{OutboundGroup, OutboundSource, RouterStoreData, RoutingSection};
    let store = RouterStoreData {
        outbound_sources: vec![
            OutboundSource {
                id: "s1".into(),
                enabled: true,
                ..Default::default()
            },
            OutboundSource {
                id: "s2".into(),
                enabled: true,
                ..Default::default()
            },
            OutboundSource {
                id: "s_off".into(),
                enabled: false,
                ..Default::default()
            },
        ],
        outbound_groups: vec![
            OutboundGroup {
                id: "grp_off".into(),
                enabled: false,
                source_refs: vec!["s1".into()],
                ..Default::default()
            },
            OutboundGroup {
                id: "grp_star".into(),
                enabled: true,
                source_refs: vec!["*".into()],
                ..Default::default()
            },
        ],
        sections: vec![
            RoutingSection {
                id: "SecDisabled".into(),
                outbound_group_refs: vec!["grp_off".into()],
                ..Default::default()
            },
            RoutingSection {
                id: "SecStar".into(),
                section_refs: vec!["grp_star".into()],
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let off_sources: Vec<_> = collect_section_sources_with_owner(&store, "SecDisabled")
        .into_iter()
        .map(|(_, src, _)| src.id.as_str())
        .collect();
    assert!(off_sources.is_empty(), "disabled group must emit nothing");

    let star_sources: Vec<_> = collect_section_sources_with_owner(&store, "SecStar")
        .into_iter()
        .map(|(_, src, _)| src.id.as_str())
        .collect();
    assert_eq!(star_sources, ["s1", "s2"]);
}

#[test]
fn section_metadata_respects_outbound_group_include_servers() {
    use crate::store::{
        OutboundGroup, OutboundSource, ParsedProxyNode, RouterStoreData, RoutingSection,
    };

    let store = RouterStoreData {
        outbound_sources: vec![OutboundSource {
            id: "sub_main".into(),
            name: "Main Sub".into(),
            source_type: "subscription".into(),
            enabled: true,
            cached_nodes: vec![
                ParsedProxyNode {
                    tag: "EU Node 1".into(),
                    raw_uri:
                        "vless://11111111-1111-1111-1111-111111111111@1.1.1.1:443#EU%20Node%201"
                            .into(),
                    ..Default::default()
                },
                ParsedProxyNode {
                    tag: "EU Node 2".into(),
                    raw_uri:
                        "vless://22222222-2222-2222-2222-222222222222@2.2.2.2:443#EU%20Node%202"
                            .into(),
                    ..Default::default()
                },
                ParsedProxyNode {
                    tag: "US Node 3".into(),
                    raw_uri:
                        "vless://33333333-3333-3333-3333-333333333333@3.3.3.3:443#US%20Node%203"
                            .into(),
                    ..Default::default()
                },
                ParsedProxyNode {
                    tag: "JP Node 4".into(),
                    raw_uri:
                        "vless://44444444-4444-4444-4444-444444444444@4.4.4.4:443#JP%20Node%204"
                            .into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
        outbound_groups: vec![OutboundGroup {
            id: "Ai_eu".into(),
            enabled: true,
            name: "Ai_eu".into(),
            source_refs: vec!["sub_main".into()],
            filter_mode: "include".into(),
            include_servers: vec!["EU Node 1".into(), "EU Node 2".into()],
            ..Default::default()
        }],
        sections: vec![RoutingSection {
            id: "Ai".into(),
            enabled: true,
            outbound_group_refs: vec!["Ai_eu".into()],
            ..Default::default()
        }],
        ..Default::default()
    };

    let meta = read_pure_rust_outbound_metadata(&store, "Ai");
    let names = meta
        .get("names")
        .and_then(Value::as_object)
        .expect("names map");
    assert_eq!(
        names.len(),
        2,
        "expected only 2 filtered servers, got {names:?}"
    );
    assert!(names.contains_key("EU Node 1"));
    assert!(names.contains_key("EU Node 2"));
    assert!(!names.contains_key("US Node 3"));
    assert!(!names.contains_key("JP Node 4"));
}

#[test]
fn masque_node_rename_persists_active_selected_tag_across_save_and_apply_sync() {
    const PRIV1: &str = "MHcCAQEEIOd1qcwKASKZvJb1uDMVnmaIysWqdGoALfrCSnbKcuDIoAoGCCqGSM49AwEHoUQDQgAE2GhRYmZqGqYy6FMv1Lm8GFLFFP3wiGLd81r8+JguIDITzOL293GUkdrLQdBAdu43GY89iH40I/Me72aCh8GKQw==";
    const PUB1: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE2GhRYmZqGqYy6FMv1Lm8GFLFFP3wiGLd81r8+JguIDITzOL293GUkdrLQdBAdu43GY89iH40I/Me72aCh8GKQw==";
    const PRIV2: &str = "MHcCAQEEIMNOrLCYlFD7TROC2drDrarmI6DnrLDCzqJJ7zYlIBGcoAoGCCqGSM49AwEHoUQDQgAEY2H4RoLQA0qtqxrrSYcx8OqFI6wpLm2ecrC/zRzftjh/tzMatJ3j8IcQ73OgGlz0/sxZIfAonBZ2FvKGDZwpxA==";
    const PUB2: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEY2H4RoLQA0qtqxrrSYcx8OqFI6wpLm2ecrC/zRzftjh/tzMatJ3j8IcQ73OgGlz0/sxZIfAonBZ2FvKGDZwpxA==";

    std::thread::Builder::new()
        .name("ubus-mq-rename-sync-test".to_string())
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(Box::pin(async move {
                let _test_uci_guard = test_uci_snapshot_lock().lock().await;
                let dir = std::env::temp_dir().join(format!(
                    "tachyon_mq_rename_sync_test_{}",
                    std::process::id()
                ));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).expect("create temp dir");
                let state = AppState::load_or_create(dir.join("tachyon.json")).expect("load state");
                let core = CoreManager::new(Arc::clone(&state));

                let mk_entry = |name: &str, ip: &str, port: u16, priv_k: &str, pub_k: &str| {
                    json!({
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

                {
                    let mut d = state.data.write().await;
                    d.outbound_sources.retain(|s| s.id != "src_mq");
                    d.outbound_sources.push(crate::store::OutboundSource {
                        id: "src_mq".to_string(),
                        enabled: true,
                        name: "MASQUE".to_string(),
                        source_type: "masque".to_string(),
                        masque_configs: vec![
                            mk_entry("SingleScalar", "162.159.198.10", 443, PRIV1, PUB1),
                            mk_entry("warp-FRA", "162.159.198.2", 2408, PRIV2, PUB2),
                        ],
                        ..Default::default()
                    });
                    if let Some(sec) = d.sections.iter_mut().find(|s| s.id == "Main") {
                        sec.enabled = true;
                        sec.action = "proxy".to_string();
                        sec.outbound_source_refs = vec!["src_mq".to_string()];
                        sec.active_selected_tag = "SingleScalar".to_string();
                    } else {
                        d.sections.push(crate::store::RoutingSection {
                            id: "Main".to_string(),
                            enabled: true,
                            action: "proxy".to_string(),
                            outbound_source_refs: vec!["src_mq".to_string()],
                            active_selected_tag: "SingleScalar".to_string(),
                            ..Default::default()
                        });
                    }
                }
                state.save().await.expect("save initial store");

                {
                    let d = state.data.read().await.clone();
                    set_json_sections_snapshot(Map::new());
                    sync_from_store_to_json_and_cache(&d);
                }
                assert_eq!(
                    get_json_sections_snapshot()["Main"]["active_selected_tag"],
                    "SingleScalar"
                );

                // Simulate Outbounds UCI save renaming SingleScalar -> Edge-AMS-Renamed (and changing port)
                // while Main.active_selected_tag in json_sections_store still holds "SingleScalar".
                if let Ok(mut store) = json_sections_store().write()
                    && let Some(src_obj) = store.get_mut("src_mq").and_then(Value::as_object_mut)
                {
                    src_obj.insert(
                        "masque_configs".to_string(),
                        json!([
                            mk_entry("Edge-AMS-Renamed", "162.159.198.10", 4444, PRIV1, PUB1),
                            mk_entry("warp-FRA", "162.159.198.2", 2408, PRIV2, PUB2),
                        ]),
                    );
                    persist_json_sections(&store);
                }

                // 1. First sync (uci.save batch): reconciles rename and writes back to json_sections_store.
                sync_uci_to_rust_store_inner(&state, &core, false, false)
                    .await
                    .expect("save sync");
                // 2. Second sync (apply_unchecked): must NOT revert to stale "SingleScalar".
                sync_uci_to_rust_store_inner(&state, &core, false, false)
                    .await
                    .expect("apply sync");

                {
                    let d = state.data.read().await;
                    let sec = d.sections.iter().find(|s| s.id == "Main").expect("Main");
                    assert_eq!(sec.active_selected_tag, "Edge-AMS-Renamed");
                }
                assert_eq!(
                    get_json_sections_snapshot()["Main"]["active_selected_tag"],
                    "Edge-AMS-Renamed"
                );
                let _ = std::fs::remove_dir_all(&dir);
            }));
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn exit_country_parses_clash_exit_json_and_prefers_section_mixed() {
    let clash_payload = json!({
        "outbound": "UK-Node-1",
        "ipv4": { "address": "185.199.108.153", "country": "gb" },
        "ipv6": { "error": "Timeout" }
    });
    assert_eq!(
        parse_clash_exit_probe_json(&clash_payload),
        Some(("185.199.108.153".to_string(), "GB".to_string()))
    );

    let fallback_v6 = json!({
        "ipv4": { "error": "network unreachable" },
        "ipv6": { "address": "2001:db8::1", "country": "DE" }
    });
    assert_eq!(
        parse_clash_exit_probe_json(&fallback_v6),
        Some(("2001:db8::1".to_string(), "DE".to_string()))
    );

    let store = crate::store::RouterStoreData {
        sections: vec![crate::store::RoutingSection {
            id: "fallback".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "vless".to_string(),
            active_selected_tag: "UK-Node-1".to_string(),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert_eq!(
        resolve_primary_exit_section_id(&store, Some("sel-fallback")),
        "fallback"
    );
    assert_eq!(
        resolve_primary_exit_section_id(&store, Some("UK-Node-1")),
        "fallback"
    );

    let store_636 = crate::store::RouterStoreData {
        sections: vec![
            crate::store::RoutingSection {
                id: "Hosts".to_string(),
                enabled: true,
                action: "hosts".to_string(),
                connection_type: "hosts".to_string(),
                ..Default::default()
            },
            crate::store::RoutingSection {
                id: "Desync".to_string(),
                enabled: true,
                action: "desync".to_string(),
                connection_type: "desync".to_string(),
                ..Default::default()
            },
            crate::store::RoutingSection {
                id: "VPN_Dead".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "vless".to_string(),
                ..Default::default()
            },
            crate::store::RoutingSection {
                id: "VPN_Live".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "vless".to_string(),
                active_selected_tag: "NL-Node-1".to_string(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let proxies_636_val = json!({
        "sel-VPN_Live": { "type": "Selector", "now": "NL-Node-1" },
        "NL-Node-1": { "type": "VLESS" }
    });
    let proxies_636 = proxies_636_val.as_object().expect("proxies object");
    assert_eq!(
        resolve_primary_exit_section_id(&store_636, None),
        "VPN_Dead"
    );
    assert_eq!(
        resolve_primary_exit_section_id_with_proxies(&store_636, Some(proxies_636), None),
        "VPN_Live"
    );
    assert_eq!(
        resolve_active_exit_node_tag_from_proxies(&store_636, Some(proxies_636), None),
        "NL-Node-1"
    );
    assert_eq!(
        resolve_active_exit_node_tag_from_proxies(
            &store_636,
            Some(proxies_636),
            Some("sel-Custom")
        ),
        "sel-Custom"
    );

    let simple_order = crate::store::RouterStoreData {
        sections: vec![
            crate::store::RoutingSection {
                id: "Hosts".to_string(),
                enabled: true,
                connection_type: "hosts".to_string(),
                ..Default::default()
            },
            crate::store::RoutingSection {
                id: "Desync".to_string(),
                enabled: true,
                connection_type: "desync".to_string(),
                ..Default::default()
            },
            crate::store::RoutingSection {
                id: "VPN".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "vless".to_string(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let simple_proxies_val = json!({
        "sel-VPN": { "type": "Selector", "now": "DE-Node-1" },
        "DE-Node-1": { "type": "VLESS" }
    });
    let simple_proxies = simple_proxies_val.as_object().expect("simple proxies");
    assert_eq!(
        resolve_active_exit_node_tag_from_proxies(&simple_order, Some(simple_proxies), None),
        "DE-Node-1"
    );

    let cfg_with_service_only = json!({
            "inbounds": [
                { "type": "mixed", "tag": "service-mixed-in", "listen": "127.0.0.1", "listen_port": 4534 }
            ]
        })
        .to_string();
    assert_eq!(
        resolve_section_mixed_proxy_url_from_raw(&store, Some(&cfg_with_service_only), "fallback"),
        None
    );

    let cfg_with_section_mixed = json!({
            "inbounds": [
                { "type": "mixed", "tag": "service-mixed-in", "listen": "127.0.0.1", "listen_port": 4534 },
                { "type": "mixed", "tag": "mixed-sec-fallback", "listen": "0.0.0.0", "listen_port": 1088 }
            ]
        })
        .to_string();
    assert_eq!(
        resolve_section_mixed_proxy_url_from_raw(&store, Some(&cfg_with_section_mixed), "fallback"),
        Some("http://127.0.0.1:1088".to_string())
    );
}

#[tokio::test]
async fn test_metadata_cache_hits_and_invalidates_on_store_generation_bump() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_meta_cache_test_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
    {
        let mut d = state.data.write().await;
        d.outbound_sources.push(crate::store::OutboundSource {
            id: "sub_cached".to_string(),
            name: "CachedSub".to_string(),
            source_type: "subscription".to_string(),
            enabled: true,
            subscription_urls: vec!["https://example.com/sub".to_string()],
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@198.51.100.10:443#DE-1".to_string(),
            ],
            ..Default::default()
        });
        if let Some(sec) = d.sections.first_mut() {
            sec.outbound_source_refs.push("sub_cached".to_string());
        }
    }
    state.bump_generation();

    let before = METADATA_CACHE_REBUILDS.load(std::sync::atomic::Ordering::Relaxed);
    let out1 = get_outbound_metadata_cached_json(&state, "all").await;
    let out2 = get_outbound_metadata_cached_json(&state, "all").await;
    assert_eq!(out1, out2);
    assert!(out1.contains("DE-1"));
    let sub1 = get_subscription_metadata_cached_json(&state, "all").await;
    let sub2 = get_subscription_metadata_cached_json(&state, "all").await;
    assert_eq!(sub1, sub2);
    assert!(sub1.contains("CachedSub"));
    let after_hits = METADATA_CACHE_REBUILDS.load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(after_hits - before, 2, "repeated calls must hit cache");

    {
        let mut d = state.data.write().await;
        if let Some(src) = d.outbound_sources.iter_mut().find(|s| s.id == "sub_cached") {
            src.name = "UpdatedSub".to_string();
        }
    }
    state.bump_generation();
    let sub3 = get_subscription_metadata_cached_json(&state, "all").await;
    assert!(sub3.contains("UpdatedSub"));
    let after_bump = METADATA_CACHE_REBUILDS.load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(after_bump - after_hits, 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_get_proxies_ttl_cache_avoids_redundant_clash_requests_and_invalidates() {
    let _uci_guard = test_uci_snapshot_lock().lock().await;
    let _clash_guard = CoreManager::test_clash_cred_lock().lock().await;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock clash");
    let port = listener.local_addr().unwrap().port();
    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let hits_req = Arc::clone(&hits_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let _ = sock.read(&mut buf).await;
                let n = hits_req.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                let body = format!(
                    "{{\"proxies\":{{\"sel-Main\":{{\"type\":\"Selector\",\"now\":\"Node{n}\",\"all\":[\"Node1\",\"Node2\"]}}}}}}"
                );
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });

    let dir = std::env::temp_dir().join(format!(
        "tachyon_proxies_ttl_test_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let cfg_file = dir.join("core-cfg.json");
    std::fs::write(
        &cfg_file,
        json!({
            "experimental": {
                "clash_api": {
                    "external_controller": format!("127.0.0.1:{port}"),
                    "secret": ""
                }
            }
        })
        .to_string(),
    )
    .expect("write cfg");
    let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
    {
        let mut d = state.data.write().await;
        d.settings.clash_api_addr = format!("127.0.0.1:{port}");
        d.settings.clash_api_secret.clear();
        d.settings.core_config_path = cfg_file.to_string_lossy().to_string();
    }
    let core = CoreManager::new(Arc::clone(&state));
    CoreManager::invalidate_clash_cred_cache();

    let res1 = handle_pure_rust_clash_api(&["get_proxies".to_string()], &state, &core)
        .await
        .expect("first get_proxies");
    let res2 = handle_pure_rust_clash_api(&["get_proxies".to_string()], &state, &core)
        .await
        .expect("second get_proxies");
    assert_eq!(res1.1, res2.1);
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);

    invalidate_clash_proxies_mem_cache();
    let res3 = handle_pure_rust_clash_api(&["get_proxies".to_string()], &state, &core)
        .await
        .expect("third get_proxies after invalidation");
    assert!(res3.1.contains("Node2"));
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 2);

    srv.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_metadata_preserves_duplicate_sub_nodes_marks_internal_hidden_and_counts_stability() {
    let mut store = crate::store::RouterStoreData::default();
    store.sections.push(RoutingSection {
        id: "Main".to_string(),
        enabled: true,
        connection_type: "proxy".to_string(),
        action: "connection".to_string(),
        outbound_source_refs: vec![
            "sub_one".to_string(),
            "sub_two".to_string(),
            "sub_three".to_string(),
        ],
        ..Default::default()
    });
    let make_src = |id: &str, with_tier: bool| OutboundSource {
        id: id.to_string(),
        name: id.to_string(),
        source_type: "subscription".to_string(),
        enabled: true,
        include_urltest_groups: true,
        hide_urltest_group_outbounds: true,
        cached_nodes: {
            let mut v = vec![crate::store::ParsedProxyNode {
                tag: "🇪🇪 Эстония".to_string(),
                protocol: "vless".to_string(),
                server: format!("{id}.example.net"),
                server_port: 443,
                country: "EE".to_string(),
                raw_uri: format!(
                    "vless://11111111-1111-1111-1111-111111111111@{id}.example.net:443#EE"
                ),
                outbound_json: json!({
                    "type": "vless",
                    "tag": "🇪🇪 Эстония",
                    "server": format!("{id}.example.net"),
                    "server_port": 443
                }),
            }];
            if with_tier {
                v.push(crate::store::ParsedProxyNode {
                    tag: "tier0-1".to_string(),
                    protocol: "vless".to_string(),
                    server: format!("{id}-t0.example.net"),
                    server_port: 443,
                    country: String::new(),
                    raw_uri: "json:hidden".to_string(),
                    outbound_json: json!({
                        "type": "vless",
                        "tag": "tier0-1",
                        "server": format!("{id}-t0.example.net"),
                        "server_port": 443,
                        "__tachyon_hidden": true
                    }),
                });
                v.push(crate::store::ParsedProxyNode {
                    tag: "Авто".to_string(),
                    protocol: "urltest".to_string(),
                    server: String::new(),
                    server_port: 0,
                    country: String::new(),
                    raw_uri: "json:urltest|Авто".to_string(),
                    outbound_json: json!({
                        "type": "urltest",
                        "tag": "Авто",
                        "outbounds": ["tier0-1"]
                    }),
                });
            }
            v
        },
        ..Default::default()
    };

    store.outbound_sources = vec![
        make_src("sub_one", false),
        make_src("sub_two", true),
        make_src("sub_three", false),
    ];

    let (meta1, links1, hidden1) = build_outbound_metadata_and_links(&store, "Main", true);
    let names1 = meta1["names"].as_object().unwrap();
    assert!(names1.contains_key("🇪🇪 Эстония"));
    assert!(names1.contains_key("🇪🇪 Эстония-1"));
    assert!(names1.contains_key("🇪🇪 Эстония-2"));
    assert_eq!(meta1["sources"]["🇪🇪 Эстония"], json!("sub:1"));
    assert_eq!(meta1["sources"]["🇪🇪 Эстония-1"], json!("sub:2"));
    assert_eq!(meta1["sources"]["🇪🇪 Эстония-2"], json!("sub:3"));
    assert!(links1.contains_key("🇪🇪 Эстония-2"));
    assert_eq!(meta1["internal_hidden"]["tier0-1"], json!(true));
    assert_eq!(hidden1.get("tier0-1"), Some(&json!(true)));
    assert!(meta1["internal_hidden"].get("Авто").is_none());

    store.sections[0].outbound_source_refs.reverse();
    let (meta2, _, _) = build_outbound_metadata_and_links(&store, "Main", false);
    let ee_count = meta2["names"]
        .as_object()
        .unwrap()
        .keys()
        .filter(|k| k.starts_with("🇪🇪 Эстония"))
        .count();
    assert_eq!(ee_count, 3);

    let events = vec![
        crate::store::EventRecord {
            timestamp: 1,
            seq: 1,
            level: "warn".into(),
            subsystem: "watchdog".into(),
            message: "Watchdog action executed: L2_core_restart".into(),
        },
        crate::store::EventRecord {
            timestamp: 2,
            seq: 2,
            level: "warn".into(),
            subsystem: "watchdog".into(),
            message: "WAN unreachable: suppressing core/DNS restart escalations".into(),
        },
        crate::store::EventRecord {
            timestamp: 3,
            seq: 3,
            level: "warn".into(),
            subsystem: "watchdog".into(),
            message: "Watchdog action executed: L1_dns_failover".into(),
        },
        crate::store::EventRecord {
            timestamp: 4,
            seq: 4,
            level: "error".into(),
            subsystem: "core_mgr".into(),
            message: "tachyon-core exited unexpectedly".into(),
        },
        crate::store::EventRecord {
            timestamp: 5,
            seq: 5,
            level: "warn".into(),
            subsystem: "watchdog".into(),
            message: "Watchdog action executed: L4_lkg_rollback".into(),
        },
    ];
    assert_eq!(compute_stability_event_counters(&events), (3, 1, 1, 1, 1));
}

#[tokio::test]
async fn test_resolve_and_extract_ruleset_uses_local_cached_trs_for_github_url() {
    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "tachyon_ruleset_extract_local_{}_{uniq}",
        std::process::id()
    ));
    let rulesets_dir = dir.join("rulesets");
    std::fs::create_dir_all(&rulesets_dir).unwrap();
    let trs_path = rulesets_dir.join("ru_whitelist.trs");
    std::fs::write(
        &trs_path,
        b"TSRS\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00",
    )
    .unwrap();
    let community_block = rulesets_dir.join("community-block.trs");
    std::fs::write(
        &community_block,
        b"TSRS\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00",
    )
    .unwrap();

    let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
    {
        let mut d = state.data.write().await;
        d.settings.rulesets_dir = rulesets_dir.to_string_lossy().into_owned();
        d.settings.lite_mode = false;
    }
    let core = CoreManager::new(Arc::clone(&state));
    let url = "https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon/ru_whitelist.trs";
    let resolved = resolve_and_extract_ruleset(url, &core)
        .await
        .expect("must resolve local cached ru_whitelist.trs without hitting network");
    assert_eq!(PathBuf::from(resolved), trs_path);

    let block_url =
        "https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon/block.trs";
    let resolved_block = resolve_and_extract_ruleset(block_url, &core)
        .await
        .expect("must resolve community-block.trs for block.trs URL");
    assert_eq!(PathBuf::from(resolved_block), community_block);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_resolve_lists_download_proxy_url_prefers_dedicated_inbound_and_falls_back() {
    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "tachyon_lists_proxy_url_{}_{uniq}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg_file = dir.join("core-cfg.json");
    std::fs::write(
            &cfg_file,
            json!({
                "inbounds": [
                    { "type": "mixed", "tag": "service-mixed-in", "listen": "127.0.0.1", "listen_port": 4534 },
                    { "type": "mixed", "tag": "download-lists-mixed-in", "listen": "127.0.0.1", "listen_port": 4535 }
                ]
            })
            .to_string(),
        )
        .unwrap();

    let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
    {
        let mut d = state.data.write().await;
        d.settings.core_config_path = cfg_file.to_string_lossy().into_owned();
        d.settings.download_lists_via_proxy = true;
        d.settings.download_lists_via_proxy_section = "vpn".to_string();
    }
    {
        let d = state.data.read().await;
        assert_eq!(
            CoreManager::resolve_lists_download_proxy_url(&state, &d).as_deref(),
            Some("http://127.0.0.1:4535")
        );
    }
    {
        let mut d = state.data.write().await;
        d.settings.download_lists_via_proxy = false;
    }
    {
        let d = state.data.read().await;
        assert_eq!(
            CoreManager::resolve_lists_download_proxy_url(&state, &d),
            None
        );
        assert_eq!(
            CoreManager::resolve_fallback_local_proxy_url(&state, &d).as_deref(),
            Some("http://127.0.0.1:4535")
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "current_thread")]
async fn test_get_tachyon_core_status_canonical_lock_order_no_deadlock() {
    let dir = std::env::temp_dir().join(format!("tachyon-bug001-{}", std::process::id()));
    let state = Arc::new(AppState {
        path: dir.join("tachyon.json"),
        lkg_path: dir.join("tachyon.known_good.json"),
        data: tokio::sync::RwLock::new(crate::store::RouterStoreData::factory_defaults()),
        live: tokio::sync::RwLock::new(crate::store::LiveTelemetry::default()),
        sessions: tokio::sync::RwLock::new(std::collections::HashMap::new()),
        session_users: tokio::sync::RwLock::new(std::collections::HashMap::new()),
        local_ipc_token: "test-ipc-token".to_string(),
        dirty: std::sync::atomic::AtomicBool::new(false),
        last_telemetry_access_ts: crate::store::PortableAtomicU64::new(0),
        last_disk_mtime_ns: crate::store::PortableAtomicU64::new(0),
        last_disk_fingerprint: std::sync::RwLock::new(None),
        last_disk_sha256: std::sync::RwLock::new(String::new()),
        store_generation: crate::store::PortableAtomicU64::new(1),
        #[cfg(test)]
        ui_dir_override: std::sync::RwLock::new(None),
    });
    let core = CoreManager::new(Arc::clone(&state));

    // Hold canonical first lock (`data.write`) while `get_tachyon_core_status` starts
    let data_write = state.data.write().await;
    let st_task = Arc::clone(&state);
    let core_task = Arc::clone(&core);
    let cli_fut = tokio::spawn(async move {
        execute_tachyon_cli(
            &["get_tachyon_core_status".to_string()],
            &st_task,
            &core_task,
        )
        .await
    });

    // Let `get_tachyon_core_status` reach its first lock acquisition
    tokio::task::yield_now().await;

    // Canonical second lock (`live.write`): deadlocks if `get_tachyon_core_status` holds `live.read` before `data.read`
    let live_write = tokio::time::timeout(Duration::from_millis(250), state.live.write())
        .await
        .expect("BUG-001 AB-BA deadlock: get_tachyon_core_status acquired live before data");
    drop(live_write);
    drop(data_write);

    let (code, out, _) = tokio::time::timeout(Duration::from_millis(500), cli_fut)
        .await
        .expect("get_tachyon_core_status timed out after releasing locks")
        .unwrap();
    assert_eq!(code, 0);
    let v: Value = serde_json::from_str(&out).unwrap();
    assert!(v.get("lite_mode").is_some());
}

#[tokio::test]
async fn test_build_status_json_preserves_status_snapshot_fields() {
    let state = Arc::new(AppState {
        path: std::env::temp_dir().join(format!("tachyon-status-{}", std::process::id())),
        lkg_path: std::env::temp_dir().join(format!("tachyon-status-lkg-{}", std::process::id())),
        data: tokio::sync::RwLock::new(crate::store::RouterStoreData::default()),
        live: tokio::sync::RwLock::new(crate::store::LiveTelemetry::default()),
        sessions: tokio::sync::RwLock::new(std::collections::HashMap::new()),
        session_users: tokio::sync::RwLock::new(std::collections::HashMap::new()),
        local_ipc_token: "test-ipc-token".to_string(),
        dirty: std::sync::atomic::AtomicBool::new(false),
        last_telemetry_access_ts: crate::store::PortableAtomicU64::new(0),
        last_disk_mtime_ns: crate::store::PortableAtomicU64::new(0),
        last_disk_fingerprint: std::sync::RwLock::new(None),
        last_disk_sha256: std::sync::RwLock::new(String::new()),
        store_generation: crate::store::PortableAtomicU64::new(1),
        #[cfg(test)]
        ui_dir_override: std::sync::RwLock::new(None),
    });
    {
        let mut live = state.live.write().await;
        live.core_running = true;
        live.core_version = "0.6.9-test".to_string();
        live.core_edition = "full".to_string();
    }
    {
        let mut data = state.data.write().await;
        data.settings.lite_mode = true;
    }

    let status = build_status_json(&state).await;
    assert_eq!(status["running"], 1);
    assert_eq!(status["status"], "running & enabled");
    assert_eq!(status["engine_version"], "0.6.9-test");
    assert_eq!(status["core_edition"], "full");
    assert_eq!(status["lite_mode"], 1);
}

#[tokio::test]
async fn test_engine_status_preserves_status_fields() {
    let state = Arc::new(AppState {
        path: std::env::temp_dir().join(format!("tachyon-engine-status-{}", std::process::id())),
        lkg_path: std::env::temp_dir()
            .join(format!("tachyon-engine-status-lkg-{}", std::process::id())),
        data: tokio::sync::RwLock::new(crate::store::RouterStoreData::default()),
        live: tokio::sync::RwLock::new(crate::store::LiveTelemetry::default()),
        sessions: tokio::sync::RwLock::new(std::collections::HashMap::new()),
        session_users: tokio::sync::RwLock::new(std::collections::HashMap::new()),
        local_ipc_token: "test-engine-status-token".to_string(),
        dirty: std::sync::atomic::AtomicBool::new(false),
        last_telemetry_access_ts: crate::store::PortableAtomicU64::new(0),
        last_disk_mtime_ns: crate::store::PortableAtomicU64::new(0),
        last_disk_fingerprint: std::sync::RwLock::new(None),
        last_disk_sha256: std::sync::RwLock::new(String::new()),
        store_generation: crate::store::PortableAtomicU64::new(1),
        #[cfg(test)]
        ui_dir_override: std::sync::RwLock::new(None),
    });
    {
        let mut data = state.data.write().await;
        data.sections.clear();
        data.outbound_sources.clear();
        data.conditions.clear();
        data.balancers.clear();
    }
    {
        let mut live = state.live.write().await;
        live.core_running = true;
        live.core_pid = Some(4321);
        live.core_version = "0.6.9-test".to_string();
        live.core_uptime_secs = 123;
        live.config_drift = true;
        live.desired_config_digest = "desired-test".to_string();
        live.applied_config_digest = "applied-test".to_string();
        live.safe_minimal_active = true;
        live.recent_logs
            .push("not part of engine status".to_string());
    }

    let status = handle_engine_status(&state).await;
    assert!(status["success"].as_bool().unwrap_or(false));
    assert_eq!(status["engine"], "tachyon-core");
    assert!(status["running"].as_bool().unwrap_or(false));
    assert_eq!(status["pid"], 4321);
    assert_eq!(status["version"], "0.6.9-test");
    assert_eq!(status["uptime_seconds"], 123);
    assert!(status["config_drift"].as_bool().unwrap_or(false));
    assert_eq!(status["desired_config_digest"], "desired-test");
    assert_eq!(status["applied_config_digest"], "applied-test");
    assert!(status["safe_minimal_active"].as_bool().unwrap_or(false));
    assert_eq!(status["sections"], 0);
    assert_eq!(status["outbounds"], 0);
    assert_eq!(status["conditions"], 0);
    assert_eq!(status["balancers"], 0);
}

#[test]
fn test_resolve_telemetry_tags_batch_and_aggregation_helpers() {
    let store = crate::store::RouterStoreData {
        balancers: vec![crate::store::BalancerConfig {
            id: "bal_00".to_string(),
            enabled: true,
            name: "FastBal".to_string(),
            balancer_type: "urltest".to_string(),
            mode: "least_test".to_string(),
            ..Default::default()
        }],
        sections: vec![crate::store::RoutingSection {
            id: "sec_000".to_string(),
            enabled: true,
            label: "MainSec".to_string(),
            connection_type: "proxy".to_string(),
            action: "proxy".to_string(),
            balancer_refs: vec!["bal_00".to_string()],
            ..Default::default()
        }],
        ..Default::default()
    };
    let display_map = build_telemetry_tag_display_map(&store);

    // Varied tag distributions: skewed (hot repeat), uniform mixed, and all-unique
    let skewed: Vec<String> = (0..120)
        .map(|i| {
            if i % 10 == 0 {
                format!("bal-sec_000-bal_{i:02}")
            } else {
                "sel-sec_000".to_string()
            }
        })
        .collect();
    let uniform: Vec<String> = [
        "sel-sec_000",
        "bal-sec_000-bal_00",
        "awgconf-src_rtest-1",
        "direct-out",
    ]
    .iter()
    .cycle()
    .take(80)
    .map(|s| (*s).to_string())
    .collect();
    let all_unique: Vec<String> = (0..50).map(|i| format!("awgconf-src_u-{i}")).collect();

    for batch_tags in [skewed, uniform, all_unique] {
        let batch = resolve_telemetry_tags_batch(&batch_tags, &display_map, &store);
        let direct: Vec<String> = batch_tags
            .iter()
            .map(|t| resolve_telemetry_tag_display_name(t, &display_map, &store))
            .collect();
        assert_eq!(batch, direct);
    }

    let dev_json = json!({
        "summary": { "upload_bps": 100, "download_bps": 200, "active_connections": 2 },
        "devices": [{ "history": [[10, 20], [30, 40]] }]
    });
    let dev_stats = aggregate_device_traffic_and_history(Some(&dev_json));
    assert_eq!(dev_stats.upload_bps, 100);
    assert_eq!(dev_stats.history_points.len(), 60);
    assert_eq!(dev_stats.history_points[59], json!([30, 40]));

    let conn_json = json!({
        "connections": [
            {"upload": 10, "download": 20, "chains": ["sel-sec_000"], "metadata": {"network": "tcp", "destinationPort": "443"}},
            {"upload": 5, "download": 15, "chains": ["bal-sec_000-bal_00"], "metadata": {"network": "udp", "destinationPort": "443"}}
        ]
    });
    let flight_json = json!({
        "count": 1,
        "entries": [{
            "id": 1,
            "timestamp_ms": 1700000000000u64,
            "network": "tcp",
            "inbound": "tproxy-in",
            "source": "192.168.1.10",
            "host": "example.com",
            "destination": "198.51.100.1:443",
            "outbound": "sel-sec_000",
            "rule": format!("{}бвг", "a".repeat(68)),
            "upload": 1,
            "download": 2,
            "duration_ms": 10,
            "status": "ok"
        }]
    });
    let mut cache = std::collections::HashMap::new();
    let cf = aggregate_connection_and_flight_stats(
        Some(&conn_json),
        Some(&flight_json),
        dev_stats.active_connections,
        &display_map,
        &store,
        &mut cache,
    );
    assert_eq!(cf.tcp_count, 1);
    assert_eq!(cf.quic_count, 1);
    assert_eq!(cf.outbounds_json.len(), 2);
    assert_eq!(
        cf.flight_entries[0]["rule"].as_str(),
        Some(format!("{}...", "a".repeat(68)).as_str())
    );
}

#[tokio::test(flavor = "current_thread")]
async fn test_build_pure_rust_ui_state_schema_and_blocking_offload() {
    let tmp = std::env::temp_dir().join(format!("tachyon_ui_state_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let state = crate::store::AppState::load_or_create(tmp.join("tachyon.json")).unwrap();
    {
        let mut d = state.data.write().await;
        d.settings.lite_mode = true;
        d.settings.lang = "ru".into();
    }
    {
        let mut live = state.live.write().await;
        live.core_running = true;
        live.core_pid = Some(12345);
        live.core_version = "0.6.9".into();
        live.dns_healthy = true;
    }

    let ui = build_pure_rust_ui_state(&state).await;
    assert_eq!(ui["active_engine"], "tachyon-core");
    assert_eq!(ui["service"]["tachyon"]["running"], 1);
    assert_eq!(ui["service"]["tachyon"]["lite_mode"], 1);
    assert_eq!(ui["service"]["tachyon"]["dns_configured"], 1);
    assert_eq!(ui["service"]["tachyon_core"]["pid"], 12345);
    assert_eq!(ui["service"]["tachyon_core"], ui["service"]["sing_box"]);
    assert_eq!(ui["capabilities"]["luci_lang"], "ru");
    assert!(ui["ui_prefs"].is_object());
    assert!(ui["actions"]["component"].is_array());
    assert!(ui["actions"]["subscription"].is_array());

    let direct_caps = {
        let d = state.data.read().await;
        build_capabilities_json(&d, ui["ui_prefs"].clone())
    };
    assert_eq!(ui["capabilities"], direct_caps);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn ui_prefs_file_persistence_preserves_dashboard_layout_and_section_types() {
    let tmp = std::env::temp_dir().join(format!(
        "tachyon_ui_prefs_disk_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&tmp).unwrap();
    let prefs_path = tmp.join("ui-prefs.json");
    assert!(read_ui_prefs_from_path(&prefs_path).is_none());

    let payload = json!({
        "ui_mode": "advanced",
        "dashboard_layout": {
            "preset": "custom",
            "sectionTypes": { "direct": true, "dns": true, "reject": true },
            "widgets": [{ "id": "traffic_chart", "enabled": false }]
        }
    });
    write_ui_prefs_to_path(&prefs_path, &payload);
    let reloaded = read_ui_prefs_from_path(&prefs_path).expect("persisted ui-prefs.json");
    assert_eq!(reloaded["dashboard_layout"]["preset"], json!("custom"));
    assert_eq!(
        reloaded["dashboard_layout"]["sectionTypes"]["direct"],
        json!(true)
    );
    assert_eq!(
        reloaded["dashboard_layout"]["widgets"][0]["enabled"],
        json!(false)
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test(flavor = "current_thread")]
async fn test_build_pure_rust_ui_state_concurrent_snapshot_consistency() {
    let tmp = std::env::temp_dir().join(format!("tachyon_ui_conc_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let state = crate::store::AppState::load_or_create(tmp.join("tachyon.json")).unwrap();

    let st_writer = Arc::clone(&state);
    let writer = tokio::spawn(async move {
        for round in 0..40u32 {
            let active = round % 2 == 0;
            {
                let mut d = st_writer.data.write().await;
                let mut live = st_writer.live.write().await;
                d.settings.lite_mode = active;
                d.settings.enable_watchdog = active;
                live.core_running = active;
                live.dns_healthy = active;
                live.core_pid = active.then_some(10_000 + round);
            }
            tokio::task::yield_now().await;
        }
    });

    let mut reader_futs = Vec::new();
    for _ in 0..8 {
        let st_reader = Arc::clone(&state);
        reader_futs.push(tokio::spawn(async move {
            for _ in 0..10 {
                let ui = build_pure_rust_ui_state(&st_reader).await;
                let running = ui["service"]["tachyon"]["running"].as_i64().unwrap_or(-1);
                let wd = ui["service"]["watchdog"]["running"].as_i64().unwrap_or(-1);
                let lite = ui["service"]["tachyon"]["lite_mode"].as_i64().unwrap_or(-1);
                let core_running = ui["service"]["tachyon_core"]["running"]
                    .as_i64()
                    .unwrap_or(-1);
                assert_eq!(running, wd);
                assert_eq!(running, lite);
                assert_eq!(running, core_running);
            }
        }));
    }

    writer.await.unwrap();
    for rf in reader_futs {
        rf.await.unwrap();
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_sync_section_cache_with_prepared_matches_individual_builders() {
    let store = crate::store::RouterStoreData {
            outbound_sources: vec![crate::store::OutboundSource {
                id: "sub_prep".to_string(),
                enabled: true,
                name: "Prep Sub".to_string(),
                source_type: "subscription".to_string(),
                subscription_urls: vec!["https://example.invalid/prep.txt".to_string()],
                cached_nodes: vec![crate::store::ParsedProxyNode {
                    tag: "DE-Sub1".to_string(),
                    protocol: "vless".to_string(),
                    server: "203.0.113.50".to_string(),
                    server_port: 443,
                    country: "DE".to_string(),
                    raw_uri: "vless://11111111-2222-4333-8444-555555555555@203.0.113.50:443?encryption=none#DE-Sub1".to_string(),
                    outbound_json: json!({"type":"vless","tag":"DE-Sub1","server":"203.0.113.50","server_port":443,"uuid":"11111111-2222-4333-8444-555555555555"}),
                }],
                ..Default::default()
            }],
            balancers: vec![crate::store::BalancerConfig {
                id: "bal_p".to_string(),
                enabled: true,
                name: "BalP".to_string(),
                balancer_type: "urltest".to_string(),
                mode: "least_test".to_string(),
                ..Default::default()
            }],
            sections: vec![crate::store::RoutingSection {
                id: "MainPrep".to_string(),
                enabled: true,
                label: "MainPrep".to_string(),
                connection_type: "proxy".to_string(),
                action: "proxy".to_string(),
                outbound_source_refs: vec!["sub_prep".to_string()],
                balancer_refs: vec!["bal_p".to_string()],
                ..Default::default()
            }],
            ..Default::default()
        };

    let prepared = crate::config_gen::PreparedSources::build(&store);
    assert_eq!(
        build_outbound_metadata_and_links(&store, "MainPrep", true),
        build_outbound_metadata_and_links_with_prepared(&store, "MainPrep", true, &prepared)
    );
    assert_eq!(
        build_outbound_metadata_and_links(&store, "_sources", true),
        build_outbound_metadata_and_links_with_prepared(&store, "_sources", true, &prepared)
    );
    assert_eq!(
        read_pure_rust_subscription_metadata(&store, "MainPrep"),
        read_pure_rust_subscription_metadata_with_prepared(&store, "MainPrep", Some(&prepared))
    );
}

fn make_synthetic_vless_node(tag: &str, ip_last: u8) -> crate::store::ParsedProxyNode {
    let raw_uri = format!(
        "vless://11111111-2222-4333-8444-{ip_last:012}@203.0.113.{ip_last}:443?encryption=none#{}",
        tag.replace(' ', "%20")
    );
    crate::store::ParsedProxyNode {
        tag: tag.to_string(),
        protocol: "vless".to_string(),
        server: format!("203.0.113.{ip_last}"),
        server_port: 443,
        country: tag.split_whitespace().next().unwrap_or("").to_string(),
        raw_uri,
        outbound_json: json!({
            "type": "vless",
            "tag": tag,
            "server": format!("203.0.113.{ip_last}"),
            "server_port": 443,
            "uuid": format!("11111111-2222-4333-8444-{ip_last:012}")
        }),
    }
}

fn make_synthetic_multi_sub_store() -> crate::store::RouterStoreData {
    let mut store = crate::store::RouterStoreData::default();
    store.outbound_sources = vec![
        crate::store::OutboundSource {
            id: "ps1".to_string(),
            enabled: true,
            name: "PS1".to_string(),
            source_type: "subscription".to_string(),
            subscription_urls: vec!["https://example.invalid/ps1".to_string()],
            sub_title: "StealthSurf VPN".to_string(),
            show_dashboard_metadata: true,
            cached_nodes: vec![
                make_synthetic_vless_node("DE Alpha", 11),
                make_synthetic_vless_node("NL Beta", 12),
                make_synthetic_vless_node("FI Gamma", 13),
                make_synthetic_vless_node("US Delta", 14),
                make_synthetic_vless_node("SG Epsilon", 15),
                make_synthetic_vless_node("JP Zeta", 16),
            ],
            ..Default::default()
        },
        crate::store::OutboundSource {
            id: "sn".to_string(),
            enabled: true,
            name: "sn".to_string(),
            source_type: "subscription".to_string(),
            subscription_urls: vec!["https://example.invalid/sn".to_string()],
            sub_title: "South Networks".to_string(),
            show_dashboard_metadata: true,
            cached_nodes: vec![
                make_synthetic_vless_node("SN Edge 1", 21),
                make_synthetic_vless_node("SN Edge 2", 22),
            ],
            ..Default::default()
        },
        crate::store::OutboundSource {
            id: "agg".to_string(),
            enabled: true,
            name: "Aggregated".to_string(),
            source_type: "subscription".to_string(),
            subscription_urls: vec!["https://example.invalid/agg".to_string()],
            sub_title: "Aggregated Pool".to_string(),
            show_dashboard_metadata: true,
            cached_nodes: vec![
                make_synthetic_vless_node("DE Alpha", 31),
                make_synthetic_vless_node("NL Beta", 32),
                make_synthetic_vless_node("FI Gamma", 33),
                make_synthetic_vless_node("FR Unique", 34),
            ],
            ..Default::default()
        },
    ];
    store.sections = vec![
        crate::store::RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            connection_type: "proxy".to_string(),
            action: "proxy".to_string(),
            outbound_source_refs: vec!["ps1".to_string(), "sn".to_string(), "agg".to_string()],
            ..Default::default()
        },
        crate::store::RoutingSection {
            id: "OnlySN".to_string(),
            enabled: true,
            label: "OnlySN".to_string(),
            connection_type: "proxy".to_string(),
            action: "proxy".to_string(),
            outbound_source_refs: vec!["sn".to_string()],
            ..Default::default()
        },
    ];
    store
}

#[tokio::test]
async fn test_multi_subscription_grouping_with_shared_source_and_name_collisions() {
    let _test_uci_guard = test_uci_snapshot_lock().lock().await;
    let mut store = make_synthetic_multi_sub_store();

    let prepared = crate::config_gen::PreparedSources::build(&store);
    assert_eq!(
        prepared.raw_source_tag_map.get("ps1").map(Vec::len),
        Some(6)
    );
    assert_eq!(prepared.raw_source_tag_map.get("sn").map(Vec::len), Some(2));
    assert_eq!(
        prepared.raw_source_tag_map.get("agg").map(Vec::len),
        Some(4)
    );

    let all_meta = read_pure_rust_outbound_metadata(&store, "all");
    assert_eq!(all_meta["source_ids"]["DE Alpha"], json!("ps1"));
    assert_eq!(all_meta["source_ids"]["SN Edge 1"], json!("sn"));
    assert_eq!(all_meta["source_ids"]["SN Edge 2"], json!("sn"));
    assert_eq!(all_meta["source_ids"]["DE Alpha-1"], json!("agg"));
    assert_eq!(all_meta["source_ids"]["FR Unique"], json!("agg"));
    assert_eq!(
        all_meta["sources"]["DE Alpha"],
        json!("ps1"),
        "bulk metadata must preserve source_id instead of colliding sub:1"
    );
    assert_eq!(
        all_meta["sources"]["SN Edge 1"],
        json!("sn"),
        "shared source sn must not be overwritten with sub:1 in bulk metadata"
    );
    assert_eq!(all_meta["sources"]["SN Edge 2"], json!("sn"));
    assert_eq!(all_meta["sources"]["DE Alpha-1"], json!("agg"));

    let main_meta = read_pure_rust_outbound_metadata(&store, "Main");
    assert_eq!(main_meta["sources"]["DE Alpha"], json!("sub:1"));
    assert_eq!(main_meta["sources"]["SN Edge 1"], json!("sub:2"));
    assert_eq!(main_meta["sources"]["SN Edge 2"], json!("sub:2"));
    assert_eq!(main_meta["sources"]["DE Alpha-1"], json!("sub:3"));
    assert_eq!(main_meta["sources"]["FR Unique"], json!("sub:3"));

    let only_sn_meta = read_pure_rust_outbound_metadata(&store, "OnlySN");
    assert_eq!(only_sn_meta["sources"]["SN Edge 1"], json!("sub:1"));
    assert_eq!(only_sn_meta["sources"]["SN Edge 2"], json!("sub:1"));

    let main_sub_meta = read_pure_rust_subscription_metadata(&store, "Main");
    let sub_arr = main_sub_meta.as_array().expect("sub meta array");
    assert_eq!(sub_arr.len(), 3);
    assert_eq!(sub_arr[0]["sourceId"], json!("ps1"));
    assert_eq!(sub_arr[0]["sourceIndex"], json!(1));
    assert_eq!(sub_arr[0]["nodeCount"], json!(6));
    assert_eq!(sub_arr[1]["sourceId"], json!("sn"));
    assert_eq!(sub_arr[1]["sourceIndex"], json!(2));
    assert_eq!(sub_arr[1]["nodeCount"], json!(2));
    assert_eq!(sub_arr[2]["sourceId"], json!("agg"));
    assert_eq!(sub_arr[2]["sourceIndex"], json!(3));
    assert_eq!(sub_arr[2]["nodeCount"], json!(4));

    sync_section_cache(&store);
    let sub_dir = virtual_sub_cache_dir();
    let pool_ps1: Value = serde_json::from_str(
        &std::fs::read_to_string(sub_dir.join("Pool_ps1-subscription-1.json")).unwrap(),
    )
    .unwrap();
    let pool_sn: Value = serde_json::from_str(
        &std::fs::read_to_string(sub_dir.join("Pool_sn-subscription-1.json")).unwrap(),
    )
    .unwrap();
    let pool_agg: Value = serde_json::from_str(
        &std::fs::read_to_string(sub_dir.join("Pool_agg-subscription-1.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(pool_ps1["outbounds"].as_array().unwrap().len(), 6);
    assert_eq!(pool_sn["outbounds"].as_array().unwrap().len(), 2);
    assert_eq!(pool_agg["outbounds"].as_array().unwrap().len(), 4);
    assert!(
        pool_agg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["tag"] == "DE Alpha-1")
    );
    assert_eq!(store.outbound_sources[2].cached_nodes[0].tag, "DE Alpha");

    // Toggling show_dashboard_metadata must not alter config generation or balancer members.
    let cfg_on = crate::config_gen::compile_core_config(&store).unwrap();
    store.outbound_sources[0].show_dashboard_metadata = false;
    let cfg_off = crate::config_gen::compile_core_config(&store).unwrap();
    assert_eq!(cfg_on["outbounds"], cfg_off["outbounds"]);
}

#[tokio::test]
async fn test_subscription_metadata_cache_invalidation_on_reorder_rename_disable_and_update() {
    let _test_uci_guard = test_uci_snapshot_lock().lock().await;
    let dir = std::env::temp_dir().join(format!(
        "tachyon_sub_meta_inval_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
    {
        let mut d = state.data.write().await;
        *d = make_synthetic_multi_sub_store();
        sync_section_cache(&d);
    }
    state.bump_generation();

    let all_before = get_outbound_metadata_cached_json(&state, "all").await;
    let all_before_val: Value = serde_json::from_str(all_before.trim()).unwrap();
    assert_eq!(all_before_val["sources"]["SN Edge 1"], json!("sn"));

    let main_before = get_outbound_metadata_cached_json(&state, "Main").await;
    let main_before_val: Value = serde_json::from_str(main_before.trim()).unwrap();
    assert_eq!(main_before_val["sources"]["DE Alpha"], json!("sub:1"));
    assert_eq!(main_before_val["sources"]["SN Edge 1"], json!("sub:2"));

    // Reorder sources in Main and rename ps1
    {
        let mut d = state.data.write().await;
        d.sections[0].outbound_source_refs =
            vec!["sn".to_string(), "ps1".to_string(), "agg".to_string()];
        d.outbound_sources[0].name = "PS1 Renamed".to_string();
        d.outbound_sources[0].sub_title = "StealthSurf Pro".to_string();
        sync_section_cache(&d);
    }
    state.bump_generation();

    let main_reordered = get_outbound_metadata_cached_json(&state, "Main").await;
    let main_reordered_val: Value = serde_json::from_str(main_reordered.trim()).unwrap();
    assert_eq!(main_reordered_val["sources"]["SN Edge 1"], json!("sub:1"));
    assert_eq!(main_reordered_val["sources"]["DE Alpha"], json!("sub:2"));
    assert_eq!(
        main_reordered_val["source_names"]["DE Alpha"],
        json!("PS1 Renamed")
    );

    let sub_reordered = get_subscription_metadata_cached_json(&state, "Main").await;
    let sub_arr: Vec<Value> = serde_json::from_str(sub_reordered.trim()).unwrap();
    assert_eq!(sub_arr[0]["sourceId"], json!("sn"));
    assert_eq!(sub_arr[0]["sourceIndex"], json!(1));
    assert_eq!(sub_arr[1]["sourceId"], json!("ps1"));
    assert_eq!(sub_arr[1]["title"], json!("StealthSurf Pro"));

    // Disable sn and add a 7th node to ps1
    {
        let mut d = state.data.write().await;
        d.outbound_sources[1].enabled = false;
        d.outbound_sources[0]
            .cached_nodes
            .push(make_synthetic_vless_node("UK Theta", 17));
        sync_section_cache(&d);
    }
    state.bump_generation();

    let main_updated = get_outbound_metadata_cached_json(&state, "Main").await;
    let main_updated_val: Value = serde_json::from_str(main_updated.trim()).unwrap();
    assert!(main_updated_val["names"].get("UK Theta").is_some());
    assert!(main_updated_val["names"].get("SN Edge 1").is_none());

    let sub_updated = get_subscription_metadata_cached_json(&state, "Main").await;
    let sub_updated_arr: Vec<Value> = serde_json::from_str(sub_updated.trim()).unwrap();
    let ps1_meta = sub_updated_arr
        .iter()
        .find(|m| m["sourceId"] == "ps1")
        .expect("ps1 meta");
    let sn_meta = sub_updated_arr
        .iter()
        .find(|m| m["sourceId"] == "sn")
        .expect("sn meta");
    assert_eq!(ps1_meta["nodeCount"], json!(7));
    assert_eq!(sn_meta["nodeCount"], json!(2));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_dashboard_metadata_maps_awg_and_warp_protocol_types() {
    let store = crate::store::RouterStoreData {
        outbound_sources: vec![
            crate::store::OutboundSource {
                id: "src_awg".to_string(),
                enabled: true,
                name: "AWG Node".to_string(),
                source_type: "awg".to_string(),
                wg_endpoint: "198.51.100.10:51820".to_string(),
                wg_private_key: "AWG_PRIV==".to_string(),
                wg_peer_public_key: "AWG_PUB==".to_string(),
                wg_local_address: "172.16.0.2/32, 2606:4700:110:8a36::1/128".to_string(),
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "src_warp".to_string(),
                enabled: true,
                name: "Cloudflare WARP".to_string(),
                source_type: "warp".to_string(),
                warp_server: "162.159.192.1".to_string(),
                warp_server_port: 2408,
                warp_private_key: "WARP_PRIV==".to_string(),
                warp_peer_public_key: "WARP_PUB==".to_string(),
                warp_ipv4: "172.16.0.2/32".to_string(),
                warp_ipv6: "2606:4700:110:8a36::2/128".to_string(),
                ..Default::default()
            },
        ],
        sections: vec![crate::store::RoutingSection {
            id: "FINAL".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_awg".to_string(), "src_warp".to_string()],
            ..Default::default()
        }],
        ..Default::default()
    };

    let (meta, _, _) = build_outbound_metadata_and_links(&store, "FINAL", false);
    assert_eq!(meta["protocols"]["wg-src_awg"], json!("amneziawg"));
    assert_eq!(meta["protocols"]["warp-src_warp"], json!("warp"));
}

#[test]
fn test_dns_benchmark_apply_uses_cached_recommendation_without_blocked_defaults() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_dns_bench_apply_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let cache_path = dir.join("dns-benchmark-cache.json");
    let cached = json!({
        "recommendation": {
            "dns_type": "doh",
            "dns_upstream_mode": "parallel",
            "dns_server": [
                "common.dot.dns.yandex.net/dns-query",
                "dns.adguard-dns.com/dns-query"
            ],
            "bootstrap_dns_server": ["77.88.8.8", "94.140.14.14"],
            "dns_fallback_server": ["77.88.8.8", "9.9.9.9"],
            "reason": "test"
        }
    });
    std::fs::write(&cache_path, serde_json::to_string(&cached).unwrap()).unwrap();

    let rec = resolve_dns_benchmark_apply_recommendation(&cache_path, None, None);
    let mut sec = Map::new();
    sec.insert("fallback_dns_server".to_string(), json!("1.0.0.1"));
    apply_dns_benchmark_recommendation_to_section(&mut sec, &rec);

    assert_eq!(sec["dns_type"], json!("doh"));
    assert_eq!(sec["dns_upstream_mode"], json!("parallel"));
    assert_eq!(
        sec["dns_server"],
        json!([
            "common.dot.dns.yandex.net/dns-query",
            "dns.adguard-dns.com/dns-query"
        ])
    );
    assert_eq!(
        sec["bootstrap_dns_server"],
        json!(["77.88.8.8", "94.140.14.14"])
    );
    assert_eq!(sec["dns_fallback_server"], json!(["77.88.8.8", "9.9.9.9"]));
    assert_eq!(sec["fallback_dns_server"], json!(""));

    // Explicit target address must not append hardcoded dns.google or 1.1.1.1/8.8.8.8.
    let rec_explicit = resolve_dns_benchmark_apply_recommendation(
        &dir.join("missing.json"),
        Some("doh"),
        Some("dns.quad9.net/dns-query"),
    );
    assert_eq!(
        rec_explicit["dns_server"],
        json!(["dns.quad9.net/dns-query"])
    );
    assert_eq!(
        rec_explicit["bootstrap_dns_server"],
        json!(["77.88.8.8", "9.9.9.9"])
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_dns_benchmark_apply_to_settings_preserves_other_fields() {
    let mut settings = crate::store::GlobalSettings {
        proxy_mode: "tun".to_string(),
        stream_port: 8095,
        fallback_dns_server: "1.0.0.1".to_string(),
        mwan3_compat: true,
        ..Default::default()
    };
    let rec = json!({
        "dns_type": "doh",
        "dns_upstream_mode": "parallel",
        "dns_server": ["common.dot.dns.yandex.net/dns-query"],
        "bootstrap_dns_server": ["77.88.8.8", "94.140.14.14"],
        "dns_fallback_server": ["77.88.8.8", "9.9.9.9"]
    });

    apply_dns_benchmark_recommendation_to_settings(&mut settings, &rec);

    assert_eq!(settings.dns_type, "doh");
    assert_eq!(settings.dns_upstream_mode, "parallel");
    assert_eq!(
        settings.dns_servers,
        vec!["common.dot.dns.yandex.net/dns-query"]
    );
    assert_eq!(
        settings.bootstrap_dns_servers,
        vec!["77.88.8.8", "94.140.14.14"]
    );
    assert_eq!(settings.dns_fallback_servers, vec!["77.88.8.8", "9.9.9.9"]);
    assert!(settings.fallback_dns_server.is_empty());
    assert_eq!(settings.proxy_mode, "tun");
    assert_eq!(settings.stream_port, 8095);
    assert!(settings.mwan3_compat);
}

#[test]
fn test_dns_benchmark_apply_accepts_inline_json_recommendation_payload() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_dns_bench_inline_json_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cache_path = dir.join("missing-cache.json");

    let payload = json!({
        "dns_type": "doh",
        "dns_upstream_mode": "parallel",
        "dns_server": [
            "common.dot.dns.yandex.net/dns-query",
            "cloudflare-dns.com/dns-query"
        ],
        "bootstrap_dns_server": ["1.0.0.1", "77.88.8.1"],
        "dns_fallback_server": ["77.88.8.8", "9.9.9.9"]
    })
    .to_string();

    let rec = resolve_dns_benchmark_apply_recommendation(&cache_path, Some(&payload), None);
    assert_eq!(rec["dns_type"], json!("doh"));
    assert_eq!(rec["dns_upstream_mode"], json!("parallel"));
    assert_eq!(
        rec["dns_server"],
        json!([
            "common.dot.dns.yandex.net/dns-query",
            "cloudflare-dns.com/dns-query"
        ])
    );
    assert_eq!(rec["bootstrap_dns_server"], json!(["1.0.0.1", "77.88.8.1"]));
    assert_eq!(rec["dns_fallback_server"], json!(["77.88.8.8", "9.9.9.9"]));

    let mut settings = crate::store::GlobalSettings::default();
    apply_dns_benchmark_recommendation_to_settings(&mut settings, &rec);
    assert_eq!(settings.dns_type, "doh");
    assert_eq!(
        settings.dns_servers,
        vec![
            "common.dot.dns.yandex.net/dns-query",
            "cloudflare-dns.com/dns-query"
        ]
    );
    assert_eq!(settings.bootstrap_dns_servers, vec!["1.0.0.1", "77.88.8.1"]);
    assert_eq!(settings.dns_fallback_servers, vec!["77.88.8.8", "9.9.9.9"]);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_populate_system_info_exposes_tun_mode_and_stack() {
    let mut store = crate::store::RouterStoreData::default();
    store.settings.proxy_mode = "tun".to_string();
    store.settings.tun_stack = "mixed".to_string();
    store.settings.tun_interface = "tun0".to_string();
    store.settings.dns_type = "doh".to_string();

    let cache = crate::store::RuntimeIpv6Cache::default();
    let mut obj = Map::new();
    populate_system_info_network_fields(
        &mut obj,
        &store,
        "203.0.113.10",
        "192.168.1.1",
        &cache,
        "",
    );

    assert_eq!(obj["proxy_mode"], json!("tun"));
    assert_eq!(obj["inbound_mode"], json!("tun"));
    assert_eq!(obj["tun_stack"], json!("mixed"));
    assert_eq!(obj["tun_interface"], json!("tun0"));
    assert_eq!(obj["dns_type"], json!("doh"));
}

fn build_issue689_protocol_label_store() -> Box<crate::store::RouterStoreData> {
    let mut store = Box::new(crate::store::RouterStoreData::default());
    store.outbound_sources.clear();
    store.sections.clear();

    let mk_key = "cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ=".to_string();
    let mk_pub = "QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI=".to_string();
    let hpk = "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=".to_string();

    store.outbound_sources.push(crate::store::OutboundSource {
        id: "s_wg".to_string(),
        enabled: true,
        name: "Plain WG".to_string(),
        source_type: "wireguard".to_string(),
        wg_endpoint: "198.51.100.1:51820".to_string(),
        wg_private_key: mk_key.clone(),
        wg_peer_public_key: mk_pub.clone(),
        wg_local_address: "10.8.0.2/32".to_string(),
        ..Default::default()
    });
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "s_awg_unspec".to_string(),
        enabled: true,
        name: "AWG Unspec".to_string(),
        source_type: "awg".to_string(),
        wg_endpoint: "198.51.100.2:51820".to_string(),
        wg_private_key: mk_key.clone(),
        wg_peer_public_key: mk_pub.clone(),
        wg_local_address: "10.8.0.3/32".to_string(),
        awg_jc: 4,
        ..Default::default()
    });
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "s_awg_20".to_string(),
        enabled: true,
        name: "AWG 2.0 Explicit".to_string(),
        source_type: "awg".to_string(),
        wg_endpoint: "198.51.100.3:51820".to_string(),
        wg_private_key: mk_key.clone(),
        wg_peer_public_key: mk_pub.clone(),
        wg_local_address: "10.8.0.4/32".to_string(),
        awg_version: "2.0".to_string(),
        awg_jc: 4,
        ..Default::default()
    });
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "s_awg_30".to_string(),
        enabled: true,
        name: "AWG 3.0 HPK".to_string(),
        source_type: "awg".to_string(),
        wg_endpoint: "198.51.100.4:51820".to_string(),
        wg_private_key: mk_key.clone(),
        wg_peer_public_key: mk_pub.clone(),
        wg_local_address: "10.8.0.5/32".to_string(),
        awg_header_protection_key: hpk.clone(),
        ..Default::default()
    });
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "s_awg_31".to_string(),
        enabled: true,
        name: "AWG 3.1 RT".to_string(),
        source_type: "awg".to_string(),
        wg_endpoint: "198.51.100.5:51820".to_string(),
        wg_private_key: mk_key.clone(),
        wg_peer_public_key: mk_pub.clone(),
        wg_local_address: "10.8.0.6/32".to_string(),
        awg_random_trailers: true,
        ..Default::default()
    });
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "s_warp_awg".to_string(),
        enabled: true,
        name: "WARP AWG".to_string(),
        source_type: "warp".to_string(),
        warp_private_key: mk_key.clone(),
        warp_peer_public_key: mk_pub.clone(),
        warp_local_address: "172.16.0.3/32".to_string(),
        awg_jc: 4,
        ..Default::default()
    });
    store.outbound_sources.push(crate::store::OutboundSource {
            id: "s_mix".to_string(),
            enabled: true,
            name: "Mixed Confs".to_string(),
            source_type: "amnezia_config".to_string(),
            amnezia_configs: vec![
                serde_json::json!({
                    "name": "Mixed Plain WG",
                    "config": format!(
                        "[Interface]\nPrivateKey = {mk_key}\nAddress = 10.9.0.2/32\n[Peer]\nPublicKey = {mk_pub}\nEndpoint = 198.51.100.6:51820"
                    )
                })
                .to_string(),
                serde_json::json!({
                    "name": "Mixed AWG 3.0",
                    "config": format!(
                        "[Interface]\nPrivateKey = {mk_key}\nAddress = 10.9.0.3/32\nHeaderProtectionKey = {hpk}\n[Peer]\nPublicKey = {mk_pub}\nEndpoint = 198.51.100.7:51820"
                    )
                })
                .to_string(),
            ],
            ..Default::default()
        });

    store.sections.push(crate::store::RoutingSection {
        id: "Main".to_string(),
        enabled: true,
        action: "proxy".to_string(),
        connection_type: "proxy".to_string(),
        outbound_source_refs: vec![
            "s_wg".to_string(),
            "s_awg_unspec".to_string(),
            "s_awg_20".to_string(),
            "s_awg_30".to_string(),
            "s_awg_31".to_string(),
            "s_warp_awg".to_string(),
            "s_mix".to_string(),
        ],
        ..Default::default()
    });
    store
}

#[test]
fn test_issue689_wireguard_family_protocol_metadata_classification() {
    let store = build_issue689_protocol_label_store();

    let (proto_wg, lbl_wg) = classify_wireguard_family_protocol(
        &store.outbound_sources[0],
        &json!({ "type": "wireguard", "tag": "wg-s_wg" }),
    );
    assert_eq!((proto_wg, lbl_wg.as_str()), ("wireguard", "WireGuard"));

    let (proto_warp_plain, lbl_warp_plain) = classify_wireguard_family_protocol(
        &store.outbound_sources[5],
        &json!({ "type": "wireguard", "tag": "warp-plain" }),
    );
    assert_eq!(
        (proto_warp_plain, lbl_warp_plain.as_str()),
        ("warp", "WARP")
    );

    let meta = read_pure_rust_outbound_metadata(&store, "Main");
    assert_eq!(meta["protocols"]["wg-s_wg"], json!("wireguard"));
    assert_eq!(meta["protocol_labels"]["wg-s_wg"], json!("WireGuard"));

    assert_eq!(meta["protocols"]["wg-s_awg_unspec"], json!("amneziawg"));
    assert_eq!(
        meta["protocol_labels"]["wg-s_awg_unspec"],
        json!("AmneziaWG")
    );

    assert_eq!(meta["protocols"]["wg-s_awg_20"], json!("amneziawg"));
    assert_eq!(
        meta["protocol_labels"]["wg-s_awg_20"],
        json!("AmneziaWG 2.0")
    );

    assert_eq!(meta["protocols"]["wg-s_awg_30"], json!("amneziawg"));
    assert_eq!(
        meta["protocol_labels"]["wg-s_awg_30"],
        json!("AmneziaWG 3.0")
    );

    assert_eq!(meta["protocols"]["wg-s_awg_31"], json!("amneziawg"));
    assert_eq!(
        meta["protocol_labels"]["wg-s_awg_31"],
        json!("AmneziaWG 3.1")
    );

    assert_eq!(meta["protocols"]["warp-s_warp_awg"], json!("warp"));
    assert_eq!(
        meta["protocol_labels"]["warp-s_warp_awg"],
        json!("WARP (AWG)")
    );

    assert_eq!(
        meta["protocol_labels"]["Mixed Plain WG"],
        json!("WireGuard")
    );
    assert_eq!(
        meta["protocol_labels"]["Mixed AWG 3.0"],
        json!("AmneziaWG 3.0")
    );
}

#[tokio::test]
async fn test_issue689_wireguard_family_protocol_summary_cli() {
    let _test_uci_guard = test_uci_snapshot_lock().lock().await;
    tokio::spawn(async move {
        let store = build_issue689_protocol_label_store();
        let dir = std::env::temp_dir().join(format!(
            "tachyon_issue689_server_stats_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store_path = dir.join("tachyon.json");
        let state = AppState::load_or_create(&store_path).unwrap();
        {
            let mut d = state.data.write().await;
            *d = (*store).clone();
        }
        let core = CoreManager::new(Arc::clone(&state));
        let (code, stdout, stderr) = Box::pin(execute_tachyon_cli(
            &["server_stats".to_string()],
            &state,
            &core,
        ))
        .await;
        assert_eq!(code, 0, "stderr: {stderr}");
        let stats: Value = serde_json::from_str(stdout.trim()).unwrap();
        let servers = stats["servers"].as_array().expect("servers array");
        let find_srv = |tag: &str| {
            servers
                .iter()
                .find(|s| s["tag"] == tag)
                .unwrap_or_else(|| panic!("missing server {tag}"))
        };
        assert_eq!(find_srv("wg-s_wg")["protocol_label"], json!("WireGuard"));
        assert_eq!(find_srv("wg-s_wg")["type"], json!("wireguard"));
        assert_eq!(
            find_srv("wg-s_awg_31")["protocol_label"],
            json!("AmneziaWG 3.1")
        );
        assert_eq!(find_srv("wg-s_awg_31")["type"], json!("amneziawg"));
        assert_eq!(
            find_srv("warp-s_warp_awg")["protocol_label"],
            json!("WARP (AWG)")
        );
        assert_eq!(find_srv("warp-s_warp_awg")["type"], json!("warp"));
        let _ = std::fs::remove_dir_all(&dir);
    })
    .await
    .expect("join protocol summary task");
}

#[test]
fn test_subscription_guard_fields_and_impacted_sections_edition_gating() {
    let store = crate::store::RouterStoreData {
        outbound_sources: vec![
            crate::store::OutboundSource {
                id: "sub_leaf".to_string(),
                enabled: true,
                source_type: "subscription".to_string(),
                sub_last_error: "HTTP 502".to_string(),
                sub_guard_status: "kept_lkg_empty".to_string(),
                sub_guard_reason: "Kept 4 cached LKG nodes".to_string(),
                sub_impacted_sections: vec!["DirectSec".to_string(), "MergedSec".to_string()],
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "sub_merged".to_string(),
                enabled: true,
                source_type: "subscription".to_string(),
                merged_subscription_ids: vec!["sub_leaf".to_string()],
                ..Default::default()
            },
        ],
        sections: vec![
            crate::store::RoutingSection {
                id: "DirectSec".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["sub_leaf".to_string()],
                ..Default::default()
            },
            crate::store::RoutingSection {
                id: "MergedSec".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["sub_merged".to_string()],
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let meta = read_pure_rust_subscription_metadata(&store, "DirectSec");
    let arr = meta.as_array().expect("metadata array");
    let leaf_entry = arr
        .iter()
        .find(|item| item["sourceId"] == "sub_leaf")
        .expect("leaf metadata");
    assert_eq!(leaf_entry["lastError"], json!("HTTP 502"));
    assert_eq!(leaf_entry["guardStatus"], json!("kept_lkg_empty"));
    assert_eq!(leaf_entry["guardReason"], json!("Kept 4 cached LKG nodes"));
    #[cfg(feature = "monitoring-full")]
    {
        assert_eq!(
            leaf_entry["impactedSections"],
            json!(["DirectSec", "MergedSec"])
        );
        assert_eq!(
            collect_impacted_sections_for_source(&store, "sub_leaf"),
            vec!["DirectSec".to_string(), "MergedSec".to_string()]
        );
    }
    #[cfg(not(feature = "monitoring-full"))]
    assert!(leaf_entry.get("impactedSections").is_none());
}

#[test]
fn test_clash_api_temp_overrides_full_vs_light_contract() {
    std::thread::Builder::new()
            .name("ubus-temp-ov-test".to_string())
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                rt.block_on(Box::pin(async {
            let _test_uci_guard = test_uci_snapshot_lock().lock().await;
            let _clash_guard = CoreManager::test_clash_cred_lock().lock().await;
            let dir = std::env::temp_dir().join(format!(
                "tachyon_ubus_temp_ov_test_{}_{:08x}",
                std::process::id(),
                rand::random::<u32>()
            ));
            std::fs::create_dir_all(&dir).expect("create temp dir");
            let sec_id = format!(
                "ubus_ov_{}_{:06x}",
                std::process::id(),
                rand::random::<u32>()
            );

            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind mock clash");
            let port = listener.local_addr().unwrap().port();
            let active_now = Arc::new(std::sync::Mutex::new("Node-Base".to_string()));
            let active_srv = Arc::clone(&active_now);
            let sec_srv = sec_id.clone();
            let srv = tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                while let Ok((mut sock, _)) = listener.accept().await {
                    let active_srv = Arc::clone(&active_srv);
                    let sec_srv = sec_srv.clone();
                    tokio::spawn(async move {
                        let mut raw = Vec::with_capacity(1024);
                        let mut tmp = [0u8; 1024];
                        let Some(hdr_end) = (loop {
                            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                                break Some(pos + 4);
                            }
                            let Ok(n) = sock.read(&mut tmp).await else {
                                break None;
                            };
                            if n == 0 || raw.len() > 65536 {
                                break None;
                            }
                            raw.extend_from_slice(&tmp[..n]);
                        }) else {
                            return;
                        };
                        let (method, path, content_len) = {
                            let hdr_str = String::from_utf8_lossy(&raw[..hdr_end]);
                            let first = hdr_str.lines().next().unwrap_or("");
                            let mut parts = first.split_whitespace();
                            let method = parts.next().unwrap_or("").to_string();
                            let path = parts.next().unwrap_or("").to_string();
                            let content_len = hdr_str
                                .lines()
                                .find_map(|l| {
                                    let (k, v) = l.split_once(':')?;
                                    k.trim()
                                        .eq_ignore_ascii_case("content-length")
                                        .then(|| v.trim().parse::<usize>().ok())
                                        .flatten()
                                })
                                .unwrap_or(0);
                            (method, path, content_len)
                        };
                        while raw.len() < hdr_end + content_len {
                            let Ok(n) = sock.read(&mut tmp).await else {
                                break;
                            };
                            if n == 0 {
                                break;
                            }
                            raw.extend_from_slice(&tmp[..n]);
                        }
                        let raw_body = String::from_utf8_lossy(
                            &raw[hdr_end..raw.len().min(hdr_end + content_len)],
                        );
                        if method == "GET" && path.starts_with("/proxies") {
                            let cur = active_srv.lock().unwrap().clone();
                            let body = json!({
                                "proxies": {
                                    format!("sel-{sec_srv}"): {
                                        "type": "Selector",
                                        "now": cur,
                                        "all": ["Node-Base", "Node-JP", "Node-US"],
                                        "default": "Node-Base"
                                    }
                                }
                            })
                            .to_string();
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                body.len(),
                                body
                            );
                            let _ = sock.write_all(resp.as_bytes()).await;
                        } else if method == "PUT" && path.starts_with("/proxies/") {
                            if let Ok(v) = serde_json::from_str::<Value>(&raw_body)
                                && let Some(next_name) = v.get("name").and_then(Value::as_str)
                            {
                                *active_srv.lock().unwrap() = next_name.to_string();
                            }
                            let _ = sock
                                .write_all(
                                    b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                )
                                .await;
                        } else {
                            let _ = sock
                                .write_all(
                                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                )
                                .await;
                        }
                    });
                }
            });

            let cfg_file = dir.join("core-cfg.json");
            std::fs::write(
                &cfg_file,
                json!({
                    "experimental": {
                        "clash_api": {
                            "external_controller": format!("127.0.0.1:{port}"),
                            "secret": ""
                        }
                    }
                })
                .to_string(),
            )
            .expect("write mock core cfg");
            let state = AppState::load_or_create(dir.join("tachyon.json")).expect("load state");
            {
                let mut d = state.data.write().await;
                d.settings.clash_api_addr = format!("127.0.0.1:{port}");
                d.settings.clash_api_secret.clear();
                d.settings.core_config_path = cfg_file.to_string_lossy().to_string();
                d.outbound_sources = vec![OutboundSource {
                    id: "src_ubus".to_string(),
                    enabled: true,
                    name: "UbusTest".to_string(),
                    source_type: "proxy_links".to_string(),
                    proxy_links: vec![
                        "vless://11111111-2222-4333-8444-555555555555@198.51.100.10:443#Node-Base"
                            .to_string(),
                        "vless://11111111-2222-4333-8444-555555555555@198.51.100.11:443#Node-JP"
                            .to_string(),
                        "vless://11111111-2222-4333-8444-555555555555@198.51.100.12:443#Node-US"
                            .to_string(),
                    ],
                    ..Default::default()
                }];
                d.sections = vec![RoutingSection {
                    id: sec_id.clone(),
                    enabled: true,
                    label: "UbusSec".to_string(),
                    action: "proxy".to_string(),
                    connection_type: "proxy".to_string(),
                    outbound_source_refs: vec!["src_ubus".to_string()],
                    active_selected_tag: "Node-Base".to_string(),
                    ..Default::default()
                }];
            }
            state.live.write().await.core_running = true;
            CoreManager::invalidate_clash_cred_cache();
            let core = Arc::new(CoreManager::new(Arc::clone(&state)));

            #[cfg(not(feature = "monitoring-full"))]
            {
                assert!(
                    handle_pure_rust_clash_api(&["get_temp_overrides".to_string()], &state, &core)
                        .await
                        .is_none()
                );
                assert!(
                    handle_pure_rust_clash_api(
                        &[
                            "set_temp_override".to_string(),
                            sec_id.clone(),
                            "Node-JP".to_string(),
                            "300".to_string(),
                        ],
                        &state,
                        &core,
                    )
                    .await
                    .is_none()
                );
                assert!(
                    handle_pure_rust_clash_api(
                        &["clear_temp_override".to_string(), sec_id.clone()],
                        &state,
                        &core,
                    )
                    .await
                    .is_none()
                );
            }

            #[cfg(feature = "monitoring-full")]
            {
                let bad_ttl = handle_pure_rust_clash_api(
                    &[
                        "set_temp_override".to_string(),
                        sec_id.clone(),
                        "Node-JP".to_string(),
                        "30".to_string(),
                    ],
                    &state,
                    &core,
                )
                .await
                .expect("bad ttl response");
                assert_eq!(bad_ttl.0, 1);

                let bad_arg = handle_pure_rust_clash_api(
                    &[
                        "set_temp_override".to_string(),
                        sec_id.clone(),
                        "Node-JP".to_string(),
                        "not_a_number".to_string(),
                    ],
                    &state,
                    &core,
                )
                .await
                .expect("bad arg response");
                assert_eq!(bad_arg.0, 1);

                let ok_set = handle_pure_rust_clash_api(
                    &[
                        "set_temp_override".to_string(),
                        sec_id.clone(),
                        "Node-JP".to_string(),
                        "300".to_string(),
                        "ubus_test".to_string(),
                    ],
                    &state,
                    &core,
                )
                .await
                .expect("ok set");
                assert_eq!(ok_set.0, 0, "stderr/out: {:?}", ok_set);
                assert_eq!(*active_now.lock().unwrap(), "Node-JP");
                assert_eq!(
                    state.data.read().await.sections[0].active_selected_tag,
                    "Node-Base"
                );

                let listed =
                    handle_pure_rust_clash_api(&["get_temp_overrides".to_string()], &state, &core)
                        .await
                        .expect("get_temp_overrides");
                assert_eq!(listed.0, 0);
                assert!(listed.1.contains(&sec_id));
                assert!(listed.1.contains("Node-JP"));

                // Manual CLI proxy switch via set_group_proxy supersedes & cancels temp override.
                let manual = handle_pure_rust_clash_api(
                    &[
                        "set_group_proxy".to_string(),
                        format!("sel-{sec_id}"),
                        "Node-US".to_string(),
                    ],
                    &state,
                    &core,
                )
                .await
                .expect("manual switch");
                assert_eq!(manual.0, 0);
                assert_eq!(*active_now.lock().unwrap(), "Node-US");
                assert_eq!(
                    state.data.read().await.sections[0].active_selected_tag,
                    "Node-US"
                );
                assert!(
                    crate::temp_overrides::list_active_overrides(&state)
                        .await
                        .into_iter()
                        .all(|ov| ov.section_id != sec_id)
                );
                let _ = crate::temp_overrides::cancel_override_for_state(&state, &sec_id);
            }

            srv.abort();
            let _ = std::fs::remove_dir_all(&dir);
                }));
            })
            .unwrap()
            .join()
            .unwrap();
}

#[test]
fn test_choose_recommended_ports_avoids_busy_ports() {
    let free = choose_recommended_ports(&[], &[]);
    assert_eq!(free["vless"], 443);
    assert_eq!(free["awg"], 51820);
    assert_eq!(free["hysteria2"], 443);

    // When uhttpd/nginx occupies 443 TCP and an existing tunnel occupies 51820 UDP
    let busy = choose_recommended_ports(&[80, 443], &[53, 51820]);
    assert_eq!(busy["vless"], 8443);
    assert_eq!(busy["trojan"], 8443);
    assert_eq!(busy["shadowtls"], 8443);
    assert_eq!(busy["awg"], 51821);
    assert_eq!(busy["hysteria2"], 443); // 443 UDP is still free

    let busy_both = choose_recommended_ports(&[443, 8443], &[443, 51820, 51821]);
    assert_eq!(busy_both["vless"], 2053);
    assert_eq!(busy_both["hysteria2"], 8443);
    assert_eq!(busy_both["awg"], 4500);
}

#[cfg(feature = "server-inbounds")]
#[test]
fn test_check_inbounds_recognizes_tachyon_v1_routing_rules() {
    let yaml_raw = r#"
schema: tachyon/v1
routing:
  rules:
    - listener:srv-tailscale-flint2 & port:53 -> hijack-dns
    - "listener:srv-tailscale-flint2 & cidr:127.0.0.0/8,::1/128 -> lo-direct-out"
    - listener:srv-tailscale-flint2 -> sel-MAIN
  default: direct
"#;
    let parsed = crate::yaml_codec::parse_json_or_yaml(yaml_raw).expect("parse v1 yaml");
    assert!(
        has_route_rule_for_inbound(Some(&parsed), "srv-tailscale-flint2"),
        "has_route_rule_for_inbound must match listener:<tag> in tachyon/v1 routing.rules"
    );
    assert!(
        !has_route_rule_for_inbound(Some(&parsed), "srv-other"),
        "unrelated tag must not match"
    );
}

#[cfg(feature = "server-inbounds")]
#[test]
fn test_check_inbounds_router_local_public_host_and_ddns_parser() {
    let (_lan_ip, wan_ip) = sys_info::detect_router_ips();
    let tmp_dir = std::env::temp_dir().join(format!("tachyon_chk_inb_nat_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let cfg_path = tmp_dir.join("tachyon.yaml");
    std::fs::write(
            &cfg_path,
            "schema: tachyon/v1\nupstreams:\n  - id: srv-srv_Tachyon_AmneziaWG\n    type: wireguard\n    listen_port: 51820\nrouting:\n  default: direct\n  rules:\n    - action: sniff\n",
        )
        .expect("write tachyon.yaml");

    let mut store = crate::store::RouterStoreData::factory_defaults();
    store.settings.core_config_path = cfg_path.to_string_lossy().into_owned();
    store.servers.push(crate::store::InboundServer {
        id: "srv_Tachyon_AmneziaWG".to_string(),
        enabled: true,
        label: "Tachyon AmneziaWG".to_string(),
        protocol: "awg".to_string(),
        routing_mode: "rules".to_string(),
        listen: "::".to_string(),
        listen_port: 51820,
        public_host: wan_ip.clone(),
        ..Default::default()
    });
    store.servers.push(crate::store::InboundServer {
        id: "srv_foreign_priv".to_string(),
        enabled: true,
        label: "Foreign Private".to_string(),
        protocol: "awg".to_string(),
        routing_mode: "rules".to_string(),
        listen: "::".to_string(),
        listen_port: 51821,
        public_host: "10.254.253.252".to_string(),
        ..Default::default()
    });

    let res = build_check_inbounds_result(&store);
    let _ = std::fs::remove_dir_all(&tmp_dir);

    assert_eq!(res["items"][0]["routes_configured"], 1);
    assert_eq!(
        res["items"][0]["public_host_local"], 1,
        "public_host matching router WAN/LAN IP must set public_host_local=1: {res}"
    );
    assert_eq!(
        res["items"][1]["public_host_local"], 0,
        "foreign private IP not owned by router must set public_host_local=0: {res}"
    );
}

#[test]
fn test_openwrt_ddns_and_cloudflare_trace_parsers() {
    let ddns_uci = "\
config service 'myddns_ipv4'
\toption enabled '0'
\toption lookup_host 'yourhost.example.com'

config service 'home_ddns'
\toption enabled '1'
\toption lookup_host 'router.myhome.net'
";
    assert_eq!(
        parse_openwrt_ddns_domain_from_uci(ddns_uci),
        "router.myhome.net"
    );
    assert_eq!(
        parse_cloudflare_trace_ip("fl=21f1\nh=1.1.1.1\nip=85.140.10.20\nts=123\n"),
        Some("85.140.10.20".to_string())
    );
    assert_eq!(parse_cloudflare_trace_ip("ip=10.121.160.41\n"), None);
}

#[test]
fn test_subscription_metadata_reports_hidden_and_total_counts_for_urltest_groups() {
    let mut store = crate::store::RouterStoreData::default();
    store.sections.push(crate::store::RoutingSection {
        id: "Main".to_string(),
        enabled: true,
        label: "Main".to_string(),
        outbound_source_refs: vec!["sub_ut".to_string()],
        ..Default::default()
    });
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "sub_ut".to_string(),
        enabled: true,
        name: "GroupSub".to_string(),
        source_type: "subscription".to_string(),
        subscription_urls: vec!["https://example.com/sub".to_string()],
        include_urltest_groups: true,
        hide_urltest_group_outbounds: true,
        cached_nodes: vec![
            crate::store::ParsedProxyNode {
                tag: "Auto".to_string(),
                protocol: "urltest".to_string(),
                raw_uri: "json:urltest".to_string(),
                outbound_json: json!({
                    "type": "urltest",
                    "tag": "Auto",
                    "outbounds": ["DE-1", "NL-2"]
                }),
                ..Default::default()
            },
            crate::store::ParsedProxyNode {
                tag: "DE-1".to_string(),
                protocol: "vless".to_string(),
                server: "de1.example.com".to_string(),
                server_port: 443,
                raw_uri: "json:hidden".to_string(),
                outbound_json: json!({
                    "type": "vless",
                    "tag": "DE-1",
                    "server": "de1.example.com",
                    "server_port": 443,
                    "uuid": "11111111-1111-4111-8111-111111111111"
                }),
                ..Default::default()
            },
            crate::store::ParsedProxyNode {
                tag: "NL-2".to_string(),
                protocol: "vless".to_string(),
                server: "nl2.example.com".to_string(),
                server_port: 443,
                raw_uri: "json:hidden".to_string(),
                outbound_json: json!({
                    "type": "vless",
                    "tag": "NL-2",
                    "server": "nl2.example.com",
                    "server_port": 443,
                    "uuid": "11111111-1111-4111-8111-111111111112"
                }),
                ..Default::default()
            },
        ],
        ..Default::default()
    });

    let meta_hidden = read_pure_rust_subscription_metadata(&store, "Main");
    let arr_hidden = meta_hidden.as_array().expect("metadata array");
    assert_eq!(arr_hidden[0]["nodeCount"], json!(1));
    assert_eq!(arr_hidden[0]["hiddenCount"], json!(2));
    assert_eq!(arr_hidden[0]["totalCount"], json!(3));

    store
        .outbound_sources
        .iter_mut()
        .find(|s| s.id == "sub_ut")
        .expect("sub_ut source")
        .hide_urltest_group_outbounds = false;
    let meta_shown = read_pure_rust_subscription_metadata(&store, "Main");
    let arr_shown = meta_shown.as_array().expect("metadata array");
    assert_eq!(arr_shown[0]["nodeCount"], json!(3));
    assert_eq!(arr_shown[0]["hiddenCount"], json!(0));
    assert_eq!(arr_shown[0]["totalCount"], json!(3));
}

#[test]
fn test_collect_changed_subscription_ids_queues_non_empty_cached_sub_on_ua_change() {
    let prev_src = crate::store::OutboundSource {
        id: "sub_cached".to_string(),
        enabled: true,
        source_type: "subscription".to_string(),
        subscription_urls: vec!["https://example.com/sub".to_string()],
        auto_user_agent: true,
        sub_preferred_user_agent: "Happ/4.6.2".to_string(),
        cached_nodes: vec![crate::store::ParsedProxyNode {
            tag: "node-1".to_string(),
            protocol: "vless".to_string(),
            server: "1.example.com".to_string(),
            server_port: 443,
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut prev_subs = std::collections::HashMap::new();
    prev_subs.insert(prev_src.id.clone(), prev_src.clone());

    let mut next_src = prev_src;
    next_src.auto_user_agent = false;
    next_src.user_agent = "tachyon-core/2.0".to_string();
    next_src.sub_preferred_user_agent.clear();

    let mut candidate = crate::store::RouterStoreData::default();
    candidate.outbound_sources.push(next_src);

    let changed = collect_changed_subscription_ids(&prev_subs, &candidate);
    assert_eq!(changed, vec!["sub_cached".to_string()]);
    let refresh_ids = collect_subscription_refresh_ids(&candidate, changed);
    assert_eq!(refresh_ids, vec!["sub_cached".to_string()]);
}
