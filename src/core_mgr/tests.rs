use super::*;
use crate::store::ParsedProxyNode;

#[test]
fn test_subscription_info_uses_literal_provider_key() {
    let listing = json!({
        "providers": {
            "plain": {"subscriptionInfo": {"Upload": 1}},
            "a/b": {"subscriptionInfo": {"Upload": 2}},
            "a~1b": {"subscriptionInfo": {"Upload": 3}},
            "a": {"b": {"subscriptionInfo": {"Upload": 99}}},
            "no_info": {}
        }
    });
    for (id, upload) in [("plain", 1), ("a/b", 2), ("a~1b", 3)] {
        assert_eq!(
            subscription_info_for_source(&listing, id),
            Some(&json!({"Upload": upload}))
        );
    }
    assert!(subscription_info_for_source(&listing, "missing").is_none());
    assert!(subscription_info_for_source(&listing, "no_info").is_none());
    assert!(subscription_info_for_source(&json!({"providers": []}), "0").is_none());
}

#[tokio::test]
async fn refresh_subscription_source_parses_single_node_local_file() {
    let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
    let dir = std::env::temp_dir().join(format!(
        "tachyon_sub_local_file_{}_{}",
        std::process::id(),
        crate::crypto_gen::generate_hex(4)
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let sub_path = dir.join("one.txt");
    std::fs::write(
            &sub_path,
            "vless://11111111-1111-1111-1111-111111111111@198.51.100.1:443?security=reality&sni=example.com&fp=chrome&pbk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&sid=abcd&type=tcp&flow=xtls-rprx-vision#Denmark%20Node%201",
        )
        .expect("write subscription file");

    let store_path = dir.join("store.json");
    let state = AppState::load_or_create(&store_path).expect("load store");
    {
        let mut d = state.data.write().await;
        d.settings.core_config_path = dir.join("core-config.json").to_string_lossy().into_owned();
        d.settings.core_bin_path = dir.join("no-such-core").to_string_lossy().into_owned();
        d.outbound_sources.push(crate::store::OutboundSource {
            id: "sub_local_file".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            subscription_urls: vec![sub_path.to_string_lossy().into_owned()],
            ..Default::default()
        });
    }
    let core = CoreManager::new(Arc::clone(&state));
    boxed_fut(|| core.refresh_subscription_source("sub_local_file"))
        .await
        .expect("refresh");
    {
        let d = state.data.read().await;
        let src = d
            .outbound_sources
            .iter()
            .find(|s| s.id == "sub_local_file")
            .expect("source present");
        assert_eq!(
            src.cached_nodes.len(),
            0,
            "without tachyon-core binary there must be no local fallback"
        );
        assert!(
            src.sub_last_error.contains("tachyon-core"),
            "expected missing tachyon-core error, got {:?}",
            src.sub_last_error
        );
    }
    if let Some(core_bin) = CoreManager::find_test_core_bin() {
        state.data.write().await.settings.core_bin_path = core_bin;
        boxed_fut(|| core.refresh_subscription_source("sub_local_file"))
            .await
            .expect("refresh with tachyon-core");
        let d = state.data.read().await;
        let src = d
            .outbound_sources
            .iter()
            .find(|s| s.id == "sub_local_file")
            .expect("source present");
        assert_eq!(
            src.cached_nodes.len(),
            1,
            "single-node local subscription file must be cached, last_error={:?}",
            src.sub_last_error
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn subscription_due_respects_interval_and_empty_cache_retry() {
    let mut src = crate::store::OutboundSource {
        id: "sub_due".to_string(),
        enabled: true,
        source_type: "subscription".to_string(),
        subscription_urls: vec!["https://example.org/sub".to_string()],
        subscription_update_enabled: true,
        subscription_update_interval: "1h".to_string(),
        last_updated_unix: 1_000,
        ..Default::default()
    };
    // No cached nodes: the retry window is capped at 15 minutes.
    assert!(!subscription_source_is_due(&src, 0, 1_899));
    assert!(subscription_source_is_due(&src, 0, 1_900));

    src.cached_nodes.push(ParsedProxyNode {
        tag: "node".to_string(),
        ..Default::default()
    });
    assert!(!subscription_source_is_due(&src, 0, 4_599));
    assert!(subscription_source_is_due(&src, 0, 4_600));
    // A completed attempt brings the source back under the interval even
    // when the body did not change.
    assert!(!subscription_source_is_due(&src, 4_600, 4_601));

    src.subscription_update_enabled = false;
    assert!(!subscription_source_is_due(&src, 0, 100_000));
}

#[test]
fn test_subscription_source_is_due_skips_amnezia_premium() {
    let src = crate::store::OutboundSource {
        id: "amz_auto".to_string(),
        enabled: true,
        source_type: "amnezia_premium".to_string(),
        amnezia_premium_key: "vpn://example".to_string(),
        subscription_update_enabled: true,
        subscription_update_interval: "5m".to_string(),
        last_updated_unix: 0,
        ..Default::default()
    };
    assert!(!subscription_source_is_due(&src, 0, 100_000));
}

#[tokio::test]
async fn refresh_due_subscriptions_prunes_retired_attempts() {
    let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
    let dir = std::env::temp_dir().join(format!(
        "tachyon_subscription_retired_{}_{}",
        std::process::id(),
        crate::crypto_gen::generate_hex(4)
    ));
    let state = AppState::load_or_create(dir.join("store.json")).expect("load store");
    {
        let mut data = state.data.write().await;
        data.outbound_sources = vec![
            crate::store::OutboundSource {
                id: "disabled".into(),
                source_type: "subscription".into(),
                enabled: false,
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "converted".into(),
                source_type: "proxy_links".into(),
                ..Default::default()
            },
        ];
    }
    let core = CoreManager::new(Arc::clone(&state));
    {
        let mut attempts = core.sub_last_attempt.lock().await;
        attempts.insert("disabled".into(), 100);
        attempts.insert("converted".into(), 200);
        attempts.insert("deleted".into(), 300);
    }

    assert_eq!(core.refresh_due_subscriptions(None).await.unwrap(), 0);
    {
        let attempts = core.sub_last_attempt.lock().await;
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts.get("disabled"), Some(&100));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn subscription_refresh_snapshot_keeps_only_fetch_inputs_and_merge_dependencies() {
    let cached_node = ParsedProxyNode {
        tag: "cached-node".to_string(),
        ..Default::default()
    };
    let mut store = crate::store::RouterStoreData::default();
    store.settings.download_lists_via_proxy = true;
    store.settings.download_lists_via_proxy_section = "main".to_string();
    store.sections.push(crate::store::RoutingSection {
        id: "main".to_string(),
        enabled: true,
        mixed_proxy_enabled: true,
        mixed_proxy_port: 7890,
        ..Default::default()
    });
    store.outbound_sources = vec![
        crate::store::OutboundSource {
            id: "sub-main".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            merged_subscription_ids: vec!["dep-a".to_string()],
            subscription_update_interval: "6h".to_string(),
            subscription_update_jitter: "10%".to_string(),
            subscription_engine: "tachyon-core".to_string(),
            subscription_insecure: true,
            sub_title: "Subscription".to_string(),
            sub_support_url: "https://example.org/support".to_string(),
            sub_web_page_url: "https://example.org".to_string(),
            sub_announce: "Notice".to_string(),
            subscription_filter_include_keywords: vec!["keep".to_string()],
            subscription_filter_exclude_keywords: vec!["drop".to_string()],
            subscription_update_enabled: true,
            download_via_proxy_enabled: true,
            download_via_proxy_section: "main".to_string(),
            auto_user_agent: false,
            user_agent: "custom-agent".to_string(),
            auto_hwid: true,
            hwid: "test-hwid".to_string(),
            custom_device_headers: true,
            device_os: "linux".to_string(),
            ver_os: "1".to_string(),
            device_model: "router".to_string(),
            device_locale: "en".to_string(),
            app_version: "2".to_string(),
            accept_language: "en-US".to_string(),
            sub_preferred_user_agent: "preferred-agent".to_string(),
            sub_upload_bytes: 1,
            sub_download_bytes: 2,
            sub_total_bytes: 3,
            sub_expire_unix: 4,
            cached_nodes: vec![cached_node.clone()],
            ..Default::default()
        },
        crate::store::OutboundSource {
            id: "dep-a".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            merged_subscription_ids: vec!["dep-b".to_string()],
            cached_nodes: vec![cached_node.clone()],
            ..Default::default()
        },
        crate::store::OutboundSource {
            id: "dep-b".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            cached_nodes: vec![cached_node.clone()],
            ..Default::default()
        },
        crate::store::OutboundSource {
            id: "unrelated".to_string(),
            source_type: "proxy_links".to_string(),
            cached_nodes: vec![cached_node],
            ..Default::default()
        },
    ];

    let snapshot = build_subscription_refresh_snapshot(&store, "sub-main");
    assert_eq!(snapshot.sources.len(), 1);
    assert_eq!(snapshot.sources[0].id, "sub-main");
    assert!(snapshot.sources[0].cached_nodes.is_empty());
    assert!(subscription_request_unchanged(
        snapshot.sources[0].as_ref(),
        &store.outbound_sources[0]
    ));
    assert_eq!(snapshot.merged_sources.len(), 2);
    assert_eq!(snapshot.merged_sources["dep-a"].cached_nodes.len(), 1);
    assert_eq!(snapshot.merged_sources["dep-b"].cached_nodes.len(), 1);
    assert!(!snapshot.merged_sources.contains_key("unrelated"));
    assert_eq!(snapshot.section_proxy_ports.get("main"), Some(&7890));
    assert!(snapshot.download_lists_via_proxy);
    assert_eq!(snapshot.download_lists_via_proxy_section, "main");

    let mut edited = store.outbound_sources[0].clone();
    edited.user_agent = "changed-agent".to_string();
    assert!(!subscription_request_unchanged(
        snapshot.sources[0].as_ref(),
        &edited
    ));
}

#[test]
fn test_refresh_all_and_merged_sources_skip_disabled() {
    let mut store = crate::store::RouterStoreData::default();
    store.outbound_sources = vec![
        crate::store::OutboundSource {
            id: "sub-on".into(),
            enabled: true,
            source_type: "subscription".into(),
            merged_subscription_ids: vec!["dep-on".into(), "dep-off".into()],
            ..Default::default()
        },
        crate::store::OutboundSource {
            id: "sub-off".into(),
            enabled: false,
            source_type: "subscription".into(),
            ..Default::default()
        },
        crate::store::OutboundSource {
            id: "dep-on".into(),
            enabled: true,
            source_type: "subscription".into(),
            ..Default::default()
        },
        crate::store::OutboundSource {
            id: "dep-off".into(),
            enabled: false,
            source_type: "subscription".into(),
            ..Default::default()
        },
    ];
    let snap = build_subscription_refresh_snapshot(&store, "");
    let ids: Vec<&str> = snap.sources.iter().map(|s| s.id.as_str()).collect();
    assert!(ids.contains(&"sub-on"));
    assert!(ids.contains(&"dep-on"));
    assert!(!ids.contains(&"sub-off"));
    assert!(!ids.contains(&"dep-off"));
    assert!(snap.merged_sources.contains_key("dep-on"));
    assert!(!snap.merged_sources.contains_key("dep-off"));
}

#[tokio::test]
async fn refresh_due_subscriptions_skips_source_refreshed_while_waiting_for_lock() {
    let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
    let dir = std::env::temp_dir().join(format!(
        "tachyon_sub_due_lock_{}_{}",
        std::process::id(),
        crate::crypto_gen::generate_hex(4)
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let sub_path = dir.join("one.txt");
    std::fs::write(
            &sub_path,
            "vless://11111111-1111-1111-1111-111111111111@198.51.100.1:443?security=reality&sni=example.com&fp=chrome&pbk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&sid=abcd&type=tcp&flow=xtls-rprx-vision#Denmark%20Node%201",
        )
        .expect("write subscription file");

    let store_path = dir.join("store.json");
    let state = AppState::load_or_create(&store_path).expect("load store");
    {
        let mut d = state.data.write().await;
        d.settings.core_config_path = dir.join("core-config.json").to_string_lossy().into_owned();
        d.settings.core_bin_path = dir.join("no-such-core").to_string_lossy().into_owned();
        d.outbound_sources.push(crate::store::OutboundSource {
            id: "sub_wait".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            subscription_urls: vec![sub_path.to_string_lossy().into_owned()],
            subscription_update_enabled: true,
            subscription_update_interval: "1h".to_string(),
            last_updated_unix: unix_now_secs().saturating_sub(7_200),
            cached_nodes: vec![ParsedProxyNode {
                tag: "cached".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        });
    }
    let core = CoreManager::new(Arc::clone(&state));

    let guard = core.sub_refresh_lock.lock().await;
    let task = tokio::spawn({
        let core = Arc::clone(&core);
        async move { core.refresh_due_subscriptions(None).await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    // Simulate a concurrent tick that finished its refresh while this one
    // was waiting for the lock.
    {
        let mut d = state.data.write().await;
        if let Some(src) = d.outbound_sources.iter_mut().find(|s| s.id == "sub_wait") {
            src.last_updated_unix = unix_now_secs();
        }
    }
    drop(guard);

    let updated = task.await.expect("join").expect("refresh_due");
    assert_eq!(
        updated, 0,
        "a source refreshed while another tick waited for the lock must not be fetched twice"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_subscription_request_unchanged_rejects_source_edits() {
    let original = crate::store::OutboundSource {
        id: "fixture".into(),
        source_type: "subscription".into(),
        enabled: true,
        subscription_urls: vec!["https://example.invalid/a".into()],
        ..Default::default()
    };
    assert!(subscription_request_unchanged(&original, &original));

    let mut changed = original.clone();
    changed.subscription_urls = vec!["https://example.invalid/b".into()];
    assert!(!subscription_request_unchanged(&original, &changed));
    changed = original.clone();
    changed.hwid = "different".into();
    assert!(!subscription_request_unchanged(&original, &changed));
    changed = original.clone();
    changed.user_agent = "different".into();
    assert!(!subscription_request_unchanged(&original, &changed));
    changed = original.clone();
    changed.enabled = false;
    assert!(!subscription_request_unchanged(&original, &changed));
    changed = original.clone();
    changed.download_via_proxy_section = "other".into();
    assert!(!subscription_request_unchanged(&original, &changed));
    changed = original.clone();
    changed.subscription_insecure = true;
    assert!(!subscription_request_unchanged(&original, &changed));
    changed = original.clone();
    changed.device_model = "different".into();
    assert!(!subscription_request_unchanged(&original, &changed));
    changed = original.clone();
    changed.subscription_filter_exclude_keywords = vec!["other".into()];
    assert!(!subscription_request_unchanged(&original, &changed));
    changed = original.clone();
    changed.id = "other".into();
    assert!(!subscription_request_unchanged(&original, &changed));
    changed = original.clone();
    changed.source_type = "proxy_links".into();
    assert!(!subscription_request_unchanged(&original, &changed));
}

#[test]
fn test_subscription_request_unchanged_ignores_response_telemetry() {
    let original = crate::store::OutboundSource {
        id: "fixture".into(),
        source_type: "subscription".into(),
        ..Default::default()
    };
    let mut updated = original.clone();
    updated.sub_title = "new metadata".into();
    updated.sub_upload_bytes = 12;
    updated.sub_download_bytes = 34;
    updated.sub_last_error = "old error".into();
    updated.sub_guard_status = "kept_lkg_empty".into();
    updated.sub_guard_reason = "reason".into();
    updated.sub_impacted_sections = vec!["Main".into()];
    updated.last_updated_unix = 123;
    assert!(subscription_request_unchanged(&original, &updated));
}

#[test]
fn test_extract_semver_token_and_short_id_ignore() {
    assert_eq!(
        extract_semver_token("tachyon-core version v0.5.1\n").as_deref(),
        Some("0.5.1")
    );
    let mk = |sid: &str| ParsedProxyNode {
        tag: "de-1".to_string(),
        protocol: "vless".to_string(),
        server: "1.2.3.4".to_string(),
        server_port: 443,
        country: "DE".to_string(),
        raw_uri: String::new(),
        outbound_json: json!({
            "type": "vless",
            "server": "1.2.3.4",
            "server_port": 443,
            "tls": { "enabled": true, "reality": { "enabled": true, "short_id": sid } }
        }),
    };
    assert!(nodes_materially_equal(&[mk("abcd")], &[mk("ef01")]));
    let mut changed = mk("ef01");
    changed.server_port = 8443;
    assert!(!nodes_materially_equal(&[mk("abcd")], &[changed]));
}

#[derive(Default)]
struct MockClashState {
    up_total: PortableAtomicU64,
    down_total: PortableAtomicU64,
    conns_count: std::sync::atomic::AtomicUsize,
    conn_hits: std::sync::atomic::AtomicUsize,
    dev_hits: std::sync::atomic::AtomicUsize,
    put_hits: std::sync::atomic::AtomicUsize,
    put_in_flight: std::sync::atomic::AtomicUsize,
    put_max_in_flight: std::sync::atomic::AtomicUsize,
    put_delay: Duration,
}

async fn spawn_test_mock_clash_server(
    mock: Arc<MockClashState>,
) -> (u16, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock clash port");
    let port = listener.local_addr().unwrap().port();
    let handle = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let mock = Arc::clone(&mock);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = match sock.read(&mut buf).await {
                    Ok(n) if n > 0 => n,
                    _ => return,
                };
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("");
                let path = parts.next().unwrap_or("");

                if method == "PUT" && path.starts_with("/configs") {
                    let cur = mock
                        .put_in_flight
                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                        + 1;
                    mock.put_max_in_flight
                        .fetch_max(cur, std::sync::atomic::Ordering::SeqCst);
                    mock.put_hits
                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if !mock.put_delay.is_zero() {
                        tokio::time::sleep(mock.put_delay).await;
                    }
                    mock.put_in_flight
                        .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                    let _ = sock
                            .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                            .await;
                    return;
                }

                let body = if method == "GET" && path == "/connections" {
                    mock.conn_hits
                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let cnt = mock.conns_count.load(std::sync::atomic::Ordering::SeqCst);
                    let connections = vec![json!({"id": "c"}); cnt];
                    json!({
                        "uploadTotal": mock.up_total.load(std::sync::atomic::Ordering::SeqCst),
                        "downloadTotal": mock.down_total.load(std::sync::atomic::Ordering::SeqCst),
                        "connections": connections
                    })
                    .to_string()
                } else if method == "GET" && path == "/tachyon/devices" {
                    mock.dev_hits
                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    json!({
                        "devices": [{
                            "ip": "192.168.1.50",
                            "mac": "AA:BB:CC:DD:EE:01",
                            "hostname": "workstation",
                            "upload": 5000,
                            "download": 9000,
                            "upload_bps": 800,
                            "download_bps": 1600,
                            "connections": 2
                        }]
                    })
                    .to_string()
                } else {
                    "{}".to_string()
                };

                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });
    (port, handle)
}

fn spawn_dummy_long_process() -> Child {
    #[cfg(windows)]
    let mut cmd = {
        let mut c = Command::new("ping");
        c.args(["-n", "30", "127.0.0.1"]);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = Command::new("sleep");
        c.arg("30");
        c
    };
    cmd.stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("spawn dummy long-lived child")
}

#[tokio::test]
async fn test_telemetry_interval_uses_missed_tick_behavior_skip_and_rate_math() {
    let prod_iv = telemetry_poll_interval();
    assert_eq!(
        prod_iv.missed_tick_behavior(),
        tokio::time::MissedTickBehavior::Skip
    );

    let period = Duration::from_millis(80);
    let mut iv = telemetry_poll_interval_with(period);
    let t1 = iv.tick().await;
    // Miss >3 periods while busy: the late poll falls back to the missed
    // grid slot, and the next poll waits for a FUTURE boundary instead of
    // replaying the remaining missed slots (no catch-up burst).
    tokio::time::sleep(Duration::from_millis(260)).await;
    let t2 = iv.tick().await;
    assert_eq!(
        t2.duration_since(t1),
        period,
        "late poll must return exactly one missed slot"
    );
    let polled_at = tokio::time::Instant::now();
    let t3 = iv.tick().await;
    assert!(
        t3.duration_since(t2).as_millis() % period.as_millis() == 0,
        "ticks must stay on the grid"
    );
    assert!(
        t3 >= polled_at,
        "Skip must wait for a future boundary, not replay stale slots"
    );

    assert_eq!(compute_rate_bps(1000, 7000, Duration::from_secs(6)), 1000);
    assert_eq!(compute_rate_bps(1000, 500, Duration::from_secs(3)), 0);
    assert_eq!(compute_rate_bps(0, 3000, Duration::from_millis(10)), 0);
}

#[tokio::test]
async fn test_adaptive_telemetry_throttling_real_delta_and_state_cleanup() {
    let mock = Arc::new(MockClashState {
        up_total: PortableAtomicU64::new(10_000),
        down_total: PortableAtomicU64::new(20_000),
        conns_count: std::sync::atomic::AtomicUsize::new(3),
        ..Default::default()
    });
    let (port, srv_handle) = spawn_test_mock_clash_server(Arc::clone(&mock)).await;

    let dir = std::env::temp_dir().join(format!("tachyon_tele_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let cfg_file = dir.join("tele-core-cfg.json");
    let _ = std::fs::write(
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
    );
    let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
    {
        let mut d = state.data.write().await;
        d.settings.clash_api_addr = format!("127.0.0.1:{port}");
        d.settings.clash_api_secret.clear();
        d.settings.core_config_path = cfg_file.to_string_lossy().to_string();
        d.settings.proxy_mode = "socks".to_string();
        d.settings.enable_watchdog = false;
        d.settings.lite_mode = false;
    }

    let mgr = CoreManager::new(Arc::clone(&state));
    let child = spawn_dummy_long_process();
    let pid1 = child.id().expect("child pid");
    *mgr.proc.lock().await = Some((child, Instant::now()));

    // 1. UI idle (last_telemetry_access_ts == 0): must NOT poll `:9090`.
    mgr.poll_telemetry_and_reconcile_boxed(5).await;
    assert_eq!(mock.conn_hits.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(mock.dev_hits.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert!(state.live.read().await.core_running);

    // 2. UI active: tick 5 establishes baseline without division by hardcoded 3.
    state.touch_telemetry_access();
    mgr.poll_telemetry_and_reconcile_boxed(5).await;
    assert_eq!(mock.conn_hits.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(mock.dev_hits.load(std::sync::atomic::Ordering::SeqCst), 1);
    {
        let live = state.live.read().await;
        assert_eq!(live.total_up_bytes, 10_000);
        assert_eq!(live.total_down_bytes, 20_000);
        assert_eq!(live.total_up_bps, 0);
        assert_eq!(live.total_down_bps, 0);
        let dev = live
            .lan_devices
            .iter()
            .find(|d| d.ip == "192.168.1.50")
            .expect("mock lan device present");
        assert_eq!(dev.upload_bps, 800);
    }

    // Wait ~200ms real Instant delta -> bps (~10_000 / ~30_000 B/s) must reflect real elapsed time, NOT /3s (666 / 2000).
    tokio::time::sleep(Duration::from_millis(200)).await;
    mock.up_total
        .store(12_000, std::sync::atomic::Ordering::SeqCst);
    mock.down_total
        .store(26_000, std::sync::atomic::Ordering::SeqCst);
    mgr.poll_telemetry_and_reconcile_boxed(6).await;
    assert_eq!(mock.conn_hits.load(std::sync::atomic::Ordering::SeqCst), 2);
    {
        let live = state.live.read().await;
        assert_eq!(live.total_up_bytes, 12_000);
        assert_eq!(live.total_down_bytes, 26_000);
        assert!(
            live.total_up_bps >= 1_500 && live.total_up_bps <= 15_000,
            "expected real-delta up_bps (>=1500, !=666), got {}",
            live.total_up_bps
        );
        assert!(
            live.total_down_bps >= 4_500 && live.total_down_bps <= 45_000,
            "expected real-delta down_bps (>=4500, !=2000), got {}",
            live.total_down_bps
        );
    }

    // 3. UI transitions back to idle (>15s ago): zero fake instantaneous bps, preserve cumulative totals.
    state.last_telemetry_access_ts.store(
        crate::store::unix_now_u64().saturating_sub(30),
        std::sync::atomic::Ordering::Release,
    );
    mgr.poll_telemetry_and_reconcile_boxed(10).await;
    assert_eq!(mock.conn_hits.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert_eq!(mock.dev_hits.load(std::sync::atomic::Ordering::SeqCst), 1);
    {
        let live = state.live.read().await;
        assert!(live.core_running);
        assert_eq!(live.total_up_bytes, 12_000);
        assert_eq!(live.total_down_bytes, 26_000);
        assert_eq!(live.total_up_bps, 0);
        assert_eq!(live.total_down_bps, 0);
        let dev = live
            .lan_devices
            .iter()
            .find(|d| d.ip == "192.168.1.50")
            .expect("mock lan device preserved on idle");
        assert_eq!(dev.upload_bytes, 5_000);
        assert_eq!(dev.upload_bps, 0);
        assert_eq!(dev.download_bps, 0);
        let last_pt = live.throughput.last().expect("throughput point");
        assert_eq!((last_pt.tx_bps, last_pt.rx_bps), (0, 0));
    }

    // 4. Process PID change resets stale baseline instead of computing bogus diff.
    if let Some((mut old_child, _)) = mgr.proc.lock().await.take() {
        let _ = old_child.kill().await;
        let _ = old_child.wait().await;
    }
    let child2 = spawn_dummy_long_process();
    let pid2 = child2.id().expect("child2 pid");
    assert_ne!(pid1, pid2);
    *mgr.proc.lock().await = Some((child2, Instant::now()));
    state.touch_telemetry_access();
    mock.up_total
        .store(2_000, std::sync::atomic::Ordering::SeqCst);
    mock.down_total
        .store(4_000, std::sync::atomic::Ordering::SeqCst);
    mgr.poll_telemetry_and_reconcile_boxed(11).await;
    {
        let live = state.live.read().await;
        assert_eq!(live.core_pid, Some(pid2));
        assert_eq!(live.total_up_bytes, 2_000);
        assert_eq!(live.total_up_bps, 0);
    }

    // 5. Core stops/crashes -> all runtime counters & speeds cleared cleanly.
    if let Some((mut old_child, _)) = mgr.proc.lock().await.take() {
        let _ = old_child.kill().await;
        let _ = old_child.wait().await;
    }
    mgr.poll_telemetry_and_reconcile_boxed(12).await;
    {
        let live = state.live.read().await;
        assert!(!live.core_running);
        assert_eq!(live.core_pid, None);
        assert_eq!(live.total_up_bytes, 0);
        assert_eq!(live.total_down_bytes, 0);
        assert_eq!(live.total_up_bps, 0);
        assert_eq!(live.total_down_bps, 0);
        assert_eq!(live.active_connections, 0);
    }

    srv_handle.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_apply_or_reload_serialization_and_start_fallbacks_no_deadlock() {
    let mock = Arc::new(MockClashState {
        put_delay: Duration::from_millis(60),
        ..Default::default()
    });
    let (port, srv_handle) = spawn_test_mock_clash_server(Arc::clone(&mock)).await;

    let dir = std::env::temp_dir().join(format!("tachyon_reload_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
    {
        let mut d = state.data.write().await;
        d.settings.clash_api_addr = format!("127.0.0.1:{port}");
        d.settings.clash_api_secret.clear();
        d.settings.core_config_path = dir.join("core-cfg.json").to_string_lossy().to_string();
        d.settings.core_bin_path = dir
            .join("missing-tachyon-core")
            .to_string_lossy()
            .to_string();
        d.settings.proxy_mode = "socks".to_string();
        d.settings.enable_watchdog = false;
    }
    let mut dummy = spawn_dummy_long_process();
    let dummy_pid = dummy.id().expect("dummy pid");
    {
        let mut live = state.live.write().await;
        live.core_running = true;
        live.core_pid = Some(dummy_pid);
    }

    let mgr = CoreManager::new(Arc::clone(&state));

    // 1. Four concurrent apply_or_reload calls serialize strictly on reload_lock.
    let batch = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            Box::pin(mgr.apply_or_reload()),
            Box::pin(mgr.apply_or_reload()),
            Box::pin(mgr.apply_or_reload()),
            Box::pin(mgr.apply_or_reload()),
        )
    })
    .await
    .expect("concurrent apply_or_reload timed out");
    assert!(batch.0.is_ok() && batch.1.is_ok() && batch.2.is_ok() && batch.3.is_ok());
    assert_eq!(mock.put_hits.load(std::sync::atomic::Ordering::SeqCst), 4);
    assert_eq!(
        mock.put_max_in_flight
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );

    // 2. Fallback into start() when !core_running must drop reload_guard and avoid deadlock.
    {
        let mut live = state.live.write().await;
        live.core_running = false;
        live.core_pid = None;
    }
    let res_stopped = tokio::time::timeout(Duration::from_secs(3), Box::pin(mgr.apply_or_reload()))
        .await
        .expect("fallback !core_running deadlocked/timed out");
    assert!(res_stopped.is_err());

    // 3. Fallback into start() when PUT /configs fails must also drop reload_guard cleanly.
    srv_handle.abort();
    let closed_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind closed port");
    let closed_port = closed_listener.local_addr().unwrap().port();
    drop(closed_listener);
    state.data.write().await.settings.clash_api_addr = format!("127.0.0.1:{closed_port}");
    {
        let mut live = state.live.write().await;
        live.core_running = true;
        live.core_pid = Some(dummy_pid);
    }
    let res_put_fail = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            Box::pin(mgr.apply_or_reload()),
            Box::pin(mgr.apply_or_reload()),
        )
    })
    .await
    .expect("fallback on PUT error deadlocked/timed out");
    assert!(res_put_fail.0.is_err() && res_put_fail.1.is_err());

    let _ = dummy.kill().await;
    let _ = dummy.wait().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_external_command_timeout_and_kill_on_drop() {
    #[cfg(target_os = "linux")]
    {
        let pid_file =
            std::env::temp_dir().join(format!("tachyon_kill_drop_{}.pid", std::process::id()));
        let _ = std::fs::remove_file(&pid_file);
        let script = format!("echo $$ > '{}'; exec sleep 30", pid_file.display());
        let mut cmd = Command::new("sh");
        cmd.args(["-c", &script]);
        let started = Instant::now();
        let err =
            CoreManager::run_command_output_with_timeout(&mut cmd, Duration::from_millis(250))
                .await
                .expect_err("expected slow child to time out");
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(3));

        if let Ok(raw_pid) = std::fs::read_to_string(&pid_file)
            && let Ok(pid) = raw_pid.trim().parse::<u32>()
        {
            let mut exited = false;
            for _ in 0..20 {
                if !Path::new(&format!("/proc/{pid}")).exists() {
                    exited = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            assert!(exited, "child pid {pid} leaked after timeout/kill_on_drop");
        }
        let _ = std::fs::remove_file(&pid_file);
    }

    #[cfg(not(target_os = "linux"))]
    {
        let mut cmd = Command::new("ping");
        cmd.args(["-n", "30", "127.0.0.1"]);
        let started = Instant::now();
        let err =
            CoreManager::run_command_output_with_timeout(&mut cmd, Duration::from_millis(250))
                .await
                .expect_err("expected slow child to time out");
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(3));
    }
}

#[test]
fn test_subscription_target_resolution_dns_packet_and_interval_helpers() {
    assert_eq!(
        parse_http_url_host_port("https://sub.skytunnel.pw/bb6a9d37678a415a"),
        Some(("sub.skytunnel.pw".to_string(), 443))
    );
    assert_eq!(
        parse_http_url_host_port("http://[::1]:8080/sub"),
        Some(("::1".to_string(), 8080))
    );
    assert_eq!(
        normalize_bootstrap_dns_addr("udp://77.88.8.8"),
        Some("77.88.8.8:53".parse().unwrap())
    );

    let pkt = crate::diagnostics::build_dns_query_packet("sub.skytunnel.pw", 1)
        .expect("dns query packet");
    assert!(pkt.len() > 20);
    // Simulate FakeIP vs Real IP response rejection
    let mut fake_resp = pkt.clone();
    fake_resp[2] = 0x81;
    fake_resp[3] = 0x80;
    fake_resp[7] = 1; // 1 answer
    fake_resp.extend_from_slice(&[
        0xc0, 0x0c, // name ptr
        0x00, 0x01, // A
        0x00, 0x01, // IN
        0x00, 0x00, 0x00, 0x05, // TTL
        0x00, 0x04, // len 4
        198, 18, 0, 7, // FakeIP
    ]);
    let (is_fake, ip, rcode) =
        crate::diagnostics::parse_dns_fakeip_response(&fake_resp, "198.18.0.0/15", "fc00::/18");
    assert_eq!(rcode, 0);
    assert!(is_fake);
    assert_eq!(ip, "198.18.0.7");

    let mut store = crate::store::RouterStoreData::default();
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "sub_sky".to_string(),
        source_type: "subscription".to_string(),
        ..Default::default()
    });
    store.sections.clear();
    store.sections.push(crate::store::RoutingSection {
        id: "Main".to_string(),
        outbound_source_refs: vec!["sub_sky".to_string(), "src_two".to_string()],
        ..Default::default()
    });
    assert_eq!(
        resolve_subscription_target_ids(&store, "sub_sky"),
        Some(HashSet::from(["sub_sky".to_string()]))
    );
    assert_eq!(
        resolve_subscription_target_ids(&store, "Main"),
        Some(HashSet::from([
            "sub_sky".to_string(),
            "src_two".to_string()
        ]))
    );
    assert_eq!(resolve_subscription_target_ids(&store, ""), None);

    assert_eq!(parse_subscription_interval_secs("24h"), 86_400);
    assert_eq!(parse_subscription_interval_secs("30m"), 1_800);
    assert_eq!(parse_subscription_interval_secs("12"), 43_200);
}

#[tokio::test]
async fn test_manual_stop_persists_across_managers_and_blocks_watchdog_restart() {
    let dir = std::env::temp_dir().join(format!("tachyon_manual_stop_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let store_path = dir.join("store.json");

    let cli_state = AppState::load_or_create(store_path.clone()).expect("load cli state");
    {
        let mut d = cli_state.data.write().await;
        d.settings.enable_watchdog = true;
        d.settings.proxy_mode = "socks".to_string();
    }
    let cli_mgr = CoreManager::new(Arc::clone(&cli_state));

    // 1. CLI stop sets cross-process manual stop marker and pauses Watchdog.
    cli_mgr.stop().await.expect("cli stop succeeds");
    assert!(cli_mgr.is_manually_stopped());
    assert!(!cli_mgr.is_watchdog_effectively_running().await);

    // 2. Separate daemon CoreManager observes manual stop and MUST NOT auto-restart core on reconcile.
    let daemon_state = AppState::load_or_create(store_path.clone()).expect("load daemon state");
    {
        let mut d = daemon_state.data.write().await;
        d.settings.enable_watchdog = true;
        d.settings.proxy_mode = "socks".to_string();
        d.settings.core_bin_path = dir
            .join("missing-tachyon-core")
            .to_string_lossy()
            .to_string();
    }
    let daemon_mgr = CoreManager::new(Arc::clone(&daemon_state));
    assert!(daemon_mgr.is_manually_stopped());
    assert!(!daemon_mgr.is_watchdog_effectively_running().await);

    daemon_mgr.poll_telemetry_and_reconcile(1).await;
    {
        let live = daemon_state.live.read().await;
        assert!(!live.core_running);
        assert!(
            !live
                .events
                .iter()
                .any(|e| e.subsystem == "watchdog" && e.message.contains("restarting")),
            "watchdog must not attempt core restart after manual stop"
        );
    }

    // 3. Explicit start clears manual stop marker across processes and re-activates Watchdog.
    cli_mgr.set_manual_stop(false);
    assert!(!daemon_mgr.is_manually_stopped());
    assert!(daemon_mgr.is_watchdog_effectively_running().await);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_trs_magic_validation_reason_normalization_and_fakeip6_drift() {
    let reason = "config: route: max_idle_timeout: json: unknown field \"bad_key\"";
    assert_eq!(
        CoreManager::normalize_unknown_field_reason(reason),
        "config: route.max_idle_timeout: json: unknown field \"bad_key\""
    );

    let mut valid_trs = b"TSRS".to_vec();
    valid_trs.resize(32, 0x01);
    assert!(CoreManager::bytes_have_valid_trs_magic(&valid_trs));
    assert!(!CoreManager::bytes_have_valid_trs_magic(b"SRS\x02tiny"));
    assert!(!CoreManager::bytes_have_valid_trs_magic(b"TSRS"));

    let dir = std::env::temp_dir().join(format!("tachyon_fakeip6_drift_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create dir");
    let cfg_path = dir.join("config.json");

    let mut store = crate::store::RouterStoreData::default();
    store.settings.fakeip_enabled = true;
    let v6_on = crate::store::EffectiveIpv6State::Full;
    let v6_off = crate::store::EffectiveIpv6State::Disabled;

    std::fs::write(
            &cfg_path,
            r#"{"dns":{"servers":[{"type":"fakeip","tag":"dns-fakeip","inet4_range":"198.18.0.0/15"}]}}"#,
        )
        .unwrap();
    assert!(!CoreManager::core_config_ipv6_matches(
        &cfg_path, &store, v6_on
    ));
    assert!(CoreManager::core_config_ipv6_matches(
        &cfg_path, &store, v6_off
    ));

    std::fs::write(
            &cfg_path,
            r#"{"dns":{"servers":[{"type":"fakeip","tag":"dns-fakeip","inet4_range":"198.18.0.0/15","inet6_range":"fc00::/18"}]}}"#,
        )
        .unwrap();
    assert!(CoreManager::core_config_ipv6_matches(
        &cfg_path, &store, v6_on
    ));
    assert!(!CoreManager::core_config_ipv6_matches(
        &cfg_path, &store, v6_off
    ));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_subscription_zero_interval_loopback_filter_and_telemetry_diff() {
    // Zero / disabled intervals must fall back to 6h instead of clamping to 5m (300s).
    assert_eq!(parse_subscription_interval_secs("0"), 6 * 3600);
    assert_eq!(parse_subscription_interval_secs("0h"), 6 * 3600);
    assert_eq!(parse_subscription_interval_secs("0m"), 6 * 3600);
    assert_eq!(parse_subscription_interval_secs("off"), 6 * 3600);

    // User-defined interval must not be overwritten by core metadata update_interval_hours.
    let mut src = crate::store::OutboundSource {
        subscription_update_interval: "6h".to_string(),
        ..Default::default()
    };
    let meta_1h = crate::store::OutboundSource {
        subscription_update_interval: "1h".to_string(),
        ..Default::default()
    };
    merge_sub_source_metadata(&mut src, &meta_1h);
    assert_eq!(src.subscription_update_interval, "6h");
    src.subscription_update_interval.clear();
    let meta_4h = crate::store::OutboundSource {
        subscription_update_interval: "4h".to_string(),
        ..Default::default()
    };
    merge_sub_source_metadata(&mut src, &meta_4h);
    assert_eq!(src.subscription_update_interval, "4h");

    // Loopback/unspecified banner pseudo-nodes must be rejected by `is_usable_sub_node`.
    let make_vless = |tag: &str, server: &str, port: u16| crate::store::ParsedProxyNode {
        tag: tag.to_string(),
        protocol: "vless".to_string(),
        server: server.to_string(),
        server_port: port,
        country: config_gen::detect_country_code(tag),
        raw_uri: format!("vless://11111111-1111-4111-8111-111111111111@{server}:{port}"),
        outbound_json: json!({
            "type": "vless",
            "tag": tag,
            "server": server,
            "server_port": port,
            "uuid": "11111111-1111-4111-8111-111111111111"
        }),
    };
    let candidates = vec![
        make_vless("Remaining 15GB", "127.0.0.1", 443),
        make_vless("Expire 20d", "0.0.0.0", 80),
        make_vless("DE Frankfurt [15d | 10GB]", "198.51.100.10", 443),
        make_vless("FI Helsinki", "198.51.100.11", 443),
    ];
    let kept: Vec<_> = candidates
        .into_iter()
        .filter(config_gen::is_usable_sub_node)
        .collect();
    assert_eq!(kept.len(), 2);
    assert!(
        kept.iter()
            .all(|n| n.server != "127.0.0.1" && n.server != "0.0.0.0")
    );

    // Dynamic telemetry suffix changes or shuffled order must not trigger core hot-reload.
    let reordered = vec![
        make_vless("FI Helsinki", "198.51.100.11", 443),
        make_vless("DE Frankfurt [14d | 9.5GB]", "198.51.100.10", 443),
    ];
    assert!(nodes_materially_equal(&kept, &reordered));
}

#[cfg(feature = "config-history")]
#[tokio::test]
async fn test_auto_rollback_marks_failed_revision_and_restores_working_config() {
    #[inline(never)]
    fn clone_store_boxed(
        src: &crate::store::RouterStoreData,
    ) -> Box<crate::store::RouterStoreData> {
        Box::new(src.clone())
    }

    Box::pin(async move {
        let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
        let dir = std::env::temp_dir().join(format!("tachyon_auto_rb_{}", std::process::id()));
        let hist_dir = dir.join("history");
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
        let mgr = CoreManager::new(Arc::clone(&state));
        mgr.set_manual_stop(true);

        // Commit a working configuration (tun_mtu = 1420) and mark it working.
        let mut s1 = {
            let guard = state.data.read().await;
            clone_store_boxed(&guard)
        };
        s1.settings.tun_mtu = 1420;
        transaction::commit_transaction_boxed_in_history_dir(
            &state,
            s1,
            "save",
            Some(hist_dir.clone()),
        )
        .await
        .expect("commit s1");
        let rev1_id = state.live.read().await.active_revision_id.clone();
        assert!(!rev1_id.is_empty());
        crate::config_history::mark_revision_status_in(
            &hist_dir,
            Some(&rev1_id),
            "working",
            "Проверен",
        )
        .expect("mark rev1 working");

        // Commit a faulty configuration (tun_mtu = 1360) with distinct source to avoid 3s coalescing.
        let mut s2 = {
            let guard = state.data.read().await;
            clone_store_boxed(&guard)
        };
        s2.settings.tun_mtu = 1360;
        transaction::commit_transaction_boxed_in_history_dir(
            &state,
            s2,
            "rollback",
            Some(hist_dir.clone()),
        )
        .await
        .expect("commit s2");
        let rev2_id = state.live.read().await.active_revision_id.clone();
        assert_ne!(rev2_id, rev1_id);
        assert_eq!(state.data.read().await.settings.tun_mtu, 1360);

        let ok = mgr
            .auto_rollback_to_working_config("Сбой проверки конфига", Some(hist_dir.clone()))
            .await
            .expect("auto rollback succeeds");
        assert!(ok);
        assert_eq!(state.data.read().await.settings.tun_mtu, 1420);
        {
            let live = state.live.read().await;
            assert!(!live.lkg_observing);
            assert_eq!(live.last_auto_rollback_reason, "Сбой проверки конфига");
        }

        let list = crate::config_history::list_revisions_in(&hist_dir);
        let failed_rev = list.iter().find(|r| r.id == rev2_id).unwrap();
        assert_eq!(failed_rev.status, "failed");
        assert_eq!(failed_rev.status_reason, "Сбой проверки конфига");

        let rb_rev = list
            .iter()
            .find(|r| r.source == "auto_rollback")
            .expect("auto_rollback revision recorded");
        assert_eq!(rb_rev.status, "working");

        let _ = std::fs::remove_dir_all(&dir);
    })
    .await;
}

#[test]
fn test_core_subscription_custom_headers_and_remote_entry_classification() {
    let mut src = crate::store::OutboundSource {
        id: "sub_test".to_string(),
        source_type: "subscription".to_string(),
        auto_hwid: true,
        hwid: "custom-router-hwid-42".to_string(),
        ..Default::default()
    };
    // Default: no X-HWID or default device headers injected via -H (tachyon-core manages them natively).
    let headers = CoreManager::build_core_subscription_custom_headers(&src);
    assert!(
        headers.is_empty(),
        "expected no extra -H headers by default, got {headers:?}"
    );

    src.custom_device_headers = true;
    src.device_os = "CustomOS".to_string();
    src.accept_language = "en-US".to_string();
    let headers2 = CoreManager::build_core_subscription_custom_headers(&src);
    assert!(
        !headers2
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("x-hwid")),
        "x-hwid must only pass via --hwid, never -H"
    );
    assert!(
        headers2
            .iter()
            .any(|(k, v)| k == "x-device-os" && v == "CustomOS")
    );
    assert!(
        headers2
            .iter()
            .any(|(k, v)| k == "Accept-Language" && v == "en-US")
    );

    assert_eq!(CoreManager::normalize_subscription_user_agent("auto"), "");
    assert_eq!(
        CoreManager::normalize_subscription_user_agent("tachyon-core"),
        CoreManager::SUBSCRIPTION_UA_COMPAT_SINGBOX
    );
    assert_eq!(
        CoreManager::normalize_subscription_user_agent("tachyon-core/2.0"),
        CoreManager::SUBSCRIPTION_UA_COMPAT_SINGBOX
    );
    assert_eq!(
        CoreManager::normalize_subscription_user_agent("sing-box"),
        CoreManager::SUBSCRIPTION_UA_COMPAT_SINGBOX
    );
    assert_eq!(
        CoreManager::normalize_subscription_user_agent("happ"),
        "Happ/4.6.2"
    );
    assert_eq!(
        CoreManager::normalize_subscription_user_agent("v2rayng"),
        "v2rayNG/2.3.15"
    );
    assert_eq!(
        CoreManager::normalize_subscription_user_agent("v2raytun"),
        "v2RayTun/5.18.0"
    );
    assert_eq!(
        CoreManager::normalize_subscription_user_agent("incy"),
        "Incy/1.4.0"
    );
    assert_eq!(
        CoreManager::normalize_subscription_user_agent("nekobox"),
        "NekoBox/1.3.9"
    );
    assert_eq!(
        CoreManager::normalize_subscription_user_agent("karing"),
        "Karing/1.2.0"
    );
    assert_eq!(
        CoreManager::normalize_subscription_user_agent("husi"),
        "Husi/1.0.0"
    );
    assert_eq!(
        CoreManager::normalize_subscription_user_agent("v2RayTun/4.1.0"),
        "v2RayTun/4.1.0"
    );
    assert_eq!(
        CoreManager::normalize_subscription_user_agent("NekoBox/1.2.3"),
        "NekoBox/1.2.3"
    );
    assert!(CoreManager::is_remote_or_wrapper_sub_entry(
        "happ://add/https://example.com/sub"
    ));
    assert!(CoreManager::is_remote_or_wrapper_sub_entry(
        "https://sub.example.com/m | My Sub"
    ));
    assert!(!CoreManager::is_remote_or_wrapper_sub_entry(
        "vless://uuid@host:443#Node"
    ));
    assert_eq!(
        CoreManager::strip_sub_entry_label("https://sub.example.com/m | My Sub"),
        "https://sub.example.com/m"
    );
    assert!(is_terminal_subscription_fetch_error(
        "HTTP 403 (device limit reached)"
    ));
    assert!(is_terminal_subscription_fetch_error(
        "HTTP 429 Too Many Requests"
    ));
    assert!(!is_terminal_subscription_fetch_error("HTTP 404 Not Found"));

    let stub = crate::store::ParsedProxyNode {
        tag: "Stub".to_string(),
        protocol: "vless".to_string(),
        server: "super-auto.invalid".to_string(),
        server_port: 4659,
        ..Default::default()
    };
    let banner = crate::store::ParsedProxyNode {
        tag: "TrafficBanner".to_string(),
        protocol: "vless".to_string(),
        server: "127.0.0.1".to_string(),
        server_port: 443,
        ..Default::default()
    };
    let real = crate::store::ParsedProxyNode {
        tag: "RealNode".to_string(),
        protocol: "vless".to_string(),
        server: "real.example.org".to_string(),
        server_port: 443,
        ..Default::default()
    };
    assert!(!config_gen::is_usable_sub_node(&stub));
    assert!(!config_gen::is_usable_sub_node(&banner));
    assert!(config_gen::is_usable_sub_node(&real));
}

#[test]
fn test_custom_local_rulesets_validation_and_sanitize_preservation() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_custom_rs_test_{}",
        crypto_gen::generate_hex(4)
    ));
    std::fs::create_dir_all(&dir).unwrap();

    let valid_json_path = dir.join("media.json");
    std::fs::write(
        &valid_json_path,
        r#"{"version":3,"rules":[{"ip_cidr":["192.0.2.0/24"]}]}"#,
    )
    .unwrap();

    let custom_trs_path = dir.join("user-custom.trs");
    std::fs::write(&custom_trs_path, b"not-a-valid-trs-header").unwrap();

    let bad_json_path = dir.join("broken.json");
    std::fs::write(&bad_json_path, b"{not valid json").unwrap();

    let missing_path = dir.join("does-not-exist.json");

    let mut preserve_cfg = json!({
        "route": {
            "rule_set": [
                {
                    "tag": "custom-local-user-custom-1234567890ab",
                    "type": "local",
                    "format": "binary",
                    "path": custom_trs_path.to_string_lossy()
                },
                {
                    "tag": "custom-local-media-1234567890ab",
                    "type": "local",
                    "format": "source",
                    "path": valid_json_path.to_string_lossy()
                }
            ]
        }
    });
    CoreManager::sanitize_candidate_local_rulesets(&mut preserve_cfg);
    assert!(
        custom_trs_path.exists(),
        "custom .trs must never be removed"
    );
    assert_eq!(
        preserve_cfg["route"]["rule_set"][0]["path"],
        json!(custom_trs_path.to_string_lossy())
    );

    let ok_cfg = json!({
        "route": {
            "rule_set": [{
                "tag": "custom-local-media-1234567890ab",
                "type": "local",
                "format": "source",
                "path": valid_json_path.to_string_lossy()
            }]
        }
    });
    assert!(CoreManager::validate_custom_local_rulesets(&ok_cfg).is_ok());

    let missing_cfg = json!({
        "route": {
            "rule_set": [{
                "tag": "custom-local-missing-1234567890ab",
                "type": "local",
                "format": "source",
                "path": missing_path.to_string_lossy()
            }]
        }
    });
    assert!(CoreManager::validate_custom_local_rulesets(&missing_cfg).is_err());

    let broken_cfg = json!({
        "route": {
            "rule_set": [{
                "tag": "custom-local-broken-1234567890ab",
                "type": "local",
                "format": "source",
                "path": bad_json_path.to_string_lossy()
            }]
        }
    });
    assert!(CoreManager::validate_custom_local_rulesets(&broken_cfg).is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_quarantine_isolates_bad_outbound_and_keeps_siblings() {
    let mut store = crate::store::RouterStoreData::default();
    store.sections.push(crate::store::RoutingSection {
        id: "broken_sec".to_string(),
        label: "Broken".to_string(),
        enabled: true,
        ..Default::default()
    });
    store.sections.push(crate::store::RoutingSection {
        id: "good_sec".to_string(),
        label: "Healthy".to_string(),
        enabled: true,
        ..Default::default()
    });

    let initial_cfg = json!({
        "dns": {
            "servers": [
                { "type": "udp", "tag": "dns-bootstrap", "server": "77.88.8.8", "server_port": 53 },
                { "type": "udp", "tag": "dns-remote", "server": "1.1.1.1", "server_port": 53 }
            ],
            "final": "dns-remote"
        },
        "outbounds": [
            { "type": "direct", "tag": "direct" },
            { "type": "vless", "tag": "bad-leaf-1", "server": "bad.example", "server_port": 443 },
            { "type": "vless", "tag": "good-leaf-1", "server": "good.example", "server_port": 443 },
            { "type": "selector", "tag": "sec-broken_sec-out", "outbounds": ["bad-leaf-1"] },
            { "type": "selector", "tag": "sec-good_sec-out", "outbounds": ["good-leaf-1"] }
        ],
        "route": {
            "rules": [
                { "domain_suffix": ["broken.example"], "outbound": "sec-broken_sec-out" },
                { "domain_suffix": ["good.example"], "outbound": "sec-good_sec-out" }
            ],
            "final": "direct"
        }
    });

    let (prepared, errs) =
        CoreManager::quarantine_with_checker(&store, initial_cfg, BTreeMap::new(), |cfg| {
            let obs = cfg["outbounds"].as_array().unwrap();
            for (i, ob) in obs.iter().enumerate() {
                if ob["tag"].as_str() == Some("bad-leaf-1") {
                    return Err(format!("outbounds[{i}]: invalid vless uuid"));
                }
            }
            Ok(())
        });

    assert!(errs.contains_key("broken_sec"), "errs={errs:?}");
    assert!(!errs.contains_key("good_sec"), "errs={errs:?}");
    assert!(!errs.contains_key("_core_runtime"), "errs={errs:?}");
    let obs = prepared["outbounds"].as_array().unwrap();
    assert!(!obs.iter().any(|o| o["tag"] == "bad-leaf-1"));
    assert!(!obs.iter().any(|o| o["tag"] == "sec-broken_sec-out"));
    assert!(obs.iter().any(|o| o["tag"] == "sec-good_sec-out"));
    let rules = prepared["route"]["rules"].as_array().unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0]["outbound"], json!("sec-good_sec-out"));
}

#[test]
fn test_quarantine_falls_back_to_safe_dns_on_bad_dns() {
    let store = crate::store::RouterStoreData::default();
    let initial_cfg = json!({
        "dns": {
            "servers": [
                { "type": "https", "tag": "dns-remote", "server": "invalid host", "detour": "broken-sec" }
            ],
            "final": "dns-remote"
        },
        "outbounds": [
            { "type": "direct", "tag": "direct" },
            { "type": "block", "tag": "block" }
        ],
        "route": {
            "rules": [{ "inbound": ["dns-in"], "action": "hijack-dns" }],
            "final": "direct",
            "default_domain_resolver": "dns-remote"
        }
    });

    let (prepared, errs) =
        CoreManager::quarantine_with_checker(&store, initial_cfg, BTreeMap::new(), |cfg| {
            let first_tag = cfg["dns"]["servers"][0]["tag"].as_str().unwrap_or("");
            if first_tag == "dns-remote" {
                return Err("config: dns.servers[0]: missing host".to_string());
            }
            Ok(())
        });

    assert!(errs.contains_key("_dns"), "errs={errs:?}");
    assert!(!errs.contains_key("_core_runtime"), "errs={errs:?}");
    let servers = prepared["dns"]["servers"].as_array().unwrap();
    assert!(
        servers
            .iter()
            .any(|s| s["tag"] == "dns-bootstrap" && s["server"] == "77.88.8.8")
    );
    assert_eq!(
        prepared["route"]["default_domain_resolver"],
        json!("dns-remote")
    );
}

#[test]
fn test_quarantine_strips_unknown_fields_and_broken_custom_ruleset() {
    let dir = std::env::temp_dir().join(format!("tachyon_quarantine_rs_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bad_rs_path = dir.join("broken_custom.json");
    std::fs::write(&bad_rs_path, "{ not json").unwrap();

    let mut store = crate::store::RouterStoreData::default();
    store.sections.push(crate::store::RoutingSection {
        id: "media".to_string(),
        label: "Media".to_string(),
        enabled: true,
        ..Default::default()
    });

    let initial_cfg = json!({
        "outbounds": [
            { "type": "direct", "tag": "direct" },
            { "type": "vless", "tag": "node-1", "tcp_profile": "legacy_bad" },
            { "type": "selector", "tag": "sec-media-out", "outbounds": ["node-1"] }
        ],
        "route": {
            "rule_set": [{
                "tag": "custom-local-media-1",
                "type": "local",
                "format": "source",
                "path": bad_rs_path.to_string_lossy()
            }],
            "rules": [{
                "rule_set": ["custom-local-media-1"],
                "outbound": "sec-media-out"
            }]
        }
    });

    let (prepared, errs) =
        CoreManager::quarantine_with_checker(&store, initial_cfg, BTreeMap::new(), |cfg| {
            if cfg["outbounds"][1].get("tcp_profile").is_some() {
                return Err("outbounds[1]: json: unknown field \"tcp_profile\"".to_string());
            }
            Ok(())
        });

    assert!(
        prepared["outbounds"][1].get("tcp_profile").is_none(),
        "tcp_profile must be silently stripped"
    );
    assert!(
        errs.contains_key("media"),
        "broken custom local rule_set must be reported against referencing section: {errs:?}"
    );
    assert_eq!(prepared["route"]["rule_set"][0]["format"], json!("source"));
    let stub_path = prepared["route"]["rule_set"][0]["path"].as_str().unwrap();
    let stub_body = std::fs::read_to_string(stub_path).unwrap();
    assert!(stub_body.contains("\"rules\":[]"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_quarantine_falls_back_to_safe_minimal_on_irrecoverable_error() {
    let store = crate::store::RouterStoreData::default();
    let bad_cfg = json!({
        "dns": { "servers": [] },
        "inbounds": [{ "type": "tproxy", "tag": "tproxy-in", "listen": "::", "listen_port": 1602 }],
        "outbounds": [{ "type": "direct", "tag": "direct" }],
        "route": { "rules": [] }
    });

    let (prepared, errs) =
        CoreManager::quarantine_with_checker(&store, bad_cfg, BTreeMap::new(), |cfg| {
            if cfg["dns"]["servers"].as_array().unwrap().len() >= 2 {
                Ok(())
            } else {
                Err("fatal experimental error: corrupted store invariant".to_string())
            }
        });

    assert!(errs.contains_key("_core_runtime"), "errs={errs:?}");
    assert_eq!(prepared["route"]["final"], json!("direct"));
    assert_eq!(
        prepared["route"]["default_domain_resolver"],
        json!("dns-remote")
    );
    assert!(prepared["dns"]["servers"].as_array().unwrap().len() >= 3);
    assert!(prepared["experimental"]["clash_api"].is_object());
}

#[test]
fn test_quarantine_balancer_tag_resolves_parent_section_and_keeps_surviving_section_clean() {
    let mut store = crate::store::RouterStoreData::default();
    store.sections.push(crate::store::RoutingSection {
        id: "S_YT_copy".to_string(),
        label: "YouTube".to_string(),
        enabled: true,
        ..Default::default()
    });
    let initial_cfg = json!({
        "outbounds": [
            { "type": "direct", "tag": "direct" },
            { "type": "vless", "tag": "bad-node" },
            { "type": "vless", "tag": "good-node" },
            { "type": "urltest", "tag": "bal-S_YT_copy-Bl_VPN", "outbounds": ["bad-node", "good-node"] },
            { "type": "selector", "tag": "sel-S_YT_copy", "outbounds": ["bal-S_YT_copy-Bl_VPN", "good-node"] }
        ],
        "route": {
            "rules": [
                { "domain": ["youtube.com"], "outbound": "sel-S_YT_copy" }
            ],
            "final": "direct"
        }
    });

    let (prepared, errs) =
        CoreManager::quarantine_with_checker(&store, initial_cfg, BTreeMap::new(), |cfg| {
            let obs = cfg["outbounds"].as_array().unwrap();
            for (i, ob) in obs.iter().enumerate() {
                if ob["tag"].as_str() == Some("bad-node") {
                    return Err(format!(
                        "outbounds[{i}].transport.session_length: must be above 0"
                    ));
                }
            }
            Ok(())
        });

    assert!(
        errs.is_empty(),
        "surviving section with valid sibling node must not emit bogus quarantine error: {errs:?}"
    );
    let obs = prepared["outbounds"].as_array().unwrap();
    assert!(!obs.iter().any(|o| o["tag"] == "bad-node"));
    assert!(obs.iter().any(|o| o["tag"] == "bal-S_YT_copy-Bl_VPN"));
    assert!(obs.iter().any(|o| o["tag"] == "sel-S_YT_copy"));

    // When the section has no surviving nodes, attribution must use the real section ID & current label.
    let single_cfg = json!({
        "outbounds": [
            { "type": "direct", "tag": "direct" },
            { "type": "vless", "tag": "only-bad" },
            { "type": "urltest", "tag": "bal-S_YT_copy-Bl_VPN", "outbounds": ["only-bad"] }
        ],
        "route": {
            "rules": [{ "domain": ["youtube.com"], "outbound": "bal-S_YT_copy-Bl_VPN" }],
            "final": "direct"
        }
    });
    let (_, errs_dead) =
        CoreManager::quarantine_with_checker(&store, single_cfg, BTreeMap::new(), |cfg| {
            let obs = cfg["outbounds"].as_array().unwrap();
            for (i, ob) in obs.iter().enumerate() {
                if ob["tag"].as_str() == Some("only-bad") {
                    return Err(format!(
                        "initialize outbound[{i}] vless[only-bad]: unknown packet encoding: none"
                    ));
                }
            }
            Ok(())
        });
    assert!(
        errs_dead.contains_key("S_YT_copy"),
        "must attribute to section id S_YT_copy, not S_YT_copy-Bl_VPN: {errs_dead:?}"
    );
    assert!(
        errs_dead["S_YT_copy"].contains("Секция 'YouTube'")
            && !errs_dead["S_YT_copy"].contains("S_YT_copy-Bl_VPN"),
        "must display renamed section label cleanly: {:?}",
        errs_dead["S_YT_copy"]
    );
}

#[test]
fn test_section_errors_persistence_write_read_and_clear() {
    let dir = std::env::temp_dir().join(format!("tachyon_sec_err_persist_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let err_path = dir.join("section-errors.json");

    let mut map = BTreeMap::new();
    map.insert("_dns".to_string(), "DNS fallback active".to_string());
    map.insert("youtube".to_string(), "Bad key".to_string());
    CoreManager::write_section_errors_to(&err_path, &map);

    let loaded = CoreManager::read_section_errors_from(&err_path);
    assert_eq!(
        loaded.get("_dns").map(String::as_str),
        Some("DNS fallback active")
    );
    assert_eq!(loaded.get("youtube").map(String::as_str), Some("Bad key"));

    CoreManager::write_section_errors_to(&err_path, &BTreeMap::new());
    assert!(CoreManager::read_section_errors_from(&err_path).is_empty());
    assert!(!err_path.exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_resolve_subscription_target_ids_isolates_single_source_and_missing_sentinel() {
    let mut store = crate::store::RouterStoreData::default();
    store.outbound_sources = ["src_a", "src_b", "src_c"]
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
        ],
        ..Default::default()
    });

    let single = resolve_subscription_target_ids(&store, "src_b").expect("single target set");
    assert_eq!(single.len(), 1);
    assert!(single.contains("src_b"));
    assert!(!single.contains("src_a"));
    assert!(!single.contains("src_c"));

    let missing = resolve_subscription_target_ids(&store, "__missing_subscription_index__:99")
        .expect("missing sentinel must stay non-all");
    assert_eq!(missing.len(), 1);
    assert!(missing.contains("__missing_subscription_index__:99"));
    assert!(
        store
            .outbound_sources
            .iter()
            .all(|s| !missing.contains(&s.id))
    );
}

#[test]
fn test_should_tick_lkg_promotion_suppressed_by_safe_minimal_or_drift() {
    let mut live = crate::store::LiveTelemetry {
        lkg_observing: true,
        ..Default::default()
    };
    assert!(should_tick_lkg_promotion(&live, true, false));

    live.safe_minimal_active = true;
    assert!(!should_tick_lkg_promotion(&live, true, false));

    live.safe_minimal_active = false;
    live.config_drift = true;
    assert!(!should_tick_lkg_promotion(&live, true, false));
}

#[tokio::test]
async fn test_stop_for_shutdown_does_not_write_manual_stop_marker() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_shutdown_stop_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let state = crate::store::AppState::load_or_create(dir.join("tachyon-state.json")).unwrap();
    let core = CoreManager::new(Arc::clone(&state));
    let _ = std::fs::remove_file(core.manual_stop_marker_path());

    core.stop_for_shutdown().await.unwrap();
    assert!(!core.manual_stop_marker_path().exists());
    assert!(!core.is_manually_stopped());

    core.stop().await.unwrap();
    assert!(core.manual_stop_marker_path().exists());
    assert!(core.is_manually_stopped());

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_drain_core_log_stream_handles_invalid_utf8_and_long_lines() {
    use tokio::io::AsyncWriteExt as _;
    let dir = std::env::temp_dir().join(format!(
        "tachyon_log_drain_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let state = crate::store::AppState::load_or_create(dir.join("store.json")).unwrap();
    let (mut writer, reader) = tokio::io::duplex(64 * 1024);
    let st_clone = Arc::clone(&state);
    let task = tokio::spawn(CoreManager::drain_core_log_stream_to_file(
        reader, st_clone, None,
    ));

    writer.write_all(b"bad-utf8:\xff\xfe:ok\n").await.unwrap();
    let huge = vec![b'x'; 24 * 1024];
    writer.write_all(&huge).await.unwrap();
    writer.write_all(b"\nafter-huge\n").await.unwrap();
    drop(writer);
    task.await.unwrap();

    let logs = state.live.read().await.recent_logs.clone();
    assert!(
        logs.iter()
            .any(|l| l.contains("bad-utf8:") && l.contains(":ok"))
    );
    assert!(logs.iter().any(|l| l.ends_with("[truncated]")));
    assert!(logs.iter().any(|l| l.contains("after-huge")));
    assert!(!CoreManager::is_allowed_cache_path(Path::new(
        "/tmp/../etc/shadow"
    )));
    assert!(!CoreManager::is_allowed_cache_path(Path::new(
        "relative/cache.db"
    )));
    assert!(CoreManager::is_allowed_cache_path(Path::new(
        "/var/run/tachyon/cache.db"
    )));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_device_limit_zero_ip_stub_counted_as_degraded_and_hwid_strip_headers() {
    let zero_ip = crate::store::ParsedProxyNode {
        tag: "Лимит".to_string(),
        protocol: "vless".to_string(),
        server: "0.0.0.0".to_string(),
        server_port: 1,
        ..Default::default()
    };
    assert!(!config_gen::is_usable_sub_node(&zero_ip));

    let src = crate::store::OutboundSource {
        id: "sub_hwid".to_string(),
        source_type: "subscription".to_string(),
        auto_hwid: true,
        ..Default::default()
    };
    let custom_hdrs = CoreManager::build_core_subscription_custom_headers(&src);
    assert!(!custom_hdrs.iter().any(|(k, _)| {
        matches!(
            k.as_str(),
            "x-hwid" | "x-device-os" | "x-ver-os" | "x-device-model"
        )
    }));
}

#[test]
fn test_quarantine_skips_single_broken_node_and_preserves_multi_node_section() {
    let mut store = crate::store::RouterStoreData::default();
    store.sections.clear();
    store.sections.push(crate::store::RoutingSection {
        id: "Gneral".to_string(),
        label: "General".to_string(),
        enabled: true,
        ..Default::default()
    });

    let initial_cfg = json!({
        "dns": {
            "servers": [
                { "type": "udp", "tag": "dns-bootstrap", "server": "77.88.8.8", "server_port": 53 },
                { "type": "udp", "tag": "dns-remote", "server": "1.1.1.1", "server_port": 53 }
            ],
            "final": "dns-remote"
        },
        "outbounds": [
            { "type": "direct", "tag": "direct" },
            { "type": "vless", "tag": "PROM Good", "server": "198.51.100.1", "server_port": 443 },
            { "type": "vless", "tag": "PROM Bad", "server": "198.51.100.2", "server_port": 443 },
            {
                "type": "selector",
                "tag": "sel-Gneral",
                "default": "PROM Bad",
                "outbounds": ["PROM Bad", "PROM Good"]
            }
        ],
        "route": {
            "rules": [
                { "rule_set": ["trs-geoblock"], "outbound": "sel-Gneral" }
            ],
            "final": "direct"
        }
    });

    let (prepared, errs) =
        CoreManager::quarantine_with_checker(&store, initial_cfg, BTreeMap::new(), |cfg| {
            let obs = cfg["outbounds"].as_array().unwrap();
            for (i, ob) in obs.iter().enumerate() {
                if ob["tag"].as_str() == Some("PROM Bad") {
                    return Err(format!(
                        "check: initialize outbound[{i}] vless[PROM Bad]: invalid public_key"
                    ));
                }
            }
            Ok(())
        });

    assert!(
        !errs.contains_key("Gneral"),
        "working section must not be marked broken when only 1 leaf is skipped: {errs:?}"
    );
    let obs = prepared["outbounds"].as_array().unwrap();
    assert!(!obs.iter().any(|o| o["tag"] == "PROM Bad"));
    assert!(obs.iter().any(|o| o["tag"] == "PROM Good"));
    let sel = obs
        .iter()
        .find(|o| o["tag"] == "sel-Gneral")
        .expect("sel-Gneral must stay active");
    assert_eq!(sel["outbounds"], json!(["PROM Good"]));
    assert_eq!(sel["default"], json!("PROM Good"));
    assert_eq!(
        prepared["route"]["rules"][0]["outbound"],
        json!("sel-Gneral")
    );
}

#[test]
fn test_rotate_core_log_on_start_moves_previous_log_and_writes_header() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_core_log_rot_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let log_path = dir.join("tachyon-core.log");
    let prev_path = dir.join("tachyon-core.log.prev");
    std::fs::write(&log_path, "2026-11-22 stale entry\n").unwrap();

    let created = CoreManager::rotate_core_log_on_start(&dir);
    assert_eq!(created, log_path);
    assert!(prev_path.exists());
    assert_eq!(
        std::fs::read_to_string(&prev_path).unwrap(),
        "2026-11-22 stale entry\n"
    );
    let cur = std::fs::read_to_string(&log_path).unwrap();
    assert!(cur.contains("tachyon-core started"));
    assert!(!cur.contains("stale entry"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_service_autostart_enabled_for_openwrt_and_entware() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_autostart_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let rc_d = dir.join("rc.d");
    std::fs::create_dir_all(&rc_d).unwrap();
    let init_script = dir.join("S99tachyon");

    // OpenWrt: requires S*tachyon in rc.d
    assert!(!CoreManager::service_autostart_enabled_for(
        crate::platform::PlatformKind::OpenWrt,
        &init_script,
        &rc_d
    ));
    std::fs::write(rc_d.join("S99tachyon"), "#!/bin/sh\n").unwrap();
    assert!(CoreManager::service_autostart_enabled_for(
        crate::platform::PlatformKind::OpenWrt,
        &init_script,
        &rc_d
    ));

    // Entware: requires init_script file (and executable on Unix)
    assert!(!CoreManager::service_autostart_enabled_for(
        crate::platform::PlatformKind::KeeneticEntware,
        &init_script,
        &rc_d
    ));
    std::fs::write(&init_script, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&init_script, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!CoreManager::service_autostart_enabled_for(
            crate::platform::PlatformKind::KeeneticEntware,
            &init_script,
            &rc_d
        ));
        std::fs::set_permissions(&init_script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert!(CoreManager::service_autostart_enabled_for(
        crate::platform::PlatformKind::KeeneticEntware,
        &init_script,
        &rc_d
    ));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_effective_core_memory_limit_mb_issue_487() {
    assert_eq!(
        CoreManager::effective_core_memory_limit_mb(200, Some(128 * 1024)),
        200
    );
    assert_eq!(
        CoreManager::effective_core_memory_limit_mb(0, Some(64 * 1024)),
        64
    );
    assert_eq!(
        CoreManager::effective_core_memory_limit_mb(0, Some(128 * 1024)),
        64
    );
    assert_eq!(
        CoreManager::effective_core_memory_limit_mb(0, Some(256 * 1024)),
        128
    );
    assert_eq!(
        CoreManager::effective_core_memory_limit_mb(0, Some(319 * 1024)),
        159
    );
    assert_eq!(
        CoreManager::effective_core_memory_limit_mb(0, Some(485 * 1024)),
        135
    );
    assert_eq!(
        CoreManager::effective_core_memory_limit_mb(0, Some(512 * 1024)),
        143
    );
    assert_eq!(
        CoreManager::effective_core_memory_limit_mb(0, Some(1024 * 1024)),
        0
    );
    assert_eq!(CoreManager::effective_core_memory_limit_mb(0, None), 0);

    let mut cmd = tokio::process::Command::new("tachyon-core");
    CoreManager::configure_core_spawn_command(&mut cmd, true, 128);
    let envs: Vec<(String, Option<String>)> = cmd
        .as_std()
        .get_envs()
        .map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.map(|val| val.to_string_lossy().into_owned()),
            )
        })
        .collect();
    assert!(envs.contains(&("TACHYON_MEMLIMIT_MB".to_string(), Some("128".to_string()))));
    assert!(!envs.iter().any(|(k, _)| k == "GOMEMLIMIT"));
}

#[test]
fn test_clash_selector_candidates_skips_urltest_and_fallback_pr_510() {
    let proxies = json!({
        "proxies": {
            "sel-Main": { "type": "Selector", "all": ["bal-Main-auto", "NodeA"] },
            "bal-Main-auto": { "type": "URLTest", "all": ["NodeA", "NodeB"] },
            "Main": { "type": "Fallback", "all": ["NodeA", "NodeB"] }
        }
    });
    assert_eq!(
        CoreManager::clash_selector_candidates("Main", &["auto".to_string()], Some(&proxies)),
        vec!["sel-Main".to_string()]
    );
    assert_eq!(
        CoreManager::clash_selector_candidates("Main", &["auto".to_string()], None),
        vec![
            "sel-Main".to_string(),
            "Main".to_string(),
            "Main-out".to_string(),
        ]
    );

    let proxies_with_sel_bal = json!({
        "proxies": {
            "sel-Main": { "type": "Selector", "all": ["bal-Main-sel", "NodeA", "NodeB"] },
            "bal-Main-sel": { "type": "Selector", "all": ["NodeA", "NodeB"] }
        }
    });
    assert_eq!(
        CoreManager::clash_selector_candidates(
            "Main",
            &["sel".to_string()],
            Some(&proxies_with_sel_bal)
        ),
        vec!["sel-Main".to_string(), "bal-Main-sel".to_string()]
    );
}

#[test]
fn adopt_runtime_selector_state_takes_selection_from_core_runtime() {
    // External PUT /proxies/sel-* changed only the Core runtime; the store
    // still holds the old tag. Apply must adopt the runtime value instead
    // of regenerating the config with the stale one.
    let mut d = crate::store::RouterStoreData::default();
    d.sections.clear();
    d.sections.push(crate::store::RoutingSection {
        id: "Main".to_string(),
        enabled: true,
        active_selected_tag: "OldNode".to_string(),
        ..Default::default()
    });
    d.sections.push(crate::store::RoutingSection {
        id: "Off".to_string(),
        enabled: false,
        active_selected_tag: "KeepMe".to_string(),
        ..Default::default()
    });
    let proxies = json!({
        "proxies": {
            "sel-Main": { "type": "Selector", "now": "NewNode", "all": ["NewNode", "OldNode"] },
            "sel-Off": { "type": "Selector", "now": "OtherNode", "all": ["OtherNode"] }
        }
    });

    let changed = CoreManager::adopt_runtime_selector_state(&mut d, &proxies);
    assert_eq!(
        changed,
        vec![("Main".to_string(), "NewNode".to_string())],
        "enabled section must adopt the runtime selection"
    );
    assert_eq!(d.sections[0].active_selected_tag, "NewNode");
    assert_eq!(
        d.sections[1].active_selected_tag, "KeepMe",
        "disabled sections must not be touched"
    );

    // No divergence -> no changes, no writes.
    let again = CoreManager::adopt_runtime_selector_state(&mut d, &proxies);
    assert!(again.is_empty(), "idempotent sync must report no changes");

    // Non-selector groups and missing entries are ignored.
    let not_selector = json!({"proxies": {"Main": {"type": "Fallback", "now": "X"}}});
    let mut d2 = crate::store::RouterStoreData::default();
    d2.sections.clear();
    d2.sections.push(crate::store::RoutingSection {
        id: "Main".to_string(),
        enabled: true,
        active_selected_tag: "OldNode".to_string(),
        ..Default::default()
    });
    let unchanged = CoreManager::adopt_runtime_selector_state(&mut d2, &not_selector);
    assert!(unchanged.is_empty());
    assert_eq!(d2.sections[0].active_selected_tag, "OldNode");
}

#[test]
fn adopt_runtime_selector_state_ignores_stale_renamed_masque_tag() {
    const PRIV1: &str = "MHcCAQEEIOd1qcwKASKZvJb1uDMVnmaIysWqdGoALfrCSnbKcuDIoAoGCCqGSM49AwEHoUQDQgAE2GhRYmZqGqYy6FMv1Lm8GFLFFP3wiGLd81r8+JguIDITzOL293GUkdrLQdBAdu43GY89iH40I/Me72aCh8GKQw==";
    const PUB1: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE2GhRYmZqGqYy6FMv1Lm8GFLFFP3wiGLd81r8+JguIDITzOL293GUkdrLQdBAdu43GY89iH40I/Me72aCh8GKQw==";
    const PRIV2: &str = "MHcCAQEEIMNOrLCYlFD7TROC2drDrarmI6DnrLDCzqJJ7zYlIBGcoAoGCCqGSM49AwEHoUQDQgAEY2H4RoLQA0qtqxrrSYcx8OqFI6wpLm2ecrC/zRzftjh/tzMatJ3j8IcQ73OgGlz0/sxZIfAonBZ2FvKGDZwpxA==";
    const PUB2: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEY2H4RoLQA0qtqxrrSYcx8OqFI6wpLm2ecrC/zRzftjh/tzMatJ3j8IcQ73OgGlz0/sxZIfAonBZ2FvKGDZwpxA==";

    let mk_entry = |name: &str, ip: &str, priv_k: &str, pub_k: &str| {
        serde_json::json!({
            "name": name,
            "server": ip,
            "server_port": 4443,
            "profile": "cloudflare",
            "private_key": priv_k,
            "public_key": pub_k,
            "ip": "172.16.0.2/32",
            "mtu": 1280,
            "vhttp": "auto"
        })
        .to_string()
    };

    let mut d = crate::store::RouterStoreData::default();
    d.sections.clear();
    d.outbound_sources.push(crate::store::OutboundSource {
        id: "src_mq".to_string(),
        enabled: true,
        name: "MASQUE".to_string(),
        source_type: "masque".to_string(),
        masque_configs: vec![
            mk_entry("Edge-AMS-Renamed", "162.159.198.1", PRIV1, PUB1),
            mk_entry("warp-FRA", "162.159.198.2", PRIV2, PUB2),
        ],
        ..Default::default()
    });
    d.sections.push(crate::store::RoutingSection {
        id: "Main".to_string(),
        enabled: true,
        action: "proxy".to_string(),
        outbound_source_refs: vec!["src_mq".to_string()],
        active_selected_tag: "Edge-AMS-Renamed".to_string(),
        ..Default::default()
    });

    // Old running Core still reports the pre-rename tag "SingleScalar".
    let stale_proxies = json!({
        "proxies": {
            "sel-Main": {
                "type": "Selector",
                "now": "SingleScalar",
                "all": ["SingleScalar", "warp-FRA"]
            }
        }
    });
    let changed = CoreManager::adopt_runtime_selector_state(&mut d, &stale_proxies);
    assert!(
        changed.is_empty(),
        "stale pre-rename runtime tag must not overwrite renamed active_selected_tag"
    );
    assert_eq!(d.sections[0].active_selected_tag, "Edge-AMS-Renamed");

    // When runtime reports a tag that actually exists in the new selector, adopt it normally.
    let valid_proxies = json!({
        "proxies": {
            "sel-Main": {
                "type": "Selector",
                "now": "warp-FRA",
                "all": ["Edge-AMS-Renamed", "warp-FRA"]
            }
        }
    });
    let changed_valid = CoreManager::adopt_runtime_selector_state(&mut d, &valid_proxies);
    assert_eq!(
        changed_valid,
        vec![("Main".to_string(), "warp-FRA".to_string())]
    );
    assert_eq!(d.sections[0].active_selected_tag, "warp-FRA");
}

#[tokio::test]
async fn test_clash_request_raw_and_restore_saved_selectors_skip_unready_or_unchanged() {
    let _clash_guard = CoreManager::test_clash_cred_lock().lock().await;
    let mock = Arc::new(MockClashState::default());
    let (port, srv_handle) = spawn_test_mock_clash_server(Arc::clone(&mock)).await;

    let dir = std::env::temp_dir().join(format!(
        "tachyon_raw_sel_test_{}_{:08x}",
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
        d.sections[0].enabled = true;
        d.sections[0].active_selected_tag = "NodeA".to_string();
    }
    let mgr = CoreManager::new(Arc::clone(&state));
    let raw = mgr
        .clash_request_raw("GET", "/connections", None)
        .await
        .expect("clash_request_raw GET /connections");
    let parsed: Value = serde_json::from_str(&raw).expect("valid raw json");
    assert!(parsed.get("connections").is_some());

    // When Clash API is unreachable, restore_saved_selectors must abort instead of blasting PUTs.
    let closed_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind closed port");
    let closed_port = closed_listener.local_addr().unwrap().port();
    drop(closed_listener);
    let closed_cfg = dir.join("closed-cfg.json");
    std::fs::write(
        &closed_cfg,
        json!({
            "experimental": {
                "clash_api": {
                    "external_controller": format!("127.0.0.1:{closed_port}"),
                    "secret": ""
                }
            }
        })
        .to_string(),
    )
    .expect("write closed cfg");
    {
        let mut d = state.data.write().await;
        d.settings.clash_api_addr = format!("127.0.0.1:{closed_port}");
        d.settings.core_config_path = closed_cfg.to_string_lossy().to_string();
    }
    CoreManager::invalidate_clash_cred_cache();
    let snap = state.data.read().await.clone();
    let started = Instant::now();
    mgr.restore_saved_selectors(&snap).await;
    assert!(started.elapsed() < Duration::from_secs(3));

    // Startup IPv6 resync helper triggers only when effective state changed AND config does not match.
    assert!(!CoreManager::should_resync_startup_ipv6(
        crate::store::EffectiveIpv6State::TunnelOverV4,
        crate::store::EffectiveIpv6State::TunnelOverV4,
        false
    ));
    assert!(!CoreManager::should_resync_startup_ipv6(
        crate::store::EffectiveIpv6State::Disabled,
        crate::store::EffectiveIpv6State::Full,
        true
    ));
    assert!(CoreManager::should_resync_startup_ipv6(
        crate::store::EffectiveIpv6State::Disabled,
        crate::store::EffectiveIpv6State::Full,
        false
    ));

    srv_handle.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_net_stack_fingerprint_stable_across_non_net_changes_and_fast_kill() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_fp_kill_test_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
    let mgr = CoreManager::new(Arc::clone(&state));
    let d1 = state.data.read().await.clone();
    let mut d2 = d1.clone();
    d2.sections[0].active_selected_tag = "NodeX".to_string();
    assert_eq!(
        CoreManager::compute_net_stack_fingerprint(&d1, false, false),
        CoreManager::compute_net_stack_fingerprint(&d2, false, false),
    );
    d2.settings.tcp_bbr = !d1.settings.tcp_bbr;
    assert_ne!(
        CoreManager::compute_net_stack_fingerprint(&d1, false, false),
        CoreManager::compute_net_stack_fingerprint(&d2, false, false),
    );
    #[cfg(feature = "server-inbounds")]
    {
        let mut d3 = d1.clone();
        d3.servers.push(crate::store::InboundServer {
            id: "srv_fp".to_string(),
            enabled: true,
            protocol: "http".to_string(),
            listen_port: 8443,
            open_firewall_port: true,
            ..Default::default()
        });
        let fp_before = CoreManager::compute_net_stack_fingerprint(&d3, false, false);
        assert_ne!(
            fp_before,
            CoreManager::compute_net_stack_fingerprint(&d1, false, false)
        );
        d3.servers[0].listen_port = 9443;
        assert_ne!(
            fp_before,
            CoreManager::compute_net_stack_fingerprint(&d3, false, false)
        );
        d3.servers[0].open_firewall_port = false;
        assert_ne!(
            CoreManager::compute_net_stack_fingerprint(&d1, false, false),
            CoreManager::compute_net_stack_fingerprint(&d3, false, false)
        );
    }

    let child = spawn_dummy_long_process();
    *mgr.proc.lock().await = Some((child, Instant::now()));
    assert!(mgr.has_spawned_child().await);
    mgr.force_kill_spawned_child_fast().await;
    assert!(!mgr.has_spawned_child().await);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_resolve_warp_registration_transports_and_curl_args() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_warp_transports_test_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let cfg_path = dir.join("core-config.json");
    std::fs::write(
        &cfg_path,
        json!({
            "inbounds": [
                { "tag": "service-mixed-in", "listen_port": 4534 },
                { "tag": "warp-reg-in", "listen_port": 4536 }
            ]
        })
        .to_string(),
    )
    .expect("write cfg");

    let mut store = crate::store::RouterStoreData::default();
    store.sections.push(crate::store::RoutingSection {
        id: "sec_vpn".to_string(),
        enabled: true,
        label: "VPN".to_string(),
        action: "proxy".to_string(),
        mixed_proxy_enabled: true,
        mixed_proxy_port: 10808,
        ..Default::default()
    });
    store.sections.push(crate::store::RoutingSection {
        id: "sec_wg".to_string(),
        enabled: true,
        label: "WG".to_string(),
        action: "interface".to_string(),
        output_interface: "wg0".to_string(),
        mixed_proxy_enabled: true,
        mixed_proxy_port: 10809,
        ..Default::default()
    });

    // 1. Section with warp-reg-in and mixed_proxy_port
    store.settings.warp_proxy_section = "sec_vpn".to_string();
    let (try_direct, transports) = resolve_warp_registration_transports(&store, &cfg_path);
    assert!(!try_direct);
    assert_eq!(
        transports,
        vec![
            WarpRegTransport::Proxy("http://127.0.0.1:4536".to_string()),
            WarpRegTransport::Proxy("http://127.0.0.1:10808".to_string()),
        ]
    );

    // 2. Config without warp-reg-in uses section mixed_proxy_port + interface
    store.settings.warp_proxy_section = "sec_wg".to_string();
    let cfg_no_warp_in = dir.join("core-config-no-warp.json");
    std::fs::write(
        &cfg_no_warp_in,
        json!({
            "inbounds": [
                { "tag": "service-mixed-in", "listen_port": 4534 }
            ]
        })
        .to_string(),
    )
    .expect("write cfg2");
    let (try_direct2, transports2) = resolve_warp_registration_transports(&store, &cfg_no_warp_in);
    assert!(!try_direct2);
    assert_eq!(
        transports2,
        vec![
            WarpRegTransport::Proxy("http://127.0.0.1:10809".to_string()),
            WarpRegTransport::Interface("wg0".to_string()),
        ]
    );

    // 3. Explicit OS network interface (netif:awg0)
    store.settings.warp_proxy_section = "netif:awg0".to_string();
    let (try_direct3, transports3) = resolve_warp_registration_transports(&store, &cfg_no_warp_in);
    assert!(!try_direct3);
    assert_eq!(
        transports3,
        vec![WarpRegTransport::Interface("awg0".to_string())]
    );

    // 4. Empty setting -> direct core API + service-mixed-in + up to 2 section proxies + Direct
    store.settings.warp_proxy_section.clear();
    let (try_direct4, transports4) = resolve_warp_registration_transports(&store, &cfg_no_warp_in);
    assert!(try_direct4);
    assert_eq!(
        transports4,
        vec![
            WarpRegTransport::Proxy("http://127.0.0.1:4534".to_string()),
            WarpRegTransport::Proxy("http://127.0.0.1:10808".to_string()),
            WarpRegTransport::Proxy("http://127.0.0.1:10809".to_string()),
            WarpRegTransport::Direct,
        ]
    );

    // 5. Explicit direct
    store.settings.warp_proxy_section = "direct".to_string();
    let (try_direct5, transports5) = resolve_warp_registration_transports(&store, &cfg_no_warp_in);
    assert!(try_direct5);
    assert_eq!(transports5, vec![WarpRegTransport::Direct]);

    let proxy_args = build_warp_curl_args(
        "{}",
        "https://api.cloudflareclient.com/v0a5641/reg",
        &WarpRegTransport::Proxy("http://127.0.0.1:4536".to_string()),
    );
    assert!(
        proxy_args
            .windows(2)
            .any(|w| w == ["--proxy", "http://127.0.0.1:4536"])
    );
    assert_eq!(
        proxy_args.last().map(String::as_str),
        Some("https://api.cloudflareclient.com/v0a5641/reg")
    );

    let iface_args = build_warp_curl_args(
        "{}",
        "https://api.cloudflareclient.com/v0a2158/reg",
        &WarpRegTransport::Interface("wg0".to_string()),
    );
    assert!(iface_args.windows(2).any(|w| w == ["--interface", "wg0"]));

    let direct_args = build_warp_curl_args(
        "{}",
        "https://api.cloudflareclient.com/v0a2158/reg",
        &WarpRegTransport::Direct,
    );
    assert!(
        !direct_args
            .iter()
            .any(|a| a == "--proxy" || a == "--interface")
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_should_force_restart_after_hot_reload_on_stale_core_digest() {
    assert!(should_force_restart_after_hot_reload(
        "core-old",
        Some("core-old"),
        "desired-old",
        "desired-new",
    ));
    assert!(!should_force_restart_after_hot_reload(
        "core-old",
        Some("core-new"),
        "desired-old",
        "desired-new",
    ));
    assert!(!should_force_restart_after_hot_reload(
        "core-old",
        Some("core-old"),
        "desired-same",
        "desired-same",
    ));
    assert!(!should_force_restart_after_hot_reload(
        "core-old",
        None,
        "desired-old",
        "desired-new",
    ));
}

#[test]
fn test_parse_connections_summary_json_matches_value_dom_across_edge_cases() {
    let reference = |raw: &str| -> Result<(u64, u64, usize), ()> {
        let v: Value = serde_json::from_str(raw).map_err(|_| ())?;
        Ok((
            v.get("uploadTotal").and_then(Value::as_u64).unwrap_or(0),
            v.get("downloadTotal").and_then(Value::as_u64).unwrap_or(0),
            v.get("connections")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0),
        ))
    };

    let samples = [
        "",
        "{",
        "{\"uploadTotal\":12",
        "null",
        "[]",
        "\"str\"",
        "42",
        "{}",
        "{\"uploadTotal\":null,\"downloadTotal\":null,\"connections\":null}",
        "{\"uploadTotal\":\"bad\",\"downloadTotal\":true,\"connections\":123}",
        "{\"uploadTotal\":-5,\"downloadTotal\":12.5,\"connections\":{\"a\":1},\"extra\":[1,2]}",
        "{\"uploadTotal\":100,\"uploadTotal\":555,\"downloadTotal\":200,\"downloadTotal\":777,\"connections\":[{\"id\":\"1\"},{\"id\":\"2\"}]}",
        "{\"connections\":[{\"rule\":\"Кириллица 🛡️ \\\"quoted\\\" [brackets]\"}],\"downloadTotal\":999,\"uploadTotal\":111}",
    ];
    for raw in samples {
        let got = try_parse_connections_summary_json(raw).map_err(|_| ());
        let exp = reference(raw);
        assert_eq!(got, exp, "differential mismatch on input: {raw}");
        assert_eq!(
            parse_connections_summary_json(raw),
            exp.unwrap_or((0, 0, 0))
        );
    }

    // Large 1000-connection synthetic payload differential check
    let mut big =
        String::from("{\"uploadTotal\":123456789,\"downloadTotal\":987654321,\"connections\":[");
    for i in 0..1000 {
        if i > 0 {
            big.push(',');
        }
        big.push_str(&format!(
                "{{\"id\":\"c-{i}\",\"chains\":[\"sec_000\"],\"metadata\":{{\"host\":\"h-{i}.example\",\"port\":\"443\"}}}}"
            ));
    }
    big.push_str("]}");
    assert_eq!(
        try_parse_connections_summary_json(&big).expect("1000-conn parse"),
        reference(&big).expect("1000-conn reference")
    );
}

#[test]
fn test_malformed_connections_json_triggers_poll_err_and_preserves_totals_downstream() {
    let t0 = TokioInstant::now();
    let mut prev = None;
    let mut live = crate::store::LiveTelemetry::default();
    live.lan_devices.push(crate::sys_info::LanDevice {
        ip: "192.168.1.10".into(),
        upload_bps: 111,
        download_bps: 222,
        active_sessions: 3,
        ..Default::default()
    });

    let ok1 = CoreManager::build_connections_sample_from_raw(
        Ok("{\"uploadTotal\":1000,\"downloadTotal\":2000,\"connections\":[{\"id\":\"1\"}]}".into()),
        &mut prev,
        Some(42),
        t0,
    );
    CoreManager::apply_connections_sample(&mut live, ok1, false);
    assert_eq!(live.total_up_bytes, 1000);
    assert_eq!(live.total_down_bytes, 2000);
    assert_eq!(live.active_connections, 1);

    // Malformed or empty 200 OK body must produce PollErr, zero instantaneous bps, and retain
    // cumulative counters & prev_totals baseline for the next valid sample.
    for bad in ["", "{\"uploadTotal\":12"] {
        let err_sample = CoreManager::build_connections_sample_from_raw(
            Ok(bad.to_string()),
            &mut prev,
            Some(42),
            t0 + Duration::from_secs(1),
        );
        assert_eq!(err_sample, ConnectionsSample::PollErr);
        let pts = CoreManager::apply_connections_sample(&mut live, err_sample, false);
        assert_eq!(pts, (0, 0));
        assert_eq!(live.total_up_bytes, 1000);
        assert_eq!(live.total_down_bytes, 2000);
        assert_eq!(live.total_up_bps, 0);
        assert_eq!(live.total_down_bps, 0);
        assert_eq!(live.active_connections, 0);
        assert_eq!(live.lan_devices[0].upload_bps, 0);
        assert_eq!(live.lan_devices[0].download_bps, 0);
        assert_eq!(live.lan_devices[0].active_sessions, 3);
    }

    // Next valid sample resumes delta calculation from t0 baseline cleanly.
    let ok2 = CoreManager::build_connections_sample_from_raw(
            Ok("{\"uploadTotal\":3000,\"downloadTotal\":6000,\"connections\":[{\"id\":\"1\"},{\"id\":\"2\"}]}".into()),
            &mut prev,
            Some(42),
            t0 + Duration::from_secs(2),
        );
    let (up_bps, down_bps) = CoreManager::apply_connections_sample(&mut live, ok2, false);
    assert_eq!(up_bps, 1000);
    assert_eq!(down_bps, 2000);
    assert_eq!(live.total_up_bytes, 3000);
    assert_eq!(live.total_down_bytes, 6000);
    assert_eq!(live.active_connections, 2);

    // When pid_changed is true on PollErr, cumulative totals and active_sessions reset.
    let err_pid_changed = CoreManager::build_connections_sample_from_raw(
        Ok("truncated".into()),
        &mut prev,
        Some(99),
        t0 + Duration::from_secs(3),
    );
    CoreManager::apply_connections_sample(&mut live, err_pid_changed, true);
    assert_eq!(live.total_up_bytes, 0);
    assert_eq!(live.total_down_bytes, 0);
    assert_eq!(live.lan_devices[0].active_sessions, 0);
}

#[test]
fn test_parse_connections_summary_json_generative_10000_differential() {
    let reference = |raw: &str| -> Result<(u64, u64, usize), ()> {
        let v: Value = serde_json::from_str(raw).map_err(|_| ())?;
        Ok((
            v.get("uploadTotal").and_then(Value::as_u64).unwrap_or(0),
            v.get("downloadTotal").and_then(Value::as_u64).unwrap_or(0),
            v.get("connections")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0),
        ))
    };

    let gen_val = |seed: &mut u64, depth: usize| -> String {
        let mut next = || -> u64 {
            *seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            *seed >> 16
        };
        match next() % if depth >= 3 { 9 } else { 13 } {
            0 => "null".to_string(),
            1 => "true".to_string(),
            2 => "false".to_string(),
            3 => format!("{}", next() % 10_000_000),
            4 => format!("-{}", 1 + (next() % 1000)),
            5 => format!("{}.{}", next() % 500, 1 + (next() % 9)),
            6 => format!("{}", u64::MAX - (next() % 3)),
            7 => "18446744073709551616".to_string(),
            8 => "\"тест-\\u0020-\\\"q\\\"\"".to_string(),
            9 => {
                let len = (next() % 5) as usize;
                let elems: Vec<String> = (0..len)
                    .map(|j| format!("{{\"id\":\"{j}\",\"ok\":true}}"))
                    .collect();
                format!("[{}]", elems.join(","))
            }
            10 => "[]".to_string(),
            11 => format!("{{\"k\":{},\"nested\":[1,false,null]}}", next() % 99),
            _ => "{}".to_string(),
        }
    };

    let keys = [
        "uploadTotal",
        "downloadTotal",
        "connections",
        "extra",
        "memory",
        "dup\\nkey",
    ];

    let next_rng = |s: &mut u64| -> u64 {
        *s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        *s >> 16
    };

    for case_idx in 0..10_500u64 {
        let mut rng = case_idx.wrapping_add(0x9e37_79b9_7f4a_7c15);

        let mut raw = if case_idx % 25 == 0 {
            gen_val(&mut rng, 0)
        } else {
            let n_fields = (next_rng(&mut rng) % 8) as usize;
            let mut pairs = Vec::with_capacity(n_fields);
            for _ in 0..n_fields {
                let k = keys[(next_rng(&mut rng) % keys.len() as u64) as usize];
                let v = gen_val(&mut rng, 0);
                pairs.push(format!("\"{k}\":{v}"));
            }
            format!("{{{}}}", pairs.join(","))
        };

        // Inject controlled mutations (truncation, trailing garbage, nesting, whitespace)
        match case_idx % 10 {
            0 if raw.len() > 2 => {
                let cut = 1 + ((next_rng(&mut rng) as usize) % (raw.len() - 1));
                let mut c = cut;
                while c > 0 && !raw.is_char_boundary(c) {
                    c -= 1;
                }
                raw.truncate(c);
            }
            1 => raw.push_str(",}"),
            2 => raw = format!("  \n\t{raw}  "),
            3 if case_idx % 30 == 3 => {
                // Nesting near (within) serde_json::Value's 128-frame recursion cap
                let depth = 100 + ((next_rng(&mut rng) % 24) as usize);
                raw = format!(
                    "{{\"uploadTotal\":77,\"extra\":{}{},\"downloadTotal\":88}}",
                    "[".repeat(depth),
                    "]".repeat(depth)
                );
            }
            _ => {}
        }

        let got = try_parse_connections_summary_json(&raw).map_err(|_| ());
        let exp = reference(&raw);
        assert_eq!(got, exp, "generative mismatch at case {case_idx}: {raw}");
        assert_eq!(
            parse_connections_summary_json(&raw),
            exp.unwrap_or((0, 0, 0)),
            "lossy mismatch at case {case_idx}: {raw}"
        );
    }
}

#[cfg(unix)]
#[test]
fn test_core_log_rotating_writer_rotates_recovers_deletion_and_handles_errors() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_log_rot_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let log_path = dir.join("tachyon-core.log");
    let prev_path = dir.join("tachyon-core.log.prev");

    let mut writer = CoreLogRotatingWriter::new(log_path.clone());
    let line = "x".repeat(1023); // + '\n' == 1024 bytes

    // Write 512 KiB using a single open handle (open_count == 1)
    for _ in 0..512 {
        writer.append_line(&line);
    }
    assert_eq!(writer.open_count, 1);
    assert_eq!(
        std::fs::metadata(&log_path).unwrap().len(),
        CoreManager::MAX_CORE_LOG_BYTES
    );
    assert!(!prev_path.exists());

    // Next write triggers rotation into .prev and opens new file (open_count == 2)
    writer.append_line("after-first-rot");
    assert_eq!(writer.open_count, 2);
    assert!(prev_path.exists());
    assert_eq!(
        std::fs::metadata(&prev_path).unwrap().len(),
        CoreManager::MAX_CORE_LOG_BYTES
    );
    assert_eq!(
        std::fs::read_to_string(&log_path).unwrap(),
        "after-first-rot\n"
    );

    // Overwrite .prev on second rotation
    for _ in 0..512 {
        writer.append_line(&line);
    }
    writer.append_line("after-second-rot");
    assert!(std::fs::metadata(&prev_path).unwrap().len() >= CoreManager::MAX_CORE_LOG_BYTES);
    assert_eq!(
        std::fs::read_to_string(&log_path).unwrap(),
        "after-second-rot\n"
    );

    // External deletion during runtime triggers clean reopen on next append
    std::fs::remove_file(&log_path).unwrap();
    assert!(!log_path.exists());
    writer.append_line("recovered-after-delete");
    assert_eq!(
        std::fs::read_to_string(&log_path).unwrap(),
        "recovered-after-delete\n"
    );

    // External rename (e.g. mv log log.ext) must reopen new file at original path rather than writing into moved inode
    let moved_path = dir.join("tachyon-core.log.moved");
    std::fs::rename(&log_path, &moved_path).unwrap();
    writer.append_line("written-after-external-rename");
    assert_eq!(
        std::fs::read_to_string(&moved_path).unwrap(),
        "recovered-after-delete\n"
    );
    assert_eq!(
        std::fs::read_to_string(&log_path).unwrap(),
        "written-after-external-rename\n"
    );

    // External atomic replace (same path, new inode, nlink==1 on both old and new!) must switch to new inode
    let replace_tmp = dir.join("replace.tmp");
    std::fs::write(&replace_tmp, "replaced-header\n").unwrap();
    std::fs::rename(&replace_tmp, &log_path).unwrap();
    writer.append_line("appended-to-replaced-inode");
    assert_eq!(
        std::fs::read_to_string(&log_path).unwrap(),
        "replaced-header\nappended-to-replaced-inode\n"
    );

    // External truncate (same inode, smaller len) syncs written_bytes cleanly without premature rotation
    {
        let f = std::fs::OpenOptions::new()
            .write(true)
            .open(&log_path)
            .unwrap();
        f.set_len(0).unwrap();
    }
    writer.append_line("after-external-truncate");
    assert_eq!(
        std::fs::read_to_string(&log_path).unwrap(),
        "after-external-truncate\n"
    );
    assert!(writer.written_bytes < CoreManager::MAX_CORE_LOG_BYTES);

    // Recreated full-size file followed by one more append still rotates cleanly into .prev
    std::fs::write(
        &log_path,
        "y".repeat(CoreManager::MAX_CORE_LOG_BYTES as usize),
    )
    .unwrap();
    writer.append_line("triggers-rotation-from-external-size");
    assert_eq!(
        std::fs::read_to_string(&log_path).unwrap(),
        "triggers-rotation-from-external-size\n"
    );

    // Unwritable directory path does not panic
    let bad_path = dir.join("nonexistent_subdir").join("tachyon-core.log");
    let mut bad_writer = CoreLogRotatingWriter::new(bad_path.clone());
    bad_writer.append_line("should-not-panic");
    assert!(!bad_path.exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn test_core_log_concurrent_stdout_stderr_and_restart_stale_drain_tasks() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_log_restart_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let store_path = dir.join("tachyon.json");
    let state = crate::store::AppState::load_or_create(store_path).unwrap();
    let core_mgr = CoreManager::new(Arc::clone(&state));
    let log_dir = dir.join("logs");

    // Instance 1: start log + shared writer + concurrent stdout/stderr streams
    let log_path_1 = CoreManager::rotate_core_log_on_start(&log_dir);
    let writer_1 = core_mgr.shared_log_writer_for(log_path_1.clone());
    let (tx_out_1, rx_out_1) = tokio::io::duplex(4096);
    let (tx_err_1, rx_err_1) = tokio::io::duplex(4096);
    let h_out_1 = tokio::spawn(CoreManager::drain_core_log_stream_to_writer(
        rx_out_1,
        Arc::clone(&state),
        Some(Arc::clone(&writer_1)),
    ));
    let h_err_1 = tokio::spawn(CoreManager::drain_core_log_stream_to_writer(
        rx_err_1,
        Arc::clone(&state),
        Some(Arc::clone(&writer_1)),
    ));

    use tokio::io::AsyncWriteExt as _;
    let mut tx_out_1 = tx_out_1;
    let mut tx_err_1 = tx_err_1;
    tx_out_1.write_all(b"core1 stdout line 1\n").await.unwrap();
    tx_err_1.write_all(b"core1 stderr line 1\n").await.unwrap();
    tokio::time::sleep(Duration::from_millis(30)).await;

    // Simulate Core restart BEFORE old drain tasks finish: rotate creates a NEW inode at log_path
    let log_path_2 = CoreManager::rotate_core_log_on_start(&log_dir);
    let writer_2 = core_mgr.shared_log_writer_for(log_path_2.clone());
    assert!(Arc::ptr_eq(&writer_1, &writer_2));

    let (mut tx_out_2, rx_out_2) = tokio::io::duplex(4096);
    let h_out_2 = tokio::spawn(CoreManager::drain_core_log_stream_to_writer(
        rx_out_2,
        Arc::clone(&state),
        Some(writer_2),
    ));

    // Now BOTH stale core1 drain tasks and new core2 drain task flush lines after restart
    tx_out_1
        .write_all(b"core1 stale trailing line\n")
        .await
        .unwrap();
    drop(tx_out_1);
    drop(tx_err_1);
    tx_out_2
        .write_all(b"core2 fresh stdout line\n")
        .await
        .unwrap();
    drop(tx_out_2);

    h_out_1.await.unwrap();
    h_err_1.await.unwrap();
    h_out_2.await.unwrap();

    let prev_body = std::fs::read_to_string(log_dir.join("tachyon-core.log.prev")).unwrap();
    assert!(prev_body.contains("core1 stdout line 1"));
    assert!(prev_body.contains("core1 stderr line 1"));

    let cur_body = std::fs::read_to_string(&log_path_2).unwrap();
    assert!(cur_body.contains("tachyon-core started"));
    assert!(cur_body.contains("core2 fresh stdout line"));
    assert!(cur_body.contains("core1 stale trailing line"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_bug006_manual_stop_waits_for_reload_lock() {
    let dir = std::env::temp_dir().join(format!("tachyon_bug006_lock_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
    {
        let mut d = state.data.write().await;
        d.settings.proxy_mode = "socks".to_string();
        d.settings.core_bin_path = dir
            .join("missing-tachyon-core")
            .to_string_lossy()
            .to_string();
    }
    let mgr = Arc::new(CoreManager::new(state));
    mgr.set_manual_stop(true);

    let guard = mgr.reload_lock.lock().await;
    let mgr_start = Arc::clone(&mgr);
    let start_handle = tokio::spawn(async move {
        let _ = mgr_start.start().await;
    });
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        mgr.is_manually_stopped(),
        "start() cleared manual_stop before acquiring reload_lock"
    );
    start_handle.abort();
    drop(guard);

    mgr.set_manual_stop(false);
    let guard2 = mgr.reload_lock.lock().await;
    let mgr_stop = Arc::clone(&mgr);
    let stop_handle = tokio::spawn(async move {
        let _ = mgr_stop.stop().await;
    });
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        !mgr.is_manually_stopped(),
        "stop() set manual_stop before acquiring reload_lock"
    );
    drop(guard2);
    let _ = stop_handle.await;
    assert!(mgr.is_manually_stopped());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_bug006_should_sigkill_verified_pid_checks_identity() {
    assert!(!CoreManager::should_sigkill_verified_pid(4242, |_| false));
    assert!(CoreManager::should_sigkill_verified_pid(4242, |p| p == 4242));
}

#[test]
fn route_check_read_timeout_accounts_for_active_probe() {
    let path = "/tachyon/route-check";
    let timeout = |body| clash_request_read_timeout("POST", path, Some(body));
    assert_eq!(
        timeout(r#"{"probe":true,"timeout":3500}"#),
        Duration::from_millis(5500)
    );
    assert_eq!(timeout(r#"{"probe":true}"#), Duration::from_millis(7000));
    assert_eq!(
        timeout(r#"{"target":"example.com"}"#),
        Duration::from_millis(7000)
    );
    assert_eq!(
        timeout(r#"{"probe":true,"timeout":18446744073709551615}"#),
        Duration::from_millis(17_000)
    );
    assert_eq!(
        clash_request_read_timeout(
            "POST",
            "/tachyon/route-check/",
            Some(r#"{"probe":true,"timeout":3500}"#)
        ),
        Duration::from_millis(5500)
    );
    for body in [
        r#"{"probe":false,"timeout":3500}"#,
        r#"{"network":"udp","timeout":3500}"#,
        "invalid",
    ] {
        assert_eq!(timeout(body), Duration::from_secs(2));
    }
}

#[test]
fn test_clash_request_read_timeout_address_check() {
    assert_eq!(
        clash_request_read_timeout("GET", "/tachyon/health", None),
        Duration::from_secs(2)
    );
    assert_eq!(
        clash_request_read_timeout(
            "POST",
            "/tachyon/address-check",
            Some("{\"host\":\"youtube.com\"}")
        ),
        Duration::from_secs(30)
    );
    assert_eq!(
        clash_request_read_timeout(
            "POST",
            "/tachyon/address-check",
            Some("{\"host\":\"youtube.com\",\"timeout_ms\":10000}")
        ),
        Duration::from_secs(40)
    );
}

#[test]
fn test_subscription_auto_hwid_delegates_to_native_core_without_override() {
    let auto_src = crate::store::OutboundSource {
        auto_hwid: true,
        hwid: String::new(),
        ..Default::default()
    };
    assert_eq!(
        CoreManager::resolve_subscription_hwid_args(&auto_src),
        (true, None)
    );

    let custom_src = crate::store::OutboundSource {
        auto_hwid: true,
        hwid: "  custom-hwid-777  ".to_string(),
        ..Default::default()
    };
    assert_eq!(
        CoreManager::resolve_subscription_hwid_args(&custom_src),
        (true, Some("custom-hwid-777".to_string()))
    );

    let disabled_src = crate::store::OutboundSource {
        auto_hwid: false,
        hwid: String::new(),
        ..Default::default()
    };
    assert_eq!(
        CoreManager::resolve_subscription_hwid_args(&disabled_src),
        (false, None)
    );
}

#[test]
fn test_resolve_subscription_user_agent_reuses_preferred_in_auto_mode() {
    let explicit_src = crate::store::OutboundSource {
        auto_user_agent: false,
        user_agent: "CustomAgent/1.0".to_string(),
        sub_preferred_user_agent: "Happ/4.6.2".to_string(),
        ..Default::default()
    };
    assert_eq!(
        CoreManager::resolve_subscription_user_agent(&explicit_src).as_deref(),
        Some("CustomAgent/1.0")
    );

    let auto_with_preferred = crate::store::OutboundSource {
        auto_user_agent: true,
        user_agent: "IgnoredManual/1.0".to_string(),
        sub_preferred_user_agent: "Happ/4.6.2".to_string(),
        ..Default::default()
    };
    assert_eq!(
        CoreManager::resolve_subscription_user_agent(&auto_with_preferred).as_deref(),
        Some("Happ/4.6.2")
    );

    let auto_fresh = crate::store::OutboundSource {
        auto_user_agent: true,
        user_agent: String::new(),
        sub_preferred_user_agent: String::new(),
        ..Default::default()
    };
    assert_eq!(
        CoreManager::resolve_subscription_user_agent(&auto_fresh),
        None
    );

    let explicit_compat = crate::store::OutboundSource {
        auto_user_agent: false,
        user_agent: "tachyon-core/2.0".to_string(),
        sub_preferred_user_agent: "Happ/4.6.2".to_string(),
        ..Default::default()
    };
    assert_eq!(
        CoreManager::resolve_subscription_user_agent(&explicit_compat).as_deref(),
        Some(CoreManager::SUBSCRIPTION_UA_COMPAT_SINGBOX)
    );
}

#[test]
fn test_core_subscription_selector_exposed_urltest_members_remain_visible() {
    let outbounds = vec![
        json!({
            "type": "urltest",
            "tag": "auto",
            "outbounds": ["DE-1", "NL-2"]
        }),
        json!({
            "type": "vless",
            "tag": "DE-1",
            "server": "de1.example.net",
            "server_port": 443,
            "uuid": "11111111-1111-4111-8111-111111111111"
        }),
        json!({
            "type": "vless",
            "tag": "NL-2",
            "server": "nl2.example.net",
            "server_port": 443,
            "uuid": "11111111-1111-4111-8111-111111111112"
        }),
    ];
    // Case 1: Panel selector exposes auto + DE-1 + NL-2 -> all 3 visible with default flags
    let exposed_primary =
        HashSet::from(["auto".to_string(), "DE-1".to_string(), "NL-2".to_string()]);
    let nodes_exposed =
        CoreManager::normalize_core_subscription_outbounds(&outbounds, &exposed_primary);
    let src_exposed = crate::store::OutboundSource {
        id: "sub_sb".to_string(),
        enabled: true,
        source_type: "subscription".to_string(),
        include_urltest_groups: true,
        hide_urltest_group_outbounds: true,
        cached_nodes: nodes_exposed,
        ..Default::default()
    };
    let built_exposed = config_gen::build_source_outbounds(&src_exposed);
    let visible_exposed: Vec<&str> = built_exposed
        .iter()
        .filter(|(_, _, vis)| *vis)
        .map(|(tag, _, _)| tag.as_str())
        .collect();
    assert!(visible_exposed.contains(&"auto"));
    assert!(visible_exposed.contains(&"DE-1"));
    assert!(visible_exposed.contains(&"NL-2"));

    // Case 2: Panel selector only exposes urltest group ("auto") -> DE-1 & NL-2 remain hidden
    let group_only_primary = HashSet::from(["auto".to_string()]);
    let nodes_hidden =
        CoreManager::normalize_core_subscription_outbounds(&outbounds, &group_only_primary);
    let src_hidden = crate::store::OutboundSource {
        cached_nodes: nodes_hidden,
        ..src_exposed
    };
    let built_hidden = config_gen::build_source_outbounds(&src_hidden);
    let visible_hidden: Vec<&str> = built_hidden
        .iter()
        .filter(|(_, _, vis)| *vis)
        .map(|(tag, _, _)| tag.as_str())
        .collect();
    assert_eq!(visible_hidden, vec!["auto"]);
}

#[test]
fn test_ensure_no_safe_minimal_downgrade_preserves_reason() {
    let mut quarantined = BTreeMap::new();
    quarantined.insert(
        "_core_runtime".to_string(),
        "tachyon-core check timed out after 15s".to_string(),
    );
    assert!(CoreManager::ensure_no_safe_minimal_downgrade(&quarantined, false).is_ok());

    let err = CoreManager::ensure_no_safe_minimal_downgrade(&quarantined, true)
        .expect_err("reject_safe_minimal=true must reject _core_runtime quarantine");
    let msg = err.to_string();
    assert!(
        msg.contains("config downgraded to safe_minimal during reload")
            && msg.contains("timed out after 15s"),
        "unexpected error message: {msg}"
    );

    let mut partial = BTreeMap::new();
    partial.insert(
        "outbound:sub_1".to_string(),
        "one invalid node skipped".to_string(),
    );
    assert!(CoreManager::ensure_no_safe_minimal_downgrade(&partial, true).is_ok());
}

#[test]
fn test_append_deduped_subscription_nodes_keeps_standalone_after_hidden_urltest_members() {
    let make_hy2 = |tag: &str, raw_uri: &str| ParsedProxyNode {
        tag: tag.to_string(),
        protocol: "hysteria2".to_string(),
        server: "edge.example.org".to_string(),
        server_port: 8443,
        country: "DE".to_string(),
        raw_uri: raw_uri.to_string(),
        outbound_json: json!({
            "type": "hysteria2",
            "tag": tag,
            "server": "edge.example.org",
            "server_port": 8443,
            "password": "secret-hy2-password",
            "tls": { "enabled": true, "server_name": "edge.example.org" }
        }),
    };
    let make_vless = |tag: &str, raw_uri: &str| ParsedProxyNode {
        tag: tag.to_string(),
        protocol: "vless".to_string(),
        server: "edge.example.org".to_string(),
        server_port: 443,
        country: "DE".to_string(),
        raw_uri: raw_uri.to_string(),
        outbound_json: json!({
            "type": "vless",
            "tag": tag,
            "server": "edge.example.org",
            "server_port": 443,
            "uuid": "11111111-1111-4111-8111-111111111111",
            "tls": { "enabled": true, "server_name": "edge.example.org" },
            "transport": { "type": "xhttp", "path": "/x" }
        }),
    };
    let make_batch = || {
        vec![
            ParsedProxyNode {
                tag: "Автовыбор".to_string(),
                protocol: "urltest".to_string(),
                server: String::new(),
                server_port: 0,
                country: String::new(),
                raw_uri: "json:urltest|Автовыбор".to_string(),
                outbound_json: json!({
                    "type": "urltest",
                    "tag": "Автовыбор",
                    "outbounds": ["bal-1-hysteria", "bal-1-vless"]
                }),
            },
            make_hy2("bal-1-hysteria", "json:hidden|"),
            make_vless("bal-1-vless", "json:hidden|"),
            make_hy2("DE Hysteria2", "json:standalone"),
            make_vless("DE VLESS", "json:standalone"),
            // Exact duplicate standalone profile must still be deduplicated.
            make_vless("DE VLESS Duplicate", "json:standalone"),
        ]
    };

    // Run twice to verify repeat refresh produces identical surviving nodes.
    for _ in 0..2 {
        let mut out = Vec::new();
        let mut seen_node_keys = HashSet::new();
        let mut seen_hidden_keys = HashSet::new();
        let mut taken_tags = HashSet::new();
        CoreManager::append_deduped_subscription_nodes(
            make_batch(),
            &mut out,
            &mut seen_node_keys,
            &mut seen_hidden_keys,
            &mut taken_tags,
        );
        let tags: Vec<&str> = out.iter().map(|n| n.tag.as_str()).collect();
        assert_eq!(
            tags,
            vec![
                "Автовыбор",
                "bal-1-hysteria",
                "bal-1-vless",
                "DE Hysteria2",
                "DE VLESS"
            ],
            "hidden urltest members must not evict standalone profiles, while exact standalone duplicates still dedup"
        );
    }
}

#[test]
fn test_build_warp_outbound_source_persists_dual_stack_and_awg_obfuscation() {
    let prov = WarpProvisioned {
        payload: json!({"ok": true}),
        access_token: "tok-123".to_string(),
        endpoint: "162.159.192.1:2408".to_string(),
        server: "162.159.192.1".to_string(),
        server_port: 2408,
        private_key: "PRIVKEY==".to_string(),
        peer_public_key: "PUBKEY==".to_string(),
        dev_id: "dev-warp-1".to_string(),
        ipv4: "172.16.0.2/32".to_string(),
        ipv6: "2606:4700:110:8a36::1/128".to_string(),
        reserved_csv: "12,34,56".to_string(),
    };
    let src = CoreManager::build_warp_outbound_source(&prov, 1_796_400_000);
    assert_eq!(src.source_type, "warp");
    assert_eq!(
        src.wg_local_address,
        "172.16.0.2/32, 2606:4700:110:8a36::1/128"
    );
    assert_eq!(src.warp_ipv4, "172.16.0.2/32");
    assert_eq!(src.warp_ipv6, "2606:4700:110:8a36::1/128");
    assert_eq!(src.warp_reserved, "12,34,56");
    assert_eq!(src.wg_reserved, "12,34,56");
    assert_eq!(src.awg_jc, 4);
    assert_eq!(src.awg_jmin, 40);
    assert_eq!(src.awg_jmax, 70);
    assert_eq!(src.awg_s1, 0);
    assert_eq!(src.awg_s2, 0);
    assert_eq!(src.awg_h1, "1");
    assert_eq!(src.awg_h2, "2");
    assert_eq!(src.awg_h3, "3");
    assert_eq!(src.awg_h4, "4");
}

#[test]
fn test_subscription_expiry_metadata_renewal_date_change_omitted_and_error() {
    let mut src = crate::store::OutboundSource {
        id: "sub_alisa".to_string(),
        source_type: "subscription".to_string(),
        subscription_update_interval: "6h".to_string(),
        sub_title: "Old Title".to_string(),
        sub_announce: "Old Announce".to_string(),
        sub_upload_bytes: 100,
        sub_download_bytes: 200,
        sub_total_bytes: 1_000,
        sub_expire_unix: 1_796_388_179,
        ..Default::default()
    };

    // 1. Renewal: larger expire timestamp and updated quota must overwrite stale values.
    let renewed = crate::store::OutboundSource {
        sub_title: "Renewed Title".to_string(),
        sub_announce: "Active".to_string(),
        sub_upload_bytes: 150,
        sub_download_bytes: 500,
        sub_total_bytes: 2_000,
        sub_expire_unix: 1_827_924_179,
        subscription_update_interval: "1h".to_string(),
        ..Default::default()
    };
    apply_refreshed_sub_metadata(&mut src, &renewed, true);
    assert_eq!(src.sub_expire_unix, 1_827_924_179);
    assert_eq!(src.sub_upload_bytes, 150);
    assert_eq!(src.sub_download_bytes, 500);
    assert_eq!(src.sub_total_bytes, 2_000);
    assert_eq!(src.sub_title, "Renewed Title");
    assert_eq!(src.sub_announce, "Active");
    assert_eq!(
        src.subscription_update_interval, "6h",
        "user-defined interval must be preserved"
    );

    // 2. Date change to a different (earlier) expire date must also overwrite.
    let changed = crate::store::OutboundSource {
        sub_title: "Changed Plan".to_string(),
        sub_upload_bytes: 0,
        sub_download_bytes: 50,
        sub_total_bytes: 500,
        sub_expire_unix: 1_810_000_000,
        ..Default::default()
    };
    apply_refreshed_sub_metadata(&mut src, &changed, true);
    assert_eq!(src.sub_expire_unix, 1_810_000_000);
    assert_eq!(src.sub_upload_bytes, 0);
    assert_eq!(src.sub_download_bytes, 50);
    assert_eq!(src.sub_total_bytes, 500);

    // 3. Failed refresh must NOT wipe existing valid metadata.
    let empty_meta = crate::store::OutboundSource::default();
    apply_refreshed_sub_metadata(&mut src, &empty_meta, false);
    assert_eq!(src.sub_expire_unix, 1_810_000_000);
    assert_eq!(src.sub_total_bytes, 500);
    assert_eq!(src.sub_title, "Changed Plan");

    // 4. Successful HTTP 200 without subscription-userinfo must reset expire & quota to 0.
    apply_refreshed_sub_metadata(&mut src, &empty_meta, true);
    assert_eq!(src.sub_expire_unix, 0);
    assert_eq!(src.sub_upload_bytes, 0);
    assert_eq!(src.sub_download_bytes, 0);
    assert_eq!(src.sub_total_bytes, 0);
}

#[test]
fn read_inbound_port_from_config_supports_yaml_listeners() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon-core-mgr-yaml-port-{}-{}",
        std::process::id(),
        crate::store::unix_now_secs()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let yaml_path = dir.join("tachyon.yaml");
    std::fs::write(
            &yaml_path,
            "schema: tachyon/v1\nlisteners:\n  - id: service-mixed-in\n    type: mixed\n    listen: 127.0.0.1:4534\n",
        )
        .unwrap();
    assert_eq!(
        read_inbound_port_from_config(&yaml_path.to_string_lossy(), "service-mixed-in"),
        Some(4534)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn resolve_subscription_proxy_policy_enforces_strict_mode() {
    let mut ports = HashMap::new();
    ports.insert("Main".to_string(), 7890);

    let mut src = crate::store::OutboundSource {
        download_via_proxy_enabled: true,
        download_via_proxy_section: "Missing".to_string(),
        download_via_proxy_strict: true,
        ..Default::default()
    };
    let err = super::subscriptions::resolve_subscription_proxy_policy(
        &src,
        &ports,
        Some(4535),
        Some(4534),
    )
    .expect_err("strict mode must fail when selected section port is missing");
    assert!(err.contains("strict proxy mode"));

    src.download_via_proxy_section = "Main".to_string();
    let (explicit, fallback) = super::subscriptions::resolve_subscription_proxy_policy(
        &src,
        &ports,
        Some(4535),
        Some(4534),
    )
    .expect("strict mode with live section port must succeed");
    assert_eq!(explicit.as_deref(), Some("http://127.0.0.1:7890"));
    assert!(fallback.is_none());

    src.download_via_proxy_strict = false;
    src.download_via_proxy_section = "Missing".to_string();
    let (explicit_non_strict, _) = super::subscriptions::resolve_subscription_proxy_policy(
        &src,
        &ports,
        Some(4535),
        Some(4534),
    )
    .expect("non-strict mode falls back gracefully");
    assert_eq!(
        explicit_non_strict.as_deref(),
        Some("http://127.0.0.1:4535")
    );
}

#[inline(never)]
fn preview_wizard_input_boxed<'a>(
    mgr: &'a CoreManager,
    raw_input: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + 'a>> {
    Box::pin(mgr.preview_wizard_input(raw_input))
}

#[inline(never)]
fn refresh_subscription_source_with_stats_boxed<'a>(
    mgr: &'a CoreManager,
    source_id: &'a str,
) -> std::pin::Pin<
    Box<dyn std::future::Future<Output = anyhow::Result<SubscriptionRefreshStats>> + Send + 'a>,
> {
    Box::pin(mgr.refresh_subscription_source_with_stats(source_id))
}

#[tokio::test]
async fn test_mixed_subscription_preview_and_refresh_stats() {
    let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
    let dir = std::env::temp_dir().join(format!(
        "tachyon-mixed-sub-stats-{}-{}",
        std::process::id(),
        crate::store::unix_now_secs()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let mixed_uri_and_ini = concat!(
        "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443?type=tcp#VLESS-1\n",
        "hysteria2://pass123@198.51.100.11:443?sni=hy2.example.com#HY2-1\n",
        "awg://PRIV1@198.51.100.12:51820?publickey=PUB1&address=10.0.0.2/32&jc=4&jmin=40&jmax=70#AWG-URI\n",
        "not_a_valid_proxy_uri_line\n",
        "vless://22222222-2222-2222-2222-222222222222@127.0.0.1:443#Remaining:10GB\n",
        "[Interface]\n",
        "PrivateKey = PRIV_INI\n",
        "Address = 10.0.0.3/32\n",
        "Jc = 5\n",
        "[Peer]\n",
        "PublicKey = PUB_INI\n",
        "Endpoint = 198.51.100.13:51820\n"
    );

    let sub_file = dir.join("mixed_sub.txt");
    std::fs::write(&sub_file, mixed_uri_and_ini).unwrap();

    let Some(test_core_bin) = CoreManager::find_test_core_bin() else {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    };
    let state_path = dir.join("store.json");
    let state = AppState::load_or_create(&state_path).unwrap();
    {
        let mut d = state.data.write().await;
        d.settings.core_config_path = dir.join("core-config.json").to_string_lossy().into_owned();
        d.settings.core_bin_path = test_core_bin;
        d.outbound_sources.push(crate::store::OutboundSource {
            id: "sub_mixed".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            subscription_urls: vec![sub_file.to_string_lossy().into_owned()],
            ..Default::default()
        });
    }
    let core = CoreManager::new(Arc::clone(&state));

    // 1. preview_wizard_input on mixed URI + AWG INI + invalid line + loopback stub
    let preview = preview_wizard_input_boxed(&core, mixed_uri_and_ini).await;
    assert_eq!(preview["ok"], true);
    assert_eq!(preview["accepted"], 4, "preview: {preview}");
    assert_eq!(preview["skipped"], 2, "preview: {preview}");

    // 2. double-Base64 mixed VLESS + HY2 + WG
    let plain_mixed = concat!(
        "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443?type=tcp#VLESS-B64\n",
        "hysteria2://pass123@198.51.100.11:443?sni=hy2.example.com#HY2-B64\n",
        "wg://PRIVW@198.51.100.14:51820?publickey=PUBW&address=10.0.0.4/32#WG-B64\n"
    );
    let b64_once = base64_encode_std(plain_mixed.as_bytes());
    let b64_twice = base64_encode_std(b64_once.as_bytes());
    let preview_b64 = preview_wizard_input_boxed(&core, &b64_twice).await;
    assert_eq!(preview_b64["ok"], true);
    assert_eq!(preview_b64["accepted"], 3, "double-b64: {preview_b64}");
    assert_eq!(preview_b64["skipped"], 0, "double-b64: {preview_b64}");

    // 3. Clash YAML mixed
    let clash_yaml = concat!(
        "proxies:\n",
        "  - name: Clash-VLESS\n",
        "    type: vless\n",
        "    server: 198.51.100.20\n",
        "    port: 443\n",
        "    uuid: 11111111-1111-1111-1111-111111111111\n",
        "  - name: Clash-HY2\n",
        "    type: hysteria2\n",
        "    server: 198.51.100.21\n",
        "    port: 443\n",
        "    password: pw\n",
        "  - name: Clash-WG\n",
        "    type: wireguard\n",
        "    server: 198.51.100.22\n",
        "    port: 51820\n",
        "    ip: 10.0.0.5\n",
        "    private-key: PRIVC\n",
        "    public-key: PUBC\n"
    );
    let preview_clash = preview_wizard_input_boxed(&core, clash_yaml).await;
    assert_eq!(preview_clash["ok"], true);
    assert_eq!(preview_clash["accepted"], 3, "clash: {preview_clash}");

    // 4. sing-box JSON mixed outbounds + endpoints
    let sb_json = serde_json::json!({
            "outbounds": [
                { "type": "vless", "tag": "SB-VLESS", "server": "198.51.100.30", "server_port": 443, "uuid": "11111111-1111-1111-1111-111111111111" },
                { "type": "hysteria2", "tag": "SB-HY2", "server": "198.51.100.31", "server_port": 443, "password": "pw" }
            ],
            "endpoints": [
                {
                    "type": "wireguard",
                    "tag": "SB-AWG",
                    "address": ["10.0.0.6/32"],
                    "private_key": "PRIVSB",
                    "peers": [{ "address": "198.51.100.32", "port": 51820, "public_key": "PUBSB", "allowed_ips": ["0.0.0.0/0"] }]
                }
            ]
        }).to_string();
    let preview_sb = preview_wizard_input_boxed(&core, &sb_json).await;
    assert_eq!(preview_sb["ok"], true);
    assert_eq!(preview_sb["accepted"], 3, "sing-box: {preview_sb}");

    // 5. refresh_subscription_source_with_stats on local mixed file
    let stats = refresh_subscription_source_with_stats_boxed(&core, "sub_mixed")
        .await
        .unwrap();
    assert_eq!(stats.updated_sources, 1);
    assert_eq!(stats.accepted, 4);
    assert_eq!(stats.skipped, 2);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_subscription_shrink_guard_preserves_lkg_and_allows_clean_shrink() {
    let mk_node = |idx: usize| ParsedProxyNode {
        tag: format!("DE-{idx}"),
        protocol: "vless".to_string(),
        server: format!("203.0.113.{}", 10 + idx),
        server_port: 443,
        country: "DE".to_string(),
        raw_uri: format!(
            "vless://11111111-1111-1111-1111-111111111111@203.0.113.{}:443?encryption=none#DE-{idx}",
            10 + idx
        ),
        outbound_json: json!({
            "type": "vless",
            "tag": format!("DE-{idx}"),
            "server": format!("203.0.113.{}", 10 + idx),
            "server_port": 443,
            "uuid": "11111111-1111-1111-1111-111111111111",
        }),
    };

    let cached_six: Vec<ParsedProxyNode> = (1..=6).map(mk_node).collect();
    let mut store = crate::store::RouterStoreData::default();
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "sub_guard".to_string(),
        enabled: true,
        name: "MainSub".to_string(),
        source_type: "subscription".to_string(),
        subscription_urls: vec!["https://example.invalid/sub".to_string()],
        sub_title: "LKG Title".to_string(),
        sub_expire_unix: 1_900_000_000,
        sub_total_bytes: 100_000,
        cached_nodes: cached_six,
        last_updated_unix: 1000,
        ..Default::default()
    });
    store.sections[0].enabled = true;
    store.sections[0].outbound_source_refs = vec!["sub_guard".to_string()];

    let snap = build_subscription_refresh_snapshot(&store, "sub_guard");
    let base_src = Box::new(snap.sources[0].as_ref().clone());

    // 1. Empty return with existing LKG keeps all 6 nodes, LKG metadata, and guard diagnostics
    let mut cand_empty = store.clone();
    assert!(!sub_results_need_persist(
        &cand_empty,
        &snap,
        &[SubFetchResult {
            id: "sub_guard".to_string(),
            nodes: Vec::new(),
            skipped_count: 0,
            parse_issues: 0,
            failed_entries: 1,
            last_fetch_err: Some("HTTP 502".to_string()),
            updated_src: base_src.clone(),
        }]
    ));
    let out_empty = apply_fetched_sub_results(
        &mut cand_empty,
        &snap,
        &[SubFetchResult {
            id: "sub_guard".to_string(),
            nodes: Vec::new(),
            skipped_count: 0,
            parse_issues: 0,
            failed_entries: 1,
            last_fetch_err: Some("HTTP 502".to_string()),
            updated_src: base_src.clone(),
        }],
        2000,
    );
    assert_eq!(out_empty.updated_sources, 0);
    assert!(!out_empty.persist_needed);
    let s_empty = cand_empty
        .outbound_sources
        .iter()
        .find(|s| s.id == "sub_guard")
        .unwrap();
    assert_eq!(s_empty.cached_nodes.len(), 6);
    assert_eq!(s_empty.sub_expire_unix, 1_900_000_000);
    assert_eq!(s_empty.sub_title, "LKG Title");
    assert_eq!(s_empty.sub_guard_status, "kept_lkg_empty");
    #[cfg(feature = "monitoring-full")]
    assert!(!s_empty.sub_impacted_sections.is_empty());
    #[cfg(not(feature = "monitoring-full"))]
    assert!(s_empty.sub_impacted_sections.is_empty());

    // 2. Severe partial/corrupt shrink (6 -> 2 with parse issues) keeps LKG 6 nodes AND LKG metadata (#693 parity)
    let mut partial_meta_src = base_src.clone();
    partial_meta_src.sub_expire_unix = 0;
    partial_meta_src.sub_total_bytes = 0;
    partial_meta_src.sub_title = "Error Page".to_string();
    let mut cand_corrupt = store.clone();
    let corrupt_res = [SubFetchResult {
        id: "sub_guard".to_string(),
        nodes: vec![mk_node(1), mk_node(2)],
        skipped_count: 0,
        parse_issues: 3,
        failed_entries: 0,
        last_fetch_err: None,
        updated_src: partial_meta_src,
    }];
    assert!(!sub_results_need_persist(
        &cand_corrupt,
        &snap,
        &corrupt_res
    ));
    let out_corrupt = apply_fetched_sub_results(&mut cand_corrupt, &snap, &corrupt_res, 2100);
    assert_eq!(out_corrupt.updated_sources, 0);
    assert!(!out_corrupt.persist_needed);
    let s_corrupt = cand_corrupt
        .outbound_sources
        .iter()
        .find(|s| s.id == "sub_guard")
        .unwrap();
    assert_eq!(s_corrupt.cached_nodes.len(), 6);
    assert_eq!(s_corrupt.sub_expire_unix, 1_900_000_000);
    assert_eq!(s_corrupt.sub_total_bytes, 100_000);
    assert_eq!(s_corrupt.sub_title, "LKG Title");
    assert_eq!(s_corrupt.sub_guard_status, "kept_lkg_partial_shrink");
    assert!(
        s_corrupt
            .sub_guard_reason
            .contains("Kept 6 cached LKG nodes")
    );
    #[cfg(feature = "monitoring-full")]
    assert!(!s_corrupt.sub_impacted_sections.is_empty());

    // 3. Clean provider shrink (6 -> 3 with 0 issues) updates cleanly & clears guard fields
    cand_corrupt.outbound_sources.iter_mut().for_each(|s| {
        if s.id == "sub_guard" {
            s.sub_guard_status = "kept_lkg_partial_shrink".to_string();
            s.sub_guard_reason = "old".to_string();
            s.sub_impacted_sections = vec![store.sections[0].id.clone()];
        }
    });
    let clean_res = [SubFetchResult {
        id: "sub_guard".to_string(),
        nodes: vec![mk_node(1), mk_node(2), mk_node(3)],
        skipped_count: 0,
        parse_issues: 0,
        failed_entries: 0,
        last_fetch_err: None,
        updated_src: base_src,
    }];
    assert!(sub_results_need_persist(&cand_corrupt, &snap, &clean_res));
    let out_clean = apply_fetched_sub_results(&mut cand_corrupt, &snap, &clean_res, 2200);
    assert_eq!(out_clean.updated_sources, 1);
    assert!(out_clean.persist_needed);
    assert!(out_clean.core_reload_needed);
    let s_clean = cand_corrupt
        .outbound_sources
        .iter()
        .find(|s| s.id == "sub_guard")
        .unwrap();
    assert_eq!(s_clean.cached_nodes.len(), 3);
    assert!(s_clean.sub_guard_status.is_empty());
    assert!(s_clean.sub_guard_reason.is_empty());
    assert!(s_clean.sub_impacted_sections.is_empty());
}

#[tokio::test]
async fn test_subscription_refresh_preserves_concurrent_save_repeated() {
    let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
    for round in 0..10usize {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_sub_conc_{}_{}_{}",
            std::process::id(),
            round,
            crate::crypto_gen::generate_hex(3)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let sub_file = dir.join("sub.txt");
        std::fs::write(
                &sub_file,
                format!(
                    "vless://11111111-1111-1111-1111-111111111111@203.0.113.20:443?encryption=none#R{round}-A\n\
                     vless://22222222-2222-2222-2222-222222222222@203.0.113.21:443?encryption=none#R{round}-B\n"
                ),
            )
            .expect("write local sub");

        let state = AppState::load_or_create(dir.join("store.json")).expect("load state");
        let Some(test_core_bin) = CoreManager::find_test_core_bin() else {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        };
        {
            let mut d = state.data.write().await;
            d.settings.core_config_path =
                dir.join("tachyon-core.json").to_string_lossy().to_string();
            d.settings.core_bin_path = test_core_bin;
            d.outbound_sources.push(crate::store::OutboundSource {
                id: "sub_conc".to_string(),
                enabled: true,
                name: "ConcSub".to_string(),
                source_type: "subscription".to_string(),
                subscription_urls: vec![sub_file.to_string_lossy().to_string()],
                ..Default::default()
            });
            d.sections[0].enabled = true;
            d.sections[0].outbound_source_refs = vec!["sub_conc".to_string()];
            d.sections[0].active_selected_tag = format!("R{round}-A");
        }
        let base = { state.data.read().await.clone() };
        transaction::commit_transaction(&state, base)
            .await
            .expect("seed store");

        let mgr = Arc::new(CoreManager::new(Arc::clone(&state)));
        mgr.set_manual_stop(true);
        let mgr_task = Arc::clone(&mgr);
        let state_task = Arc::clone(&state);

        let refresh_fut =
            tokio::spawn(async move { mgr_task.refresh_subscription_source("sub_conc").await });
        let edit_fut = tokio::spawn(async move {
            let mut cand = state_task.data.read().await.clone();
            cand.sections[0].label = format!("EditedLabel-{round}");
            transaction::commit_transaction(&state_task, cand).await
        });

        let (r_res, e_res) = tokio::join!(refresh_fut, edit_fut);
        let updated = r_res.expect("refresh join").expect("refresh ok");
        e_res.expect("edit join").expect("edit ok");

        let final_d = state.data.read().await;
        assert_eq!(
            final_d.sections[0].label,
            format!("EditedLabel-{round}"),
            "concurrent edit lost on round {round}"
        );
        assert_eq!(
            final_d.sections[0].active_selected_tag,
            format!("R{round}-A"),
            "active node selection lost on round {round}"
        );
        let src = final_d
            .outbound_sources
            .iter()
            .find(|s| s.id == "sub_conc")
            .expect("sub present");
        assert_eq!(
            src.cached_nodes.len(),
            2,
            "subscription nodes missing on round {round} (updated={updated})"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[tokio::test]
async fn test_subscription_refresh_noop_and_corrupt_preserve_lkg_without_store_write() {
    let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
    let dir = std::env::temp_dir().join(format!(
        "tachyon_sub_lkg_fast_{}_{}",
        std::process::id(),
        crate::crypto_gen::generate_hex(4)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let sub_file = dir.join("sub.txt");
    let valid_body = concat!(
        "vless://11111111-1111-1111-1111-111111111111@203.0.113.20:443?encryption=none#Node-1\n",
        "vless://22222222-2222-2222-2222-222222222222@203.0.113.21:443?encryption=none#Node-2\n",
        "vless://33333333-3333-3333-3333-333333333333@203.0.113.22:443?encryption=none#Node-3\n",
        "vless://44444444-4444-4444-4444-444444444444@203.0.113.23:443?encryption=none#Node-4\n",
    );
    std::fs::write(&sub_file, valid_body).expect("write valid sub");

    let Some(test_core_bin) = CoreManager::find_test_core_bin() else {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    };
    let store_path = dir.join("store.json");
    let state = AppState::load_or_create(&store_path).expect("load state");
    {
        let mut d = state.data.write().await;
        d.settings.core_config_path = dir.join("tachyon-core.json").to_string_lossy().to_string();
        d.settings.core_bin_path = test_core_bin;
        d.outbound_sources.push(crate::store::OutboundSource {
            id: "sub_lkg".to_string(),
            enabled: true,
            name: "LkgSub".to_string(),
            source_type: "subscription".to_string(),
            subscription_urls: vec![sub_file.to_string_lossy().to_string()],
            ..Default::default()
        });
        d.sections[0].enabled = true;
        d.sections[0].outbound_source_refs = vec!["sub_lkg".to_string()];
        d.sections[0].active_selected_tag = "Node-2".to_string();
    }
    let base = { state.data.read().await.clone() };
    transaction::commit_transaction(&state, base)
        .await
        .expect("seed");

    let mgr = Arc::new(CoreManager::new(Arc::clone(&state)));
    mgr.set_manual_stop(true);
    assert_eq!(mgr.refresh_subscription_source("sub_lkg").await.unwrap(), 1);
    let seeded_bytes = std::fs::read(&store_path).expect("read seeded store");

    // No-op refresh with unchanged nodes must succeed without touching store.json on disk.
    assert_eq!(mgr.refresh_subscription_source("sub_lkg").await.unwrap(), 1);
    assert_eq!(std::fs::read(&store_path).unwrap(), seeded_bytes);

    // Corrupt shrink (4 -> 1 + 3 malformed lines) must keep all 4 LKG nodes & active selection without disk write.
    std::fs::write(
            &sub_file,
            concat!(
                "vless://11111111-1111-1111-1111-111111111111@203.0.113.20:443?encryption=none#Node-1\n",
                "bad-line-1\n",
                "bad-line-2\n",
                "bad-line-3\n",
            ),
        )
        .expect("write corrupt sub");
    assert_eq!(mgr.refresh_subscription_source("sub_lkg").await.unwrap(), 0);
    assert_eq!(std::fs::read(&store_path).unwrap(), seeded_bytes);
    {
        let d = state.data.read().await;
        let src = d
            .outbound_sources
            .iter()
            .find(|s| s.id == "sub_lkg")
            .unwrap();
        assert_eq!(src.cached_nodes.len(), 4);
        assert_eq!(src.sub_guard_status, "kept_lkg_partial_shrink");
        assert_eq!(d.sections[0].active_selected_tag, "Node-2");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

fn base64_encode_std(bytes: &[u8]) -> String {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    STANDARD.encode(bytes)
}

#[test]
fn test_nodes_materially_equal_handles_reorder_and_telemetry_rename() {
    let nodes_a = vec![
        crate::store::ParsedProxyNode {
            tag: "DE-Node".to_string(),
            protocol: "vless".to_string(),
            server: "198.51.100.10".to_string(),
            server_port: 443,
            outbound_json: json!({
                "type": "vless",
                "tag": "DE-Node",
                "server": "198.51.100.10",
                "server_port": 443,
                "uuid": "11111111-1111-1111-1111-111111111111"
            }),
            ..Default::default()
        },
        crate::store::ParsedProxyNode {
            tag: "FI-HY2".to_string(),
            protocol: "hysteria2".to_string(),
            server: "198.51.100.11".to_string(),
            server_port: 443,
            outbound_json: json!({
                "type": "hysteria2",
                "tag": "FI-HY2",
                "server": "198.51.100.11",
                "server_port": 443,
                "password": "pw",
                "tls": { "enabled": true, "server_name": "hy2.example.com" }
            }),
            ..Default::default()
        },
        crate::store::ParsedProxyNode {
            tag: "AWG-Main".to_string(),
            protocol: "wireguard".to_string(),
            server: "198.51.100.12".to_string(),
            server_port: 51820,
            outbound_json: json!({
                "type": "wireguard",
                "tag": "AWG-Main",
                "server": "198.51.100.12",
                "server_port": 51820,
                "private_key": "PRIV",
                "peer_public_key": "PUB",
                "local_address": ["10.0.0.2/32"],
                "jc": 4
            }),
            ..Default::default()
        },
    ];
    let mut nodes_b = nodes_a.clone();
    nodes_b.reverse();
    assert!(nodes_materially_equal(&nodes_a, &nodes_b));
}

#[test]
fn test_priority_desync_degradation_stall_and_hysteresis() {
    let tiers = vec![
        vec!["primary-desync".to_string()],
        vec!["backup-vless".to_string()],
    ];
    let mut urltest_healthy = HashMap::new();
    urltest_healthy.insert("primary-desync".to_string(), true);
    urltest_healthy.insert("backup-vless".to_string(), true);

    let mut st = PriorityDesyncFailoverState::default();

    // Single brief stall glitch -> must NOT switch (hysteresis = 2)
    let mut tel_glitch = HashMap::new();
    tel_glitch.insert(
        "primary-desync".to_string(),
        NodeDesyncTelemetry {
            stall_count: 1,
            truncated_responses: 0,
            avg_throughput_bps: Some(100_000),
            handshake_ok: true,
        },
    );
    assert!(
        evaluate_priority_with_desync_degradation(
            true,
            &tiers,
            "primary-desync",
            None,
            &urltest_healthy,
            &tel_glitch,
            &mut st,
        )
        .is_none()
    );

    // Recovery on next tick resets glitch streak -> still no switch
    let tel_ok = HashMap::new();
    assert!(
        evaluate_priority_with_desync_degradation(
            true,
            &tiers,
            "primary-desync",
            None,
            &urltest_healthy,
            &tel_ok,
            &mut st,
        )
        .is_none()
    );

    // Two consecutive ticks with stall -> confirmed degradation -> switch to backup
    assert!(
        evaluate_priority_with_desync_degradation(
            true,
            &tiers,
            "primary-desync",
            None,
            &urltest_healthy,
            &tel_glitch,
            &mut st,
        )
        .is_none()
    );
    let dec = evaluate_priority_with_desync_degradation(
        true,
        &tiers,
        "primary-desync",
        None,
        &urltest_healthy,
        &tel_glitch,
        &mut st,
    )
    .expect("second consecutive stall tick must trigger failover");
    assert_eq!(dec.from, "primary-desync");
    assert_eq!(dec.to, "backup-vless");
    assert_eq!(dec.old_level, 1);
    assert_eq!(dec.new_level, 2);
    assert!(dec.on_backup);
    assert_eq!(dec.reason, "desync_degradation");
    assert!(st.on_backup);
}

#[test]
fn test_priority_desync_rate_degradation_and_manual_selection_guard() {
    let tiers = vec![
        vec!["primary-desync".to_string()],
        vec!["backup-vless".to_string()],
    ];
    let mut urltest_healthy = HashMap::new();
    urltest_healthy.insert("primary-desync".to_string(), true);
    urltest_healthy.insert("backup-vless".to_string(), true);

    let mut tel_slow = HashMap::new();
    tel_slow.insert(
        "primary-desync".to_string(),
        NodeDesyncTelemetry {
            stall_count: 0,
            truncated_responses: 0,
            avg_throughput_bps: Some(2048),
            handshake_ok: true,
        },
    );

    // 1. Manual selection must NEVER be overridden even on confirmed degradation
    let mut st_manual = PriorityDesyncFailoverState::default();
    for _ in 0..3 {
        assert!(
            evaluate_priority_with_desync_degradation(
                true,
                &tiers,
                "primary-desync",
                Some("primary-desync"),
                &urltest_healthy,
                &tel_slow,
                &mut st_manual,
            )
            .is_none()
        );
    }

    // 2. When automatic, persistent low throughput with live handshake triggers failover
    let mut st_auto = PriorityDesyncFailoverState::default();
    assert!(
        evaluate_priority_with_desync_degradation(
            true,
            &tiers,
            "primary-desync",
            None,
            &urltest_healthy,
            &tel_slow,
            &mut st_auto,
        )
        .is_none()
    );
    let dec = evaluate_priority_with_desync_degradation(
        true,
        &tiers,
        "primary-desync",
        None,
        &urltest_healthy,
        &tel_slow,
        &mut st_auto,
    )
    .expect("persistent rate degradation must trigger failover");
    assert_eq!(dec.to, "backup-vless");
    assert_eq!(dec.reason, "desync_degradation");
    assert!(dec.on_backup);
}

fn desync_runtime_test_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

type MockProbeHandler = std::sync::Mutex<Box<dyn Fn(&Value) -> Value + Send>>;

struct MockDesyncClash {
    proxies: std::sync::Mutex<Value>,
    failover_resp: std::sync::Mutex<Value>,
    anomalies: std::sync::Mutex<Value>,
    flight: std::sync::Mutex<Value>,
    connections: std::sync::Mutex<Value>,
    health: std::sync::Mutex<Value>,
    domains: std::sync::Mutex<Value>,
    probe_handler: MockProbeHandler,
    put_status: std::sync::Mutex<u16>,
    failover_hits: std::sync::atomic::AtomicUsize,
    domains_hits: std::sync::atomic::AtomicUsize,
    probe_requests: std::sync::Mutex<Vec<Value>>,
    reset_requests: std::sync::Mutex<Vec<Value>>,
    put_requests: std::sync::Mutex<Vec<(String, String)>>,
}

impl MockDesyncClash {
    fn new(proxies: Value, failover_resp: Value) -> Arc<Self> {
        Arc::new(Self {
            proxies: std::sync::Mutex::new(proxies),
            failover_resp: std::sync::Mutex::new(failover_resp),
            anomalies: std::sync::Mutex::new(json!({"hosts": []})),
            flight: std::sync::Mutex::new(json!({"events": []})),
            connections: std::sync::Mutex::new(json!({"connections": []})),
            health: std::sync::Mutex::new(json!({
                "config_state": {"pid": 4242},
                "uptime_secs": 120,
                "desync": {"post_hs_caps": 0, "adaptive_degradations": 0, "short_completed": 0}
            })),
            domains: std::sync::Mutex::new(json!({"domains": []})),
            probe_handler: std::sync::Mutex::new(Box::new(|req| {
                json!({
                    "host": req.get("host").and_then(Value::as_str).unwrap_or("video.test.local"),
                    "outcome": {
                        "ok": true,
                        "verified_32k": true,
                        "rx_wire_bytes": 32768,
                        "rx_app_bytes": 32768,
                        "rtt_ms": 48
                    }
                })
            })),
            put_status: std::sync::Mutex::new(204),
            failover_hits: std::sync::atomic::AtomicUsize::new(0),
            domains_hits: std::sync::atomic::AtomicUsize::new(0),
            probe_requests: std::sync::Mutex::new(Vec::new()),
            reset_requests: std::sync::Mutex::new(Vec::new()),
            put_requests: std::sync::Mutex::new(Vec::new()),
        })
    }

    async fn spawn(self: &Arc<Self>) -> (u16, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock desync clash");
        let port = listener.local_addr().unwrap().port();
        let state = Arc::clone(self);
        let handle = tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let st = Arc::clone(&state);
                tokio::spawn(async move {
                    let mut raw = Vec::with_capacity(2048);
                    let mut tmp = [0u8; 2048];
                    let Some(hdr_end) = (loop {
                        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            break Some(pos + 4);
                        }
                        let Ok(n) = sock.read(&mut tmp).await else {
                            break None;
                        };
                        if n == 0 || raw.len() > 131_072 {
                            break None;
                        }
                        raw.extend_from_slice(&tmp[..n]);
                    }) else {
                        return;
                    };
                    let hdr_str = String::from_utf8_lossy(&raw[..hdr_end]).to_string();
                    let first_line = hdr_str.lines().next().unwrap_or("");
                    let mut parts = first_line.split_whitespace();
                    let method = parts.next().unwrap_or("").to_string();
                    let raw_path = parts.next().unwrap_or("").to_string();
                    let path = raw_path.split('?').next().unwrap_or("").to_string();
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
                    while raw.len() < hdr_end + content_len {
                        let Ok(n) = sock.read(&mut tmp).await else {
                            break;
                        };
                        if n == 0 {
                            break;
                        }
                        raw.extend_from_slice(&tmp[..n]);
                    }
                    let body_slice = &raw[hdr_end..raw.len().min(hdr_end + content_len)];
                    let body_str = String::from_utf8_lossy(body_slice).to_string();

                    let (status_line, resp_body) = match (method.as_str(), path.as_str()) {
                        ("GET", "/proxies") => ("200 OK", st.proxies.lock().unwrap().to_string()),
                        ("GET", "/tachyon/failover") => {
                            st.failover_hits
                                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            ("200 OK", st.failover_resp.lock().unwrap().to_string())
                        }
                        ("GET", "/tachyon/anomalies") => {
                            ("200 OK", st.anomalies.lock().unwrap().to_string())
                        }
                        ("GET", "/tachyon/flight") => {
                            ("200 OK", st.flight.lock().unwrap().to_string())
                        }
                        ("GET", "/connections") => {
                            ("200 OK", st.connections.lock().unwrap().to_string())
                        }
                        ("GET", "/tachyon/health") => {
                            ("200 OK", st.health.lock().unwrap().to_string())
                        }
                        ("GET", "/tachyon/desync/domains") => {
                            st.domains_hits
                                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            ("200 OK", st.domains.lock().unwrap().to_string())
                        }
                        ("POST", "/tachyon/desync/probe") => {
                            let req_val: Value =
                                serde_json::from_str(&body_str).unwrap_or_else(|_| json!({}));
                            st.probe_requests.lock().unwrap().push(req_val.clone());
                            let out = (st.probe_handler.lock().unwrap())(&req_val);
                            ("200 OK", out.to_string())
                        }
                        ("POST", "/tachyon/outbound/reset") => {
                            let req_val: Value =
                                serde_json::from_str(&body_str).unwrap_or_else(|_| json!({}));
                            st.reset_requests.lock().unwrap().push(req_val);
                            ("200 OK", json!({"ok": true}).to_string())
                        }
                        ("PUT", p) if p.starts_with("/proxies/") => {
                            let sel_enc = p.trim_start_matches("/proxies/");
                            let sel = sel_enc.replace("%20", " ");
                            let req_val: Value =
                                serde_json::from_str(&body_str).unwrap_or_else(|_| json!({}));
                            let next_name = req_val
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            st.put_requests
                                .lock()
                                .unwrap()
                                .push((sel.clone(), next_name.clone()));
                            let code = *st.put_status.lock().unwrap();
                            if code == 200 || code == 204 {
                                let mut pguard = st.proxies.lock().unwrap();
                                if let Some(obj) = pguard
                                    .pointer_mut(&format!("/proxies/{sel}"))
                                    .and_then(Value::as_object_mut)
                                {
                                    obj.insert("now".to_string(), json!(next_name));
                                }
                                ("204 No Content", String::new())
                            } else {
                                (
                                    "500 Internal Server Error",
                                    json!({"error": "forced"}).to_string(),
                                )
                            }
                        }
                        _ => ("404 Not Found", "{}".to_string()),
                    };

                    let resp = format!(
                        "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        (port, handle)
    }
}

async fn setup_desync_test_env(
    prefix: &str,
    port: u16,
    enabled: bool,
    core_outbounds: Value,
    sections: Vec<crate::store::RoutingSection>,
) -> (std::path::PathBuf, Arc<AppState>, Arc<CoreManager>) {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_{prefix}_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).expect("create test dir");
    let cfg_file = dir.join("core-config.json");
    std::fs::write(
        &cfg_file,
        json!({
            "experimental": {
                "clash_api": {
                    "external_controller": format!("127.0.0.1:{port}"),
                    "secret": ""
                }
            },
            "outbounds": core_outbounds
        })
        .to_string(),
    )
    .expect("write core-config.json");

    let state = AppState::load_or_create(dir.join("tachyon.json")).expect("load state");
    {
        let mut d = state.data.write().await;
        d.settings.clash_api_addr = format!("127.0.0.1:{port}");
        d.settings.clash_api_secret.clear();
        d.settings.core_config_path = cfg_file.to_string_lossy().to_string();
        d.settings.priority_desync_degradation_failover = enabled;
        d.sections = sections;
    }
    state.live.write().await.core_running = true;
    CoreManager::invalidate_clash_cred_cache();
    let mgr = CoreManager::new(Arc::clone(&state));
    (dir, state, mgr)
}

fn base_sec_cfg(
    id: &str,
    bal_id: Option<&str>,
    active_selected_tag: &str,
) -> crate::store::RoutingSection {
    crate::store::RoutingSection {
        id: id.to_string(),
        enabled: true,
        label: format!("Sec {id}"),
        action: "proxy".to_string(),
        connection_type: "proxy".to_string(),
        balancer_refs: bal_id.into_iter().map(str::to_string).collect(),
        active_selected_tag: active_selected_tag.to_string(),
        ..Default::default()
    }
}

#[test]
fn test_parse_desync_telemetry_uses_chains_last_and_ignores_zero_speed() {
    let anomalies = json!({
        "hosts": [
            {
                "host": "video.test.local",
                "last_outbound": "desync-primary",
                "fail_count": 3,
                "stall_count": 2,
                "truncated_responses": 0,
                "last_err_class": "stall"
            }
        ]
    });
    let conns = json!({
        "connections": [
            {
                "id": "c1",
                "chains": ["direct", "sel-main", "desync-primary"],
                "downloadSpeed": 90_000u64,
                "upload": 512,
                "download": 16_384
            },
            {
                "id": "c2",
                "chains": ["sel-main", "wg-backup"],
                "downloadSpeed": 0u64
            },
            {
                "id": "c3",
                "chains": ["sel-main", "wg-backup-1"],
                "downloadSpeed": 500_000u64
            }
        ]
    });
    let tel = parse_desync_telemetry_from_anomalies_and_connections(Some(&anomalies), Some(&conns));
    let p = tel.get("desync-primary").expect("desync-primary parsed");
    assert!(is_node_desync_degraded(p));
    assert_eq!(p.stall_count, 2);
    let zero_b = tel.get("wg-backup").expect("wg-backup zero speed conn");
    assert!(zero_b.avg_throughput_bps.is_none());
    assert!(!is_node_desync_degraded(zero_b));
    let fast_b = tel.get("wg-backup-1").expect("wg-backup-1 parsed");
    assert!(fast_b.handshake_ok);
    assert!(!is_node_desync_degraded(fast_b));

    assert!(parse_iso8601_utc_millis("2026-12-09T01:00:00.500Z").is_some());
    assert_eq!(
        parse_iso8601_utc_millis("2026-12-09T01:00:01Z").unwrap()
            - parse_iso8601_utc_millis("2026-12-09T01:00:00Z").unwrap(),
        1_000
    );
    assert!(parse_iso8601_utc_millis("not-a-date").is_none());
}

#[test]
fn test_desync_probe_and_recovery_classification_and_recipe_lookup() {
    assert_eq!(
        classify_desync_probe_outcome(&json!({
            "host": "video.test.local",
            "outcome": {
                "ok": true,
                "verified_32k": true,
                "rx_wire_bytes": 32768,
                "rtt_ms": 50
            }
        })),
        DesyncProbeVerdict::Healthy
    );
    assert_eq!(
        classify_desync_probe_outcome(&json!({
            "host": "video.test.local",
            "outcome": {
                "ok": false,
                "block_reason": "cap_16k",
                "rx_wire_bytes": 16384
            }
        })),
        DesyncProbeVerdict::Degraded("cap_16k".to_string())
    );
    assert_eq!(
        classify_desync_probe_outcome(&json!({
            "host": "video.test.local",
            "outcome": {
                "ok": true,
                "verified_32k": false,
                "rx_app_bytes": 16384
            }
        })),
        DesyncProbeVerdict::Inconclusive
    );
    assert_eq!(
        classify_desync_probe_outcome(&json!({
            "host": "rr1---sn-test.cdn.test.local",
            "outcome": {
                "ok": false,
                "block_reason": "closed_short",
                "rtt_ms": 80
            }
        })),
        DesyncProbeVerdict::CleanMediaClosedShort
    );
    // Generic non-rr*---sn-* host returns Degraded until dynamically learned via >= 64 KiB bulk transfer
    let generic_short_probe = json!({
        "host": "media-edge-2.cdn.test.local",
        "outcome": {
            "ok": false,
            "block_reason": "closed_short",
            "rtt_ms": 80
        }
    });
    assert_eq!(
        classify_desync_probe_outcome(&generic_short_probe),
        DesyncProbeVerdict::Degraded("closed_short".to_string())
    );
    let mut bulk_hosts = HashSet::new();
    bulk_hosts.insert("media-edge-2.cdn.test.local".to_string());
    assert_eq!(
        classify_desync_probe_outcome_with_bulk_hosts(&generic_short_probe, &bulk_hosts),
        DesyncProbeVerdict::CleanMediaClosedShort
    );

    // Recovery after shaping treats Verified32k <204_800 B/s with rtt>=180 as still shaped
    assert!(matches!(
        classify_desync_recovery_probe_outcome(
            &json!({
                "outcome": {
                    "ok": true,
                    "verified_32k": true,
                    "rx_wire_bytes": 32768,
                    "rtt_ms": 280
                }
            }),
            "video.test.local",
            true,
            false
        ),
        DesyncProbeVerdict::Degraded(_)
    ));
    assert_eq!(
        classify_desync_recovery_probe_outcome(
            &json!({
                "outcome": {
                    "ok": true,
                    "verified_32k": true,
                    "rx_wire_bytes": 32768,
                    "rtt_ms": 40
                }
            }),
            "video.test.local",
            true,
            false
        ),
        DesyncProbeVerdict::Healthy
    );
    assert_eq!(
        classify_desync_recovery_probe_outcome(
            &json!({
                "outcome": {
                    "ok": false,
                    "block_reason": "closed_short",
                    "rtt_ms": 110
                }
            }),
            "rr1---sn-test.cdn.test.local",
            false,
            true
        ),
        DesyncProbeVerdict::Healthy
    );

    let domains = json!({
        "domains": [
            { "host": "test.local", "recipe_id": 10 },
            { "host": "video.test.local|edge", "recipe_id": 42 },
            { "host": "sub.video.test.local", "recipe_id": 99 }
        ]
    });
    assert_eq!(
        lookup_desync_recipe_id(Some(&domains), "video.test.local"),
        Some(42)
    );
    assert_eq!(
        lookup_desync_recipe_id(Some(&domains), "cdn.video.test.local"),
        Some(42)
    );
    assert_eq!(
        lookup_desync_recipe_id(Some(&domains), "api.test.local"),
        Some(10)
    );
    assert_eq!(
        lookup_desync_recipe_id(Some(&domains), "unrelated.example.invalid"),
        None
    );
}

#[tokio::test]
async fn test_desync_failover_fast_gate_and_topologies() {
    let _guard = desync_runtime_test_lock().lock().await;
    reset_priority_desync_runtime_state();
    let dir = std::env::temp_dir().join(format!(
        "tachyon_fast_gate_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg_file = dir.join("core.json");
    let write_cfg = |outbounds: Value| {
        std::fs::write(&cfg_file, json!({ "outbounds": outbounds }).to_string()).unwrap();
    };

    let bal_outbounds = json!([
        {"tag": "desync-primary", "type": "desync"},
        {"tag": "wg-backup", "type": "wireguard"},
        {"tag": "bal-s1-b1", "type": "urltest", "mode": "priority", "outbounds": ["desync-primary", "wg-backup"],
         "tiers": [["desync-primary"], ["wg-backup"]]},
        {"tag": "sel-s1", "type": "selector", "outbounds": ["bal-s1-b1", "wg-backup"], "default": "bal-s1-b1"}
    ]);
    write_cfg(bal_outbounds);

    let st = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
    let mgr = CoreManager::new(Arc::clone(&st));
    {
        let mut d = st.data.write().await;
        d.settings.core_config_path = cfg_file.to_string_lossy().to_string();
        d.settings.priority_desync_degradation_failover = false;
        d.sections = vec![base_sec_cfg("s1", Some("b1"), "bal-s1-b1")];
    }
    {
        let d = st.data.read().await;
        assert!(
            !mgr.check_desync_failover_fast_gate(&d),
            "disabled flag must fast-exit"
        );
    }
    st.data
        .write()
        .await
        .settings
        .priority_desync_degradation_failover = true;
    {
        let d = st.data.read().await;
        assert!(
            mgr.check_desync_failover_fast_gate(&d),
            "Topology 1 bal-* must be eligible"
        );
    }

    // Direct selector (Topology 2)
    write_cfg(json!([
        {"tag": "desync-primary", "type": "direct"},
        {"tag": "wg-backup-1", "type": "wireguard"},
        {"tag": "sel-s2", "type": "selector", "outbounds": ["desync-primary", "wg-backup-1"], "default": "desync-primary"}
    ]));
    {
        let mut d = st.data.write().await;
        d.sections = vec![base_sec_cfg("s2", None, "")];
    }
    {
        let d = st.data.read().await;
        assert!(
            mgr.check_desync_failover_fast_gate(&d),
            "Topology 2 direct sel-* must be eligible"
        );
    }
    // Manually pinned on backup -> not eligible
    {
        let mut d = st.data.write().await;
        d.sections = vec![base_sec_cfg("s2", None, "wg-backup-1")];
    }
    {
        let d = st.data.read().await;
        assert!(
            !mgr.check_desync_failover_fast_gate(&d),
            "manual backup pin must skip desync gate"
        );
    }

    reset_priority_desync_runtime_state();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_tick_priority_desync_failover_mock_clash_lifecycle() {
    Box::pin(async {
            let _clash_guard = CoreManager::test_clash_cred_lock().lock().await;
            let _guard = desync_runtime_test_lock().lock().await;
            reset_priority_desync_runtime_state();

            let proxies = json!({
                "proxies": {
                    "sel-sec": { "type": "Selector", "now": "bal-sec-auto-failover", "all": ["bal-sec-auto-failover", "wg-backup", "wg-backup-2"] },
                    "bal-sec-auto-failover": { "type": "URLTest", "now": "desync-primary", "all": ["desync-primary", "wg-backup", "wg-backup-2"] },
                    "desync-primary": { "type": "Direct", "alive": true, "history": [{"delay": 45}] },
                    "wg-backup": { "type": "WireGuard", "alive": true, "history": [{"delay": 35}] },
                    "wg-backup-2": { "type": "WireGuard", "alive": true, "history": [{"delay": 95}] }
                }
            });
            let failover = json!({
                "groups": [{
                    "tag": "bal-sec-auto-failover",
                    "mode": "priority",
                    "tiers": [["desync-primary"], ["wg-backup", "wg-backup-2"]],
                    "current": "desync-primary",
                    "selected": "desync-primary"
                }]
            });
            let mock = MockDesyncClash::new(proxies, failover);
            *mock.domains.lock().unwrap() = json!({
                "domains": [{ "host": "video.test.local", "recipe_id": 77 }]
            });
            let (port, srv) = mock.spawn().await;

            let outbounds = json!([
                {"tag": "desync-primary", "type": "desync"},
                {"tag": "wg-backup", "type": "wireguard"},
                {"tag": "wg-backup-2", "type": "wireguard"},
                {"tag": "bal-sec-auto-failover", "type": "urltest", "mode": "priority", "outbounds": ["desync-primary", "wg-backup", "wg-backup-2"],
                 "tiers": [["desync-primary"], ["wg-backup", "wg-backup-2"]]},
                {"tag": "sel-sec", "type": "selector", "outbounds": ["bal-sec-auto-failover", "wg-backup", "wg-backup-2"], "default": "bal-sec-auto-failover"}
            ]);
            let (dir, state, mgr) = setup_desync_test_env(
                "desync_life",
                port,
                true,
                outbounds,
                vec![base_sec_cfg("sec", None, "bal-sec-auto-failover")],
            )
            .await;

            // 1. Paused H2 keepalive at 16 KiB returns Verified32k -> cached in verified_idle_conns
            *mock.probe_handler.lock().unwrap() = Box::new(|req| {
                json!({
                    "host": req.get("host").and_then(Value::as_str).unwrap_or(""),
                    "outcome": {
                        "ok": true,
                        "verified_32k": true,
                        "rx_wire_bytes": 32768,
                        "rx_app_bytes": 32768,
                        "rtt_ms": 30
                    }
                })
            });
            *mock.connections.lock().unwrap() = json!({
                "connections": [{
                    "id": "idle-h2",
                    "chains": ["sel-sec", "bal-sec-auto-failover", "desync-primary"],
                    "upload": 600,
                    "download": 16384,
                    "start": "2026-12-09T01:00:00Z",
                    "metadata": { "host": "video.test.local", "destinationPort": "443" }
                }]
            });
            let t0 = 1_796_780_000i64;
            mgr.tick_priority_desync_failover_at(t0, t0 * 1000, 120).await;
            mgr.tick_priority_desync_failover_at(t0 + 3, (t0 + 3) * 1000, 120).await;
            assert_eq!(mock.probe_requests.lock().unwrap().len(), 1, "verified idle conn must cache and probe only once");
            assert_eq!(mock.probe_requests.lock().unwrap()[0]["recipe_id"], json!(77));
            assert!(active_desync_selector_overrides().is_empty());

            // 2. Cap16k suspect triggers failover on 2nd strike + resets stalled sockets with 5000ms threshold
            *mock.probe_handler.lock().unwrap() = Box::new(|req| {
                json!({
                    "host": req.get("host").and_then(Value::as_str).unwrap_or(""),
                    "outcome": {
                        "ok": false,
                        "block_reason": "cap_16k",
                        "rx_wire_bytes": 16384,
                        "rtt_ms": 95
                    }
                })
            });
            *mock.connections.lock().unwrap() = json!({
                "connections": [{
                    "id": "cap-conn",
                    "chains": ["sel-sec", "bal-sec-auto-failover", "desync-primary"],
                    "upload": 900,
                    "download": 16384,
                    "start": "2026-12-09T01:00:00Z",
                    "metadata": { "host": "video.test.local", "destinationPort": "443" }
                }]
            });
            mgr.tick_priority_desync_failover_at(t0 + 25, (t0 + 25) * 1000, 120).await;
            assert_eq!(mock.probe_requests.lock().unwrap().len(), 2, "Strike 1 probes fresh suspect");
            assert!(active_desync_selector_overrides().is_empty(), "Strike 1 must not switch yet");
            // Strike 2 confirm tick (>=1.2s later)
            mgr.tick_priority_desync_failover_at(t0 + 28, (t0 + 28) * 1000, 120).await;
            assert_eq!(
                mock.proxies.lock().unwrap().pointer("/proxies/sel-sec/now").and_then(Value::as_str),
                Some("wg-backup")
            );
            assert_eq!(state.data.read().await.sections[0].active_selected_tag, "bal-sec-auto-failover");
            assert_eq!(active_desync_selector_overrides().len(), 1);
            {
                let resets = mock.reset_requests.lock().unwrap();
                assert_eq!(resets.len(), 1);
                assert_eq!(resets[0]["tag"], json!("desync-primary"));
                assert_eq!(resets[0]["stalled_only_ms"], json!(5000));
            }

            // 3. Dead backup rotation (wg-backup alive=false -> switches to wg-backup-2)
            mock.proxies.lock().unwrap()["proxies"]["wg-backup"]["alive"] = json!(false);
            mgr.tick_priority_desync_failover_at(t0 + 40, (t0 + 40) * 1000, 120).await;
            assert_eq!(
                mock.proxies.lock().unwrap().pointer("/proxies/sel-sec/now").and_then(Value::as_str),
                Some("wg-backup-2")
            );

            // 4. Recovery after cooldown (2 healthy probes >= 15s apart, NO outbound reset on backup!)
            *mock.probe_handler.lock().unwrap() = Box::new(|req| {
                json!({
                    "host": req.get("host").and_then(Value::as_str).unwrap_or(""),
                    "outcome": {
                        "ok": true,
                        "verified_32k": true,
                        "rx_wire_bytes": 32768,
                        "rtt_ms": 40
                    }
                })
            });
            *mock.connections.lock().unwrap() = json!({ "connections": [] });
            mgr.tick_priority_desync_failover_at(t0 + 160, (t0 + 160) * 1000, 120).await;
            assert_eq!(
                mock.proxies.lock().unwrap().pointer("/proxies/sel-sec/now").and_then(Value::as_str),
                Some("wg-backup-2"),
                "first recovery check must not restore yet"
            );
            mgr.tick_priority_desync_failover_at(t0 + 178, (t0 + 178) * 1000, 120).await;
            assert_eq!(
                mock.proxies.lock().unwrap().pointer("/proxies/sel-sec/now").and_then(Value::as_str),
                Some("bal-sec-auto-failover")
            );
            assert!(active_desync_selector_overrides().is_empty());
            assert_eq!(mock.reset_requests.lock().unwrap().len(), 1, "recovery must NEVER reset backup sockets");

            // 5. FlightError + HTTP 500 PUT rollback + manual selection suppression + live tick method
            *mock.put_status.lock().unwrap() = 500;
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64;
            *mock.flight.lock().unwrap() = json!({
                "entries": [
                    {
                        "id": 91u64,
                        "timestamp_ms": now_ms - 500,
                        "status": "error",
                        "error_kind": "tcp_reset",
                        "outbound": "desync-primary",
                        "host": "video.test.local:443"
                    },
                    {
                        "id": 92u64,
                        "timestamp_ms": now_ms - 400,
                        "status": "error",
                        "error_kind": "tcp_reset",
                        "outbound": "desync-primary",
                        "host": "video.test.local:443"
                    }
                ]
            });
            *mock.probe_handler.lock().unwrap() = Box::new(|req| {
                json!({
                    "host": req.get("host").and_then(Value::as_str).unwrap_or(""),
                    "outcome": {
                        "ok": false,
                        "block_reason": "connect_err",
                        "rtt_ms": 350
                    }
                })
            });
            mgr.tick_priority_desync_failover().await;
            tokio::time::sleep(Duration::from_millis(50)).await;
            mgr.tick_priority_desync_failover_at(t0 + 500, (t0 + 500) * 1000, 120).await;
            assert!(active_desync_selector_overrides().is_empty(), "PUT 500 must roll back override");

            // Manual pin suppression
            *mock.put_status.lock().unwrap() = 204;
            mock.failover_resp.lock().unwrap()["groups"][0]["manual_selected"] = json!("desync-primary");
            mgr.tick_priority_desync_failover_at(t0 + 600, (t0 + 600) * 1000, 120).await;
            assert!(active_desync_selector_overrides().is_empty());

            srv.abort();
            reset_priority_desync_runtime_state();
            let _ = std::fs::remove_dir_all(&dir);
        })
        .await;
}

#[tokio::test]
async fn test_direct_selector_topology_and_reload_override_survival() {
    Box::pin(async {
            let _clash_guard = CoreManager::test_clash_cred_lock().lock().await;
            let _guard = desync_runtime_test_lock().lock().await;
            reset_priority_desync_runtime_state();

            let proxies = json!({
                "proxies": {
                    "sel-direct": { "type": "Selector", "now": "desync-primary", "all": ["desync-primary", "wg-backup-1", "wg-backup"] },
                    "desync-primary": { "type": "Direct", "alive": true },
                    "wg-backup-1": { "type": "WireGuard", "alive": true, "history": [{"delay": 45}] },
                    "wg-backup": { "type": "WireGuard", "alive": true, "history": [{"delay": 60}] }
                }
            });
            let mock = MockDesyncClash::new(proxies, json!({"groups": []}));
            *mock.domains.lock().unwrap() = json!({
                "domains": [{ "host": "video.test.local", "recipe_id": 5 }]
            });
            let (port, srv) = mock.spawn().await;

            let outbounds = json!([
                {"tag": "desync-primary", "type": "direct"},
                {"tag": "wg-backup-1", "type": "wireguard"},
                {"tag": "wg-backup", "type": "wireguard"},
                {"tag": "sel-direct", "type": "selector", "outbounds": ["desync-primary", "wg-backup-1", "wg-backup"], "default": "desync-primary"}
            ]);
            let (dir, state, mgr) = setup_desync_test_env(
                "desync_direct",
                port,
                true,
                outbounds,
                vec![base_sec_cfg("direct", None, "")],
            )
            .await;

            // Active Cap16k stall on direct selector -> fails over to wg-backup-1 with ZERO /tachyon/failover calls!
            *mock.probe_handler.lock().unwrap() = Box::new(|req| {
                json!({
                    "host": req.get("host").and_then(Value::as_str).unwrap_or(""),
                    "outcome": {
                        "ok": false,
                        "block_reason": "cap_16k",
                        "rx_wire_bytes": 16384,
                        "rtt_ms": 80
                    }
                })
            });
            *mock.connections.lock().unwrap() = json!({
                "connections": [{
                    "id": "dir-1",
                    "chains": ["sel-direct", "desync-primary"],
                    "upload": 800,
                    "download": 16384,
                    "start": "2026-12-09T01:00:00Z",
                    "metadata": { "host": "video.test.local", "destinationPort": "443" }
                }]
            });
            let t0 = 1_796_781_000i64;
            mgr.tick_priority_desync_failover_at(t0, t0 * 1000, 120).await;
            mgr.tick_priority_desync_failover_at(t0 + 3, (t0 + 3) * 1000, 120).await;
            assert_eq!(mock.failover_hits.load(std::sync::atomic::Ordering::SeqCst), 0, "Topology 2 must never query /tachyon/failover");
            assert_eq!(
                mock.proxies.lock().unwrap().pointer("/proxies/sel-direct/now").and_then(Value::as_str),
                Some("wg-backup-1")
            );
            assert_eq!(
                active_desync_selector_overrides(),
                vec![("direct".to_string(), "sel-direct".to_string(), "wg-backup-1".to_string())]
            );

            // Simulate in_place reload (e.g. dynamic pool update): sync + restore must preserve override and NOT persist backup into store/selector_state.json
            mgr.sync_active_selectors_from_runtime().await;
            assert_eq!(state.data.read().await.sections[0].active_selected_tag, "");
            // Simulate runtime resetting selector back to primary during reload, then restore_saved_selectors re-applies backup override
            mock.proxies.lock().unwrap()["proxies"]["sel-direct"]["now"] = json!("desync-primary");
            let store_snap = state.data.read().await.clone();
            mgr.restore_saved_selectors(&store_snap).await;
            assert_eq!(
                mock.proxies.lock().unwrap().pointer("/proxies/sel-direct/now").and_then(Value::as_str),
                Some("wg-backup-1")
            );

            // Recovery restores back to desync-primary
            *mock.probe_handler.lock().unwrap() = Box::new(|req| {
                json!({
                    "host": req.get("host").and_then(Value::as_str).unwrap_or(""),
                    "outcome": {
                        "ok": true,
                        "verified_32k": true,
                        "rx_wire_bytes": 32768,
                        "rtt_ms": 40
                    }
                })
            });
            *mock.connections.lock().unwrap() = json!({ "connections": [] });
            mgr.tick_priority_desync_failover_at(t0 + 130, (t0 + 130) * 1000, 120).await;
            mgr.tick_priority_desync_failover_at(t0 + 148, (t0 + 148) * 1000, 120).await;
            assert_eq!(
                mock.proxies.lock().unwrap().pointer("/proxies/sel-direct/now").and_then(Value::as_str),
                Some("desync-primary")
            );
            assert!(active_desync_selector_overrides().is_empty());

            srv.abort();
            reset_priority_desync_runtime_state();
            let _ = std::fs::remove_dir_all(&dir);
        })
        .await;
}

#[tokio::test]
async fn test_evening_shaping_active_demand_and_recovery_throttle() {
    Box::pin(async {
            let _clash_guard = CoreManager::test_clash_cred_lock().lock().await;
            let _guard = desync_runtime_test_lock().lock().await;
            reset_priority_desync_runtime_state();

            let proxies = json!({
                "proxies": {
                    "sel-shape": { "type": "Selector", "now": "desync-primary", "all": ["desync-primary", "wg-backup"] },
                    "desync-primary": { "type": "Direct", "alive": true },
                    "wg-backup": { "type": "WireGuard", "alive": true, "history": [{"delay": 50}] }
                }
            });
            let mock = MockDesyncClash::new(proxies, json!({"groups": []}));
            let (port, srv) = mock.spawn().await;
            let outbounds = json!([
                {"tag": "desync-primary", "type": "direct"},
                {"tag": "wg-backup", "type": "wireguard"},
                {"tag": "sel-shape", "type": "selector", "outbounds": ["desync-primary", "wg-backup"], "default": "desync-primary"}
            ]);
            let (dir, _state, mgr) = setup_desync_test_env(
                "desync_shape",
                port,
                true,
                outbounds,
                vec![base_sec_cfg("shape", None, "desync-primary")],
            )
            .await;

            // Even if confirm probe returns Verified32k (32 KiB fast), shaping goodput <262_144 B/s MUST NOT be vetoed!
            let t0 = 1_796_782_000i64;
            // Tick 0: initialize window
            *mock.connections.lock().unwrap() = json!({
                "connections": [{
                    "id": "sh-1",
                    "chains": ["sel-shape", "desync-primary"],
                    "upload": 2000,
                    "download": 50_000,
                    "start": "2026-12-09T01:00:00Z",
                    "metadata": { "host": "video.test.local", "destinationPort": "443" }
                }]
            });
            mgr.tick_priority_desync_failover_at(t0, t0 * 1000, 120).await;

            // Tick 1 (+3s): +360_000 B/s (>=307_200 healthy bulk -> no shaping strike)
            *mock.connections.lock().unwrap() = json!({
                "connections": [{
                    "id": "sh-1",
                    "chains": ["sel-shape", "desync-primary"],
                    "upload": 2000,
                    "download": 1_250_000,
                    "start": "2026-12-09T01:00:00Z",
                    "metadata": { "host": "video.test.local", "destinationPort": "443" }
                }]
            });
            mgr.tick_priority_desync_failover_at(t0 + 3, (t0 + 3) * 1000, 120).await;
            assert!(active_desync_selector_overrides().is_empty());

            // Ticks 2 & 3: +150_000 bytes over 3s (~50 KiB/s < 262_144) on Strike 1 & Strike 2 -> triggers failover despite Verified32k!
            *mock.connections.lock().unwrap() = json!({
                "connections": [{
                    "id": "sh-1",
                    "chains": ["sel-shape", "desync-primary"],
                    "upload": 2000,
                    "download": 1_400_000,
                    "start": "2026-12-09T01:00:00Z",
                    "metadata": { "host": "video.test.local", "destinationPort": "443" }
                }]
            });
            mgr.tick_priority_desync_failover_at(t0 + 6, (t0 + 6) * 1000, 120).await;
            *mock.connections.lock().unwrap() = json!({
                "connections": [{
                    "id": "sh-1",
                    "chains": ["sel-shape", "desync-primary"],
                    "upload": 2000,
                    "download": 1_550_000,
                    "start": "2026-12-09T01:00:00Z",
                    "metadata": { "host": "video.test.local", "destinationPort": "443" }
                }]
            });
            mgr.tick_priority_desync_failover_at(t0 + 9, (t0 + 9) * 1000, 120).await;
            assert_eq!(
                mock.proxies.lock().unwrap().pointer("/proxies/sel-shape/now").and_then(Value::as_str),
                Some("wg-backup")
            );

            // Recovery after cooldown: slow Verified32k (32768 B / 260 ms ~= 126 KiB/s < 204_800 && rtt>=180) holds backup!
            *mock.probe_handler.lock().unwrap() = Box::new(|req| {
                json!({
                    "host": req.get("host").and_then(Value::as_str).unwrap_or(""),
                    "outcome": {
                        "ok": true,
                        "verified_32k": true,
                        "rx_wire_bytes": 32768,
                        "rtt_ms": 260
                    }
                })
            });
            *mock.connections.lock().unwrap() = json!({ "connections": [] });
            mgr.tick_priority_desync_failover_at(t0 + 135, (t0 + 135) * 1000, 120).await;
            mgr.tick_priority_desync_failover_at(t0 + 153, (t0 + 153) * 1000, 120).await;
            assert_eq!(
                mock.proxies.lock().unwrap().pointer("/proxies/sel-shape/now").and_then(Value::as_str),
                Some("wg-backup"),
                "shaped recovery probe must NOT restore desync"
            );

            // Unshaped fast Verified32k restores desync
            *mock.probe_handler.lock().unwrap() = Box::new(|req| {
                json!({
                    "host": req.get("host").and_then(Value::as_str).unwrap_or(""),
                    "outcome": {
                        "ok": true,
                        "verified_32k": true,
                        "rx_wire_bytes": 32768,
                        "rtt_ms": 45
                    }
                })
            });
            mgr.tick_priority_desync_failover_at(t0 + 170, (t0 + 170) * 1000, 120).await;
            mgr.tick_priority_desync_failover_at(t0 + 188, (t0 + 188) * 1000, 120).await;
            assert_eq!(
                mock.proxies.lock().unwrap().pointer("/proxies/sel-shape/now").and_then(Value::as_str),
                Some("desync-primary")
            );

            srv.abort();
            reset_priority_desync_runtime_state();
            let _ = std::fs::remove_dir_all(&dir);
        })
        .await;
}

#[tokio::test]
async fn test_media_edge_closed_short_immunity_and_media_only_recovery() {
    Box::pin(async {
            let _clash_guard = CoreManager::test_clash_cred_lock().lock().await;
            let _guard = desync_runtime_test_lock().lock().await;
            reset_priority_desync_runtime_state();

            let proxies = json!({
                "proxies": {
                    "sel-media-edge": { "type": "Selector", "now": "desync-primary", "all": ["desync-primary", "wg-backup"] },
                    "desync-primary": { "type": "Direct", "alive": true },
                    "wg-backup": { "type": "WireGuard", "alive": true, "history": [{"delay": 50}] }
                }
            });
            let mock = MockDesyncClash::new(proxies, json!({"groups": []}));
            *mock.probe_handler.lock().unwrap() = Box::new(|req| {
                json!({
                    "host": req.get("host").and_then(Value::as_str).unwrap_or(""),
                    "outcome": {
                        "ok": false,
                        "block_reason": "closed_short",
                        "rtt_ms": 65
                    }
                })
            });
            let (port, srv) = mock.spawn().await;
            let outbounds = json!([
                {"tag": "desync-primary", "type": "direct"},
                {"tag": "wg-backup", "type": "wireguard"},
                {"tag": "sel-media-edge", "type": "selector", "outbounds": ["desync-primary", "wg-backup"], "default": "desync-primary"}
            ]);
            let (dir, _state, mgr) = setup_desync_test_env(
                "desync_media_edge",
                port,
                true,
                outbounds,
                vec![base_sec_cfg("media-edge", None, "desync-primary")],
            )
            .await;

            let t0 = 1_796_783_000i64;
            *mock.connections.lock().unwrap() = json!({
                "connections": [{
                    "id": "media-edge-1",
                    "chains": ["sel-media-edge", "desync-primary"],
                    "upload": 512,
                    "download": 18_000,
                    "start": "2026-12-09T01:00:00Z",
                    "metadata": { "host": "rr1---sn-test.cdn.test.local", "destinationPort": "443" }
                }]
            });
            for step in [0i64, 3, 6, 9] {
                mgr.tick_priority_desync_failover_at(t0 + step, (t0 + step) * 1000, 120).await;
            }
            assert!(active_desync_selector_overrides().is_empty(), "media-edge clean ClosedShort must never fail over");
            assert_eq!(mock.probe_requests.lock().unwrap().len(), 1, "clean media ClosedShort idle socket must be cached");

            // Dynamic verified_bulk_hosts heuristic: a non-rr*---sn-* CDN host that transferred >= 65_536 bytes
            // over desync is tracked dynamically and also treated as CleanMediaClosedShort on bare GET /.
            *mock.connections.lock().unwrap() = json!({
                "connections": [
                    {
                        "id": "bulk-cdn-1",
                        "chains": ["sel-media-edge", "desync-primary"],
                        "upload": 512,
                        "download": 98_304,
                        "start": "2026-12-09T01:00:00Z",
                        "metadata": { "host": "edge-dyn.cdn.test.local", "destinationPort": "443" }
                    },
                    {
                        "id": "idle-dyn-1",
                        "chains": ["sel-media-edge", "desync-primary"],
                        "upload": 512,
                        "download": 18_000,
                        "start": "2026-12-09T01:00:00Z",
                        "metadata": { "host": "edge-dyn.cdn.test.local", "destinationPort": "443" }
                    }
                ]
            });
            for step in [12i64, 15] {
                mgr.tick_priority_desync_failover_at(t0 + step, (t0 + step) * 1000, 120).await;
            }
            assert!(
                active_desync_selector_overrides().is_empty(),
                "dynamic verified_bulk_hosts CDN host returning fast ClosedShort must never fail over"
            );
            {
                let tr = desync_telemetry_tracker().lock().unwrap();
                assert!(tr.verified_bulk_hosts.contains("edge-dyn.cdn.test.local"));
                assert!(tr.verified_bulk_hosts.len() <= DESYNC_VERIFIED_BULK_HOSTS_CAP);
            }

            // Force failover via flight connect_err when only media host is known -> recovery must NOT deadlock on clean ClosedShort!
            *mock.domains.lock().unwrap() = json!({
                "domains": [{ "host": "rr1---sn-test.cdn.test.local", "recipe_id": 12 }]
            });
            *mock.flight.lock().unwrap() = json!({
                "entries": [
                    {
                        "id": 500u64,
                        "timestamp_ms": (t0 + 20) * 1000,
                        "status": "error",
                        "error_kind": "eof_early",
                        "outbound": "desync-primary",
                        "host": "rr1---sn-test.cdn.test.local:443"
                    },
                    {
                        "id": 501u64,
                        "timestamp_ms": (t0 + 20) * 1000 + 50,
                        "status": "error",
                        "error_kind": "eof_early",
                        "outbound": "desync-primary",
                        "host": "rr1---sn-test.cdn.test.local:443"
                    }
                ]
            });
            *mock.probe_handler.lock().unwrap() = Box::new(|req| {
                json!({
                    "host": req.get("host").and_then(Value::as_str).unwrap_or(""),
                    "outcome": {
                        "ok": false,
                        "block_reason": "connect_err",
                        "rtt_ms": 200
                    }
                })
            });
            mgr.tick_priority_desync_failover_at(t0 + 20, (t0 + 20) * 1000, 120).await;
            mgr.tick_priority_desync_failover_at(t0 + 23, (t0 + 23) * 1000, 120).await;
            assert_eq!(
                mock.proxies.lock().unwrap().pointer("/proxies/sel-media-edge/now").and_then(Value::as_str),
                Some("wg-backup")
            );

            // Recovery returns clean fast ClosedShort with 0 new health degradations -> must recover cleanly
            *mock.probe_handler.lock().unwrap() = Box::new(|req| {
                json!({
                    "host": req.get("host").and_then(Value::as_str).unwrap_or(""),
                    "outcome": {
                        "ok": false,
                        "block_reason": "closed_short",
                        "rtt_ms": 75
                    }
                })
            });
            *mock.connections.lock().unwrap() = json!({ "connections": [] });
            mgr.tick_priority_desync_failover_at(t0 + 150, (t0 + 150) * 1000, 120).await;
            mgr.tick_priority_desync_failover_at(t0 + 168, (t0 + 168) * 1000, 120).await;
            assert_eq!(
                mock.proxies.lock().unwrap().pointer("/proxies/sel-media-edge/now").and_then(Value::as_str),
                Some("desync-primary"),
                "media-only recovery with clean ClosedShort must not deadlock"
            );

            // Verify verified_bulk_hosts stays bounded <= 128 entries
            {
                let mut tr_guard = desync_telemetry_tracker().lock().unwrap();
                let tr = &mut *tr_guard;
                for i in 0..200 {
                    record_verified_bulk_host(
                        &mut tr.verified_bulk_hosts,
                        &mut tr.verified_bulk_order,
                        &format!("edge-{i}.cdn.test.local"),
                    );
                }
                assert_eq!(tr.verified_bulk_hosts.len(), DESYNC_VERIFIED_BULK_HOSTS_CAP);
                assert_eq!(tr.verified_bulk_order.len(), DESYNC_VERIFIED_BULK_HOSTS_CAP);
                assert!(!tr.verified_bulk_hosts.contains("edge-0.cdn.test.local"));
                assert!(tr.verified_bulk_hosts.contains("edge-199.cdn.test.local"));
            }

            srv.abort();
            reset_priority_desync_runtime_state();
            let _ = std::fs::remove_dir_all(&dir);
        })
        .await;
}

#[tokio::test]
async fn test_stepped_quarantine_and_idle_window_recovery() {
    Box::pin(async {
            let _clash_guard = CoreManager::test_clash_cred_lock().lock().await;
            let _guard = desync_runtime_test_lock().lock().await;
            reset_priority_desync_runtime_state();

            let proxies = json!({
                "proxies": {
                    "sel-lad": { "type": "Selector", "now": "desync-primary", "all": ["desync-primary", "wg-backup"] },
                    "desync-primary": { "type": "Direct", "alive": true },
                    "wg-backup": { "type": "WireGuard", "alive": true, "history": [{"delay": 40}] }
                }
            });
            let mock = MockDesyncClash::new(proxies, json!({"groups": []}));
            *mock.domains.lock().unwrap() = json!({
                "domains": [{ "host": "video.test.local", "recipe_id": 8 }]
            });
            let (port, srv) = mock.spawn().await;
            let outbounds = json!([
                {"tag": "desync-primary", "type": "direct"},
                {"tag": "wg-backup", "type": "wireguard"},
                {"tag": "sel-lad", "type": "selector", "outbounds": ["desync-primary", "wg-backup"], "default": "desync-primary"}
            ]);
            let (dir, _state, mgr) = setup_desync_test_env(
                "desync_ladder",
                port,
                true,
                outbounds,
                vec![base_sec_cfg("lad", None, "desync-primary")],
            )
            .await;

            async fn trigger_cap_failover(
                base_t: i64,
                fid: u64,
                mock_c: &MockDesyncClash,
                mgr_c: &CoreManager,
            ) {
                *mock_c.probe_handler.lock().unwrap() = Box::new(|req| {
                    json!({
                        "host": req.get("host").and_then(Value::as_str).unwrap_or(""),
                        "outcome": {
                            "ok": false,
                            "block_reason": "cap_16k",
                            "rx_wire_bytes": 16384,
                            "rtt_ms": 90
                        }
                    })
                });
                *mock_c.flight.lock().unwrap() = json!({
                    "entries": [
                        {
                            "id": fid * 2,
                            "timestamp_ms": base_t * 1000,
                            "status": "error",
                            "error_kind": "tcp_reset",
                            "outbound": "desync-primary",
                            "host": "video.test.local:443"
                        },
                        {
                            "id": fid * 2 + 1,
                            "timestamp_ms": base_t * 1000 + 50,
                            "status": "error",
                            "error_kind": "tcp_reset",
                            "outbound": "desync-primary",
                            "host": "video.test.local:443"
                        }
                    ]
                });
                mgr_c.tick_priority_desync_failover_with_ladder_at(base_t, base_t * 1000).await;
                mgr_c.tick_priority_desync_failover_with_ladder_at(base_t + 3, (base_t + 3) * 1000).await;
                *mock_c.flight.lock().unwrap() = json!({"entries": []});
            }

            let t0 = 1_796_784_000i64;
            // Step 0: 120s quarantine + Idle-Window recovery deferral
            trigger_cap_failover(t0, 10, &mock, &mgr).await;
            assert_eq!(mock.proxies.lock().unwrap().pointer("/proxies/sel-lad/now").and_then(Value::as_str), Some("wg-backup"));

            // Not ready at +110s
            *mock.probe_handler.lock().unwrap() = Box::new(|_| json!({"outcome": {"ok": true, "verified_32k": true, "rx_wire_bytes": 32768, "rtt_ms": 30}}));
            mgr.tick_priority_desync_failover_with_ladder_at(t0 + 110, (t0 + 110) * 1000).await;
            assert_eq!(mock.proxies.lock().unwrap().pointer("/proxies/sel-lad/now").and_then(Value::as_str), Some("wg-backup"));

            // Passes 2 healthy probes at +125s and +142s while backup has active stream (>= 32 KiB/s) -> DEFER restore!
            *mock.connections.lock().unwrap() = json!({
                "connections": [{
                    "id": "bk-stream",
                    "chains": ["sel-lad", "wg-backup"],
                    "download": 100_000,
                    "start": "2026-12-09T01:00:00Z"
                }]
            });
            mgr.tick_priority_desync_failover_with_ladder_at(t0 + 125, (t0 + 125) * 1000).await;
            *mock.connections.lock().unwrap() = json!({
                "connections": [{
                    "id": "bk-stream",
                    "chains": ["sel-lad", "wg-backup"],
                    "download": 1_500_000,
                    "start": "2026-12-09T01:00:00Z"
                }]
            });
            mgr.tick_priority_desync_failover_with_ladder_at(t0 + 142, (t0 + 142) * 1000).await;
            assert_eq!(
                mock.proxies.lock().unwrap().pointer("/proxies/sel-lad/now").and_then(Value::as_str),
                Some("wg-backup"),
                "active backup download must defer switchback"
            );

            // Backup stream goes idle for 2 consecutive 3s ticks -> restores primary
            *mock.connections.lock().unwrap() = json!({ "connections": [] });
            mgr.tick_priority_desync_failover_with_ladder_at(t0 + 145, (t0 + 145) * 1000).await;
            assert_eq!(mock.proxies.lock().unwrap().pointer("/proxies/sel-lad/now").and_then(Value::as_str), Some("wg-backup"));
            mgr.tick_priority_desync_failover_with_ladder_at(t0 + 148, (t0 + 148) * 1000).await;
            assert_eq!(mock.proxies.lock().unwrap().pointer("/proxies/sel-lad/now").and_then(Value::as_str), Some("desync-primary"));

            // Repeat failover within 1800s -> steps up to Step 1 (900s)
            trigger_cap_failover(t0 + 200, 11, &mock, &mgr).await;
            *mock.probe_handler.lock().unwrap() = Box::new(|_| json!({"outcome": {"ok": true, "verified_32k": true, "rx_wire_bytes": 32768, "rtt_ms": 30}}));
            // At +350s (150s < 900s), must STILL stay quarantined!
            mgr.tick_priority_desync_failover_with_ladder_at(t0 + 350, (t0 + 350) * 1000).await;
            mgr.tick_priority_desync_failover_with_ladder_at(t0 + 370, (t0 + 370) * 1000).await;
            assert_eq!(mock.proxies.lock().unwrap().pointer("/proxies/sel-lad/now").and_then(Value::as_str), Some("wg-backup"));

            // After >=900s (+1110s, +1128s, +1131s, +1134s), recovers to desync-primary
            for dt in [1110i64, 1128, 1131, 1134] {
                mgr.tick_priority_desync_failover_with_ladder_at(t0 + dt, (t0 + dt) * 1000).await;
            }
            assert_eq!(mock.proxies.lock().unwrap().pointer("/proxies/sel-lad/now").and_then(Value::as_str), Some("desync-primary"));

            srv.abort();
            reset_priority_desync_runtime_state();
            let _ = std::fs::remove_dir_all(&dir);
        })
        .await;
}

#[tokio::test]
async fn test_generic_backup_ranking_and_intra_quarantine_rotation() {
    Box::pin(async {
            let _clash_guard = CoreManager::test_clash_cred_lock().lock().await;
            let _guard = desync_runtime_test_lock().lock().await;
            reset_priority_desync_runtime_state();

            let proxies = json!({
                "proxies": {
                    "sel-rank": {
                        "type": "Selector",
                        "now": "bal-rank-auto-failover",
                        "all": [
                            "bal-rank-auto-failover",
                            "wg-tier2-slow",
                            "wg-tier2-dead",
                            "wg-tier2-tel-dead",
                            "wg-tier2-fast",
                            "wg-tier3-fast"
                        ]
                    },
                    "bal-rank-auto-failover": {
                        "type": "URLTest",
                        "now": "desync-primary",
                        "all": [
                            "desync-primary",
                            "wg-tier2-slow",
                            "wg-tier2-dead",
                            "wg-tier2-tel-dead",
                            "wg-tier2-fast",
                            "wg-tier3-fast"
                        ],
                        "telemetry": {
                            "wg-tier2-tel-dead": { "rtt_ms": 0, "loss_penalty_ms": 160, "quarantined": false }
                        }
                    },
                    "desync-primary": { "type": "Direct", "alive": true },
                    "wg-tier2-slow": { "type": "WireGuard", "alive": true, "history": [{"delay": 90}] },
                    "wg-tier2-dead": { "type": "WireGuard", "alive": false, "history": [{"delay": 5}] },
                    "wg-tier2-tel-dead": { "type": "WireGuard", "history": [] },
                    "wg-tier2-fast": { "type": "WireGuard", "alive": true, "history": [{"delay": 25}] },
                    "wg-tier3-fast": { "type": "WireGuard", "alive": true, "history": [{"delay": 8}] }
                }
            });
            let failover = json!({
                "groups": [{
                    "tag": "bal-rank-auto-failover",
                    "mode": "priority",
                    "tiers": [
                        ["desync-primary"],
                        ["wg-tier2-slow", "wg-tier2-dead", "wg-tier2-tel-dead", "wg-tier2-fast"],
                        ["wg-tier3-fast"]
                    ],
                    "current": "desync-primary",
                    "selected": "desync-primary"
                }]
            });
            let mock = MockDesyncClash::new(proxies, failover);
            *mock.domains.lock().unwrap() = json!({
                "domains": [{ "host": "video.test.local", "recipe_id": 3 }]
            });
            let (port, srv) = mock.spawn().await;
            let outbounds = json!([
                {"tag": "desync-primary", "type": "desync"},
                {"tag": "wg-tier2-slow", "type": "wireguard"},
                {"tag": "wg-tier2-dead", "type": "wireguard"},
                {"tag": "wg-tier2-tel-dead", "type": "wireguard"},
                {"tag": "wg-tier2-fast", "type": "wireguard"},
                {"tag": "wg-tier3-fast", "type": "wireguard"},
                {
                    "tag": "bal-rank-auto-failover",
                    "type": "urltest",
                    "mode": "priority",
                    "outbounds": ["desync-primary", "wg-tier2-slow", "wg-tier2-dead", "wg-tier2-tel-dead", "wg-tier2-fast", "wg-tier3-fast"],
                    "tiers": [
                        ["desync-primary"],
                        ["wg-tier2-slow", "wg-tier2-dead", "wg-tier2-tel-dead", "wg-tier2-fast"],
                        ["wg-tier3-fast"]
                    ]
                },
                {
                    "tag": "sel-rank",
                    "type": "selector",
                    "outbounds": ["bal-rank-auto-failover", "wg-tier2-slow", "wg-tier2-dead", "wg-tier2-tel-dead", "wg-tier2-fast", "wg-tier3-fast"],
                    "default": "bal-rank-auto-failover"
                }
            ]);
            let (dir, _state, mgr) = setup_desync_test_env(
                "desync_rank",
                port,
                true,
                outbounds,
                vec![base_sec_cfg("rank", None, "bal-rank-auto-failover")],
            )
            .await;

            let t0 = 1_796_785_000i64;
            *mock.probe_handler.lock().unwrap() = Box::new(|req| {
                json!({
                    "host": req.get("host").and_then(Value::as_str).unwrap_or(""),
                    "outcome": {
                        "ok": false,
                        "block_reason": "cap_16k",
                        "rx_wire_bytes": 16384,
                        "rtt_ms": 95
                    }
                })
            });
            *mock.connections.lock().unwrap() = json!({
                "connections": [{
                    "id": "rank-1",
                    "chains": ["sel-rank", "bal-rank-auto-failover", "desync-primary"],
                    "upload": 512,
                    "download": 16384,
                    "start": "2026-12-09T01:00:00Z",
                    "metadata": { "host": "video.test.local", "destinationPort": "443" }
                }]
            });
            mgr.tick_priority_desync_failover_with_ladder_at(t0, t0 * 1000).await;
            mgr.tick_priority_desync_failover_with_ladder_at(t0 + 3, (t0 + 3) * 1000).await;
            assert_eq!(
                mock.proxies.lock().unwrap().pointer("/proxies/sel-rank/now").and_then(Value::as_str),
                Some("wg-tier2-fast"),
                "must skip alive=false wg-tier2-dead, pick lowest delay in Tier 2, and prefer Tier 2 over faster Tier 3"
            );

            // Mid-quarantine (+30s): active backup becomes alive=false -> rotates to remaining live Tier 2 peer
            mock.proxies.lock().unwrap()["proxies"]["wg-tier2-fast"]["alive"] = json!(false);
            *mock.connections.lock().unwrap() = json!({ "connections": [] });
            *mock.probe_handler.lock().unwrap() = Box::new(|_| json!({"outcome": {"ok": true, "verified_32k": true, "rx_wire_bytes": 32768, "rtt_ms": 30}}));
            mgr.tick_priority_desync_failover_with_ladder_at(t0 + 30, (t0 + 30) * 1000).await;
            assert_eq!(
                mock.proxies.lock().unwrap().pointer("/proxies/sel-rank/now").and_then(Value::as_str),
                Some("wg-tier2-slow"),
                "must rotate intra-quarantine to next live Tier 2 backup when active backup becomes alive=false"
            );

            // Remaining quarantine is preserved (does NOT restore primary early at +60s)
            mgr.tick_priority_desync_failover_with_ladder_at(t0 + 60, (t0 + 60) * 1000).await;
            assert_eq!(
                mock.proxies.lock().unwrap().pointer("/proxies/sel-rank/now").and_then(Value::as_str),
                Some("wg-tier2-slow")
            );

            // Mid-quarantine (+75s): mark wg-tier2-slow quarantined in group telemetry -> rotates to Tier 3
            mock.proxies.lock().unwrap()["proxies"]["bal-rank-auto-failover"]["telemetry"]
                ["wg-tier2-slow"] = json!({ "quarantined": true });
            mgr.tick_priority_desync_failover_with_ladder_at(t0 + 75, (t0 + 75) * 1000).await;
            assert_eq!(
                mock.proxies.lock().unwrap().pointer("/proxies/sel-rank/now").and_then(Value::as_str),
                Some("wg-tier3-fast"),
                "quarantined backup must rotate intra-quarantine to live Tier 3 peer"
            );

            // Mid-quarantine (+90s): all backups dead -> restores primary group
            mock.proxies.lock().unwrap()["proxies"]["wg-tier3-fast"]["alive"] = json!(false);
            mgr.tick_priority_desync_failover_with_ladder_at(t0 + 90, (t0 + 90) * 1000).await;
            assert_eq!(
                mock.proxies.lock().unwrap().pointer("/proxies/sel-rank/now").and_then(Value::as_str),
                Some("bal-rank-auto-failover"),
                "must restore primary when no healthy backup remains"
            );
            assert!(active_desync_selector_overrides().is_empty());

            srv.abort();
            reset_priority_desync_runtime_state();
            let _ = std::fs::remove_dir_all(&dir);
        })
        .await;
}

#[test]
fn subscription_all_wrappers_and_encrypted_schemes_parity() {
    let target = "https://sub.example.com/feed?a=1";
    let enc = "https%3A%2F%2Fsub.example.com%2Ffeed%3Fa%3D1";
    for wrapped in [
        format!("happ://add/{target}"),
        format!("happ://import/{target}"),
        format!("happ://sub/{enc}"),
        format!("v2raytun://import/{enc}"),
        format!("v2raytun://add/{target}"),
        format!("incy://add/{target}"),
        format!("incy://import/{enc}"),
        format!("hiddify://import/{target}"),
        format!("hiddify://add/{target}"),
        format!("clash://install-config?url={enc}"),
        format!("clashmeta://install-config?url={enc}"),
        format!("clash-verge://install-config?url={enc}"),
        format!("mihomo://install-config?url={enc}"),
        format!("flclash://install-config?url={enc}"),
        format!("karing://install-config?url={enc}"),
        format!("sing-box://import-remote-profile?url={enc}"),
        format!("v2rayng://install-config?url={enc}"),
        format!("v2rayng://install-sub?url={enc}"),
        format!("v2rayng://import/{target}"),
        format!("v2rayn://install-sub?url={enc}"),
        format!("shadowrocket://add/{enc}"),
        format!("streisand://import/{target}"),
        format!("nekobox://install-config?url={enc}"),
        format!("nekobox://import/{target}"),
        format!("amnezia://import/{target}"),
        format!("sub://{target}"),
        "ssconf://sub.example.com/feed?a=1".to_string(),
    ] {
        assert!(
            CoreManager::is_remote_or_wrapper_sub_entry(&wrapped),
            "is_remote_or_wrapper_sub_entry failed for {wrapped}"
        );
    }

    for enc_scheme in [
        "happ://crypt/abc",
        "happ://crypt2/abc",
        "happ://crypt3/abc",
        "happ://crypt4/abc",
        "happ://crypt5/abc",
        "crypt/abc",
        "crypt4/abc",
        "crypt5/abc",
        "v2raytun://crypt/abc",
        "incy://crypt1/abc",
    ] {
        assert!(
            CoreManager::is_remote_or_wrapper_sub_entry(enc_scheme),
            "encrypted link rejected by is_remote_or_wrapper_sub_entry: {enc_scheme}"
        );
    }
}

#[tokio::test]
async fn test_subscription_guard_yaml_persists_and_clears_without_flash_churn() {
    let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
    let dir = std::env::temp_dir().join(format!(
        "tachyon_sub_guard_yaml_{}_{}",
        std::process::id(),
        crate::crypto_gen::generate_hex(4)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let sub_file = dir.join("sub.txt");
    let valid_body = concat!(
        "vless://11111111-1111-1111-1111-111111111111@203.0.113.20:443?encryption=none#Node-1\n",
        "vless://22222222-2222-2222-2222-222222222222@203.0.113.21:443?encryption=none#Node-2\n",
        "vless://33333333-3333-3333-3333-333333333333@203.0.113.22:443?encryption=none#Node-3\n",
        "vless://44444444-4444-4444-4444-444444444444@203.0.113.23:443?encryption=none#Node-4\n",
    );
    std::fs::write(&sub_file, valid_body).expect("write valid sub");

    let Some(test_core_bin) = CoreManager::find_test_core_bin() else {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    };
    let yaml_path = dir.join("tachyon.yaml");
    let state = AppState::load_or_create(&yaml_path).expect("load yaml state");
    {
        let mut d = state.data.write().await;
        d.settings.core_config_path = dir.join("tachyon-core.json").to_string_lossy().to_string();
        d.settings.core_bin_path = test_core_bin;
        d.outbound_sources.push(crate::store::OutboundSource {
            id: "sub_yaml_guard".to_string(),
            enabled: true,
            name: "YamlGuardSub".to_string(),
            source_type: "subscription".to_string(),
            subscription_urls: vec![sub_file.to_string_lossy().to_string()],
            ..Default::default()
        });
        d.sections[0].enabled = true;
        d.sections[0].outbound_source_refs = vec!["sub_yaml_guard".to_string()];
        d.sections[0].active_selected_tag = "Node-2".to_string();
    }
    let base = { state.data.read().await.clone() };
    transaction::commit_transaction(&state, base)
        .await
        .expect("seed yaml");

    let mgr = Arc::new(CoreManager::new(Arc::clone(&state)));
    mgr.set_manual_stop(true);
    assert_eq!(
        mgr.refresh_subscription_source("sub_yaml_guard")
            .await
            .unwrap(),
        1
    );
    let seeded_yaml = std::fs::read(&yaml_path).expect("read seeded tachyon.yaml");

    // Corrupt shrink keeps LKG cached_nodes and records guard fields without writing tachyon.yaml.
    std::fs::write(
            &sub_file,
            concat!(
                "vless://11111111-1111-1111-1111-111111111111@203.0.113.20:443?encryption=none#Node-1\n",
                "bad-line-1\n",
                "bad-line-2\n",
                "bad-line-3\n",
            ),
        )
        .expect("write corrupt sub");
    assert_eq!(
        mgr.refresh_subscription_source("sub_yaml_guard")
            .await
            .unwrap(),
        0
    );
    assert_eq!(std::fs::read(&yaml_path).unwrap(), seeded_yaml);

    // Explicit save persists sub_guard_* into tachyon.yaml across cold reload.
    assert!(state.save().await.unwrap());
    let guarded_yaml = std::fs::read_to_string(&yaml_path).unwrap();
    assert!(guarded_yaml.contains("kept_lkg_partial_shrink"));
    let reloaded = AppState::load_or_create(&yaml_path).expect("reload guarded yaml");
    {
        let d = reloaded.data.read().await;
        let src = d
            .outbound_sources
            .iter()
            .find(|s| s.id == "sub_yaml_guard")
            .unwrap();
        assert_eq!(src.cached_nodes.len(), 4);
        assert_eq!(src.sub_guard_status, "kept_lkg_partial_shrink");
        #[cfg(feature = "monitoring-full")]
        assert!(!src.sub_impacted_sections.is_empty());
    }

    // Subsequent clean refresh persists cleared guard fields back into tachyon.yaml.
    std::fs::write(&sub_file, valid_body).expect("restore valid sub");
    let mgr2 = Arc::new(CoreManager::new(Arc::clone(&reloaded)));
    mgr2.set_manual_stop(true);
    assert_eq!(
        mgr2.refresh_subscription_source("sub_yaml_guard")
            .await
            .unwrap(),
        1
    );
    let cleared_yaml = std::fs::read_to_string(&yaml_path).unwrap();
    assert!(!cleared_yaml.contains("sub_guard_status"));
    assert!(!cleared_yaml.contains("sub_guard_reason"));
    assert!(!cleared_yaml.contains("sub_impacted_sections"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "monitoring-full")]
#[tokio::test]
async fn test_core_mgr_restore_sync_and_select_override_isolation() {
    Box::pin(async {
            let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
            let _clash_guard = CoreManager::test_clash_cred_lock().lock().await;
            let dir = std::env::temp_dir().join(format!(
                "tachyon_cm_ov_test_{}_{:08x}",
                std::process::id(),
                rand::random::<u32>()
            ));
            std::fs::create_dir_all(&dir).expect("create temp dir");
            let sec_id = format!("cm_ov_{}_{:06x}", std::process::id(), rand::random::<u32>());

            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind mock clash");
            let port = listener.local_addr().unwrap().port();
            let now_tag = Arc::new(std::sync::Mutex::new("Node-Base".to_string()));
            let now_srv = Arc::clone(&now_tag);
            let sec_srv = sec_id.clone();
            let srv = tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                while let Ok((mut sock, _)) = listener.accept().await {
                    let now_srv = Arc::clone(&now_srv);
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
                            let cur = now_srv.lock().unwrap().clone();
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
                            tokio::time::sleep(Duration::from_millis(15)).await;
                            if let Ok(v) = serde_json::from_str::<Value>(&raw_body)
                                && let Some(next_name) = v.get("name").and_then(Value::as_str)
                            {
                                *now_srv.lock().unwrap() = next_name.to_string();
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
                d.outbound_sources = vec![crate::store::OutboundSource {
                    id: "src_cm".to_string(),
                    enabled: true,
                    name: "CmNodes".to_string(),
                    source_type: "proxy_links".to_string(),
                    proxy_links: vec![
                        "vless://11111111-2222-4333-8444-555555555555@198.51.100.10:443#Node-Base"
                            .to_string(),
                        "vless://11111111-2222-4333-8444-555555555555@198.51.100.11:443#Node-JP"
                            .to_string(),
                        "vless://11111111-2222-4333-8444-555555555555@198.51.100.12:443#Node-US"
                            .to_string(),
                    ],
                    cached_nodes: [
                        ("Node-Base", "198.51.100.10"),
                        ("Node-JP", "198.51.100.11"),
                        ("Node-US", "198.51.100.12"),
                    ]
                    .into_iter()
                    .map(|(tag, ip)| crate::store::ParsedProxyNode {
                        tag: tag.to_string(),
                        protocol: "vless".to_string(),
                        server: ip.to_string(),
                        server_port: 443,
                        raw_uri: format!("vless://11111111-2222-4333-8444-555555555555@{ip}:443#{tag}"),
                        outbound_json: json!({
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
                    label: "CmSec".to_string(),
                    action: "proxy".to_string(),
                    connection_type: "proxy".to_string(),
                    outbound_source_refs: vec!["src_cm".to_string()],
                    active_selected_tag: "Node-Base".to_string(),
                    ..Default::default()
                }];
            }
            state.live.write().await.core_running = true;
            CoreManager::invalidate_clash_cred_cache();
            let mgr = CoreManager::new(Arc::clone(&state));

            crate::temp_overrides::set_temp_override(&mgr, &sec_id, "Node-JP", 300, "cm_test")
                .await
                .expect("set temp override");
            assert_eq!(*now_tag.lock().unwrap(), "Node-JP");
            assert_eq!(
                state.data.read().await.sections[0].active_selected_tag,
                "Node-Base"
            );

            // 1. sync_active_selectors_from_runtime must NOT overwrite flash baseline with active temp target.
            boxed_fut(|| mgr.sync_active_selectors_from_runtime()).await;
            assert_eq!(
                state.data.read().await.sections[0].active_selected_tag,
                "Node-Base"
            );

            // 2. Simulate core restart falling back to Node-Base; restore_saved_selectors restores Node-JP.
            *now_tag.lock().unwrap() = "Node-Base".to_string();
            let snap = Box::new(state.data.read().await.clone());
            boxed_fut(|| mgr.restore_saved_selectors(&snap)).await;
            assert_eq!(*now_tag.lock().unwrap(), "Node-JP");
            assert_eq!(
                state.data.read().await.sections[0].active_selected_tag,
                "Node-Base"
            );

            // 3. B3 regression: concurrent sync/restore serialize with set_temp_override via selector_op_lock.
            let _ = crate::temp_overrides::cancel_override_for_state(&state, &sec_id);
            *now_tag.lock().unwrap() = "Node-Base".to_string();
            let snap_race = Box::new(state.data.read().await.clone());
            let (set_res, _, _) = tokio::join!(
                Box::pin(crate::temp_overrides::set_temp_override(
                    &mgr, &sec_id, "Node-JP", 300, "b3_race"
                )),
                Box::pin(mgr.sync_active_selectors_from_runtime()),
                Box::pin(mgr.restore_saved_selectors(&snap_race)),
            );
            assert!(set_res.is_ok(), "concurrent set must succeed: {set_res:?}");
            assert_eq!(*now_tag.lock().unwrap(), "Node-JP");
            assert!(
                crate::temp_overrides::list_active_overrides(&state)
                    .await
                    .iter()
                    .any(|o| o.section_id == sec_id && o.target_tag == "Node-JP"),
                "B3: concurrent sync/restore must NOT wipe active override or revert Clash"
            );
            assert_eq!(
                state.data.read().await.sections[0].active_selected_tag,
                "Node-Base"
            );

            // 4. Explicit manual select_section_node cancels temp override and updates flash cleanly.
            mgr.select_section_node(&sec_id, "Node-US")
                .await
                .expect("manual select");
            assert_eq!(*now_tag.lock().unwrap(), "Node-US");
            assert_eq!(
                state.data.read().await.sections[0].active_selected_tag,
                "Node-US"
            );
            assert!(
                crate::temp_overrides::list_active_overrides(&state)
                    .await
                    .into_iter()
                    .all(|o| o.section_id != sec_id)
            );
            let _ = crate::temp_overrides::cancel_override_for_state(&state, &sec_id);

            srv.abort();
            let _ = std::fs::remove_dir_all(&dir);
        })
        .await;
}

#[test]
fn test_effective_core_workers_light_and_64mb() {
    assert_eq!(
        CoreManager::effective_core_workers(true, Some(512 * 1024)),
        Some(1)
    );
    assert_eq!(
        CoreManager::effective_core_workers(false, Some(60 * 1024)),
        Some(1)
    );
    assert_eq!(
        CoreManager::effective_core_workers(false, Some(64 * 1024)),
        Some(1)
    );
    assert_eq!(
        CoreManager::effective_core_workers(false, Some(128 * 1024)),
        None
    );
    assert_eq!(CoreManager::effective_core_workers(false, None), None);
}

#[test]
fn test_probe_tls_and_subscription_benchmark_cli_arg_builders() {
    let p_args = CoreManager::build_probe_tls_args(
        "example.com:8443",
        Some("198.51.100.10"),
        Some("cdn.example.com"),
        Some(443),
        Some("chrome"),
        Some("/health"),
        Some("0x40"),
        Some(3000),
    );
    assert_eq!(
        p_args,
        vec![
            "probe-tls",
            "example.com:8443",
            "--ip",
            "198.51.100.10",
            "--sni",
            "cdn.example.com",
            "--port",
            "443",
            "--fingerprint",
            "chrome",
            "--http-get",
            "/health",
            "--routing-mark",
            "0x40",
            "--timeout-ms",
            "3000",
            "--format",
            "json",
        ]
    );

    let b_args = CoreManager::build_subscription_benchmark_args(
        "https://sub.example.com/list",
        Some("https://cp.cloudflare.com/generate_204"),
        Some(3),
        Some(2500),
        Some(4),
        None,
        None,
        Some(5),
    );
    assert_eq!(
        b_args,
        vec![
            "subscription",
            "benchmark",
            "https://sub.example.com/list",
            "--url",
            "https://cp.cloudflare.com/generate_204",
            "--rounds",
            "3",
            "--timeout",
            "2500",
            "--concurrency",
            "4",
            "--top",
            "5",
            "--format",
            "json",
        ]
    );
}

#[test]
fn test_chapters_1_3_clash_api_modes_metrics_link_reload_plan_and_tailscale_ping() {
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("build tokio rt");
            rt.block_on(boxed_fut(|| async {
            let _clash_guard = CoreManager::test_clash_cred_lock().lock().await;
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            use tokio::net::TcpListener;

            let dir = std::env::temp_dir().join(format!(
                "tachyon_ch1_3_core_{}_{:08x}",
                std::process::id(),
                rand::random::<u32>()
            ));
            std::fs::create_dir_all(&dir).expect("create temp dir");
            let cfg_file = dir.join("config.json");
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let port = listener.local_addr().unwrap().port();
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
                d.settings.core_config_path = cfg_file.to_string_lossy().to_string();
                d.settings.clash_api_addr = format!("127.0.0.1:{port}");
                d.settings.clash_api_secret.clear();
            }
            {
                let mut live = state.live.write().await;
                live.core_running = true;
            }
            let mgr = CoreManager::new(Arc::clone(&state));
            CoreManager::invalidate_clash_cred_cache();

            let active_mode = Arc::new(std::sync::Mutex::new("rule".to_string()));
            let mode_srv = Arc::clone(&active_mode);
            let srv = tokio::spawn(async move {
                while let Ok((mut stream, _)) = listener.accept().await {
                    let mode_srv = Arc::clone(&mode_srv);
                    tokio::spawn(async move {
                        let mut buf = vec![0u8; 16384];
                        let n = stream.read(&mut buf).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let mut lines = req.lines();
                        let line0 = lines.next().unwrap_or("");
                        let mut parts = line0.split_whitespace();
                        let method = parts.next().unwrap_or("");
                        let path = parts.next().unwrap_or("");
                        let body = req.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
                        let resp = match (method, path) {
                            ("POST", "/tachyon/reload-plan") => {
                                let json_body = json!({
                                    "mode": "in_place",
                                    "in_place": true,
                                    "changed": true,
                                    "reasons": [],
                                    "changed_sections": ["route"]
                                })
                                .to_string();
                                format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    json_body.len(),
                                    json_body
                                )
                            }
                            ("GET", "/configs") => {
                                let cur = mode_srv.lock().unwrap().clone();
                                let json_body = json!({
                                    "mode": cur,
                                    "mode-list": ["rule", "global", "direct", "work"]
                                })
                                .to_string();
                                format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    json_body.len(),
                                    json_body
                                )
                            }
                            ("PATCH", "/configs") => {
                                if let Ok(v) = serde_json::from_str::<Value>(body)
                                    && let Some(m) = v.get("mode").and_then(Value::as_str)
                                {
                                    *mode_srv.lock().unwrap() = m.to_string();
                                }
                                "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                            }
                            ("GET", "/metrics") => {
                                let prom = "# TYPE tachyon_connections gauge\ntachyon_connections 4\n";
                                format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain; version=0.0.4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    prom.len(),
                                    prom
                                )
                            }
                            ("GET", "/proxies/edge-1/link") => {
                                let json_body = json!({
                                    "name": "edge-1",
                                    "type": "vless",
                                    "link": "vless://aaa@198.51.100.1:443#edge-1"
                                })
                                .to_string();
                                format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    json_body.len(),
                                    json_body
                                )
                            }
                            ("GET", "/tailscale") => {
                                let json_body = json!({
                                    "endpoints": [{
                                        "tag": "ts-main",
                                        "peers": [{
                                            "tailscale_ips": ["100.64.0.2"],
                                            "active": true,
                                            "online": true
                                        }]
                                    }]
                                })
                                .to_string();
                                format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    json_body.len(),
                                    json_body
                                )
                            }
                            ("GET", p) if p.starts_with("/tailscale/ts-main/ping?") => {
                                let json_body = json!({ "latency": 12.4 }).to_string();
                                format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    json_body.len(),
                                    json_body
                                )
                            }
                            _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                        };
                        let _ = stream.write_all(resp.as_bytes()).await;
                    });
                }
            });

            let snap = Box::new(state.data.read().await.clone());
            let plan = boxed_fut(|| mgr.preview_reload_plan_for_store(&snap)).await;
            assert_eq!(plan["mode"], json!("in_place"));
            assert_eq!(plan["zero_downtime"], json!(true));

            let modes_before = mgr.get_clash_mode_info().await;
            assert_eq!(modes_before["mode"], json!("rule"));
            assert!(
                modes_before["mode_list"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|m| m == "work")
            );
            let set_res = mgr.set_clash_mode("work").await.expect("set_clash_mode");
            assert_eq!(set_res["mode"], json!("work"));
            assert_eq!(state.data.read().await.settings.clash_mode, "work");
            let modes_after = mgr.get_clash_mode_info().await;
            assert_eq!(modes_after["mode"], json!("work"));

            let metrics = mgr.get_core_metrics().await.expect("get_core_metrics");
            assert!(metrics.contains("tachyon_connections 4"));

            let link = mgr.get_proxy_link("edge-1").await.expect("get_proxy_link");
            assert_eq!(link["link"], json!("vless://aaa@198.51.100.1:443#edge-1"));

            let ping = mgr
                .ping_tailscale_peer("", "100.64.0.2", 3000)
                .await
                .expect("ping_tailscale_peer");
            assert_eq!(ping["latency"], json!(12.4));
            assert_eq!(ping["direct"], json!(true));
            assert_eq!(ping["path"], json!("direct"));

            srv.abort();
            let _ = std::fs::remove_dir_all(&dir);
        }));
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn test_preview_reload_plan_probes_live_core_when_cached_core_running_false() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build tokio rt");
    rt.block_on(boxed_fut(|| async {
            let _clash_guard = CoreManager::test_clash_cred_lock().lock().await;
            use std::sync::atomic::{AtomicBool, Ordering};
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            use tokio::net::TcpListener;

            let dir = std::env::temp_dir().join(format!(
                "tachyon_reload_plan_probe_{}_{:08x}",
                std::process::id(),
                rand::random::<u32>()
            ));
            std::fs::create_dir_all(&dir).expect("create temp dir");
            let cfg_file = dir.join("config.json");
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let port = listener.local_addr().unwrap().port();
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
                d.settings.core_config_path = cfg_file.to_string_lossy().to_string();
                d.settings.clash_api_addr = format!("127.0.0.1:{port}");
                d.settings.clash_api_secret.clear();
            }
            {
                let mut live = state.live.write().await;
                live.core_running = false;
                live.applied_config_digest.clear();
            }
            let mgr = CoreManager::new(Arc::clone(&state));
            CoreManager::invalidate_clash_cred_cache();

            let allow_reload_plan = Arc::new(AtomicBool::new(true));
            let allow_srv = Arc::clone(&allow_reload_plan);
            let srv = tokio::spawn(async move {
                while let Ok((mut stream, _)) = listener.accept().await {
                    let allow_srv = Arc::clone(&allow_srv);
                    tokio::spawn(async move {
                        let mut buf = vec![0u8; 32768];
                        let n = stream.read(&mut buf).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let line0 = req.lines().next().unwrap_or("");
                        let mut parts = line0.split_whitespace();
                        let method = parts.next().unwrap_or("");
                        let path = parts.next().unwrap_or("");
                        let resp = match (method, path) {
                            ("GET", "/tachyon/config-state") => {
                                let json_body = json!({
                                    "ready": true,
                                    "digest": "live-digest-012345"
                                })
                                .to_string();
                                format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    json_body.len(),
                                    json_body
                                )
                            }
                            ("POST", "/tachyon/reload-plan") if allow_srv.load(Ordering::Acquire) => {
                                let json_body = json!({
                                    "mode": "in_place",
                                    "in_place": true,
                                    "changed": true,
                                    "reasons": [],
                                    "changed_sections": ["route"]
                                })
                                .to_string();
                                format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    json_body.len(),
                                    json_body
                                )
                            }
                            _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                        };
                        let _ = stream.write_all(resp.as_bytes()).await;
                    });
                }
            });

            let snap = Box::new(state.data.read().await.clone());
            let plan = boxed_fut(|| mgr.preview_reload_plan_for_store(&snap)).await;
            assert_eq!(plan["core_running"], json!(true));
            assert_eq!(plan["mode"], json!("in_place"));
            assert_eq!(plan["zero_downtime"], json!(true));
            assert_eq!(plan["current_digest"], json!("live-digest-012345"));

            // Even when /tachyon/reload-plan is unavailable, config-state ready=true must keep
            // core_running=true and populate current_digest instead of returning mode="stopped".
            allow_reload_plan.store(false, Ordering::Release);
            let fallback_plan = boxed_fut(|| mgr.preview_reload_plan_for_store(&snap)).await;
            assert_eq!(fallback_plan["core_running"], json!(true));
            assert_eq!(fallback_plan["mode"], json!("in_place"));
            assert_eq!(fallback_plan["current_digest"], json!("live-digest-012345"));

            srv.abort();
            let _ = std::fs::remove_dir_all(&dir);
        }));
}

#[test]
fn test_extract_bracket_index_handles_unclosed_dns_servers_format() {
    assert_eq!(
        CoreManager::extract_bracket_index(
            "run: dns section: dns.servers[10: dns server type \"openconnect\" not implemented yet",
            "servers"
        ),
        Some(10)
    );
    assert_eq!(
        CoreManager::extract_bracket_index(
            "route.rules[3].ip_is_local: json: unknown field \"ip_is_local\"",
            "rules"
        ),
        Some(3)
    );
    assert_eq!(
        CoreManager::extract_bracket_index("dns.servers[abc: bad", "servers"),
        None
    );
}

#[test]
fn test_strip_optional_unknown_fields_handles_rc6_route_fields_and_unimplemented_dns() {
    let mut cfg = json!({
        "dns": {
            "servers": [
                { "type": "openconnect", "tag": "dns-oc-corp", "endpoint": "corp-oc" },
                { "type": "udp", "tag": "dns-remote", "server": "1.1.1.1", "server_port": 53 }
            ],
            "rules": [
                { "action": "route", "domain_suffix": ["corp.internal"], "server": "dns-oc-corp" },
                { "action": "route", "domain_suffix": ["example.com"], "server": "dns-remote" }
            ]
        },
        "route": {
            "rules": [
                {
                    "action": "resolve",
                    "inbound": ["srv-1"],
                    "server": "dns-remote",
                    "reject_unresolved_direct": true
                },
                {
                    "action": "reject",
                    "inbound": ["srv-1"],
                    "ip_is_local": true
                },
                {
                    "action": "reject",
                    "inbound": ["srv-1"],
                    "ip_is_local": true,
                    "ip_cidr": ["10.0.0.0/8"]
                }
            ]
        }
    });

    assert!(CoreManager::strip_optional_unknown_fields(
        &mut cfg,
        "run: dns section: dns.servers[0: dns server type \"openconnect\" not implemented yet"
    ));
    let dns_servers = cfg["dns"]["servers"].as_array().unwrap();
    assert_eq!(dns_servers.len(), 1);
    assert_eq!(dns_servers[0]["tag"], json!("dns-remote"));
    let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
    assert_eq!(dns_rules.len(), 1);
    assert_eq!(dns_rules[0]["server"], json!("dns-remote"));

    assert!(CoreManager::strip_optional_unknown_fields(
        &mut cfg,
        "route.rules[0].reject_unresolved_direct: unknown field \"reject_unresolved_direct\""
    ));
    assert!(
        cfg["route"]["rules"][0]
            .get("reject_unresolved_direct")
            .is_none()
    );
    assert_eq!(cfg["route"]["rules"][0]["action"], json!("resolve"));
    assert_eq!(cfg["route"]["rules"][0]["server"], json!("dns-remote"));

    assert!(CoreManager::strip_optional_unknown_fields(
        &mut cfg,
        "route.rules[1].ip_is_local: json: unknown field \"ip_is_local\""
    ));
    let route_rules = cfg["route"]["rules"].as_array().unwrap();
    // Standalone `{action: reject, inbound: [srv-1], ip_is_local: true}` must be removed whole
    // (never turned into catch-all reject), while the rule that also has `ip_cidr` stays.
    assert_eq!(route_rules.len(), 2);
    assert_eq!(route_rules[0]["action"], json!("resolve"));
    assert!(route_rules[1].get("ip_is_local").is_none());
    assert_eq!(route_rules[1]["ip_cidr"], json!(["10.0.0.0/8"]));
}

#[test]
fn test_strip_broken_ruleset_removes_remote_only_fields() {
    let mut cfg = json!({
        "route": {
            "rule_set": [{
                "tag": "trs-youtube",
                "type": "remote",
                "format": "binary",
                "url": "https://example.org/youtube.trs",
                "initial_path": "/tmp/youtube.trs",
                "http_client": "tachyon-direct-download",
                "update_interval": "1d",
                "delta_update": true,
                "mmap": true,
                "cache_interval": "1h",
                "cache_file": true,
                "mode": "mmap"
            }]
        }
    });

    assert!(CoreManager::strip_broken_entity_from_cfg(
        &mut cfg,
        "route.rule_set[0]: failed to fetch"
    ));
    let rs = cfg["route"]["rule_set"][0].as_object().unwrap();
    assert_eq!(rs.get("type"), Some(&json!("local")));
    assert_eq!(rs.get("format"), Some(&json!("source")));
    assert!(rs.get("path").is_some());
    for removed in [
        "url",
        "download_detour",
        "http_client",
        "update_interval",
        "delta_update",
        "initial_path",
        "mmap",
        "cache_interval",
        "cache_file",
        "mode",
    ] {
        assert!(
            !rs.contains_key(removed),
            "field {removed} must be stripped"
        );
    }
}

#[test]
fn test_should_probe_clash_proxy_entry_allows_system_direct_only() {
    assert!(CoreManager::should_probe_clash_proxy_entry(
        "direct", "Direct", false
    ));
    assert!(CoreManager::should_probe_clash_proxy_entry(
        "direct", "direct", false
    ));
    assert!(!CoreManager::should_probe_clash_proxy_entry(
        "lo-direct-out",
        "direct",
        false
    ));
    assert!(!CoreManager::should_probe_clash_proxy_entry(
        "lan-direct-out",
        "direct",
        false
    ));
    assert!(!CoreManager::should_probe_clash_proxy_entry(
        "iface-wan",
        "direct",
        false
    ));
    assert!(!CoreManager::should_probe_clash_proxy_entry(
        "iface-wan",
        "vless",
        false
    ));
    assert!(!CoreManager::should_probe_clash_proxy_entry(
        "sel-Main", "Selector", true
    ));
    assert!(!CoreManager::should_probe_clash_proxy_entry(
        "bal-Main-prio",
        "Priority",
        false
    ));
    assert!(!CoreManager::should_probe_clash_proxy_entry(
        "block-out",
        "Block",
        false
    ));
    assert!(!CoreManager::should_probe_clash_proxy_entry(
        "reject-out",
        "reject",
        false
    ));
    assert!(!CoreManager::should_probe_clash_proxy_entry(
        "dns-out", "dns", false
    ));
    assert!(CoreManager::should_probe_clash_proxy_entry(
        "de-node-1",
        "VLESS",
        false
    ));
}

#[test]
fn test_apply_quarantine_failure_step_isolates_runtime_endpoint_without_dropping_other_outbounds() {
    let store = crate::store::RouterStoreData::empty_base();
    let mut cfg = json!({
        "endpoints": [
            { "type": "openvpn-client", "tag": "ovpn-broken", "server": "1.2.3.4", "server_port": 1194 }
        ],
        "outbounds": [
            { "type": "direct", "tag": "direct" },
            { "type": "vless", "tag": "vless-ok", "server": "5.6.7.8", "server_port": 443 },
            { "type": "selector", "tag": "sel-main", "outbounds": ["ovpn-broken", "vless-ok"] }
        ],
        "route": {
            "final": "direct",
            "rules": [
                { "domain": ["a.example"], "outbound": "ovpn-broken" },
                { "domain": ["b.example"], "outbound": "vless-ok" }
            ]
        }
    });
    let mut quarantined = BTreeMap::new();
    let reason = "tachyon-core exited immediately with exit status: 1: run: endpoints[0]: openvpn mode tls is not implemented yet";
    let changed =
        CoreManager::apply_quarantine_failure_step(&store, &mut cfg, &mut quarantined, reason);
    assert!(changed, "endpoints[0] runtime error must be isolated");
    assert!(
        cfg["endpoints"].as_array().unwrap().is_empty(),
        "broken endpoint must be removed"
    );
    let obs = cfg["outbounds"].as_array().unwrap();
    assert!(
        obs.iter().any(|o| o["tag"] == "vless-ok") && obs.iter().any(|o| o["tag"] == "direct"),
        "unrelated healthy outbounds must stay untouched: {obs:?}"
    );
    assert!(
        !obs.iter().find(|o| o["tag"] == "sel-main").unwrap()["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "ovpn-broken"),
        "selector must not keep dangling tag to stripped endpoint"
    );
}

#[tokio::test]
async fn test_wait_for_tcp_port_release_waits_for_listener_drop() {
    let occupied = std::net::TcpListener::bind("127.0.0.1:0").expect("bind occupied");
    let port = occupied.local_addr().expect("addr").port();
    let addr = format!("127.0.0.1:{port}");

    assert!(
        !CoreManager::wait_for_tcp_port_release(&addr, Duration::from_millis(220)).await,
        "occupied port must report busy before listener drops"
    );

    let drop_handle = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(120)).await;
        drop(occupied);
    });
    assert!(
        CoreManager::wait_for_tcp_port_release(&addr, Duration::from_millis(1500)).await,
        "port must report released once listener drops"
    );
    let _ = drop_handle.await;
}

#[test]
fn test_build_network_state_payload_classifies_uplink_types() {
    assert_eq!(
        CoreManager::build_network_state_payload("wan|192.0.2.1"),
        json!({ "network_type": "ethernet", "network_id": "wan|192.0.2.1" })
    );
    assert_eq!(
        CoreManager::build_network_state_payload("wwan0|10.64.0.1"),
        json!({ "network_type": "cellular", "network_id": "wwan0|10.64.0.1" })
    );
    assert_eq!(
        CoreManager::build_network_state_payload("usb0|192.168.42.1"),
        json!({ "network_type": "cellular", "network_id": "usb0|192.168.42.1" })
    );
    assert_eq!(
        CoreManager::build_network_state_payload("wlan0-1|192.168.8.1"),
        json!({ "network_type": "wifi", "network_id": "wlan0-1|192.168.8.1" })
    );
}

#[tokio::test]
async fn test_sync_network_state_for_key_deduplicates_and_updates_on_change() {
    let _clash_guard = CoreManager::test_clash_cred_lock().lock().await;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let captured = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock network-state clash");
    let port = listener.local_addr().unwrap().port();
    let cap_srv = Arc::clone(&captured);
    let srv_handle = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let cap = Arc::clone(&cap_srv);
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
                    if n == 0 || raw.len() > 65_536 {
                        break None;
                    }
                    raw.extend_from_slice(&tmp[..n]);
                }) else {
                    return;
                };
                let hdr_str = String::from_utf8_lossy(&raw[..hdr_end]).to_string();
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
                while raw.len() < hdr_end + content_len {
                    let Ok(n) = sock.read(&mut tmp).await else {
                        break;
                    };
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&tmp[..n]);
                }
                let first_line = hdr_str.lines().next().unwrap_or("");
                if first_line.starts_with("PUT /tachyon/network-state")
                    && let Ok(val) = serde_json::from_slice::<Value>(
                        &raw[hdr_end..raw.len().min(hdr_end + content_len)],
                    )
                {
                    cap.lock().unwrap().push(val);
                }
                let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });

    let dir = std::env::temp_dir().join(format!(
        "tachyon_net_state_test_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).expect("create test dir");
    let cfg_file = dir.join("core-config.json");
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
    .expect("write core config");

    let state = AppState::load_or_create(dir.join("tachyon.json")).expect("load state");
    {
        let mut d = state.data.write().await;
        d.settings.clash_api_addr = format!("127.0.0.1:{port}");
        d.settings.clash_api_secret.clear();
        d.settings.core_config_path = cfg_file.to_string_lossy().to_string();
    }
    CoreManager::invalidate_clash_cred_cache();
    let mgr = CoreManager::new(Arc::clone(&state));

    assert!(
        mgr.sync_network_state_for_key("eth0|192.0.2.1", "startup")
            .await
    );
    assert!(
        !mgr.sync_network_state_for_key("eth0|192.0.2.1", "watchdog_uplink")
            .await,
        "unchanged uplink must not resend PUT /tachyon/network-state"
    );
    assert!(
        mgr.sync_network_state_for_key("wwan0|10.64.0.1", "wan_failover")
            .await
    );

    let calls = captured.lock().unwrap().clone();
    assert_eq!(
        calls,
        vec![
            json!({ "network_type": "ethernet", "network_id": "eth0|192.0.2.1" }),
            json!({ "network_type": "cellular", "network_id": "wwan0|10.64.0.1" }),
        ]
    );
    assert!(
        state
            .live
            .read()
            .await
            .events
            .iter()
            .any(|ev| ev.subsystem == "desync" && ev.message.contains("wwan0|10.64.0.1")),
        "uplink switch must emit adaptive desync recalibration event"
    );

    srv_handle.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_filter_anomalies_payload_excludes_block_and_reject_outbounds_issue_768() {
    let mut d = crate::store::RouterStoreData::empty_base();
    d.sections.push(crate::store::RoutingSection {
        id: "ads".to_string(),
        enabled: true,
        action: "block".to_string(),
        connection_type: "block".to_string(),
        ..Default::default()
    });
    let blocked = collect_blocked_outbound_tags(&d);
    let raw = json!({
        "window_secs": 300,
        "count": 3,
        "hosts": [
            {
                "host": "tracker-api.vk-analytics.ru",
                "fail_count": 4,
                "fail_rate_pct": 100,
                "last_outbound": "block",
                "last_err_class": "io_other",
                "ok_count": 0
            },
            {
                "host": "custom-ads.example",
                "fail_count": 2,
                "fail_rate_pct": 100,
                "last_outbound": "ads",
                "last_err_class": "io_other",
                "ok_count": 0
            },
            {
                "host": "flaky.example.com",
                "fail_count": 3,
                "fail_rate_pct": 75,
                "last_outbound": "proxy-nl",
                "last_err_class": "timeout",
                "ok_count": 1
            }
        ]
    });
    let filtered = filter_anomalies_payload(raw, &blocked);
    assert_eq!(filtered["count"], 1);
    let hosts = filtered["hosts"].as_array().unwrap();
    assert_eq!(hosts.len(), 1);
    assert_eq!(hosts[0]["host"], "flaky.example.com");
}

#[tokio::test]
async fn test_shutting_down_blocks_watchdog_without_manual_stop_marker() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_core_shutting_down_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let store_path = dir.join("store.json");
    let state = AppState::load_or_create(&store_path).expect("load state");
    {
        let mut d = state.data.write().await;
        d.settings.enable_watchdog = true;
        d.settings.proxy_mode = "socks".to_string();
        d.settings.core_bin_path = dir
            .join("missing-tachyon-core")
            .to_string_lossy()
            .to_string();
    }
    let mgr = CoreManager::new(Arc::clone(&state));
    assert!(mgr.is_watchdog_effectively_running().await);

    mgr.mark_shutting_down();
    assert!(mgr.is_shutting_down());
    assert!(!mgr.is_manually_stopped());
    assert!(!mgr.manual_stop_marker_path().exists());
    assert!(!mgr.is_watchdog_effectively_running().await);

    mgr.poll_telemetry_and_reconcile(5).await;
    crate::watchdog::run_watchdog_tick(&mgr, false, 5).await;
    {
        let live = state.live.read().await;
        assert!(!live.core_running);
        assert!(
            !live
                .events
                .iter()
                .any(|e| e.subsystem == "watchdog" || e.subsystem == "core_mgr"),
            "shutting_down manager must not emit restart/recovery events"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[tokio::test]
async fn test_configure_core_spawn_command_closes_inherited_procd_lock_fd_1000() {
    use std::os::fd::AsRawFd;

    const LOCK_EX: i32 = 2;
    const LOCK_NB: i32 = 4;

    unsafe extern "C" {
        fn dup2(oldfd: i32, newfd: i32) -> i32;
        fn flock(fd: i32, operation: i32) -> i32;
        fn close(fd: i32) -> i32;
    }

    let dir = std::env::temp_dir().join(format!(
        "tachyon_fd1000_leak_{}_{:08x}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let lock_path = dir.join("procd_tachyon.lock");
    let lock_file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .read(true)
        .write(true)
        .open(&lock_path)
        .expect("open lock file");

    // `dup2` clears `FD_CLOEXEC` on `fd 1000` (and optional high `fd 2109`), matching
    // OpenWrt `/lib/functions/procd.sh` (`exec 1000>"/var/lock/procd_tachyon.lock"; flock 1000`).
    let procd_fd = 1000;
    assert_eq!(
        unsafe { dup2(lock_file.as_raw_fd(), procd_fd) },
        procd_fd,
        "dup2 to fd 1000"
    );
    let high_fd = 2109;
    let has_high_fd = unsafe { dup2(lock_file.as_raw_fd(), high_fd) } == high_fd;
    drop(lock_file);

    assert_eq!(
        unsafe { flock(procd_fd, LOCK_EX | LOCK_NB) },
        0,
        "acquire exclusive flock on fd 1000"
    );

    let marker_path = dir.join("child_ready");
    let mut cmd = tokio::process::Command::new("/bin/sh");
    cmd.arg("-c")
            .arg("if [ -e /proc/self/fd/1000 ] || [ -e /proc/self/fd/2109 ]; then exit 42; fi; printf ok > \"$1\"; sleep 5")
            .arg("_")
            .arg(&marker_path);
    CoreManager::configure_core_spawn_command(&mut cmd, false, 64);
    let mut child = cmd.spawn().expect("spawn detached child");

    // Release parent copies of fd 1000 (and 2109 if RLIMIT_NOFILE allowed it) while child runs.
    unsafe {
        let _ = close(procd_fd);
        if has_high_fd {
            let _ = close(high_fd);
        }
    }

    for _ in 0..40 {
        if marker_path.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        marker_path.exists(),
        "child must report clean /proc/self/fd without 1000 or 2109"
    );

    let probe_lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock_path)
        .expect("reopen lock file");
    let relock_rc = unsafe { flock(probe_lock.as_raw_fd(), LOCK_EX | LOCK_NB) };
    drop(probe_lock);

    let _ = child.kill().await;
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(
        relock_rc, 0,
        "spawned child must not hold procd flock on fd 1000"
    );

    // Rust std's internal `FD_CLOEXEC` exec-error pipe must still report `ENOENT` accurately.
    let mut missing = tokio::process::Command::new("/nonexistent/tachyon-core-missing-bin");
    CoreManager::configure_core_spawn_command(&mut missing, true, 64);
    assert!(
        missing.spawn().is_err(),
        "missing binary must return Err instead of swallowing execvp failure"
    );
}

#[cfg(feature = "server-inbounds")]
#[test]
fn inbound_client_traffic_deltas_accumulate_across_protocols_and_restarts() {
    assert!(CoreManager::server_protocol_supports_client_traffic(
        "vless"
    ));
    assert!(CoreManager::server_protocol_supports_client_traffic(
        "hysteria2"
    ));
    assert!(CoreManager::server_protocol_supports_client_traffic(
        "naive"
    ));
    assert!(CoreManager::server_protocol_supports_client_traffic(
        "mieru"
    ));
    assert!(!CoreManager::server_protocol_supports_client_traffic("awg"));
    assert!(!CoreManager::server_protocol_supports_client_traffic(
        "wireguard"
    ));

    let mut servers = vec![
        crate::store::InboundServer {
            id: "s_vless".into(),
            label: "VLESS Reality".into(),
            protocol: "vless".into(),
            enabled: true,
            clients_managed: true,
            clients: vec![crate::store::InboundClient {
                id: "c1".into(),
                name: "alice".into(),
                enabled: true,
                total_limit_bytes: 5_000,
                ..Default::default()
            }],
            ..Default::default()
        },
        crate::store::InboundServer {
            id: "s_hy2".into(),
            label: "HY2".into(),
            protocol: "hysteria2".into(),
            enabled: true,
            clients_managed: true,
            clients: vec![crate::store::InboundClient {
                id: "c2".into(),
                name: "bob".into(),
                enabled: true,
                ..Default::default()
            }],
            ..Default::default()
        },
    ];

    let mut seen = std::collections::HashMap::new();
    let batch1 = vec![
        json!({"inbound": "srv-s_vless", "user": "alice", "up": 1000, "down": 2000}),
        json!({"inbound": "srv-s_hy2", "user": "bob", "up": 500, "down": 1500}),
    ];
    let (d1, exc1) =
        CoreManager::apply_inbound_users_stats_deltas(&mut servers, &batch1, &mut seen);
    assert_eq!(d1, 5000);
    assert!(exc1.is_empty());
    assert_eq!(servers[0].clients[0].up, 1000);
    assert_eq!(servers[0].clients[0].down, 2000);
    assert_eq!(servers[1].clients[0].up, 500);
    assert_eq!(servers[1].clients[0].down, 1500);

    // Second poll with identical totals adds 0 delta.
    let (d2, exc2) =
        CoreManager::apply_inbound_users_stats_deltas(&mut servers, &batch1, &mut seen);
    assert_eq!(d2, 0);
    assert!(exc2.is_empty());

    // Simulated Core restart (counters restart from 0 -> 1200/1300) accumulates on top and trips 5000B quota.
    seen.clear();
    let batch_after_restart = vec![json!({
        "inbound": "srv-s_vless",
        "user": "alice",
        "up": 1200,
        "down": 1300
    })];
    let (d3, exc3) = CoreManager::apply_inbound_users_stats_deltas(
        &mut servers,
        &batch_after_restart,
        &mut seen,
    );
    assert_eq!(d3, 2500);
    assert_eq!(servers[0].clients[0].up, 2200);
    assert_eq!(servers[0].clients[0].down, 3300);
    assert_eq!(exc3, vec![("srv-s_vless".to_string(), "alice".to_string())]);
}

#[test]
fn test_should_flush_conntrack_on_mode_switch() {
    assert!(CoreManager::should_flush_conntrack_on_mode_switch(
        Some("ebpf"),
        "tproxy"
    ));
    assert!(CoreManager::should_flush_conntrack_on_mode_switch(
        Some("EBPF"),
        "TPROXY"
    ));
    assert!(!CoreManager::should_flush_conntrack_on_mode_switch(
        Some("tproxy"),
        "tproxy"
    ));
    assert!(!CoreManager::should_flush_conntrack_on_mode_switch(
        Some("tun"),
        "tproxy"
    ));
    assert!(!CoreManager::should_flush_conntrack_on_mode_switch(
        Some("ebpf"),
        "tun"
    ));
    assert!(!CoreManager::should_flush_conntrack_on_mode_switch(
        None, "tproxy"
    ));
}

#[test]
fn test_core_flight_and_anomalies_query_paths_issue_109() {
    let flight_default = CoreManager::build_core_flight_query_path(
        true,
        None,
        None,
        None,
        None,
        None,
        40,
        None,
        &[],
    );
    assert_eq!(flight_default, "/tachyon/flight?only_failed=true&limit=40");

    let flight_sd = CoreManager::build_core_flight_query_path(
        false,
        None,
        None,
        None,
        None,
        None,
        256,
        Some(false),
        &["block", "reject"],
    );
    assert_eq!(
        flight_sd,
        "/tachyon/flight?only_failed=false&limit=256&include_blocked=false&exclude_outbound=block,reject"
    );

    assert_eq!(
        CoreManager::build_core_anomalies_query_path(None, &[], None),
        "/tachyon/anomalies"
    );
    assert_eq!(
        CoreManager::build_core_anomalies_query_path(None, &[80, 443], Some("tcp")),
        "/tachyon/anomalies?ports=80,443&network=tcp"
    );
    assert_eq!(
        CoreManager::build_core_anomalies_query_path(Some(1), &[80, 443], Some("tcp")),
        "/tachyon/anomalies?min_failures=1&ports=80,443&network=tcp"
    );
}

#[test]
fn test_parse_subscription_payload_via_core_and_resolve_uncached_sources() {
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async {
    let dir = std::env::temp_dir().join(format!("tachyon_core_sub_parse_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let state = AppState::load_or_create(dir.join("tachyon.json")).expect("load state");
    let core = CoreManager::new(Arc::clone(&state));

    // Without a valid tachyon-core binary, there must be NO local fallback.
    state.data.write().await.settings.core_bin_path = dir
        .join("missing-tachyon-core")
        .to_string_lossy()
        .into_owned();
    let vless_uri = "vless://11111111-1111-4111-8111-111111111111@198.51.100.42:443?security=tls&sni=example.com#CoreNode";
    let err = core
        .parse_subscription_payload_via_core(vless_uri)
        .await
        .expect_err("must fail without tachyon-core binary (no local fallback)");
    assert!(!err.is_empty());

    // End-to-end verification when the local tachyon-core binary is available.
    let core_candidate = r"G:\tachyon-suite\tachyon-core\target\debug\tachyon-core.exe";
    if std::path::Path::new(core_candidate).is_file() {
        state.data.write().await.settings.core_bin_path = core_candidate.to_string();

        let nodes = core
            .parse_subscription_payload_via_core(vless_uri)
            .await
            .expect("tachyon-core parses vless URI");
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].tag, "CoreNode");
        assert_eq!(nodes[0].server, "198.51.100.42");

        let fptn_json = json!({
            "username": "u1",
            "password": "p1",
            "servers": [{ "name": "DE-1", "host": "198.51.100.55", "port": 443 }]
        });
        let fptn_tok = format!(
            "fptn:{}",
            B64_STD.encode(serde_json::to_vec(&fptn_json).unwrap())
        );

        let mut store = crate::store::RouterStoreData::empty_base();
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_links".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![vless_uri.to_string()],
            ..Default::default()
        });
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_awg".to_string(),
            enabled: true,
            source_type: "amnezia_config".to_string(),
            amnezia_conf_text: "[Interface]\nPrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\nAddress = 10.8.0.2/32\nJc = 4\n[Peer]\nPublicKey = BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=\nEndpoint = 198.51.100.60:51820\n".to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_ovpn".to_string(),
            enabled: true,
            source_type: "openvpn".to_string(),
            openvpn_config: "client\nproto udp\nremote 198.51.100.61 1194\n<ca>\nTESTCA\n</ca>\n"
                .to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_fptn".to_string(),
            enabled: true,
            source_type: "fptn".to_string(),
            fptn_access_token: fptn_tok.clone(),
            ..Default::default()
        });
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_wdtt".to_string(),
            enabled: true,
            source_type: "wdtt".to_string(),
            csqtt_uri:
                "csqtt://connect?v=2&host=198.51.100.62&peer=46000&password=pw123&obfs=audio#WD"
                    .to_string(),
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "legacy_fptn".to_string(),
            enabled: true,
            connection_type: "fptn".to_string(),
            fptn_access_token: fptn_tok,
            ..Default::default()
        });

        core.resolve_uncached_sources_via_core(&mut store).await;
        assert_eq!(store.outbound_sources[0].cached_nodes.len(), 1);
        assert_eq!(store.outbound_sources[1].cached_nodes.len(), 1);
        assert_eq!(store.outbound_sources[2].cached_nodes.len(), 1);
        assert_eq!(store.outbound_sources[3].cached_nodes.len(), 1);
        assert_eq!(store.outbound_sources[4].cached_nodes.len(), 1);
        assert_eq!(
            store.sections[0].outbound_source_refs,
            vec!["legacy-fptn-sec-legacy_fptn".to_string()]
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
            });
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn test_proxy_link_dedup_prevents_duplicates_and_collapses_existing() {
    let make_node = |tag: &str, raw_uri: &str| crate::store::ParsedProxyNode {
        tag: tag.to_string(),
        protocol: "vless".to_string(),
        server: "198.51.100.77".to_string(),
        server_port: 443,
        country: "DE".to_string(),
        raw_uri: raw_uri.to_string(),
        outbound_json: serde_json::json!({
            "type": "vless",
            "tag": tag,
            "server": "198.51.100.77",
            "server_port": 443,
            "uuid": "11111111-1111-1111-1111-111111111111"
        }),
    };

    let uri = "vless://11111111-1111-1111-1111-111111111111@198.51.100.77:443#Germany-R5S";
    let mut src = crate::store::OutboundSource {
        id: "Master".to_string(),
        enabled: true,
        source_type: "proxy_links".to_string(),
        proxy_links: vec![uri.to_string()],
        cached_nodes: vec![
            make_node("Germany-R5S", ""),
            make_node("Germany-R5S-1", uri),
        ],
        ..Default::default()
    };

    let dropped = CoreManager::dedup_proxy_link_nodes_in_place(&mut src);
    assert_eq!(dropped, 1);
    assert_eq!(src.cached_nodes.len(), 1);
    assert_eq!(src.cached_nodes[0].tag, "Germany-R5S");

    let mut taken_tags: std::collections::HashSet<String> =
        src.cached_nodes.iter().map(|n| n.tag.clone()).collect();
    let mut seen_raw_uris = std::collections::HashSet::new();
    let mut seen_dedup_keys: std::collections::HashMap<String, usize> = src
        .cached_nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (crate::config_gen::outbound_dedup_key_pub(n), i))
        .collect();

    CoreManager::merge_parsed_proxy_link_nodes(
        &mut src,
        uri,
        vec![make_node("Germany-R5S", uri)],
        &mut taken_tags,
        &mut seen_raw_uris,
        &mut seen_dedup_keys,
    );
    assert_eq!(
        src.cached_nodes.len(),
        1,
        "re-parsing same proxy link must not append duplicate -1 node"
    );
    assert_eq!(src.cached_nodes[0].raw_uri, uri);

    // json:standalone from tachyon-core subscription parse must be replaced with the real URI
    let mut standalone_src = crate::store::OutboundSource {
        id: "MasterStandalone".to_string(),
        enabled: true,
        source_type: "proxy_links".to_string(),
        proxy_links: vec![uri.to_string()],
        ..Default::default()
    };
    let mut t2 = std::collections::HashSet::new();
    let mut r2 = std::collections::HashSet::new();
    let mut d2 = std::collections::HashMap::new();
    CoreManager::merge_parsed_proxy_link_nodes(
        &mut standalone_src,
        uri,
        vec![make_node("Germany-R5S", "json:standalone")],
        &mut t2,
        &mut r2,
        &mut d2,
    );
    assert_eq!(standalone_src.cached_nodes[0].raw_uri, uri);

    // Existing json:standalone node is also backfilled on dedup hit
    standalone_src.cached_nodes[0].raw_uri = "json:standalone".to_string();
    CoreManager::merge_parsed_proxy_link_nodes(
        &mut standalone_src,
        uri,
        vec![make_node("Germany-R5S", "json:standalone")],
        &mut t2,
        &mut r2,
        &mut d2,
    );
    assert_eq!(standalone_src.cached_nodes.len(), 1);
    assert_eq!(standalone_src.cached_nodes[0].raw_uri, uri);

    // MantaRay User-Agent normalization
    assert_eq!(
        CoreManager::normalize_subscription_user_agent("mantaray"),
        "MantaRay/1.0.0"
    );
    assert_eq!(
        CoreManager::normalize_subscription_user_agent("MantaRay"),
        "MantaRay/1.0.0"
    );
}
