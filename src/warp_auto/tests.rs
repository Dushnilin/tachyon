use super::policy::*;
use super::*;
use crate::config_gen::compile_core_config;
use crate::core_mgr::WarpAccountBundle;
use crate::crypto_gen::redact_json_value;
use crate::store::{
    BalancerConfig, OutboundGroup, OutboundSource, RouterStoreData, RoutingSection,
};

fn sample_src(id: &str) -> OutboundSource {
    OutboundSource {
        id: id.to_string(),
        enabled: true,
        name: "WARP Auto Test".to_string(),
        source_type: "warp_auto".to_string(),
        warp_auto_protocol: "awg31".to_string(),
        warp_auto_count: 3,
        ..Default::default()
    }
}

#[allow(clippy::too_many_arguments)]
fn make_cand(
    ep: &str,
    colo: &str,
    cc: &str,
    ec: &str,
    ms: u32,
    yt: bool,
    dc: bool,
    tg: bool,
) -> VerifiedCandidate {
    let host = ep.split(':').next().unwrap_or(ep).to_string();
    let port = ep
        .rsplit(':')
        .next()
        .and_then(|p| p.parse().ok())
        .unwrap_or(2408);
    VerifiedCandidate {
        protocol: "awg31".to_string(),
        endpoint: ep.to_string(),
        host,
        port,
        sni: DEFAULT_MASQUE_SNI.to_string(),
        i1: DEFAULT_AWG_I1.to_string(),
        colo: colo.to_string(),
        colo_country: cc.to_string(),
        exit_country: ec.to_string(),
        latency_ms: ms,
        jitter_ms: 4,
        loss_pct: 0.0,
        torn: false,
        data_ok: true,
        data_bytes: 65_536,
        youtube_ok: Some(yt),
        discord_ok: Some(dc),
        telegram_ok: Some(tg),
        custom_url_ok: None,
        verified_unix: 1_700_000_000,
        ..Default::default()
    }
}

#[test]
fn separate_colo_and_exit_country_filters_without_hardcoded_defaults() {
    let mut src = sample_src("wa1");
    // Default empty filters allow DME/RU
    assert!(matches_geo_filters(&src, "DME", "RU", "RU"));

    // Exclude DME colo only: FRA with ColoCountry=DE and ExitCountry=RU MUST pass!
    src.warp_auto_exclude_colos = vec!["dme".to_string()];
    assert!(!matches_geo_filters(&src, "DME", "RU", "RU"));
    assert!(matches_geo_filters(&src, "FRA", "DE", "RU"));
    assert!(matches_geo_filters(&src, "AMS", "NL", "NL"));

    // Exclude ExitCountry RU: now FRA/DE + ExitRU must fail while AMS/NL passes
    src.warp_auto_exclude_exit_countries = vec!["RU".to_string()];
    assert!(!matches_geo_filters(&src, "FRA", "DE", "RU"));
    assert!(matches_geo_filters(&src, "AMS", "NL", "NL"));

    // Include ColoCountry DE,FR explicitly
    src.warp_auto_exclude_exit_countries.clear();
    src.warp_auto_include_colo_countries = vec!["DE,FR".to_string()];
    assert!(matches_geo_filters(&src, "FRA", "DE", "RU"));
    assert!(!matches_geo_filters(&src, "AMS", "NL", "NL"));
}

#[test]
fn custom_url_validator_blocks_ssrf_and_allows_public_https() {
    assert!(validate_custom_probe_url("").unwrap().is_empty());
    assert!(validate_custom_probe_url("https://example.com/healthz").is_ok());
    assert!(validate_custom_probe_url("ftp://example.com/a").is_err());
    assert!(validate_custom_probe_url("http://127.0.0.1:8080/status").is_err());
    assert!(validate_custom_probe_url("http://169.254.169.254/latest/meta-data/").is_err());
    assert!(validate_custom_probe_url("http://10.0.0.1/admin").is_err());
    assert!(validate_custom_probe_url("http://192.168.1.1/").is_err());
    assert!(validate_custom_probe_url("http://100.64.0.1/").is_err());
    assert!(validate_custom_probe_url("https://user:pass@example.com/").is_err());
    assert!(validate_custom_probe_url("http://router.local/api").is_err());
}

#[test]
fn filter_and_app_verify_before_ranking_rejects_fast_broken_dme() {
    let mut src = sample_src("wa1");
    src.warp_auto_check_youtube = true;
    src.warp_auto_check_telegram = true;
    src.warp_auto_exclude_colos = vec!["DME".to_string()];

    let candidates = vec![
        // Fastest RTT (20ms) & valid data, but DME + YT/TG broken
        make_cand(
            "8.39.204.138:2408",
            "DME",
            "RU",
            "RU",
            20,
            false,
            true,
            false,
        ),
        // Low RTT (45ms) & FRA colo, passes YT+TG -> must win even though slower than DME
        make_cand(
            "188.114.96.106:2408",
            "FRA",
            "DE",
            "RU",
            45,
            true,
            true,
            true,
        ),
        // Zero data transfer despite FRA/all apps true -> rejected
        {
            let mut bad_data = make_cand(
                "162.159.198.1:8095",
                "AMS",
                "NL",
                "NL",
                15,
                true,
                true,
                true,
            );
            bad_data.data_bytes = 512;
            bad_data
        },
    ];

    let ranked = rank_verified_candidates(&src, &candidates);
    assert_eq!(ranked.len(), 1);
    assert_eq!(ranked[0].endpoint, "188.114.96.106:2408");
    assert_eq!(ranked[0].colo, "FRA");
    assert_eq!(ranked[0].exit_country, "RU");
}

#[test]
fn conservative_policy_preserves_healthy_slots_against_faster_candidates_and_wan_loss() {
    let src = sample_src("wa1");
    let existing = vec![
        WarpSlotState {
            slot: 1,
            tag: "warp-auto-wa1-1".to_string(),
            protocol: "awg31".to_string(),
            endpoint: "188.114.96.106:2408".to_string(),
            host: "188.114.96.106".to_string(),
            port: 2408,
            colo: "FRA".to_string(),
            colo_country: "DE".to_string(),
            exit_country: "RU".to_string(),
            latency_ms: 95,
            data_ok: true,
            data_bytes: 65_536,
            health: SlotHealthState::Healthy,
            last_replaced_unix: 1000,
            ..Default::default()
        },
        WarpSlotState {
            slot: 2,
            tag: "warp-auto-wa1-2".to_string(),
            protocol: "awg31".to_string(),
            endpoint: "8.35.211.102:2408".to_string(),
            host: "8.35.211.102".to_string(),
            port: 2408,
            colo: "AMS".to_string(),
            colo_country: "NL".to_string(),
            exit_country: "NL".to_string(),
            latency_ms: 110,
            data_ok: true,
            data_bytes: 65_536,
            health: SlotHealthState::Suspect,
            fail_streak: 1,
            last_replaced_unix: 1000,
            ..Default::default()
        },
        WarpSlotState {
            slot: 3,
            tag: "warp-auto-wa1-3".to_string(),
            protocol: "awg31".to_string(),
            endpoint: "8.34.70.202:2408".to_string(),
            host: "8.34.70.202".to_string(),
            port: 2408,
            colo: "WRO".to_string(),
            colo_country: "PL".to_string(),
            exit_country: "PL".to_string(),
            latency_ms: 130,
            data_ok: true,
            data_bytes: 65_536,
            health: SlotHealthState::Degraded,
            fail_streak: 2,
            last_replaced_unix: 1000,
            ..Default::default()
        },
    ];

    let much_faster = vec![
        make_cand("162.159.198.1:443", "HEL", "FI", "FI", 12, true, true, true),
        make_cand("162.159.198.2:443", "ARN", "SE", "SE", 15, true, true, true),
    ];

    // 1. WAN down -> freeze all slots!
    let (wan_frozen, plan_wan) =
        plan_pool_reconciliation(&src, false, &existing, &much_faster, 5000, 900, false);
    assert!(!plan_wan.config_changed);
    assert_eq!(plan_wan.aborted_reason.as_deref(), Some("wan_down"));
    assert_eq!(wan_frozen[2].endpoint, "8.34.70.202:2408");

    // 2. Empty candidates -> never wipe pool!
    let (empty_kept, plan_empty) =
        plan_pool_reconciliation(&src, true, &existing, &[], 5000, 900, false);
    assert!(!plan_empty.config_changed);
    assert_eq!(empty_kept[0].endpoint, "188.114.96.106:2408");

    // 3. Cooldown active on degraded slot 3 (only 200s since replacement < 900s)
    let (_cd_kept, plan_cd) =
        plan_pool_reconciliation(&src, true, &existing, &much_faster, 1200, 900, false);
    assert!(!plan_cd.config_changed);

    // 4. Past cooldown: slots 1 (Healthy) and 2 (Suspect 1-strike) stay untouched EVEN WITH 12ms candidate;
    //    ONLY slot 3 (Degraded fail_streak==2) is replaced, keeping exact tag warp-auto-wa1-3!
    let (reconciled, plan_ok) =
        plan_pool_reconciliation(&src, true, &existing, &much_faster, 3000, 900, false);
    assert!(plan_ok.config_changed);
    assert_eq!(plan_ok.kept_healthy_slots, vec![1, 2]);
    assert_eq!(plan_ok.replaced_slots, vec![3]);
    assert_eq!(reconciled[0].endpoint, "188.114.96.106:2408");
    assert_eq!(reconciled[1].endpoint, "8.35.211.102:2408");
    assert_eq!(reconciled[2].endpoint, "162.159.198.1:443");
    assert_eq!(reconciled[2].tag, "warp-auto-wa1-3");

    // 5. Pinned slot is NEVER replaced even when Degraded with fail_streak >= 2 (unless force=true or manually unpinned)
    let mut src_pinned = src.clone();
    src_pinned.warp_auto_pinned_slots = vec![3];
    let mut existing_pinned = existing.clone();
    existing_pinned[2].pinned = true;
    let (pinned_kept, plan_pin) = plan_pool_reconciliation(
        &src_pinned,
        true,
        &existing_pinned,
        &much_faster,
        3000,
        900,
        false,
    );
    assert!(!plan_pin.config_changed);
    assert!(plan_pin.replaced_slots.is_empty());
    assert_eq!(pinned_kept[2].endpoint, "8.34.70.202:2408");
    assert!(pinned_kept[2].pinned);
}

#[test]
fn mid_scan_config_hash_detects_user_edits() {
    let s1 = sample_src("wa_hash");
    let h1 = source_config_hash(&s1);

    let mut s2 = s1.clone();
    s2.warp_auto_exclude_colos = vec!["DME".to_string()];
    assert_ne!(h1, source_config_hash(&s2));

    let mut s3 = s1.clone();
    s3.warp_auto_check_youtube = true;
    assert_ne!(h1, source_config_hash(&s3));

    // Non-filter display fields keep the hash identical
    let mut s4 = s1.clone();
    s4.name = "Renamed Only".to_string();
    assert_eq!(h1, source_config_hash(&s4));
}

#[test]
fn stable_slot_tags_compile_to_core_endpoints_and_preserve_priority_failover() {
    let mut src = sample_src("wa1");
    let slot1 = WarpSlotState {
        slot: 1,
        tag: "warp-auto-wa1-1".to_string(),
        protocol: "awg31".to_string(),
        endpoint: "188.114.96.106:2408".to_string(),
        host: "188.114.96.106".to_string(),
        port: 2408,
        colo: "FRA".to_string(),
        colo_country: "DE".to_string(),
        exit_country: "RU".to_string(),
        health: SlotHealthState::Healthy,
        account: WarpAccountBundle {
            wg_private_key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".to_string(),
            wg_peer_public_key: "bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo=".to_string(),
            wg_ipv4: "172.16.0.2".to_string(),
            wg_reserved: vec![1, 2, 3],
            ..Default::default()
        },
        ..Default::default()
    };
    let slot2 = WarpSlotState {
        slot: 2,
        tag: "warp-auto-wa1-2".to_string(),
        protocol: "masque".to_string(),
        endpoint: "162.159.198.1:8095".to_string(),
        host: "162.159.198.1".to_string(),
        port: 8095,
        sni: DEFAULT_MASQUE_SNI.to_string(),
        colo: "AMS".to_string(),
        colo_country: "NL".to_string(),
        exit_country: "NL".to_string(),
        health: SlotHealthState::Healthy,
        account: WarpAccountBundle {
            masque_private_key: "PRIVDER".to_string(),
            masque_peer_public_key: "PUBSPKI".to_string(),
            masque_ipv4: "172.16.0.2".to_string(),
            ..Default::default()
        },
        ..Default::default()
    };
    src.cached_nodes = materialize_cached_nodes(&[slot1.clone(), slot2]);

    let mut store = RouterStoreData::default();
    store.outbound_sources.push(src.clone());
    store.outbound_groups = vec![
        OutboundGroup {
            id: "tier_p1".to_string(),
            enabled: true,
            name: "WARP P1".to_string(),
            source_refs: vec!["wa1".to_string()],
            filter_mode: "include".to_string(),
            include_servers: vec!["warp-auto-wa1-1".to_string()],
            ..Default::default()
        },
        OutboundGroup {
            id: "tier_p2".to_string(),
            enabled: true,
            name: "WARP P2".to_string(),
            source_refs: vec!["wa1".to_string()],
            filter_mode: "include".to_string(),
            include_servers: vec!["warp-auto-wa1-2".to_string()],
            ..Default::default()
        },
    ];
    store.balancers.push(BalancerConfig {
        id: "bal_wa".to_string(),
        enabled: true,
        name: "WARP Failover".to_string(),
        balancer_type: "priority".to_string(),
        mode: "priority".to_string(),
        outbound_group_levels: vec!["tier_p1".to_string(), "tier_p2".to_string()],
        ..Default::default()
    });
    store.sections.push(RoutingSection {
        id: "sec_wa".to_string(),
        enabled: true,
        label: "WARP Sec".to_string(),
        action: "proxy".to_string(),
        connection_type: "proxy".to_string(),
        user_domains: vec!["youtube.com".to_string()],
        outbound_source_refs: vec!["wa1".to_string()],
        outbound_group_refs: vec!["tier_p1".to_string(), "tier_p2".to_string()],
        balancer_refs: vec!["bal_wa".to_string()],
        ..Default::default()
    });

    let compiled = compile_core_config(&store).expect("compile_core_config must succeed");
    // AWG31 moved to Core endpoints[], MASQUE kept in outbounds[], Priority tiers reference exact stable tags!
    let eps = compiled["endpoints"].as_array().unwrap();
    assert!(eps.iter().any(|e| e["tag"] == "warp-auto-wa1-1"));
    let obs = compiled["outbounds"].as_array().unwrap();
    assert!(
        obs.iter()
            .any(|o| o["tag"] == "warp-auto-wa1-2" && o["type"] == "masque")
    );
    let bal = obs
        .iter()
        .find(|o| o.get("tag").and_then(Value::as_str) == Some("bal-sec_wa-bal_wa"))
        .expect("priority balancer outbound must be present");
    assert_eq!(
        bal["balancer"]["tiers"],
        json!([["warp-auto-wa1-1"], ["warp-auto-wa1-2"]])
    );
    let bal_obs = bal["outbounds"].as_array().unwrap();
    assert_eq!(
        bal_obs,
        &vec![json!("warp-auto-wa1-1"), json!("warp-auto-wa1-2")]
    );

    // Public status never exposes private keys or tokens
    let pub_st = to_public_status(
        &src,
        &WarpAutoStateFile {
            source_id: "wa1".to_string(),
            slots: vec![slot1],
            ..Default::default()
        },
    );
    let pub_json = serde_json::to_string(&pub_st).unwrap();
    assert!(!pub_json.contains("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="));
    assert!(!pub_json.contains("PRIVDER"));
    let redacted = redact_json_value(&serde_json::to_value(&pub_st).unwrap());
    assert_eq!(redacted["slots"][0]["tag"], "warp-auto-wa1-1");
}

#[test]
fn strip_pem_armour_and_masque_slot_strip_headers() {
    let pem = "-----BEGIN PUBLIC KEY-----\nMFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE\nabc123==\n-----END PUBLIC KEY-----\n";
    assert_eq!(
        strip_pem_armour(pem),
        "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEabc123=="
    );
    assert_eq!(strip_pem_armour("bareBase64Key=="), "bareBase64Key==");

    let mut slot = WarpSlotState {
        slot: 1,
        tag: "warp-auto-wa1-1".to_string(),
        protocol: "masque".to_string(),
        endpoint: "162.159.198.1:8095".to_string(),
        host: "162.159.198.1".to_string(),
        port: 8095,
        sni: DEFAULT_MASQUE_SNI.to_string(),
        health: SlotHealthState::Healthy,
        account: WarpAccountBundle {
            masque_private_key: "-----BEGIN PRIVATE KEY-----\nPRIVB64\n-----END PRIVATE KEY-----\n"
                .to_string(),
            masque_peer_public_key: pem.to_string(),
            masque_ipv4: "172.16.0.2".to_string(),
            ..Default::default()
        },
        ..Default::default()
    };
    let node = slot_to_parsed_proxy_node(&slot).expect("valid masque slot");
    assert_eq!(node.outbound_json["private_key"], "PRIVB64");
    assert_eq!(
        node.outbound_json["public_key"],
        "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEabc123=="
    );
    slot.account.masque_peer_public_key.clear();
    assert!(slot_to_parsed_proxy_node(&slot).is_none());
}

#[test]
fn proxied_curl_parser_and_googlevideo_report_mapping_validation() {
    let raw_proxied = b"HTTP/1.1 200 Connection established\r\nProxy-Agent: tachyon-core\r\n\r\nHTTP/2 200 \r\ncontent-type: text/plain\r\n\r\n192.0.2.0/24 => fra16s69 (192.0.2.0/24)\n198.51.100.0/24 => par21s13 (198.51.100.0/24)\n";
    let (code, body) = parse_proxied_curl_include_response(raw_proxied)
        .expect("must skip proxy CONNECT block and parse origin status");
    assert_eq!(code, 200);
    assert!(is_valid_googlevideo_report_mapping(code, &body));

    let raw_block = b"HTTP/1.1 200 Connection established\r\n\r\nHTTP/2 403\r\n\r\nblocked";
    let (code403, body403) = parse_proxied_curl_include_response(raw_block).unwrap();
    assert_eq!(code403, 403);
    assert!(!is_valid_googlevideo_report_mapping(code403, &body403));
    assert!(!is_valid_googlevideo_report_mapping(
        200,
        "<html>Access Denied</html>"
    ));
}

fn make_slot(slot: u8, sid: &str, ep: &str, key: &str, health: SlotHealthState) -> WarpSlotState {
    let host = ep.split(':').next().unwrap_or(ep).to_string();
    let port = ep
        .rsplit(':')
        .next()
        .and_then(|p| p.parse().ok())
        .unwrap_or(2408);
    WarpSlotState {
        slot,
        tag: slot_tag(sid, slot),
        protocol: "awg31".to_string(),
        endpoint: ep.to_string(),
        host,
        port,
        i1: DEFAULT_AWG_I1.to_string(),
        colo: "FRA".to_string(),
        colo_country: "DE".to_string(),
        exit_country: "DE".to_string(),
        latency_ms: 85,
        data_ok: true,
        data_bytes: 65_536,
        health,
        last_replaced_unix: 1000,
        account: WarpAccountBundle {
            wg_private_key: key.to_string(),
            wg_peer_public_key: "bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo=".to_string(),
            wg_ipv4: "172.16.0.2".to_string(),
            wg_reserved: vec![1, 2, 3],
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
fn manual_interval_zero_preserved_while_unset_defaults_to_360() {
    let mut s = sample_src("wa_int");
    assert_eq!(s.warp_auto_interval_mins, None);
    assert_eq!(effective_interval_mins(&s), DEFAULT_INTERVAL_MINS);

    s.warp_auto_interval_mins = Some(0);
    assert_eq!(effective_interval_mins(&s), 0);

    s.warp_auto_interval_mins = Some(5);
    assert_eq!(effective_interval_mins(&s), 15);

    s.warp_auto_interval_mins = Some(60);
    assert_eq!(effective_interval_mins(&s), 60);
}

#[test]
fn hardened_ssrf_and_temp_core_private_ip_rules() {
    for bad in [
        "http://2130706433/admin",
        "http://0x7f000001/",
        "http://0177.0.0.1/",
        "http://127.1/",
        "http://router/",
        "http://nas.lan/api",
        "http://gateway.home.arpa/",
        "http://[::ffff:127.0.0.1]/",
        "http://[64:ff9b::127.0.0.1]/",
        "http://[64:ff9b:1::1]/",
        "https://198.18.0.1/health",
    ] {
        assert!(
            validate_custom_probe_url(bad).is_err(),
            "expected SSRF rejection for {bad}"
        );
    }
    assert!(validate_custom_probe_url("https://api.ipify.org/?format=json").is_ok());

    let cfg = build_temp_probe_core_config(
        vec![
            json!({ "type": "mixed", "tag": "in-0", "listen": "127.0.0.1", "listen_port": 18080 }),
        ],
        vec![],
        vec![json!({ "type": "direct", "tag": "direct" })],
        vec![json!({ "inbound": ["in-0"], "outbound": "direct" })],
        19090,
    );
    let rules = cfg["route"]["rules"].as_array().unwrap();
    assert_eq!(rules[0]["action"], "sniff");
    assert_eq!(rules[1]["ip_is_private"], true);
    assert_eq!(rules[1]["action"], "reject");
    assert_eq!(rules[2]["action"], "reject");
    assert!(rules[2]["ip_cidr"].as_array().unwrap().len() >= 10);
    assert_eq!(rules[3]["inbound"], json!(["in-0"]));
    assert_eq!(rules[3]["outbound"], "direct");
    assert!(
        !rules
            .iter()
            .any(|r| r.get("action").and_then(|v| v.as_str()) == Some("resolve")),
        "temp probe config must not force direct DNS resolve before proxy outbound rules"
    );
    assert_eq!(
        cfg["route"]["default_mark"],
        json!(crate::net_stack::BYPASS_FWMARK_U32)
    );
    assert_eq!(cfg["route"]["auto_detect_interface"], json!(true));
    assert_eq!(cfg["dns"]["servers"][0]["server_port"], json!(443));
    assert!(
        cfg["dns"]["servers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["tag"] == "dns-local-udp" && s["server_port"] == json!(53))
    );
}

#[test]
fn dashboard_selector_and_failover_protect_working_and_degraded_slots() {
    let mut src = sample_src("wa_prot");
    src.warp_auto_replace_degraded = true;
    let mut s1 = make_slot(
        1,
        "wa_prot",
        "188.114.96.1:2408",
        "K1=",
        SlotHealthState::Degraded,
    );
    s1.degraded_streak = 3;
    let mut s2 = make_slot(
        2,
        "wa_prot",
        "188.114.96.2:2408",
        "K2=",
        SlotHealthState::Degraded,
    );
    s2.degraded_streak = 3;
    let mut s3 = make_slot(
        3,
        "wa_prot",
        "188.114.96.3:2408",
        "K3=",
        SlotHealthState::Degraded,
    );
    s3.degraded_streak = 3;

    let proxies_resp = json!({
        "proxies": {
            "sel-sec1": { "type": "Selector", "now": "warp-auto-wa_prot-1" }
        }
    });
    let manual = collect_manually_selected_tags(Some(&proxies_resp), &RouterStoreData::default());
    assert!(manual.contains("warp-auto-wa_prot-1"));

    let mut store = RouterStoreData::default();
    store.outbound_groups.push(OutboundGroup {
        id: "pf1".to_string(),
        enabled: true,
        include_servers: vec!["warp-auto-wa_prot-2".to_string()],
        ..Default::default()
    });
    let failover = collect_failover_bound_tags(&store, "wa_prot");
    assert!(failover.contains("warp-auto-wa_prot-2"));

    let cands = vec![make_cand(
        "162.159.192.9:2408",
        "FRA",
        "DE",
        "DE",
        15,
        true,
        true,
        true,
    )];
    let (next, plan) = plan_pool_reconciliation_with_protection(
        &src,
        true,
        &[s1, s2, s3],
        &cands,
        5000,
        900,
        true,
        &manual,
        &failover,
    );
    // Slots 1 (Dashboard selected) & 2 (Failover bound) MUST stay protected even with replace_degraded=true;
    // ONLY unprotected slot 3 is replaced!
    assert_eq!(plan.kept_healthy_slots, vec![1, 2]);
    assert_eq!(plan.replaced_slots, vec![3]);
    assert_eq!(next[0].endpoint, "188.114.96.1:2408");
    assert_eq!(next[1].endpoint, "188.114.96.2:2408");
    assert_eq!(next[2].endpoint, "162.159.192.9:2408");

    let pub_st = to_public_status_with_protection(
        &src,
        &WarpAutoStateFile {
            source_id: "wa_prot".to_string(),
            slots: next,
            ..Default::default()
        },
        &manual,
        &failover,
    );
    assert!(pub_st.slots[0].manually_selected);
    assert!(pub_st.slots[1].failover_bound);
    assert!(!pub_st.slots[2].manually_selected && !pub_st.slots[2].failover_bound);
}

#[test]
fn degraded_opt_in_only_and_one_of_five_down_keeps_other_four_intact() {
    let mut src = sample_src("wa5");
    src.warp_auto_count = 5;
    src.warp_auto_replace_degraded = false;

    let s1 = make_slot(
        1,
        "wa5",
        "188.114.96.1:2408",
        "PRIV1=",
        SlotHealthState::Healthy,
    );
    let mut s2 = make_slot(
        2,
        "wa5",
        "188.114.96.2:2408",
        "PRIV2=",
        SlotHealthState::Degraded,
    );
    s2.degraded_streak = 4;
    let s3 = make_slot(
        3,
        "wa5",
        "188.114.96.3:2408",
        "PRIV3=",
        SlotHealthState::Healthy,
    );
    let mut s4 = make_slot(
        4,
        "wa5",
        "188.114.96.4:2408",
        "PRIV4=",
        SlotHealthState::Unreachable,
    );
    s4.fail_streak = 2;
    let s5 = make_slot(
        5,
        "wa5",
        "188.114.96.5:2408",
        "PRIV5=",
        SlotHealthState::Healthy,
    );

    let cands = vec![
        make_cand(
            "162.159.192.10:4500",
            "AMS",
            "NL",
            "NL",
            10,
            true,
            true,
            true,
        ),
        make_cand(
            "162.159.195.10:1701",
            "HEL",
            "FI",
            "FI",
            12,
            true,
            true,
            true,
        ),
    ];

    // With replace_degraded = false: Degraded slot 2 stays untouched; ONLY Unreachable slot 4 is replaced!
    let (next, plan) = plan_pool_reconciliation_with_protection(
        &src,
        true,
        &[s1.clone(), s2.clone(), s3.clone(), s4.clone(), s5.clone()],
        &cands,
        5000,
        900,
        true,
        &HashSet::new(),
        &HashSet::new(),
    );
    assert_eq!(plan.kept_healthy_slots, vec![1, 2, 3, 5]);
    assert_eq!(plan.replaced_slots, vec![4]);
    assert_eq!(next[0].account.wg_private_key, "PRIV1=");
    assert_eq!(next[1].account.wg_private_key, "PRIV2=");
    assert_eq!(next[2].account.wg_private_key, "PRIV3=");
    assert_eq!(next[4].account.wg_private_key, "PRIV5=");
    assert_eq!(next[3].endpoint, "162.159.192.10:4500");

    // With replace_degraded = true: now Degraded slot 2 is also replaced!
    src.warp_auto_replace_degraded = true;
    let (_next2, plan2) = plan_pool_reconciliation_with_protection(
        &src,
        true,
        &[s1, s2, s3, s4, s5],
        &cands,
        5000,
        900,
        true,
        &HashSet::new(),
        &HashSet::new(),
    );
    assert_eq!(plan2.replaced_slots, vec![2, 4]);
    assert_eq!(plan2.kept_healthy_slots, vec![1, 3, 5]);
}

#[test]
fn delta_counter_tracking_resets_on_core_pid_change_and_recovery() {
    let s1 = make_slot(
        1,
        "wa_cnt",
        "188.114.96.1:2408",
        "K1=",
        SlotHealthState::Healthy,
    );
    let mut st = WarpAutoStateFile {
        source_id: "wa_cnt".to_string(),
        slots: vec![s1],
        ..Default::default()
    };
    let mut hm = HashMap::new();
    // High historical failures from old uptime should establish baseline ONLY (no false strike!).
    hm.insert(
        "warp-auto-wa_cnt-1".to_string(),
        json!({ "dial_ok": 1000, "dial_fail": 25 }),
    );
    let (_m0, scan0) = update_slot_health_from_runtime_metrics(&mut st, &hm, 100);
    assert!(!scan0);
    assert_eq!(st.slots[0].health, SlotHealthState::Healthy);

    // Delta +3 fails / +0 ok -> Suspect
    hm.insert(
        "warp-auto-wa_cnt-1".to_string(),
        json!({ "dial_ok": 1000, "dial_fail": 28 }),
    );
    let (_m1, scan1) = update_slot_health_from_runtime_metrics(&mut st, &hm, 100);
    assert!(!scan1);
    assert_eq!(st.slots[0].health, SlotHealthState::Suspect);
    assert_eq!(st.slots[0].fail_streak, 1);

    // Delta +2 ok -> recovers cleanly to Healthy
    hm.insert(
        "warp-auto-wa_cnt-1".to_string(),
        json!({ "dial_ok": 1002, "dial_fail": 28 }),
    );
    let (_m2, scan2) = update_slot_health_from_runtime_metrics(&mut st, &hm, 100);
    assert!(!scan2);
    assert_eq!(st.slots[0].health, SlotHealthState::Healthy);
    assert_eq!(st.slots[0].fail_streak, 0);

    // Core restart (PID 100 -> 200): baseline resets without false strike even if fail counters look lower
    hm.insert(
        "warp-auto-wa_cnt-1".to_string(),
        json!({ "dial_ok": 0, "dial_fail": 5 }),
    );
    let (_m3, scan3) = update_slot_health_from_runtime_metrics(&mut st, &hm, 200);
    assert!(!scan3);
    assert_eq!(st.slots[0].health, SlotHealthState::Healthy);

    // Two consecutive intervals of +3 fails / +0 ok under PID 200 -> Unreachable & triggers scan!
    hm.insert(
        "warp-auto-wa_cnt-1".to_string(),
        json!({ "dial_ok": 0, "dial_fail": 8 }),
    );
    assert!(!update_slot_health_from_runtime_metrics(&mut st, &hm, 200).1);
    hm.insert(
        "warp-auto-wa_cnt-1".to_string(),
        json!({ "dial_ok": 0, "dial_fail": 11 }),
    );
    assert!(update_slot_health_from_runtime_metrics(&mut st, &hm, 200).1);
    assert_eq!(st.slots[0].health, SlotHealthState::Unreachable);
}

#[test]
fn active_scan_registration_and_cancellation() {
    {
        let reg =
            ActiveScanRegistration::try_register("wa_reg_test").expect("first scan registers");
        assert!(ActiveScanRegistration::try_register("wa_reg_test").is_none());
        assert!(get_scan_progress("wa_reg_test").running);
        assert!(cancel_warp_auto_scan("wa_reg_test"));
        assert!(reg.control.is_cancelled());
        assert!(get_scan_progress("wa_reg_test").cancel_requested);
    }
    assert!(!get_scan_progress("wa_reg_test").running);
}

#[tokio::test]
async fn two_phase_commit_stale_edit_rollback_and_crash_recovery() {
    let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
    let dir = std::env::temp_dir().join(format!(
        "tachyon_wa_commit_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let store_path = dir.join("tachyon.json");
    let state = AppState::load_or_create(&store_path).unwrap();

    let src = sample_src("wa_tx");
    let scan_hash = source_config_hash(&src);
    let old_slot = make_slot(
        1,
        "wa_tx",
        "188.114.96.1:2408",
        "OLDK=",
        SlotHealthState::Healthy,
    );
    let new_slot = make_slot(
        1,
        "wa_tx",
        "162.159.198.1:8095",
        "NEWK=",
        SlotHealthState::Healthy,
    );

    let mut init_src = src.clone();
    init_src.cached_nodes = materialize_cached_nodes(std::slice::from_ref(&old_slot));
    {
        let mut d = state.data.write().await;
        d.sections.clear();
        d.outbound_groups.clear();
        d.balancers.clear();
        d.outbound_sources.clear();
        d.outbound_sources.push(init_src);
    }
    state.save().await.unwrap();

    let data_dir = data_dir_for_state(&state);
    let st_path = state_file_path(&data_dir, "wa_tx");
    let prev_st = WarpAutoStateFile {
        source_id: "wa_tx".to_string(),
        slots: vec![old_slot.clone()],
        ..Default::default()
    };
    save_state_file(&st_path, &prev_st).unwrap();
    let mut next_st = prev_st.clone();
    next_st.slots = vec![new_slot.clone()];

    // 1. Mid-scan user edit -> DiscardedStale (state file stays old_slot)
    {
        let mut d = state.data.write().await;
        d.outbound_sources[0].warp_auto_exclude_colos = vec!["DME".to_string()];
    }
    let stale_res = apply_reconciled_pool_with_hooks(
        ApplyPoolParams {
            state: &state,
            source_id: "wa_tx",
            scan_hash: &scan_hash,
            st_path: &st_path,
            prev_st: &prev_st,
            next_st: &next_st,
            validate_core_bin: None,
        },
        |_| async { ApplyHookOutcome::Ok },
    )
    .await
    .unwrap();
    assert_eq!(stale_res, TwoPhaseCommitResult::DiscardedStale);
    assert_eq!(
        load_state_file(&st_path).unwrap().slots[0].endpoint,
        "188.114.96.1:2408"
    );
    assert!(!pending_state_file_path(&st_path).exists());

    // Restore matching hash for apply rollback tests
    let edited_hash = {
        let d = state.data.read().await;
        source_config_hash(&d.outbound_sources[0])
    };

    // 2. Core rejection -> full store + state rollback, pending deleted, error counted!
    let rej_res = apply_reconciled_pool_with_hooks(
        ApplyPoolParams {
            state: &state,
            source_id: "wa_tx",
            scan_hash: &edited_hash,
            st_path: &st_path,
            prev_st: &prev_st,
            next_st: &next_st,
            validate_core_bin: None,
        },
        |_| async { ApplyHookOutcome::CoreRejected("invalid endpoint".to_string()) },
    )
    .await;
    assert!(rej_res.is_err());
    assert!(!pending_state_file_path(&st_path).exists());
    assert_eq!(
        load_state_file(&st_path).unwrap().slots[0].endpoint,
        "188.114.96.1:2408"
    );
    assert_eq!(
        load_state_file(&st_path).unwrap().consecutive_scan_errors,
        1
    );
    assert_eq!(
        state.data.read().await.outbound_sources[0].cached_nodes[0].server,
        "188.114.96.1"
    );

    // 3. Post-apply failure -> full store + state rollback too, while preserving fresh probe bundle!
    let mut cur_prev_st = load_state_file(&st_path).unwrap();
    cur_prev_st.probe_wg_account = Some(WarpAccountBundle {
        wg_private_key: "OLD_PROBE_PRIV".to_string(),
        wg_peer_public_key: "OLD_PEER".to_string(),
        ..Default::default()
    });
    let mut next_with_fresh_probe = next_st.clone();
    next_with_fresh_probe.probe_wg_account = Some(WarpAccountBundle {
        wg_private_key: "FRESH_PROBE_PRIV".to_string(),
        wg_peer_public_key: "FRESH_PEER".to_string(),
        wg_reserved: vec![7, 8, 9],
        ..Default::default()
    });
    let post_fail = apply_reconciled_pool_with_hooks(
        ApplyPoolParams {
            state: &state,
            source_id: "wa_tx",
            scan_hash: &edited_hash,
            st_path: &st_path,
            prev_st: &cur_prev_st,
            next_st: &next_with_fresh_probe,
            validate_core_bin: None,
        },
        |_| async { ApplyHookOutcome::PostApplySlotFailed(1, "warp-auto-wa_tx-1".to_string()) },
    )
    .await;
    assert!(post_fail.is_err());
    let rolled = load_state_file(&st_path).unwrap();
    assert_eq!(rolled.slots[0].endpoint, "188.114.96.1:2408");
    assert_eq!(rolled.consecutive_scan_errors, 2);
    assert_eq!(
        rolled
            .probe_wg_account
            .as_ref()
            .map(|a| a.wg_private_key.as_str()),
        Some("FRESH_PROBE_PRIV"),
        "rollback must preserve freshly registered probe credentials"
    );

    // 4. Crash recovery: orphaned .pending when store holds old_slot -> removed;
    //    matching .pending when store holds new_slot -> promoted!
    let pending_path = pending_state_file_path(&st_path);
    save_state_file(&pending_path, &next_st).unwrap();
    reconcile_pending_state_files(&state).await;
    assert!(!pending_path.exists());
    assert_eq!(
        load_state_file(&st_path).unwrap().slots[0].endpoint,
        "188.114.96.1:2408"
    );

    {
        let mut d = state.data.write().await;
        d.outbound_sources[0].cached_nodes =
            materialize_cached_nodes(std::slice::from_ref(&new_slot));
    }
    save_state_file(&pending_path, &next_st).unwrap();
    reconcile_pending_state_files(&state).await;
    assert!(!pending_path.exists());
    assert_eq!(
        load_state_file(&st_path).unwrap().slots[0].endpoint,
        "162.159.198.1:8095"
    );
    {
        let mut d = state.data.write().await;
        d.outbound_sources[0].cached_nodes =
            materialize_cached_nodes(std::slice::from_ref(&old_slot));
    }
    save_state_file(&st_path, &prev_st).unwrap();

    // 5. Clean apply + source deletion cleanup
    let ok_res = apply_reconciled_pool_with_hooks(
        ApplyPoolParams {
            state: &state,
            source_id: "wa_tx",
            scan_hash: &edited_hash,
            st_path: &st_path,
            prev_st: &prev_st,
            next_st: &next_st,
            validate_core_bin: None,
        },
        |_| async { ApplyHookOutcome::Ok },
    )
    .await
    .unwrap();
    assert_eq!(ok_res, TwoPhaseCommitResult::Applied);
    assert!(!pending_path.exists());
    assert_eq!(
        load_state_file(&st_path).unwrap().slots[0].endpoint,
        "162.159.198.1:8095"
    );

    delete_warp_auto_state(&state, "wa_tx");
    assert!(!st_path.exists());
    assert!(!pending_path.exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn scan_cancel_and_immediate_restart_and_temp_guard_cleanup() {
    {
        let reg1 = ActiveScanRegistration::try_register("wa_reenter").expect("first reg");
        assert!(cancel_warp_auto_scan("wa_reenter"));
        assert!(reg1.control.is_cancelled());
        drop(reg1);

        let reg2 = ActiveScanRegistration::try_register("wa_reenter")
            .expect("immediate re-registration must succeed after drop");
        assert!(!reg2.control.is_cancelled());
        assert!(get_scan_progress("wa_reenter").running);
        assert!(!get_scan_progress("wa_reenter").cancel_requested);
    }
    assert!(!get_scan_progress("wa_reenter").running);

    let guard_dir = std::env::temp_dir().join(format!(
        "tachyon_wa_guard_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&guard_dir).unwrap();
    let nested = guard_dir.join("probe.json");
    std::fs::write(&nested, b"{}").unwrap();
    {
        let _g = TempDirGuard {
            path: guard_dir.clone(),
        };
        assert!(nested.exists());
    }
    assert!(!guard_dir.exists(), "TempDirGuard drop must delete dir");
}

#[test]
fn partial_slot_failure_and_corrupted_state_json_recovery() {
    let src = sample_src("wa_partial");
    let s1 = make_slot(
        1,
        "wa_partial",
        "188.114.96.1:2408",
        "K1=",
        SlotHealthState::Healthy,
    );
    let mut s2 = make_slot(
        2,
        "wa_partial",
        "188.114.97.1:2408",
        "K2=",
        SlotHealthState::Unreachable,
    );
    s2.fail_streak = 3;
    let s3 = make_slot(
        3,
        "wa_partial",
        "188.114.98.1:2408",
        "K3=",
        SlotHealthState::Healthy,
    );

    // Only ONE verified candidate returned -> recovers slot #2 while preserving healthy #1 and #3.
    let cand = make_cand(
        "162.159.195.5:2408",
        "FRA",
        "DE",
        "DE",
        35,
        true,
        true,
        true,
    );
    let (next, plan) = plan_pool_reconciliation_with_protection(
        &src,
        true,
        &[s1, s2, s3],
        &[cand],
        2_000_000,
        DEFAULT_COOLDOWN_SECS,
        false,
        &HashSet::new(),
        &HashSet::new(),
    );
    assert!(plan.config_changed);
    assert_eq!(next.len(), 3);
    assert_eq!(next[0].endpoint, "188.114.96.1:2408");
    assert_eq!(next[1].endpoint, "162.159.195.5:2408");
    assert_eq!(next[2].endpoint, "188.114.98.1:2408");

    // Corrupted state / pending files never panic and get cleaned up gracefully.
    let dir = std::env::temp_dir().join(format!(
        "tachyon_wa_corrupt_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    let wa_dir = warp_auto_dir_from_data_dir(&dir);
    std::fs::create_dir_all(&wa_dir).unwrap();
    let corrupt_main = wa_dir.join("wa_partial.json");
    let corrupt_pend = pending_state_file_path(&corrupt_main);
    std::fs::write(&corrupt_main, b"{not valid json").unwrap();
    std::fs::write(&corrupt_pend, b"{truncated").unwrap();
    assert!(load_state_file(&corrupt_main).is_none());

    let mut store = RouterStoreData::default();
    store.outbound_sources.push(src);
    reconcile_pending_state_in_dir(&dir, &store);
    assert!(!corrupt_pend.exists(), "corrupt .pending should be pruned");

    let _ = std::fs::remove_dir_all(&dir);
}

#[inline(never)]
async fn assert_warp_auto_reloaded_sections(store_path: &Path) {
    // Reload persisted RouterStoreData and verify all non-default warp_auto_* fields survived.
    let reloaded = AppState::load_or_create(store_path).unwrap();
    let d = reloaded.data.read().await;
    let got = &d.outbound_sources[0];
    assert_eq!(got.warp_auto_protocol, "masque");
    assert_eq!(got.warp_auto_count, 5);
    assert_eq!(got.warp_auto_interval_mins, Some(0));
    assert!(got.warp_auto_replace_degraded);
    assert_eq!(got.warp_auto_sni.as_deref(), Some("custom.example"));
    assert_eq!(got.warp_auto_include_colos, vec!["FRA"]);
    assert_eq!(got.warp_auto_exclude_colos, vec!["DME"]);
    assert_eq!(got.warp_auto_min_data_kb, 128);
    assert!(got.warp_auto_check_youtube);
    assert_eq!(got.warp_auto_check_custom_url, "https://example.org/ok");

    let sections = crate::store::sync_store_to_json_sections(&d, None);
    assert_eq!(sections["wa_persist"]["warp_auto_count"], "5");
    assert_eq!(sections["wa_persist"]["warp_auto_replace_degraded"], "1");
    assert_eq!(sections["wa_persist"]["warp_auto_min_data_kb"], "128");
    assert_eq!(sections["wa_persist"]["warp_auto_check_youtube"], "1");

    // Clearing include_colos must not resurrect stale value from `existing`.
    let mut d_cleared = Box::new(d.clone());
    d_cleared.outbound_sources[0]
        .warp_auto_include_colos
        .clear();
    let sections2 = crate::store::sync_store_to_json_sections(&d_cleared, Some(&sections));
    assert!(
        sections2["wa_persist"]
            .get("warp_auto_include_colos")
            .is_none()
    );
}

#[tokio::test]
async fn zero_unrelated_mutation_persistence_and_secret_redaction() {
    Box::pin(zero_unrelated_mutation_persistence_and_secret_redaction_inner()).await
}

async fn zero_unrelated_mutation_persistence_and_secret_redaction_inner() {
    let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
    let dir = std::env::temp_dir().join(format!(
        "tachyon_wa_persist_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let store_path = dir.join("tachyon.json");
    let state = AppState::load_or_create(&store_path).unwrap();

    let mut src = sample_src("wa_persist");
    src.warp_auto_protocol = "masque".to_string();
    src.warp_auto_count = 5;
    src.warp_auto_interval_mins = Some(0);
    src.warp_auto_replace_degraded = true;
    src.warp_auto_scanner = "core".to_string();
    src.warp_auto_sni = Some("custom.example".to_string());
    src.warp_auto_include_colos = vec!["FRA".to_string()];
    src.warp_auto_exclude_colos = vec!["DME".to_string()];
    src.warp_auto_include_exit_countries = vec!["DE".to_string()];
    src.warp_auto_min_data_kb = 128;
    src.warp_auto_check_youtube = true;
    src.warp_auto_check_custom_url = "https://example.org/ok".to_string();

    let unrelated_src = OutboundSource {
        id: "other_sub".to_string(),
        enabled: true,
        name: "Unrelated".to_string(),
        source_type: "subscription".to_string(),
        subscription_urls: vec!["https://example.invalid/sub".to_string()],
        ..Default::default()
    };
    let unrelated_bal = BalancerConfig {
        id: "bal_keep".to_string(),
        enabled: true,
        name: "bal-keep".to_string(),
        ..Default::default()
    };
    let unrelated_sec = RoutingSection {
        id: "sec_keep".to_string(),
        enabled: true,
        label: "Keep".to_string(),
        ..Default::default()
    };

    let scan_hash = source_config_hash(&src);
    {
        let mut d = state.data.write().await;
        d.outbound_sources = vec![src.clone(), unrelated_src.clone()];
        d.balancers = vec![unrelated_bal.clone()];
        d.sections = vec![unrelated_sec.clone()];
    }
    state.save().await.unwrap();

    Box::pin(assert_warp_auto_reloaded_sections(&store_path)).await;

    // Apply on wa_persist must not mutate unrelated source/section/balancer.
    let mut slot = make_slot(
        1,
        "wa_persist",
        "162.159.198.1:443",
        "SYNTH_WG_PRIV_XYZ",
        SlotHealthState::Healthy,
    );
    slot.account.masque_private_key = "SYNTH_MQ_PRIV_ABC".to_string();
    slot.account.masque_access_token = "SYNTH_MQ_TOK_123".to_string();
    let next_st = WarpAutoStateFile {
        source_id: "wa_persist".to_string(),
        config_hash: scan_hash.clone(),
        slots: vec![slot],
        ..Default::default()
    };
    let st_path = state_file_path(&data_dir_for_state(&state), "wa_persist");
    let res = apply_reconciled_pool_with_hooks(
        ApplyPoolParams {
            state: &state,
            source_id: "wa_persist",
            scan_hash: &scan_hash,
            st_path: &st_path,
            prev_st: &WarpAutoStateFile::default(),
            next_st: &next_st,
            validate_core_bin: None,
        },
        |_| async { ApplyHookOutcome::Ok },
    )
    .await
    .unwrap();
    assert_eq!(res, TwoPhaseCommitResult::Applied);
    {
        let d = state.data.read().await;
        assert_eq!(
            d.outbound_sources[1].subscription_urls,
            unrelated_src.subscription_urls
        );
        assert_eq!(d.balancers[0].id, unrelated_bal.id);
        assert_eq!(d.sections[0].id, unrelated_sec.id);
    }

    // Verify secret redaction strips WG/MASQUE private keys & tokens from exported state JSON.
    let st_val = serde_json::to_value(&next_st).unwrap();
    let redacted = redact_json_value(&st_val);
    let raw_redacted = serde_json::to_string(&redacted).unwrap();
    assert!(!raw_redacted.contains("SYNTH_WG_PRIV_XYZ"));
    assert!(!raw_redacted.contains("SYNTH_MQ_PRIV_ABC"));
    assert!(!raw_redacted.contains("SYNTH_MQ_TOK_123"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_validate_custom_probe_url_ssrf_hardening() {
    assert!(validate_custom_probe_url("https://example.com/HealthZ?Token=AbC").is_ok());
    assert!(validate_custom_probe_url("HTTPS://[2606:4700:4700::1111]:8443/ok").is_ok());
    assert!(validate_custom_probe_url("https://example.com\\@127.0.0.1/").is_err());
    assert!(validate_custom_probe_url("https://[fe80::1%25eth0]/").is_err());
    assert!(validate_custom_probe_url("https://[fe80::1%eth0]/").is_err());
    assert!(validate_custom_probe_url("https://example.com:0/").is_err());
    assert!(validate_custom_probe_url("https://example.com:notaport/").is_err());
    assert!(validate_custom_probe_url("https://metadata.goog/computeMetadata/v1/").is_err());
    assert!(validate_custom_probe_url("http://user:pass@example.com/").is_err());
    assert!(validate_custom_probe_url("https://0177.0.0.1/").is_err());
    assert!(validate_custom_probe_url("https://[::ffff:127.0.0.1]/").is_err());
}

#[test]
fn test_validate_masque_sni_rejects_flag_injection() {
    assert_eq!(validate_masque_sni("").unwrap(), "");
    assert_eq!(
        validate_masque_sni("consumer-masque.cloudflareclient.com").unwrap(),
        "consumer-masque.cloudflareclient.com"
    );
    assert!(validate_masque_sni("--upload-file=/etc/passwd").is_err());
    assert!(validate_masque_sni("-o").is_err());
    assert!(validate_masque_sni("bad host.com").is_err());
    assert!(validate_masque_sni("singlelabel").is_err());
    assert!(validate_masque_sni("a..b.com").is_err());
}

#[test]
fn test_create_private_temp_dir_mode_0700_and_no_symlink() {
    let td = create_private_temp_dir("tachyon_unit_priv").unwrap();
    let meta = std::fs::symlink_metadata(&td).unwrap();
    assert!(meta.is_dir());
    assert!(!meta.file_type().is_symlink());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(meta.permissions().mode() & 0o777, 0o700);
    }
    let _ = std::fs::remove_dir_all(&td);
}

#[test]
fn test_load_state_file_rejects_symlink() {
    let td = create_private_temp_dir("tachyon_unit_symlink").unwrap();
    let real = td.join("real.json");
    let st = WarpAutoStateFile {
        source_id: "wa_link".to_string(),
        ..Default::default()
    };
    save_state_file(&real, &st).unwrap();
    #[cfg(unix)]
    {
        let link = td.join("link.json");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(load_state_file(&link).is_none());
    }
    assert!(load_state_file(&real).is_some());
    let _ = std::fs::remove_dir_all(&td);
}

#[test]
fn test_build_temp_probe_core_config_rejects_extended_private_cidrs() {
    let cfg = crate::warp_auto::probe::build_temp_probe_core_config(
        vec![],
        vec![],
        vec![],
        vec![],
        39001,
    );
    let raw = cfg.to_string();
    for cidr in [
        "0.0.0.0/8",
        "127.0.0.0/8",
        "169.254.0.0/16",
        "192.0.2.0/24",
        "100::/64",
        "::ffff:127.0.0.0/104",
        "::ffff:169.254.0.0/112",
    ] {
        assert!(raw.contains(cidr), "missing cidr {cidr}");
    }
}

#[test]
fn test_trs_profile_noise_filter_apex_ranking_and_advisory() {
    use super::service_discovery::{
        STATUS_REACHABLE_GENERIC, aggregate_service_eval, extract_bounded_trs_profile,
    };
    let rules = serde_json::json!({
        "rules": [{
            "domain": [
                "spotify.map.fastlylb.net",
                "cdn-spotify-experiments.conductrics.com",
                "ext-twitch.tv"
            ],
            "domain_suffix": [
                "spotify.com",
                "twitch.tv"
            ]
        }]
    })
    .to_string();

    let sp = extract_bounded_trs_profile("spotify", &rules).expect("spotify profile");
    assert_eq!(sp.targets[0].url_or_host, "https://spotify.com/");
    assert!(sp.targets[0].required);
    assert!(!sp.targets[0].advisory);

    let tw = extract_bounded_trs_profile("twitch", &rules).expect("twitch profile");
    assert_eq!(tw.targets[0].url_or_host, "https://twitch.tv/");
    assert!(tw.targets[0].required);
    assert!(tw.targets[1].advisory);
    assert!(!tw.targets[1].required);

    let ev = aggregate_service_eval(
        &tw,
        &[
            ServiceCheckRecord {
                check_id: tw.targets[0].check_id.clone(),
                ok: true,
                required: true,
                status_code: 301,
                elapsed_ms: 42,
                bytes_transferred: 512,
                confidence: "limited_generic".to_string(),
                error: String::new(),
            },
            ServiceCheckRecord {
                check_id: tw.targets[1].check_id.clone(),
                ok: false,
                required: false,
                status_code: 0,
                elapsed_ms: 100,
                bytes_transferred: 0,
                confidence: "limited_generic".to_string(),
                error: "nxdomain".to_string(),
            },
        ],
        1000,
        0,
        0.0,
        false,
    );
    assert_eq!(ev.status, STATUS_REACHABLE_GENERIC);
    assert_eq!(ev.verification_scope, "generic_trs_reachability");
}

#[test]
fn test_6tier_service_aware_candidate_ranking() {
    use super::service_discovery::{STATUS_REACHABLE_GENERIC, STATUS_VERIFIED};

    let mut src = sample_src("wa_rank");
    src.warp_auto_services = vec!["telegram".to_string()];
    src.warp_auto_match_mode = "and".to_string();

    let mk = |ep: &str, lat: u32, loss: f32, jit: u32, st: &str, svc_lat: u32, fail_opt: bool| {
        let mut c = make_cand(ep, "FRA", "DE", "NL", lat, false, false, false);
        c.loss_pct = loss;
        c.jitter_ms = jit;
        let mut checks = vec![ServiceCheckRecord {
            check_id: "tg_dc1".to_string(),
            ok: true,
            required: true,
            elapsed_ms: svc_lat,
            ..Default::default()
        }];
        if fail_opt {
            checks.push(ServiceCheckRecord {
                check_id: "opt".to_string(),
                ok: false,
                required: false,
                elapsed_ms: svc_lat,
                ..Default::default()
            });
        }
        c.service_evaluations.insert(
            "telegram".to_string(),
            ServiceEvalRecord {
                service_id: "telegram".to_string(),
                status: st.to_string(),
                latency_ms: svc_lat,
                checks,
                ..Default::default()
            },
        );
        c
    };

    // Candidate A: generic status, low tunnel latency
    let a = mk(
        "162.159.198.1:443",
        20,
        0.0,
        2,
        STATUS_REACHABLE_GENERIC,
        20,
        false,
    );
    // Candidate B: full verified, clean checks, higher latency
    let b = mk("162.159.198.2:500", 80, 0.0, 5, STATUS_VERIFIED, 90, false);
    // Candidate C: full verified, optional check failed -> behind clean B
    let c = mk("162.159.198.3:500", 30, 0.0, 1, STATUS_VERIFIED, 30, true);

    let ranked = rank_verified_candidates(&src, &[a, c, b]);
    assert_eq!(ranked.len(), 3);
    assert_eq!(ranked[0].endpoint, "162.159.198.2:500");
    assert_eq!(ranked[1].endpoint, "162.159.198.3:500");
    assert_eq!(ranked[2].endpoint, "162.159.198.1:443");
}

#[test]
fn test_warp_auto_awg_endpoint_reused_across_multiple_sections_and_balancer() {
    let mut src = sample_src("wa_awg");
    src.warp_auto_protocol = "awg31".to_string();
    src.warp_auto_count = 2;

    let slot1 = WarpSlotState {
        slot: 1,
        tag: "warp-auto-wa_awg-1".to_string(),
        protocol: "awg31".to_string(),
        endpoint: "188.114.96.106:2408".to_string(),
        host: "188.114.96.106".to_string(),
        port: 2408,
        colo: "FRA".to_string(),
        colo_country: "DE".to_string(),
        exit_country: "DE".to_string(),
        health: SlotHealthState::Healthy,
        account: WarpAccountBundle {
            wg_private_key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".to_string(),
            wg_peer_public_key: "bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo=".to_string(),
            wg_ipv4: "172.16.0.2".to_string(),
            wg_reserved: vec![1, 2, 3],
            ..Default::default()
        },
        ..Default::default()
    };
    let slot2 = WarpSlotState {
        slot: 2,
        tag: "warp-auto-wa_awg-2".to_string(),
        protocol: "awg31".to_string(),
        endpoint: "162.159.192.42:2408".to_string(),
        host: "162.159.192.42".to_string(),
        port: 2408,
        colo: "AMS".to_string(),
        colo_country: "NL".to_string(),
        exit_country: "NL".to_string(),
        health: SlotHealthState::Healthy,
        account: WarpAccountBundle {
            wg_private_key: "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=".to_string(),
            wg_peer_public_key: "bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo=".to_string(),
            wg_ipv4: "172.16.0.3".to_string(),
            wg_reserved: vec![4, 5, 6],
            ..Default::default()
        },
        ..Default::default()
    };
    src.cached_nodes = materialize_cached_nodes(&[slot1, slot2]);

    let mut store = RouterStoreData::default();
    store.outbound_sources.push(src);
    store.outbound_groups.push(OutboundGroup {
        id: "grp_awg".to_string(),
        enabled: true,
        name: "AWG Pool".to_string(),
        source_refs: vec!["wa_awg".to_string()],
        ..Default::default()
    });
    store.balancers.push(BalancerConfig {
        id: "bal_awg".to_string(),
        enabled: true,
        name: "AWG Urltest".to_string(),
        balancer_type: "urltest".to_string(),
        mode: "least_test".to_string(),
        outbound_group_levels: vec!["grp_awg".to_string()],
        ..Default::default()
    });
    store.sections.push(RoutingSection {
        id: "sec_a".to_string(),
        enabled: true,
        label: "Section A".to_string(),
        action: "proxy".to_string(),
        connection_type: "proxy".to_string(),
        user_domains: vec!["telegram.org".to_string()],
        outbound_source_refs: vec!["wa_awg".to_string()],
        outbound_group_refs: vec!["grp_awg".to_string()],
        ..Default::default()
    });
    store.sections.push(RoutingSection {
        id: "sec_b".to_string(),
        enabled: true,
        label: "Section B".to_string(),
        action: "proxy".to_string(),
        connection_type: "proxy".to_string(),
        user_domains: vec!["discord.com".to_string()],
        outbound_source_refs: vec!["wa_awg".to_string()],
        balancer_refs: vec!["bal_awg".to_string()],
        ..Default::default()
    });

    let compiled = compile_core_config(&store).expect("compile_core_config must succeed");

    // Both AWG slots live in endpoints[] once and are never duplicated per referencing section.
    let endpoints = compiled["endpoints"].as_array().expect("endpoints array");
    let wg_endpoints: Vec<&serde_json::Value> = endpoints
        .iter()
        .filter(|e| e["type"] == "wireguard")
        .collect();
    assert_eq!(
        wg_endpoints.len(),
        2,
        "expected exactly 2 shared wireguard endpoints across sec_a, sec_b and bal_awg, got: {wg_endpoints:?}"
    );
    let ep_tags: Vec<&str> = wg_endpoints
        .iter()
        .filter_map(|e| e["tag"].as_str())
        .collect();
    assert!(ep_tags.contains(&"warp-auto-wa_awg-1"));
    assert!(ep_tags.contains(&"warp-auto-wa_awg-2"));
    assert!(
        wg_endpoints
            .iter()
            .all(|e| e["jc"] == json!(WARP_AUTO_AWG31_JC)
                && e["i1"].as_str().is_some_and(|s| !s.is_empty())),
        "all AWG 3.1 endpoints must keep AmneziaWG 3.1 obfuscation parameters: {wg_endpoints:?}"
    );

    let outbounds = compiled["outbounds"].as_array().expect("outbounds array");
    assert_eq!(
        outbounds
            .iter()
            .filter(|o| o["type"] == "wireguard")
            .count(),
        0,
        "wireguard outbounds must be hoisted into shared endpoints[]"
    );

    // Every generated balancer / section selector references those shared endpoint tags cleanly.
    let referenced_tags: Vec<&str> = outbounds
        .iter()
        .filter(|o| {
            o["tag"].as_str().is_some_and(|t| {
                t.contains("bal_awg")
                    || t.contains("grp_awg")
                    || t.contains("sec_a")
                    || t.contains("sec_b")
            })
        })
        .filter_map(|o| o["outbounds"].as_array())
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .collect();
    assert!(
        referenced_tags.contains(&"warp-auto-wa_awg-1")
            && referenced_tags.contains(&"warp-auto-wa_awg-2"),
        "expected sections/balancer to reference shared AWG endpoint tags, got: {referenced_tags:?}"
    );
}

#[test]
fn validate_custom_probe_url_handles_utf8_boundaries_schemes_and_malformed_inputs() {
    // 1. Valid HTTP and HTTPS URLs
    assert_eq!(
        validate_custom_probe_url("http://example.com/healthz").unwrap(),
        "http://example.com/healthz"
    );
    assert_eq!(
        validate_custom_probe_url("https://example.com/healthz").unwrap(),
        "https://example.com/healthz"
    );
    assert!(validate_custom_probe_url("https://[2606:4700:4700::1111]:8443/ok").is_ok());

    // 2. Mixed-case schemes
    for u in [
        "HTTPS://Example.COM/Path",
        "Http://Example.COM:8080/ok",
        "hTtPs://example.com/a",
        "hTtP://example.com/b",
    ] {
        assert!(
            validate_custom_probe_url(u).is_ok(),
            "expected valid mixed-case scheme URL: {u}"
        );
    }

    // 3. Too-short strings (ASCII & multi-byte UTF-8)
    assert_eq!(validate_custom_probe_url("   ").unwrap(), "");
    for short in [
        "h", "ht", "http", "http:", "https:", "https:/", "ä", "éé", "🚀",
    ] {
        assert!(
            validate_custom_probe_url(short).is_err(),
            "short input must cleanly return Err without panic: {short:?}"
        );
    }

    // 4. Malformed strings
    for bad in [
        "://",
        "https://",
        "http://",
        "https:///",
        "https://?q=1",
        "https://[::1",
        "https://example.com:99999/",
        "https://example.com:0/",
        "https://exa mple.com/",
        "https://example.com\\path",
    ] {
        assert!(
            validate_custom_probe_url(bad).is_err(),
            "malformed input must cleanly return Err: {bad:?}"
        );
    }

    // 5. Cyrillic URLs and non-URL Cyrillic strings
    assert!(validate_custom_probe_url("https://пример.рф/тест").is_ok());
    assert!(validate_custom_probe_url("http://пример.рф/проверка").is_ok());
    assert!(validate_custom_probe_url("HTTPS://example.com/привет").is_ok());
    for cyr in [
        "пример",
        "приветмир",
        "пример://example.com",
        "httpабв://example.com",
        "httpsаб://example.com",
    ] {
        assert!(
            validate_custom_probe_url(cyr).is_err(),
            "Cyrillic non-HTTP(S) input must return Err without panic: {cyr:?}"
        );
    }

    // 6. Multi-byte Unicode characters crossing slice byte boundaries 7 and 8
    for edge in [
        "123456ä",                  // 2-byte 'ä' spans bytes 6..8 (byte 7 inside 'ä')
        "1234567ä",                 // 2-byte 'ä' spans bytes 7..9 (byte 8 inside 'ä')
        "1234567🚀",                // 4-byte emoji spans bytes 7..11 (byte 8 inside '🚀')
        "123456🚀",                 // 4-byte emoji spans bytes 6..10 (bytes 7 & 8 inside '🚀')
        "абвгhttps://example.com",  // byte 7 falls inside 2-byte 'г'
        "абвгдhttps://example.com", // byte 8 falls inside 2-byte 'д'
        "🚀https://example.com",    // 4-byte emoji prefix shifts scheme across boundary
        "äaaaяя",                   // >= 8 bytes, no ASCII scheme
        "éééé!",                    // byte 7 and byte 8 mid-sequence
        "яяяяяяяя",                 // repeated 2-byte Cyrillic
        "https://0x7f000001ä/",     // obfuscated/Unicode check after valid scheme
    ] {
        assert!(
            validate_custom_probe_url(edge).is_err(),
            "UTF-8 boundary input must never panic and must return Err: {edge:?}"
        );
    }

    // 7. Forbidden schemes & SSRF over uppercase scheme
    for forbidden in [
        "ftp://example.com/a",
        "file:///etc/passwd",
        "ws://example.com/socket",
        "wss://example.com/socket",
        "javascript:alert(1)",
        "data:text/plain,hello",
        "gopher://127.0.0.1/",
        "HTTPS://127.0.0.1/",
        "HTTP://169.254.169.254/latest/meta-data/",
    ] {
        assert!(
            validate_custom_probe_url(forbidden).is_err(),
            "forbidden scheme/SSRF target must be rejected: {forbidden:?}"
        );
    }

    // Also verify service_discovery::is_allowed_googlevideo_media_url & scanner Unicode whitespace
    assert!(super::service_discovery::is_allowed_googlevideo_media_url(
        "HTTPS://rr1---sn.googlevideo.com/videoplayback?expire=1"
    ));
    assert!(!super::service_discovery::is_allowed_googlevideo_media_url(
        "http://rr1---sn.googlevideo.com/videoplayback"
    ));
    assert!(!super::service_discovery::is_allowed_googlevideo_media_url(
        "абвгдhttps://rr1---sn.googlevideo.com/videoplayback"
    ));
}

#[test]
fn slot_matches_current_policy_enforces_explicit_protocol_switch() {
    let mut src = sample_src("wa_mq");
    src.warp_auto_protocol = "masque".to_string();
    src.warp_auto_count = 1;
    src.warp_auto_services = Vec::new();
    let mut h3_slot = make_slot(
        1,
        "wa_mq",
        "162.159.198.1:8095",
        "WGKEY1",
        SlotHealthState::Healthy,
    );
    h3_slot.protocol = "masque".to_string();
    assert!(slot_matches_current_policy(&src, &h3_slot));

    src.warp_auto_protocol = "masque-h2".to_string();
    assert!(!slot_matches_current_policy(&src, &h3_slot));

    let mut h2_cand_proto = make_cand("162.159.198.2:443", "AMS", "NL", "NL", 85, true, true, true);
    h2_cand_proto.protocol = "masque-h2".to_string();

    let (reconciled, plan) =
        plan_pool_reconciliation(&src, true, &[h3_slot], &[h2_cand_proto], 5000, 900, false);
    assert!(plan.config_changed);
    assert_eq!(plan.replaced_slots, vec![1]);
    assert_eq!(reconciled[0].protocol, "masque-h2");
    assert_eq!(reconciled[0].endpoint, "162.159.198.2:443");

    src.warp_auto_protocol = "auto".to_string();
    assert!(slot_matches_current_policy(&src, &reconciled[0]));
}

#[test]
fn runtime_dial_counter_ticks_avoid_nand_writes_on_steady_state() {
    let s1 = make_slot(
        1,
        "wa_nand_ss",
        "188.114.96.1:2408",
        "K1=",
        SlotHealthState::Healthy,
    );
    let mut st = WarpAutoStateFile {
        source_id: "wa_nand_ss".to_string(),
        slots: vec![s1],
        ..Default::default()
    };
    let mut counters = HashMap::new();
    let mut hm = HashMap::new();

    // Baseline establishment in RAM: must not mutate persistent state.
    hm.insert(
        "warp-auto-wa_nand_ss-1".to_string(),
        json!({ "dial_ok": 100, "dial_fail": 2 }),
    );
    assert_eq!(
        tick_slot_metrics_in_memory(&mut counters, &mut st, &hm, 100),
        (false, false)
    );

    // Steady-state healthy dial counter progression: must update RAM only (0 NAND writes).
    for ok in [150u64, 300, 900] {
        hm.insert(
            "warp-auto-wa_nand_ss-1".to_string(),
            json!({ "dial_ok": ok, "dial_fail": 2 }),
        );
        assert_eq!(
            tick_slot_metrics_in_memory(&mut counters, &mut st, &hm, 100),
            (false, false)
        );
    }

    // Core restart resets RAM baseline cleanly without writing flash.
    hm.insert(
        "warp-auto-wa_nand_ss-1".to_string(),
        json!({ "dial_ok": 5, "dial_fail": 1 }),
    );
    assert_eq!(
        tick_slot_metrics_in_memory(&mut counters, &mut st, &hm, 200),
        (false, false)
    );

    // Health transition sets persist_mutated = true; recovery resets it back cleanly.
    hm.insert(
        "warp-auto-wa_nand_ss-1".to_string(),
        json!({ "dial_ok": 5, "dial_fail": 4 }),
    );
    assert_eq!(
        tick_slot_metrics_in_memory(&mut counters, &mut st, &hm, 200),
        (true, false)
    );
    assert_eq!(st.slots[0].health, SlotHealthState::Suspect);

    hm.insert(
        "warp-auto-wa_nand_ss-1".to_string(),
        json!({ "dial_ok": 8, "dial_fail": 4 }),
    );
    assert_eq!(
        tick_slot_metrics_in_memory(&mut counters, &mut st, &hm, 200),
        (true, false)
    );
    assert_eq!(st.slots[0].health, SlotHealthState::Healthy);
}

#[test]
fn verify_tmpfs_dir_with_mounts_rejects_nand_overlay_and_accepts_tmpfs() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_wa_tmpfs_chk_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let canonical = std::fs::canonicalize(&dir).unwrap();

    #[cfg(unix)]
    {
        let nand_mounts = format!(
            "/dev/root /rom squashfs ro 0 0\noverlayfs:/overlay {} overlay rw 0 0\n",
            canonical.display()
        );
        let denied = super::types::verify_tmpfs_dir_with_mounts(&dir, &nand_mounts, true)
            .expect_err("overlay/NAND mount must be refused when enforcing tmpfs");
        assert_eq!(denied.kind(), std::io::ErrorKind::PermissionDenied);

        let tmpfs_mounts = format!(
            "overlayfs:/overlay / overlay rw 0 0\ntmpfs {} tmpfs rw,nosuid,nodev 0 0\n",
            canonical.display()
        );
        let accepted = super::types::verify_tmpfs_dir_with_mounts(&dir, &tmpfs_mounts, true)
            .expect("tmpfs mount must be accepted");
        assert_eq!(accepted, canonical);

        let link = dir.with_file_name(format!(
            "tachyon_wa_tmpfs_link_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        let sym_err = super::types::verify_tmpfs_dir_with_mounts(&link, &tmpfs_mounts, true)
            .expect_err("symlink directory must be refused");
        assert_eq!(sym_err.kind(), std::io::ErrorKind::InvalidInput);
        let _ = std::fs::remove_file(&link);
    }

    #[cfg(not(unix))]
    {
        let accepted = super::types::verify_tmpfs_dir_with_mounts(&dir, "", false)
            .expect("non-unix tmpfs check disabled must accept canonical temp dir");
        assert_eq!(accepted, canonical);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn w03_r01_concurrent_subscription_update_preserved_during_warp_apply() {
    let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
    let dir = std::env::temp_dir().join(format!(
        "tachyon_w03_r01_sub_apply_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let yaml_path = dir.join("tachyon.yaml");
    let state = AppState::load_or_create(&yaml_path).unwrap();

    let mut wa_src = sample_src("wa_tx");
    let old_slot = make_slot(
        1,
        "wa_tx",
        "188.114.96.1:2408",
        "OLDK=",
        SlotHealthState::Healthy,
    );
    let new_slot = make_slot(
        1,
        "wa_tx",
        "162.159.198.1:8095",
        "NEWK=",
        SlotHealthState::Healthy,
    );
    wa_src.cached_nodes = materialize_cached_nodes(std::slice::from_ref(&old_slot));
    let scan_hash = source_config_hash(&wa_src);

    let sub_src = OutboundSource {
        id: "sub_1".to_string(),
        enabled: true,
        name: "Primary Subscription".to_string(),
        source_type: "subscription".to_string(),
        subscription_urls: vec!["https://example.com/sub".to_string()],
        last_updated_unix: 1000,
        cached_nodes: vec![crate::store::ParsedProxyNode {
            tag: "sub-old-node".to_string(),
            protocol: "vless".to_string(),
            server: "198.51.100.10".to_string(),
            server_port: 443,
            outbound_json: serde_json::json!({
                "type": "vless",
                "tag": "sub-old-node",
                "server": "198.51.100.10",
                "server_port": 443,
                "uuid": "11111111-1111-1111-1111-111111111111"
            }),
            ..Default::default()
        }],
        ..Default::default()
    };

    {
        let mut d = state.data.write().await;
        d.sections.clear();
        d.outbound_groups.clear();
        d.balancers.clear();
        d.outbound_sources = vec![sub_src, wa_src];
    }
    state.save().await.unwrap();

    let data_dir = data_dir_for_state(&state);
    let st_path = state_file_path(&data_dir, "wa_tx");
    let prev_st = WarpAutoStateFile {
        source_id: "wa_tx".to_string(),
        slots: vec![old_slot],
        ..Default::default()
    };
    save_state_file(&st_path, &prev_st).unwrap();
    let mut next_st = prev_st.clone();
    next_st.slots = vec![new_slot];

    let injected = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let res = apply_reconciled_pool_with_test_hooks(
        ApplyPoolParams {
            state: &state,
            source_id: "wa_tx",
            scan_hash: &scan_hash,
            st_path: &st_path,
            prev_st: &prev_st,
            next_st: &next_st,
            validate_core_bin: None,
        },
        |_attempt, _gen| {
            let state = Arc::clone(&state);
            let injected = Arc::clone(&injected);
            async move {
                if !injected.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    let mut c = state.data.read().await.clone();
                    let sub = c
                        .outbound_sources
                        .iter_mut()
                        .find(|s| s.id == "sub_1")
                        .unwrap();
                    sub.last_updated_unix = 5000;
                    sub.cached_nodes = vec![crate::store::ParsedProxyNode {
                        tag: "sub-fresh-node".to_string(),
                        protocol: "vless".to_string(),
                        server: "198.51.100.20".to_string(),
                        server_port: 443,
                        outbound_json: serde_json::json!({
                            "type": "vless",
                            "tag": "sub-fresh-node",
                            "server": "198.51.100.20",
                            "server_port": 443,
                            "uuid": "22222222-2222-2222-2222-222222222222"
                        }),
                        ..Default::default()
                    }];
                    transaction::commit_transaction_with_source(&state, c, "subscription")
                        .await
                        .unwrap();
                }
            }
        },
        |_| async { ApplyHookOutcome::Ok },
    )
    .await
    .unwrap();
    assert_eq!(res, TwoPhaseCommitResult::Applied);

    let reloaded = AppState::load_or_create(&yaml_path).unwrap();
    let d = reloaded.data.read().await;
    let sub_after = d.outbound_sources.iter().find(|s| s.id == "sub_1").unwrap();
    let wa_after = d.outbound_sources.iter().find(|s| s.id == "wa_tx").unwrap();
    assert_eq!(sub_after.last_updated_unix, 5000);
    assert_eq!(sub_after.cached_nodes[0].tag, "sub-fresh-node");
    assert_eq!(wa_after.cached_nodes[0].server, "162.159.198.1");
    drop(d);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn w03_r01_concurrent_subscription_update_preserved_during_warp_rollback() {
    let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
    let dir = std::env::temp_dir().join(format!(
        "tachyon_w03_r01_sub_rb_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let yaml_path = dir.join("tachyon.yaml");
    let state = AppState::load_or_create(&yaml_path).unwrap();

    let mut wa_src = sample_src("wa_tx");
    let old_slot = make_slot(
        1,
        "wa_tx",
        "188.114.96.1:2408",
        "OLDK=",
        SlotHealthState::Healthy,
    );
    let new_slot = make_slot(
        1,
        "wa_tx",
        "162.159.198.1:8095",
        "NEWK=",
        SlotHealthState::Healthy,
    );
    wa_src.cached_nodes = materialize_cached_nodes(std::slice::from_ref(&old_slot));
    let scan_hash = source_config_hash(&wa_src);

    let sub_src = OutboundSource {
        id: "sub_1".to_string(),
        enabled: true,
        name: "Primary Subscription".to_string(),
        source_type: "subscription".to_string(),
        subscription_urls: vec!["https://example.com/sub".to_string()],
        last_updated_unix: 1000,
        cached_nodes: vec![crate::store::ParsedProxyNode {
            tag: "sub-before-window".to_string(),
            protocol: "vless".to_string(),
            server: "198.51.100.30".to_string(),
            server_port: 443,
            outbound_json: serde_json::json!({
                "type": "vless",
                "tag": "sub-before-window",
                "server": "198.51.100.30",
                "server_port": 443,
                "uuid": "33333333-3333-3333-3333-333333333333"
            }),
            ..Default::default()
        }],
        ..Default::default()
    };

    {
        let mut d = state.data.write().await;
        d.sections.clear();
        d.outbound_groups.clear();
        d.balancers.clear();
        d.outbound_sources = vec![sub_src, wa_src];
    }
    state.save().await.unwrap();

    let data_dir = data_dir_for_state(&state);
    let st_path = state_file_path(&data_dir, "wa_tx");
    let prev_st = WarpAutoStateFile {
        source_id: "wa_tx".to_string(),
        slots: vec![old_slot],
        ..Default::default()
    };
    save_state_file(&st_path, &prev_st).unwrap();
    let mut next_st = prev_st.clone();
    next_st.slots = vec![new_slot];

    let state_for_hook = Arc::clone(&state);
    let err = apply_reconciled_pool_with_hooks(
        ApplyPoolParams {
            state: &state,
            source_id: "wa_tx",
            scan_hash: &scan_hash,
            st_path: &st_path,
            prev_st: &prev_st,
            next_st: &next_st,
            validate_core_bin: None,
        },
        move |_| async move {
            // Concurrent subscription refresh lands during post-apply async wait window before rollback.
            let mut c = state_for_hook.data.read().await.clone();
            let sub = c
                .outbound_sources
                .iter_mut()
                .find(|s| s.id == "sub_1")
                .unwrap();
            sub.last_updated_unix = 7777;
            sub.cached_nodes = vec![crate::store::ParsedProxyNode {
                tag: "sub-fresh-during-window".to_string(),
                protocol: "vless".to_string(),
                server: "198.51.100.40".to_string(),
                server_port: 443,
                outbound_json: serde_json::json!({
                    "type": "vless",
                    "tag": "sub-fresh-during-window",
                    "server": "198.51.100.40",
                    "server_port": 443,
                    "uuid": "44444444-4444-4444-4444-444444444444"
                }),
                ..Default::default()
            }];
            transaction::commit_transaction_with_source(&state_for_hook, c, "subscription")
                .await
                .unwrap();
            ApplyHookOutcome::PostApplySlotFailed(1, "warp-auto-wa_tx-1".to_string())
        },
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("Post-apply verification failed"));

    let reloaded = AppState::load_or_create(&yaml_path).unwrap();
    let d = reloaded.data.read().await;
    let sub_after = d.outbound_sources.iter().find(|s| s.id == "sub_1").unwrap();
    let wa_after = d.outbound_sources.iter().find(|s| s.id == "wa_tx").unwrap();
    assert_eq!(wa_after.cached_nodes[0].server, "188.114.96.1");
    assert_eq!(sub_after.last_updated_unix, 7777);
    assert_eq!(sub_after.cached_nodes[0].tag, "sub-fresh-during-window");
    drop(d);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn w03_r01_concurrent_user_settings_edit_preserved_during_warp_apply_and_rollback() {
    let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
    let dir = std::env::temp_dir().join(format!(
        "tachyon_w03_r01_settings_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let yaml_path = dir.join("tachyon.yaml");
    let state = AppState::load_or_create(&yaml_path).unwrap();

    let mut wa_src = sample_src("wa_tx");
    let slot_a = make_slot(
        1,
        "wa_tx",
        "188.114.96.1:2408",
        "K1=",
        SlotHealthState::Healthy,
    );
    let slot_b = make_slot(
        1,
        "wa_tx",
        "162.159.198.1:8095",
        "K2=",
        SlotHealthState::Healthy,
    );
    let slot_c = make_slot(
        1,
        "wa_tx",
        "162.159.199.9:8095",
        "K3=",
        SlotHealthState::Healthy,
    );
    wa_src.cached_nodes = materialize_cached_nodes(std::slice::from_ref(&slot_a));
    let scan_hash = source_config_hash(&wa_src);

    {
        let mut d = state.data.write().await;
        d.sections.clear();
        d.outbound_groups.clear();
        d.balancers.clear();
        d.outbound_sources = vec![wa_src];
        d.settings.tun_mtu = 1400;
        d.settings.fakeip_enabled = false;
    }
    state.save().await.unwrap();

    let data_dir = data_dir_for_state(&state);
    let st_path = state_file_path(&data_dir, "wa_tx");
    let st_a = WarpAutoStateFile {
        source_id: "wa_tx".to_string(),
        slots: vec![slot_a],
        ..Default::default()
    };
    let mut st_b = st_a.clone();
    st_b.slots = vec![slot_b];
    let mut st_c = st_a.clone();
    st_c.slots = vec![slot_c];
    save_state_file(&st_path, &st_a).unwrap();

    // Part A: concurrent settings save during WARP apply must survive.
    let edited_in_apply = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let res_a = apply_reconciled_pool_with_test_hooks(
        ApplyPoolParams {
            state: &state,
            source_id: "wa_tx",
            scan_hash: &scan_hash,
            st_path: &st_path,
            prev_st: &st_a,
            next_st: &st_b,
            validate_core_bin: None,
        },
        |_attempt, _gen| {
            let state = Arc::clone(&state);
            let edited_in_apply = Arc::clone(&edited_in_apply);
            async move {
                if !edited_in_apply.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    let mut c = state.data.read().await.clone();
                    c.settings.tun_mtu = 1440;
                    c.settings.fakeip_enabled = true;
                    transaction::commit_transaction(&state, c).await.unwrap();
                }
            }
        },
        |_| async { ApplyHookOutcome::Ok },
    )
    .await
    .unwrap();
    assert_eq!(res_a, TwoPhaseCommitResult::Applied);
    {
        let d = state.data.read().await;
        assert_eq!(d.settings.tun_mtu, 1440);
        assert!(d.settings.fakeip_enabled);
        assert_eq!(
            d.outbound_sources[0].cached_nodes[0].server,
            "162.159.198.1"
        );
    }

    // Part B: concurrent settings save during WARP rollback must ALSO survive.
    let state_for_rb = Arc::clone(&state);
    let res_b = apply_reconciled_pool_with_hooks(
        ApplyPoolParams {
            state: &state,
            source_id: "wa_tx",
            scan_hash: &scan_hash,
            st_path: &st_path,
            prev_st: &st_b,
            next_st: &st_c,
            validate_core_bin: None,
        },
        move |_| async move {
            let mut c = state_for_rb.data.read().await.clone();
            c.settings.tun_mtu = 1468;
            transaction::commit_transaction(&state_for_rb, c)
                .await
                .unwrap();
            ApplyHookOutcome::CoreRejected("simulated reject".to_string())
        },
    )
    .await;
    assert!(res_b.is_err());

    let reloaded = AppState::load_or_create(&yaml_path).unwrap();
    let d = reloaded.data.read().await;
    assert_eq!(d.settings.tun_mtu, 1468);
    assert!(d.settings.fakeip_enabled);
    assert_eq!(
        d.outbound_sources[0].cached_nodes[0].server,
        "162.159.198.1"
    );
    drop(d);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn w03_r01_state_generation_conflict_error_after_exhausted_retries() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_w03_r01_gen_err_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let yaml_path = dir.join("tachyon.yaml");
    let state = AppState::load_or_create(&yaml_path).unwrap();

    let mut wa_src = sample_src("wa_tx");
    let old_slot = make_slot(
        1,
        "wa_tx",
        "188.114.96.1:2408",
        "OLDK=",
        SlotHealthState::Healthy,
    );
    let new_nodes = materialize_cached_nodes(std::slice::from_ref(&make_slot(
        1,
        "wa_tx",
        "162.159.198.1:8095",
        "NEWK=",
        SlotHealthState::Healthy,
    )));
    wa_src.cached_nodes = materialize_cached_nodes(std::slice::from_ref(&old_slot));

    {
        let mut d = state.data.write().await;
        d.sections.clear();
        d.outbound_groups.clear();
        d.balancers.clear();
        d.outbound_sources = vec![wa_src];
    }
    state.save().await.unwrap();

    let hook_attempts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let res = Box::pin(transaction::commit_patched_transaction_boxed_core(
        &state,
        "warp_auto",
        2,
        |_attempt, _obs| {
            let state = Arc::clone(&state);
            let hook_attempts = Arc::clone(&hook_attempts);
            async move {
                hook_attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                state.bump_generation();
            }
        },
        |store| {
            store.outbound_sources[0].cached_nodes = new_nodes.clone();
            transaction::StorePatchOutcome::Commit(())
        },
    ))
    .await;

    assert_eq!(hook_attempts.load(std::sync::atomic::Ordering::SeqCst), 3);
    let err = match res {
        Ok(_) => panic!("exhausted generation retries must return GenerationConflictError"),
        Err(e) => e,
    };
    let conflict = err
        .downcast_ref::<transaction::GenerationConflictError>()
        .expect("error must downcast to GenerationConflictError");
    assert_eq!(conflict.actual_generation, conflict.expected_generation + 1);
    assert_eq!(
        state.data.read().await.outbound_sources[0].cached_nodes[0].server,
        "188.114.96.1"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn w03_r01_generation_retry_applies_patch_without_losing_concurrent_updates() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_w03_r01_retry_ok_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let yaml_path = dir.join("tachyon.yaml");
    let state = AppState::load_or_create(&yaml_path).unwrap();

    let mut wa_src = sample_src("wa_tx");
    let old_slot = make_slot(
        1,
        "wa_tx",
        "188.114.96.1:2408",
        "OLDK=",
        SlotHealthState::Healthy,
    );
    let new_nodes = materialize_cached_nodes(std::slice::from_ref(&make_slot(
        1,
        "wa_tx",
        "162.159.198.1:8095",
        "NEWK=",
        SlotHealthState::Healthy,
    )));
    wa_src.cached_nodes = materialize_cached_nodes(std::slice::from_ref(&old_slot));

    let sub_src = OutboundSource {
        id: "sub_1".to_string(),
        enabled: true,
        name: "Sub".to_string(),
        source_type: "subscription".to_string(),
        subscription_urls: vec!["https://example.com/sub".to_string()],
        last_updated_unix: 100,
        ..Default::default()
    };

    {
        let mut d = state.data.write().await;
        d.sections.clear();
        d.outbound_groups.clear();
        d.balancers.clear();
        d.outbound_sources = vec![sub_src, wa_src];
        d.settings.tun_mtu = 1400;
    }
    state.save().await.unwrap();

    let mut patch_calls = 0usize;
    let outcome = Box::pin(transaction::commit_patched_transaction_boxed_core(
        &state,
        "warp_auto",
        transaction::MAX_PATCH_GENERATION_RETRIES,
        |attempt, _obs| {
            let state = Arc::clone(&state);
            async move {
                if attempt == 0 {
                    let mut c = state.data.read().await.clone();
                    c.settings.tun_mtu = 1480;
                    c.outbound_sources[0].last_updated_unix = 9001;
                    c.outbound_sources[0].cached_nodes = vec![crate::store::ParsedProxyNode {
                        tag: "sub-v2".to_string(),
                        protocol: "vless".to_string(),
                        server: "198.51.100.55".to_string(),
                        server_port: 443,
                        outbound_json: serde_json::json!({
                            "type": "vless",
                            "tag": "sub-v2",
                            "server": "198.51.100.55",
                            "server_port": 443,
                            "uuid": "55555555-5555-5555-5555-555555555555"
                        }),
                        ..Default::default()
                    }];
                    transaction::commit_transaction(&state, c).await.unwrap();
                }
            }
        },
        |store| {
            patch_calls += 1;
            let wa = store
                .outbound_sources
                .iter_mut()
                .find(|s| s.id == "wa_tx")
                .unwrap();
            wa.cached_nodes = new_nodes.clone();
            transaction::StorePatchOutcome::Commit(())
        },
    ))
    .await
    .unwrap();

    assert!(matches!(
        outcome,
        transaction::StorePatchOutcome::Commit(())
    ));
    assert_eq!(patch_calls, 2);

    let reloaded = AppState::load_or_create(&yaml_path).unwrap();
    let d = reloaded.data.read().await;
    assert_eq!(d.settings.tun_mtu, 1480);
    assert_eq!(d.outbound_sources[0].last_updated_unix, 9001);
    assert_eq!(d.outbound_sources[0].cached_nodes[0].tag, "sub-v2");
    assert_eq!(
        d.outbound_sources[1].cached_nodes[0].server,
        "162.159.198.1"
    );
    drop(d);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn temp_probe_core_config_tun_and_mwan3_settings_and_443_priority() {
    let mut settings = crate::store::GlobalSettings {
        proxy_mode: "tun".to_string(),
        ..Default::default()
    };
    let tun_route = ProbeCoreRouteSettings::from_settings(&settings);
    assert_eq!(tun_route.default_mark, 8226);
    assert!(tun_route.auto_detect_interface);

    settings.proxy_mode = "tproxy".to_string();
    settings.mwan3_compat = true;
    let mwan_route = ProbeCoreRouteSettings::from_settings(&settings);
    assert_eq!(mwan_route.default_mark, crate::net_stack::BYPASS_FWMARK_U32);
    assert!(!mwan_route.auto_detect_interface);

    settings.mwan3_compat = false;
    settings.enable_output_network_interface = true;
    settings.output_network_interface = "eth0.2".to_string();
    let iface_route = ProbeCoreRouteSettings::from_settings(&settings);
    assert!(!iface_route.auto_detect_interface);
    assert_eq!(iface_route.default_interface.as_deref(), Some("eth0.2"));

    let cfg = build_temp_probe_core_config_with_route(
        vec![],
        vec![],
        vec![],
        vec![],
        39002,
        &iface_route,
    );
    assert_eq!(cfg["route"]["default_interface"], json!("eth0.2"));
    assert_eq!(cfg["route"]["auto_detect_interface"], json!(false));

    let mut src = sample_src("wa_prio");
    src.warp_auto_protocol = "auto".to_string();
    let cands = generate_candidate_endpoints(&src, 6);
    let mq: Vec<&CandidateEndpoint> = cands.iter().filter(|c| c.protocol == "masque").collect();
    assert_eq!(mq.len(), 6);
    assert_eq!(mq[0].port, 443);
    assert_eq!(mq[1].port, 443);
    assert_eq!(mq[2].port, 8443);
    assert_eq!(mq[3].port, 8443);

    let mq_h2: Vec<&CandidateEndpoint> =
        cands.iter().filter(|c| c.protocol == "masque-h2").collect();
    assert_eq!(mq_h2.len(), 6);
    assert!(mq_h2.iter().all(|c| c.port == 443));
}

#[tokio::test]
async fn curl_availability_tcp_wan_probe_and_post_apply_404_retry_checks() {
    assert!(
        !check_curl_available_with_bin("/nonexistent/tachyon-missing-curl-bin").await,
        "missing curl binary must be detected cleanly"
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let open_addr = listener.local_addr().unwrap();
    let accept_task = tokio::spawn(async move {
        let _ = listener.accept().await;
    });

    let closed_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let closed_addr = closed_listener.local_addr().unwrap();
    drop(closed_listener);

    assert!(!check_tcp_wan_probe(&[closed_addr], Duration::from_millis(200)).await);
    assert!(check_tcp_wan_probe(&[closed_addr, open_addr], Duration::from_millis(500)).await);
    let _ = accept_task.await;

    assert!(should_retry_post_apply_404(
        "clash api GET /proxies/warp-auto-s-1/delay returned HTTP 404: {\"message\":\"Resource not found\"}"
    ));
    assert!(!should_retry_post_apply_404(
        "clash api GET /proxies/warp-auto-s-1/delay returned HTTP 504: Timeout"
    ));
}

#[cfg(unix)]
#[tokio::test]
async fn verify_candidates_batch_isolated_exits_fast_on_early_core_exit() {
    use std::os::unix::fs::PermissionsExt;

    let td = super::types::create_private_temp_dir("wa-early-exit").unwrap();
    let fake_core = td.join("fake-core.sh");
    std::fs::write(
        &fake_core,
        "#!/bin/sh\necho 'fatal: mock config error secret=Bearer ABCDEF123456' >&2\nexit 2\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake_core, std::fs::Permissions::from_mode(0o700)).unwrap();

    let src = sample_src("wa_early");
    let cand = CandidateEndpoint {
        protocol: "masque".to_string(),
        endpoint: "162.159.198.1:443".to_string(),
        host: "162.159.198.1".to_string(),
        port: 443,
        sni: DEFAULT_MASQUE_SNI.to_string(),
    };
    let bundle = WarpAccountBundle {
        masque_private_key: "MQ_PRIV".to_string(),
        masque_peer_public_key: "MQ_PUB".to_string(),
        ..Default::default()
    };
    let settings = crate::store::GlobalSettings::default();
    let route_settings = ProbeCoreRouteSettings::from_settings(&settings);
    let net_ctx = super::service_discovery::compute_network_context_hash(
        &settings, &src, false, "wan:test", &bundle,
    );
    let budget = Arc::new(super::service_discovery::ScanBudgetTracker::for_tier(
        super::service_discovery::ResourceTier::Low,
    ));
    let matrix = Arc::new(std::sync::Mutex::new(
        super::service_discovery::CompatibilityMatrix::default(),
    ));

    let t0 = Instant::now();
    let stats = verify_candidates_batch_isolated(BatchProbeParams {
        core_bin: &fake_core.to_string_lossy(),
        src: &src,
        batch: std::slice::from_ref(&cand),
        bundle: &bundle,
        early_stop_at: 1,
        base_checked: 0,
        total_candidates: 1,
        base_found: 0,
        ctrl: None,
        deadline: Instant::now() + Duration::from_secs(10),
        data_dir: &td,
        core_version: "0.7.3",
        route_settings: &route_settings,
        net_ctx: &net_ctx,
        scan_budget: &budget,
        matrix: &matrix,
    })
    .await;
    let elapsed = t0.elapsed();
    assert!(
        elapsed < Duration::from_secs(2),
        "early exit must abort quickly instead of spinning 40x120ms, took {elapsed:?}"
    );
    let err = stats.startup_error.expect("startup_error must be captured");
    assert!(err.contains("exited early"), "unexpected error: {err}");
    assert!(!err.contains("ABCDEF123456"), "secret must be redacted");
    let _ = std::fs::remove_dir_all(&td);
}

#[test]
fn core_supports_masque_tunnel_dns_version_gating() {
    use crate::warp_auto::probe::core_supports_masque_tunnel_dns;

    assert!(core_supports_masque_tunnel_dns(""));
    assert!(core_supports_masque_tunnel_dns("0.7.4"));
    assert!(core_supports_masque_tunnel_dns("0.7.4-rc.7"));
    assert!(core_supports_masque_tunnel_dns("v0.8.0"));
    assert!(core_supports_masque_tunnel_dns("1.0.0"));
    assert!(!core_supports_masque_tunnel_dns("0.7.3"));
    assert!(!core_supports_masque_tunnel_dns("v0.7.3-rc.1"));
    assert!(!core_supports_masque_tunnel_dns("0.6.9"));
}

#[test]
fn build_temp_probe_core_config_with_tunnel_dns_and_resilient_dns_local() {
    let cfg = crate::warp_auto::probe::build_temp_probe_core_config_with_options(
        vec![
            json!({ "type": "mixed", "tag": "in-wprobe-0", "listen": "127.0.0.1", "listen_port": 18080 }),
        ],
        vec![],
        vec![
            json!({ "type": "masque", "tag": "wprobe-0", "server": "162.159.198.1", "server_port": 443 }),
            json!({ "type": "direct", "tag": "direct" }),
        ],
        vec![json!({ "inbound": ["in-wprobe-0"], "outbound": "wprobe-0" })],
        &[("in-wprobe-0".to_string(), "wprobe-0".to_string())],
        19090,
        &ProbeCoreRouteSettings::default(),
    );

    let servers = cfg["dns"]["servers"].as_array().unwrap();
    assert_eq!(servers[0]["tag"], "dns-local-doh-cf");
    assert_eq!(servers[0]["type"], "https");
    assert_eq!(servers[0]["server"], "1.1.1.1");
    assert_eq!(servers[0]["server_port"], 443);
    assert_eq!(servers[0]["path"], "/dns-query");
    assert_eq!(servers[0]["tls"]["server_name"], "cloudflare-dns.com");
    assert_eq!(servers[1]["tag"], "dns-local-doh-gg");
    assert_eq!(servers[1]["server"], "8.8.8.8");
    assert_eq!(servers[2]["tag"], "dns-local-doh-q9");
    assert_eq!(servers[2]["server"], "9.9.9.9");
    assert_eq!(servers[3]["tag"], "dns-local-doh");
    assert_eq!(servers[3]["type"], "group");
    assert_eq!(servers[3]["mode"], "parallel");
    assert_eq!(
        servers[3]["servers"],
        json!(["dns-local-doh-cf", "dns-local-doh-gg", "dns-local-doh-q9"])
    );
    assert_eq!(servers[4]["tag"], "dns-local-udp");
    assert_eq!(servers[4]["server"], "1.1.1.1");
    assert_eq!(servers[4]["server_port"], 53);
    assert_eq!(servers[5]["tag"], "dns-local-udp2");
    assert_eq!(servers[5]["server"], "8.8.8.8");
    assert_eq!(servers[6]["tag"], "dns-local");
    assert_eq!(servers[6]["type"], "group");
    assert_eq!(servers[6]["mode"], "stable");
    assert_eq!(
        servers[6]["servers"],
        json!(["dns-local-doh", "dns-local-udp", "dns-local-udp2"])
    );
    assert!(
        !servers.iter().any(|s| s["type"] == "local"),
        "dns.servers must not include local resolver that can return router FakeIPs"
    );
    assert_eq!(servers[7]["tag"], "dns-wprobe-0-cf");
    assert_eq!(servers[7]["type"], "udp");
    assert_eq!(servers[7]["server"], "1.1.1.1");
    assert_eq!(servers[7]["server_port"], 53);
    assert_eq!(servers[7]["detour"], "wprobe-0");
    assert_eq!(servers[8]["tag"], "dns-wprobe-0-gg");
    assert_eq!(servers[8]["type"], "udp");
    assert_eq!(servers[8]["server"], "8.8.8.8");
    assert_eq!(servers[8]["server_port"], 53);
    assert_eq!(servers[8]["detour"], "wprobe-0");
    assert_eq!(servers[9]["tag"], "dns-wprobe-0");
    assert_eq!(servers[9]["type"], "group");
    assert_eq!(servers[9]["mode"], "parallel");
    assert_eq!(
        servers[9]["servers"],
        json!(["dns-wprobe-0-cf", "dns-wprobe-0-gg"])
    );
    assert_eq!(cfg["dns"]["final"], "dns-local");
    assert_eq!(cfg["experimental"]["cache_file"]["enabled"], false);

    let rules = cfg["route"]["rules"].as_array().unwrap();
    assert_eq!(rules[0]["action"], "sniff");
    assert_eq!(rules[1]["ip_is_private"], true);
    assert_eq!(rules[1]["action"], "reject");
    assert_eq!(rules[2]["action"], "reject");
    assert_eq!(rules[3]["inbound"], json!(["in-wprobe-0"]));
    assert_eq!(rules[3]["action"], "resolve");
    assert_eq!(rules[3]["server"], "dns-wprobe-0");
    assert_eq!(rules[4]["ip_is_private"], true);
    assert_eq!(rules[4]["action"], "reject");
    assert_eq!(rules[5]["action"], "reject");
    assert_eq!(rules[6]["inbound"], json!(["in-wprobe-0"]));
    assert_eq!(rules[6]["outbound"], "wprobe-0");
}

#[test]
fn format_no_qualifying_candidates_error_reports_geo_data_and_quic_hint() {
    let geo_err = format_no_qualifying_candidates_error(
        "masque",
        None,
        2,
        2,
        0,
        0,
        2,
        &["DME/RU".to_string()],
    );
    assert_eq!(
        geo_err,
        "no_qualifying_candidates (filtered: apps=0, data=0, geo=2; observed exit: DME/RU)"
    );

    let data_err = format_no_qualifying_candidates_error("masque", None, 2, 2, 0, 2, 0, &[]);
    assert_eq!(
        data_err,
        "no_qualifying_candidates (filtered: apps=0, data=2, geo=0)"
    );

    let quic_err = format_no_qualifying_candidates_error("masque", None, 10, 0, 0, 0, 0, &[]);
    assert_eq!(
        quic_err,
        "no_qualifying_candidates (0/10 handshakes succeeded; UDP/QUIC may be blocked — try masque-h2 or auto)"
    );

    let h2_err = format_no_qualifying_candidates_error("masque-h2", None, 13, 0, 0, 0, 0, &[]);
    assert_eq!(
        h2_err,
        "no_qualifying_candidates (0/13 handshakes succeeded)"
    );

    let startup_err = format_no_qualifying_candidates_error(
        "masque",
        Some("tachyon-core exited early"),
        0,
        0,
        0,
        0,
        0,
        &[],
    );
    assert_eq!(
        startup_err,
        "no_qualifying_candidates: tachyon-core exited early"
    );
}

#[test]
fn slot_selection_diversifies_udp_ports_and_replaces_dead_port_cleanly() {
    let mut src = sample_src("wa_ports");
    src.warp_auto_protocol = "awg31".to_string();
    src.warp_auto_count = 3;

    let candidates = vec![
        make_cand("188.114.96.1:500", "DME", "RU", "RU", 12, true, true, true),
        make_cand("162.159.192.2:500", "DME", "RU", "RU", 13, true, true, true),
        make_cand("188.114.97.3:1701", "DME", "RU", "RU", 14, true, true, true),
        make_cand("8.35.211.4:945", "FRA", "DE", "DE", 42, true, true, true),
    ];

    let empty_slots = vec![
        WarpSlotState {
            slot: 1,
            tag: "warp-auto-wa_ports-1".to_string(),
            health: SlotHealthState::Empty,
            ..Default::default()
        },
        WarpSlotState {
            slot: 2,
            tag: "warp-auto-wa_ports-2".to_string(),
            health: SlotHealthState::Empty,
            ..Default::default()
        },
        WarpSlotState {
            slot: 3,
            tag: "warp-auto-wa_ports-3".to_string(),
            health: SlotHealthState::Empty,
            ..Default::default()
        },
    ];

    let (filled, plan) =
        plan_pool_reconciliation(&src, true, &empty_slots, &candidates, 5000, 900, false);
    assert!(plan.config_changed);
    assert_eq!(plan.added_slots, vec![1, 2, 3]);
    let ports: HashSet<u16> = filled.iter().map(|s| s.port).collect();
    assert_eq!(
        ports,
        HashSet::from([500, 1701, 945]),
        "3 slots must spread across 3 distinct UDP ports"
    );

    // Block port 500 -> slot 1 marked Unreachable; replacement picks an unused open port (e.g. 4233)
    // instead of duplicating 1701 or 945.
    let mut degraded = filled;
    let slot1 = degraded.iter_mut().find(|s| s.port == 500).unwrap();
    slot1.health = SlotHealthState::Unreachable;
    slot1.fail_streak = 2;
    slot1.last_replaced_unix = 1000;

    let spare = make_cand("188.114.98.9:4233", "FRA", "DE", "DE", 46, true, true, true);
    let mut cands_without_blocked_500: Vec<VerifiedCandidate> =
        candidates.into_iter().filter(|c| c.port != 500).collect();
    cands_without_blocked_500.push(spare);
    // Keep 188.114.97.3:1701 & 8.35.211.4:945 healthy, replace dead :500 slot with :4233
    let ranked = rank_verified_candidates(&src, &cands_without_blocked_500);
    let (repaired, repair_plan) =
        plan_pool_reconciliation(&src, true, &degraded, &ranked, 2000, 900, false);
    assert!(repair_plan.config_changed);
    assert_eq!(repair_plan.replaced_slots.len(), 1);
    let repaired_ports: HashSet<u16> = repaired.iter().map(|s| s.port).collect();
    assert_eq!(repaired_ports, HashSet::from([4233, 1701, 945]));
}

#[test]
fn policy_mismatch_bypasses_cooldown_while_unreachable_still_honors_it() {
    let mut src = sample_src("wa_cd");
    src.warp_auto_protocol = "awg31".to_string();
    src.warp_auto_count = 1;
    src.warp_auto_exclude_colos = vec!["DME".to_string()];

    let existing = vec![WarpSlotState {
        slot: 1,
        tag: "warp-auto-wa_cd-1".to_string(),
        protocol: "awg31".to_string(),
        endpoint: "188.114.96.10:500".to_string(),
        host: "188.114.96.10".to_string(),
        port: 500,
        colo: "DME".to_string(),
        colo_country: "RU".to_string(),
        exit_country: "RU".to_string(),
        latency_ms: 14,
        data_ok: true,
        data_bytes: 65_536,
        health: SlotHealthState::Healthy,
        last_replaced_unix: 1000,
        ..Default::default()
    }];

    // Only 10s elapsed (< 900s cooldown), yet slot violates new Exclude=DME policy -> must count & replace!
    assert_eq!(
        count_slots_needing_replacement(
            &src,
            &existing,
            1010,
            DEFAULT_COOLDOWN_SECS,
            false,
            &HashSet::new(),
            &HashSet::new()
        ),
        1
    );
    let eu_cands = vec![make_cand(
        "188.114.97.31:1701",
        "FRA",
        "DE",
        "DE",
        44,
        true,
        true,
        true,
    )];
    let (next, plan) = plan_pool_reconciliation(&src, true, &existing, &eu_cands, 1010, 900, false);
    assert!(plan.config_changed);
    assert_eq!(next[0].endpoint, "188.114.97.31:1701");

    // In contrast, a policy-compliant Unreachable slot at +10s (< 900s) MUST still respect cooldown when force=false.
    let mut unreachable_ok_policy = next;
    unreachable_ok_policy[0].health = SlotHealthState::Unreachable;
    unreachable_ok_policy[0].fail_streak = 2;
    unreachable_ok_policy[0].last_replaced_unix = 1000;
    assert_eq!(
        count_slots_needing_replacement(
            &src,
            &unreachable_ok_policy,
            1010,
            DEFAULT_COOLDOWN_SECS,
            false,
            &HashSet::new(),
            &HashSet::new()
        ),
        0
    );
}

#[test]
fn reactive_health_tick_monitors_before_6h_interval_and_repairs_dead_slot() {
    let mut src = sample_src("wa_react");
    src.warp_auto_interval_mins = Some(360);
    src.cached_nodes = vec![crate::store::ParsedProxyNode {
        tag: "warp-auto-wa_react-1".to_string(),
        protocol: "awg31".to_string(),
        server: "188.114.96.10".to_string(),
        server_port: 500,
        country: "DE".to_string(),
        raw_uri: String::new(),
        outbound_json: Value::Null,
    }];

    let base_slot = WarpSlotState {
        slot: 1,
        tag: "warp-auto-wa_react-1".to_string(),
        protocol: "awg31".to_string(),
        endpoint: "188.114.96.10:500".to_string(),
        host: "188.114.96.10".to_string(),
        port: 500,
        data_ok: true,
        data_bytes: 65_536,
        health: SlotHealthState::Healthy,
        last_replaced_unix: 1000,
        ..Default::default()
    };
    let mut st = WarpAutoStateFile {
        source_id: "wa_react".to_string(),
        last_scan_unix: 1000,
        slots: vec![base_slot],
        ..Default::default()
    };
    let mut counters = HashMap::new();
    let mut hm = HashMap::new();

    // Only 60s since last scan (now = 1060, well before 360*60s=21600s): establish baseline in RAM.
    hm.insert(
        "warp-auto-wa_react-1".to_string(),
        json!({ "dial_ok": 10, "dial_fail": 0, "wg_up": true }),
    );
    let (p0, scan0) = evaluate_warp_auto_tick_action(
        &src,
        Some(st.clone()),
        Some(&hm),
        42,
        &mut counters,
        1060,
        false,
    );
    assert!(p0.is_none());
    assert!(scan0.is_none());

    // +60s (now = 1120): TSPU blocks port 500 -> urltest fails twice (delta_fail = 2, delta_ok = 0).
    // Transitions to Suspect and persists state, no scan yet until streak == 2.
    hm.insert(
        "warp-auto-wa_react-1".to_string(),
        json!({ "dial_ok": 10, "dial_fail": 2, "wg_up": false }),
    );
    let (p1, scan1) = evaluate_warp_auto_tick_action(
        &src,
        Some(st.clone()),
        Some(&hm),
        42,
        &mut counters,
        1120,
        false,
    );
    st = p1.expect("first failure streak must persist Suspect state");
    assert_eq!(st.slots[0].health, SlotHealthState::Suspect);
    assert!(scan1.is_none());

    // +100s (now = 1170, within 180s reactive slot cooldown): fail_streak == 2 -> Unreachable persisted,
    // waits cleanly for 180s reactive cooldown before scanning.
    hm.insert(
        "warp-auto-wa_react-1".to_string(),
        json!({ "dial_ok": 10, "dial_fail": 4, "wg_up": false }),
    );
    let (p2, scan2) = evaluate_warp_auto_tick_action(
        &src,
        Some(st.clone()),
        Some(&hm),
        42,
        &mut counters,
        1170,
        false,
    );
    st = p2.expect("second failure streak must persist Unreachable");
    assert_eq!(st.slots[0].health, SlotHealthState::Unreachable);
    assert!(
        scan2.is_none(),
        "reactive cooldown (<180s) prevents thrashing"
    );

    // +180s (now = 1180 >= 1000 + 180s): reactive repair scan triggers with 180s cooldown,
    // even though scheduled 6h interval (21600s) has not elapsed!
    hm.insert(
        "warp-auto-wa_react-1".to_string(),
        json!({ "dial_ok": 10, "dial_fail": 6, "wg_up": false }),
    );
    let (_p3, scan3) = evaluate_warp_auto_tick_action(
        &src,
        Some(st.clone()),
        Some(&hm),
        42,
        &mut counters,
        1180,
        false,
    );
    assert_eq!(scan3, Some(REACTIVE_REPAIR_COOLDOWN_SECS));

    // Manual-only interval_mins == 0 must suppress background reactive/scheduled scans.
    let mut manual_src = src;
    manual_src.warp_auto_interval_mins = Some(0);
    let (p_man, scan_man) = evaluate_warp_auto_tick_action(
        &manual_src,
        Some(st),
        Some(&hm),
        42,
        &mut counters,
        1180,
        false,
    );
    assert!(p_man.is_none());
    assert!(scan_man.is_none());

    // Empty-pool loop prevention:
    // 1) Never scanned before (last_scan_unix == 0, cached_nodes empty) -> triggers initial scan.
    let mut empty_src = sample_src("wa_empty");
    empty_src.warp_auto_interval_mins = Some(360);
    empty_src.cached_nodes.clear();
    let mut c2 = HashMap::new();
    let st_never = WarpAutoStateFile {
        source_id: "wa_empty".to_string(),
        last_scan_unix: 0,
        ..Default::default()
    };
    let (_, scan_init) =
        evaluate_warp_auto_tick_action(&empty_src, Some(st_never), None, 42, &mut c2, 2000, false);
    assert_eq!(scan_init, Some(DEFAULT_COOLDOWN_SECS));

    // 2) Already scanned recently with 0 results (last_scan_unix > 0, interval not elapsed) -> must NOT spin every 60s!
    let st_failed_empty = WarpAutoStateFile {
        source_id: "wa_empty".to_string(),
        last_scan_unix: 2000,
        next_allowed_scan_unix: 0,
        ..Default::default()
    };
    let (_, scan_spin) = evaluate_warp_auto_tick_action(
        &empty_src,
        Some(st_failed_empty),
        None,
        42,
        &mut c2,
        2060,
        false,
    );
    assert!(
        scan_spin.is_none(),
        "empty pool after recent failed scan must wait for scheduled interval instead of looping every 60s"
    );
}

#[test]
fn classify_post_apply_outcome_preserves_partial_wg_only_on_final_attempt() {
    assert_eq!(
        classify_post_apply_outcome(2, true, false),
        PostApplyDisposition::RollbackAndRetry
    );
    assert_eq!(
        classify_post_apply_outcome(0, true, true),
        PostApplyDisposition::RollbackAndRetry
    );
    assert_eq!(
        classify_post_apply_outcome(2, false, true),
        PostApplyDisposition::RollbackAndRetry
    );
    assert_eq!(
        classify_post_apply_outcome(2, true, true),
        PostApplyDisposition::CommitPartialSuspect
    );
}

#[test]
fn reactive_tick_detects_wireguard_tx_only_stall_and_recovers_on_rx() {
    let src = crate::store::OutboundSource {
        id: "wa_wg_tx".to_string(),
        enabled: true,
        source_type: "warp_auto".to_string(),
        warp_auto_protocol: "awg31".to_string(),
        warp_auto_interval_mins: Some(360),
        cached_nodes: vec![crate::store::ParsedProxyNode {
            tag: "warp-auto-wa_wg_tx-1".to_string(),
            protocol: "awg".to_string(),
            server: "162.159.195.1".to_string(),
            server_port: 8319,
            ..Default::default()
        }],
        ..Default::default()
    };
    let st0 = WarpAutoStateFile {
        source_id: "wa_wg_tx".to_string(),
        last_scan_unix: 1000,
        slots: vec![WarpSlotState {
            slot: 1,
            tag: "warp-auto-wa_wg_tx-1".to_string(),
            endpoint: "162.159.195.1:8319".to_string(),
            health: SlotHealthState::Healthy,
            last_replaced_unix: 1000,
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut counters = HashMap::new();
    let mut hm = HashMap::new();

    // Baseline: real tachyon-core keeps dial_ok=0/dial_fail=0 for WireGuard.
    hm.insert(
        "warp-auto-wa_wg_tx-1".to_string(),
        json!({
            "type": "WireGuard",
            "dial_ok": 0,
            "dial_fail": 0,
            "wg_up": true,
            "wg_rx_bytes": 9000,
            "wg_tx_bytes": 4000,
        }),
    );
    let (p0, s0) =
        evaluate_warp_auto_tick_action(&src, Some(st0), Some(&hm), 77, &mut counters, 1060, false);
    assert!(p0.is_none() && s0.is_none());

    // Idle WireGuard with wg_up=false and zero TX must NOT false-trigger.
    hm.insert(
        "warp-auto-wa_wg_tx-1".to_string(),
        json!({
            "type": "WireGuard",
            "dial_ok": 0,
            "dial_fail": 0,
            "wg_up": false,
            "wg_rx_bytes": 9000,
            "wg_tx_bytes": 4000,
        }),
    );
    let (p_idle, s_idle) = evaluate_warp_auto_tick_action(
        &src,
        Some(WarpAutoStateFile {
            source_id: "wa_wg_tx".to_string(),
            last_scan_unix: 1000,
            slots: vec![WarpSlotState {
                slot: 1,
                tag: "warp-auto-wa_wg_tx-1".to_string(),
                endpoint: "162.159.195.1:8319".to_string(),
                health: SlotHealthState::Healthy,
                last_replaced_unix: 1000,
                ..Default::default()
            }],
            ..Default::default()
        }),
        Some(&hm),
        77,
        &mut counters,
        1120,
        false,
    );
    assert!(p_idle.is_none() && s_idle.is_none());

    // Blackholed port: TX grows (+208B) with 0 RX bytes -> Strike 1 (Suspect).
    hm.insert(
        "warp-auto-wa_wg_tx-1".to_string(),
        json!({
            "type": "WireGuard",
            "dial_ok": 0,
            "dial_fail": 0,
            "wg_up": true,
            "wg_rx_bytes": 9000,
            "wg_tx_bytes": 4208,
        }),
    );
    let st_base = WarpAutoStateFile {
        source_id: "wa_wg_tx".to_string(),
        last_scan_unix: 1000,
        slots: vec![WarpSlotState {
            slot: 1,
            tag: "warp-auto-wa_wg_tx-1".to_string(),
            endpoint: "162.159.195.1:8319".to_string(),
            health: SlotHealthState::Healthy,
            last_replaced_unix: 1000,
            ..Default::default()
        }],
        ..Default::default()
    };
    let (p1, s1) = evaluate_warp_auto_tick_action(
        &src,
        Some(st_base),
        Some(&hm),
        77,
        &mut counters,
        1180,
        false,
    );
    let st1 = p1.expect("first TX-only stall should mark Suspect");
    assert_eq!(st1.slots[0].health, SlotHealthState::Suspect);
    assert_eq!(st1.slots[0].fail_streak, 1);
    assert!(s1.is_none());

    // Recovery check: if RX resumes on the next tick, fail_streak resets to 0.
    hm.insert(
        "warp-auto-wa_wg_tx-1".to_string(),
        json!({
            "type": "WireGuard",
            "dial_ok": 0,
            "dial_fail": 0,
            "wg_up": true,
            "wg_rx_bytes": 9500,
            "wg_tx_bytes": 4400,
        }),
    );
    let (p_rec, s_rec) = evaluate_warp_auto_tick_action(
        &src,
        Some(st1.clone()),
        Some(&hm),
        77,
        &mut counters,
        1240,
        false,
    );
    let st_rec = p_rec.expect("resumed WG RX traffic must clear Suspect streak");
    assert_eq!(st_rec.slots[0].health, SlotHealthState::Healthy);
    assert_eq!(st_rec.slots[0].fail_streak, 0);
    assert!(s_rec.is_none());

    // Two consecutive TX-only ticks past reactive cooldown -> Strike 1 (Suspect), then Strike 2 (Unreachable + scan)!
    hm.insert(
        "warp-auto-wa_wg_tx-1".to_string(),
        json!({
            "type": "WireGuard",
            "dial_ok": 0,
            "dial_fail": 0,
            "wg_up": true,
            "wg_rx_bytes": 9500,
            "wg_tx_bytes": 4650,
        }),
    );
    let (p2, s2) = evaluate_warp_auto_tick_action(
        &src,
        Some(st_rec),
        Some(&hm),
        77,
        &mut counters,
        1300,
        false,
    );
    let st2 = p2.expect("first TX-only tick after recovery must persist Suspect");
    assert_eq!(st2.slots[0].health, SlotHealthState::Suspect);
    assert_eq!(st2.slots[0].fail_streak, 1);
    assert!(s2.is_none());

    hm.insert(
        "warp-auto-wa_wg_tx-1".to_string(),
        json!({
            "type": "WireGuard",
            "dial_ok": 0,
            "dial_fail": 0,
            "wg_up": true,
            "wg_rx_bytes": 9500,
            "wg_tx_bytes": 4900,
        }),
    );
    let (p3, scan_trigger) =
        evaluate_warp_auto_tick_action(&src, Some(st2), Some(&hm), 77, &mut counters, 1360, false);
    let st3 = p3.expect("second TX-only tick must persist Unreachable");
    assert_eq!(st3.slots[0].health, SlotHealthState::Unreachable);
    assert_eq!(st3.slots[0].fail_streak, 2);
    assert_eq!(scan_trigger, Some(REACTIVE_REPAIR_COOLDOWN_SECS));
}

#[test]
fn reconciliation_never_duplicates_endpoints_when_candidates_below_target_count() {
    let mut src = sample_src("wa_nodup");
    src.warp_auto_count = 3;
    let two_unique = vec![
        make_cand(
            "162.159.192.12:500",
            "FRA",
            "DE",
            "RU",
            80,
            true,
            true,
            true,
        ),
        make_cand(
            "188.114.97.36:4500",
            "FRA",
            "DE",
            "RU",
            90,
            true,
            true,
            true,
        ),
    ];

    // 1. Filling 3 slots with only 2 unique candidates leaves slot 3 Empty instead of cloning slot 1.
    let (slots_fill, plan_fill) =
        plan_pool_reconciliation(&src, true, &[], &two_unique, 5000, 900, false);
    assert!(plan_fill.config_changed);
    assert_eq!(plan_fill.added_slots, vec![1, 2]);
    assert_eq!(slots_fill[0].endpoint, "162.159.192.12:500");
    assert_eq!(slots_fill[1].endpoint, "188.114.97.36:4500");
    assert_eq!(slots_fill[2].health, SlotHealthState::Empty);
    assert!(slots_fill[2].endpoint.is_empty());
    let mut slots_with_creds = slots_fill;
    for s in slots_with_creds.iter_mut().take(2) {
        s.account.wg_private_key = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=".to_string();
        s.account.wg_peer_public_key = "AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=".to_string();
        s.account.wg_ipv4 = "172.16.0.2/32".to_string();
    }
    assert_eq!(materialize_cached_nodes(&slots_with_creds).len(), 2);

    // 2. When slot 1 is Healthy (A) and slot 2 is Unreachable (B), if only [A] returns, slot 2 does NOT clone A.
    let mut src2 = sample_src("wa_nodup2");
    src2.warp_auto_count = 2;
    let mixed = vec![
        WarpSlotState {
            slot: 1,
            tag: "warp-auto-wa_nodup2-1".to_string(),
            protocol: "awg31".to_string(),
            endpoint: "162.159.192.12:500".to_string(),
            host: "162.159.192.12".to_string(),
            port: 500,
            colo: "FRA".to_string(),
            colo_country: "DE".to_string(),
            exit_country: "RU".to_string(),
            latency_ms: 80,
            data_ok: true,
            data_bytes: 65_536,
            health: SlotHealthState::Healthy,
            last_replaced_unix: 1000,
            ..Default::default()
        },
        WarpSlotState {
            slot: 2,
            tag: "warp-auto-wa_nodup2-2".to_string(),
            protocol: "awg31".to_string(),
            endpoint: "188.114.97.36:4500".to_string(),
            host: "188.114.97.36".to_string(),
            port: 4500,
            colo: "FRA".to_string(),
            colo_country: "DE".to_string(),
            exit_country: "RU".to_string(),
            latency_ms: 90,
            data_ok: true,
            data_bytes: 65_536,
            health: SlotHealthState::Unreachable,
            fail_streak: 2,
            last_replaced_unix: 1000,
            ..Default::default()
        },
    ];
    let (slots_no_clone, _plan_nc) =
        plan_pool_reconciliation(&src2, true, &mixed, &two_unique[..1], 5000, 900, false);
    assert_eq!(slots_no_clone[0].endpoint, "162.159.192.12:500");
    assert_eq!(slots_no_clone[1].endpoint, "188.114.97.36:4500");

    // 3. Single Unreachable slot (A) CAN self-recover to (A) because peer exclusion skips j == idx.
    let mut src1 = sample_src("wa_self");
    src1.warp_auto_count = 1;
    let single_unreach = vec![WarpSlotState {
        slot: 1,
        tag: "warp-auto-wa_self-1".to_string(),
        protocol: "awg31".to_string(),
        endpoint: "162.159.192.12:500".to_string(),
        host: "162.159.192.12".to_string(),
        port: 500,
        colo: "FRA".to_string(),
        colo_country: "DE".to_string(),
        exit_country: "RU".to_string(),
        latency_ms: 200,
        data_ok: true,
        data_bytes: 65_536,
        health: SlotHealthState::Unreachable,
        fail_streak: 2,
        last_replaced_unix: 1000,
        ..Default::default()
    }];
    let (slots_self, plan_self) = plan_pool_reconciliation(
        &src1,
        true,
        &single_unreach,
        &two_unique[..1],
        5000,
        900,
        false,
    );
    assert!(plan_self.config_changed);
    assert_eq!(plan_self.replaced_slots, vec![1]);
    assert_eq!(slots_self[0].health, SlotHealthState::Healthy);
    assert_eq!(slots_self[0].fail_streak, 0);
    assert_eq!(slots_self[0].endpoint, "162.159.192.12:500");
}

#[test]
fn test_warp_auto_reset_scan_state_and_hides_stale_error_while_running() {
    let mut src = sample_src("wa_reset");
    src.warp_auto_services = vec!["youtube".to_string(), "discord".to_string()];

    let mut st = WarpAutoStateFile {
        source_id: "wa_reset".to_string(),
        last_scan_unix: 10_000,
        next_allowed_scan_unix: 10_600,
        consecutive_scan_errors: 3,
        last_error: "Сканирование WARP Auto прервано по таймауту (120s)".to_string(),
        last_candidates_count: 10,
        filtered_out_geo: 1,
        filtered_out_data: 2,
        filtered_out_apps: 3,
        last_duration_ms: 115_000,
        last_probes_sent: 12,
        last_bytes_downloaded: 65_536,
        slots: vec![WarpSlotState {
            slot: 1,
            tag: "warp-auto-wa_reset-1".to_string(),
            protocol: "awg31".to_string(),
            endpoint: "188.114.97.225:4500".to_string(),
            host: "188.114.97.225".to_string(),
            port: 4500,
            pinned: true,
            health: SlotHealthState::Healthy,
            fail_streak: 2,
            degraded_streak: 1,
            last_error: "probe failed".to_string(),
            youtube_ok: Some(false),
            discord_ok: Some(true),
            telegram_ok: Some(false),
            custom_url_ok: Some(false),
            service_evaluations: HashMap::from([(
                "youtube".to_string(),
                ServiceEvalRecord {
                    service_id: "youtube".to_string(),
                    status: "partial".to_string(),
                    latency_ms: 54,
                    checked_unix: 10_000,
                    failure_reason: "No Playback".to_string(),
                    ..Default::default()
                },
            )]),
            ..Default::default()
        }],
        ..Default::default()
    };

    // While an active scan is registered, stale last_error must stay hidden in public status.
    let reg = ActiveScanRegistration::try_register("wa_reset").expect("register active scan");
    let running_status = to_public_status(&src, &st);
    assert!(running_status.scan_progress.running);
    assert!(
        running_status.last_error.is_empty(),
        "active scan must hide previous timeout banner, got {:?}",
        running_status.last_error
    );
    drop(reg);

    // Reset clears scan banners/counters/service results while preserving slots, endpoints and pins.
    policy::apply_reset_scan_state(&mut st);
    assert!(st.last_error.is_empty());
    assert_eq!(st.consecutive_scan_errors, 0);
    assert_eq!(st.next_allowed_scan_unix, 0);
    assert_eq!(st.last_scan_unix, 0);
    assert_eq!(st.last_candidates_count, 0);
    assert_eq!(st.last_duration_ms, 0);
    assert_eq!(st.slots.len(), 1);
    assert_eq!(st.slots[0].endpoint, "188.114.97.225:4500");
    assert!(st.slots[0].pinned);
    assert!(st.slots[0].service_evaluations.is_empty());
    assert!(st.slots[0].last_error.is_empty());
    assert_eq!(st.slots[0].fail_streak, 0);
    assert_eq!(st.slots[0].youtube_ok, None);
}

fn make_override_test_bundle() -> WarpAccountBundle {
    WarpAccountBundle {
        wg_private_key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".to_string(),
        wg_peer_public_key: "bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo=".to_string(),
        wg_ipv4: "172.16.0.2".to_string(),
        wg_reserved: vec![1, 2, 3],
        masque_private_key: "TESTPRIVKEYAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".to_string(),
        masque_peer_public_key: "TESTPUBKEYAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".to_string(),
        masque_ipv4: "172.16.0.2".to_string(),
        ..Default::default()
    }
}

fn make_override_test_slot(slot_num: u8, proto: &str, sni: &str) -> WarpSlotState {
    WarpSlotState {
        slot: slot_num,
        tag: format!("warp-auto-wa_ovr-{slot_num}"),
        protocol: proto.to_string(),
        endpoint: if proto.starts_with("masque") {
            "162.159.198.1:443".to_string()
        } else {
            "188.114.96.1:2408".to_string()
        },
        host: if proto.starts_with("masque") {
            "162.159.198.1".to_string()
        } else {
            "188.114.96.1".to_string()
        },
        port: if proto.starts_with("masque") {
            443
        } else {
            2408
        },
        sni: sni.to_string(),
        health: SlotHealthState::Healthy,
        account: make_override_test_bundle(),
        ..Default::default()
    }
}

#[test]
fn warp_auto_protocol_parse_and_awg_defaults_presets() {
    assert_eq!(WarpAutoProtocol::parse("awg2"), WarpAutoProtocol::Awg20);
    assert_eq!(WarpAutoProtocol::parse("AWG20"), WarpAutoProtocol::Awg20);
    assert_eq!(WarpAutoProtocol::parse("awg2.0"), WarpAutoProtocol::Awg20);
    assert_eq!(
        WarpAutoProtocol::parse("amneziawg2"),
        WarpAutoProtocol::Awg20
    );
    assert_eq!(WarpAutoProtocol::parse("awg"), WarpAutoProtocol::Awg31);
    assert_eq!(WarpAutoProtocol::parse("awg31"), WarpAutoProtocol::Awg31);
    assert_eq!(
        WarpAutoProtocol::parse("masque-h2"),
        WarpAutoProtocol::MasqueH2
    );
    assert_eq!(WarpAutoProtocol::parse("wg"), WarpAutoProtocol::Wg);
    assert_eq!(WarpAutoProtocol::parse(""), WarpAutoProtocol::Auto);

    let awg20 = ResolvedWarpAutoAwgProfile::defaults_for_protocol("awg20").unwrap();
    assert!(!awg20.is_awg31);
    assert_eq!((awg20.jc, awg20.jmin, awg20.jmax), (4, 40, 70));
    assert_eq!((awg20.s1, awg20.s2), (0, 0));
    assert_eq!(
        (
            awg20.h1.as_str(),
            awg20.h2.as_str(),
            awg20.h3.as_str(),
            awg20.h4.as_str()
        ),
        ("1", "2", "3", "4")
    );
    assert_eq!(awg20.mtu, 1280);
    assert!(awg20.i1.is_empty());

    let awg31 = ResolvedWarpAutoAwgProfile::defaults_for_protocol("awg31").unwrap();
    assert!(awg31.is_awg31);
    assert_eq!((awg31.jc, awg31.jmin, awg31.jmax), (16, 40, 120));
    assert_eq!((awg31.s1, awg31.s2, awg31.s3, awg31.s4), (0, 0, 0, 0));
    assert_eq!(awg31.mtu, 1280);
    assert_eq!(awg31.i1, DEFAULT_AWG_I1);

    assert!(ResolvedWarpAutoAwgProfile::defaults_for_protocol("masque").is_none());
    assert!(ResolvedWarpAutoAwgProfile::defaults_for_protocol("wg").is_none());
}

#[test]
fn warp_auto_awg_override_layering_and_reserved_stripping() {
    let mut src = sample_src("wa_ovr");
    src.warp_auto_protocol = "awg31".to_string();
    src.warp_auto_awg_jc = Some(0);
    src.warp_auto_awg_s1 = Some(24);
    src.warp_auto_awg_h1 = Some("100-200".to_string());
    src.warp_auto_awg_mtu = Some(1360);
    src.warp_auto_awg_i2 = Some("deadbeef".to_string());
    src.warp_auto_awg_j1 = Some("<r 8>".to_string());

    let prof = ResolvedWarpAutoAwgProfile::resolve_for_protocol(&src, "awg31").unwrap();
    assert_eq!(prof.jc, 0);
    assert_eq!(prof.jmin, 40);
    assert_eq!(prof.jmax, 120);
    assert_eq!(prof.s1, 24);
    assert_eq!(prof.s2, 0);
    assert_eq!(prof.h1, "100-200");
    assert_eq!(prof.mtu, 1360);
    assert_eq!(prof.i1, DEFAULT_AWG_I1);
    assert_eq!(prof.i2.as_deref(), Some("<b 0xdeadbeef>"));
    assert_eq!(prof.j1.as_deref(), Some("<r 8>"));

    // Non-default H1 must strip reserved on both top-level and peers[0].
    let mut obj = serde_json::Map::new();
    obj.insert("reserved".into(), serde_json::json!([1, 2, 3]));
    obj.insert(
        "peers".into(),
        serde_json::json!([{"address": "188.114.96.1", "reserved": [1, 2, 3]}]),
    );
    prof.apply_to_outbound_json(&mut obj);
    assert!(obj.get("reserved").is_none());
    assert!(obj["peers"][0].get("reserved").is_none());
    assert_eq!(obj["h1"], serde_json::json!("100-200"));
    assert_eq!(obj["jc"], serde_json::json!(0));
    assert_eq!(obj["i2"], serde_json::json!("<b 0xdeadbeef>"));
    assert_eq!(obj["j1"], serde_json::json!("<r 8>"));

    // Default H1 ("1") preserves reserved.
    src.warp_auto_awg_h1 = None;
    let prof_def_h1 = ResolvedWarpAutoAwgProfile::resolve_for_protocol(&src, "awg31").unwrap();
    let mut obj2 = serde_json::Map::new();
    obj2.insert("reserved".into(), serde_json::json!([1, 2, 3]));
    prof_def_h1.apply_to_outbound_json(&mut obj2);
    assert_eq!(obj2["h1"], serde_json::json!(1));
    assert_eq!(obj2["reserved"], serde_json::json!([1, 2, 3]));
}

#[test]
fn warp_auto_runtime_transport_isolation_and_config_compilation() {
    let compile_for_mtu = |src: OutboundSource, tun_mtu: u16| -> serde_json::Value {
        let mut store = RouterStoreData::default();
        store.settings.tun_mtu = tun_mtu;
        store.outbound_sources.push(src);
        store.sections.push(RoutingSection {
            id: "sec_ovr".to_string(),
            enabled: true,
            label: "WARP".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["wa_ovr".to_string()],
            ..Default::default()
        });
        compile_core_config(&store).expect("compile_core_config")
    };
    let compile_for = |src: OutboundSource| compile_for_mtu(src, 1500);

    // 1. MASQUE: ignore stale AWG fields; preserve heuristic SNI when override is None, override when Some.
    let mut src_mq = sample_src("wa_ovr");
    src_mq.warp_auto_protocol = "masque".to_string();
    src_mq.warp_auto_awg_jc = Some(99);
    src_mq.warp_auto_awg_mtu = Some(1380);
    src_mq.warp_auto_awg_i1 = Some("<r 4>".to_string());
    src_mq.cached_nodes =
        materialize_cached_nodes(&[make_override_test_slot(1, "masque", "www.apple.com")]);
    let h_mq_before = source_config_hash(&src_mq);
    let compiled_mq_heuristic = compile_for(src_mq.clone());
    let ob_mq = compiled_mq_heuristic["outbounds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["tag"] == "warp-auto-wa_ovr-1")
        .unwrap();
    assert_eq!(ob_mq["tls"]["server_name"], "www.apple.com");
    assert_eq!(ob_mq["mtu"], 1280);
    assert!(ob_mq.get("jc").is_none());
    assert!(ob_mq.get("i1").is_none());

    // Changing hidden AWG override in MASQUE mode must not alter source_config_hash!
    src_mq.warp_auto_awg_s3 = Some(77);
    assert_eq!(h_mq_before, source_config_hash(&src_mq));

    src_mq.warp_auto_sni = Some("custom.masque.example".to_string());
    let compiled_mq_ovr = compile_for(src_mq);
    let ob_mq_ovr = compiled_mq_ovr["outbounds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["tag"] == "warp-auto-wa_ovr-1")
        .unwrap();
    assert_eq!(ob_mq_ovr["tls"]["server_name"], "custom.masque.example");

    // 2. AWG 2.0: apply base overrides cleanly, ignore stale SNI and stale AWG 3.1 extended fields.
    let mut src_awg20 = sample_src("wa_ovr");
    src_awg20.warp_auto_protocol = "awg20".to_string();
    src_awg20.warp_auto_sni = Some("stale.example".to_string());
    src_awg20.warp_auto_awg_jc = Some(7);
    src_awg20.warp_auto_awg_jmax = Some(90);
    src_awg20.warp_auto_awg_mtu = Some(1340);
    src_awg20.warp_auto_awg_s3 = Some(55);
    src_awg20.warp_auto_awg_j1 = Some("<r 4>".to_string());
    src_awg20.warp_auto_awg_i1 = Some("<b 0x1122>".to_string());
    src_awg20.cached_nodes = materialize_cached_nodes(&[make_override_test_slot(1, "awg20", "")]);
    let compiled_20 = compile_for(src_awg20.clone());
    let ep_20 = compiled_20["endpoints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["tag"] == "warp-auto-wa_ovr-1")
        .unwrap();
    assert_eq!(ep_20["jc"], 7);
    assert_eq!(ep_20["jmin"], 40);
    assert_eq!(ep_20["jmax"], 90);
    assert_eq!(ep_20["mtu"], 1340);
    // Low tunnel MTU (L2TP/PPPoE 1400) still caps WARP MTU below tun_mtu - 80 = 1320.
    let compiled_20_l2tp = compile_for_mtu(src_awg20, 1400);
    let ep_20_l2tp = compiled_20_l2tp["endpoints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["tag"] == "warp-auto-wa_ovr-1")
        .unwrap();
    assert_eq!(ep_20_l2tp["mtu"], 1320);
    assert!(ep_20.get("s3").is_none());
    assert!(ep_20.get("s4").is_none());
    assert!(ep_20.get("j1").is_none());
    assert!(ep_20.get("i1").is_none());
    assert!(ep_20.get("content_padding_addition").is_none());
    assert!(ep_20.get("random_trailers").is_none());

    // 3. AWG 3.1: both base + AWG 3.1 fields apply, SNI ignored.
    let mut src_awg31 = sample_src("wa_ovr");
    src_awg31.warp_auto_protocol = "awg31".to_string();
    src_awg31.warp_auto_sni = Some("stale.example".to_string());
    src_awg31.warp_auto_awg_s3 = Some(12);
    src_awg31.warp_auto_awg_s4 = Some(24);
    src_awg31.warp_auto_awg_j3 = Some("0xCAFE".to_string());
    src_awg31.warp_auto_awg_i5 = Some("<t>".to_string());
    src_awg31.cached_nodes = materialize_cached_nodes(&[make_override_test_slot(1, "awg31", "")]);
    let compiled_31 = compile_for(src_awg31);
    let ep_31 = compiled_31["endpoints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["tag"] == "warp-auto-wa_ovr-1")
        .unwrap();
    assert_eq!(ep_31["jc"], 16);
    assert_eq!(ep_31["s3"], 12);
    assert_eq!(ep_31["s4"], 24);
    assert_eq!(ep_31["j3"], "<b 0xcafe>");
    assert_eq!(ep_31["i1"], DEFAULT_AWG_I1);
    assert_eq!(ep_31["i5"], "<t>");
    assert_eq!(ep_31["content_padding_addition"], "16-128");
    assert_eq!(ep_31["random_trailers"], true);

    // 4. Auto: both MASQUE SNI and AWG 3.1 overrides apply cleanly per slot transport.
    let mut src_auto = sample_src("wa_ovr");
    src_auto.warp_auto_protocol = "auto".to_string();
    src_auto.warp_auto_sni = Some("edge.auto.example".to_string());
    src_auto.warp_auto_awg_jc = Some(9);
    src_auto.warp_auto_awg_i2 = Some("0x0102".to_string());
    src_auto.cached_nodes = materialize_cached_nodes(&[
        make_override_test_slot(1, "awg31", ""),
        make_override_test_slot(2, "masque", ""),
    ]);
    let compiled_auto = compile_for(src_auto);
    let ep_auto_1 = compiled_auto["endpoints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["tag"] == "warp-auto-wa_ovr-1")
        .unwrap();
    assert_eq!(ep_auto_1["jc"], 9);
    assert_eq!(ep_auto_1["i2"], "<b 0x0102>");
    let ob_auto_2 = compiled_auto["outbounds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["tag"] == "warp-auto-wa_ovr-2")
        .unwrap();
    assert_eq!(ob_auto_2["tls"]["server_name"], "edge.auto.example");
    assert!(ob_auto_2.get("jc").is_none());

    // 5. Plain WG: stale AWG & SNI fields are stripped and MTU stays 1280.
    let mut src_wg = sample_src("wa_ovr");
    src_wg.warp_auto_protocol = "wg".to_string();
    src_wg.warp_auto_sni = Some("stale.example".to_string());
    src_wg.warp_auto_awg_jc = Some(8);
    src_wg.warp_auto_awg_mtu = Some(1400);
    src_wg.cached_nodes = materialize_cached_nodes(&[make_override_test_slot(1, "wg", "")]);
    let compiled_wg = compile_for(src_wg);
    let ep_wg = compiled_wg["endpoints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["tag"] == "warp-auto-wa_ovr-1")
        .unwrap();
    assert_eq!(ep_wg["mtu"], 1280);
    assert!(ep_wg.get("jc").is_none());
    assert!(ep_wg.get("i1").is_none());
}

#[test]
fn validate_warp_auto_overrides_enforces_active_transport_only() {
    let mut src = sample_src("wa_val");

    // Under MASQUE, invalid hidden AWG values must not fail validation, while invalid SNI must fail.
    src.warp_auto_protocol = "masque".to_string();
    src.warp_auto_awg_jc = Some(999);
    src.warp_auto_awg_mtu = Some(100);
    src.warp_auto_awg_h1 = Some("0".to_string());
    assert!(validate_warp_auto_overrides(&src).is_ok());

    src.warp_auto_sni = Some("bad host name".to_string());
    assert!(validate_warp_auto_overrides(&src).is_err());

    // Under AWG 2.0, invalid hidden SNI and invalid hidden AWG 3.1 s3/i1 must not fail validation.
    let mut awg20 = sample_src("wa_val2");
    awg20.warp_auto_protocol = "awg20".to_string();
    awg20.warp_auto_sni = Some("invalid sni!!".to_string());
    awg20.warp_auto_awg_s3 = Some(9999);
    awg20.warp_auto_awg_i1 = Some("bad\nline".to_string());
    assert!(validate_warp_auto_overrides(&awg20).is_ok());

    // Effective jmin=90 > awg20 default jmax=70 must be rejected.
    awg20.warp_auto_awg_jmin = Some(90);
    assert!(validate_warp_auto_overrides(&awg20).is_err());
    awg20.warp_auto_awg_jmax = Some(100);
    assert!(validate_warp_auto_overrides(&awg20).is_ok());

    // Active AWG validation rejects jc>128, mtu<576, h1="0", and invalid AWG 3.1 fields.
    awg20.warp_auto_awg_jc = Some(129);
    assert!(validate_warp_auto_overrides(&awg20).is_err());
    awg20.warp_auto_awg_jc = Some(8);
    awg20.warp_auto_awg_mtu = Some(400);
    assert!(validate_warp_auto_overrides(&awg20).is_err());
    awg20.warp_auto_awg_mtu = Some(1280);
    awg20.warp_auto_awg_h1 = Some("0".to_string());
    assert!(validate_warp_auto_overrides(&awg20).is_err());
    awg20.warp_auto_awg_h1 = Some("100-200".to_string());
    assert!(validate_warp_auto_overrides(&awg20).is_ok());

    awg20.warp_auto_protocol = "awg31".to_string();
    assert!(validate_warp_auto_overrides(&awg20).is_err());
}

#[test]
fn persisted_scan_progress_tracks_live_and_cleans_stale() {
    let dir = crate::warp_auto::types::warp_auto_runtime_tmpfs_dir().unwrap();
    let live_path = dir.join("scan-progress-unit-live.json");
    let now = crate::store::unix_now_secs();
    std::fs::write(
        &live_path,
        serde_json::to_vec(&serde_json::json!({
            "pid": std::process::id(),
            "progress": {
                "running": true,
                "phase": "probing",
                "checked": 12,
                "total": 40,
                "found": 2,
                "started_unix": now,
                "cancel_requested": false
            }
        }))
        .unwrap(),
    )
    .unwrap();
    let live = read_persisted_scan_progress_at(&live_path);
    assert!(live.running);
    assert_eq!(live.phase, "probing");
    assert_eq!(live.checked, 12);
    assert_eq!(live.total, 40);
    assert_eq!(live.found, 2);
    assert!(!cleanup_if_stale_progress_file(&live_path));
    assert!(live_path.exists());
    let _ = std::fs::remove_file(&live_path);

    let stale_path = dir.join("scan-progress-unit-stale.json");
    std::fs::write(
        &stale_path,
        serde_json::to_vec(&serde_json::json!({
            "pid": std::process::id(),
            "progress": {
                "running": true,
                "phase": "probing",
                "checked": 5,
                "total": 20,
                "found": 0,
                "started_unix": now.saturating_sub(10_000),
                "cancel_requested": false
            }
        }))
        .unwrap(),
    )
    .unwrap();
    let stale = read_persisted_scan_progress_at(&stale_path);
    assert!(!stale.running);
    assert!(!stale_path.exists());
}

#[test]
fn cleanup_stale_warp_probe_artifacts_removes_orphan_dirs() {
    let dir = crate::warp_auto::types::warp_auto_runtime_tmpfs_dir().unwrap();
    let orphan_probe_dir = dir.join("tachyon_warp_probe_orphan_test_dir");
    std::fs::create_dir_all(&orphan_probe_dir).unwrap();
    std::fs::write(orphan_probe_dir.join("probe.json"), b"{}").unwrap();

    cleanup_stale_warp_probe_artifacts();

    assert!(
        !orphan_probe_dir.exists(),
        "stale tachyon_warp_probe_* directory must be cleaned up"
    );
}

#[test]
fn temp_probe_config_binds_tunnel_domain_resolver_on_probe_nodes() {
    let cfg = build_temp_probe_core_config_with_options(
        vec![json!({
            "type": "mixed",
            "tag": "in-wprobe-0",
            "listen": "127.0.0.1",
            "listen_port": 18080
        })],
        vec![json!({
            "type": "wireguard",
            "tag": "wprobe-0",
            "address": ["172.16.0.2/32"]
        })],
        vec![
            json!({
                "type": "masque",
                "tag": "wprobe-1",
                "server": "162.159.198.1",
                "server_port": 443
            }),
            json!({ "type": "direct", "tag": "direct" }),
        ],
        vec![
            json!({ "inbound": ["in-wprobe-0"], "outbound": "wprobe-0" }),
            json!({ "inbound": ["in-wprobe-1"], "outbound": "wprobe-1" }),
        ],
        &[
            ("in-wprobe-0".to_string(), "wprobe-0".to_string()),
            ("in-wprobe-1".to_string(), "wprobe-1".to_string()),
        ],
        19090,
        &ProbeCoreRouteSettings::default(),
    );
    assert_eq!(
        cfg["endpoints"][0]["domain_resolver"], "dns-wprobe-0",
        "probe wireguard endpoint must bind domain_resolver to its tunnel DNS so Clash /delay avoids WAN FakeIP"
    );
    assert_eq!(
        cfg["outbounds"][0]["domain_resolver"], "dns-wprobe-1",
        "probe masque outbound must bind domain_resolver to its tunnel DNS so Clash /delay avoids WAN FakeIP"
    );
    assert_eq!(
        crate::cli_forward_read_timeout_secs(Some("warp_auto_scan")),
        130
    );
}

#[test]
fn scan_timeout_preserves_verified_candidates_and_formats_app_reject_summary() {
    assert_eq!(DEFAULT_SCAN_DEADLINE_SECS, 180);

    // 1. Timeout with >= 1 verified candidate must continue reconciliation with a non-fatal note.
    let mut rejects = HashMap::new();
    rejects.insert("telegram (dc5_91_108_prefix_unreachable)".to_string(), 3);
    let keep = resolve_scan_abort_decision(
        Some("scan_timeout"),
        2,
        5,
        3,
        &rejects,
        DEFAULT_SCAN_DEADLINE_SECS,
    );
    match keep {
        ScanAbortDecision::Continue { non_fatal_note } => {
            let note = non_fatal_note.expect("timeout with partial verified slots must set note");
            assert!(note.contains("180s"));
            assert!(note.contains("2/5"));
        }
        ScanAbortDecision::Abort { error_message } => {
            panic!(
                "expected Continue on scan_timeout with verified slots, got Abort: {error_message}"
            );
        }
    }

    // 2. Timeout with 0 verified candidates and filtered_apps > 0 must include top service reasons.
    rejects.insert("youtube (traffic_budget_exceeded)".to_string(), 2);
    let abort_apps = resolve_scan_abort_decision(
        Some("scan_timeout"),
        0,
        5,
        5,
        &rejects,
        DEFAULT_SCAN_DEADLINE_SECS,
    );
    match abort_apps {
        ScanAbortDecision::Abort { error_message } => {
            assert!(error_message.contains("180s"));
            assert!(error_message.contains("отсеяно по сервисам 5"));
            assert!(error_message.contains("telegram (dc5_91_108_prefix_unreachable) x3"));
            assert!(error_message.contains("youtube (traffic_budget_exceeded) x2"));
        }
        ScanAbortDecision::Continue { .. } => {
            panic!("expected Abort on scan_timeout with 0 verified candidates");
        }
    }

    // 3. Explicit user cancellation must always abort even when some candidates were already verified.
    let cancelled = resolve_scan_abort_decision(
        Some("cancelled_by_user"),
        3,
        5,
        0,
        &rejects,
        DEFAULT_SCAN_DEADLINE_SECS,
    );
    assert!(matches!(cancelled, ScanAbortDecision::Abort { .. }));
}

#[test]
fn legacy_app_checks_reuse_service_discovery_outcome_without_duplicate_probes() {
    let mut evals = HashMap::new();
    evals.insert(
        "youtube".to_string(),
        ServiceEvalRecord {
            service_id: "youtube".to_string(),
            status: super::service_discovery::STATUS_VERIFIED.to_string(),
            ..Default::default()
        },
    );
    evals.insert(
        "telegram".to_string(),
        ServiceEvalRecord {
            service_id: "telegram".to_string(),
            status: super::service_discovery::STATUS_PARTIAL.to_string(),
            failure_reason: "dc5_91_108_prefix_unreachable".to_string(),
            ..Default::default()
        },
    );
    let outcome = super::service_discovery::ServiceBatchEvalOutcome {
        evaluations: evals,
        match_mode: "and".to_string(),
        and_matched: false,
        any_matched: true,
        probes_sent: 5,
        bytes_downloaded: 12_288,
    };

    // Already evaluated services must reuse svc_outcome and never trigger duplicate legacy probes.
    assert_eq!(
        reuse_service_eval_flag(Some(&outcome), "youtube"),
        Some(true)
    );
    assert!(!should_run_legacy_app_check(
        true,
        Some(&outcome),
        "youtube"
    ));

    assert_eq!(
        reuse_service_eval_flag(Some(&outcome), "telegram"),
        Some(false)
    );
    assert!(!should_run_legacy_app_check(
        true,
        Some(&outcome),
        "telegram"
    ));

    // Services absent from svc_outcome still allow legacy probe when enabled.
    assert_eq!(reuse_service_eval_flag(Some(&outcome), "discord"), None);
    assert!(should_run_legacy_app_check(true, Some(&outcome), "discord"));
    assert!(!should_run_legacy_app_check(
        false,
        Some(&outcome),
        "discord"
    ));
    assert!(should_run_legacy_app_check(true, None, "youtube"));
}

#[tokio::test]
async fn test_warp_auto_validation_ignores_unrelated_broken_subscription_node() {
    let mut store = RouterStoreData::empty_base();
    store.outbound_sources.push(OutboundSource {
        id: "src_sub".to_string(),
        enabled: true,
        source_type: "subscription".to_string(),
        ..Default::default()
    });
    let cfg = json!({
        "outbounds": [
            { "type": "direct", "tag": "direct" },
            { "type": "vless", "tag": "bad-sub-node", "server": "203.0.113.99", "server_port": 443 },
            { "type": "wireguard", "tag": "warp-slot-1" }
        ]
    });
    let mut target_tags = std::collections::HashSet::new();
    target_tags.insert("warp-slot-1".to_string());

    let res = check_warp_auto_candidate_quarantine_aware(
        &store,
        cfg.clone(),
        "warp_src",
        &target_tags,
        |candidate| async move {
            let has_bad = candidate["outbounds"]
                .as_array()
                .is_some_and(|arr| arr.iter().any(|o| o["tag"] == "bad-sub-node"));
            if has_bad {
                Err(
                    "outbounds[1] (tag=\"bad-sub-node\"): unsupported uTLS fingerprint \"unsafe\""
                        .to_string(),
                )
            } else {
                Ok(())
            }
        },
    )
    .await;
    assert!(
        res.is_ok(),
        "unrelated broken subscription node must not fail WARP Auto validation: {res:?}"
    );

    let res_target = check_warp_auto_candidate_quarantine_aware(
        &store,
        cfg,
        "warp_src",
        &target_tags,
        |_candidate| async move {
            Err("outbounds[2] (tag=\"warp-slot-1\"): invalid private_key".to_string())
        },
    )
    .await;
    assert!(
        res_target.is_err(),
        "broken WARP Auto slot outbound must still fail validation"
    );
}
