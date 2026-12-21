use super::cache::*;
use super::probes::*;
use super::profiles::*;
use super::*;
use crate::store::{RouterStoreData, RoutingSection};

#[test]
fn mtproto_intermediate_framing_and_res_pq_validation() {
    let nonce = [0x42u8; 16];
    let frame = build_mtproto_intermediate_req_pq(&nonce, 1_700_000_000);
    assert_eq!(frame.len(), 48);
    assert_eq!(&frame[..4], &[0xee, 0xee, 0xee, 0xee]);
    assert_eq!(
        u32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]),
        40
    );
    assert_eq!(&frame[28..32], &0xBE7E_8EF1u32.to_le_bytes());
    assert_eq!(&frame[32..48], &nonce);

    let mut payload = vec![0u8; 44];
    payload[16..20].copy_from_slice(&24u32.to_le_bytes());
    payload[20..24].copy_from_slice(&0x0516_2463u32.to_le_bytes());
    payload[24..40].copy_from_slice(&nonce);
    assert!(parse_mtproto_res_pq_payload(&payload, &nonce).is_ok());

    payload[24] ^= 0xff;
    assert!(parse_mtproto_res_pq_payload(&payload, &nonce).is_err());
}

#[test]
fn catalog_filters_regional_and_extracts_bounded_trs_safely() {
    let cat = json!({
        "lists": [
            {"id": "russia_inside", "group": "regional", "title": "Russia"},
            {"id": "ru-blocked", "group": "apps", "title": "RU"},
            {"id": "slack", "group": "apps", "title": "Slack"},
            {"id": "telegram", "group": "communication", "title": "Telegram"}
        ]
    });
    let parsed = parse_catalog_services_json(&cat.to_string());
    let ids: Vec<&str> = parsed
        .iter()
        .filter_map(|v| v.get("id").and_then(Value::as_str))
        .collect();
    assert!(!ids.contains(&"russia_inside"));
    assert!(!ids.contains(&"ru-blocked"));
    assert!(ids.contains(&"slack"));
    let slack = parsed.iter().find(|v| v["id"] == "slack").unwrap();
    assert_eq!(slack["tier"], TIER_GENERIC_TRS);
    assert_eq!(slack["confidence"], "limited_generic");

    let rules = json!({
        "rules": [{
            "domain": ["127.0.0.1", "localhost", "api.slack.com", "files.slack.com"],
            "domain_suffix": ["googletagmanager.com", "10.0.0.1"]
        }]
    });
    let prof = extract_bounded_trs_profile("slack", &rules.to_string()).unwrap();
    assert_eq!(prof.profile_tier, TIER_GENERIC_TRS);
    assert_eq!(prof.targets.len(), 2);
    assert!(
        prof.targets
            .iter()
            .all(|t| t.url_or_host.contains("slack.com"))
    );
}

#[test]
fn and_early_exit_marks_not_tested_and_budget_cap_marks_insufficient() {
    let p1 = curated_service_profile("telegram").unwrap();
    let p2 = curated_service_profile("discord").unwrap();
    let profiles = vec![p1.clone(), p2.clone()];

    let ev_fail = aggregate_service_eval(
        &p1,
        &[ServiceCheckRecord {
            check_id: "tg_dc1_mtproto".to_string(),
            ok: false,
            required: true,
            elapsed_ms: 4000,
            error: "timeout".to_string(),
            ..Default::default()
        }],
        1000,
        7, // Stage-3 baseline jitter
        0.0,
        false,
    );
    assert_eq!(ev_fail.status, STATUS_FAILED);
    assert_eq!(ev_fail.jitter_ms, 7);

    let mut evals = HashMap::new();
    evals.insert("telegram".to_string(), ev_fail);
    let out = finalize_and_or_any_outcome(OutcomeFinalizeParams {
        profiles: &profiles,
        evals: &mut evals,
        match_mode: "and",
        early_exited: true,
        early_reason: "skipped_after_telegram",
        now_unix: 1000,
        probes_sent: 1,
        bytes_downloaded: 128,
    });
    assert!(!out.and_matched);
    assert_eq!(out.evaluations["discord"].status, STATUS_NOT_TESTED);

    // Budget exhausted before any required check runs -> insufficient_data
    let ev_cap = aggregate_service_eval(&p2, &[], 1000, 5, 0.0, true);
    assert_eq!(ev_cap.status, STATUS_INSUFFICIENT);
    assert_eq!(ev_cap.failure_reason, "traffic_budget_exceeded");
}

#[test]
fn matrix_cache_invalidation_and_corrupt_recovery() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_sd_matrix_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("compatibility_matrix.json");
    std::fs::write(&path, b"{not_valid_json").unwrap();

    let mut mat = CompatibilityMatrix::load_or_empty(Some(path.clone()), 3600);
    assert!(mat.corrupt_recovered);
    let ph = CompatibilityMatrix::transport_params_hash("awg31", "", DEFAULT_AWG_I1);
    let ev = ServiceEvalRecord {
        service_id: "telegram".to_string(),
        status: STATUS_VERIFIED.to_string(),
        profile_version: "curated-tg-v2".to_string(),
        checked_unix: 1000,
        ..Default::default()
    };
    mat.record(
        "awg31",
        "188.114.96.1:2408",
        "FRA",
        "DE",
        "DE",
        "iphash111111",
        "isp1",
        "0.7.0",
        &ph,
        ev,
    );
    mat.save().unwrap();

    let reloaded = CompatibilityMatrix::load_or_empty(Some(path), 3600);
    fn mk<'a>(ctx: &'a str, cv: &'a str, h: &'a str, colo: &'a str) -> MatrixLookup<'a> {
        MatrixLookup {
            transport: "awg31",
            endpoint: "188.114.96.1:2408",
            service_id: "telegram",
            network_context: ctx,
            core_version: cv,
            params_hash: h,
            observed_colo: colo,
            observed_exit_country: "DE",
            observed_egress_ip_hash: "iphash111111",
        }
    }
    assert_eq!(
        reloaded.effective_status(&mk("isp1", "0.7.0", &ph, "FRA"), 1100),
        STATUS_VERIFIED
    );
    assert_eq!(
        reloaded.effective_status(&mk("isp1", "0.7.0", &ph, "FRA"), 5000),
        STATUS_STALE
    );
    assert_eq!(
        reloaded.effective_status(&mk("isp2", "0.7.0", &ph, "FRA"), 1100),
        STATUS_STALE
    );
    assert_eq!(
        reloaded.effective_status(&mk("isp1", "0.8.0", &ph, "FRA"), 1100),
        STATUS_STALE
    );
    assert_eq!(
        reloaded.effective_status(&mk("isp1", "0.7.0", "badhash", "FRA"), 1100),
        STATUS_STALE
    );
    assert_eq!(
        reloaded.effective_status(&mk("isp1", "0.7.0", &ph, "AMS"), 1100),
        STATUS_STALE
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn offline_catalog_and_safe_redacted_export_and_deploy_section_balancer() {
    let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
    let dir = std::env::temp_dir().join(format!(
        "tachyon_sd_api_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let store_path = dir.join("tachyon.json");
    let core = crate::core_mgr::CoreManager::new(AppState::load_or_create(&store_path).unwrap());

    let mut src = OutboundSource {
        id: "wa_sa".to_string(),
        enabled: true,
        name: "WARP Service".to_string(),
        source_type: "warp_auto".to_string(),
        warp_auto_protocol: "awg31".to_string(),
        warp_auto_services: vec!["telegram".to_string(), "discord".to_string()],
        warp_auto_match_mode: "and".to_string(),
        ..Default::default()
    };
    let now_u = crate::store::unix_now_secs();
    let mut slot_evals = HashMap::new();
    slot_evals.insert(
        "telegram".to_string(),
        ServiceEvalRecord {
            service_id: "telegram".to_string(),
            status: STATUS_VERIFIED.to_string(),
            checked_unix: now_u,
            ..Default::default()
        },
    );
    slot_evals.insert(
        "discord".to_string(),
        ServiceEvalRecord {
            service_id: "discord".to_string(),
            status: STATUS_VERIFIED.to_string(),
            checked_unix: now_u,
            ..Default::default()
        },
    );
    let mut slot = WarpSlotState {
        slot: 1,
        tag: "warp-auto-wa_sa-1".to_string(),
        protocol: "awg31".to_string(),
        endpoint: "188.114.96.1:2408".to_string(),
        host: "188.114.96.1".to_string(),
        port: 2408,
        colo: "FRA".to_string(),
        colo_country: "DE".to_string(),
        exit_country: "DE".to_string(),
        health: SlotHealthState::Healthy,
        service_evaluations: slot_evals,
        ..Default::default()
    };
    slot.account.wg_private_key = "SYNTH_SECRET_PRIV_DO_NOT_EXPORT".to_string();
    slot.account.masque_access_token = "SYNTH_SECRET_TOK_DO_NOT_EXPORT".to_string();
    src.cached_nodes = materialize_cached_nodes(std::slice::from_ref(&slot));

    {
        let mut d = RouterStoreData::default();
        d.settings.core_bin_path = dir
            .join("missing-tachyon-core")
            .to_string_lossy()
            .into_owned();
        d.settings.core_config_path = dir.join("core-config.json").to_string_lossy().into_owned();
        d.sections.push(RoutingSection {
            id: "sec1".to_string(),
            enabled: true,
            label: "Main".to_string(),
            section_include_outbounds: vec!["keep-me".to_string()],
            ..Default::default()
        });
        d.outbound_sources.push(src);
        *core.state.data.write().await = d;
    }
    let st_path = super::super::types::state_file_path(&data_dir_for_state(&core.state), "wa_sa");
    super::super::types::save_state_file(
        &st_path,
        &WarpAutoStateFile {
            source_id: "wa_sa".to_string(),
            slots: vec![slot],
            ..Default::default()
        },
    )
    .unwrap();

    // Offline catalog fallback returns curated profiles gracefully
    let cat = get_services_catalog_json(&core.state, false).await;
    assert_eq!(cat["ok"], true);
    assert!(cat["services"].as_array().unwrap().len() >= 5);

    // Export must never contain private keys or access tokens
    let exp = export_warp_auto_source(&core.state, "wa_sa").await.unwrap();
    let exp_raw = exp.to_string();
    assert!(!exp_raw.contains("SYNTH_SECRET_PRIV_DO_NOT_EXPORT"));
    assert!(!exp_raw.contains("SYNTH_SECRET_TOK_DO_NOT_EXPORT"));
    assert_eq!(exp["slots"][0]["endpoint"], "188.114.96.1:2408");

    // Deploy to balancer creates urltest balancer without mutating sec1
    let dep_bal = deploy_warp_auto_slots(&core, &json!({"source_id": "wa_sa", "mode": "balancer"}))
        .await
        .unwrap();
    assert_eq!(dep_bal["ok"], true);
    assert!(
        core.state
            .data
            .read()
            .await
            .balancers
            .iter()
            .any(|b| b.id == "bal_wa_wa_sa"
                && b.balancer_type == "urltest"
                && b.check_interval == 30
                && b.tolerance == 50)
    );

    // Deploy to sec1 merges WARP slot tags while preserving existing keep-me tag
    let dep_sec = deploy_warp_auto_slots(
        &core,
        &json!({"source_id": "wa_sa", "mode": "section", "target_id": "sec1"}),
    )
    .await
    .unwrap();
    assert_eq!(dep_sec["ok"], true);
    let d = core.state.data.read().await;
    let sec1 = d.sections.iter().find(|s| s.id == "sec1").unwrap();
    assert!(
        sec1.section_include_outbounds
            .contains(&"keep-me".to_string())
    );
    assert!(
        sec1.section_include_outbounds
            .contains(&"warp-auto-wa_sa-1".to_string())
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_parse_wss_upgrade_status_skips_connect_header() {
    assert_eq!(
        parse_wss_upgrade_status(b"HTTP/1.1 200 Connection established\r\n\r\n"),
        None
    );
    assert_eq!(
        parse_wss_upgrade_status(
            b"HTTP/1.1 200 Connection established\r\n\r\nHTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n"
        ),
        Some(101)
    );
    assert_eq!(
        parse_wss_upgrade_status(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\r\n"),
        Some(101)
    );
    assert_eq!(
        parse_wss_upgrade_status(
            b"HTTP/1.1 200 Connection established\r\n\r\nHTTP/1.1 403 Forbidden\r\n\r\n"
        ),
        Some(403)
    );
}

#[test]
fn test_differential_ttl_near_stale_and_matrix_cap() {
    assert_eq!(ttl_for_status(STATUS_VERIFIED), 3600);
    assert_eq!(ttl_for_status(STATUS_REACHABLE_GENERIC), 1800);
    assert_eq!(ttl_for_status(STATUS_PARTIAL), 900);
    assert_eq!(ttl_for_status(STATUS_FAILED), 300);
    assert_eq!(ttl_for_status(STATUS_INSUFFICIENT), 60);
    assert_eq!(ttl_for_status(STATUS_UNKNOWN), 60);
    assert_eq!(ttl_for_status(STATUS_NOT_TESTED), 0);

    let ev_ok = ServiceEvalRecord {
        service_id: "youtube".to_string(),
        status: STATUS_VERIFIED.to_string(),
        checked_unix: 1000,
        ..Default::default()
    };
    assert!(!is_near_stale(&ev_ok, 3000)); // age 2000 <= 2700
    assert!(is_near_stale(&ev_ok, 3800)); // age 2800 > 2700 && <= 3600
    assert!(!is_near_stale(&ev_ok, 4700)); // expired (age 3700 > 3600)

    let mut mat = CompatibilityMatrix::load_or_empty(None, MATRIX_TTL_SECS);
    let ph = CompatibilityMatrix::transport_params_hash_ext(
        "awg31",
        "sni.example",
        1280,
        "i1",
        "jc=16",
        "prefer_ipv4",
        "",
    );
    // Differential TTL: FAILED expires after 300s even though matrix max ttl is 3600s
    mat.record(
        "awg31",
        "188.114.96.1:2408",
        "FRA",
        "DE",
        "DE",
        "iphash111111",
        "ctx1",
        "0.7.0",
        &ph,
        ServiceEvalRecord {
            service_id: "discord".to_string(),
            status: STATUS_FAILED.to_string(),
            checked_unix: 1000,
            ..Default::default()
        },
    );
    let mk = MatrixLookup {
        transport: "awg31",
        endpoint: "188.114.96.1:2408",
        service_id: "discord",
        network_context: "ctx1",
        core_version: "0.7.0",
        params_hash: &ph,
        observed_colo: "FRA",
        observed_exit_country: "DE",
        observed_egress_ip_hash: "iphash111111",
    };
    assert_eq!(mat.effective_status(&mk, 1200), STATUS_FAILED);
    assert_eq!(mat.effective_status(&mk, 1301), STATUS_STALE);

    // Bounds to MAX_MATRIX_ENTRIES
    for i in 0..75 {
        mat.record(
            "masque",
            &format!("162.159.198.{}:443", i % 250),
            "AMS",
            "NL",
            "NL",
            "iphash222222",
            "ctx1",
            "0.7.0",
            &ph,
            ServiceEvalRecord {
                service_id: "telegram".to_string(),
                status: STATUS_VERIFIED.to_string(),
                checked_unix: 2000 + i64::from(i),
                ..Default::default()
            },
        );
    }
    assert!(mat.entries.len() <= MAX_MATRIX_ENTRIES);
}

#[test]
fn test_dynamic_recompute_all_9_transitions() {
    let now = 5000;
    let mk_ev = |id: &str, st: &str, ts: i64| ServiceEvalRecord {
        service_id: id.to_string(),
        status: st.to_string(),
        checked_unix: ts,
        ..Default::default()
    };
    let mut evals = HashMap::new();
    evals.insert(
        "telegram".to_string(),
        mk_ev("telegram", STATUS_VERIFIED, now - 10),
    );

    // 1: A -> [A, B] in AND
    let c1 = recompute_service_compatibility(
        &["telegram".to_string(), "discord".to_string()],
        "and",
        &evals,
        now,
    );
    assert!(!c1.matched);
    assert!(c1.partial);
    assert!(c1.has_untested);

    // 2: AND <-> ANY with failed B
    evals.insert(
        "discord".to_string(),
        mk_ev("discord", STATUS_FAILED, now - 10),
    );
    let c_and = recompute_service_compatibility(
        &["telegram".to_string(), "discord".to_string()],
        "and",
        &evals,
        now,
    );
    let c_any = recompute_service_compatibility(
        &["telegram".to_string(), "discord".to_string()],
        "any",
        &evals,
        now,
    );
    assert!(!c_and.matched);
    assert!(c_any.matched);

    // 3: [A, B] -> [A]
    let c3 = recompute_service_compatibility(&["telegram".to_string()], "and", &evals, now);
    assert!(c3.matched);

    // 4: [A, B] -> []
    let c4 = recompute_service_compatibility(&[], "and", &evals, now);
    assert!(c4.matched);

    // 5: [] -> [A] on empty evals
    let empty = HashMap::new();
    let c5 = recompute_service_compatibility(&["telegram".to_string()], "and", &empty, now);
    assert!(!c5.matched);
    assert!(c5.has_untested);

    // 6: STATUS_NOT_TESTED + finalize empty failure_reason
    let p_tg = curated_service_profile("telegram").unwrap();
    let p_dc = curated_service_profile("discord").unwrap();
    let mut fevals = HashMap::new();
    fevals.insert(
        "telegram".to_string(),
        mk_ev("telegram", STATUS_FAILED, now),
    );
    let fout = finalize_and_or_any_outcome(OutcomeFinalizeParams {
        profiles: &[p_tg, p_dc],
        evals: &mut fevals,
        match_mode: "and",
        early_exited: true,
        early_reason: "skipped_after_telegram",
        now_unix: now,
        probes_sent: 1,
        bytes_downloaded: 128,
    });
    assert_eq!(fout.evaluations["discord"].status, STATUS_NOT_TESTED);
    assert!(fout.evaluations["discord"].failure_reason.is_empty());

    // 7: Expired TTL -> stale
    let mut sevals = HashMap::new();
    sevals.insert(
        "telegram".to_string(),
        mk_ev("telegram", STATUS_VERIFIED, now - 4000),
    );
    let c7 = recompute_service_compatibility(&["telegram".to_string()], "and", &sevals, now);
    assert!(!c7.matched);
    assert!(c7.has_stale);

    // 8: partial / insufficient / unknown
    let mut pevals = HashMap::new();
    pevals.insert(
        "telegram".to_string(),
        mk_ev("telegram", STATUS_INSUFFICIENT, now - 10),
    );
    pevals.insert(
        "discord".to_string(),
        mk_ev("discord", STATUS_UNKNOWN, now - 10),
    );
    let c8 = recompute_service_compatibility(
        &["telegram".to_string(), "discord".to_string()],
        "any",
        &pevals,
        now,
    );
    assert!(!c8.matched);
    assert!(c8.partial);

    // 9: reachable_generic qualifies as passing
    let mut gevals = HashMap::new();
    gevals.insert(
        "twitch".to_string(),
        mk_ev("twitch", STATUS_REACHABLE_GENERIC, now - 10),
    );
    let c9 = recompute_service_compatibility(&["twitch".to_string()], "and", &gevals, now);
    assert!(c9.matched);
}

#[test]
fn test_semantic_probe_dedup_key_and_trs_cidr_no_403() {
    let t1 = https_target(
        "a",
        "https://example.com/",
        vec![200],
        "hello",
        10,
        true,
        false,
        1024,
    );
    let mut t2 = t1.clone();
    t2.check_id = "b".to_string();
    t2.required = false;
    assert_eq!(probe_dedup_key(&t1), probe_dedup_key(&t2));

    let t3 = https_target(
        "c",
        "https://example.com/",
        vec![401],
        "other",
        10,
        true,
        false,
        1024,
    );
    assert_ne!(probe_dedup_key(&t1), probe_dedup_key(&t3));

    let domain_rules = json!({ "rules": [{ "domain_suffix": ["slack.com"] }] }).to_string();
    let dprof = extract_bounded_trs_profile("slack", &domain_rules).unwrap();
    assert!(!dprof.targets[0].expected_codes.contains(&403));

    let ip_rules = json!({
        "rules": [{
            "ip_cidr": ["127.0.0.1/32", "10.0.0.0/24", "1.1.1.1/32", "8.8.8.0/24"]
        }]
    })
    .to_string();
    let iprof = extract_bounded_trs_profile("cf_ip", &ip_rules).unwrap();
    assert_eq!(iprof.targets[0].kind, ProbeKind::TcpConnect);
    assert_eq!(iprof.targets[0].url_or_host, "1.1.1.1");
    assert_eq!(iprof.targets[1].url_or_host, "8.8.8.1");
}

#[test]
fn test_rfc6455_discord_hello_frame_parser() {
    let hello_json = br#"{"t":null,"s":null,"op":10,"d":{"heartbeat_interval":41250}}"#;
    let mut raw = b"HTTP/1.1 200 Connection established\r\n\r\nHTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\r\n".to_vec();
    raw.push(0x81);
    raw.push(hello_json.len() as u8);
    raw.extend_from_slice(hello_json);
    assert_eq!(parse_discord_hello_frame(&raw), Some(41250));

    // Extended 126 payload (> 125 B)
    let mut long_json = format!(
        r#"{{"op":10,"d":{{"heartbeat_interval":45000,"pad":"{}"}}}}"#,
        "x".repeat(140)
    )
    .into_bytes();
    let mut raw126 = b"HTTP/1.1 101 Switching Protocols\r\n\r\n".to_vec();
    raw126.push(0x81);
    raw126.push(126);
    raw126.extend_from_slice(&(long_json.len() as u16).to_be_bytes());
    raw126.append(&mut long_json);
    assert_eq!(parse_discord_hello_frame(&raw126), Some(45000));

    // 101 without Hello op:10 -> None
    let bad_json = br#"{"op":0,"d":{}}"#;
    let mut bad_raw = b"HTTP/1.1 101 Switching Protocols\r\n\r\n".to_vec();
    bad_raw.push(0x81);
    bad_raw.push(bad_json.len() as u8);
    bad_raw.extend_from_slice(bad_json);
    assert_eq!(parse_discord_hello_frame(&bad_raw), None);

    // 101 without WS frame -> None
    assert_eq!(
        parse_discord_hello_frame(b"HTTP/1.1 101 Switching Protocols\r\n\r\n"),
        None
    );
}

#[test]
fn test_telegram_5dc_prefix_rule_and_youtube_scopes() {
    let tg = curated_service_profile("telegram").unwrap();
    let ok_chk = |id: &str| ServiceCheckRecord {
        check_id: id.to_string(),
        ok: true,
        required: true,
        elapsed_ms: 40,
        ..Default::default()
    };
    let fail_chk = |id: &str| ServiceCheckRecord {
        check_id: id.to_string(),
        ok: false,
        required: false,
        elapsed_ms: 40,
        error: "tcp_connect_failed:timeout".to_string(),
        ..Default::default()
    };

    // 3/5 DCs with DC5 91.108.* + web + api -> verified_profile
    let ev_tg_ok = aggregate_service_eval(
        &tg,
        &[
            ok_chk("tg_dc1_mtproto"),
            ok_chk("tg_dc2_mtproto"),
            ok_chk("tg_dc5_mtproto"),
            ok_chk("tg_web_https"),
            ok_chk("tg_api_bot"),
        ],
        1000,
        5,
        0.0,
        false,
    );
    assert_eq!(ev_tg_ok.status, STATUS_VERIFIED);
    assert_eq!(ev_tg_ok.verification_scope, "mtproto_multi_dc_and_https");

    // All 149.154.* DCs pass but DC5 91.108.* fails -> partial + dc5 tag
    let ev_no_dc5 = aggregate_service_eval(
        &tg,
        &[
            ok_chk("tg_dc1_mtproto"),
            ok_chk("tg_dc2_mtproto"),
            ok_chk("tg_dc3_mtproto"),
            ok_chk("tg_dc4_mtproto"),
            fail_chk("tg_dc5_mtproto"),
            ok_chk("tg_web_https"),
            ok_chk("tg_api_bot"),
        ],
        1000,
        5,
        0.0,
        false,
    );
    assert_eq!(ev_no_dc5.status, STATUS_PARTIAL);
    assert!(
        ev_no_dc5
            .failure_reason
            .contains("dc5_91_108_prefix_unreachable")
    );

    // YouTube scopes
    let yt = curated_service_profile("youtube").unwrap();
    let base_yt = vec![
        ok_chk("youtube_robots"),
        ok_chk("youtube_innertube_204"),
        ok_chk("googlevideo_mapping"),
    ];
    let ev_yt_std = aggregate_service_eval(&yt, &base_yt, 1000, 4, 0.0, false);
    assert_eq!(ev_yt_std.status, STATUS_VERIFIED);
    assert_eq!(ev_yt_std.verification_scope, "infra_and_cdn_only");

    let mut gated_yt = base_yt.clone();
    gated_yt.push(ServiceCheckRecord {
        check_id: "youtube_ios_media_range".to_string(),
        ok: false,
        error: "url_acquisition_bot_gated:LOGIN_REQUIRED".to_string(),
        ..Default::default()
    });
    let ev_yt_gated = aggregate_service_eval(&yt, &gated_yt, 1000, 4, 0.0, false);
    assert_eq!(ev_yt_gated.status, STATUS_VERIFIED);
    assert_eq!(ev_yt_gated.verification_scope, "url_acquisition_bot_gated");

    let mut media_yt = base_yt;
    media_yt.push(ok_chk("youtube_ios_media_range"));
    let ev_yt_media = aggregate_service_eval(&yt, &media_yt, 1000, 4, 0.0, false);
    assert_eq!(ev_yt_media.status, STATUS_VERIFIED);
    assert_eq!(ev_yt_media.verification_scope, "media_transfer_verified");

    let budget = ScanBudgetTracker::for_tier(ResourceTier::Low);
    assert_eq!(budget.remaining(), (96, 1536 * 1024));
    budget.record_app(96, 1024);
    assert!(budget.exceeded());
}

#[test]
fn test_probe_dedup_key_rfc3986_normalization() {
    let base = https_target(
        "a",
        "https://Example.COM:443/Foo/%7ebar?Case=1#frag",
        vec![200, 200, 204],
        "ok",
        10,
        true,
        false,
        1024,
    );
    let equiv = https_target(
        "b",
        "HTTPS://example.com/Foo/~bar?Case=1",
        vec![204, 200],
        "ok",
        10,
        false,
        false,
        1024,
    );
    assert_eq!(probe_dedup_key(&base), probe_dedup_key(&equiv));

    // Path and query case MUST remain distinct
    let diff_case = https_target(
        "c",
        "https://example.com/foo/~bar?case=1",
        vec![200, 204],
        "ok",
        10,
        true,
        false,
        1024,
    );
    assert_ne!(probe_dedup_key(&base), probe_dedup_key(&diff_case));

    // Reserved slash %2f normalizes to uppercase %2F and stays distinct from literal '/'
    let pct_slash_lower = https_target(
        "d",
        "https://example.com/api/v1%2fitem",
        vec![200],
        "",
        10,
        true,
        false,
        1024,
    );
    let pct_slash_upper = https_target(
        "e",
        "https://example.com/api/v1%2Fitem",
        vec![200],
        "",
        10,
        true,
        false,
        1024,
    );
    let literal_slash = https_target(
        "f",
        "https://example.com/api/v1/item",
        vec![200],
        "",
        10,
        true,
        false,
        1024,
    );
    assert_eq!(
        probe_dedup_key(&pct_slash_lower),
        probe_dedup_key(&pct_slash_upper)
    );
    assert_ne!(
        probe_dedup_key(&pct_slash_upper),
        probe_dedup_key(&literal_slash)
    );

    // IPv6 canonicalization and explicit non-default port preservation
    let mut ipv6_expanded = base.clone();
    ipv6_expanded.url_or_host =
        "https://[2001:4860:4860:0000:0000:0000:0000:8888]:443/Path".to_string();
    let mut ipv6_compact = base.clone();
    ipv6_compact.url_or_host = "HTTPS://[2001:4860:4860::8888]/Path".to_string();
    assert_eq!(
        probe_dedup_key(&ipv6_expanded),
        probe_dedup_key(&ipv6_compact)
    );

    let mut custom_port = ipv6_compact.clone();
    custom_port.url_or_host = "https://[2001:4860:4860::8888]:8443/Path".to_string();
    assert_ne!(
        probe_dedup_key(&ipv6_compact),
        probe_dedup_key(&custom_port)
    );
}

#[test]
fn test_matrix_invalidation_all_dimensions_and_no_secrets() {
    let dir = crate::warp_auto::types::create_private_temp_dir("wa-mat-hardening").unwrap();
    let path = dir.join("matrix.json");

    let s1 = GlobalSettings::default();
    let src = OutboundSource::default();
    let b1 = WarpAccountBundle {
        wg_device_id: "dev-aaa".to_string(),
        wg_private_key: "SUPER_SECRET_WG_PRIVKEY_NEVER_STORE".to_string(),
        masque_access_token: "SUPER_SECRET_MASQUE_TOKEN_NEVER_STORE".to_string(),
        ..Default::default()
    };

    let ctx1 = compute_network_context_hash(&s1, &src, false, "wan:eth0", &b1);

    // DNS server / FakeIP / account / gateway changes must all invalidate fingerprint
    let mut s_dns = s1.clone();
    s_dns.dns_servers = vec!["1.1.1.1".to_string()];
    assert_ne!(
        ctx1.fingerprint,
        compute_network_context_hash(&s_dns, &src, false, "wan:eth0", &b1).fingerprint
    );

    let mut s_fakeip = s1.clone();
    s_fakeip.fakeip_inet4_range = "198.18.0.0/16".to_string();
    assert_ne!(
        ctx1.fingerprint,
        compute_network_context_hash(&s_fakeip, &src, false, "wan:eth0", &b1).fingerprint
    );

    let mut b2 = b1.clone();
    b2.wg_device_id = "dev-bbb".to_string();
    assert_ne!(
        ctx1.fingerprint,
        compute_network_context_hash(&s1, &src, false, "wan:eth0", &b2).fingerprint
    );
    assert_ne!(
        ctx1.fingerprint,
        compute_network_context_hash(&s1, &src, false, "wan:wg0", &b1).fingerprint
    );

    // Transport params hash sensitive to MTU, AWG fixed params, i1, SNI, tier
    let p_base = CompatibilityMatrix::transport_params_hash_ext(
        "awg31",
        "sni.example",
        WARP_AUTO_FIXED_MTU,
        DEFAULT_AWG_I1,
        WARP_AUTO_AWG31_FIXED_PARAMS,
        "prefer_ipv4",
        "v6=0|tier=standard",
    );
    assert_ne!(
        p_base,
        CompatibilityMatrix::transport_params_hash_ext(
            "awg31",
            "sni.example",
            1420,
            DEFAULT_AWG_I1,
            WARP_AUTO_AWG31_FIXED_PARAMS,
            "prefer_ipv4",
            "v6=0|tier=standard",
        )
    );
    assert_ne!(
        p_base,
        CompatibilityMatrix::transport_params_hash_ext(
            "awg31",
            "sni.example",
            WARP_AUTO_FIXED_MTU,
            DEFAULT_AWG_I1,
            WARP_AUTO_AWG31_FIXED_PARAMS,
            "prefer_ipv4",
            "v6=0|tier=high",
        )
    );

    let mut mat = CompatibilityMatrix::load_or_empty(Some(path.clone()), 3600);
    mat.record(
        "awg31",
        "162.159.192.1:2408",
        "FRA",
        "DE",
        "DE",
        "hash_a1",
        &ctx1.fingerprint,
        "0.7.0",
        &p_base,
        ServiceEvalRecord {
            service_id: "youtube".to_string(),
            status: STATUS_VERIFIED.to_string(),
            profile_version: "curated-yt-v2".to_string(),
            checked_unix: 1000,
            ..Default::default()
        },
    );
    mat.save().unwrap();

    let disk_json = std::fs::read_to_string(&path).unwrap();
    assert!(!disk_json.contains("SUPER_SECRET_WG_PRIVKEY_NEVER_STORE"));
    assert!(!disk_json.contains("SUPER_SECRET_MASQUE_TOKEN_NEVER_STORE"));

    let reloaded = CompatibilityMatrix::load_or_empty(Some(path.clone()), 3600);
    let mk_q = |exit_cc: &'static str, iph: &'static str| MatrixLookup {
        transport: "awg31",
        endpoint: "162.159.192.1:2408",
        service_id: "youtube",
        network_context: &ctx1.fingerprint,
        core_version: "0.7.0",
        params_hash: &p_base,
        observed_colo: "FRA",
        observed_exit_country: exit_cc,
        observed_egress_ip_hash: iph,
    };
    assert_eq!(
        reloaded.effective_status(&mk_q("DE", "hash_a1"), 1100),
        STATUS_VERIFIED
    );
    // Egress exit country or egress IP rotation invalidates to stale
    assert_eq!(
        reloaded.effective_status(&mk_q("NL", "hash_a1"), 1100),
        STATUS_STALE
    );
    assert_eq!(
        reloaded.effective_status(&mk_q("DE", "hash_b2"), 1100),
        STATUS_STALE
    );
    // TRS profile version mismatch misses cache
    assert!(
        reloaded
            .get_fresh_eval(&mk_q("DE", "hash_a1"), "curated-yt-v3", 1100)
            .is_none()
    );

    #[cfg(unix)]
    {
        let link_path = dir.join("symlink_matrix.json");
        std::os::unix::fs::symlink(&path, &link_path).unwrap();
        let sym_load = CompatibilityMatrix::load_or_empty(Some(link_path.clone()), 3600);
        assert!(sym_load.corrupt_recovered);
        assert!(sym_load.entries.is_empty());
        let mut sym_save = CompatibilityMatrix::load_or_empty(None, 3600);
        sym_save.path = Some(link_path);
        assert!(sym_save.save().is_err());
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_scan_budget_tracker_concurrent_try_reserve_and_drop_release() {
    let tracker = std::sync::Arc::new(ScanBudgetTracker::new(6, 600));

    // Dropping an uncommitted reservation must release reserved bytes (while keeping probe slot safety)
    {
        let res = tracker.try_reserve(0, 300, 100).unwrap();
        assert_eq!(res.granted_bytes(), 300);
        assert_eq!(tracker.remaining(), (6, 300));
    }
    assert_eq!(tracker.remaining(), (6, 600));

    // Concurrent reservations must never exceed max_probes or max_app_bytes
    let success_probes = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut handles = Vec::new();
    for _ in 0..16 {
        let t = std::sync::Arc::clone(&tracker);
        let sp = std::sync::Arc::clone(&success_probes);
        handles.push(std::thread::spawn(move || {
            if let Some(res) = t.try_reserve(1, 200, 150) {
                sp.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let g = res.granted_bytes();
                res.commit(g.min(180));
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    // At 150-200 bytes/grant and max 600 bytes total, at most 4 reservations can succeed concurrently.
    let count = success_probes.load(std::sync::atomic::Ordering::SeqCst);
    assert!(
        (3..=4).contains(&count),
        "unexpected concurrent grant count: {count}"
    );
    let (_rem_p, rem_b) = tracker.remaining();
    assert!(rem_b <= 600);
}

#[test]
fn test_security_parsers_and_custom_profile_sanitization() {
    // MTProto: reject non-zero auth_key_id and malformed msg_len
    let nonce = [0x11u8; 16];
    let mut bad_auth = vec![0u8; 44];
    bad_auth[0] = 1;
    bad_auth[16..20].copy_from_slice(&24u32.to_le_bytes());
    bad_auth[20..24].copy_from_slice(&0x0516_2463u32.to_le_bytes());
    bad_auth[24..40].copy_from_slice(&nonce);
    assert!(parse_mtproto_res_pq_payload(&bad_auth, &nonce).is_err());

    let mut bad_len = vec![0u8; 44];
    bad_len[16..20].copy_from_slice(&200u32.to_le_bytes());
    bad_len[20..24].copy_from_slice(&0x0516_2463u32.to_le_bytes());
    bad_len[24..40].copy_from_slice(&nonce);
    assert!(parse_mtproto_res_pq_payload(&bad_len, &nonce).is_err());

    // RFC 6455: reject non-zero RSV bits and excessive length
    assert!(parse_rfc6455_first_frame_payload(&[0xC1, 0x02, b'o', b'k']).is_none());
    assert!(parse_rfc6455_first_frame_payload(&[0x81, 126, 0x20, 0x01]).is_none());

    // Googlevideo allowlist handles uppercase scheme and rejects domain suffix spoofing
    assert!(is_allowed_googlevideo_media_url(
        "HTTPS://rr1---sn-4g5e6nsz.googlevideo.com/videoplayback?itag=18"
    ));
    assert!(!is_allowed_googlevideo_media_url(
        "https://googlevideo.com.evil.example/videoplayback"
    ));

    // SOCKS5 target validator rejects private/metadata IPs
    assert!(validate_socks5_target("127.0.0.1", 443).is_err());
    assert!(validate_socks5_target("169.254.169.254", 80).is_err());
    assert!(validate_socks5_target("[::1]", 443).is_err());
    assert!(validate_socks5_target("metadata.goog", 80).is_err());
    assert!(validate_socks5_target("gateway.home.arpa", 443).is_err());
    assert!(validate_socks5_target("localhost.", 443).is_err());
    assert!(validate_socks5_target("intranet.localdomain", 443).is_err());
    assert!(validate_socks5_target("router", 443).is_err());
    assert!(validate_socks5_target("149.154.167.51", 443).is_ok());
    assert!(validate_socks5_target("discord.com", 443).is_ok());

    // Custom profile loader rejects symlinks and strips control chars / clamps title to 64 chars
    let dir = crate::warp_auto::types::create_private_temp_dir("wa-prof-sec").unwrap();
    let long_title = format!("My\x07Custom\n{}", "A".repeat(80));
    let prof_json = json!({
        "profiles": {
            "my_app": {
                "title": long_title,
                "urls": ["https://example.com/health"]
            }
        }
    });
    let real_file = dir.join("real_profiles.json");
    std::fs::write(&real_file, serde_json::to_vec(&prof_json).unwrap()).unwrap();
    let custom_file = dir.join("custom_profiles.json");

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&real_file, &custom_file).unwrap();
        assert!(load_custom_service_profile_from_file(&dir, "my_app").is_none());
        std::fs::remove_file(&custom_file).unwrap();
    }

    std::fs::rename(&real_file, &custom_file).unwrap();
    let loaded = load_custom_service_profile_from_file(&dir, "my_app").unwrap();
    assert!(!loaded.title.chars().any(|c| c.is_control()));
    assert!(loaded.title.chars().count() <= 64);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_low_ram_per_target_budget_cap_prevents_starvation() {
    let tier = ResourceTier::Low;
    let max_bytes = tier.max_bytes_per_candidate(); // 192 KiB (196_608)
    let mut total_bytes = 67 * 1024; // Typical Stage 1-3 usage (~67 KiB)
    let tracker = ScanBudgetTracker::for_tier(tier);

    let tg = curated_service_profile("telegram").unwrap();
    let tg_web = tg
        .targets
        .iter()
        .find(|t| t.check_id == "tg_web_https")
        .unwrap();
    assert!(tg_web.estimated_bytes <= 4_096);

    let services = ["discord", "telegram", "youtube"];
    for sid in services {
        let prof = curated_service_profile(sid).unwrap();
        let required_targets: Vec<&ServiceProbeTarget> =
            prof.targets.iter().filter(|t| t.required).collect();
        assert!(!required_targets.is_empty());
        for tgt in required_targets {
            let cand_rem = max_bytes.saturating_sub(total_bytes);
            let min_need = match tgt.kind {
                ProbeKind::MtprotoReqPq | ProbeKind::TcpConnect => {
                    tgt.estimated_bytes.clamp(64, 128)
                }
                _ => tgt.min_bytes.max(tgt.estimated_bytes.min(1024)),
            };
            assert!(
                cand_rem >= min_need,
                "candidate budget starved before {sid}/{} (rem={cand_rem}, min_need={min_need})",
                tgt.check_id
            );
            let want_bytes = cand_rem.min(tgt.estimated_bytes.max(min_need));
            let res = tracker
                .try_reserve(1, want_bytes, min_need)
                .expect("scan budget must grant per-target slice");
            assert!(res.granted_bytes() <= tgt.estimated_bytes.max(min_need));
            // Simulate full consumption up to granted_bytes
            let simulated = res.granted_bytes();
            res.commit(simulated);
            total_bytes += simulated;
        }
    }
    assert!(total_bytes <= max_bytes);
}

#[test]
fn test_parse_ip_addr_global_ipv4_changes_wan_fingerprint() {
    let sample = "\
2: eth0    inet 198.51.100.2/24 brd 198.51.100.255 scope global dynamic eth0\\       valid_lft 86390sec
2: eth0    inet 203.0.113.10/32 scope global eth0\\       valid_lft forever
2: eth0    inet 198.51.100.2/24 scope global eth0\\       valid_lft 86390sec
";
    let ips = parse_ip_addr_global_ipv4(sample);
    assert_eq!(
        ips,
        vec!["198.51.100.2/24".to_string(), "203.0.113.10/32".to_string()]
    );

    let fp_a = hash_wan_routes_and_addrs(&[(
        "eth0".to_string(),
        Some("192.168.1.1".to_string()),
        vec!["198.51.100.2/24".to_string()],
    )]);
    let fp_b = hash_wan_routes_and_addrs(&[(
        "eth0".to_string(),
        Some("192.168.1.1".to_string()),
        vec!["198.51.100.99/24".to_string()],
    )]);
    assert_ne!(fp_a, fp_b);
    assert_eq!(hash_wan_routes_and_addrs(&[]), "wan:unknown");
}

#[tokio::test]
async fn runtime_caches_never_write_under_data_dir_and_use_tmpfs_or_memory() {
    let fake_nand_dir = std::env::temp_dir().join(format!(
        "tachyon_sd_nand_zero_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&fake_nand_dir).unwrap();
    let fake_store_path = fake_nand_dir.join("tachyon.json");
    let app_state = AppState::load_or_create(&fake_store_path).unwrap();

    // Runtime cache paths must live in verified tmpfs runtime dir, never under persistent NAND data_dir.
    if let Some(mat_path) = runtime_matrix_cache_path() {
        assert!(!mat_path.starts_with(&fake_nand_dir));
    }
    if let Some(cat_path) = runtime_trs_catalog_cache_path() {
        assert!(!cat_path.starts_with(&fake_nand_dir));
    }
    if let Some(trs_dir) = runtime_trs_json_dir() {
        assert!(!trs_dir.starts_with(&fake_nand_dir));
    }

    // Remove the store file we created just to count any writes produced by service discovery helpers.
    let _ = std::fs::remove_file(&fake_store_path);
    assert_eq!(std::fs::read_dir(&fake_nand_dir).unwrap().count(), 0);

    // Offline catalog lookup + profile resolution must leave NAND data_dir untouched (0 files created).
    let _cat = get_services_catalog_json(&app_state, false).await;
    let prof = resolve_service_profile_with_context(&fake_nand_dir, None, "telegram", "").await;
    assert!(prof.is_some());
    assert_eq!(
        std::fs::read_dir(&fake_nand_dir).unwrap().count(),
        0,
        "runtime caches must NEVER write files under NAND data_dir"
    );

    // Verify CompatibilityMatrix supports in-memory-only mode (None path) and single-flush per scan.
    let mut mem_mat = CompatibilityMatrix::load_or_empty(None, 3600);
    mem_mat.record(
        "awg31",
        "188.114.96.1:2408",
        "FRA",
        "DE",
        "DE",
        "iph1",
        "ctx1",
        "0.7.0",
        "ph1",
        ServiceEvalRecord {
            service_id: "telegram".to_string(),
            status: STATUS_VERIFIED.to_string(),
            profile_version: "v1".to_string(),
            checked_unix: 1000,
            ..Default::default()
        },
    );
    mem_mat
        .save()
        .expect("in-memory matrix save must succeed with 0 disk I/O");

    // Batch/scan-level matrix flush creates file ONLY on explicit flush, not on per-candidate record.
    let batch_dir = super::super::types::create_private_temp_dir("wa-mat-once").unwrap();
    let batch_mat_path = batch_dir.join("compatibility_matrix.json");
    let shared = Arc::new(Mutex::new(CompatibilityMatrix::load_or_empty(
        Some(batch_mat_path.clone()),
        3600,
    )));
    {
        let mut guard = shared.lock().unwrap();
        for i in 1..=3 {
            guard.record(
                "awg31",
                &format!("188.114.96.{i}:2408"),
                "FRA",
                "DE",
                "DE",
                "iph1",
                "ctx1",
                "0.7.0",
                "ph1",
                ServiceEvalRecord {
                    service_id: "telegram".to_string(),
                    status: STATUS_VERIFIED.to_string(),
                    profile_version: "v1".to_string(),
                    checked_unix: 1000,
                    ..Default::default()
                },
            );
        }
    }
    assert!(
        !batch_mat_path.exists(),
        "recording per-candidate results must stay in RAM until scan flush"
    );
    flush_runtime_compatibility_matrix(&shared, 1000);
    assert!(
        batch_mat_path.is_file(),
        "matrix flush must persist once per batch/scan"
    );
    let _ = std::fs::remove_dir_all(&batch_dir);
    let _ = std::fs::remove_dir_all(&fake_nand_dir);
}

#[test]
fn test_telegram_cannot_reach_verified_early_exit() {
    let mk = |id: &str, ok: bool| ServiceCheckRecord {
        check_id: id.to_string(),
        ok,
        ..Default::default()
    };

    // 1 or 2 DC1..DC4 failures can still recover via remaining DCs -> keep probing
    assert!(!telegram_cannot_reach_verified(&[
        mk("tg_dc1_mtproto", false),
        mk("tg_dc2_mtproto", false),
    ]));

    // 3 MTProto DC failures make >= 3/5 impossible -> early exit
    assert!(telegram_cannot_reach_verified(&[
        mk("tg_dc1_mtproto", false),
        mk("tg_dc2_mtproto", false),
        mk("tg_dc4_mtproto", false),
    ]));

    // Required DC5 (91.108.*), Web HTTPS, or Bot API failure rules out verified -> early exit
    assert!(telegram_cannot_reach_verified(&[
        mk("tg_dc1_mtproto", true),
        mk("tg_dc2_mtproto", true),
        mk("tg_dc4_mtproto", true),
        mk("tg_dc5_mtproto", false),
    ]));
    assert!(telegram_cannot_reach_verified(&[
        mk("tg_dc1_mtproto", true),
        mk("tg_dc2_mtproto", true),
        mk("tg_dc4_mtproto", true),
        mk("tg_web_https", false),
    ]));
    assert!(telegram_cannot_reach_verified(&[
        mk("tg_dc1_mtproto", true),
        mk("tg_dc2_mtproto", true),
        mk("tg_dc4_mtproto", true),
        mk("tg_api_bot", false),
    ]));
}

#[test]
fn test_low_tier_budget_survives_stage3_64k_across_five_candidates() {
    let tier = ResourceTier::Low;
    assert_eq!(tier.max_bytes_per_candidate(), 196_608);
    assert_eq!(tier.scan_budget_limits(), (96, 1536 * 1024));
    assert_eq!(ResourceTier::Standard.max_bytes_per_candidate(), 393_216);
    assert_eq!(
        ResourceTier::Standard.scan_budget_limits(),
        (240, 4 * 1024 * 1024)
    );

    let tracker = ScanBudgetTracker::for_tier(tier);
    let max_bytes = tier.max_bytes_per_candidate();
    let services = ["youtube", "discord", "telegram"];

    // 5 candidates each spending ~68 KiB in Stage 1-3 must not starve service probes.
    for cand_idx in 0..5 {
        let mut total_bytes = 68 * 1024;
        tracker.record_app(0, total_bytes);
        for sid in services {
            let prof = curated_service_profile(sid).unwrap();
            let mut ordered: Vec<&ServiceProbeTarget> =
                prof.targets.iter().filter(|t| t.required).collect();
            if sid == "telegram" {
                ordered.extend(prof.targets.iter().filter(|t| !t.required));
            }
            for tgt in ordered {
                let cand_rem = max_bytes.saturating_sub(total_bytes);
                let min_need = match tgt.kind {
                    ProbeKind::MtprotoReqPq | ProbeKind::TcpConnect => {
                        tgt.estimated_bytes.clamp(64, 128)
                    }
                    _ => tgt.min_bytes.max(tgt.estimated_bytes.min(1024)),
                };
                assert!(
                    cand_rem >= min_need,
                    "candidate #{cand_idx} starved on {sid}/{} (rem={cand_rem}, min_need={min_need})",
                    tgt.check_id
                );
                let want = cand_rem.min(tgt.estimated_bytes.max(min_need));
                let res = tracker.try_reserve(1, want, min_need).unwrap_or_else(|| {
                    panic!(
                        "scan budget starved on candidate #{cand_idx} {sid}/{} (remaining={:?})",
                        tgt.check_id,
                        tracker.remaining()
                    )
                });
                let used = (res.granted_bytes() / 2).max(min_need);
                res.commit(used);
                total_bytes += used;
            }
        }
        assert!(total_bytes <= max_bytes);
    }
}

#[tokio::test]
async fn test_run_service_targets_concurrent_respects_budget_dedup_and_early_stop() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    let targets = vec![
        https_target(
            "t1",
            "https://example.com/a",
            vec![200],
            "",
            10,
            true,
            false,
            2048,
        ),
        https_target(
            "t2",
            "https://example.com/b",
            vec![200],
            "",
            10,
            true,
            false,
            2048,
        ),
        // Duplicate of t1 (same normalized URL and rules): must reuse dedup without running a second probe.
        https_target(
            "t1_dup",
            "https://EXAMPLE.COM:443/a",
            vec![200],
            "",
            10,
            false,
            false,
            2048,
        ),
        https_target(
            "t3",
            "https://example.com/c",
            vec![200],
            "",
            10,
            false,
            false,
            2048,
        ),
    ];

    let tracker = ScanBudgetTracker::new(10, 64 * 1024);
    let mut dedup = HashMap::new();
    let mut total_bytes = 0usize;
    let in_flight = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let calls = Arc::new(AtomicUsize::new(0));

    let in_flight_c = Arc::clone(&in_flight);
    let peak_c = Arc::clone(&peak);
    let calls_c = Arc::clone(&calls);

    let res = run_service_targets_concurrent(
        "youtube",
        "and",
        &targets,
        2,
        64 * 1024,
        &mut total_bytes,
        &mut dedup,
        &tracker,
        None,
        Instant::now() + Duration::from_secs(5),
        move |tgt, _granted| {
            let in_flight_t = Arc::clone(&in_flight_c);
            let peak_t = Arc::clone(&peak_c);
            let calls_t = Arc::clone(&calls_c);
            async move {
                calls_t.fetch_add(1, Ordering::SeqCst);
                let cur = in_flight_t.fetch_add(1, Ordering::SeqCst) + 1;
                peak_t.fetch_max(cur, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(35)).await;
                in_flight_t.fetch_sub(1, Ordering::SeqCst);
                ServiceCheckRecord {
                    check_id: tgt.check_id,
                    ok: true,
                    required: tgt.required,
                    status_code: 200,
                    elapsed_ms: 35,
                    bytes_transferred: 512,
                    ..Default::default()
                }
            }
        },
    )
    .await;

    assert!(!res.aborted);
    assert!(!res.budget_exhausted);
    assert_eq!(res.checks.len(), 4);
    assert_eq!(res.probes_sent, 3);
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert_eq!(peak.load(Ordering::SeqCst), 2);
    assert_eq!(total_bytes, 3 * 512);
    assert_eq!(tracker.remaining(), (7, 64 * 1024 - 3 * 512));

    // Verify AND-mode early stop aborts remaining probes and releases uncommitted reservations.
    let early_targets = vec![
        https_target(
            "req_fail",
            "https://example.com/fail",
            vec![200],
            "",
            10,
            true,
            false,
            2048,
        ),
        https_target(
            "slow_other",
            "https://example.com/slow",
            vec![200],
            "",
            10,
            true,
            false,
            2048,
        ),
        https_target(
            "never_launched",
            "https://example.com/never",
            vec![200],
            "",
            10,
            false,
            false,
            2048,
        ),
    ];
    let tracker2 = ScanBudgetTracker::new(10, 16 * 1024);
    let mut dedup2 = HashMap::new();
    let mut total2 = 0usize;
    let launched2 = Arc::new(AtomicUsize::new(0));
    let launched2_c = Arc::clone(&launched2);
    let res2 = run_service_targets_concurrent(
        "youtube",
        "and",
        &early_targets,
        2,
        16 * 1024,
        &mut total2,
        &mut dedup2,
        &tracker2,
        None,
        Instant::now() + Duration::from_secs(5),
        move |tgt, _granted| {
            let l = Arc::clone(&launched2_c);
            async move {
                l.fetch_add(1, Ordering::SeqCst);
                if tgt.check_id == "req_fail" {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    ServiceCheckRecord {
                        check_id: tgt.check_id,
                        ok: false,
                        required: true,
                        bytes_transferred: 256,
                        error: "HTTP 403".to_string(),
                        ..Default::default()
                    }
                } else {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    ServiceCheckRecord {
                        check_id: tgt.check_id,
                        ok: true,
                        required: tgt.required,
                        bytes_transferred: 256,
                        ..Default::default()
                    }
                }
            }
        },
    )
    .await;

    assert!(!res2.aborted);
    assert_eq!(res2.probes_sent, 2);
    assert_eq!(launched2.load(Ordering::SeqCst), 2);
    assert_eq!(res2.checks.len(), 1);
    assert!(!res2.checks[0].ok);
    // Uncommitted reservation from aborted `slow_other` must be fully returned to ScanBudgetTracker.
    assert_eq!(tracker2.remaining(), (8, 16 * 1024 - 256));
}
