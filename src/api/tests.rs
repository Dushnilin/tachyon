use super::auth::*;
use super::dispatch::*;
use super::helpers::*;
use super::http::*;
use super::payloads::*;
#[cfg(feature = "server-inbounds")]
use super::server_batch::*;
use super::*;

fn probe_result(preset: &str, success: bool, latency_ms: u32) -> diagnostics::FuzzerStrategyResult {
    diagnostics::FuzzerStrategyResult {
        preset: preset.to_owned(),
        label: preset.to_owned(),
        success,
        latency_ms,
    }
}

#[test]
fn test_fuzzer_response_no_success() {
    for results in [vec![], vec![probe_result("adaptive", false, 0)]] {
        let data = fuzzer_response(&results);
        assert_eq!(data.get("recommended_preset"), Some(&Value::Null));
        assert_eq!(data.get("best_latency_ms"), Some(&Value::Null));
        assert_eq!(data["results"], json!(results));
        assert_eq!(data["strategies"], data["results"]);
    }
}

#[test]
fn test_fuzzer_response_best_success_preserves_order() {
    let results = [
        probe_result("adaptive", false, 0),
        probe_result("tls_split", true, 60),
        probe_result("multisplit", true, 12),
        probe_result("disorder", true, 12),
    ];
    let data = fuzzer_response(&results);
    assert_eq!(data["recommended_preset"], "multisplit");
    assert_eq!(data["best_latency_ms"], 12);
    assert_eq!(data["results"], json!(results));
    assert_eq!(data["strategies"], data["results"]);
}

#[test]
fn test_build_component_entry_compare_fields() {
    let cached_with_commits = json!({
        "status": "outdated_same_release",
        "latest_version": "2.0.5",
        "current_sha": "2679d0c93",
        "latest_sha": "9aa0d98b1",
        "compare_commits": [
            { "sha": "9aa0d98", "message": "fix: monitoring merge" }
        ],
        "compare_total_commits": 3
    });
    let entry = build_component_entry(ComponentEntrySpec {
        id: "tachyon",
        name: "Tachyon",
        repo: "Dushnilin/tachyon".to_string(),
        current_version: "2.0.5",
        current_sha: "2679d0c93",
        installed: true,
        edition: "full",
        update_channel: "auto",
        backup_version: "",
        cached: Some(&cached_with_commits),
    });
    assert_eq!(
        entry["compare_url"],
        "https://github.com/Dushnilin/tachyon/compare/2679d0c...9aa0d98"
    );
    assert_eq!(entry["compare_total_commits"], 3);
    assert_eq!(entry["compare_commits"].as_array().unwrap().len(), 1);
}

#[test]
fn test_audit_35694_alias_dedup_and_core_config_path_whitelist() {
    #[cfg(feature = "server-inbounds")]
    for proto in ["shadowsocks", "hysteria2", "mieru", "trojan", "vmess"] {
        let mut auto = crate::crypto_gen::auto_configure_server(proto);
        if let Some(obj) = auto.as_object_mut() {
            obj.insert("id".into(), json!(format!("srv_{proto}")));
            obj.insert("protocol".into(), json!(proto));
            obj.insert("listen_port".into(), json!(8443));
            if proto == "mieru" {
                obj.insert("port_range".into(), json!("8443-8450"));
            }
        }
        let bytes = serde_json::to_vec(&auto).unwrap();
        let srv: crate::store::InboundServer =
            crate::store::from_json_slice_deduped(&bytes, crate::store::SERVER_ALIAS_PAIRS)
                .expect("auto_configure_server payload must deserialize");
        if proto == "mieru" {
            assert_eq!(srv.listen_port_range, "8443-8450");
        }
    }

    let base = crate::store::GlobalSettings::default();
    let ram_ok = apply_settings_save_payload(
        &base,
        &json!({
            "core_config_path": "/tmp/tachyon-core/tachyon.yaml",
            "theme_accent": "ocean",
            "snapshot_max": 5
        }),
    )
    .expect("RAM path + aliases succeed");
    assert_eq!(ram_ok.core_config_path, "/tmp/tachyon-core/tachyon.yaml");
    assert_eq!(ram_ok.accent_theme, "ocean");
    assert_eq!(ram_ok.snapshot_max_count, 5);
}

#[test]
fn test_section_rebuild_preview_and_apply_migrates_and_rewires_refs() {
    let mut store = RouterStoreData::default();
    store.outbound_sources.push(OutboundSource {
        id: "src_ok".into(),
        name: "OK Source".into(),
        source_type: "proxy_links".into(),
        enabled: true,
        ..Default::default()
    });
    store.sections.push(RoutingSection {
        id: "sec_old".into(),
        label: "Legacy Proxy".into(),
        enabled: true,
        action: "proxy".into(),
        connection_type: "proxy".into(),
        domains: vec![" example.com ".into(), "example.com".into()],
        rule_set_urls: vec![
            "https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/sing-box/youtube.srs".into(),
            "https://example.org/thirdparty.srs".into(),
        ],
        outbound_source_refs: vec!["src_ok".into(), "src_missing".into()],
        condition_operator: String::new(),
        fail_policy: String::new(),
        ..Default::default()
    });
    store.settings.default_tunnel_section = "sec_old".into();
    store.balancers.push(BalancerConfig {
        id: "bal_1".into(),
        name: "Bal 1".into(),
        fallback_section: "sec_old".into(),
        ..Default::default()
    });

    let opts = super::section_rebuild::SectionRebuildOptions::default();
    let prev = super::section_rebuild::build_section_rebuild_preview(&store, "sec_old", &opts)
        .expect("preview succeeds");
    assert_eq!(prev["new_id"], "sec_old_new");
    assert_eq!(prev["validation"]["ok"], true);
    assert!(prev["auto_migrated"].as_array().unwrap().len() >= 3);
    assert!(prev["new_defaults"].as_array().unwrap().len() >= 2);
    assert!(
        prev["conflicts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["value"] == "src_missing" && c["action"] == "stripped")
    );
    assert!(
        prev["conflicts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["value"] == "https://example.org/thirdparty.srs")
    );
    assert!(prev["references"].as_array().unwrap().len() >= 2);
    assert!(prev["new_yaml"].as_str().unwrap().contains("youtube.trs"));

    let (new_id, rewired) =
        super::section_rebuild::apply_section_rebuild_to_store(&mut store, "sec_old", &opts)
            .expect("apply succeeds");
    assert_eq!(new_id, "sec_old_new");
    assert_eq!(rewired, 2);
    let new_idx = store
        .sections
        .iter()
        .position(|s| s.id == "sec_old_new")
        .expect("rebuilt section inserted");
    assert_eq!(store.sections[new_idx].id, "sec_old_new");
    assert!(store.sections[new_idx].enabled);
    assert_eq!(store.sections[new_idx].action, "connection");
    assert_eq!(store.sections[new_idx].domains, vec!["example.com"]);
    assert_eq!(store.sections[new_idx].outbound_source_refs, vec!["src_ok"]);
    assert_eq!(store.sections[new_idx + 1].id, "sec_old");
    assert!(!store.sections[new_idx + 1].enabled);
    assert!(store.sections[new_idx + 1].label.ends_with("[old]"));
    assert_eq!(store.settings.default_tunnel_section, "sec_old_new");
    assert_eq!(
        store
            .balancers
            .iter()
            .find(|b| b.id == "bal_1")
            .unwrap()
            .fallback_section,
        "sec_old_new"
    );
}

#[cfg(feature = "monitoring-full")]
#[test]
fn test_config_plan_candidate_current_queries() {
    for (method, body) in [
        ("GET", b"ignored".as_slice()),
        ("POST", b""),
        ("POST", b"{}"),
    ] {
        assert!(parse_config_plan_candidate(method, body).unwrap().is_none());
    }
}

#[cfg(feature = "monitoring-full")]
#[test]
fn test_config_plan_candidate_rejects_malformed_input() {
    for body in [
        b"{".as_slice(),
        b"null",
        b"[]",
        b"{\"candidate\":null}",
        b"{\"candidate\":{}}",
        b"{\"sections\":[]}",
    ] {
        assert!(parse_config_plan_candidate("POST", body).is_err());
    }
}

#[cfg(feature = "monitoring-full")]
#[test]
fn test_config_plan_candidate_preserves_raw_and_wrapped_store() {
    let mut store = RouterStoreData::default();
    store.settings.listen_port = 11999;
    let value = serde_json::to_value(&store).unwrap();
    let mut raw_with_extra_field = value.clone();
    raw_with_extra_field["candidate"] = Value::Null;
    for input in [
        value.clone(),
        json!({"candidate": value}),
        raw_with_extra_field,
    ] {
        let body = serde_json::to_vec(&input).unwrap();
        let parsed = parse_config_plan_candidate("POST", &body).unwrap().unwrap();
        assert_eq!(parsed.settings.listen_port, 11999);
    }
}

fn set_telegram_router_name(store: &mut RouterStoreData, name: &str) {
    #[cfg(feature = "tg-bot")]
    {
        store.telegram.router_name = name.to_string();
    }
    #[cfg(not(feature = "tg-bot"))]
    {
        store.telegram["router_name"] = serde_json::Value::String(name.to_string());
    }
}

#[test]
fn test_discovery_router_name_priority_and_fallback() {
    let mut store = RouterStoreData::default();
    set_telegram_router_name(&mut store, "Telegram Router");
    store.settings.server_subscription_title = "Subscription Title".to_string();
    assert_eq!(
        discovery_router_name(&store).as_deref(),
        Some("Telegram Router")
    );

    set_telegram_router_name(&mut store, "");
    assert_eq!(
        discovery_router_name(&store).as_deref(),
        Some("Subscription Title")
    );

    store.settings.server_subscription_title.clear();
    assert_eq!(discovery_router_name(&store), None);
}

#[test]
fn test_is_trusted_lan_ip_strict_v4_and_v6() {
    assert!(is_trusted_lan_ip("127.0.0.1"));
    assert!(is_trusted_lan_ip("::1"));
    assert!(is_trusted_lan_ip("localhost"));
    assert!(is_trusted_lan_ip("192.168.1.50"));
    assert!(is_trusted_lan_ip("10.0.0.5"));
    assert!(is_trusted_lan_ip("172.16.0.1"));
    assert!(is_trusted_lan_ip("172.31.255.254"));
    assert!(is_trusted_lan_ip("fe80::1"));
    assert!(is_trusted_lan_ip("[fe80::1%br-lan]:1234"));
    assert!(is_trusted_lan_ip("fd00::1"));
    assert!(is_trusted_lan_ip("::ffff:192.168.1.1"));

    // Must NOT match public IPs (including previous "172.2" prefix bug)
    assert!(!is_trusted_lan_ip("172.2.0.1"));
    assert!(!is_trusted_lan_ip("172.200.1.1"));
    assert!(!is_trusted_lan_ip("172.15.255.254"));
    assert!(!is_trusted_lan_ip("172.32.0.1"));
    assert!(!is_trusted_lan_ip("2001:4860:4860::8888"));
    assert!(!is_trusted_lan_ip("100.64.0.1"));
    assert!(!is_trusted_lan_ip(""));
}

#[test]
fn test_tailscale_web_access_auto_on_off_and_cgnat_isolation() {
    use std::net::IpAddr;

    let ts_v4: IpAddr = "100.64.12.34".parse().unwrap();
    let ts_v4_mapped: IpAddr = "::ffff:100.100.100.100".parse().unwrap();
    let ts_v6: IpAddr = "fd7a:115c:a1e0::1234".parse().unwrap();
    let public_v4: IpAddr = "8.8.8.8".parse().unwrap();
    let local_ts: Option<IpAddr> = Some("100.64.0.2".parse().unwrap());
    let local_lan: Option<IpAddr> = Some("192.168.1.1".parse().unwrap());
    let local_wan: Option<IpAddr> = Some("198.51.100.10".parse().unwrap());

    // Auto rejects WAN CGNAT when no Tailscale interface, config, or firewall zone exists
    assert!(!is_tailscale_peer_trusted(
        ts_v4, local_ts, "auto", false, false, false
    ));
    assert!(!is_tailscale_peer_trusted(
        ts_v4_mapped,
        local_ts,
        "auto",
        false,
        false,
        false
    ));

    // Auto trusts Tailscale v4 & v6 when active interface, enabled Tailscale, or firewall zone is present
    assert!(is_tailscale_peer_trusted(
        ts_v4, local_ts, "auto", true, false, false
    ));
    assert!(is_tailscale_peer_trusted(
        ts_v4, local_lan, "auto", false, true, false
    ));
    assert!(is_tailscale_peer_trusted(
        ts_v6, local_ts, "auto", false, false, true
    ));

    // Auto still rejects when the socket local endpoint is a public WAN IP
    assert!(!is_tailscale_peer_trusted(
        ts_v4, local_wan, "auto", true, true, true
    ));

    // Explicit Off blocks even active Tailscale peers; explicit On trusts subnet peers
    assert!(!is_tailscale_peer_trusted(
        ts_v4, local_ts, "0", true, true, true
    ));
    assert!(!is_tailscale_peer_trusted(
        ts_v6, local_ts, "0", true, true, true
    ));
    assert!(is_tailscale_peer_trusted(
        ts_v4, local_lan, "1", false, false, false
    ));

    // Public IPs never match Tailscale trust in any mode
    assert!(!is_tailscale_peer_trusted(
        public_v4, local_ts, "1", true, true, true
    ));

    // Firewall zone detector
    let fw_with_ts = "config zone\n\toption name 'tailscale'\n\tlist device 'tailscale0'\n";
    let fw_without_ts = "config zone\n\toption name 'lan'\n\tlist network 'lan'\n";
    assert!(has_tailscale_firewall_zone_in(Some(fw_with_ts)));
    assert!(!has_tailscale_firewall_zone_in(Some(fw_without_ts)));
    assert!(!has_tailscale_firewall_zone_in(None));
}

#[test]
fn test_settings_save_validates_and_normalizes_ipv6_fakeip_tun_and_dns_strategy() {
    let base = crate::store::GlobalSettings::default();
    let ok_payload = json!({
        "ipv6_mode": "tunnel_over_v4",
        "dns_strategy": "prefer_ipv6",
        "tailscale_web_access": "on",
        "fakeip_inet4_range": "198.18.0.0/16",
        "fakeip_inet6_range": "fd10::/48",
        "tun_inet4": "172.16.250.1/30",
        "tun_inet6": "fd20::1/126"
    });
    let updated = apply_settings_save_payload(&base, &ok_payload).expect("valid settings");
    assert_eq!(updated.ipv6_mode, "tunnel_over_v4");
    assert_eq!(updated.dns_strategy, "prefer_ipv6");
    assert_eq!(updated.tailscale_web_access, "1");
    assert_eq!(updated.fakeip_inet4_range, "198.18.0.0/16");
    assert_eq!(updated.fakeip_inet6_range, "fd10::/48");
    assert_eq!(updated.tun_inet4, "172.16.250.1/30");
    assert_eq!(updated.tun_inet6, "fd20::1/126");

    assert!(apply_settings_save_payload(&base, &json!({"ipv6_mode": "invalid_v6"})).is_err());
    assert!(
        apply_settings_save_payload(&base, &json!({"tailscale_web_access": "invalid_ts"})).is_err()
    );
    assert!(apply_settings_save_payload(&base, &json!({"dns_strategy": "bogus"})).is_err());
    assert!(
        apply_settings_save_payload(&base, &json!({"fakeip_inet4_range": "999.0.0.0/15"})).is_err()
    );
    assert!(
        apply_settings_save_payload(
            &base,
            &json!({
                "fakeip_inet6_range": "fc00::/18",
                "tun_inet6": "fc00::1/126"
            })
        )
        .is_err()
    );
}

#[test]
fn test_settings_save_maps_ui_disable_quic_enum_and_rejects_unknown_value() {
    let base = crate::store::GlobalSettings::default();

    // The UI enum is the canonical value for this key; it must map onto the
    // boolean flag plus `disable_quic_mode` instead of failing the whole schema.
    let tunneled = apply_settings_save_payload(&base, &json!({"disable_quic": "tunneled"}))
        .expect("UI enum value must be accepted");
    assert!(tunneled.disable_quic);
    assert_eq!(tunneled.disable_quic_mode, "tunneled");

    let off = apply_settings_save_payload(&base, &json!({"disable_quic": "off"}))
        .expect("UI off value must be accepted");
    assert!(!off.disable_quic);
    assert_eq!(off.disable_quic_mode, "off");

    // Point rejection: the error names the offending field and no value is written.
    let err = apply_settings_save_payload(&base, &json!({"disable_quic": "sometimes"}))
        .expect_err("unknown enum value must be rejected");
    assert!(
        err.contains("disable_quic"),
        "error must name the field: {err}"
    );

    let err = apply_settings_save_payload(&base, &json!({"disable_quic_mode": 5}))
        .expect_err("non-string mode must be rejected");
    assert!(
        err.contains("disable_quic_mode"),
        "error must name the field: {err}"
    );

    assert!(!base.disable_quic, "current settings must stay unchanged");
    assert_eq!(base.disable_quic_mode, "off");
}

#[test]
fn test_section_guest_mode_and_vpn_uri_save_validation() {
    let mut prev_sec = RoutingSection {
        id: "Main".to_string(),
        ipv6_support: "auto".to_string(),
        ..Default::default()
    };
    let without_field = br#"{"id":"Main","label":"Main","action":"proxy"}"#;
    let preserved = apply_section_save_payload(Some(&prev_sec), without_field).expect("preserve");
    assert_eq!(preserved.ipv6_support, "auto");

    let explicit_one = br#"{"id":"Main","ipv6_support":"1"}"#;
    prev_sec = apply_section_save_payload(Some(&preserved), explicit_one).expect("explicit 1");
    assert_eq!(prev_sec.ipv6_support, "1");

    let invalid_v6 = br#"{"id":"Main","ipv6_support":"prefer_v6"}"#;
    assert!(apply_section_save_payload(Some(&prev_sec), invalid_v6).is_err());

    #[cfg(feature = "parental")]
    {
        let gm_false = apply_guest_mode_save_payload(
            &GuestModeConfig::default(),
            br#"{"enabled":true,"allow_proxy":false,"guest_devices":[" 192.168.4.5 "]}"#,
        )
        .expect("guest allow_proxy=false");
        assert!(!gm_false.allow_proxy);
        assert_eq!(gm_false.guest_devices, vec!["192.168.4.5"]);

        // Omitted allow_proxy in subsequent partial save must preserve allow_proxy=false
        let gm_preserved = apply_guest_mode_save_payload(&gm_false, br#"{"isolate_lan":false}"#)
            .expect("preserve allow_proxy");
        assert!(!gm_preserved.allow_proxy);
        assert!(!gm_preserved.isolate_lan);
    }

    // Broken vpn:// link returns structured error from diagnose_amnezia_vpn_uri
    let bad_links = vec!["vpn://not-valid-base64-payload!!!".to_string()];
    assert!(validate_source_proxy_links(&bad_links).is_err());
    let plain_links =
        vec!["vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443#DE".to_string()];
    assert!(validate_source_proxy_links(&plain_links).is_ok());
}

#[test]
fn test_cgi_tachyon_sub_route_and_host_resolution() {
    assert_eq!(
        extract_router_sub_parts("/sub/tok123/client1", ""),
        Some(("tok123", Some("client1")))
    );
    assert_eq!(
        extract_router_sub_parts("/sub/tok123", ""),
        Some(("tok123", None))
    );
    assert_eq!(
        extract_router_sub_token("/sub/tok123/client1", ""),
        Some("tok123")
    );
    assert_eq!(
        extract_router_sub_token("/cgi-bin/tachyon-sub/tok123", "format=plain"),
        Some("tok123")
    );
    assert_eq!(
        extract_router_sub_token("/cgi-bin/tachyon-sub", "token=tok123&format=plain"),
        Some("tok123")
    );
    assert_eq!(
        extract_router_sub_token("/other/path", "token=tok123"),
        None
    );

    #[cfg(feature = "server-inbounds")]
    {
        let mut d = RouterStoreData::default();
        d.settings.server_subscription_host = "192.168.1.205".to_string();
        assert_eq!(
            resolve_effective_sub_host(&d, Some("127.0.0.1:1680")).as_deref(),
            Some("192.168.1.205")
        );
        assert_eq!(
            resolve_effective_sub_host(&d, Some("router.example.org:1680")).as_deref(),
            Some("192.168.1.205")
        );

        d.settings.server_subscription_host.clear();
        assert_eq!(
            resolve_effective_sub_host(&d, Some("10.0.0.1:1680")).as_deref(),
            Some("10.0.0.1:1680")
        );
    }
}

#[tokio::test]
async fn test_remediation_execute_requires_confirmation_for_config_change() {
    let dir = std::env::temp_dir().join(format!("tachyon-api-rem-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
    let core = CoreManager::new(Arc::clone(&state));

    let unconfirmed = Box::pin(execute_remediation_plan(
        &state,
        &core,
        &json!({
            "dry_run": false,
            "confirm_high_risk": false,
            "steps": [{ "fix_id": "switch_to_doh" }]
        }),
    ))
    .await;
    assert_eq!(unconfirmed["ok"], false);
    assert_eq!(unconfirmed["results"][0]["requires_confirmation"], true);
    assert_eq!(unconfirmed["results"][0]["risk_tier"], "config_change");

    let dry = Box::pin(execute_remediation_plan(
        &state,
        &core,
        &json!({
            "dry_run": true,
            "steps": [{ "fix_id": "switch_to_doh" }, { "fix_id": "trim_core_memory" }]
        }),
    ))
    .await;
    assert_eq!(dry["ok"], true);
    assert_eq!(dry["results"].as_array().unwrap().len(), 2);

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "config-history")]
#[tokio::test]
async fn test_config_history_rollback_restores_store_and_records_rollback_revision() {
    #[inline(never)]
    fn clone_store_boxed(src: &RouterStoreData) -> Box<RouterStoreData> {
        Box::new(src.clone())
    }

    Box::pin(async move {
        let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
        let dir = std::env::temp_dir().join(format!("tachyon-api-hist-{}", std::process::id()));
        let hist_dir = dir.join("history");
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
        let core = CoreManager::new(Arc::clone(&state));
        core.set_manual_stop(true);

        let (initial_mtu, mut next_store) = {
            let guard = state.data.read().await;
            (guard.settings.tun_mtu, clone_store_boxed(&guard))
        };
        next_store.settings.tun_mtu = 1380;
        transaction::commit_transaction_boxed_in_history_dir(
            &state,
            next_store,
            "save",
            Some(hist_dir.clone()),
        )
        .await
        .expect("commit changed store");
        assert_eq!(state.data.read().await.settings.tun_mtu, 1380);

        let rev_list = config_history::list_revisions_in(&hist_dir);
        assert_eq!(rev_list.len(), 1);
        let rev_id = rev_list[0].id.clone();

        let body = serde_json::to_vec(&json!({ "id": rev_id })).unwrap();
        let (status, resp) =
            rollback_config_history_boxed(&state, &core, &body, Some(hist_dir.clone())).await;
        assert_eq!(status, 200);
        assert_eq!(resp["ok"], true);
        assert_eq!(resp["restored_id"], rev_id);
        assert_eq!(resp["lkg"], false);
        assert_eq!(state.data.read().await.settings.tun_mtu, initial_mtu);

        let after_rb_list = config_history::list_revisions_in(&hist_dir);
        assert!(
            after_rb_list.iter().any(|r| r.source == "rollback"),
            "expected a 'rollback' revision to be recorded: {:?}",
            after_rb_list
        );

        // Verify LKG rollback path too
        let lkg_snap = {
            let guard = state.data.read().await;
            clone_store_boxed(&guard)
        };
        transaction::promote_to_known_good(&state.lkg_path, &lkg_snap).unwrap();
        let mut drifted = lkg_snap;
        drifted.settings.tun_mtu = 1412;
        transaction::commit_transaction_boxed_in_history_dir(
            &state,
            drifted,
            "save",
            Some(hist_dir.clone()),
        )
        .await
        .expect("commit drifted store");
        let lkg_body = serde_json::to_vec(&json!({ "target": "lkg" })).unwrap();
        let (lkg_status, lkg_resp) =
            rollback_config_history_boxed(&state, &core, &lkg_body, Some(hist_dir.clone())).await;
        assert_eq!(lkg_status, 200);
        assert_eq!(lkg_resp["lkg"], true);
        assert_eq!(state.data.read().await.settings.tun_mtu, initial_mtu);
        assert!(!state.live.read().await.lkg_observing);

        let final_revs = config_history::list_revisions_in(&hist_dir);
        assert_eq!(final_revs[0].source, "rollback");
        assert_eq!(final_revs[0].status, "working");

        let _ = std::fs::remove_dir_all(&dir);
    })
    .await;
}

#[cfg(feature = "parental")]
#[test]
fn test_guest_mode_panel_access_zero_trust_and_selected() {
    use std::collections::HashMap;

    let mut gm = crate::store::GuestModeConfig {
        enabled: true,
        mode: "inverted".to_string(),
        block_router_admin: true,
        ..Default::default()
    };

    // Empty trusted_devices must not cause self-lockout
    assert!(!is_peer_blocked_by_guest_mode(
        &gm,
        "192.168.1.99",
        None,
        false
    ));

    gm.trusted_devices = vec![
        "192.168.1.50".to_string(),
        "10.10.0.0/24".to_string(),
        "aa:bb:cc:dd:ee:11".to_string(),
    ];

    // Zero-Trust: untrusted LAN IPv4 / IPv4-mapped / IPv6 blocked
    assert!(is_peer_blocked_by_guest_mode(
        &gm,
        "192.168.1.99",
        None,
        false
    ));
    assert!(is_peer_blocked_by_guest_mode(
        &gm,
        "::ffff:192.168.1.99",
        None,
        false
    ));
    assert!(is_peer_blocked_by_guest_mode(&gm, "fd00::99", None, false));

    // Trusted IP, CIDR, IPv4-mapped trusted IP, and MAC via ARP/DHCP/registry allowed
    assert!(!is_peer_blocked_by_guest_mode(
        &gm,
        "192.168.1.50",
        None,
        false
    ));
    assert!(!is_peer_blocked_by_guest_mode(
        &gm,
        "::ffff:192.168.1.50",
        None,
        false
    ));
    assert!(!is_peer_blocked_by_guest_mode(
        &gm,
        "10.10.0.42",
        None,
        false
    ));

    let arp_raw = "IP address HW type Flags HW address Mask Device\n\
                   192.168.1.77 0x1 0x2 AA:BB:CC:DD:EE:11 * br-lan\n\
                   192.168.1.78 0x1 0x0 00:00:00:00:00:00 * br-lan\n";
    let leases_raw = "1700000000 11:22:33:44:55:66 192.168.1.80 phone *\n";
    let mut reg = HashMap::new();
    reg.insert(
        "192.168.1.81".to_string(),
        crate::store::DeviceMeta {
            ip: "192.168.1.81".to_string(),
            mac: "AA:BB:CC:DD:EE:11".to_string(),
            ..Default::default()
        },
    );
    let resolved_arp = resolve_peer_mac_from_tables("192.168.1.77", arp_raw, leases_raw, &reg);
    assert_eq!(resolved_arp.as_deref(), Some("aa:bb:cc:dd:ee:11"));
    assert!(!is_peer_blocked_by_guest_mode(
        &gm,
        "192.168.1.77",
        resolved_arp.as_deref(),
        false
    ));
    assert_eq!(
        resolve_peer_mac_from_tables("192.168.1.78", arp_raw, leases_raw, &reg),
        None
    );
    let resolved_reg = resolve_peer_mac_from_tables("192.168.1.81", arp_raw, leases_raw, &reg);
    assert!(!is_peer_blocked_by_guest_mode(
        &gm,
        "192.168.1.81",
        resolved_reg.as_deref(),
        false
    ));

    // Loopback always exempt; CGNAT 100.64.0.0/10 is exempt only when Tailscale is enabled
    assert!(!is_peer_blocked_by_guest_mode(
        &gm,
        "127.0.0.1",
        None,
        false
    ));
    assert!(!is_peer_blocked_by_guest_mode(&gm, "::1", None, false));
    assert!(!is_peer_blocked_by_guest_mode(
        &gm,
        "localhost",
        None,
        false
    ));
    assert!(is_peer_blocked_by_guest_mode(
        &gm,
        "100.64.1.2",
        None,
        false
    ));
    assert!(!is_peer_blocked_by_guest_mode(
        &gm,
        "100.64.1.2",
        None,
        true
    ));

    // "all" alias behaves identically to "inverted"
    gm.mode = "all".to_string();
    assert!(is_peer_blocked_by_guest_mode(
        &gm,
        "192.168.1.99",
        None,
        false
    ));
    assert!(!is_peer_blocked_by_guest_mode(
        &gm,
        "192.168.1.50",
        None,
        false
    ));

    // Selected mode blocks only listed guest IP/MAC and allows others
    gm.mode = "selected".to_string();
    gm.guest_devices = vec!["192.168.1.150".to_string(), "11:22:33:44:55:66".to_string()];
    assert!(is_peer_blocked_by_guest_mode(
        &gm,
        "192.168.1.150",
        None,
        false
    ));
    let guest_mac = resolve_peer_mac_from_tables("192.168.1.80", arp_raw, leases_raw, &reg);
    assert!(is_peer_blocked_by_guest_mode(
        &gm,
        "192.168.1.80",
        guest_mac.as_deref(),
        false
    ));
    assert!(!is_peer_blocked_by_guest_mode(
        &gm,
        "192.168.1.99",
        None,
        false
    ));

    // block_router_admin = false allows all peers
    gm.block_router_admin = false;
    assert!(!is_peer_blocked_by_guest_mode(
        &gm,
        "192.168.1.150",
        None,
        false
    ));
}

#[test]
fn test_format_response_head_omits_content_headers_for_204_and_304() {
    let head_204 = format_response_head(204, "No Content", "application/json", 0);
    assert!(head_204.starts_with("HTTP/1.1 204 No Content\r\n"));
    assert!(!head_204.contains("Content-Length"));
    assert!(!head_204.contains("Content-Type"));

    let head_304 = format_response_head(304, "Not Modified", "text/plain", 0);
    assert!(!head_304.contains("Content-Length"));
    assert!(!head_304.contains("Content-Type"));

    let head_200 = format_response_head(200, "OK", "application/json", 16);
    assert!(head_200.contains("Content-Type: application/json\r\n"));
    assert!(head_200.contains("Content-Length: 16\r\n"));
}

#[test]
fn test_should_use_dual_stack_v6_bind() {
    assert!(should_use_dual_stack_v6_bind("0.0.0.0", Some("0\n")));
    assert!(!should_use_dual_stack_v6_bind("0.0.0.0", Some("1\n")));
    assert!(!should_use_dual_stack_v6_bind("0.0.0.0", None));
    assert!(!should_use_dual_stack_v6_bind("192.168.1.1", Some("0\n")));
}

#[tokio::test]
async fn test_bind_panel_listener_retries_until_port_released() {
    let initial = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = initial.local_addr().unwrap().port();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(80)).await;
        drop(initial);
    });
    let (rebound, addr) =
        bind_panel_listener_with_retry_config("127.0.0.1", port, 10, Duration::from_millis(40))
            .await
            .expect("rebind should succeed once port is released");
    assert_eq!(rebound.local_addr().unwrap().port(), port);
    assert_eq!(addr, format!("127.0.0.1:{port}"));
}

#[cfg(feature = "adguard-hosts")]
#[test]
fn test_dns_block_stats_endpoint_requires_auth_and_filters_period() {
    std::thread::Builder::new()
        .name("api-dns-stats-test".to_string())
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(Box::pin(async move {
                let _test_uci_guard =
                    crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
                use tokio::io::{AsyncReadExt, AsyncWriteExt};

                let dir = std::env::temp_dir()
                    .join(format!("tachyon-api-dnsstats-{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&dir);
                let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
                let ui_dir = dir.join("ui");
                std::fs::create_dir_all(&ui_dir).unwrap();
                std::fs::write(
                    ui_dir.join("index.html"),
                    "<!doctype html><html><body><div id=\"app\"></div></body></html>",
                )
                .unwrap();
                *state.ui_dir_override.write().unwrap() = Some(ui_dir);
                {
                    let mut sessions = state.sessions.write().await;
                    sessions.insert(
                        "tok-dns-stats".to_string(),
                        crate::store::unix_now_secs() + 3600,
                    );
                }
                let core = CoreManager::new(Arc::clone(&state));

                let client_ip = format!("10.99.88.{}", std::process::id() % 200 + 10);
                crate::adguard_hosts::ingest_dns_block_events_in(
                    &crate::store::runtime_state_dir(),
                    vec![crate::adguard_hosts::DnsBlockEvent {
                        timestamp_unix: crate::store::unix_now_secs(),
                        client_ip: client_ip.clone(),
                        client_name: "test-pc".to_string(),
                        domain: "ads.example.org".to_string(),
                        matched_rule: "||ads.example.org^".to_string(),
                        list_source: "https://example.org/adguard.txt".to_string(),
                    }],
                )
                .unwrap();

                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();

                let send_http = |req: String| {
                    let st = Arc::clone(&state);
                    let cr = Arc::clone(&core);
                    let l_ref = &listener;
                    async move {
                        let accept_fut = l_ref.accept();
                        let connect_fut = tokio::net::TcpStream::connect(addr);
                        let (srv_res, cli_res) = tokio::join!(accept_fut, connect_fut);
                        let (srv_stream, _) = srv_res.unwrap();
                        let mut cli_stream = cli_res.unwrap();
                        let h = tokio::task::spawn_local(Box::pin(async move {
                            let _ =
                                Box::pin(handle_conn(srv_stream, &st, &cr, "203.0.113.10", None))
                                    .await;
                        }));
                        cli_stream.write_all(req.as_bytes()).await.unwrap();
                        cli_stream.shutdown().await.unwrap();
                        let mut buf = Vec::new();
                        cli_stream.read_to_end(&mut buf).await.unwrap();
                        let _ = h.await;
                        String::from_utf8_lossy(&buf).into_owned()
                    }
                };

                let local = tokio::task::LocalSet::new();
                local
                    .run_until(async move {
                        // 1. Unauthenticated request must return 401.
                        let unauth_resp = send_http(
                            "GET /api/dns/block-stats?period=1h HTTP/1.1\r\nHost: 192.168.1.1\r\nConnection: close\r\n\r\n"
                                .to_string(),
                        )
                        .await;
                        assert!(
                            unauth_resp.starts_with("HTTP/1.1 401 "),
                            "got: {unauth_resp}"
                        );

                        // 2. Authenticated request with period=1h returns 200 + ingested client event.
                        let ok_resp = send_http(
                            "GET /api/dns/block-stats?period=1h HTTP/1.1\r\nHost: 192.168.1.1\r\nAuthorization: Bearer tok-dns-stats\r\nConnection: close\r\n\r\n"
                                .to_string(),
                        )
                        .await;
                        assert!(ok_resp.starts_with("HTTP/1.1 200 "), "got: {ok_resp}");
                        let body = ok_resp.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
                        let parsed: Value = serde_json::from_str(body).unwrap();
                        assert_eq!(parsed["ok"], true);
                        assert_eq!(parsed["period"], "1h");
                        assert!(parsed["clients"].as_array().unwrap().iter().any(|c| {
                            c["client_ip"] == client_ip
                                && c["blocked_count"].as_u64().unwrap_or(0) >= 1
                                && c["top_domains"]
                                    .as_array()
                                    .unwrap()
                                    .iter()
                                    .any(|d| d["matched_rule"] == "||ads.example.org^")
                        }));

                        // 3. Invalid period returns 400.
                        let bad_resp = send_http(
                            "GET /api/dns/block-stats?period=invalid HTTP/1.1\r\nHost: 192.168.1.1\r\nAuthorization: Bearer tok-dns-stats\r\nConnection: close\r\n\r\n"
                                .to_string(),
                        )
                        .await;
                        assert!(bad_resp.starts_with("HTTP/1.1 400 "), "got: {bad_resp}");
                    })
                    .await;

                let _ = std::fs::remove_dir_all(&dir);
            }));
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn test_compute_request_body_end_rejects_usize_max_overflow() {
    assert_eq!(
        compute_request_body_end(120, usize::MAX, MAX_REQ_BYTES),
        None
    );
    assert_eq!(
        compute_request_body_end(120, usize::MAX - 10, MAX_REQ_BYTES),
        None
    );
    assert_eq!(
        compute_request_body_end(MAX_REQ_BYTES - 10, 20, MAX_REQ_BYTES),
        None
    );
    assert_eq!(compute_request_body_end(120, 64, MAX_REQ_BYTES), Some(184));
}

#[test]
fn test_request_origin_guard_and_cors() {
    let cors = vec!["https://panel.example.org:8443".to_string()];
    assert!(is_request_origin_allowed(
        "POST",
        Some("192.168.1.1:1680"),
        Some("http://192.168.1.1:1680"),
        None,
        &[]
    ));
    assert!(!is_request_origin_allowed(
        "POST",
        Some("192.168.1.1:1680"),
        Some("https://evil.example"),
        None,
        &[]
    ));
    assert!(!is_request_origin_allowed(
        "POST",
        Some("192.168.1.1:1680"),
        None,
        Some("https://evil.example/csrf.html"),
        &[]
    ));
    assert!(is_request_origin_allowed(
        "POST",
        Some("192.168.1.1:1680"),
        Some("https://panel.example.org:8443"),
        None,
        &cors
    ));
    assert!(!is_request_origin_allowed(
        "GET",
        Some("bad host/path"),
        None,
        None,
        &[]
    ));
    assert!(host_matches_cors("https://panel.example.org:8443", &cors));
    assert!(!host_matches_cors("https://evil.example", &[]));
}

#[test]
fn test_bootstrap_redacts_internal_auth_and_bot_secrets() {
    let mut store = RouterStoreData::default();
    store.settings.admin_pass_hash = "hash123".to_string();
    store.settings.admin_pass_salt = "salt123".to_string();
    store.settings.session_secret = "sess123".to_string();
    store.settings.clash_api_secret = "clash123".to_string();
    store.settings.agent_api_token = "agent123".to_string();
    store.settings.ai_doctor_api_key = "ai123".to_string();
    store.settings.server_subscription_token = "sub123".to_string();
    #[cfg(feature = "tg-bot")]
    {
        store.telegram.bot_token = "123:ABC".to_string();
        store.telegram.webhook_secret = "whsec".to_string();
        store
            .telegram
            .managed_routers
            .push(crate::store::ManagedRouter {
                api_token: "mr_tok".to_string(),
                ..Default::default()
            });
    }
    #[cfg(not(feature = "tg-bot"))]
    {
        store.telegram = json!({
            "bot_token": "123:ABC",
            "webhook_secret": "whsec",
            "managed_routers": [{ "api_token": "mr_tok" }]
        });
    }

    let redacted = redact_store_for_bootstrap(&store);
    assert!(redacted["settings"].get("admin_pass_hash").is_none());
    assert!(redacted["settings"].get("admin_pass_salt").is_none());
    assert!(redacted["settings"].get("session_secret").is_none());
    assert_eq!(redacted["settings"]["clash_api_secret"], "[REDACTED]");
    assert_eq!(redacted["settings"]["agent_api_token"], "[REDACTED]");
    assert_eq!(redacted["settings"]["ai_doctor_api_key"], "[REDACTED]");
    assert_eq!(
        redacted["settings"]["server_subscription_token"],
        "[REDACTED]"
    );
    assert_eq!(redacted["telegram"]["bot_token"], "[REDACTED]");
    assert_eq!(redacted["telegram"]["webhook_secret"], "[REDACTED]");
    assert_eq!(
        redacted["telegram"]["managed_routers"][0]["api_token"],
        "[REDACTED]"
    );
}

#[test]
fn test_settings_save_blocks_core_bin_path_and_password_hash_override() {
    let base = crate::store::GlobalSettings {
        ai_doctor_api_key: "keep-me".to_string(),
        ..Default::default()
    };
    let payload = json!({
        "core_bin_path": "/tmp/evil",
        "core_config_path": "/tmp/evil.json",
        "admin_pass_hash": "forged_hash",
        "admin_pass_salt": "forged_salt",
        "session_secret": "forged_sess",
        "agent_api_token": "forged_tok",
        "clash_api_secret": "forged_clash",
        "server_subscription_token": "forged_sub",
        "ai_doctor_api_key": "[REDACTED]"
    });
    let updated = apply_settings_save_payload(&base, &payload).expect("save succeeds");
    assert_eq!(updated.core_bin_path, base.core_bin_path);
    assert_eq!(updated.core_config_path, base.core_config_path);
    assert_eq!(updated.admin_pass_hash, base.admin_pass_hash);
    assert_eq!(updated.admin_pass_salt, base.admin_pass_salt);
    assert_eq!(updated.session_secret, base.session_secret);
    assert_eq!(updated.agent_api_token, base.agent_api_token);
    assert_eq!(updated.clash_api_secret, base.clash_api_secret);
    assert_eq!(
        updated.server_subscription_token,
        base.server_subscription_token
    );
    assert_eq!(updated.ai_doctor_api_key, "keep-me");
}

#[cfg(feature = "tg-bot")]
#[test]
fn test_telegram_save_preserves_redacted_secrets_and_validates_fields() {
    let prev = TgBotConfig {
        bot_token: "123456:real-bot-secret".to_string(),
        webhook_secret: "wh-real-secret".to_string(),
        managed_routers: vec![crate::store::ManagedRouter {
            id: "r1".to_string(),
            name: "Main".to_string(),
            url: "http://192.168.1.2:1680".to_string(),
            api_token: "router-real-tok".to_string(),
            enabled: true,
        }],
        ..Default::default()
    };

    let payload = json!({
        "enabled": true,
        "bot_token": "[REDACTED]",
        "webhook_secret": "[REDACTED]",
        "admin_ids": [101, 101, 0, 202],
        "quiet_hours_enabled": true,
        "quiet_hours_start": "23:00",
        "quiet_hours_end": "07:30",
        "fallback_socks": "socks5h://user:pass@10.0.0.2:1080",
        "managed_routers": [{
            "id": "r1",
            "name": "Main",
            "url": "http://192.168.1.2:1680",
            "api_token": "[REDACTED]",
            "enabled": true
        }]
    });
    let saved = prepare_telegram_save_config(&prev, payload.to_string().as_bytes())
        .expect("valid redacted save succeeds");
    assert_eq!(saved.bot_token, "123456:real-bot-secret");
    assert_eq!(saved.webhook_secret, "wh-real-secret");
    assert_eq!(saved.admin_ids, vec![101, 202]);
    assert_eq!(saved.managed_routers[0].api_token, "router-real-tok");

    let bad_quiet = json!({
        "quiet_hours_enabled": true,
        "quiet_hours_start": "25:99",
        "quiet_hours_end": "07:00"
    });
    assert!(prepare_telegram_save_config(&prev, bad_quiet.to_string().as_bytes()).is_err());

    let bad_socks = json!({
        "fallback_socks": "127.0.0.1:0\nbad"
    });
    assert!(prepare_telegram_save_config(&prev, bad_socks.to_string().as_bytes()).is_err());
}

#[test]
fn test_login_rate_limiter_blocks_after_five_failures() {
    let map = std::sync::Mutex::new(std::collections::HashMap::new());
    let ip = "192.168.1.50";
    for _ in 0..5 {
        assert!(check_login_rate_limit(&map, ip, 1000));
        record_login_attempt(&map, ip, 1000, true);
    }
    assert!(!check_login_rate_limit(&map, ip, 1020));
    assert!(check_login_rate_limit(&map, ip, 1061));
    record_login_attempt(&map, ip, 1061, false);
    assert!(check_login_rate_limit(&map, ip, 1062));
}

#[test]
fn test_sub_auth_and_clash_connection_id_validation() {
    #[cfg(feature = "server-inbounds")]
    {
        assert!(!is_router_sub_authorized("", ""));
        assert!(!is_router_sub_authorized("anything", ""));
        assert!(!is_router_sub_authorized("wrong", "sub-secret"));
        assert!(is_router_sub_authorized("sub-secret", "sub-secret"));
    }

    assert!(is_safe_clash_connection_id("conn-123_abc:443"));
    assert!(!is_safe_clash_connection_id(""));
    assert!(!is_safe_clash_connection_id("../rules"));
    assert!(!is_safe_clash_connection_id("foo/bar"));
    assert!(!is_safe_clash_connection_id("foo?timeout=1"));
    assert!(!is_safe_clash_connection_id("foo bar"));
}

#[test]
fn test_panel_auth_blocks_lan_without_session_allows_ipc_and_switches_modes() {
    std::thread::Builder::new()
        .name("api-panel-auth-test".to_string())
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(Box::pin(async move {
                let _test_uci_guard =
                    crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
                use tokio::io::{AsyncReadExt, AsyncWriteExt};

                let dir = std::env::temp_dir().join(format!(
                    "tachyon-api-panelauth-{}-{:08x}",
                    std::process::id(),
                    rand::random::<u32>()
                ));
                let _ = std::fs::remove_dir_all(&dir);
                let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
                let ui_dir = dir.join("ui");
                std::fs::create_dir_all(&ui_dir).unwrap();
                std::fs::write(
                    ui_dir.join("index.html"),
                    "<!doctype html><html><body><div id=\"app\"></div></body></html>",
                )
                .unwrap();
                *state.ui_dir_override.write().unwrap() = Some(ui_dir);
                {
                    let mut d = state.data.write().await;
                    d.settings.panel_auth_enabled = true;
                    d.settings.panel_auth_mode = "custom".to_string();
                    d.settings.admin_user = "routerop".to_string();
                    let salt = crypto_gen::generate_hex(8);
                    d.settings.admin_pass_hash = crypto_gen::hash_password("secret-123", &salt);
                    d.settings.admin_pass_salt = salt;
                }
                let core = CoreManager::new(Arc::clone(&state));
                let (listener, _bound) =
                    bind_panel_listener_with_retry("127.0.0.1", 0).await.unwrap();
                let addr = listener.local_addr().unwrap();

                let send_lan = |req: String| {
                    let st = Arc::clone(&state);
                    let cr = Arc::clone(&core);
                    let l_ref = &listener;
                    async move {
                        let accept_fut = l_ref.accept();
                        let connect_fut = tokio::net::TcpStream::connect(addr);
                        let (srv_res, cli_res) = tokio::join!(accept_fut, connect_fut);
                        let (srv_stream, _) = srv_res.unwrap();
                        let mut cli_stream = cli_res.unwrap();
                        let h = tokio::task::spawn_local(Box::pin(async move {
                            let _ = Box::pin(handle_conn(
                                srv_stream,
                                &st,
                                &cr,
                                "192.168.1.50",
                                Some("192.168.1.1".parse().unwrap()),
                            ))
                            .await;
                        }));
                        cli_stream.write_all(req.as_bytes()).await.unwrap();
                        cli_stream.shutdown().await.unwrap();
                        let mut buf = Vec::new();
                        cli_stream.read_to_end(&mut buf).await.unwrap();
                        let _ = h.await;
                        String::from_utf8_lossy(&buf).into_owned()
                    }
                };

                let ipc_tok = state.local_ipc_token.clone();
                let local = tokio::task::LocalSet::new();
                local
                    .run_until(async move {
                        // 1. LAN without session gets standalone SPA on GET /, 302 on /yacd, 401 on /api/status, 302 on /v2/*
                        let root_resp = send_lan(
                            "GET / HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nConnection: close\r\n\r\n"
                                .to_string(),
                        )
                        .await;
                        assert!(root_resp.starts_with("HTTP/1.1 200 "), "{root_resp}");
                        assert!(root_resp.contains("<div id=\"app\"></div>"));

                        let v2_resp = send_lan(
                            "GET /v2/settings?tab=dns HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nConnection: close\r\n\r\n"
                                .to_string(),
                        )
                        .await;
                        assert!(v2_resp.starts_with("HTTP/1.1 302 "), "{v2_resp}");
                        assert!(v2_resp.contains("Location: /settings?tab=dns\r\n"), "{v2_resp}");

                        let yacd_resp = send_lan(
                            "GET /yacd/ HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nConnection: close\r\n\r\n"
                                .to_string(),
                        )
                        .await;
                        assert!(yacd_resp.starts_with("HTTP/1.1 302 "), "{yacd_resp}");

                        let api_unauth = send_lan(
                            "GET /api/status HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nConnection: close\r\n\r\n"
                                .to_string(),
                        )
                        .await;
                        assert!(api_unauth.starts_with("HTTP/1.1 401 "), "{api_unauth}");

                        // 2. Local IPC token bypasses browser auth for CLI forwarding
                        let ipc_resp = send_lan(format!(
                            "GET /api/auth/status HTTP/1.1\r\nHost: 127.0.0.1:1680\r\nX-Tachyon-Local-Token: {ipc_tok}\r\nConnection: close\r\n\r\n"
                        ))
                        .await;
                        assert!(ipc_resp.contains("\"authenticated\":true"), "{ipc_resp}");

                        // 3. Login with wrong & right custom credentials
                        let bad_body = r#"{"username":"routerop","password":"wrong"}"#;
                        let bad_login = send_lan(format!(
                            "POST /api/login HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            bad_body.len(),
                            bad_body
                        ))
                        .await;
                        assert!(bad_login.starts_with("HTTP/1.1 401 "), "{bad_login}");

                        let ok_body = r#"{"username":"routerop","password":"secret-123"}"#;
                        let ok_login = send_lan(format!(
                            "POST /api/login HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            ok_body.len(),
                            ok_body
                        ))
                        .await;
                        assert!(ok_login.starts_with("HTTP/1.1 200 "), "{ok_login}");
                        assert!(ok_login.contains("Set-Cookie: tachyon_session="));
                        let login_json: Value = serde_json::from_str(
                            ok_login.split_once("\r\n\r\n").unwrap().1,
                        )
                        .unwrap();
                        let cookie_tok = login_json["token"].as_str().unwrap().to_string();

                        // Authenticated LAN GET / returns standalone SPA shell
                        let authed_root = send_lan(format!(
                            "GET / HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nCookie: tachyon_session={cookie_tok}\r\nConnection: close\r\n\r\n"
                        ))
                        .await;
                        assert!(authed_root.starts_with("HTTP/1.1 200 "), "{authed_root}");
                        assert!(authed_root.contains("<div id=\"app\"></div>"));

                        // 4. Switch credentials -> reject wrong current password, accept valid switch to LuCI, logout revokes
                        let bad_switch = r#"{"current_password":"nope","mode":"luci"}"#;
                        let bad_sw_resp = send_lan(format!(
                            "POST /api/auth/credentials HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nCookie: tachyon_session={cookie_tok}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            bad_switch.len(),
                            bad_switch
                        ))
                        .await;
                        assert!(bad_sw_resp.starts_with("HTTP/1.1 403 "), "{bad_sw_resp}");

                        let disable_auth = r#"{"current_password":"secret-123","auth_enabled":false,"mode":"luci"}"#;
                        let ok_sw_resp = send_lan(format!(
                            "POST /api/auth/credentials HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nCookie: tachyon_session={cookie_tok}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            disable_auth.len(),
                            disable_auth
                        ))
                        .await;
                        assert!(ok_sw_resp.starts_with("HTTP/1.1 200 "), "{ok_sw_resp}");
                        assert!(ok_sw_resp.contains("\"auth_enabled\":false"));
                        assert!(ok_sw_resp.contains("\"auth_mode\":\"luci\""));

                        let logout_resp = send_lan(format!(
                            "POST /api/logout HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nCookie: tachyon_session={cookie_tok}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        ))
                        .await;
                        assert!(logout_resp.starts_with("HTTP/1.1 200 "), "{logout_resp}");
                        assert!(logout_resp.contains("Max-Age=0"));

                        // 5. With auth disabled, LAN without session can load SPA directly
                        let lan_open = send_lan(
                            "GET / HTTP/1.1\r\nHost: 192.168.1.1:1680\r\nConnection: close\r\n\r\n"
                                .to_string(),
                        )
                        .await;
                        assert!(lan_open.contains("<div id=\"app\"></div>"));
                    })
                    .await;

                let _ = std::fs::remove_dir_all(&dir);
            }));
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn resolve_v2_redirect_location_handles_root_and_subpaths() {
    assert_eq!(resolve_v2_redirect_location("/v2", ""), Some("/".into()));
    assert_eq!(resolve_v2_redirect_location("/v2/", ""), Some("/".into()));
    assert_eq!(
        resolve_v2_redirect_location("/v2/settings", "tab=dns"),
        Some("/settings?tab=dns".into())
    );
    assert_eq!(
        resolve_v2_redirect_location("/v2/outbounds/", ""),
        Some("/outbounds/".into())
    );
    assert_eq!(resolve_v2_redirect_location("/api/status", ""), None);
    assert_eq!(resolve_v2_redirect_location("/v20/test", ""), None);
}

#[test]
fn parse_exit_country_query_supports_refresh_and_encoded_node() {
    assert_eq!(parse_exit_country_query(""), (false, None));
    assert_eq!(parse_exit_country_query("refresh=1"), (true, None));
    assert_eq!(
        parse_exit_country_query("refresh=true&node=NL%20Fast%2B1"),
        (true, Some("NL Fast+1".to_string()))
    );
    assert_eq!(
        parse_exit_country_query("node=DE-01&refresh=0"),
        (false, Some("DE-01".to_string()))
    );
}

#[test]
fn apply_settings_save_validates_entware_dns_fields() {
    let base = crate::store::GlobalSettings::default();
    let ok_num = apply_settings_save_payload(
        &base,
        &json!({ "entware_dns_mode": "override", "entware_dns_port": 5353 }),
    )
    .expect("valid numeric entware dns settings");
    assert_eq!(ok_num.entware_dns_mode, "override");
    assert_eq!(ok_num.entware_dns_port, 5353);

    let ok_str = apply_settings_save_payload(
        &base,
        &json!({ "entware_dns_mode": "REDIRECT", "entware_dns_port": "1053" }),
    )
    .expect("valid string entware dns settings");
    assert_eq!(ok_str.entware_dns_mode, "redirect");
    assert_eq!(ok_str.entware_dns_port, 1053);

    assert!(apply_settings_save_payload(&base, &json!({ "entware_dns_mode": "invalid" })).is_err());
    assert!(apply_settings_save_payload(&base, &json!({ "entware_dns_port": 0 })).is_err());
    assert!(apply_settings_save_payload(&base, &json!({ "entware_dns_port": 70000 })).is_err());
}

#[test]
fn test_parse_request_line_splits_method_path_and_query_without_changing_values() {
    let request = "POST /api/diagnostics/doctor?scope=routes&refresh=1 HTTP/1.1";
    assert_eq!(
        parse_request_line(request),
        ("POST", "/api/diagnostics/doctor", "scope=routes&refresh=1")
    );
    assert_eq!(parse_request_line(""), ("GET", "/", ""));
    assert_eq!(parse_request_line("PATCH"), ("PATCH", "/", ""));
}

#[test]
fn test_parse_header_is_case_insensitive_and_borrows_trimmed_value() {
    let head = "GET / HTTP/1.1\r\nHost: 192.168.1.1\r\nx-token-extra: skip\r\nX-TOKEN:   abc-123  \r\nEmpty:\r\n";
    assert_eq!(parse_header(head, "host"), Some("192.168.1.1"));
    assert_eq!(parse_header(head, "x-token"), Some("abc-123"));
    assert_eq!(parse_header(head, "empty"), Some(""));
    assert_eq!(parse_header(head, "missing"), None);
}

#[test]
fn test_extract_token_borrows_bearer_and_cookie_values() {
    let bearer = "GET / HTTP/1.1\r\nAuthorization: Bearer bearer-token\r\n";
    assert_eq!(extract_token(bearer), "bearer-token");

    let cookie = "GET / HTTP/1.1\r\nCookie: theme=dark; tachyon_session=cookie-token\r\n";
    assert_eq!(extract_token(cookie), "cookie-token");

    assert_eq!(extract_token("GET / HTTP/1.1"), "");
}

#[tokio::test]
async fn test_quick_fix_extracts_codes_string_and_array_for_fix_dnsmasq() {
    assert_eq!(
        extract_quick_fix_id(&json!({"codes": "fix_dnsmasq"})),
        "fix_dnsmasq"
    );
    assert_eq!(
        extract_quick_fix_id(&json!({"codes": ["fix_dnsmasq"]})),
        "fix_dnsmasq"
    );
    assert_eq!(
        extract_quick_fix_id(&json!({"codes": ["fix_dnsmasq", "fix_resolv_symlink"]})),
        "fix_dnsmasq,fix_resolv_symlink"
    );
    assert_eq!(
        extract_quick_fix_id(&json!({"code": "fix_dnsmasq"})),
        "fix_dnsmasq"
    );
    assert_eq!(
        extract_quick_fix_id(&json!({"fix_id": "fix_dnsmasq"})),
        "fix_dnsmasq"
    );
    assert_eq!(extract_quick_fix_id(&json!({})), "heal_network_stack");

    assert!(diagnostics::is_known_quick_fix("fix_dnsmasq"));
    assert!(diagnostics::is_known_quick_fix(
        "fix_dnsmasq,fix_resolv_symlink"
    ));

    let dir = std::env::temp_dir().join(format!(
        "tachyon-test-quick-fix-codes-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::create_dir_all(&dir);
    let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
    let core = CoreManager::new(Arc::clone(&state));
    let fix_id = extract_quick_fix_id(&json!({"codes": "fix_dnsmasq"}));
    let res = diagnostics::apply_quick_fix_verified(&state, &core, &fix_id, true, true)
        .await
        .expect("dry_run fix_dnsmasq must succeed");
    assert!(res.ok);
    assert_eq!(res.fix_id, "fix_dnsmasq");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_settings_save_luci_launcher_url_and_auto_open_validation() {
    let base = crate::store::GlobalSettings::default();
    let saved = apply_settings_save_payload(
        &base,
        &json!({
            "luci_launcher_url": "HTTPS://panel.example.com/tachyon",
            "luci_launcher_auto_open": false
        }),
    )
    .expect("valid HTTPS LuCI launcher settings must be accepted");
    assert_eq!(saved.luci_launcher_url, "https://panel.example.com/tachyon");
    assert!(!saved.luci_launcher_auto_open);

    let saved_str_flag = apply_settings_save_payload(
        &saved,
        &json!({
            "luci_launcher_url": "",
            "luci_launcher_auto_open": "1"
        }),
    )
    .expect("empty launcher URL and string boolean flag must be accepted");
    assert_eq!(saved_str_flag.luci_launcher_url, "");
    assert!(saved_str_flag.luci_launcher_auto_open);

    assert!(
        apply_settings_save_payload(
            &base,
            &json!({ "luci_launcher_url": "javascript:alert(1)" })
        )
        .is_err()
    );
    assert!(
        apply_settings_save_payload(
            &base,
            &json!({ "luci_launcher_url": "https://bad host.com" })
        )
        .is_err()
    );
}

#[test]
fn test_api_temp_overrides_routes_full_vs_light() {
    std::thread::Builder::new()
        .name("api-temp-ov-test".to_string())
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(Box::pin(async move {
                let _test_uci_guard =
                    crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
                use tokio::io::{AsyncReadExt, AsyncWriteExt};

                let dir = std::env::temp_dir().join(format!(
                    "tachyon-api-temp-ov-{}-{:08x}",
                    std::process::id(),
                    rand::random::<u32>()
                ));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                let sec_id =
                    format!("api_ov_{}_{:06x}", std::process::id(), rand::random::<u32>());

                let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
                let ui_dir = dir.join("ui");
                std::fs::create_dir_all(&ui_dir).unwrap();
                std::fs::write(
                    ui_dir.join("index.html"),
                    "<!doctype html><html><body><div id=\"app\"></div></body></html>",
                )
                .unwrap();
                *state.ui_dir_override.write().unwrap() = Some(ui_dir);
                {
                    let mut d = state.data.write().await;
                    d.settings.panel_auth_enabled = false;
                    d.outbound_sources = vec![crate::store::OutboundSource {
                        id: "src_api".to_string(),
                        enabled: true,
                        name: "ApiNodes".to_string(),
                        source_type: "proxy_links".to_string(),
                        proxy_links: vec![
                            "vless://11111111-2222-4333-8444-555555555555@198.51.100.10:443#Node-Base".to_string(),
                            "vless://11111111-2222-4333-8444-555555555555@198.51.100.11:443#Node-JP".to_string(),
                        ],
                        cached_nodes: [
                            ("Node-Base", "198.51.100.10"),
                            ("Node-JP", "198.51.100.11"),
                        ]
                        .into_iter()
                        .map(|(tag, ip)| crate::store::ParsedProxyNode {
                            tag: tag.to_string(),
                            protocol: "vless".to_string(),
                            server: ip.to_string(),
                            server_port: 443,
                            raw_uri: format!("vless://11111111-2222-4333-8444-555555555555@{ip}:443#{tag}"),
                            outbound_json: serde_json::json!({
                                "type": "vless",
                                "tag": tag,
                                "server": ip,
                                "server_port": 443,
                                "uuid": "11111111-2222-4333-8444-555555555555"
                            }),
                            ..Default::default()
                        })
                        .collect(),
                        ..Default::default()
                    }];
                    d.sections = vec![crate::store::RoutingSection {
                        id: sec_id.clone(),
                        enabled: true,
                        label: "ApiSec".to_string(),
                        action: "proxy".to_string(),
                        connection_type: "proxy".to_string(),
                        outbound_source_refs: vec!["src_api".to_string()],
                        active_selected_tag: "Node-Base".to_string(),
                        ..Default::default()
                    }];
                }
                let core = Arc::new(CoreManager::new(Arc::clone(&state)));
                let (listener, _bound) =
                    bind_panel_listener_with_retry("127.0.0.1", 0).await.unwrap();
                let addr = listener.local_addr().unwrap();

                let send_req = |method: &str, path: &str, body: &str| {
                    let st = Arc::clone(&state);
                    let cr = Arc::clone(&core);
                    let l_ref = &listener;
                    let req = format!(
                        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    async move {
                        let (srv_res, cli_res) =
                            tokio::join!(l_ref.accept(), tokio::net::TcpStream::connect(addr));
                        let (srv_stream, _) = srv_res.unwrap();
                        let mut cli_stream = cli_res.unwrap();
                        let h = tokio::task::spawn_local(Box::pin(async move {
                            let _ = Box::pin(handle_conn(
                                srv_stream,
                                &st,
                                &cr,
                                "127.0.0.1",
                                None,
                            ))
                            .await;
                        }));
                        cli_stream.write_all(req.as_bytes()).await.unwrap();
                        cli_stream.shutdown().await.unwrap();
                        let mut buf = Vec::new();
                        cli_stream.read_to_end(&mut buf).await.unwrap();
                        let _ = h.await;
                        String::from_utf8_lossy(&buf).into_owned()
                    }
                };

                #[cfg(feature = "monitoring-full")]
                let state_chk = Arc::clone(&state);
                let local = tokio::task::LocalSet::new();
                local
                    .run_until(async {
                        #[cfg(not(feature = "monitoring-full"))]
                        {
                            let r_get = send_req("GET", "/api/routing/temp-overrides", "").await;
                            assert!(r_get.starts_with("HTTP/1.1 404 "), "{r_get}");
                            let r_post =
                                send_req("POST", "/api/routing/temp-overrides", "{}").await;
                            assert!(r_post.starts_with("HTTP/1.1 404 "), "{r_post}");
                            let r_clr =
                                send_req("POST", "/api/routing/temp-overrides/clear", "{}")
                                    .await;
                            assert!(r_clr.starts_with("HTTP/1.1 404 "), "{r_clr}");
                        }

                        #[cfg(feature = "monitoring-full")]
                        {
                            let bad_json = send_req(
                                "POST",
                                "/api/routing/temp-overrides",
                                &format!(r#"{{"section_id":"{sec_id}","target_tag":"Node-JP","ttl_secs":"bad"}}"#),
                            )
                            .await;
                            assert!(bad_json.starts_with("HTTP/1.1 400 "), "{bad_json}");

                            let low_ttl = send_req(
                                "POST",
                                "/api/routing/temp-overrides",
                                &format!(r#"{{"section_id":"{sec_id}","target_tag":"Node-JP","ttl_secs":59}}"#),
                            )
                            .await;
                            assert!(low_ttl.starts_with("HTTP/1.1 400 "), "{low_ttl}");

                            let ok_set = send_req(
                                "POST",
                                "/api/routing/temp-overrides",
                                &format!(r#"{{"section_id":"{sec_id}","target_tag":"Node-JP","ttl_secs":300,"reason":"api_test"}}"#),
                            )
                            .await;
                            assert!(ok_set.starts_with("HTTP/1.1 200 "), "{ok_set}");
                            assert!(ok_set.contains("Node-JP"));
                            assert_eq!(
                                state_chk.data.read().await.sections[0].active_selected_tag,
                                "Node-Base"
                            );

                            let got = send_req("GET", "/api/routing/temp-overrides", "").await;
                            assert!(got.starts_with("HTTP/1.1 200 "), "{got}");
                            assert!(got.contains(&sec_id));

                            let cleared = send_req(
                                "POST",
                                "/api/routing/temp-overrides/clear",
                                &format!(r#"{{"section_id":"{sec_id}"}}"#),
                            )
                            .await;
                            assert!(cleared.starts_with("HTTP/1.1 200 "), "{cleared}");
                            let _ = crate::temp_overrides::cancel_override_for_state(
                                &state_chk, &sec_id,
                            );
                        }
                    })
                    .await;

                let _ = std::fs::remove_dir_all(&dir);
            }));
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn test_recovery_bundle_export_redact_and_verify_tamper() {
    let mut store = RouterStoreData::default();
    store.settings.admin_pass_hash = "superhash".to_string();
    store.settings.admin_pass_salt = "supersalt".to_string();
    store.settings.ai_doctor_api_key = "sk-test-secret-123".to_string();

    let redacted = build_recovery_bundle_payload(
        &store,
        std::path::Path::new("/nonexistent/tachyon.yaml"),
        false,
    );
    let serialized_redacted = serde_json::to_string(&redacted).unwrap();
    assert!(!serialized_redacted.contains("superhash"));
    assert!(!serialized_redacted.contains("sk-test-secret-123"));
    assert!(serialized_redacted.contains("[REDACTED]"));

    let verified = verify_recovery_bundle_payload(&redacted);
    assert_eq!(verified["valid"], Value::Bool(true));
    assert_eq!(verified["manifest_valid"], Value::Bool(true));

    let mut tampered = redacted.clone();
    tampered["files"][0]["content"] = json!("tampered-content");
    let verified_tampered = verify_recovery_bundle_payload(&tampered);
    assert_eq!(verified_tampered["valid"], Value::Bool(false));

    let with_secrets = build_recovery_bundle_payload(
        &store,
        std::path::Path::new("/nonexistent/tachyon.yaml"),
        true,
    );
    let serialized_with_secrets = serde_json::to_string(&with_secrets).unwrap();
    assert!(serialized_with_secrets.contains("sk-test-secret-123"));

    assert!(validate_recovery_save_path("/mnt/sda1/recovery.yaml").is_ok());
    assert!(validate_recovery_save_path("/mnt/sda1/recovery.json").is_ok());
    assert!(validate_recovery_save_path("/tmp/backup.yaml").is_ok());
    assert!(validate_recovery_save_path("/etc/passwd").is_err());
    assert!(validate_recovery_save_path("/mnt/sda1/../../etc/shadow").is_err());
    assert!(validate_recovery_save_path("/mnt/sda1/").is_err());
}

#[test]
fn test_recovery_bundle_yaml_selective_export_verify_and_restore() {
    let mut source = RouterStoreData::default();
    source.sections.clear();
    source.conditions.clear();
    source.outbound_sources.clear();
    source.settings.admin_pass_hash = "source-hash".to_string();
    source.settings.ai_doctor_api_key = "sk-source-key".to_string();
    source.sections.push(RoutingSection {
        id: "sec_shared".to_string(),
        label: "Shared Media".to_string(),
        enabled: true,
        action: "proxy".to_string(),
        ..Default::default()
    });
    source.conditions.push(TrafficCondition {
        id: "cond_shared".to_string(),
        name: "Video Domains".to_string(),
        enabled: true,
        domains: vec!["video.example.org".to_string()],
        ..Default::default()
    });
    source.outbound_sources.push(OutboundSource {
        id: "src_ignored".to_string(),
        name: "Should Not Be Exported".to_string(),
        enabled: true,
        ..Default::default()
    });

    // Export ONLY sections + conditions (sharing routing setup without subscriptions/settings).
    let cats = vec!["sections".to_string(), "conditions".to_string()];
    let bundle = build_recovery_bundle_payload_with_categories(
        &source,
        std::path::Path::new("/nonexistent/tachyon.yaml"),
        false,
        &cats,
    );
    assert_eq!(bundle["format"], "yaml");
    let yaml_str = crate::yaml_codec::to_yaml_string(&bundle);
    assert!(yaml_str.contains("config.yaml"));
    assert!(!yaml_str.contains("Should Not Be Exported"));

    // Parse & verify round-trip from YAML text.
    let req_body = serde_json::to_vec(&json!({ "raw": yaml_str })).unwrap();
    let (parsed_bundle, _, _) = parse_recovery_bundle_request(&req_body).expect("parse yaml req");
    let verified = verify_recovery_bundle_payload(&parsed_bundle);
    assert_eq!(verified["valid"], Value::Bool(true));
    assert_eq!(verified["manifest_valid"], Value::Bool(true));
    assert_eq!(verified["categories"], json!(["sections", "conditions"]));
    assert_eq!(verified["counts"]["sections"], json!(1));
    assert_eq!(verified["counts"]["conditions"], json!(1));

    // Restore ONLY `conditions` in merge mode onto an existing target store with its own secrets & sections.
    let mut target = RouterStoreData::default();
    target.sections.clear();
    target.conditions.clear();
    target.settings.admin_pass_hash = "target-real-hash".to_string();
    target.sections.push(RoutingSection {
        id: "sec_local".to_string(),
        label: "Local Section".to_string(),
        enabled: true,
        ..Default::default()
    });
    target.conditions.push(TrafficCondition {
        id: "cond_local".to_string(),
        name: "Local Cond".to_string(),
        enabled: true,
        ..Default::default()
    });

    let (restored_conds_only, applied_cats, _) = apply_recovery_bundle_restore(
        &target,
        &parsed_bundle,
        Some(&["conditions".to_string()]),
        true,
    )
    .expect("selective merge restore");
    assert_eq!(applied_cats, vec!["conditions".to_string()]);
    assert_eq!(restored_conds_only.sections.len(), 1);
    assert_eq!(restored_conds_only.sections[0].id, "sec_local");
    assert_eq!(restored_conds_only.conditions.len(), 2);
    assert!(
        restored_conds_only
            .conditions
            .iter()
            .any(|c| c.id == "cond_local")
    );
    assert!(
        restored_conds_only
            .conditions
            .iter()
            .any(|c| c.id == "cond_shared")
    );
    assert_eq!(
        restored_conds_only.settings.admin_pass_hash,
        "target-real-hash"
    );

    // Restoring redacted settings must preserve existing real admin hash instead of writing [REDACTED].
    let full_redacted = build_recovery_bundle_payload(
        &source,
        std::path::Path::new("/nonexistent/tachyon.yaml"),
        false,
    );
    let (restored_settings, _, _) = apply_recovery_bundle_restore(
        &target,
        &full_redacted,
        Some(&["settings".to_string()]),
        false,
    )
    .expect("redacted settings restore");
    assert_eq!(
        restored_settings.settings.admin_pass_hash, "target-real-hash",
        "redacted placeholder must never overwrite existing live admin_pass_hash"
    );
}

#[test]
fn test_recovery_bundle_full_with_secrets_restores_dns_settings() {
    let mut source = RouterStoreData::default();
    source.settings.dns_type = "doh".to_string();
    source.settings.dns_servers = vec![
        "https://dns.google/dns-query".to_string(),
        "https://1.1.1.1/dns-query".to_string(),
    ];
    source.settings.bootstrap_dns_servers = vec!["77.88.8.8".to_string(), "9.9.9.9".to_string()];
    source.settings.dns_fallback_servers = vec!["8.8.4.4".to_string()];
    source.settings.fallback_wan_main = true;
    source.settings.dns_upstream_mode = "sequential".to_string();
    source.settings.fakeip_enabled = false;
    source.settings.dns_intercept_all = true;
    source.settings.static_hosts = vec![
        "10.0.0.5 myhost.lan".to_string(),
        "10.0.0.6 nas.lan".to_string(),
    ];

    let bundle = build_recovery_bundle_payload(
        &source,
        std::path::Path::new("/nonexistent/tachyon.yaml"),
        true,
    );
    let yaml_str = crate::yaml_codec::to_yaml_string(&bundle);
    let req_body = serde_json::to_vec(&json!({ "raw": yaml_str })).unwrap();
    let (parsed_bundle, _, _) =
        parse_recovery_bundle_request(&req_body).expect("parse full yaml recovery bundle");
    let verified = verify_recovery_bundle_payload(&parsed_bundle);
    assert_eq!(verified["valid"], Value::Bool(true), "verified={verified}");
    assert_eq!(
        verified["manifest_valid"],
        Value::Bool(true),
        "verified={verified}"
    );

    let target = RouterStoreData::default();
    let (restored, restored_cats, _) =
        apply_recovery_bundle_restore(&target, &parsed_bundle, None, false)
            .expect("restore full recovery bundle");
    assert!(restored_cats.iter().any(|c| c == "settings"));
    assert_eq!(restored.settings.dns_type, "doh");
    assert_eq!(
        restored.settings.dns_servers,
        vec![
            "https://dns.google/dns-query".to_string(),
            "https://1.1.1.1/dns-query".to_string(),
        ]
    );
    assert_eq!(
        restored.settings.bootstrap_dns_servers,
        vec!["77.88.8.8".to_string(), "9.9.9.9".to_string()]
    );
    assert_eq!(
        restored.settings.dns_fallback_servers,
        vec!["8.8.4.4".to_string()]
    );
    assert!(restored.settings.fallback_wan_main);
    assert_eq!(restored.settings.dns_upstream_mode, "sequential");
    assert!(!restored.settings.fakeip_enabled);
    assert!(restored.settings.dns_intercept_all);
    assert_eq!(
        restored.settings.static_hosts,
        vec![
            "10.0.0.5 myhost.lan".to_string(),
            "10.0.0.6 nas.lan".to_string(),
        ]
    );
}

#[test]
fn test_connection_filter_matches_and_requires_criteria() {
    let conn = json!({
        "id": "c-1",
        "metadata": {
            "sourceIP": "192.168.1.42",
            "host": "video.example.org",
            "destinationIP": "93.184.216.34",
            "network": "tcp"
        },
        "chains": ["sel-main", "proxy-node-1"],
        "rule": "RuleSet",
        "rulePayload": "streaming"
    });
    assert!(matches_connection_filter(&conn, "192.168.1.42", "", "", ""));
    assert!(matches_connection_filter(
        &conn,
        "",
        "example.org",
        "proxy-node",
        "streaming"
    ));
    assert!(!matches_connection_filter(
        &conn,
        "192.168.1.99",
        "",
        "",
        ""
    ));
    assert!(!matches_connection_filter(&conn, "", "other.net", "", ""));
    assert!(!matches_connection_filter(&conn, "", "", "direct", ""));
}

#[test]
fn test_device_qos_validation_and_settings_save() {
    assert_eq!(validate_qos_profile("gaming").unwrap(), "gaming");
    assert_eq!(validate_qos_profile("BOOST").unwrap(), "boost");
    assert!(validate_qos_profile("turbo").is_err());

    assert_eq!(parse_qos_duration_minutes("boost", 0).unwrap(), 0);
    assert_eq!(parse_qos_duration_minutes("boost", 60).unwrap(), 60);
    assert!(parse_qos_duration_minutes("boost", 45).is_err());
    assert_eq!(parse_qos_duration_minutes("gaming", 60).unwrap(), 0);

    let mut meta = crate::store::DeviceMeta {
        ip: "192.168.1.50".into(),
        qos_profile: "bulk".into(),
        ..Default::default()
    };
    let until_15 = apply_device_qos_mutation(&mut meta, "192.168.1.50", "boost", 15, 1000);
    assert_eq!(meta.qos_profile, "boost");
    assert_eq!(meta.qos_base_profile, "bulk");
    assert_eq!(meta.qos_boost_duration_mins, 15);
    assert_eq!(until_15, 1900);

    let (eff_active, base_active, _, dur_active, rem_active) =
        effective_device_qos_fields(&meta, 1300);
    assert_eq!(eff_active, "boost");
    assert_eq!(base_active, "bulk");
    assert_eq!(dur_active, 15);
    assert_eq!(rem_active, 600);

    let (eff_expired, base_expired, until_expired, dur_expired, rem_expired) =
        effective_device_qos_fields(&meta, 2000);
    assert_eq!(eff_expired, "bulk");
    assert!(base_expired.is_empty());
    assert_eq!(until_expired, 0);
    assert_eq!(dur_expired, 0);
    assert_eq!(rem_expired, 0);

    let until_perm = apply_device_qos_mutation(&mut meta, "192.168.1.50", "boost", 0, 2100);
    assert_eq!(until_perm, 0);
    assert_eq!(meta.qos_boost_duration_mins, 0);
    assert_eq!(meta.qos_base_profile, "bulk");

    let base = crate::store::GlobalSettings::default();
    let saved = apply_settings_save_payload(
        &base,
        &json!({
            "smart_queue": "1",
            "qos_cake_diffserv": "1",
            "qos_inbound_limit_kbps": "50000"
        }),
    )
    .expect("qos settings save must succeed");
    assert!(saved.smart_queue);
    assert!(saved.qos_cake_diffserv);
    assert_eq!(saved.qos_inbound_limit_kbps, 50000);
    assert!(apply_settings_save_payload(&base, &json!({"qos_inbound_limit_kbps": "abc"})).is_err());

    let desync_on =
        apply_settings_save_payload(&base, &json!({"priority_desync_degradation_failover": "1"}))
            .expect("string boolean for priority_desync_degradation_failover must save");
    assert!(desync_on.priority_desync_degradation_failover);
    let desync_off = apply_settings_save_payload(
        &desync_on,
        &json!({"priority_desync_degradation_failover": "0"}),
    )
    .expect("string '0' must disable priority_desync_degradation_failover");
    assert!(!desync_off.priority_desync_degradation_failover);
}

#[test]
fn test_device_trace_outbound_label_and_device_enrichment() {
    let mut data = crate::store::RouterStoreData::default();
    data.sections.push(crate::store::RoutingSection {
        id: "main".into(),
        label: "Основной VPN".into(),
        ..Default::default()
    });
    data.balancers.push(crate::store::BalancerConfig {
        id: "fast".into(),
        name: "Быстрый выбор".into(),
        ..Default::default()
    });
    data.outbound_groups.push(crate::store::OutboundGroup {
        id: "streaming".into(),
        name: "Стриминг".into(),
        ..Default::default()
    });
    data.outbound_sources.push(crate::store::OutboundSource {
        id: "eu1".into(),
        name: "Нидерланды 01".into(),
        source_type: "vless".into(),
        ..Default::default()
    });

    assert_eq!(resolve_outbound_label(&data, "direct-out"), "Direct");
    assert_eq!(resolve_outbound_label(&data, "sec-main"), "Основной VPN");
    assert_eq!(
        resolve_outbound_label(&data, "bal-main-fast"),
        "Основной VPN · Быстрый выбор"
    );
    assert_eq!(
        resolve_outbound_label(&data, "bal-main-auto-failover"),
        "Основной VPN (Auto)"
    );
    assert_eq!(resolve_outbound_label(&data, "grp-streaming"), "Стриминг");
    assert_eq!(resolve_outbound_label(&data, "src-eu1"), "Нидерланды 01");

    let (raw, label, final_node) = extract_trace_connection_labels(
        &data,
        &["tproxy-in".into(), "bal-main-fast".into(), "src-eu1".into()],
    );
    assert_eq!(raw, "src-eu1");
    assert_eq!(label, "Основной VPN · Быстрый выбор");
    assert_eq!(final_node, "Нидерланды 01");

    let lan = crate::sys_info::LanDevice {
        ip: "192.168.1.44".into(),
        mac: "aa:bb:cc:dd:ee:ff".into(),
        hostname: "apple-tv".into(),
        ..Default::default()
    };
    let resolved = resolve_device_trace_meta(None, Some(&lan), "192.168.1.44").unwrap();
    assert_eq!(resolved.mac, "aa:bb:cc:dd:ee:ff");
    assert_eq!(resolved.custom_name, "apple-tv");
}

#[test]
fn test_proxy_clash_websocket_upgrades_and_relays_frames() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build rt");
    rt.block_on(async {
        let _clash_guard = crate::core_mgr::CoreManager::test_clash_cred_lock()
            .lock()
            .await;
        let upstream_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock ws");
        let up_port = upstream_listener.local_addr().unwrap().port();
        let dir = std::env::temp_dir().join(format!(
            "tachyon_ws_proxy_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let cfg_file = dir.join("config.json");
        std::fs::write(
            &cfg_file,
            json!({
                "experimental": {
                    "clash_api": {
                        "external_controller": format!("127.0.0.1:{up_port}"),
                        "secret": "topsecret"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
        let state = AppState::load_or_create(dir.join("store.json")).unwrap();
        {
            let mut d = state.data.write().await;
            d.settings.core_config_path = cfg_file.to_string_lossy().to_string();
            d.settings.clash_api_addr = format!("127.0.0.1:{up_port}");
            d.settings.clash_api_secret = "topsecret".to_string();
        }
        let core = CoreManager::new(Arc::clone(&state));
        CoreManager::invalidate_clash_cred_cache();

        let up_srv = tokio::spawn(async move {
            let (mut s, _) = upstream_listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let n = s.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            assert!(req.starts_with("GET /traffic?token=topsecret HTTP/1.1"));
            assert!(req.contains("Authorization: Bearer topsecret"));
            assert!(req.contains("Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ=="));
            s.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n{\"up\":10,\"down\":20}",
            )
            .await
            .unwrap();
            let mut echo = [0u8; 16];
            let m = s.read(&mut echo).await.unwrap();
            s.write_all(&echo[..m]).await.unwrap();
        });

        let client_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cli_addr = client_listener.local_addr().unwrap();
        let core_proxy = Arc::clone(&core);
        let proxy_task = tokio::spawn(async move {
            let (srv_stream, _) = client_listener.accept().await.unwrap();
            let head = "GET /api/core/ws/traffic?token=sessiontok HTTP/1.1\r\nHost: router\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n";
            proxy_clash_websocket(srv_stream, &core_proxy, head, "/traffic", "token=sessiontok", b"")
                .await
                .unwrap();
        });

        let mut cli = TcpStream::connect(cli_addr).await.unwrap();
        let mut got = vec![0u8; 512];
        let n = cli.read(&mut got).await.unwrap();
        let resp = String::from_utf8_lossy(&got[..n]);
        assert!(resp.contains("101 Switching Protocols"));
        assert!(resp.contains("{\"up\":10,\"down\":20}"));
        cli.write_all(b"ping").await.unwrap();
        let mut back = [0u8; 16];
        let m = cli.read(&mut back).await.unwrap();
        assert_eq!(&back[..m], b"ping");

        drop(cli);
        let _ = proxy_task.await;
        up_srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[cfg(feature = "server-inbounds")]
#[test]
fn test_wg_client_ip_normalization_and_subnet_allocation() {
    assert_eq!(normalize_wg_client_ip("10.8.0.5").unwrap(), "10.8.0.5/32");
    assert_eq!(
        normalize_wg_client_ip("10.8.0.5/32").unwrap(),
        "10.8.0.5/32"
    );
    assert_eq!(normalize_wg_client_ip("fd00::2").unwrap(), "fd00::2/128");
    assert!(normalize_wg_client_ip("not-an-ip").is_err());
    assert!(normalize_wg_client_ip("10.8.0.5/33").is_err());

    let first = allocate_next_wg_client_ip("10.8.0.1/24", &[]).unwrap();
    assert_eq!(first, "10.8.0.2/32");
    let used = vec!["10.8.0.2/32".to_string(), "10.8.0.4/32".to_string()];
    let next = allocate_next_wg_client_ip("10.8.0.1/24", &used).unwrap();
    assert_eq!(next, "10.8.0.3/32");

    // /30 has .1 (server), .2, .3 (broadcast) -> .2 only free host
    let p2p = allocate_next_wg_client_ip("10.8.0.1/30", &[]).unwrap();
    assert_eq!(p2p, "10.8.0.2/32");
    let full = allocate_next_wg_client_ip("10.8.0.1/30", &["10.8.0.2/32".to_string()]);
    assert!(full.is_err());
}

async fn call_test_dispatch_api(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    method: &str,
    path: &str,
    query: &str,
    body: &[u8],
    host_hdr: Option<&str>,
) -> Value {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind test api listener");
    let addr = listener.local_addr().expect("local addr");
    let cli_fut = TcpStream::connect(addr);
    let acc_fut = listener.accept();
    let (cli_res, acc_res) = tokio::join!(cli_fut, acc_fut);
    let mut cli = cli_res.expect("connect test api client");
    let (mut srv_stream, _) = acc_res.expect("accept test api server");

    Box::pin(dispatch_api(
        &mut srv_stream,
        state,
        core,
        method,
        path,
        query,
        body,
        host_hdr,
    ))
    .await
    .expect("dispatch_api ok");
    drop(srv_stream);

    let mut raw = Vec::new();
    cli.read_to_end(&mut raw).await.expect("read api response");
    let pos = find_header_end(&raw).expect("http header separator");
    serde_json::from_slice(&raw[pos..]).expect("json response body")
}

fn run_api_test_with_large_stack<F>(fut: F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    std::thread::Builder::new()
        .name("api-test-16m".to_string())
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("build tokio current-thread runtime");
            rt.block_on(fut);
        })
        .expect("spawn api-test-16m")
        .join()
        .expect("api-test-16m panicked");
}

#[cfg(feature = "server-inbounds")]
#[test]
fn test_server_share_and_clients_preserve_public_host_and_fallback_to_eff_host() {
    run_api_test_with_large_stack(async move {
        let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
        let dir = std::env::temp_dir().join(format!(
            "tachyon-api-share-host-{}-{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
        let core = CoreManager::new(Arc::clone(&state));
        core.set_manual_stop(true);

        let srv_kp = crypto_gen::generate_wg_keypair();
        let cli_kp = crypto_gen::generate_wg_keypair();
        {
            let mut d = state.data.write().await;
            d.settings.server_subscription_host.clear();
            d.servers = vec![
                InboundServer {
                    id: "srv_vless".to_string(),
                    enabled: true,
                    label: "Edge VLESS".to_string(),
                    protocol: "vless".to_string(),
                    listen_port: 8443,
                    public_host: "vpn.example.com".to_string(),
                    security: "none".to_string(),
                    server_uuid: "11111111-1111-4111-8111-111111111111".to_string(),
                    clients_managed: true,
                    clients: vec![crate::store::InboundClient {
                        id: "cli_1".to_string(),
                        name: "Alice".to_string(),
                        enabled: true,
                        uuid: "22222222-2222-4222-8222-222222222222".to_string(),
                        sub_id: "subalice1".to_string(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                InboundServer {
                    id: "srv_awg".to_string(),
                    enabled: true,
                    label: "Edge AWG".to_string(),
                    protocol: "awg".to_string(),
                    listen_port: 51820,
                    public_host: "vpn.example.com".to_string(),
                    awg_local_address: "10.8.0.1/24".to_string(),
                    awg_private_key: srv_kp.private_key.clone(),
                    awg_server_public_key: srv_kp.public_key.clone(),
                    awg_client_private_key: cli_kp.private_key.clone(),
                    awg_peer_public_key: cli_kp.public_key.clone(),
                    awg_client_address: "10.8.0.2/32".to_string(),
                    clients_managed: true,
                    clients: vec![crate::store::InboundClient {
                        id: "peer_1".to_string(),
                        name: "Laptop".to_string(),
                        enabled: true,
                        sub_id: "subpeer1".to_string(),
                        wg_public_key: cli_kp.public_key.clone(),
                        wg_private_key: cli_kp.private_key.clone(),
                        wg_client_ip: "10.8.0.2/32".to_string(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            ];
        }

        // Configured public_host must win over LAN Host header across share & client endpoints.
        let share_vless = call_test_dispatch_api(
            &state,
            &core,
            "GET",
            "/api/servers/share",
            "id=srv_vless",
            b"",
            Some("192.168.10.1"),
        )
        .await;
        assert!(
            share_vless["uri"]
                .as_str()
                .unwrap_or("")
                .contains("@vpn.example.com:8443"),
            "share URI must preserve public_host: {share_vless}"
        );

        let share_awg = call_test_dispatch_api(
            &state,
            &core,
            "GET",
            "/api/servers/share",
            "id=srv_awg",
            b"",
            Some("192.168.10.1"),
        )
        .await;
        assert!(
            share_awg["wg_conf"]
                .as_str()
                .unwrap_or("")
                .contains("Endpoint = vpn.example.com:51820"),
            "share wg_conf must preserve public_host: {share_awg}"
        );

        let clients_vless = call_test_dispatch_api(
            &state,
            &core,
            "GET",
            "/api/servers/clients",
            "server_id=srv_vless",
            b"",
            Some("192.168.10.1"),
        )
        .await;
        assert!(
            clients_vless["clients"][0]["uri"]
                .as_str()
                .unwrap_or("")
                .contains("@vpn.example.com:8443"),
            "client share URI must preserve public_host: {clients_vless}"
        );

        let clients_awg = call_test_dispatch_api(
            &state,
            &core,
            "GET",
            "/api/servers/clients",
            "server_id=srv_awg",
            b"",
            Some("192.168.10.1"),
        )
        .await;
        assert!(
            clients_awg["clients"][0]["wg_conf"]
                .as_str()
                .unwrap_or("")
                .contains("Endpoint = vpn.example.com:51820"),
            "client wg_conf must preserve public_host: {clients_awg}"
        );

        let post_body = serde_json::to_vec(&json!({
            "server_id": "srv_awg",
            "client": { "id": "peer_2", "name": "Phone" }
        }))
        .unwrap();
        let created_awg = call_test_dispatch_api(
            &state,
            &core,
            "POST",
            "/api/servers/clients",
            "",
            &post_body,
            Some("192.168.10.1"),
        )
        .await;
        assert!(
            created_awg["wg_conf"]
                .as_str()
                .unwrap_or("")
                .contains("Endpoint = vpn.example.com:51820"),
            "POST /api/servers/clients wg_conf must preserve public_host: {created_awg}"
        );

        // Empty public_host must fall back to eff_host from Host header.
        {
            let mut d = state.data.write().await;
            for s in &mut d.servers {
                s.public_host.clear();
            }
        }

        let share_vless_lan = call_test_dispatch_api(
            &state,
            &core,
            "GET",
            "/api/servers/share",
            "id=srv_vless",
            b"",
            Some("192.168.10.1"),
        )
        .await;
        assert!(
            share_vless_lan["uri"]
                .as_str()
                .unwrap_or("")
                .contains("@192.168.10.1:8443"),
            "empty public_host must fall back to eff_host: {share_vless_lan}"
        );

        let clients_vless_lan = call_test_dispatch_api(
            &state,
            &core,
            "GET",
            "/api/servers/clients",
            "server_id=srv_vless",
            b"",
            Some("192.168.10.1"),
        )
        .await;
        assert!(
            clients_vless_lan["clients"][0]["uri"]
                .as_str()
                .unwrap_or("")
                .contains("@192.168.10.1:8443"),
            "client URI with empty public_host must fall back to eff_host: {clients_vless_lan}"
        );

        let post_body_lan = serde_json::to_vec(&json!({
            "server_id": "srv_awg",
            "client": { "id": "peer_3", "name": "Tablet" }
        }))
        .unwrap();
        let created_awg_lan = call_test_dispatch_api(
            &state,
            &core,
            "POST",
            "/api/servers/clients",
            "",
            &post_body_lan,
            Some("192.168.10.1"),
        )
        .await;
        assert!(
            created_awg_lan["wg_conf"]
                .as_str()
                .unwrap_or("")
                .contains("Endpoint = 192.168.10.1:51820"),
            "POST client wg_conf with empty public_host must fall back to eff_host: {created_awg_lan}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[cfg(feature = "server-inbounds")]
#[test]
fn test_server_save_clears_stale_mieru_port_range_even_on_resave() {
    run_api_test_with_large_stack(async move {
        let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
        let dir = std::env::temp_dir().join(format!(
            "tachyon-api-mieru-save-{}-{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
        let core = CoreManager::new(Arc::clone(&state));
        core.set_manual_stop(true);

        // 1) Existing server already has changed listen_port (8443) + stale listen_port_range ("2012-2022").
        let stale_srv = InboundServer {
            id: "srv_mieru".to_string(),
            enabled: true,
            label: "Mieru Edge".to_string(),
            protocol: "mieru".to_string(),
            listen_port: 8443,
            listen_port_range: "2012-2022".to_string(),
            server_username: "alice".to_string(),
            password: "secretpassword".to_string(),
            mieru_transport: "TCP".to_string(),
            ..Default::default()
        };
        {
            let mut d = state.data.write().await;
            d.servers = vec![stale_srv.clone()];
        }

        let save_body = serde_json::to_vec(&stale_srv).unwrap();
        let resp = call_test_dispatch_api(
            &state,
            &core,
            "POST",
            "/api/servers/save",
            "",
            &save_body,
            None,
        )
        .await;
        assert_eq!(resp["ok"], true, "save failed: {resp}");
        {
            let d = state.data.read().await;
            assert_eq!(d.servers[0].listen_port, 8443);
            assert_eq!(
                d.servers[0].listen_port_range, "",
                "re-saving an already-changed port outside stale range must clear listen_port_range"
            );
        }

        // 2) Active port inside valid range must keep listen_port_range intact.
        let in_range_srv = InboundServer {
            listen_port: 2012,
            listen_port_range: "2012-2022".to_string(),
            ..stale_srv
        };
        {
            let mut d = state.data.write().await;
            d.servers = vec![in_range_srv.clone()];
        }
        let in_range_body = serde_json::to_vec(&in_range_srv).unwrap();
        let resp2 = call_test_dispatch_api(
            &state,
            &core,
            "POST",
            "/api/servers/save",
            "",
            &in_range_body,
            None,
        )
        .await;
        assert_eq!(resp2["ok"], true, "in-range save failed: {resp2}");
        {
            let d = state.data.read().await;
            assert_eq!(d.servers[0].listen_port, 2012);
            assert_eq!(d.servers[0].listen_port_range, "2012-2022");
        }

        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn test_amnezia_premium_inspect_and_recovery_redaction() {
    run_api_test_with_large_stack(async move {
        use base64::Engine as _;
        let dir = std::env::temp_dir().join(format!(
            "tachyon_api_amz_prem_{}",
            crate::crypto_gen::generate_hex(4)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::load_or_create(dir.join("store.json")).unwrap();
        let core = Arc::new(CoreManager::new(Arc::clone(&state)));
        let initial_sources_len = state.data.read().await.outbound_sources.len();

        let key_json = json!({
            "api_endpoint": "https://gw.example.invalid",
            "auth_data": { "api_key": "super-secret-amz-key" },
            "service_type": "amnezia-premium",
            "service_protocol": "awg",
            "description": "Test Plan",
            "subscription": {
                "status": "active",
                "end_date": "2030-01-01T00:00:00Z"
            },
            "available_countries": [{
                "server_country_code": "DE",
                "server_country_name": "Germany",
                "available_protocols": ["awg", "xray"]
            }]
        });
        let uri = format!(
            "vpn://{}",
            base64::engine::general_purpose::STANDARD
                .encode(serde_json::to_vec(&key_json).unwrap())
        );
        let body = serde_json::to_vec(&json!({ "key": uri })).unwrap();
        let resp = call_test_dispatch_api(
            &state,
            &core,
            "POST",
            "/api/outbounds/amnezia-premium/inspect",
            "",
            &body,
            None,
        )
        .await;
        assert_eq!(resp["ok"], true, "inspect failed: {resp}");
        assert_eq!(resp["info"]["api_endpoint"], "https://gw.example.invalid");
        assert_eq!(resp["info"]["has_api_key"], true);
        assert_eq!(resp["available_protocols"], json!(["awg", "xray"]));
        assert!(
            !resp.to_string().contains("super-secret-amz-key"),
            "inspect must never leak api_key"
        );
        let after_sources = &state.data.read().await.outbound_sources;
        assert_eq!(
            after_sources.len(),
            initial_sources_len,
            "inspect must not persist any source"
        );
        assert!(
            !after_sources
                .iter()
                .any(|s| s.source_type == "amnezia_premium"),
            "inspect must not create an amnezia_premium source"
        );

        // Bad key returns error.
        let bad_body = serde_json::to_vec(&json!({ "key": "vpn://!!!" })).unwrap();
        let bad_resp = call_test_dispatch_api(
            &state,
            &core,
            "POST",
            "/api/outbounds/amnezia-premium/inspect",
            "",
            &bad_body,
            None,
        )
        .await;
        assert_eq!(bad_resp["ok"], false);

        // Recovery JSON redaction masks amnezia_premium_key and amnezia_wg_privkey.
        let mut rec_val = json!({
            "amnezia_premium_key": "vpn://secret",
            "amnezia_wg_privkey": "wg-secret",
            "amnezia_xray_uuid": "uuid-secret",
            "amnezia_device_uuid": "dev-secret"
        });
        redact_recovery_json(&mut rec_val);
        assert_eq!(rec_val["amnezia_premium_key"], "[REDACTED]");
        assert_eq!(rec_val["amnezia_wg_privkey"], "[REDACTED]");
        assert_eq!(rec_val["amnezia_xray_uuid"], "[REDACTED]");
        assert_eq!(rec_val["amnezia_device_uuid"], "[REDACTED]");

        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn test_decode_chunked_body_and_forwarded_origin() {
    assert_eq!(
        decode_chunked_body(b"5\r\nhello\r\n0\r\n\r\n", 64),
        Ok(Some(b"hello".to_vec()))
    );
    assert_eq!(
        decode_chunked_body(b"4;ext=1\r\nwiki\r\n5\r\npedia\r\n0\r\n\r\n", 64),
        Ok(Some(b"wikipedia".to_vec()))
    );
    assert_eq!(decode_chunked_body(b"5\r\nhel", 64), Ok(None));
    assert_eq!(
        decode_chunked_body(b"5\r\nhello\r\n0\r\nX-Trailer: 1\r\n\r\n", 64),
        Ok(Some(b"hello".to_vec()))
    );
    assert_eq!(
        decode_chunked_body(b"5\r\nhello\r\n0\r\n\r\n", 4),
        Err("payload too large")
    );
    assert_eq!(
        decode_chunked_body(b"zz\r\nhello\r\n0\r\n\r\n", 64),
        Err("invalid chunked encoding")
    );

    assert!(is_loopback_peer_ip("127.0.0.1"));
    assert!(is_loopback_peer_ip("::1"));
    assert!(is_loopback_peer_ip("::ffff:127.0.0.1"));
    assert!(!is_loopback_peer_ip("192.168.1.50"));

    let empty_cors: Vec<String> = Vec::new();
    assert!(is_request_origin_allowed_with_forwarded(
        "POST",
        Some("127.0.0.1:1680"),
        Some("router.local"),
        Some("http://router.local"),
        None,
        &empty_cors,
    ));
    assert!(!is_request_origin_allowed_with_forwarded(
        "POST",
        Some("127.0.0.1:1680"),
        None,
        Some("http://router.local"),
        None,
        &empty_cors,
    ));
}

#[cfg(test)]
mod p5_api_contract_tests {
    use super::*;

    #[test]
    fn test_p5_e3_section_save_preserves_active_selected_tag_when_omitted() {
        let prev = RoutingSection {
            id: "sec_1".into(),
            label: "Old".into(),
            active_selected_tag: "NL-Fast-01".into(),
            ..Default::default()
        };
        let updated =
            apply_section_save_payload(Some(&prev), br#"{"id":"sec_1","label":"Renamed"}"#)
                .expect("partial section save succeeds");
        assert_eq!(updated.label, "Renamed");
        assert_eq!(updated.active_selected_tag, "NL-Fast-01");
    }

    #[test]
    fn test_section_save_accepts_legacy_duplicate_label_and_name() {
        let updated = apply_section_save_payload(
            None,
            br#"{"id":"sec_clone","label":"Main (copy)","name":"Main (copy)","action":"bypass"}"#,
        )
        .expect("duplicate label and name must be normalized");
        assert_eq!(updated.id, "sec_clone");
        assert_eq!(updated.label, "Main (copy)");

        let fallback = apply_section_save_payload(
            None,
            br#"{"id":"sec_clone_2","label":"","name":"FromName","action":"direct"}"#,
        )
        .expect("empty label must fall back to name");
        assert_eq!(fallback.label, "FromName");
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_server_clients_batch_cas_dry_run_idempotency_and_atomicity() {
        std::thread::Builder::new()
            .name("api-batch-test".to_string())
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                rt.block_on(Box::pin(async move {
                    let tmp_dir = std::env::temp_dir().join(format!(
                        "tachyon_batch_api_test_{}_{}",
                        std::process::id(),
                        crate::store::unix_now_secs()
                    ));
                    let _ = std::fs::remove_dir_all(&tmp_dir);
                    std::fs::create_dir_all(&tmp_dir).unwrap();
                    let store_path = tmp_dir.join("store.json");
                    let rulesets_dir = tmp_dir.join("live_rulesets");
                    std::fs::create_dir_all(&rulesets_dir).unwrap();

                    let mut data = RouterStoreData::default();
                    data.settings.rulesets_dir = rulesets_dir.to_string_lossy().into_owned();
                    data.servers = vec![
                        crate::store::InboundServer {
                            id: "s1".into(),
                            label: "VLESS 1".into(),
                            enabled: true,
                            protocol: "vless".into(),
                            listen_port: 8443,
                            ..Default::default()
                        },
                        crate::store::InboundServer {
                            id: "s2".into(),
                            label: "Trojan 2".into(),
                            enabled: true,
                            protocol: "trojan".into(),
                            listen_port: 9443,
                            ..Default::default()
                        },
                    ];
                    let state = AppState::load_or_create(store_path).unwrap();
                    *state.data.write().await = data;
                    let core = Arc::new(CoreManager::new(Arc::clone(&state)));

                    let gen0 = state.store_generation();

                    // 1. All-or-nothing: 2nd op references missing server -> 1st op is NOT persisted.
                    let bad_body = serde_json::to_vec(&json!({
                        "operations": [
                            {"op": "upsert", "server_id": "s1", "client": {"id": "c1", "name": "alice"}},
                            {"op": "upsert", "server_id": "missing", "client": {"id": "c2", "name": "bob"}}
                        ]
                    }))
                    .unwrap();
                    let (st, resp) =
                        Box::pin(execute_server_clients_batch_json(&state, &core, &bad_body, None))
                            .await;
                    assert_eq!(st, 404, "{resp}");
                    assert_eq!(resp["op_index"], json!(1));
                    assert_eq!(state.store_generation(), gen0);
                    assert!(state.data.read().await.servers[0].clients.is_empty());

                    // 2. CAS mismatch -> 409 without mutating store.
                    let cas_body = serde_json::to_vec(&json!({
                        "expected_generation": gen0 + 99,
                        "operations": [
                            {"op": "upsert", "server_id": "s1", "client": {"id": "c1", "name": "alice"}}
                        ]
                    }))
                    .unwrap();
                    let (st, resp) =
                        Box::pin(execute_server_clients_batch_json(&state, &core, &cas_body, None))
                            .await;
                    assert_eq!(st, 409, "{resp}");
                    assert_eq!(state.store_generation(), gen0);

                    // 3. Dry-run -> succeeds, does not change generation or store, leaves live rulesets_dir empty.
                    let dry_body = serde_json::to_vec(&json!({
                        "dry_run": true,
                        "expected_generation": gen0,
                        "operations": [
                            {"op": "upsert", "server_id": "s1", "client": {"id": "c1", "name": "alice"}},
                            {"op": "upsert", "server_id": "s2", "client": {"id": "c2", "name": "bob"}}
                        ]
                    }))
                    .unwrap();
                    let (st, resp) =
                        Box::pin(execute_server_clients_batch_json(&state, &core, &dry_body, None))
                            .await;
                    assert_eq!(st, 200, "{resp}");
                    assert_eq!(resp["commit_status"], json!("dry_run"));
                    assert_eq!(state.store_generation(), gen0);
                    assert!(state.data.read().await.servers[0].clients.is_empty());
                    assert_eq!(std::fs::read_dir(&rulesets_dir).unwrap().count(), 0);

                    // 4. Multi-inbound live commit with idempotency_key -> 1 generation increment.
                    let key = format!("batch-test-{}", crate::store::unix_now_secs());
                    let ok_body = serde_json::to_vec(&json!({
                        "idempotency_key": key,
                        "expected_generation": gen0,
                        "operations": [
                            {"op": "upsert", "server_id": "s1", "client": {"id": "c1", "name": "alice"}},
                            {"op": "upsert", "server_id": "s2", "client": {"id": "c2", "name": "bob"}}
                        ]
                    }))
                    .unwrap();
                    let (st, resp) =
                        Box::pin(execute_server_clients_batch_json(&state, &core, &ok_body, None))
                            .await;
                    assert_eq!(st, 200, "{resp}");
                    assert_eq!(resp["commit_status"], json!("committed"));
                    assert_eq!(resp["replayed"], json!(false));
                    let gen1 = state.store_generation();
                    assert_eq!(gen1, gen0 + 1);
                    assert_eq!(state.data.read().await.servers[0].clients.len(), 1);
                    assert_eq!(state.data.read().await.servers[1].clients.len(), 1);

                    // 5. Idempotency replay with same body -> replayed=true, generation unchanged.
                    let (st, resp) =
                        Box::pin(execute_server_clients_batch_json(&state, &core, &ok_body, None))
                            .await;
                    assert_eq!(st, 200, "{resp}");
                    assert_eq!(resp["replayed"], json!(true));
                    assert_eq!(state.store_generation(), gen1);
                    assert!(
                        lookup_batch_idempotency(&key, crate::store::unix_now_secs().max(0) as u64)
                            .is_some()
                    );

                    // 6. Idempotency conflict with different body -> 409.
                    let conflict_body = serde_json::to_vec(&json!({
                        "idempotency_key": key,
                        "operations": [
                            {"op": "upsert", "server_id": "s1", "client": {"id": "c3", "name": "carol"}}
                        ]
                    }))
                    .unwrap();
                    let (st, resp) = Box::pin(execute_server_clients_batch_json(
                        &state,
                        &core,
                        &conflict_body,
                        None,
                    ))
                    .await;
                    assert_eq!(st, 409, "{resp}");
                    assert_eq!(resp["error"], json!("idempotency_key_conflict"));

                    let _ = std::fs::remove_dir_all(&tmp_dir);
                }));
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn test_network_interfaces_payload_shape() {
        let store = RouterStoreData::default();
        let payload = build_network_interfaces_payload(&store);
        assert_eq!(payload["ok"], json!(true));
        assert!(payload["host_hints"].is_object());
        assert!(payload["dhcp_leases"]["dhcp_leases"].is_array());
        assert!(payload["interfaces"].is_array());
        assert!(payload["devices"].is_object());
    }

    #[test]
    fn test_network_interfaces_payload_merges_live_hostnames_and_vendor() {
        let store = RouterStoreData::default();
        let live_lan = vec![sys_info::LanDevice {
            ip: "192.168.1.77".to_string(),
            mac: "AA:BB:CC:DD:EE:77".to_string(),
            hostname: "living-room-tv".to_string(),
            vendor: "Samsung".to_string(),
            reachable: true,
            ..Default::default()
        }];
        let payload = build_network_interfaces_payload_with_devices(&store, &live_lan);
        assert_eq!(
            payload["host_hints"]["AA:BB:CC:DD:EE:77"]["name"],
            json!("living-room-tv")
        );
        assert_eq!(
            payload["host_hints"]["AA:BB:CC:DD:EE:77"]["vendor"],
            json!("Samsung")
        );
        let leases = payload["dhcp_leases"]["dhcp_leases"].as_array().unwrap();
        let found = leases
            .iter()
            .find(|l| l["ipaddr"] == json!("192.168.1.77"))
            .expect("live device lease present");
        assert_eq!(found["hostname"], json!("living-room-tv"));
        assert_eq!(found["vendor"], json!("Samsung"));
    }

    #[test]
    fn test_head_static_and_panel_meta_routes() {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                rt.block_on(async {
                    let tmp_dir = std::env::temp_dir().join(format!(
                        "tachyon_api_meta_test_{}_{}",
                        std::process::id(),
                        crate::store::unix_now_secs()
                    ));
                    let ui_dir = tmp_dir.join("ui");
                    std::fs::create_dir_all(&ui_dir).unwrap();
                    std::fs::write(
                        ui_dir.join("index.html"),
                        b"<!doctype html><title>T</title>",
                    )
                    .unwrap();

                    let state = AppState::load_or_create(tmp_dir.join("tachyon.json")).unwrap();
                    *state.ui_dir_override.write().unwrap() = Some(ui_dir);
                    let core = Arc::new(CoreManager::new(Arc::clone(&state)));

                    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                    let addr = listener.local_addr().unwrap();
                    let srv = tokio::spawn(run_server_on_listener(
                        listener,
                        addr.to_string(),
                        String::new(),
                        Arc::clone(&state),
                        Arc::clone(&core),
                    ));

                    async fn send_raw(addr: std::net::SocketAddr, req: &str) -> String {
                        let mut sock = tokio::net::TcpStream::connect(addr).await.unwrap();
                        sock.write_all(req.as_bytes()).await.unwrap();
                        let mut buf = Vec::new();
                        sock.read_to_end(&mut buf).await.unwrap();
                        String::from_utf8_lossy(&buf).into_owned()
                    }

                    let head_root = send_raw(
                        addr,
                        "HEAD / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                    assert!(head_root.starts_with("HTTP/1.1 200 OK"), "{head_root}");
                    assert!(head_root.ends_with("\r\n\r\n"), "{head_root}");

                    let head_v2 = send_raw(
                        addr,
                        "HEAD /v2/ HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                    assert!(head_v2.starts_with("HTTP/1.1 302 Found"), "{head_v2}");
                    assert!(head_v2.contains("Location: /"), "{head_v2}");

                    let meta = send_raw(
                        addr,
                        "GET /api/panel/meta HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                    assert!(meta.starts_with("HTTP/1.1 200 OK"), "{meta}");
                    assert!(meta.contains("\"edition\":"), "{meta}");
                    assert!(meta.contains("\"version\":"), "{meta}");

                    let net_unauth = send_raw(
                        addr,
                        "GET /api/network/interfaces HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                    // Loopback may be trusted depending on auth_mode; ensure JSON is returned with valid status.
                    assert!(
                        net_unauth.starts_with("HTTP/1.1 200 OK")
                            || net_unauth.starts_with("HTTP/1.1 401 Unauthorized"),
                        "{net_unauth}"
                    );

                    srv.abort();
                    let _ = std::fs::remove_dir_all(&tmp_dir);
                });
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn test_get_store_returns_redacted_store() {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                rt.block_on(async {
                    let tmp_dir = std::env::temp_dir().join(format!(
                        "tachyon_api_store_test_{}_{}",
                        std::process::id(),
                        crate::store::unix_now_secs()
                    ));
                    let state = AppState::load_or_create(tmp_dir.join("tachyon.json")).unwrap();
                    {
                        let mut d = state.data.write().await;
                        d.settings.panel_auth_enabled = false;
                        #[cfg(feature = "tg-bot")]
                        {
                            d.telegram.bot_token = "123456:SECRET_TOKEN".to_string();
                        }
                        #[cfg(not(feature = "tg-bot"))]
                        {
                            d.telegram = serde_json::json!({ "bot_token": "123456:SECRET_TOKEN" });
                        }
                    }
                    let core = Arc::new(CoreManager::new(Arc::clone(&state)));

                    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                    let addr = listener.local_addr().unwrap();
                    let srv = tokio::spawn(run_server_on_listener(
                        listener,
                        addr.to_string(),
                        String::new(),
                        Arc::clone(&state),
                        Arc::clone(&core),
                    ));

                    let mut sock = tokio::net::TcpStream::connect(addr).await.unwrap();
                    sock.write_all(
                        b"GET /api/store HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
                    )
                    .await
                    .unwrap();
                    let mut buf = Vec::new();
                    sock.read_to_end(&mut buf).await.unwrap();
                    let resp = String::from_utf8_lossy(&buf);

                    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
                    let body = resp.split("\r\n\r\n").nth(1).unwrap_or("");
                    let json: serde_json::Value = serde_json::from_str(body).expect("valid JSON");
                    assert!(json["settings"].is_object());
                    assert!(json["sections"].is_array());
                    assert!(
                        json["outbound_sources"].is_array() || json["outbounds"].is_array(),
                        "expected outbound_sources array in store response"
                    );
                    assert!(!body.contains("SECRET_TOKEN"), "secret must be redacted");

                    srv.abort();
                    let _ = std::fs::remove_dir_all(&tmp_dir);
                });
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn test_wizard_apply_roundtrips_redacted_get_store_preserves_secrets() {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                rt.block_on(async {
                    let tmp_dir = std::env::temp_dir().join(format!(
                        "tachyon_api_wizard_roundtrip_{}_{}",
                        std::process::id(),
                        crate::store::unix_now_secs()
                    ));
                    let state = AppState::load_or_create(tmp_dir.join("tachyon.json")).unwrap();
                    {
                        let mut d = state.data.write().await;
                        d.settings.panel_auth_enabled = false;
                        d.settings.panel_auth_mode = "luci".to_string();
                        d.settings.core_bin_path = "/usr/bin/tachyon-core".to_string();
                        d.settings.core_config_path = "/etc/tachyon-core/config.json".to_string();
                        d.settings.admin_pass_hash = "HASH_KEEP_ME".to_string();
                        d.settings.admin_pass_salt = "SALT_KEEP_ME".to_string();
                        d.settings.session_secret = "SESSION_KEEP_ME".to_string();
                        d.settings.clash_api_secret = "CLASH_SECRET_KEEP".to_string();
                        d.settings.yacd_secret_key = "YACD_SECRET_KEEP".to_string();
                        d.settings.agent_api_token = "AGENT_TOKEN_KEEP".to_string();
                        d.settings.ai_doctor_api_key = "AI_KEY_KEEP".to_string();
                        d.settings.server_subscription_token = "SUB_TOKEN_KEEP".to_string();
                        #[cfg(feature = "tg-bot")]
                        {
                            d.telegram.bot_token = "123456:BOT_SECRET_KEEP".to_string();
                            d.telegram.webhook_secret = "WH_SECRET_KEEP".to_string();
                            d.telegram.managed_routers = vec![crate::store::ManagedRouter {
                                id: "r1".to_string(),
                                name: "Edge".to_string(),
                                url: "http://10.0.0.2:8080".to_string(),
                                api_token: "ROUTER_TOKEN_KEEP".to_string(),
                                enabled: true,
                            }];
                        }
                        #[cfg(not(feature = "tg-bot"))]
                        {
                            d.telegram = serde_json::json!({
                                "bot_token": "123456:BOT_SECRET_KEEP",
                                "webhook_secret": "WH_SECRET_KEEP",
                                "managed_routers": [
                                    {
                                        "id": "r1",
                                        "name": "Edge",
                                        "url": "http://10.0.0.2:8080",
                                        "api_token": "ROUTER_TOKEN_KEEP",
                                        "enabled": true
                                    }
                                ]
                            });
                        }
                    }
                    let core = Arc::new(CoreManager::new(Arc::clone(&state)));

                    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                    let addr = listener.local_addr().unwrap();
                    let srv = tokio::spawn(run_server_on_listener(
                        listener,
                        addr.to_string(),
                        String::new(),
                        Arc::clone(&state),
                        Arc::clone(&core),
                    ));

                    // 1. GET /api/store
                    let mut sock = tokio::net::TcpStream::connect(addr).await.unwrap();
                    sock.write_all(
                        b"GET /api/store HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
                    )
                    .await
                    .unwrap();
                    let mut buf = Vec::new();
                    sock.read_to_end(&mut buf).await.unwrap();
                    let resp = String::from_utf8_lossy(&buf);
                    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
                    let raw_body = resp.split("\r\n\r\n").nth(1).unwrap_or("");
                    assert!(
                        !raw_body.contains("HASH_KEEP_ME")
                            && !raw_body.contains("SESSION_KEEP_ME")
                            && !raw_body.contains("BOT_SECRET_KEEP")
                            && !raw_body.contains("ROUTER_TOKEN_KEEP"),
                        "GET /api/store leaked secrets"
                    );

                    let mut payload: serde_json::Value =
                        serde_json::from_str(raw_body).expect("valid JSON");
                    // Attempt to tamper with blocked non-secret settings keys too.
                    payload["settings"]["panel_auth_enabled"] = serde_json::json!(true);
                    payload["settings"]["panel_auth_mode"] = serde_json::json!("custom");
                    payload["settings"]["core_bin_path"] = serde_json::json!("/tmp/evil-core");
                    payload["settings"]["core_config_path"] = serde_json::json!("/tmp/evil.json");
                    // Simulate clearing one secret field to verify empty-string preservation too.
                    payload["settings"]["ai_doctor_api_key"] = serde_json::json!("");
                    payload["settings"]["dns_type"] = serde_json::json!("doh");
                    payload["settings"]["dns_servers"] =
                        serde_json::json!(["https://cloudflare-dns.com/dns-query"]);
                    payload["outbound_sources"] = serde_json::json!([
                        {
                            "id": "src_wiz_test",
                            "enabled": true,
                            "name": "Wizard Test Sub",
                            "source_type": "subscription",
                            "subscription_urls": ["https://sub.example.com/list"]
                        }
                    ]);
                    payload["sections"] = serde_json::json!([
                        {
                            "id": "sec_wiz_test",
                            "enabled": true,
                            "label": "Main",
                            "connection_type": "proxy",
                            "action": "proxy",
                            "outbound_source_refs": ["src_wiz_test"],
                            "community_lists": ["youtube"],
                            "rule_set_urls": [
                                "https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon/youtube.trs"
                            ]
                        }
                    ]);

                    // 2. POST /api/wizard/apply with mutated redacted store
                    let post_body = serde_json::to_vec(&payload).unwrap();
                    let req = format!(
                        "POST /api/wizard/apply HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        post_body.len()
                    );
                    let mut sock2 = tokio::net::TcpStream::connect(addr).await.unwrap();
                    sock2.write_all(req.as_bytes()).await.unwrap();
                    sock2.write_all(&post_body).await.unwrap();
                    let mut buf2 = Vec::new();
                    sock2.read_to_end(&mut buf2).await.unwrap();
                    let resp2 = String::from_utf8_lossy(&buf2);
                    assert!(resp2.starts_with("HTTP/1.1 200 OK"), "{resp2}");

                    // 3. Assert mutations saved AND all secrets/hashes/blocked fields intact
                    {
                        let stored = state.data.read().await;
                        assert!(!stored.settings.panel_auth_enabled);
                        assert_eq!(stored.settings.panel_auth_mode, "luci");
                        assert_eq!(stored.settings.core_bin_path, "/usr/bin/tachyon-core");
                        assert_eq!(stored.settings.core_config_path, "/etc/tachyon-core/config.json");
                        assert_eq!(stored.settings.admin_pass_hash, "HASH_KEEP_ME");
                        assert_eq!(stored.settings.admin_pass_salt, "SALT_KEEP_ME");
                        assert_eq!(stored.settings.session_secret, "SESSION_KEEP_ME");
                        assert_eq!(stored.settings.clash_api_secret, "CLASH_SECRET_KEEP");
                        assert_eq!(stored.settings.yacd_secret_key, "YACD_SECRET_KEEP");
                        assert_eq!(stored.settings.agent_api_token, "AGENT_TOKEN_KEEP");
                        assert_eq!(stored.settings.ai_doctor_api_key, "AI_KEY_KEEP");
                        assert_eq!(stored.settings.server_subscription_token, "SUB_TOKEN_KEEP");
                        assert_eq!(stored.settings.dns_type, "doh");
                        assert_eq!(
                            stored.settings.dns_servers,
                            vec!["https://cloudflare-dns.com/dns-query".to_string()]
                        );
                        assert!(stored.outbound_sources.iter().any(|s| s.id == "src_wiz_test"));
                        assert!(stored.sections.iter().any(|s| s.id == "sec_wiz_test"));
                        #[cfg(feature = "tg-bot")]
                        {
                            assert_eq!(stored.telegram.bot_token, "123456:BOT_SECRET_KEEP");
                            assert_eq!(stored.telegram.webhook_secret, "WH_SECRET_KEEP");
                            assert_eq!(
                                stored.telegram.managed_routers[0].api_token,
                                "ROUTER_TOKEN_KEEP"
                            );
                        }
                        #[cfg(not(feature = "tg-bot"))]
                        {
                            assert_eq!(
                                stored.telegram["bot_token"].as_str(),
                                Some("123456:BOT_SECRET_KEEP")
                            );
                            assert_eq!(
                                stored.telegram["webhook_secret"].as_str(),
                                Some("WH_SECRET_KEEP")
                            );
                            assert_eq!(
                                stored.telegram["managed_routers"][0]["api_token"].as_str(),
                                Some("ROUTER_TOKEN_KEEP")
                            );
                        }
                    }

                    // 4. PUT /api/store must also preserve blocked non-secret settings keys
                    let put_req = format!(
                        "PUT /api/store HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        post_body.len()
                    );
                    let mut sock3 = tokio::net::TcpStream::connect(addr).await.unwrap();
                    sock3.write_all(put_req.as_bytes()).await.unwrap();
                    sock3.write_all(&post_body).await.unwrap();
                    let mut buf3 = Vec::new();
                    sock3.read_to_end(&mut buf3).await.unwrap();
                    let resp3 = String::from_utf8_lossy(&buf3);
                    assert!(resp3.starts_with("HTTP/1.1 200 OK"), "{resp3}");
                    {
                        let stored = state.data.read().await;
                        assert!(!stored.settings.panel_auth_enabled);
                        assert_eq!(stored.settings.panel_auth_mode, "luci");
                        assert_eq!(stored.settings.core_bin_path, "/usr/bin/tachyon-core");
                        assert_eq!(stored.settings.core_config_path, "/etc/tachyon-core/config.json");
                    }

                    srv.abort();
                    let _ = std::fs::remove_dir_all(&tmp_dir);
                });
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn test_static_ui_gz_only_fallback_and_vary_header() {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                rt.block_on(async {
                    let tmp_dir = std::env::temp_dir().join(format!(
                        "tachyon_api_gz_ui_test_{}_{}",
                        std::process::id(),
                        crate::store::unix_now_secs()
                    ));
                    let ui_dir = tmp_dir.join("ui");
                    std::fs::create_dir_all(ui_dir.join("assets")).unwrap();
                    let index_html = b"<!doctype html><title>T</title>";
                    let gz_js: &[u8] = &[
                        31, 139, 8, 0, 0, 0, 0, 0, 0, 255, 75, 206, 207, 43, 206, 207, 73, 213,
                        203, 201, 79, 215, 48, 212, 180, 6, 0, 61, 238, 35, 32, 15, 0, 0, 0,
                    ];
                    std::fs::write(ui_dir.join("index.html"), index_html).unwrap();
                    std::fs::write(ui_dir.join("index.html.gz"), gz_js).unwrap();
                    std::fs::write(ui_dir.join("assets/app-1234.js.gz"), gz_js).unwrap();
                    std::fs::write(ui_dir.join("assets/corrupt-1234.js.gz"), b"not-valid-gzip")
                        .unwrap();

                    let state = AppState::load_or_create(tmp_dir.join("tachyon.json")).unwrap();
                    *state.ui_dir_override.write().unwrap() = Some(ui_dir);
                    let core = Arc::new(CoreManager::new(Arc::clone(&state)));

                    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                    let addr = listener.local_addr().unwrap();
                    let srv = tokio::spawn(run_server_on_listener(
                        listener,
                        addr.to_string(),
                        String::new(),
                        Arc::clone(&state),
                        Arc::clone(&core),
                    ));

                    async fn send_raw_bytes(addr: std::net::SocketAddr, req: &str) -> Vec<u8> {
                        let mut sock = tokio::net::TcpStream::connect(addr).await.unwrap();
                        sock.write_all(req.as_bytes()).await.unwrap();
                        let mut buf = Vec::new();
                        sock.read_to_end(&mut buf).await.unwrap();
                        buf
                    }

                    let gz_resp = send_raw_bytes(
                        addr,
                        "GET /assets/app-1234.js HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept-Encoding: gzip\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                    let gz_text = String::from_utf8_lossy(&gz_resp);
                    assert!(gz_text.starts_with("HTTP/1.1 200 OK"), "{gz_text}");
                    assert!(gz_text.contains("Content-Encoding: gzip\r\n"), "{gz_text}");
                    assert!(gz_text.contains("Vary: Accept-Encoding\r\n"), "{gz_text}");
                    assert!(gz_text.contains("\"ui-gz-"), "{gz_text}");
                    let gz_etag = gz_text
                        .lines()
                        .find_map(|l| l.strip_prefix("ETag: ").or_else(|| l.strip_prefix("ETag:")))
                        .unwrap()
                        .trim()
                        .trim_end_matches('\r')
                        .to_string();

                    let not_mod = send_raw_bytes(
                        addr,
                        &format!(
                            "GET /assets/app-1234.js HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept-Encoding: gzip\r\nIf-None-Match: {gz_etag}\r\nConnection: close\r\n\r\n"
                        ),
                    )
                    .await;
                    let not_mod_text = String::from_utf8_lossy(&not_mod);
                    assert!(not_mod_text.starts_with("HTTP/1.1 304 Not Modified"), "{not_mod_text}");
                    assert!(not_mod_text.contains("Vary: Accept-Encoding\r\n"), "{not_mod_text}");
                    assert!(
                        not_mod_text
                            .contains("Cache-Control: public, max-age=31536000, immutable\r\n"),
                        "{not_mod_text}"
                    );

                    let idx_gz_resp = send_raw_bytes(
                        addr,
                        "GET /index.html HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept-Encoding: gzip\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                    let idx_gz_text = String::from_utf8_lossy(&idx_gz_resp);
                    assert!(idx_gz_text.starts_with("HTTP/1.1 200 OK"), "{idx_gz_text}");
                    let idx_etag = idx_gz_text
                        .lines()
                        .find_map(|l| l.strip_prefix("ETag: ").or_else(|| l.strip_prefix("ETag:")))
                        .unwrap()
                        .trim()
                        .trim_end_matches('\r')
                        .to_string();
                    let idx_not_mod = send_raw_bytes(
                        addr,
                        &format!(
                            "GET /index.html HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept-Encoding: gzip\r\nIf-None-Match: {idx_etag}\r\nConnection: close\r\n\r\n"
                        ),
                    )
                    .await;
                    let idx_not_mod_text = String::from_utf8_lossy(&idx_not_mod);
                    assert!(
                        idx_not_mod_text.starts_with("HTTP/1.1 304 Not Modified"),
                        "{idx_not_mod_text}"
                    );
                    assert!(
                        idx_not_mod_text.contains("Cache-Control: no-cache\r\n"),
                        "{idx_not_mod_text}"
                    );

                    let plain_resp = send_raw_bytes(
                        addr,
                        "GET /assets/app-1234.js HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                    let plain_text = String::from_utf8_lossy(&plain_resp);
                    let has_gzip_bin = std::process::Command::new("gzip")
                        .arg("--version")
                        .output()
                        .is_ok_and(|o| o.status.success());
                    if has_gzip_bin {
                        assert!(plain_text.starts_with("HTTP/1.1 200 OK"), "{plain_text}");
                        assert!(!plain_text.contains("Content-Encoding: gzip"), "{plain_text}");
                        assert!(plain_text.contains("Vary: Accept-Encoding\r\n"), "{plain_text}");
                        assert!(plain_text.contains("\"ui-plain-"), "{plain_text}");
                        assert!(plain_text.ends_with("console.log(1);"), "{plain_text}");
                    } else {
                        assert!(
                            plain_text.starts_with("HTTP/1.1 406 Not Acceptable"),
                            "{plain_text}"
                        );
                        assert!(plain_text.contains("Vary: Accept-Encoding\r\n"), "{plain_text}");
                    }

                    let head_plain = send_raw_bytes(
                        addr,
                        "HEAD /assets/app-1234.js HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                    let head_text = String::from_utf8_lossy(&head_plain);
                    if has_gzip_bin {
                        assert!(head_text.starts_with("HTTP/1.1 200 OK"), "{head_text}");
                    } else {
                        assert!(
                            head_text.starts_with("HTTP/1.1 406 Not Acceptable"),
                            "{head_text}"
                        );
                    }
                    assert!(head_text.contains("Vary: Accept-Encoding\r\n"), "{head_text}");
                    assert!(head_text.ends_with("\r\n\r\n"), "{head_text}");

                    let index_plain = send_raw_bytes(
                        addr,
                        "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                    let index_text = String::from_utf8_lossy(&index_plain);
                    assert!(index_text.starts_with("HTTP/1.1 200 OK"), "{index_text}");
                    assert!(!index_text.contains("Content-Encoding: gzip"), "{index_text}");
                    assert!(index_text.contains("Vary: Accept-Encoding\r\n"), "{index_text}");
                    assert!(index_text.ends_with("<!doctype html><title>T</title>"), "{index_text}");

                    let corrupt_resp = send_raw_bytes(
                        addr,
                        "GET /assets/corrupt-1234.js HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                    let corrupt_text = String::from_utf8_lossy(&corrupt_resp);
                    assert!(
                        corrupt_text.starts_with("HTTP/1.1 406 Not Acceptable"),
                        "{corrupt_text}"
                    );
                    assert!(corrupt_text.contains("Vary: Accept-Encoding\r\n"), "{corrupt_text}");

                    srv.abort();
                    let _ = std::fs::remove_dir_all(&tmp_dir);
                });
            })
            .unwrap()
            .join()
            .unwrap();
    }
}

async fn send_http_request(
    addr: std::net::SocketAddr,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> (u16, Value) {
    let payload = body
        .map(|v| serde_json::to_string(v).unwrap())
        .unwrap_or_default();
    let req = if body.is_some() {
        format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
            payload.len()
        )
    } else {
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
    };
    let mut sock = tokio::net::TcpStream::connect(addr).await.unwrap();
    sock.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    sock.read_to_end(&mut buf).await.unwrap();
    let resp = String::from_utf8_lossy(&buf);
    let (head, body_str) = resp.split_once("\r\n\r\n").unwrap_or((resp.as_ref(), ""));
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .unwrap_or(0);
    let parsed: Value =
        serde_json::from_str(body_str).unwrap_or_else(|_| json!({ "_raw": body_str }));
    (status, parsed)
}

#[test]
fn test_apply_batch_atomic_preserves_secrets_and_single_revision() {
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async {
                let _guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
                let dir = std::env::temp_dir().join(format!(
                    "tachyon_apply_batch_test_{}_{:08x}",
                    std::process::id(),
                    rand::random::<u32>()
                ));
                let hist_dir = dir.join("history");
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
                {
                    let mut d = state.data.write().await;
                    d.settings.panel_auth_enabled = false;
                    d.settings.admin_pass_hash = "orig-hash".to_string();
                    d.settings.admin_pass_salt = "orig-salt".to_string();
                    d.settings.session_secret = "orig-session".to_string();
                    d.settings.agent_api_token = "orig-agent".to_string();
                    d.settings.clash_api_secret = "orig-clash".to_string();
                    d.settings.yacd_secret_key = "orig-yacd".to_string();
                    d.settings.server_subscription_token = "orig-sub".to_string();
                    d.settings.ai_doctor_api_key = "keep-ai-key".to_string();
                    #[cfg(feature = "tg-bot")]
                    {
                        d.telegram.bot_token = "123:KEEP_TG".to_string();
                        d.telegram.webhook_secret = "keep-wh".to_string();
                    }
                }
                let core = Arc::new(CoreManager::new(Arc::clone(&state)));
                core.set_manual_stop(true);

                #[cfg_attr(not(any(feature = "tg-bot", feature = "parental")), allow(unused_mut))]
                let mut batch_payload = json!({
                    "apply": false,
                    "settings": {
                        "tun_mtu": 1360,
                        "admin_pass_hash": "forged-hash",
                        "admin_pass_salt": "forged-salt",
                        "session_secret": "forged-session",
                        "agent_api_token": "forged-agent",
                        "clash_api_secret": "forged-clash",
                        "yacd_secret_key": "[REDACTED]",
                        "server_subscription_token": "forged-sub",
                        "ai_doctor_api_key": "[REDACTED]"
                    }
                });
                #[cfg(feature = "tg-bot")]
                {
                    batch_payload["telegram"] = json!({
                        "enabled": true,
                        "bot_token": "[REDACTED]",
                        "webhook_secret": "[REDACTED]",
                        "router_name": "BatchRouter"
                    });
                }
                #[cfg(feature = "parental")]
                {
                    batch_payload["guest_mode"] = json!({
                        "enabled": true,
                        "mode": "selected",
                        "allow_proxy": false
                    });
                }
                let body = serde_json::to_vec(&batch_payload).unwrap();
                let (status, resp) =
                    apply_config_batch_boxed(&state, &core, &body, Some(hist_dir.clone())).await;
                assert_eq!(status, 200, "unexpected batch response: {resp}");
                assert_eq!(resp["ok"], true);

                let d = state.data.read().await;
                assert_eq!(d.settings.tun_mtu, 1360);
                assert_eq!(d.settings.admin_pass_hash, "orig-hash");
                assert_eq!(d.settings.admin_pass_salt, "orig-salt");
                assert_eq!(d.settings.session_secret, "orig-session");
                assert_eq!(d.settings.agent_api_token, "orig-agent");
                assert_eq!(d.settings.clash_api_secret, "orig-clash");
                assert_eq!(d.settings.yacd_secret_key, "orig-yacd");
                assert_eq!(d.settings.server_subscription_token, "orig-sub");
                assert_eq!(d.settings.ai_doctor_api_key, "keep-ai-key");
                #[cfg(feature = "tg-bot")]
                {
                    assert!(d.telegram.enabled);
                    assert_eq!(d.telegram.router_name, "BatchRouter");
                    assert_eq!(d.telegram.bot_token, "123:KEEP_TG");
                    assert_eq!(d.telegram.webhook_secret, "keep-wh");
                }
                #[cfg(feature = "parental")]
                {
                    assert!(d.guest_mode.enabled);
                    assert_eq!(d.guest_mode.mode, "selected");
                    assert!(!d.guest_mode.allow_proxy);
                }
                drop(d);

                #[cfg(feature = "config-history")]
                {
                    let revs = config_history::list_revisions_in(&hist_dir);
                    assert_eq!(revs.len(), 1, "expected exactly 1 revision, got {revs:?}");
                    assert_eq!(resp["revision_id"], json!(revs[0].id));
                }

                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                let srv = tokio::spawn(run_server_on_listener(
                    listener,
                    addr.to_string(),
                    String::new(),
                    Arc::clone(&state),
                    Arc::clone(&core),
                ));
                let (http_status, http_resp) = send_http_request(
                    addr,
                    "POST",
                    "/api/config/apply-batch",
                    Some(&json!({
                        "apply": false,
                        "settings": { "tun_mtu": 1350, "yacd_secret_key": "forged-yacd" }
                    })),
                )
                .await;
                assert_eq!(http_status, 200, "{http_resp}");
                assert_eq!(http_resp["ok"], true);
                let d_after = state.data.read().await;
                assert_eq!(d_after.settings.tun_mtu, 1350);
                assert_eq!(d_after.settings.yacd_secret_key, "orig-yacd");
                drop(d_after);
                srv.abort();
                let _ = std::fs::remove_dir_all(&dir);
            });
        })
        .unwrap()
        .join()
        .unwrap();
}
#[test]
fn test_settings_secrets_endpoint_updates_and_preserves_redacted() {
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async {
                let _guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
                let dir = std::env::temp_dir().join(format!(
                    "tachyon_secrets_test_{}_{:08x}",
                    std::process::id(),
                    rand::random::<u32>()
                ));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
                {
                    let mut d = state.data.write().await;
                    d.settings.panel_auth_enabled = false;
                    d.settings.agent_api_token = "old-agent".to_string();
                    d.settings.yacd_secret_key = "old-yacd".to_string();
                    d.settings.clash_api_secret = "old-clash".to_string();
                    d.settings.server_subscription_token = "old-sub".to_string();
                    d.settings.admin_pass_hash = "keep-hash".to_string();
                }
                let core = Arc::new(CoreManager::new(Arc::clone(&state)));
                core.set_manual_stop(true);
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                let srv = tokio::spawn(run_server_on_listener(
                    listener,
                    addr.to_string(),
                    String::new(),
                    Arc::clone(&state),
                    Arc::clone(&core),
                ));

                let (status, resp) = send_http_request(
                    addr,
                    "POST",
                    "/api/settings/secrets",
                    Some(&json!({
                        "agent_api_token": "new-agent",
                        "yacd_secret_key": "[REDACTED]",
                        "clash_api_secret": "new-clash",
                        "admin_pass_hash": "forged-hash"
                    })),
                )
                .await;
                assert_eq!(status, 200, "{resp}");
                assert_eq!(resp["ok"], true);
                assert!(
                    resp["applied"].is_boolean(),
                    "clash secret update must report applied: {resp}"
                );
                if resp["applied"] == false {
                    assert!(
                        resp["reload_error"].is_string(),
                        "failed reload must report reload_error: {resp}"
                    );
                }
                let body_str = resp.to_string();
                assert!(!body_str.contains("new-agent"), "secret must not echo back");
                assert!(!body_str.contains("new-clash"), "secret must not echo back");

                {
                    let d = state.data.read().await;
                    assert_eq!(d.settings.agent_api_token, "new-agent");
                    assert_eq!(d.settings.yacd_secret_key, "old-yacd");
                    assert_eq!(d.settings.clash_api_secret, "new-clash");
                    assert_eq!(d.settings.server_subscription_token, "old-sub");
                    assert_eq!(d.settings.admin_pass_hash, "keep-hash");
                }

                let (status2, resp2) = send_http_request(
                    addr,
                    "POST",
                    "/api/settings/secrets",
                    Some(&json!({
                        "yacd_secret_key": "new-yacd",
                        "server_subscription_token": "new-sub"
                    })),
                )
                .await;
                assert_eq!(status2, 200, "{resp2}");
                assert!(
                    resp2["applied"].is_boolean(),
                    "yacd secret update must report applied: {resp2}"
                );
                if resp2["applied"] == false {
                    assert!(
                        resp2["reload_error"].is_string(),
                        "failed reload must report reload_error: {resp2}"
                    );
                }
                {
                    let d = state.data.read().await;
                    assert_eq!(d.settings.yacd_secret_key, "new-yacd");
                    assert_eq!(d.settings.server_subscription_token, "new-sub");
                }

                let redacted = redact_store_for_bootstrap(&*state.data.read().await);
                assert_eq!(redacted["settings"]["yacd_secret_key"], "[REDACTED]");
                assert_eq!(redacted["settings"]["agent_api_token"], "[REDACTED]");
                assert_eq!(redacted["settings"]["clash_api_secret"], "[REDACTED]");
                assert_eq!(
                    redacted["settings"]["server_subscription_token"],
                    "[REDACTED]"
                );

                let (bad_status, _) = send_http_request(
                    addr,
                    "POST",
                    "/api/settings/secrets",
                    Some(&json!({ "agent_api_token": 12345 })),
                )
                .await;
                assert_eq!(bad_status, 400);

                srv.abort();
                let _ = std::fs::remove_dir_all(&dir);
            });
        })
        .unwrap()
        .join()
        .unwrap();
}
#[test]
fn test_ui_prefs_persists_full_layout_fields() {
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async {
                let _guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
                let dir = std::env::temp_dir().join(format!(
                    "tachyon_ui_prefs_api_{}_{:08x}",
                    std::process::id(),
                    rand::random::<u32>()
                ));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                let prefs_path = dir.join("ui-prefs.yaml");
                let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
                state.data.write().await.settings.panel_auth_enabled = false;
                let core = Arc::new(CoreManager::new(Arc::clone(&state)));
                core.set_manual_stop(true);
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                let srv = tokio::spawn(run_server_on_listener(
                    listener,
                    addr.to_string(),
                    String::new(),
                    Arc::clone(&state),
                    Arc::clone(&core),
                ));

                let payload = json!({
                    "ui_mode": "advanced",
                    "sidebar_pos": "right",
                    "accent_theme": "emerald",
                    "dashboard_layout": { "preset": "custom", "widgets": [] },
                    "studio_views": { "sections": "table", "conditions": "pipeline" },
                    "layout_width": "full",
                    "sidebar_collapsed": true,
                    "topbar_collapsed": true,
                    "dashboard_show_hidden": true
                });
                let (status, resp) =
                    send_http_request(addr, "POST", "/api/ui/prefs", Some(&payload)).await;
                assert_eq!(status, 200, "{resp}");
                assert_eq!(resp["ok"], true);
                assert_eq!(resp["ui_mode"], "advanced");
                assert_eq!(resp["ui_prefs"]["layout_width"], "full");
                assert_eq!(resp["ui_prefs"]["topbar_collapsed"], true);
                assert_eq!(resp["ui_prefs"]["dashboard_show_hidden"], true);
                assert_eq!(resp["ui_prefs"]["sidebar_collapsed"], true);
                assert_eq!(resp["ui_prefs"]["dashboard_layout"]["preset"], "custom");
                assert_eq!(resp["ui_prefs"]["studio_views"]["sections"], "table");

                {
                    let d = state.data.read().await;
                    assert_eq!(d.settings.ui_mode, "advanced");
                    assert_eq!(d.settings.sidebar_pos, "right");
                    assert_eq!(d.settings.accent_theme, "emerald");
                    assert!(d.settings.sidebar_collapsed);
                    let sv: Value = serde_json::from_str(&d.settings.studio_views_json).unwrap();
                    assert_eq!(sv["sections"], "table");
                }

                assert!(
                    prefs_path.is_file(),
                    "expected ui-prefs.yaml next to store at {}",
                    prefs_path.display()
                );
                let (boot_status, boot_resp) =
                    send_http_request(addr, "GET", "/api/bootstrap", None).await;
                assert_eq!(boot_status, 200);
                assert_eq!(boot_resp["ui_prefs"]["layout_width"], "full");
                assert_eq!(boot_resp["ui_prefs"]["topbar_collapsed"], true);
                assert_eq!(boot_resp["ui_prefs"]["dashboard_show_hidden"], true);
                assert_eq!(
                    boot_resp["ui_prefs"]["dashboard_layout"]["preset"],
                    "custom"
                );

                srv.abort();
                let _ = std::fs::remove_dir_all(&dir);
            });
        })
        .unwrap()
        .join()
        .unwrap();
}
#[test]
fn test_dns_speed_test_and_runtime_section_state_routes() {
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async {
                let _guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
                let dir = std::env::temp_dir().join(format!(
                    "tachyon_native_routes_{}_{:08x}",
                    std::process::id(),
                    rand::random::<u32>()
                ));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
                {
                    let mut d = state.data.write().await;
                    d.settings.panel_auth_enabled = false;
                    d.sections.push(RoutingSection {
                        id: "sec1".to_string(),
                        label: "Main Proxy".to_string(),
                        enabled: true,
                        condition_refs: vec!["cond1".to_string()],
                        ..Default::default()
                    });
                    d.conditions.push(TrafficCondition {
                        id: "cond1".to_string(),
                        enabled: true,
                        name: "Committed".to_string(),
                        domains: vec!["committed.example".to_string()],
                        ..Default::default()
                    });
                }
                let core = Arc::new(CoreManager::new(Arc::clone(&state)));
                core.set_manual_stop(true);
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                let srv = tokio::spawn(run_server_on_listener(
                    listener,
                    addr.to_string(),
                    String::new(),
                    Arc::clone(&state),
                    Arc::clone(&core),
                ));

                let (st_err, resp_err) = send_http_request(
                    addr,
                    "POST",
                    "/api/dns/speed-test/start",
                    Some(&json!({ "protocol": "udp", "servers": [], "domains": ["example.com"] })),
                )
                .await;
                assert_eq!(st_err, 400, "{resp_err}");
                assert_eq!(resp_err["ok"], false);

                let (st_stat, resp_stat) =
                    send_http_request(addr, "GET", "/api/dns/speed-test/status", None).await;
                assert_eq!(st_stat, 200, "{resp_stat}");
                assert_eq!(resp_stat["ok"], true);
                assert!(resp_stat.get("running").is_some());
                assert!(resp_stat.get("progress").is_some());
                assert!(resp_stat.get("domains").is_some());
                assert!(resp_stat.get("results").is_some());

                let (rt_st, rt_resp) =
                    send_http_request(addr, "GET", "/api/runtime/section-state", None).await;
                assert_eq!(rt_st, 200, "{rt_resp}");
                assert_eq!(rt_resp["ok"], true);
                assert!(rt_resp["priority"].is_object());
                assert!(rt_resp["section_cache"].is_object());
                assert!(rt_resp["errors"].is_object());

                let rt_root = dir.join("run");
                std::fs::create_dir_all(rt_root.join("priority")).unwrap();
                std::fs::create_dir_all(rt_root.join("section-cache")).unwrap();
                std::fs::write(rt_root.join("priority/sec1.json"), r#"{"active":"node-a"}"#)
                    .unwrap();
                std::fs::write(
                    rt_root.join("section-cache/sec1.json"),
                    r#"{"section":"sec1"}"#,
                )
                .unwrap();
                std::fs::write(
                    rt_root.join("section-errors.json"),
                    r#"{"sec1":"ruleset missing"}"#,
                )
                .unwrap();
                let populated = read_runtime_section_state_in(std::slice::from_ref(&rt_root));
                assert_eq!(populated["ok"], true);
                assert_eq!(populated["priority"]["sec1"]["active"], "node-a");
                assert_eq!(populated["section_cache"]["sec1"]["section"], "sec1");
                assert_eq!(populated["errors"]["sec1"], "ruleset missing");

                let (tr_st, tr_resp) = send_http_request(
                    addr,
                    "POST",
                    "/api/conditions/trace",
                    Some(&json!({
                        "target": "draft-only.example",
                        "port": 443,
                        "protocol": "tcp",
                        "draft_condition": {
                            "id": "cond1",
                            "enabled": true,
                            "name": "Draft",
                            "domains": ["draft-only.example"]
                        }
                    })),
                )
                .await;
                assert_eq!(tr_st, 200, "{tr_resp}");
                assert_eq!(tr_resp["matched_section"], "Main Proxy");
                assert_eq!(
                    state
                        .data
                        .read()
                        .await
                        .conditions
                        .iter()
                        .find(|c| c.id == "cond1")
                        .unwrap()
                        .domains,
                    vec!["committed.example".to_string()],
                    "draft_condition must not mutate committed store"
                );

                for bad_body in [
                    json!({ "name": "../../etc/passwd" }),
                    json!({ "name": "/etc/shadow" }),
                    json!({ "url": "file:///etc/passwd" }),
                ] {
                    let (pv_st, pv_resp) =
                        send_http_request(addr, "POST", "/api/rulesets/preview", Some(&bad_body))
                            .await;
                    assert_eq!(pv_st, 400, "expected 400 for {bad_body}: {pv_resp}");
                    assert_eq!(pv_resp["ok"], false);
                }

                let mut compiler = crate::tdlt::RuleSetCompiler::new();
                compiler.add_domain("alpha.example");
                compiler.add_suffix("beta.example");
                compiler.add_keyword("gamma");
                compiler.add_cidr("198.51.100.0/24");
                compiler.add_port_range(8443, 8443);
                let trs_path = dir.join("sample.trs");
                std::fs::write(&trs_path, compiler.finish()).unwrap();
                let trs_preview = read_ruleset_preview_from_file(&trs_path, Some("trs"), 3)
                    .expect("valid .trs preview");
                assert_eq!(trs_preview["ok"], true);
                assert_eq!(trs_preview["total"], 5);
                assert_eq!(trs_preview["items"].as_array().unwrap().len(), 3);

                let (wd_bad, _) = send_http_request(
                    addr,
                    "POST",
                    "/api/watchdog/action",
                    Some(&json!({ "action": "bogus" })),
                )
                .await;
                assert_eq!(wd_bad, 400);
                let (wd_ok, wd_resp) = send_http_request(
                    addr,
                    "POST",
                    "/api/watchdog/action",
                    Some(&json!({ "action": "reset_backoff" })),
                )
                .await;
                assert_eq!(wd_ok, 200, "{wd_resp}");
                assert_eq!(wd_resp["ok"], true);
                assert!(wd_resp.get("running").is_some());

                let (sh_st, sh_resp) =
                    send_http_request(addr, "GET", "/api/diagnostics/self-heal/status", None).await;
                assert_eq!(sh_st, 200, "{sh_resp}");
                assert_eq!(sh_resp["ok"], true);
                assert!(sh_resp.get("running").is_some());
                assert!(sh_resp.get("restarts_10m").is_some());

                let (tg_st, tg_resp) = send_http_request(
                    addr,
                    "POST",
                    "/api/telegram/action",
                    Some(&json!({ "action": "stop" })),
                )
                .await;
                #[cfg(feature = "tg-bot")]
                {
                    assert_eq!(tg_st, 200, "{tg_resp}");
                    assert_eq!(tg_resp["ok"], true);
                    assert_eq!(tg_resp["running"], false);
                }
                #[cfg(not(feature = "tg-bot"))]
                {
                    assert_eq!(tg_st, 501, "{tg_resp}");
                    assert_eq!(tg_resp["requires_full"], true);
                }

                let fptn_json = json!({
                    "username": "u",
                    "password": "p",
                    "servers": [{ "name": "s1", "host": "198.51.100.10", "port": 443 }]
                });
                let encoded = base64::Engine::encode(
                    &base64::engine::general_purpose::STANDARD,
                    serde_json::to_vec(&fptn_json).unwrap(),
                );
                let (fp_st, fp_resp) = send_http_request(
                    addr,
                    "POST",
                    "/api/outbounds/fptn-decode",
                    Some(&json!({ "token": format!("fptn:{encoded}") })),
                )
                .await;
                assert_eq!(fp_st, 200, "{fp_resp}");
                assert_eq!(fp_resp["ok"], true);
                assert_eq!(fp_resp["servers"].as_array().unwrap().len(), 1);

                srv.abort();
                let _ = std::fs::remove_dir_all(&dir);
            });
        })
        .unwrap()
        .join()
        .unwrap();
}
#[test]
fn test_wave_p1_parity_rest_routes_full_and_light() {
    std::thread::Builder::new()
        .name("api-wave-p1-test".to_string())
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let dir = std::env::temp_dir().join(format!(
                    "tachyon-api-p1-{}-{:08x}",
                    std::process::id(),
                    rand::random::<u32>()
                ));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();

                let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
                {
                    let mut d = state.data.write().await;
                    d.settings.panel_auth_enabled = false;
                    d.settings.dns_servers = vec!["198.51.100.53".to_string()];
                }
                let core = Arc::new(CoreManager::new(Arc::clone(&state)));

                let call_status = |method: &str, path: &str, query: &str, body: &[u8]| {
                    let st = Arc::clone(&state);
                    let cr = Arc::clone(&core);
                    let m = method.to_string();
                    let p = path.to_string();
                    let q = query.to_string();
                    let b = body.to_vec();
                    async move {
                        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                        let addr = listener.local_addr().unwrap();
                        let (cli_res, acc_res) =
                            tokio::join!(TcpStream::connect(addr), listener.accept());
                        let mut cli = cli_res.unwrap();
                        let (mut srv_stream, _) = acc_res.unwrap();
                        Box::pin(dispatch_api(
                            &mut srv_stream,
                            &st,
                            &cr,
                            &m,
                            &p,
                            &q,
                            &b,
                            None,
                        ))
                        .await
                        .unwrap();
                        drop(srv_stream);
                        let mut raw = Vec::new();
                        cli.read_to_end(&mut raw).await.unwrap();
                        let pos = find_header_end(&raw).unwrap();
                        let head = String::from_utf8_lossy(&raw[..pos]);
                        let code: u16 = head
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0);
                        let json_body: Value = serde_json::from_slice(&raw[pos..])
                            .unwrap_or_else(|e| panic!("invalid json for {m} {p}: {e}"));
                        (code, json_body)
                    }
                };

                // Common diagnostics, core config/telemetry, DNS benchmark status, updates
                for (path, key) in [
                    ("/api/dns/benchmark/status", "status"),
                    ("/api/core/telemetry-snapshot", "traffic"),
                    ("/api/diagnostics/stability-report", "health"),
                    ("/api/diagnostics/stability-status", "score"),
                    ("/api/diagnostics/server-stats", "total_servers"),
                    ("/api/diagnostics/nft-check", "table_name"),
                    ("/api/diagnostics/inbounds-check", "enabled_count"),
                    ("/api/diagnostics/proxy-check", "output"),
                    ("/api/diagnostics/leak-check/status", "status"),
                    ("/api/components/jobs/status", "success"),
                ] {
                    let (st, val) = call_status("GET", path, "", b"").await;
                    assert_eq!(st, 200, "GET {path} -> {st}: {val}");
                    assert!(
                        val.get(key).is_some(),
                        "GET {path} missing key '{key}': {val}"
                    );
                }

                let (gc_st, gc_val) =
                    call_status("GET", "/api/diagnostics/global-check", "masked=1", b"").await;
                assert_eq!(gc_st, 200, "{gc_val}");
                assert_eq!(gc_val["masked"], true);
                assert!(
                    gc_val["report"]
                        .as_str()
                        .unwrap_or("")
                        .contains("[REDACTED]"),
                    "masked global-check should redact dns server: {gc_val}"
                );

                let (cfg_st, cfg_val) =
                    call_status("GET", "/api/core/config", "masked=1", b"").await;
                assert_eq!(cfg_st, 200, "{cfg_val}");
                assert_eq!(cfg_val["ok"], true);
                assert_eq!(cfg_val["masked"], true);
                assert_eq!(cfg_val["format"], "yaml");
                let cfg_text = cfg_val["config"].as_str().unwrap_or("");
                assert!(
                    !cfg_text.is_empty() && !cfg_text.trim_start().starts_with('{'),
                    "default /api/core/config must return YAML text: {cfg_val}"
                );

                let (cfg_json_st, cfg_json_val) =
                    call_status("GET", "/api/core/config", "masked=1&format=json", b"").await;
                assert_eq!(cfg_json_st, 200, "{cfg_json_val}");
                assert_eq!(cfg_json_val["format"], "json");
                assert!(cfg_json_val["config"].is_object(), "{cfg_json_val}");

                let (cc_st, cc_val) =
                    call_status("GET", "/api/diagnostics/core-check", "", b"").await;
                assert_eq!(cc_st, 200, "{cc_val}");
                assert!(
                    cc_val.get("tachyon_core_installed").is_some(),
                    "core-check must return tachyon_core_* fields: {cc_val}"
                );

                let (dns_st, dns_val) =
                    call_status("GET", "/api/diagnostics/dns-available", "", b"").await;
                assert_eq!(dns_st, 200, "{dns_val}");
                assert!(
                    dns_val.get("dns_status").is_some()
                        && dns_val.get("bootstrap_dns_status").is_some(),
                    "dns-available must return dns_* fields: {dns_val}"
                );

                // Trailing slashes on diagnostics parity routes must not return 404
                for diag_slash in [
                    "/api/diagnostics/dns-available/",
                    "/api/diagnostics/core-check/",
                    "/api/diagnostics/nft-check/",
                    "/api/diagnostics/inbounds-check/",
                ] {
                    let (st, val) = call_status("GET", diag_slash, "", b"").await;
                    assert_eq!(st, 200, "GET {diag_slash} -> {st}: {val}");
                }

                let (svc_st, svc_val) =
                    call_status("POST", "/api/diagnostics/service-check/targets", "", b"{}").await;
                assert_eq!(svc_st, 200, "{svc_val}");
                assert!(svc_val.is_array(), "{svc_val}");

                let (ed_st, ed_val) = call_status(
                    "POST",
                    "/api/updates/edition/preflight",
                    "",
                    br#"{"target":"light","with_core":false}"#,
                )
                .await;
                assert_eq!(ed_st, 200, "{ed_val}");
                assert!(ed_val.is_object(), "{ed_val}");

                // Input validation checks
                let (as_st, _) = call_status("POST", "/api/core/autostart", "", b"{}").await;
                assert_eq!(as_st, 400);
                let (bp_st, _) = call_status("POST", "/api/devices/bypass", "", b"{}").await;
                assert_eq!(bp_st, 400);
                let (sc_st, _) =
                    call_status("POST", "/api/diagnostics/service-check/domain", "", b"{}").await;
                assert_eq!(sc_st, 400);
                let (iv_st, _) =
                    call_status("POST", "/api/components/install-version", "", b"{}").await;
                assert_eq!(iv_st, 400);
                let (sw_st, _) = call_status(
                    "POST",
                    "/api/updates/edition/switch",
                    "",
                    br#"{"target":"invalid"}"#,
                )
                .await;
                assert_eq!(sw_st, 400);

                // Fuzzer routes: full -> 200 JSON contract, light -> 501 requires_full
                for (method, path) in [
                    ("GET", "/api/fuzzer/strategies"),
                    ("GET", "/api/fuzzer/status"),
                    ("GET", "/api/fuzzer/device-profiles"),
                    ("GET", "/api/fuzzer/patterns"),
                    ("GET", "/api/fuzzer/history"),
                    ("GET", "/api/fuzzer/inspect/status"),
                ] {
                    let (st, val) = call_status(method, path, "", b"").await;
                    #[cfg(feature = "fuzzer")]
                    {
                        assert_eq!(st, 200, "{method} {path} -> {st}: {val}");
                        assert!(val.is_object(), "{method} {path}: {val}");
                    }
                    #[cfg(not(feature = "fuzzer"))]
                    {
                        assert_eq!(st, 501, "{method} {path} -> {st}: {val}");
                        assert_eq!(val["requires_full"], true, "{method} {path}: {val}");
                    }
                }

                // Unknown fuzzer subpath stays 404 in both editions
                let (unk_st, _) = call_status("GET", "/api/fuzzer/does-not-exist", "", b"").await;
                assert_eq!(unk_st, 404);

                // Fuzzer write/action route light-mode gate check
                #[cfg(not(feature = "fuzzer"))]
                {
                    let (st, val) = call_status("POST", "/api/fuzzer/start", "", b"{}").await;
                    assert_eq!(st, 501, "{val}");
                    assert_eq!(val["requires_full"], true, "{val}");
                }
                #[cfg(feature = "fuzzer")]
                {
                    let (st, _) =
                        call_status("POST", "/api/fuzzer/patterns", "", b"not-json").await;
                    assert_eq!(st, 400);
                }

                // AI Doctor last route: full -> 200 JSON contract, light -> 501 requires_full
                let (ai_st, ai_val) =
                    call_status("GET", "/api/diagnostics/ai-doctor/last", "", b"").await;
                #[cfg(feature = "ai-doctor")]
                {
                    assert_eq!(ai_st, 200, "{ai_val}");
                    assert!(ai_val.get("status").is_some(), "{ai_val}");
                }
                #[cfg(not(feature = "ai-doctor"))]
                {
                    assert_eq!(ai_st, 501, "{ai_val}");
                    assert_eq!(ai_val["requires_full"], true, "{ai_val}");
                }

                let _ = std::fs::remove_dir_all(&dir);
            });
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn test_devices_bypass_validates_ip() {
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async {
                let dir = std::env::temp_dir().join(format!(
                    "tachyon_api_bypass_ip_test_{}_{}",
                    std::process::id(),
                    crate::store::unix_now_secs()
                ));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
                state.data.write().await.settings.panel_auth_enabled = false;
                let core = Arc::new(CoreManager::new(Arc::clone(&state)));
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                let srv = tokio::spawn(run_server_on_listener(
                    listener,
                    addr.to_string(),
                    String::new(),
                    Arc::clone(&state),
                    Arc::clone(&core),
                ));

                for bad_ip in ["not-an-ip", "; rm -rf /", "999.999.999.999"] {
                    let (st, val) = send_http_request(
                        addr,
                        "POST",
                        "/api/devices/bypass",
                        Some(&json!({ "ip": bad_ip, "bypass": true })),
                    )
                    .await;
                    assert_eq!(st, 400, "bad ip {bad_ip:?}: {val}");
                    assert_eq!(val["error"], "invalid ip address", "{val}");
                }

                for valid_ip in ["192.168.1.42", "fd00::1"] {
                    let (_, val) = send_http_request(
                        addr,
                        "POST",
                        "/api/devices/bypass",
                        Some(&json!({ "ip": valid_ip, "bypass": true })),
                    )
                    .await;
                    assert_ne!(
                        val["error"].as_str(),
                        Some("invalid ip address"),
                        "valid ip {valid_ip:?} must pass validation: {val}"
                    );
                    assert_ne!(
                        val["error"].as_str(),
                        Some("ip or resolvable mac is required"),
                        "valid ip {valid_ip:?} must pass validation: {val}"
                    );
                }

                srv.abort();
                let _ = std::fs::remove_dir_all(&dir);
            });
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn test_updates_check_and_component_action_contract() {
    assert_eq!(map_component_action_for_updater("update"), "install");
    assert_eq!(map_component_action_for_updater("install"), "install");
    assert_eq!(
        map_component_action_for_updater("check_update"),
        "check_update"
    );

    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async {
                let dir = std::env::temp_dir()
                    .join(format!("tachyon-updates-contract-{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
                state.data.write().await.settings.panel_auth_enabled = false;
                let core = Arc::new(CoreManager::new(Arc::clone(&state)));
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                let srv = tokio::spawn(run_server_on_listener(
                    listener,
                    addr.to_string(),
                    String::new(),
                    Arc::clone(&state),
                    Arc::clone(&core),
                ));

                for path in ["/api/updates/check", "/api/components/status"] {
                    let (st, val) = send_http_request(addr, "GET", path, None).await;
                    assert_eq!(st, 200, "{path}: {val}");
                    assert_eq!(val["ok"], true, "{path}: {val}");
                    let comps = val["components"].as_array().expect("components array");
                    let ids: Vec<&str> = comps
                        .iter()
                        .filter_map(|c| c.get("id").and_then(Value::as_str))
                        .collect();
                    assert_eq!(ids, vec!["tachyon", "tachyon-core"], "{path}: {val}");
                    for forbidden in ["fptn", "direct_bypass", "torrserver_direct"] {
                        assert!(
                            !ids.contains(&forbidden),
                            "unexpected {forbidden} in {ids:?}"
                        );
                    }
                    for comp in comps {
                        for field in [
                            "id",
                            "status",
                            "version",
                            "latest",
                            "latest_tag",
                            "prerelease",
                            "release_notes",
                            "release_url",
                            "current_sha",
                            "latest_sha",
                            "backup_version",
                            "can_rollback",
                            "edition",
                            "update_channel",
                            "checked_at",
                        ] {
                            assert!(comp.get(field).is_some(), "missing field {field} in {comp}");
                        }
                    }
                }

                // Channel switch persists and returns uniform { ok, success, update_channel }.
                let (ch_st, ch_val) = send_http_request(
                    addr,
                    "POST",
                    "/api/components/action",
                    Some(&json!({
                        "component": "tachyon",
                        "action": "set_update_channel",
                        "variant": "beta",
                    })),
                )
                .await;
                assert_eq!(ch_st, 200, "{ch_val}");
                assert_eq!(ch_val["ok"], true, "{ch_val}");
                assert_eq!(ch_val["success"], true, "{ch_val}");
                assert_eq!(ch_val["update_channel"], "beta", "{ch_val}");
                assert_eq!(
                    state.data.read().await.settings.component_update_channel,
                    "beta"
                );

                // Unsupported legacy component routed through updater::start_component_action.
                let (act_st, act_val) = send_http_request(
                    addr,
                    "POST",
                    "/api/components/action",
                    Some(&json!({
                        "component": "fptn",
                        "action": "update",
                    })),
                )
                .await;
                assert_eq!(act_st, 200, "{act_val}");
                assert_eq!(act_val["ok"], false, "{act_val}");
                assert_eq!(act_val["success"], false, "{act_val}");
                assert!(
                    act_val["error"]
                        .as_str()
                        .unwrap_or("")
                        .contains("Unsupported component"),
                    "expected updater rejection, got {act_val}"
                );

                srv.abort();
                let _ = std::fs::remove_dir_all(&dir);
            });
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn test_device_trace_resolves_mac_and_rejects_unknown_mac() {
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async {
                let dir = std::env::temp_dir()
                    .join(format!("tachyon-devtrace-mac-{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
                {
                    let mut d = state.data.write().await;
                    d.settings.panel_auth_enabled = false;
                    d.device_registry.insert(
                        "192.168.1.77".to_string(),
                        crate::store::DeviceMeta {
                            mac: "aa:bb:cc:dd:ee:77".to_string(),
                            custom_name: "TV".to_string(),
                            ..Default::default()
                        },
                    );
                }
                let core = Arc::new(CoreManager::new(Arc::clone(&state)));
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                let srv = tokio::spawn(run_server_on_listener(
                    listener,
                    addr.to_string(),
                    String::new(),
                    Arc::clone(&state),
                    Arc::clone(&core),
                ));

                let (ok_st, ok_val) = send_http_request(
                    addr,
                    "GET",
                    "/api/diagnostics/device-trace?mac=AA:BB:CC:DD:EE:77",
                    None,
                )
                .await;
                assert_eq!(ok_st, 200, "{ok_val}");
                assert_eq!(ok_val["ok"], true, "{ok_val}");
                assert_eq!(ok_val["ip"], "192.168.1.77", "{ok_val}");

                let (err_st, err_val) = send_http_request(
                    addr,
                    "GET",
                    "/api/diagnostics/device-trace?mac=00:11:22:33:44:99",
                    None,
                )
                .await;
                assert_eq!(err_st, 400, "{err_val}");
                assert_eq!(err_val["ok"], false, "{err_val}");
                assert!(
                    err_val["error"]
                        .as_str()
                        .unwrap_or("")
                        .contains("00:11:22:33:44:99"),
                    "expected unresolved MAC error, got {err_val}"
                );

                let (miss_st, _) =
                    send_http_request(addr, "GET", "/api/diagnostics/device-trace", None).await;
                assert_eq!(miss_st, 400);

                srv.abort();
                let _ = std::fs::remove_dir_all(&dir);
            });
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn test_core_switch_history_http_shape() {
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async {
                let dir = std::env::temp_dir()
                    .join(format!("tachyon-switch-history-api-{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
                {
                    let mut d = state.data.write().await;
                    d.settings.panel_auth_enabled = false;
                }
                let core = Arc::new(CoreManager::new(Arc::clone(&state)));
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                let srv = tokio::spawn(run_server_on_listener(
                    listener,
                    addr.to_string(),
                    String::new(),
                    Arc::clone(&state),
                    Arc::clone(&core),
                ));

                let (status, val) = send_http_request(
                    addr,
                    "GET",
                    "/api/core/switch-history?limit=10&group=sec_a&reason=failover",
                    None,
                )
                .await;
                assert_eq!(status, 200, "{val}");
                assert!(val["events"].is_array(), "{val}");
                assert!(val.get("stats").is_some(), "{val}");
                #[cfg(not(feature = "switch-history"))]
                {
                    assert_eq!(val["disabled"], true, "{val}");
                    assert_eq!(val["events"].as_array().unwrap().len(), 0);
                }

                srv.abort();
                let _ = std::fs::remove_dir_all(&dir);
            });
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn test_extensions_userscript_ticket_and_bearer_cors() {
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async {
                let dir = std::env::temp_dir().join(format!(
                    "tachyon_ext_test_{}_{}",
                    std::process::id(),
                    crate::crypto_gen::generate_hex(4)
                ));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
                {
                    let mut d = state.data.write().await;
                    d.settings.panel_auth_enabled = true;
                    d.settings.agent_api_token = "secret-ext-token-xyz".to_string();
                    d.sections.push(RoutingSection {
                        id: "main".to_string(),
                        enabled: true,
                        action: "proxy".to_string(),
                        ..Default::default()
                    });
                }
                let core = Arc::new(CoreManager::new(Arc::clone(&state)));
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                let srv = tokio::spawn(run_server_on_listener(
                    listener,
                    addr.to_string(),
                    String::new(),
                    Arc::clone(&state),
                    Arc::clone(&core),
                ));

                async fn raw_req(addr: std::net::SocketAddr, req: &str) -> (u16, String) {
                    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
                    stream.write_all(req.as_bytes()).await.unwrap();
                    let mut buf = Vec::new();
                    stream.read_to_end(&mut buf).await.unwrap();
                    let text = String::from_utf8_lossy(&buf).to_string();
                    let code = text
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .and_then(|c| c.parse::<u16>().ok())
                        .unwrap_or(0);
                    (code, text)
                }

                // 1. Public userscript endpoint omits secret token.
                let (st_pub, resp_pub) = raw_req(
                    addr,
                    &format!("GET /api/extensions/tachyon-helper.user.js HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"),
                )
                .await;
                assert_eq!(st_pub, 200);
                assert!(resp_pub.contains("application/javascript"));
                assert!(resp_pub.contains("@name         Tachyon Router Helper"));
                assert!(
                    resp_pub.contains(&format!("// @connect      {}", addr.ip())),
                    "{resp_pub}"
                );
                assert!(resp_pub.contains("fullscreenchange"), "{resp_pub}");
                assert!(!resp_pub.contains("secret-ext-token-xyz"));

                // 1b. OPTIONS preflight returns PNA header (including PNA-only preflight without Authorization).
                let (st_opt, resp_opt) = raw_req(
                    addr,
                    &format!(
                        "OPTIONS /api/core/route-domains-batch HTTP/1.1\r\nHost: {addr}\r\nOrigin: https://any-site.example\r\nAccess-Control-Request-Method: POST\r\nAccess-Control-Request-Headers: authorization, content-type\r\nConnection: close\r\n\r\n"
                    ),
                )
                .await;
                assert_eq!(st_opt, 204, "{resp_opt}");
                assert!(
                    resp_opt.contains("Access-Control-Allow-Private-Network: true"),
                    "{resp_opt}"
                );
                assert!(
                    resp_opt.contains("Access-Control-Allow-Origin: https://any-site.example"),
                    "{resp_opt}"
                );

                let (st_pna, resp_pna) = raw_req(
                    addr,
                    &format!(
                        "OPTIONS /api/core/route-domains-batch HTTP/1.1\r\nHost: {addr}\r\nOrigin: https://pna-only.example\r\nAccess-Control-Request-Method: GET\r\nAccess-Control-Request-Private-Network: true\r\nConnection: close\r\n\r\n"
                    ),
                )
                .await;
                assert_eq!(st_pna, 204, "{resp_pna}");
                assert!(
                    !resp_pna.contains("Access-Control-Allow-Private-Network: true"),
                    "{resp_pna}"
                );
                assert!(
                    !resp_pna.contains("Access-Control-Allow-Origin: https://pna-only.example"),
                    "{resp_pna}"
                );

                // 2. Ticketed install URL embeds token; invalid ticket returns 403.
                let ticket = extensions::issue_userscript_ticket();
                let (st_bad, _) = raw_req(
                    addr,
                    &format!("GET /api/extensions/deadbeef/tachyon-helper.user.js HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"),
                )
                .await;
                assert_eq!(st_bad, 403);
                let (st_tok, resp_tok) = raw_req(
                    addr,
                    &format!("GET /api/extensions/{ticket}/tachyon-helper.user.js HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"),
                )
                .await;
                assert_eq!(st_tok, 200);
                assert!(resp_tok.contains("secret-ext-token-xyz"));

                // 3. Cross-origin POST rejected without Bearer token, allowed with valid Bearer token.
                let body = r#"{"action":"add","section_id":"main","domains":["example.com"]}"#;
                let (st_rej, _) = raw_req(
                    addr,
                    &format!(
                        "POST /api/core/route-domains-batch HTTP/1.1\r\nHost: {addr}\r\nOrigin: https://evil.example\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    ),
                )
                .await;
                assert_eq!(st_rej, 403);

                let (st_ok, resp_ok) = raw_req(
                    addr,
                    &format!(
                        "POST /api/core/route-domains-batch HTTP/1.1\r\nHost: {addr}\r\nOrigin: https://any-site.example\r\nAuthorization: Bearer secret-ext-token-xyz\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    ),
                )
                .await;
                assert_eq!(st_ok, 200, "{resp_ok}");
                assert!(
                    resp_ok.contains("Access-Control-Allow-Origin: https://any-site.example"),
                    "{resp_ok}"
                );
                assert!(
                    resp_ok.contains("Access-Control-Allow-Private-Network: true"),
                    "{resp_ok}"
                );
                assert!(resp_ok.contains("\"changed\":1"), "{resp_ok}");

                srv.abort();
                let _ = std::fs::remove_dir_all(&dir);
            });
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn test_apply_settings_save_payload_validates_scheduled_core_restart() {
    let base = crate::store::GlobalSettings::default();
    let ok_bool = apply_settings_save_payload(
        &base,
        &serde_json::json!({
            "scheduled_core_restart_enabled": true,
            "scheduled_core_restart_time": "03:45"
        }),
    )
    .expect("valid bool payload should succeed");
    assert!(ok_bool.scheduled_core_restart_enabled);
    assert_eq!(ok_bool.scheduled_core_restart_time, "03:45");

    let ok_str = apply_settings_save_payload(
        &base,
        &serde_json::json!({
            "scheduled_core_restart_enabled": "1",
            "scheduled_core_restart_time": "00:00"
        }),
    )
    .expect("valid string bool payload should succeed");
    assert!(ok_str.scheduled_core_restart_enabled);
    assert_eq!(ok_str.scheduled_core_restart_time, "00:00");

    let err = apply_settings_save_payload(
        &base,
        &serde_json::json!({ "scheduled_core_restart_time": "25:99" }),
    )
    .expect_err("invalid HH:MM must be rejected");
    assert!(err.contains("scheduled_core_restart_time"), "{err}");
}

#[test]
fn test_internal_cli_exec_forwards_engine_status_and_blocks_without_ipc_token() {
    std::thread::Builder::new()
        .name("api-cli-ipc-test".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    let dir = std::env::temp_dir().join(format!(
                        "tachyon_internal_cli_exec_test_{}_{:08x}",
                        std::process::id(),
                        rand::random::<u32>()
                    ));
                    std::fs::create_dir_all(&dir).unwrap();
                    let store_path = dir.join("tachyon.yaml");
                    let state = Arc::new(AppState::load_or_create(&store_path).unwrap());
                    let ipc_tok = state.local_ipc_token.clone();
                    assert!(!ipc_tok.is_empty());
                    {
                        let mut d = state.data.write().await;
                        d.settings.panel_auth_enabled = false;
                    }
                    {
                        let mut live = state.live.write().await;
                        live.core_running = true;
                        live.core_pid = Some(4242);
                        live.core_uptime_secs = 170;
                        live.core_version = "0.7.8".to_string();
                    }
                    let core = Arc::new(CoreManager::new(Arc::clone(&state)));
                    core.set_manual_stop(true);
                    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                    let addr = listener.local_addr().unwrap();
                    let srv = tokio::spawn(run_server_on_listener(
                        listener,
                        addr.to_string(),
                        String::new(),
                        Arc::clone(&state),
                        Arc::clone(&core),
                    ));

                    let body = r#"{"args":["engine_status"]}"#;
                    let send_req = |ipc_header: String| async move {
                        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
                        let req = format!(
                            "POST /api/internal/cli-exec HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\n{ipc_header}Connection: close\r\nContent-Length: {}\r\n\r\n{body}",
                            addr.port(),
                            body.len()
                        );
                        s.write_all(req.as_bytes()).await.unwrap();
                        let mut resp = Vec::new();
                        s.read_to_end(&mut resp).await.unwrap();
                        let text = String::from_utf8_lossy(&resp).to_string();
                        let (head, json_body) = text.split_once("\r\n\r\n").unwrap();
                        let status: u16 = head
                            .lines()
                            .next()
                            .unwrap()
                            .split_whitespace()
                            .nth(1)
                            .unwrap()
                            .parse()
                            .unwrap();
                        let val: Value = serde_json::from_str(json_body).unwrap();
                        (status, val)
                    };

                    // Without IPC token, must be rejected with 403 even when panel_auth_enabled = false.
                    let (st_no_tok, _) = send_req(String::new()).await;
                    assert_eq!(st_no_tok, 403);

                    // With valid loopback IPC token, returns live daemon engine_status.
                    let hdr = format!("X-Tachyon-Local-Token: {ipc_tok}\r\n");
                    let (st_ok, ok_val) = send_req(hdr).await;
                    assert_eq!(st_ok, 200, "{ok_val}");
                    assert_eq!(ok_val["code"], 0);
                    let inner: Value =
                        serde_json::from_str(ok_val["stdout"].as_str().unwrap()).unwrap();
                    assert_eq!(inner["running"], true);
                    assert_eq!(inner["pid"], 4242);
                    assert_eq!(inner["uptime_seconds"], 170);
                    assert_eq!(inner["version"], "0.7.8");

                    // With panel_auth_enabled = true and no IPC token, rejected with 401.
                    state.data.write().await.settings.panel_auth_enabled = true;
                    let (st_auth_on, _) = send_req(String::new()).await;
                    assert_eq!(st_auth_on, 401);

                    srv.abort();
                    let _ = std::fs::remove_dir_all(&dir);
                });
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn test_agent_section_toggle_supports_section_id_and_rejects_missing() {
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async {
                let dir =
                    std::env::temp_dir().join(format!("tachyon-toggle-api-{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
                {
                    let mut d = state.data.write().await;
                    d.settings.panel_auth_enabled = false;
                    d.sections.push(crate::store::RoutingSection {
                        id: "sec_toggle_test".to_string(),
                        enabled: true,
                        action: "connection".to_string(),
                        connection_type: "proxy".to_string(),
                        ..Default::default()
                    });
                }
                let core = Arc::new(CoreManager::new(Arc::clone(&state)));
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                let srv = tokio::spawn(run_server_on_listener(
                    listener,
                    addr.to_string(),
                    String::new(),
                    Arc::clone(&state),
                    Arc::clone(&core),
                ));

                let (st_missing, _) = send_http_request(
                    addr,
                    "POST",
                    "/api/agent/v1/section/toggle",
                    Some(&json!({})),
                )
                .await;
                assert_eq!(st_missing, 400);

                let (st_404, _) = send_http_request(
                    addr,
                    "POST",
                    "/api/agent/v1/section/toggle",
                    Some(&json!({"section_id": "nonexistent", "enabled": false})),
                )
                .await;
                assert_eq!(st_404, 404);

                let (st_off, val_off) = send_http_request(
                    addr,
                    "POST",
                    "/api/agent/v1/section/toggle",
                    Some(&json!({"section_id": "sec_toggle_test", "enabled": false})),
                )
                .await;
                assert_eq!(st_off, 200, "{val_off}");
                assert!(
                    !state
                        .data
                        .read()
                        .await
                        .sections
                        .iter()
                        .find(|s| s.id == "sec_toggle_test")
                        .unwrap()
                        .enabled
                );

                let (st_on, val_on) = send_http_request(
                    addr,
                    "POST",
                    "/api/agent/v1/section/toggle",
                    Some(&json!({"id": "sec_toggle_test", "enabled": true})),
                )
                .await;
                assert_eq!(st_on, 200, "{val_on}");
                assert!(
                    state
                        .data
                        .read()
                        .await
                        .sections
                        .iter()
                        .find(|s| s.id == "sec_toggle_test")
                        .unwrap()
                        .enabled
                );

                srv.abort();
                let _ = std::fs::remove_dir_all(&dir);
            });
        })
        .unwrap()
        .join()
        .unwrap();
}
