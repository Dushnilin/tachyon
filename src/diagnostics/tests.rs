use super::doctor::*;
use super::probes::*;
use super::quick_fix::*;
use super::route_explain::*;
use super::speedtest_mtu::*;
use super::support_bundle::*;
use super::*;
use crate::store::{RoutingSection, TrafficCondition};

#[test]
fn doctor_store_snapshot_preserves_report_semantics_without_heavy_config_data() {
    let mut store = RouterStoreData::empty_base();
    store.settings.lang = "en".to_string();
    store.settings.core_config_path = "/tmp/core-config.json".to_string();
    store.settings.core_bin_path = "/usr/bin/tachyon-core".to_string();
    store.settings.proxy_mode = "tproxy".to_string();
    store.settings.selective_tproxy = true;
    store.settings.smart_detect = false;
    store.settings.routing_strategy = "rule".to_string();
    store.settings.fakeip_enabled = true;
    store.settings.fakeip_inet4_range = "198.18.0.0/15".to_string();
    store.settings.fakeip_inet6_range = "fc00::/18".to_string();
    store.settings.dns_strategy = "prefer_ipv4".to_string();
    store.settings.bootstrap_dns_servers = vec!["1.1.1.1".to_string()];
    store.settings.rulesets_dir = "/tmp/custom-rulesets".to_string();
    store.settings.lite_mode = true;
    store.settings.stream_enabled = true;
    store.settings.ai_doctor_api_key = "must-not-be-copied".to_string();
    store.sections = vec![
        crate::store::RoutingSection {
            id: "media".to_string(),
            enabled: true,
            match_all: false,
            label: "Media".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            disable_fakeip: true,
            condition_refs: vec!["cond-used".to_string()],
            domains: vec!["domain:example.com".to_string()],
            community_lists: vec!["youtube".to_string()],
            rule_set_urls: vec!["https://example.com/rules".to_string()],
            active_selected_tag: "node-A".to_string(),
            ..Default::default()
        },
        crate::store::RoutingSection {
            id: "direct".to_string(),
            enabled: true,
            match_all: true,
            label: "Direct".to_string(),
            action: "direct".to_string(),
            connection_type: "direct".to_string(),
            disable_fakeip: false,
            domains: vec!["must-not-be-copied".to_string()],
            active_selected_tag: "node-B".to_string(),
            ..Default::default()
        },
    ];
    store.conditions = vec![
        crate::store::TrafficCondition {
            id: "cond-used".to_string(),
            enabled: true,
            domains: vec!["domain:example.net".to_string()],
            remote_domain_lists: vec!["https://example.net/list".to_string()],
            ..Default::default()
        },
        crate::store::TrafficCondition {
            id: "cond-unused".to_string(),
            enabled: true,
            domains: vec!["must-not-be-copied".to_string()],
            ..Default::default()
        },
    ];
    store.outbound_sources = vec![
        crate::store::OutboundSource {
            id: "empty-sub".to_string(),
            enabled: true,
            name: "Empty subscription".to_string(),
            source_type: "subscription".to_string(),
            ..Default::default()
        },
        crate::store::OutboundSource {
            id: "cached-sub".to_string(),
            enabled: true,
            name: "Cached subscription".to_string(),
            source_type: "subscription".to_string(),
            cached_nodes: vec![Default::default()],
            proxy_links: vec!["vless://secret".to_string()],
            ..Default::default()
        },
    ];
    store.balancers.push(
        serde_json::from_value(json!({ "id": "bal-1", "enabled": true }))
            .expect("balancer fixture"),
    );

    let original_server_counts = store.preserved_servers_counts();
    let (snapshot, balancers_count) = build_doctor_store_snapshot(&store);
    assert_eq!(balancers_count, 1);
    assert_eq!(snapshot.preserved_servers_counts(), original_server_counts);
    assert_eq!(snapshot.sections.len(), 2);
    assert_eq!(snapshot.sections[0].active_selected_tag, "node-A");
    assert_eq!(snapshot.sections[1].active_selected_tag, "node-B");
    assert_eq!(
        snapshot.sections[0].domains,
        vec!["domain:example.com".to_string()]
    );
    assert_eq!(
        snapshot.sections[0].community_lists,
        vec!["youtube".to_string()]
    );
    assert_eq!(
        snapshot.sections[0].rule_set_urls,
        vec!["https://example.com/rules".to_string()]
    );
    assert_eq!(
        snapshot.sections[0].condition_refs,
        vec!["cond-used".to_string()]
    );
    assert_eq!(
        snapshot.sections[1].domains,
        vec!["must-not-be-copied".to_string()]
    );
    assert_eq!(snapshot.conditions.len(), 1);
    assert_eq!(snapshot.conditions[0].id, "cond-used");
    assert_eq!(
        snapshot.conditions[0].domains,
        vec!["domain:example.net".to_string()]
    );
    assert_eq!(
        snapshot.conditions[0].remote_domain_lists,
        vec!["https://example.net/list".to_string()]
    );
    assert_eq!(snapshot.outbound_sources.len(), 2);
    assert!(snapshot.outbound_sources[0].cached_nodes.is_empty());
    assert!(snapshot.outbound_sources[0].proxy_links.is_empty());
    assert_eq!(snapshot.outbound_sources[1].cached_nodes.len(), 1);
    assert!(snapshot.outbound_sources[1].cached_nodes[0].tag.is_empty());
    assert_eq!(
        snapshot.outbound_sources[1].proxy_links,
        vec![String::new()]
    );
    assert_eq!(snapshot.settings.lang, "en");
    assert_eq!(snapshot.settings.core_config_path, "/tmp/core-config.json");
    assert_eq!(
        snapshot.settings.bootstrap_dns_servers,
        vec!["1.1.1.1".to_string()]
    );
    assert_eq!(snapshot.settings.rulesets_dir, "/tmp/custom-rulesets");
    assert!(snapshot.settings.lite_mode);
    assert!(snapshot.settings.stream_enabled);
    assert!(snapshot.settings.ai_doctor_api_key.is_empty());
    assert!(crate::net_stack::selective_tproxy_active(&snapshot));
    assert_eq!(
        crate::net_stack::selective_tproxy_active(&snapshot),
        crate::net_stack::selective_tproxy_active(&store)
    );

    store.settings.smart_detect = true;
    let (sd_snapshot, _) = build_doctor_store_snapshot(&store);
    assert!(crate::net_stack::selective_tproxy_active(&sd_snapshot));
    store.settings.smart_detect_mode = "plus".to_string();
    let (sd_plus_snapshot, _) = build_doctor_store_snapshot(&store);
    assert!(crate::net_stack::selective_tproxy_active(&sd_plus_snapshot));

    store.settings.smart_detect = false;
    store.settings.smart_detect_mode = "default".to_string();
    store.sections[1].action = "proxy".to_string();
    store.sections[1].connection_type = "proxy".to_string();
    let (catchall_proxy_snapshot, _) = build_doctor_store_snapshot(&store);
    assert!(!crate::net_stack::selective_tproxy_active(
        &catchall_proxy_snapshot
    ));
}

#[test]
fn doctor_live_snapshot_copies_only_report_inputs_and_preserves_counts() {
    let mut live = crate::store::LiveTelemetry {
        core_running: true,
        core_pid: Some(4321),
        core_edition: "full".to_string(),
        core_binary_ok: true,
        config_drift: true,
        desired_config_digest: "desired".to_string(),
        applied_config_digest: "applied".to_string(),
        ..Default::default()
    };
    live.recent_logs.push("large unrelated log".to_string());
    live.throughput_history.push((1, 2, 3));
    live.blackboxes
        .push(crate::store::BlackboxSummary::default());
    live.incidents.push(crate::store::IncidentRecord::default());
    live.honeypot_hits.push(crate::store::HoneypotHit {
        timestamp: 1,
        ip: "192.0.2.1".to_string(),
        path: "/test".to_string(),
        reason: "test".to_string(),
        banned: false,
    });

    let snapshot = DoctorLiveSnapshot::from(&live);
    assert!(snapshot.core_running);
    assert_eq!(snapshot.core_pid, Some(4321));
    assert_eq!(snapshot.core_edition, "full");
    assert!(snapshot.core_binary_ok);
    assert!(snapshot.config_drift);
    assert_eq!(snapshot.desired_config_digest, "desired");
    assert_eq!(snapshot.applied_config_digest, "applied");
    assert_eq!(snapshot.blackboxes_count, 1);
    assert_eq!(snapshot.incidents_count, 1);
    assert_eq!(snapshot.honeypot_hits_count, 1);
}

#[test]
fn fakeip_probe_snapshot_preserves_probe_and_selective_tproxy_semantics() {
    let mut store = RouterStoreData::empty_base();
    store.settings.core_config_path = "/tmp/core-config.json".to_string();
    store.settings.entware_dns_mode = "override".to_string();
    store.settings.entware_dns_port = 1053;
    store.settings.fakeip_enabled = true;
    store.settings.fakeip_inet4_range = "198.18.0.0/15".to_string();
    store.settings.fakeip_inet6_range = "fc00::/18".to_string();
    store.settings.ipv6_mode = "auto".to_string();
    store.settings.ipv6_leak_guard = true;
    store.settings.enable_ipv6 = true;
    store.settings.selective_tproxy = true;
    store.settings.smart_detect = false;
    store.settings.proxy_mode = "tproxy".to_string();
    store.settings.routing_strategy = "rule".to_string();
    store.settings.ai_doctor_api_key = "must-not-be-copied".to_string();
    store.sections.clear();
    store.sections.push(crate::store::RoutingSection {
        id: "catch-all".to_string(),
        enabled: true,
        match_all: true,
        action: "proxy".to_string(),
        connection_type: "proxy".to_string(),
        domains: vec!["large-unused-domain-list".to_string()],
        ..Default::default()
    });

    let snapshot = build_fakeip_probe_store_snapshot(&store);
    assert_eq!(snapshot.settings.core_config_path, "/tmp/core-config.json");
    assert_eq!(snapshot.settings.entware_dns_mode, "override");
    assert_eq!(snapshot.settings.entware_dns_port, 1053);
    assert_eq!(snapshot.settings.fakeip_inet4_range, "198.18.0.0/15");
    assert_eq!(snapshot.settings.fakeip_inet6_range, "fc00::/18");
    assert!(snapshot.settings.ai_doctor_api_key.is_empty());
    assert_eq!(snapshot.sections.len(), 1);
    assert_eq!(snapshot.sections[0].action, "proxy");
    assert_eq!(snapshot.sections[0].connection_type, "proxy");
    assert!(snapshot.sections[0].domains.is_empty());
    assert!(snapshot.outbound_sources.is_empty());
    assert_eq!(
        crate::net_stack::selective_tproxy_active(&snapshot),
        crate::net_stack::selective_tproxy_active(&store)
    );

    store.sections[0].action = "direct".to_string();
    store.sections[0].connection_type = "direct".to_string();
    let direct_snapshot = build_fakeip_probe_store_snapshot(&store);
    assert_eq!(
        crate::net_stack::selective_tproxy_active(&direct_snapshot),
        crate::net_stack::selective_tproxy_active(&store)
    );
    assert!(crate::net_stack::selective_tproxy_active(&direct_snapshot));

    store.settings.smart_detect = true;
    let smart_detect_snapshot = build_fakeip_probe_store_snapshot(&store);
    assert_eq!(
        crate::net_stack::selective_tproxy_active(&smart_detect_snapshot),
        crate::net_stack::selective_tproxy_active(&store)
    );
    assert!(crate::net_stack::selective_tproxy_active(
        &smart_detect_snapshot
    ));

    store.settings.smart_detect_mode = "plus".to_string();
    let smart_detect_plus_snapshot = build_fakeip_probe_store_snapshot(&store);
    assert_eq!(
        crate::net_stack::selective_tproxy_active(&smart_detect_plus_snapshot),
        crate::net_stack::selective_tproxy_active(&store)
    );
    assert!(crate::net_stack::selective_tproxy_active(
        &smart_detect_plus_snapshot
    ));
}

#[cfg(feature = "ai-doctor")]
#[tokio::test]
async fn ai_doctor_snapshot_copies_only_report_inputs() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon-ai-doctor-snapshot-{}_{}",
        std::process::id(),
        crate::crypto_gen::generate_hex(4)
    ));
    let state = crate::store::AppState::load_or_create(dir.join("store.json"))
        .expect("load AI Doctor test state");
    {
        let mut store = state.data.write().await;
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.ai_doctor_provider = "openai".to_string();
        store.settings.ai_doctor_model = "test-model".to_string();
        store.sections = vec![
            crate::store::RoutingSection {
                id: "media".to_string(),
                enabled: true,
                label: "Media".to_string(),
                connection_type: "proxy".to_string(),
                ..Default::default()
            },
            crate::store::RoutingSection {
                id: "disabled".to_string(),
                enabled: false,
                label: "Disabled".to_string(),
                connection_type: "direct".to_string(),
                ..Default::default()
            },
        ];
    }
    {
        let mut live = state.live.write().await;
        live.core_rss_bytes = 12 * 1024 * 1024;
        live.nft_table_active = true;
        live.core_running = true;
        live.core_pid = Some(4321);
        live.core_uptime_secs = 60;
        live.active_connections = 7;
        live.total_up_bytes = 8;
        live.total_down_bytes = 9;
        live.recent_logs.push("unrelated log".to_string());
        live.throughput_history.push((1, 2, 3));
    }

    let snapshot = build_ai_doctor_snapshot(&state).await;
    assert_eq!(snapshot.proxy_mode, "tproxy");
    assert_eq!(snapshot.ai_doctor_provider, "openai");
    assert_eq!(snapshot.ai_doctor_model, "test-model");
    assert_eq!(snapshot.active_sections, vec!["Media (proxy)"]);
    assert_eq!(snapshot.core_rss_bytes, 12 * 1024 * 1024);
    assert!(snapshot.nft_table_active);
    assert!(snapshot.core_running);
    assert_eq!(snapshot.core_pid, Some(4321));
    assert_eq!(snapshot.core_uptime_secs, 60);
    assert_eq!(snapshot.active_connections, 7);
    assert_eq!(snapshot.total_up_bytes, 8);
    assert_eq!(snapshot.total_down_bytes, 9);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn leak_check_store_snapshot_preserves_probe_inputs_and_ipv6_source_selection() {
    let mut store = RouterStoreData::empty_base();
    store.settings.lang = "en".to_string();
    store.settings.entware_dns_mode = "override".to_string();
    store.settings.entware_dns_port = 1053;
    store.settings.fakeip_enabled = true;
    store.settings.fakeip_inet4_range = "198.18.0.0/15".to_string();
    store.settings.fakeip_inet6_range = "fc00::/18".to_string();
    store.settings.dns_type = "doh".to_string();
    store.settings.dns_strategy = "prefer_ipv4".to_string();
    store.settings.dns_servers = vec!["https://1.1.1.1/dns-query".to_string()];
    store.settings.bootstrap_dns_servers = vec!["1.1.1.1".to_string()];
    store.settings.webrtc_leak_protect = true;
    store.settings.block_doh = true;
    store.settings.ipv6_mode = "auto".to_string();
    store.settings.ipv6_leak_guard = true;
    store.settings.enable_ipv6 = true;
    store.settings.ai_doctor_api_key = "must-not-be-copied".to_string();
    store.outbound_sources = vec![
        crate::store::OutboundSource {
            id: "first".to_string(),
            enabled: true,
            server: String::new(),
            cached_nodes: vec![
                crate::store::ParsedProxyNode {
                    server: "2001:db8::10".to_string(),
                    tag: "first-ipv6".to_string(),
                    ..Default::default()
                },
                crate::store::ParsedProxyNode {
                    server: "2001:db8::11".to_string(),
                    tag: "unused-node".to_string(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        },
        crate::store::OutboundSource {
            id: "second".to_string(),
            enabled: true,
            server: "2001:db8::20".to_string(),
            ..Default::default()
        },
    ];
    #[cfg(feature = "tg-bot")]
    {
        store.telegram.enabled = true;
        store.telegram.language = "en".to_string();
        store.telegram.notify_dns_leak = false;
        store.telegram.quiet_hours_enabled = true;
        store.telegram.quiet_hours_start = "22:00".to_string();
        store.telegram.quiet_hours_end = "07:00".to_string();
    }

    let (snapshot, proxy_ipv6) = build_leak_check_store_snapshot(&store);
    assert_eq!(proxy_ipv6, "2001:db8::10");
    assert_eq!(snapshot.settings.lang, "en");
    assert_eq!(snapshot.settings.entware_dns_mode, "override");
    assert_eq!(snapshot.settings.entware_dns_port, 1053);
    assert_eq!(snapshot.settings.dns_type, "doh");
    assert_eq!(snapshot.settings.dns_strategy, "prefer_ipv4");
    assert_eq!(
        snapshot.settings.dns_servers,
        vec!["https://1.1.1.1/dns-query"]
    );
    assert_eq!(snapshot.settings.bootstrap_dns_servers, vec!["1.1.1.1"]);
    assert!(snapshot.settings.webrtc_leak_protect);
    assert!(snapshot.settings.block_doh);
    assert!(snapshot.settings.ai_doctor_api_key.is_empty());
    assert!(snapshot.outbound_sources.is_empty());
    #[cfg(feature = "tg-bot")]
    {
        assert!(snapshot.telegram.enabled);
        assert_eq!(snapshot.telegram.language, "en");
        assert!(!snapshot.telegram.notify_dns_leak);
        assert!(snapshot.telegram.quiet_hours_enabled);
        assert_eq!(snapshot.telegram.quiet_hours_start, "22:00");
        assert_eq!(snapshot.telegram.quiet_hours_end, "07:00");
    }
}

#[test]
fn inbound_only_wireguard_endpoint_is_not_classified_as_outbound() {
    let tag = "srv-srv_AmneziaWG_2";
    let config = json!({
        "endpoints": [{
            "type": "wireguard",
            "tag": tag,
            "address": ["10.253.0.1/32"],
            "listen_port": 51821,
            "peers": [{
                "allowed_ips": ["10.253.0.2/32"],
                "persistent_keepalive_interval": 25
            }]
        }],
        "outbounds": [{"type": "direct", "tag": "direct"}],
        "route": {
            "rules": [
                {"inbound": [tag], "action": "hijack-dns"},
                {"inbound": [tag], "action": "route", "outbound": "direct"}
            ],
            "final": "direct"
        }
    });

    assert_eq!(
        inbound_only_wireguard_endpoint_tags(&config),
        vec![tag.to_string()]
    );
}

#[test]
fn wireguard_endpoint_in_selector_group_is_not_suppressed() {
    let tag = "srv-srv_AmneziaWG_2";
    let config = json!({
        "endpoints": [{"type": "wireguard", "tag": tag}],
        "outbounds": [{
            "type": "selector",
            "tag": "sel-vpn",
            "outbounds": [tag, "direct"]
        }],
        "route": {
            "rules": [{"inbound": [tag], "outbound": "sel-vpn"}],
            "final": "sel-vpn"
        }
    });

    assert!(inbound_only_wireguard_endpoint_tags(&config).is_empty());
}

#[test]
fn wireguard_endpoint_used_as_direct_route_outbound_is_not_suppressed() {
    let tag = "srv-srv_AmneziaWG_2";
    let config = json!({
        "endpoints": [{"type": "wireguard", "tag": tag}],
        "outbounds": [{"type": "direct", "tag": "direct"}],
        "route": {
            "rules": [{"inbound": [tag], "outbound": tag}],
            "final": "direct"
        }
    });

    assert!(inbound_only_wireguard_endpoint_tags(&config).is_empty());
}

#[test]
fn wireguard_endpoint_without_inbound_reference_is_not_suppressed() {
    let tag = "srv-srv_AmneziaWG_2";
    let config = json!({
        "endpoints": [{"type": "wireguard", "tag": tag}],
        "outbounds": [{"type": "direct", "tag": "direct"}],
        "route": {"rules": [], "final": "direct"}
    });

    assert!(inbound_only_wireguard_endpoint_tags(&config).is_empty());
}

#[test]
fn wireguard_endpoint_referenced_by_supported_detour_is_not_suppressed() {
    let tag = "srv-srv_AmneziaWG_2";
    let base = json!({
        "endpoints": [{
            "type": "wireguard",
            "tag": tag,
            "address": ["10.253.0.1/32"],
            "listen_port": 51821
        }],
        "outbounds": [{"type": "direct", "tag": "direct"}],
        "route": {
            "rules": [
                {"inbound": [tag], "action": "route", "outbound": "direct"}
            ],
            "final": "direct"
        }
    });
    let cases = vec![
        (
            "outbounds",
            json!({
                "outbounds": [
                    {"type": "direct", "tag": "direct"},
                    {"type": "vless", "tag": "proxy", "detour": tag}
                ]
            }),
        ),
        (
            "endpoints",
            json!({
                "endpoints": [{"type": "tailscale", "tag": "ts", "detour": tag}]
            }),
        ),
        (
            "dns.servers",
            json!({
                "dns": {"servers": [{"type": "udp", "tag": "dns", "detour": tag}]}
            }),
        ),
        ("ntp", json!({"ntp": {"detour": tag}})),
        ("http_clients", json!({"http_clients": [{"detour": tag}]})),
        (
            "inbounds",
            json!({"inbounds": [{"type": "mixed", "tag": "in", "detour": tag}]}),
        ),
    ];

    for (name, extra) in cases {
        let mut config = base.clone();
        for (key, value) in extra.as_object().expect("case object") {
            if key == "endpoints" {
                let mut merged = config["endpoints"].as_array().unwrap().clone();
                merged.extend(value.as_array().unwrap().iter().cloned());
                config["endpoints"] = Value::Array(merged);
            } else {
                config[key] = value.clone();
            }
        }
        assert!(
            inbound_only_wireguard_endpoint_tags(&config).is_empty(),
            "endpoint must not be suppressed when referenced by {name} detour"
        );
    }
}

#[test]
fn wireguard_endpoint_nested_logical_route_references_are_detected() {
    let tag = "srv-srv_AmneziaWG_2";
    let outbound_config = json!({
        "endpoints": [{"type": "wireguard", "tag": tag}],
        "outbounds": [{"type": "direct", "tag": "direct"}],
        "route": {
            "rules": [{
                "type": "logical",
                "mode": "and",
                "rules": [{"inbound": [tag], "outbound": tag}]
            }],
            "final": "direct"
        }
    });
    assert!(inbound_only_wireguard_endpoint_tags(&outbound_config).is_empty());

    let inbound_only_config = json!({
        "endpoints": [{"type": "wireguard", "tag": tag}],
        "outbounds": [{"type": "direct", "tag": "direct"}],
        "route": {
            "rules": [{
                "type": "logical",
                "mode": "and",
                "rules": [{"inbound": [tag]}]
            }],
            "final": "direct"
        }
    });
    assert_eq!(
        inbound_only_wireguard_endpoint_tags(&inbound_only_config),
        vec![tag.to_string()]
    );
}

#[test]
fn dns_upstream_errors_ignore_stale_cumulative_counters() {
    let now = 1_000_000;
    let servers = json!([
        {
            "errors_total": 9,
            "last_error_unix": now - 2_964,
            "last_seen_unix": now - 2_964
        },
        {
            "errors_total": 2,
            "last_error_unix": now - 110_664,
            "last_seen_unix": now - 27
        },
        {
            "errors_total": 0,
            "last_error_unix": 0,
            "last_seen_unix": now - 27
        }
    ]);

    assert_eq!(
        dns_upstream_error_total(servers.as_array().unwrap(), now),
        0
    );
}

#[test]
fn dns_upstream_errors_count_recent_failure_without_later_activity() {
    let now = 1_000_000;
    let servers = json!([{
        "errors_total": 9,
        "last_error_unix": now - 120,
        "last_seen_unix": now - 120
    }]);

    assert_eq!(
        dns_upstream_error_total(servers.as_array().unwrap(), now),
        9
    );
}

#[test]
fn dns_upstream_errors_keep_recent_failure_with_later_activity() {
    let now = 1_000_000;
    let last_error = now - 120;
    // Core v0.6.6 advances last_seen_unix on both REFUSED and NOERROR,
    // leaving last_error_unix and errors_total unchanged.
    for (queries_total, last_seen) in [(6, last_error + 1), (7, last_error + 2)] {
        let servers = [json!({
            "queries_total": queries_total,
            "errors_total": 5,
            "servfail_total": 5,
            "last_error_unix": last_error,
            "last_seen_unix": last_seen,
        })];
        assert_eq!(dns_upstream_error_total(&servers, now), 5);
    }
}

#[test]
fn dns_upstream_errors_respect_window_boundaries_across_servers() {
    let now = 1_000_000;
    let servers = [
        json!({"errors_total": 2, "last_error_unix": now}),
        json!({"errors_total": 3, "last_error_unix": now - 600}),
        json!({"errors_total": 9, "last_error_unix": now - 601}),
        json!({"errors_total": 9, "last_error_unix": now + 1}),
    ];
    assert_eq!(dns_upstream_error_total(&servers, now), 5);
}

#[test]
fn dns_upstream_errors_sum_cumulative_counters_without_overflow() {
    let now = 1_000_000;
    for total in [1, 2, 5] {
        let servers = [json!({"errors_total": total, "last_error_unix": now})];
        assert_eq!(dns_upstream_error_total(&servers, now), total);
    }
    let servers = [
        json!({"errors_total": u64::MAX, "last_error_unix": now}),
        json!({"errors_total": 1, "last_error_unix": now}),
    ];
    assert_eq!(dns_upstream_error_total(&servers, now), u64::MAX);
}

#[test]
fn dns_upstream_errors_keep_legacy_fallback_without_timestamps() {
    let servers = [
        json!({"errors_total": 2}),
        json!({"errors_total": 1, "last_error_unix": 0}),
        json!({"errors_total": 1, "last_error_unix": -1}),
        json!({"errors_total": 1, "last_error_unix": null}),
    ];
    assert_eq!(dns_upstream_error_total(&servers, 1_000_000), 5);
}

#[test]
fn dns_upstream_errors_preserve_the_doctor_warning_threshold() {
    let now = unix_now_secs();
    let dir = std::env::temp_dir().join(format!("tachyon_diag_dns_{}", std::process::id()));
    let state = AppState::load_or_create(dir.join("store.json")).unwrap();
    let store = RouterStoreData::default();
    let live = crate::store::LiveTelemetry {
        core_running: true,
        dns_healthy: true,
        wan_healthy: true,
        dns_upstream_errors: 9,
        ..Default::default()
    };
    let report = |health| {
        assemble_doctor_report(
            &state, &store, &live, None, health, None, None, None, false, "", true,
        )
    };
    for (total, expected_count) in [(4, None), (5, Some(5))] {
        let result = report(Some(json!({"dns": {"servers": [
            {"errors_total": total, "last_error_unix": now - 30, "last_seen_unix": now},
            {"errors_total": 9, "last_error_unix": now - 601}
        ]}})));
        let count = result
            .findings
            .iter()
            .find(|f| f.id == "dns_upstream_errors")
            .and_then(|f| f.evidence["dns_upstream_errors"].as_u64());
        assert_eq!(count, expected_count);
    }
    assert!(
        report(None)
            .findings
            .iter()
            .any(|f| { f.id == "dns_upstream_errors" && f.evidence["dns_upstream_errors"] == 9 })
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn dns_upstream_errors_do_not_drop_score_while_resolving_works() {
    let now = unix_now_secs();
    let dir = std::env::temp_dir().join(format!("tachyon_diag_dns_ok_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let state = AppState::load_or_create(dir.join("store.json")).unwrap();
    let store = RouterStoreData::default();
    let health = Some(json!({"dns": {"servers": [
        {"errors_total": 60, "last_error_unix": now - 30, "last_seen_unix": now}
    ]}}));
    let report = |live: &crate::store::LiveTelemetry| {
        assemble_doctor_report(
            &state,
            &store,
            live,
            None,
            health.clone(),
            None,
            None,
            None,
            false,
            "",
            true,
        )
    };

    // FakeIP/cache still answers probes: upstream counters stay visible but
    // are suppressed, so the health score does not drop.
    let resolving = crate::store::LiveTelemetry {
        core_running: true,
        dns_healthy: true,
        wan_healthy: true,
        ..Default::default()
    };
    let ok = report(&resolving);
    let finding = ok
        .findings
        .iter()
        .find(|f| f.id == "dns_upstream_errors")
        .expect("upstream finding kept for visibility");
    assert_eq!(finding.suppressed_by.as_deref(), Some("dns_resolving_ok"));
    assert!(
        !ok.findings
            .iter()
            .any(|f| f.id == "dns_upstream_errors" && f.suppressed_by.is_none()),
        "upstream errors must not be active while resolving answers"
    );

    // Resolver itself is failing: counters become an active finding again.
    let broken = crate::store::LiveTelemetry {
        core_running: true,
        dns_healthy: false,
        dns_fail_streak: 3,
        wan_healthy: true,
        ..Default::default()
    };
    let bad = report(&broken);
    assert!(
        bad.findings
            .iter()
            .any(|f| f.id == "dns_upstream_errors" && f.suppressed_by.is_none()),
        "upstream errors must stay active when the resolver fails"
    );
    assert!(
        bad.checks_passed < ok.checks_passed,
        "broken resolving must score lower: {} vs {}",
        bad.checks_passed,
        ok.checks_passed
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unselected_dead_pool_nodes_aggregate_into_single_finding() {
    let dir = std::env::temp_dir().join(format!("tachyon_diag_pool_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let state = AppState::load_or_create(dir.join("store.json")).unwrap();
    let mut store = RouterStoreData::default();

    // Compiled config: one selector group with one good and three dead members.
    let cfg_path = dir.join("config.json");
    std::fs::write(
        &cfg_path,
        serde_json::to_string_pretty(&json!({
            "outbounds": [
                {"type": "selector", "tag": "sel-Main", "outbounds": ["Good", "Dead1", "Dead2", "Dead3"]},
                {"type": "direct", "tag": "direct"}
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    store.settings.core_config_path = cfg_path.to_string_lossy().into_owned();

    let live = crate::store::LiveTelemetry {
        core_running: true,
        dns_healthy: true,
        wan_healthy: true,
        ..Default::default()
    };
    let health = json!({"outbounds": [
        {"tag": "sel-Main", "type": "Selector", "selected": "Good", "dial_ok": 40, "dial_fail": 0},
        {"tag": "Good", "dial_ok": 40, "dial_fail": 0},
        {"tag": "Dead1", "dial_ok": 0, "dial_fail": 12, "last_err_class": "tls_handshake_fail"},
        {"tag": "Dead2", "dial_ok": 1, "dial_fail": 9, "last_err_class": "connect_timeout"},
        {"tag": "Dead3", "dial_ok": 0, "dial_fail": 5, "last_err_class": "tls_handshake_fail"},
        {"tag": "Solo", "dial_ok": 0, "dial_fail": 7, "last_err_class": "tcp_reset"}
    ]});
    let report = assemble_doctor_report(
        &state,
        &store,
        &live,
        None,
        Some(health),
        None,
        None,
        None,
        false,
        "",
        true,
    );

    // Unselected pool members must not produce per-node warnings...
    for dead in ["Dead1", "Dead2", "Dead3"] {
        assert!(
            !report
                .findings
                .iter()
                .any(|f| f.id.starts_with("outbound_err_") && f.id.contains(dead)),
            "unselected pool member {dead} must be aggregated: {:?}",
            report.findings.iter().map(|f| &f.id).collect::<Vec<_>>()
        );
    }
    // ...but they are still reported as one aggregated line per group.
    let agg = report
        .findings
        .iter()
        .find(|f| f.id == "outbound_pool_unselected_sel-Main")
        .expect("aggregated pool finding");
    assert_eq!(agg.evidence["count"], 3);
    assert_eq!(agg.quick_fix_id, "reselect_outbound_group:sel-Main");

    // A failing outbound outside any pool keeps its per-node warning.
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.id.starts_with("outbound_err_") && f.id.contains("Solo")),
        "standalone failing outbound must keep a per-node finding"
    );
    assert!(
        !report.findings.iter().any(|f| f.id.contains("Good")),
        "healthy selected node must not be reported"
    );

    // If the *selected* node fails, it keeps its per-node warning.
    let health2 = json!({"outbounds": [
        {"tag": "sel-Main", "type": "Selector", "selected": "Good", "dial_ok": 0, "dial_fail": 0},
        {"tag": "Good", "dial_ok": 0, "dial_fail": 11, "last_err_class": "tls_handshake_fail"},
        {"tag": "Dead2", "dial_ok": 1, "dial_fail": 9, "last_err_class": "connect_timeout"}
    ]});
    let report2 = assemble_doctor_report(
        &state,
        &store,
        &live,
        None,
        Some(health2),
        None,
        None,
        None,
        false,
        "",
        true,
    );
    assert!(
        report2
            .findings
            .iter()
            .any(|f| f.id.starts_with("outbound_err_") && f.id.contains("Good")),
        "failing selected node must keep a per-node finding"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn route_trace_json_matches_main_telegram_and_reflects_nft_state() {
    let mut store = RouterStoreData::default();
    store.settings.fakeip_enabled = true;
    store.sections = vec![
        RoutingSection {
            id: "ByPass".to_string(),
            label: "ByPass".to_string(),
            enabled: true,
            action: "bypass".to_string(),
            connection_type: "direct".to_string(),
            condition_refs: vec!["cond_ByPass".to_string()],
            community_lists: vec!["russia_outside".to_string()],
            ..Default::default()
        },
        RoutingSection {
            id: "Main".to_string(),
            label: "Main".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "vless".to_string(),
            condition_refs: vec!["cond_Main".to_string()],
            outbound_source_refs: vec!["sub_1".to_string()],
            ..Default::default()
        },
    ];
    store.conditions = vec![
        TrafficCondition {
            id: "cond_ByPass".to_string(),
            enabled: true,
            name: "cond_ByPass".to_string(),
            condition_type: "atomic".to_string(),
            community_lists: vec!["russia_outside".to_string()],
            ..Default::default()
        },
        TrafficCondition {
            id: "cond_Main".to_string(),
            enabled: true,
            name: "cond_Main".to_string(),
            condition_type: "atomic".to_string(),
            community_lists: vec!["telegram".to_string()],
            ..Default::default()
        },
    ];

    let active = build_route_trace_json(&store, "192.168.1.100", "t.me", "", 443, "tcp", true);
    assert_eq!(active["verdict"], "proxied");
    assert_eq!(active["action"], "proxy");
    assert_eq!(active["matched_section"], "Main");
    assert_eq!(
        active["stages"]["5_nftables_interception"]["intercepted"],
        true
    );
    assert_eq!(
        active["stages"]["5_nftables_interception"]["action"],
        "tproxy"
    );

    let inactive = build_route_trace_json(&store, "192.168.1.100", "t.me", "", 443, "tcp", false);
    assert_eq!(inactive["verdict"], "proxied");
    assert_eq!(
        inactive["stages"]["5_nftables_interception"]["intercepted"],
        false
    );
    assert_eq!(
        inactive["stages"]["5_nftables_interception"]["action"],
        "nft_inactive"
    );
}

#[test]
fn test_parse_firewall_flow_offloading() {
    let sw_only = r#"
config defaults
	option syn_flood '1'
	option flow_offloading '1'
	option flow_offloading_hw '0'

config zone
	option name 'wan'
"#;
    assert_eq!(parse_firewall_flow_offloading(sw_only), (true, false));

    let both_hw = r#"
config defaults
	option flow_offloading '1'
	option flow_offloading_hw '1'
"#;
    assert_eq!(parse_firewall_flow_offloading(both_hw), (true, true));

    let zone_decoy_only = r#"
config defaults
	option flow_offloading '0'

config zone
	option name 'lan'
	option flow_offloading '1'
	option flow_offloading_hw '1'
"#;
    assert_eq!(
        parse_firewall_flow_offloading(zone_decoy_only),
        (false, false)
    );
}

#[test]
fn test_parse_dns_a_response_valid_normal_and_truncated() {
    // FakeIP 198.18.0.25 with compressed answer name (0xC0 0x0C) for `probe.example.com`
    let fakeip_pkt: &[u8] = &[
        0x54, 0x43, 0x81, 0x80, // Header: ID, QR=1, RD=1, RA=1
        0x00, 0x01, 0x00, 0x01, // QDCOUNT=1, ANCOUNT=1
        0x00, 0x00, 0x00, 0x00, // NSCOUNT=0, ARCOUNT=0
        5, b'p', b'r', b'o', b'b', b'e', 7, b'e', b'x', b'a', b'm', b'p', b'l', b'e', 3, b'c',
        b'o', b'm', 0, // QNAME
        0x00, 0x01, 0x00, 0x01, // QTYPE=A, QCLASS=IN
        0xC0, 0x0C, // Answer NAME pointer to offset 12
        0x00, 0x01, 0x00, 0x01, // TYPE=A, CLASS=IN
        0x00, 0x00, 0x00, 0x3C, // TTL=60
        0x00, 0x04, // RDLENGTH=4
        198, 18, 0, 25, // RDATA=198.18.0.25
    ];
    assert_eq!(
        parse_dns_a_response(fakeip_pkt),
        (true, "198.18.0.25".to_string())
    );

    // Normal public IP 93.184.216.34
    let mut normal_pkt = fakeip_pkt.to_vec();
    let n = normal_pkt.len();
    normal_pkt[n - 4..n].copy_from_slice(&[93, 184, 216, 34]);
    assert_eq!(
        parse_dns_a_response(&normal_pkt),
        (false, "93.184.216.34".to_string())
    );

    // Truncated packets must return safely without panics
    assert_eq!(
        parse_dns_a_response(&fakeip_pkt[..8]),
        (false, String::new())
    );
    assert_eq!(
        parse_dns_a_response(&fakeip_pkt[..fakeip_pkt.len() - 2]),
        (false, String::new())
    );
}

#[test]
fn test_parse_dns_fakeip_response_aaaa_and_noerror_suppression() {
    // FakeIPv6 fc00::19 (AAAA rtype=28)
    let aaaa_fakeip: &[u8] = &[
        0x54, 0x43, 0x81, 0x80, // QR=1, RCODE=0
        0x00, 0x01, 0x00, 0x01, // QD=1, AN=1
        0x00, 0x00, 0x00, 0x00, //
        5, b'p', b'r', b'o', b'b', b'e', 7, b'e', b'x', b'a', b'm', b'p', b'l', b'e', 3, b'c',
        b'o', b'm', 0, //
        0x00, 0x1c, 0x00, 0x01, // QTYPE=AAAA
        0xC0, 0x0C, // ptr
        0x00, 0x1c, 0x00, 0x01, // TYPE=AAAA
        0x00, 0x00, 0x00, 0x3C, // TTL
        0x00, 0x10, // RDLENGTH=16
        0xfc, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x19, // fc00::19
    ];
    assert_eq!(
        parse_dns_fakeip_response(aaaa_fakeip, "198.18.0.0/15", "fc00::/18"),
        (true, "fc00::19".to_string(), 0)
    );

    // Public AAAA 2001:4860:4860::8888 is not FakeIP
    let mut aaaa_pub = aaaa_fakeip.to_vec();
    let n = aaaa_pub.len();
    aaaa_pub[n - 16..n].copy_from_slice(&[
        0x20, 0x01, 0x48, 0x60, 0x48, 0x60, 0, 0, 0, 0, 0, 0, 0, 0, 0x88, 0x88,
    ]);
    assert_eq!(
        parse_dns_fakeip_response(&aaaa_pub, "198.18.0.0/15", "fc00::/18"),
        (false, "2001:4860:4860::8888".to_string(), 0)
    );

    // Suppressed AAAA: predefined NOERROR (rcode=0, ancount=0)
    let aaaa_noerror: &[u8] = &[
        0x54, 0x43, 0x81, 0x80, // QR=1, RCODE=0
        0x00, 0x01, 0x00, 0x00, // QD=1, AN=0
        0x00, 0x00, 0x00, 0x00, //
        5, b'p', b'r', b'o', b'b', b'e', 7, b'e', b'x', b'a', b'm', b'p', b'l', b'e', 3, b'c',
        b'o', b'm', 0, //
        0x00, 0x1c, 0x00, 0x01, //
    ];
    assert_eq!(
        parse_dns_fakeip_response(aaaa_noerror, "198.18.0.0/15", "fc00::/18"),
        (false, String::new(), 0)
    );
}

#[test]
fn test_evaluate_odhcpd_ipv6_dns() {
    assert!(evaluate_odhcpd_ipv6_dns("", false).0);

    let no_dns = r#"
config dhcp 'lan'
	option interface 'lan'
	option dhcpv6 'server'
	option ra 'server'
	option ra_dns '0'
"#;
    assert!(!evaluate_odhcpd_ipv6_dns(no_dns, true).0);

    let with_ra_dns = r#"
config dhcp 'lan'
	option dhcpv6 'server'
	option ra_dns '1'
"#;
    assert!(evaluate_odhcpd_ipv6_dns(with_ra_dns, true).0);

    let with_dns_list = r#"
config dhcp 'lan'
	option dhcpv6 'server'
	list dns 'fd00::1'
"#;
    assert!(evaluate_odhcpd_ipv6_dns(with_dns_list, true).0);
}

#[test]
fn test_source_macs_resolution_and_route_trace_fields() {
    let arp = "\
IP address       HW type     Flags       HW address            Mask     Device
192.168.1.50     0x1         0x2         AA:BB:CC:DD:EE:FF     *        br-lan
";
    let leases = "1700000000 11:22:33:44:55:66 192.168.1.77 laptop *";
    let table = parse_mac_ip_table(arp, leases);

    let mut store = RouterStoreData::default();
    store.settings.ipv6_mode = "auto".to_string();
    store.sections = vec![RoutingSection {
        id: "MacSec".to_string(),
        label: "MacSec".to_string(),
        enabled: true,
        action: "proxy".to_string(),
        connection_type: "vless".to_string(),
        condition_refs: vec!["cond_mac".to_string()],
        outbound_source_refs: vec!["sub_1".to_string()],
        ..Default::default()
    }];
    store.conditions = vec![TrafficCondition {
        id: "cond_mac".to_string(),
        enabled: true,
        name: "MAC Target".to_string(),
        condition_type: "atomic".to_string(),
        source_macs: vec!["aa-bb-cc-dd-ee-ff".to_string()],
        user_domains: vec!["example.org".to_string()],
        ..Default::default()
    }];

    let trace = build_route_trace_json_with_mac_table(&RouteTraceInput {
        d: &store,
        client_ip: "192.168.1.50",
        domain: "example.org",
        target_or_ip: "",
        port: 443,
        protocol: "tcp",
        nft_active: true,
        wan6_available: false,
        mac_table: &table,
    });
    assert_eq!(trace["matched_section_id"], "MacSec");
    assert_eq!(trace["query"]["client_mac"], "aa:bb:cc:dd:ee:ff");
    assert_eq!(trace["ipv6_effective_state"], "leak_guard");
    assert_eq!(trace["runtime_dns_strategy"], "ipv4_only");
    assert_eq!(
        trace["stages"]["4_dns_decision"]["ipv6_effective_state"],
        "leak_guard"
    );
    assert_eq!(
        trace["stages"]["4_dns_decision"]["runtime_dns_strategy"],
        "ipv4_only"
    );

    let miss = build_route_trace_json_with_mac_table(&RouteTraceInput {
        d: &store,
        client_ip: "192.168.1.77",
        domain: "example.org",
        target_or_ip: "",
        port: 443,
        protocol: "tcp",
        nft_active: true,
        wan6_available: false,
        mac_table: &table,
    });
    assert_eq!(miss["matched_section_id"], "final");
    assert_eq!(miss["action"], "direct");
    assert_eq!(miss["query"]["client_mac"], "11:22:33:44:55:66");
}

#[test]
fn test_source_policy_macs_in_route_trace() {
    let arp = "\
IP address       HW type     Flags       HW address            Mask     Device
192.168.1.50     0x1         0x2         AA:BB:CC:DD:EE:FF     *        br-lan
";
    let leases = "1700000000 11:22:33:44:55:66 192.168.1.77 laptop *";
    let table = parse_mac_ip_table(arp, leases);

    let mut store = RouterStoreData::default();
    store.settings.ipv6_mode = "auto".to_string();
    store.sections = vec![RoutingSection {
        id: "PolicySec".to_string(),
        label: "PolicySec".to_string(),
        enabled: true,
        action: "proxy".to_string(),
        connection_type: "vless".to_string(),
        condition_refs: vec!["cond_policy".to_string()],
        outbound_source_refs: vec!["sub_1".to_string()],
        ..Default::default()
    }];
    store.conditions = vec![TrafficCondition {
        id: "cond_policy".to_string(),
        enabled: true,
        name: "Policy Target".to_string(),
        condition_type: "atomic".to_string(),
        source_policies: vec!["Policy1".to_string()],
        resolved_policy_macs: vec!["aa-bb-cc-dd-ee-ff".to_string()],
        user_domains: vec!["example.org".to_string()],
        ..Default::default()
    }];

    let trace = build_route_trace_json_with_mac_table(&RouteTraceInput {
        d: &store,
        client_ip: "192.168.1.50",
        domain: "example.org",
        target_or_ip: "",
        port: 443,
        protocol: "tcp",
        nft_active: true,
        wan6_available: false,
        mac_table: &table,
    });
    assert_eq!(trace["matched_section_id"], "PolicySec");
    assert_eq!(trace["query"]["client_mac"], "aa:bb:cc:dd:ee:ff");

    let miss = build_route_trace_json_with_mac_table(&RouteTraceInput {
        d: &store,
        client_ip: "192.168.1.77",
        domain: "example.org",
        target_or_ip: "",
        port: 443,
        protocol: "tcp",
        nft_active: true,
        wan6_available: false,
        mac_table: &table,
    });
    assert_eq!(miss["matched_section_id"], "final");
    assert_eq!(miss["action"], "direct");
    assert_eq!(miss["query"]["client_mac"], "11:22:33:44:55:66");
}

#[test]
fn test_ipv6_leak_summary_and_fakeip_probe_fields() {
    let mut store = RouterStoreData::default();
    store.settings.fakeip_inet4_range = "198.18.0.0/16".to_string();
    store.settings.fakeip_inet6_range = "fd12::/64".to_string();
    store.settings.ipv6_leak_guard = true;

    let leak = build_ipv6_leak_summary(
        &store,
        crate::store::EffectiveIpv6State::LeakGuard,
        "2001:4860::1",
        "",
        false,
    );
    assert_eq!(leak["direct_ipv6"], "2001:4860::1");
    assert_eq!(leak["ipv6_leaked"], true);
    assert_eq!(leak["ipv6_leak_guard"], true);
    assert_eq!(leak["ipv6_effective_state"], "leak_guard");
    assert_eq!(leak["wan6_available"], true);
    assert_eq!(leak["nft_leak_guard_present"], false);

    let probe_proxy = format_fakeip_probe_payload(FakeIpProbePayloadInput {
        d: &store,
        ipv6_state: crate::store::EffectiveIpv6State::Full,
        via_proxy: true,
        v4_ok: true,
        v4_ip: "203.0.113.5",
        v6_ok: true,
        v6_ip: "fd12::5",
        aaaa_suppressed: false,
    });
    assert_eq!(probe_proxy["IPv4"], "203.0.113.5");
    assert_eq!(probe_proxy["fakeip_inet4_range"], "198.18.0.0/16");
    assert_eq!(probe_proxy["fakeip_inet6_range"], "fd12::/64");
}

#[test]
fn test_route_explain_ipv6_auto_matches_core_wan6_available() {
    let mut store = RouterStoreData::default();
    store.settings.ipv6_mode = "auto".to_string();
    store.settings.enable_ipv6 = false;
    store.settings.ipv6_leak_guard = true;
    store.settings.dns_strategy = "prefer_ipv4".to_string();
    let table = route_explain::MacIpTable::default();

    let with_v6 = route_explain::build_route_trace_json_with_mac_table(&RouteTraceInput {
        d: &store,
        client_ip: "192.0.2.10",
        domain: "example.com",
        target_or_ip: "",
        port: 443,
        protocol: "tcp",
        nft_active: true,
        wan6_available: true,
        mac_table: &table,
    });
    assert_eq!(with_v6["ipv6_effective_state"], "full");
    assert_eq!(
        with_v6["stages"]["4_dns_decision"]["runtime_dns_strategy"],
        "prefer_ipv4"
    );

    let without_v6 = route_explain::build_route_trace_json_with_mac_table(&RouteTraceInput {
        d: &store,
        client_ip: "192.0.2.10",
        domain: "example.com",
        target_or_ip: "",
        port: 443,
        protocol: "tcp",
        nft_active: true,
        wan6_available: false,
        mac_table: &table,
    });
    assert_eq!(without_v6["ipv6_effective_state"], "leak_guard");
    assert_eq!(
        without_v6["stages"]["4_dns_decision"]["runtime_dns_strategy"],
        "ipv4_only"
    );
}

#[test]
fn test_effective_rulesets_dir_and_tls13_and_cidr_explain() {
    let mut settings = crate::store::GlobalSettings {
        lite_mode: false,
        ..Default::default()
    };
    assert_eq!(
        effective_rulesets_dir(&settings),
        std::path::PathBuf::from("/etc/tachyon/rulesets")
    );
    settings.lite_mode = true;
    assert_eq!(
        effective_rulesets_dir(&settings),
        crate::store::runtime_state_dir().join("rulesets")
    );

    let hello = build_tls_client_hello("example.com");
    assert!(hello.len() > 100);
    assert_eq!(hello[0], 0x16);
    assert_eq!(hello[5], 0x01);
    // ClientHello advertises both TLS 1.3 (0x0304) and TLS 1.2 (0x0303)
    assert!(hello.windows(4).any(|w| w == [0x03, 0x04, 0x03, 0x03]));
    assert!(hello.windows(2).any(|w| w == [0xc0, 0x2f]));

    // Synthetic TLS 1.3 ServerHello with supported_versions (0x002b) = 0x0304
    let mut sh = vec![
        0x16, 0x03, 0x03, 0x00, 0x30, 0x02, 0x00, 0x00, 0x2c, 0x03, 0x03,
    ];
    sh.extend_from_slice(&[0u8; 32]); // random
    sh.push(0); // sid len
    sh.extend_from_slice(&[0x13, 0x01, 0x00]); // cipher + comp
    sh.extend_from_slice(&[0x00, 0x06, 0x00, 0x2b, 0x00, 0x02, 0x03, 0x04]);
    let payload_len = (sh.len() - 5) as u16;
    sh[3..5].copy_from_slice(&payload_len.to_be_bytes());
    let hs_len = (sh.len() - 9) as u32;
    sh[6] = ((hs_len >> 16) & 0xff) as u8;
    sh[7] = ((hs_len >> 8) & 0xff) as u8;
    sh[8] = (hs_len & 0xff) as u8;
    assert_eq!(inspect_tls_server_hello(&sh), (true, true));

    // Synthetic TLS 1.2 ServerHello without supported_versions 0x0304
    let mut sh12 = vec![
        0x16, 0x03, 0x03, 0x00, 0x2c, 0x02, 0x00, 0x00, 0x28, 0x03, 0x03,
    ];
    sh12.extend_from_slice(&[0u8; 32]);
    sh12.extend_from_slice(&[0x00, 0xc0, 0x2f, 0x00, 0x00, 0x00]);
    assert_eq!(inspect_tls_server_hello(&sh12), (true, false));

    // TLS Alert is not treated as ServerHello
    assert_eq!(
        inspect_tls_server_hello(&[0x15, 0x03, 0x03, 0x00, 0x02, 0x02, 70]),
        (false, false)
    );

    let mut store = RouterStoreData::default();
    store.sections[0].enabled = true;
    store.sections[0].action = "proxy".to_string();
    store.sections[0].exclude_subnets = vec!["10.20.0.0/16".to_string()];
    let excl_res = explain_route(&store, "192.168.1.50", "10.20.30.40", 443, "tcp");
    assert_eq!(excl_res.matched_section, "Прямой маршрут (Direct)");
}

#[test]
fn test_excluded_domain_prefixes_and_proxy_probe_helpers() {
    let store = RouterStoreData {
        sections: vec![RoutingSection {
            id: "sec_blk".to_string(),
            enabled: true,
            label: "Block".to_string(),
            action: "block".to_string(),
            connection_type: "block".to_string(),
            user_domains: vec!["example.com".to_string()],
            exclude_domains: vec![
                "full:good.example.com".to_string(),
                "keyword:safe".to_string(),
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    let res_good = explain_route(&store, "192.168.1.50", "good.example.com", 443, "tcp");
    assert_ne!(res_good.selected_outbound, "block");
    let res_bad = explain_route(&store, "192.168.1.50", "bad.example.com", 443, "tcp");
    assert_eq!(res_bad.selected_outbound, "block");

    assert_eq!(
        mask_proxy_probe_ip("203.0.113.42\n").as_deref(),
        Some("X.X.X.42")
    );
    assert!(is_retryable_proxy_probe_error("HTTP 429 Too Many Requests"));
    assert!(!is_retryable_proxy_probe_error("203.0.113.42"));

    let cfg_with_diag = json!({
        "inbounds": [
            { "tag": "service-mixed-in", "listen_port": 4534 },
            { "tag": "tg-bot-in", "listen_port": 4535 },
            { "tag": "diag-proxy-in", "listen_port": 4536 }
        ],
        "route": {
            "rules": [
                { "inbound": ["tg-bot-in"], "outbound": "direct" },
                { "inbound": ["diag-proxy-in"], "outbound": "sel-Main" }
            ]
        }
    })
    .to_string();
    assert_eq!(read_fakeip_probe_proxy_port_from_str(&cfg_with_diag), 4536);

    let cfg_fallback = json!({
        "inbounds": [
            { "tag": "service-mixed-in", "listen_port": 4534 },
            { "tag": "tg-bot-in", "listen_port": 4535 }
        ],
        "route": {
            "rules": [
                { "inbound": ["tg-bot-in"], "outbound": "direct" }
            ]
        }
    })
    .to_string();
    assert_eq!(read_fakeip_probe_proxy_port_from_str(&cfg_fallback), 4534);
}

#[test]
fn test_community_subnet_ip_match_refilter_and_aliases() {
    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("tachyon_diag_sub_{}_{uniq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("community-subnets-refilter.lst"),
        "203.0.113.0/24\n2001:db8:4::/48\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("community-subnets-antifilter.lst"),
        "198.51.100.10\n",
    )
    .unwrap();

    let dirs = vec![dir.clone()];
    assert!(check_community_ip_match_in_dirs(
        "203.0.113.42",
        "refilter",
        &dirs
    ));
    assert!(check_community_ip_match_in_dirs(
        "2001:db8:4::99",
        "refilter",
        &dirs
    ));
    assert!(check_community_ip_match_in_dirs(
        "198.51.100.10",
        "antifilter_community",
        &dirs
    ));
    assert!(!check_community_ip_match_in_dirs(
        "198.51.100.11",
        "antifilter_community",
        &dirs
    ));

    let cond_on = crate::store::TrafficCondition {
        id: "c1".to_string(),
        enabled: true,
        name: "Refilter".to_string(),
        community_lists: vec!["refilter".to_string(), "antifilter_community".to_string()],
        community_subnets: true,
        ..Default::default()
    };
    assert!(match_condition_community_lists_in_dirs(&cond_on, "203.0.113.42", &dirs).is_some());

    let cond_off = crate::store::TrafficCondition {
        community_subnets: false,
        ..cond_on
    };
    assert!(match_condition_community_lists_in_dirs(&cond_off, "203.0.113.42", &dirs).is_none());

    let cond_explicit = crate::store::TrafficCondition {
        id: "c2".to_string(),
        enabled: true,
        name: "RefilterSub".to_string(),
        community_subnets: false,
        rule_set_with_subnets: vec!["refilter".to_string()],
        ..Default::default()
    };
    assert!(
        match_condition_community_lists_in_dirs(&cond_explicit, "203.0.113.42", &dirs).is_some()
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_rule_set_content_match_reads_list_files() {
    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("tachyon_diag_trs_{}_{uniq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("rutracker_lampa.lst"),
        "# comment\nrutracker.org\nother-tracker.example\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("json_only-ruleset.json"),
        r#"{"rules":[{"domain_suffix":["json-tracker.example"]}]}"#,
    )
    .unwrap();

    let cond = crate::store::TrafficCondition {
        id: "c_content".to_string(),
        enabled: true,
        name: "ContentCheck".to_string(),
        condition_type: "atomic".to_string(),
        rule_set: vec![
            "trs-rutracker_lampa".to_string(),
            "trs-json_only".to_string(),
        ],
        ..Default::default()
    };
    let dirs = [dir.clone()];

    // домен из содержимого .lst матчится как суффикс домена
    let hit = match_condition_community_lists_in_dirs(&cond, "rutracker.org", &dirs);
    assert!(
        hit.as_deref()
            .is_some_and(|r| r.contains("rutracker_lampa")),
        "{hit:?}"
    );
    assert!(match_condition_community_lists_in_dirs(&cond, "new.rutracker.org", &dirs).is_some());
    // содержимое *-ruleset.json тоже проверяется
    assert!(
        match_condition_community_lists_in_dirs(&cond, "cdn.json-tracker.example", &dirs).is_some()
    );
    // прочитанные списки без совпадений — явное несовпадение, а не неопределённость
    assert!(match_condition_community_lists_in_dirs(&cond, "example.org", &dirs).is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_route_explain_marks_missing_ruleset_content_undetermined() {
    let store = RouterStoreData {
        sections: vec![RoutingSection {
            id: "sec_proxy_573".to_string(),
            enabled: true,
            label: "Proxy 573".to_string(),
            action: "proxy".to_string(),
            connection_type: "vless".to_string(),
            condition_refs: vec!["cond_missing_content".to_string()],
            ..Default::default()
        }],
        conditions: vec![TrafficCondition {
            id: "cond_missing_content".to_string(),
            enabled: true,
            name: "Missing content".to_string(),
            condition_type: "atomic".to_string(),
            rule_set: vec!["trs_missing_content_573".to_string()],
            ..Default::default()
        }],
        ..Default::default()
    };

    let res = explain_route(&store, "192.168.1.50", "rutracker.org", 443, "tcp");
    // содержимое списка прочитать нельзя — исход неопределённый, а не определённый Direct
    assert_eq!(res.matched_condition_id, "unknown");
    assert_eq!(res.matched_section_id, "unknown");
    assert!(
        res.matched_reason.contains("trs_missing_content_573"),
        "{}",
        res.matched_reason
    );
    assert!(
        res.matched_reason.contains("неопределённый"),
        "{}",
        res.matched_reason
    );
    assert!(res.trace_steps.iter().any(|s| s.contains("неопределённый")));
}

#[tokio::test]
async fn test_diagnostics_english_mode_contains_no_cyrillic() {
    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("tachyon_diag_en_{}_{uniq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let state = crate::store::AppState::load_or_create(dir.join("store.json")).unwrap();
    {
        let mut d = state.data.write().await;
        d.settings.lang = "en".to_string();
        d.sections[0].enabled = true;
    }
    let d_snapshot = state.data.read().await.clone();

    let has_cyrillic = |s: &str| s.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c));

    let doc = run_local_doctor(&state).await;
    assert!(
        !has_cyrillic(&doc.summary),
        "doctor summary must be English: {}",
        doc.summary
    );
    for sub in &doc.subsystems {
        let txt = sub.to_string();
        assert!(!has_cyrillic(&txt), "doctor subsystem has Cyrillic: {txt}");
    }
    for finding in &doc.findings {
        assert!(
            !has_cyrillic(&finding.title)
                && !has_cyrillic(&finding.detail)
                && !has_cyrillic(&finding.quick_fix_label),
            "doctor finding has Cyrillic: {finding:?}"
        );
    }

    let leak = run_leak_check(&state, None).await;
    let verdict = leak.get("verdict").and_then(Value::as_str).unwrap_or("");
    assert!(
        !has_cyrillic(verdict),
        "leak verdict has Cyrillic: {verdict}"
    );

    let table = MacIpTable::default();
    let mut trace = build_route_trace_json_with_mac_table(&RouteTraceInput {
        d: &d_snapshot,
        client_ip: "192.168.1.50",
        domain: "example.org",
        target_or_ip: "",
        port: 443,
        protocol: "tcp",
        nft_active: true,
        wan6_available: false,
        mac_table: &table,
    });
    assert!(!has_cyrillic(
        trace["explanation"]["en"].as_str().unwrap_or("")
    ));
    // Strip compatibility Russian field before scanning the whole trace JSON for Cyrillic
    if let Some(exp) = trace.get_mut("explanation").and_then(Value::as_object_mut) {
        exp.remove("ru");
    }
    let trace_str = trace.to_string();
    assert!(
        !has_cyrillic(&trace_str),
        "route trace in EN mode contains Cyrillic: {trace_str}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_causal_suppression_wan_clock_and_core_stopped() {
    let mut wan_findings = vec![
        DoctorFinding {
            id: "wan_down".into(),
            severity: "critical".into(),
            subsystem: "wan".into(),
            title: "WAN down".into(),
            quick_fix_id: "fix_wan_interface".into(),
            ..Default::default()
        },
        DoctorFinding {
            id: "dns_unhealthy".into(),
            severity: "critical".into(),
            subsystem: "dns".into(),
            title: "DNS fail".into(),
            quick_fix_id: "flush_core_dns".into(),
            ..Default::default()
        },
        DoctorFinding {
            id: "outbound_err_tcp_reset_p1".into(),
            severity: "warning".into(),
            subsystem: "outbounds".into(),
            title: "Outbound fail".into(),
            quick_fix_id: "reset_outbound_pool:p1".into(),
            ..Default::default()
        },
    ];
    let roots = apply_causal_suppression(&mut wan_findings, false);
    assert_eq!(roots, vec!["WAN down".to_string()]);
    assert!(wan_findings[0].root_cause);
    assert_eq!(wan_findings[1].suppressed_by.as_deref(), Some("wan_down"));
    assert_eq!(wan_findings[2].suppressed_by.as_deref(), Some("wan_down"));

    let mut clock_findings = vec![
        DoctorFinding {
            id: "clock_skew".into(),
            severity: "critical".into(),
            subsystem: "time".into(),
            title: "Clock skew".into(),
            quick_fix_id: "fix_system_time".into(),
            ..Default::default()
        },
        DoctorFinding {
            id: "outbound_err_reality_auth_fail_v1".into(),
            severity: "warning".into(),
            subsystem: "outbounds".into(),
            title: "Reality fail".into(),
            quick_fix_id: "reset_outbound_pool:v1".into(),
            ..Default::default()
        },
    ];
    apply_causal_suppression(&mut clock_findings, false);
    assert_eq!(
        clock_findings[1].suppressed_by.as_deref(),
        Some("clock_skew")
    );

    let mut core_findings = vec![
        DoctorFinding {
            id: "core_stopped".into(),
            severity: "critical".into(),
            subsystem: "core".into(),
            title: "Core stopped".into(),
            quick_fix_id: "restart_core".into(),
            ..Default::default()
        },
        DoctorFinding {
            id: "config_drift".into(),
            severity: "warning".into(),
            subsystem: "config_sync".into(),
            title: "Config drift".into(),
            quick_fix_id: "hot_reload_core".into(),
            ..Default::default()
        },
    ];
    apply_causal_suppression(&mut core_findings, false);
    assert_eq!(
        core_findings[1].suppressed_by.as_deref(),
        Some("core_stopped")
    );
}

#[test]
fn test_risk_tiers_rag_and_incident_memory_cap() {
    assert_eq!(quick_fix_risk_tier("trim_core_memory"), "safe");
    assert_eq!(
        quick_fix_risk_tier("reset_outbound_pool:node1"),
        "disruptive"
    );
    assert_eq!(quick_fix_risk_tier("switch_to_doh"), "config_change");

    #[cfg(feature = "ai-doctor")]
    {
        let hits = search_knowledge_docs("FakeIP eviction dns");
        assert!(!hits.is_empty());
        assert_eq!(hits[0]["id"], "08_DNS_AND_FAKEIP");
    }

    let inc_path = std::env::temp_dir().join(format!(
        "tachyon-incidents-test-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&inc_path);
    for i in 0..35 {
        append_incident_in(
            &inc_path,
            IncidentRecord {
                id: format!("inc-{i}"),
                timestamp: 1_700_000_000 + i,
                subsystem: "dns".into(),
                root_cause: "dns fail".into(),
                fix_id: "flush_core_dns".into(),
                before_ok: false,
                after_ok: true,
                rolled_back: false,
                outcome: "verified_ok".into(),
                detail: "Bearer secret_val_xyz".into(),
                trigger: "manual".into(),
                before_findings: 1,
                after_findings: 0,
                duration_ms: 42,
            },
        );
    }
    let loaded = load_incidents_from(&inc_path);
    assert_eq!(loaded.len(), MAX_INCIDENTS);
    assert_eq!(loaded[0].id, "inc-5");
    assert!(!loaded[0].detail.contains("secret_val_xyz"));
    let _ = std::fs::remove_file(&inc_path);
}

#[tokio::test]
async fn test_apply_quick_fix_verified_dry_run_and_cooldown() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let _ = sock.read(&mut buf).await;
                let body = r#"{"ok":true}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let dir = std::env::temp_dir().join(format!("tachyon-qfix-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let cfg_file = dir.join("core-cfg.json");
    std::fs::write(
        &cfg_file,
        json!({
            "experimental": {
                "clash_api": {
                    "external_controller": addr.to_string(),
                    "secret": ""
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
    {
        let mut d = state.data.write().await;
        d.settings.core_config_path = cfg_file.to_string_lossy().into_owned();
        d.settings.clash_api_addr = addr.to_string();
        d.settings.clash_api_secret.clear();
    }
    let core = CoreManager::new(Arc::clone(&state));

    let dry = Box::pin(apply_quick_fix_verified(
        &state,
        &core,
        "trim_core_memory",
        true,
        false,
    ))
    .await
    .unwrap();
    assert!(dry.ok);
    assert!(dry.dry_run);
    assert_eq!(dry.risk_tier, "safe");

    let first = Box::pin(apply_quick_fix_verified(
        &state,
        &core,
        "trim_core_memory",
        false,
        false,
    ))
    .await
    .unwrap();
    assert!(first.ok, "msg={}", first.message);
    assert_eq!(first.status, "resolved");
    assert!(!first.cooldown_blocked);

    let second = Box::pin(apply_quick_fix_verified(
        &state,
        &core,
        "trim_core_memory",
        false,
        false,
    ))
    .await
    .unwrap();
    assert!(!second.ok);
    assert_eq!(second.status, "failed");
    assert!(second.cooldown_blocked);

    // Without reachable core API, trim_core_memory must fail instead of returning Ok.
    srv.abort();
    let _ = srv.await;
    let trim_fail = Box::pin(apply_quick_fix_verified(
        &state,
        &core,
        "trim_core_memory",
        false,
        true,
    ))
    .await
    .unwrap();
    assert!(!trim_fail.ok);
    assert_eq!(trim_fail.status, "failed");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_has_true_failover_backup_ignores_healthy_least_test() {
    let healthy_least_test = json!({
        "any_on_backup": true,
        "groups": [{
            "tag": "bal-main",
            "type": "URLTest",
            "mode": "least_test",
            "primary": "de-1",
            "current": "uk-1",
            "on_backup": true,
            "primary_healthy": true,
            "primary_failures": 0,
            "primary_quarantine_rem_s": 0
        }]
    });
    assert!(!has_true_failover_backup(Some(&healthy_least_test)));

    let true_failover = json!({
        "any_on_backup": true,
        "groups": [{
            "tag": "fo-main",
            "type": "URLTest",
            "mode": "failover",
            "primary": "de-1",
            "current": "uk-1",
            "on_backup": true,
            "primary_healthy": true,
            "primary_failures": 0,
            "primary_quarantine_rem_s": 0
        }]
    });
    assert!(has_true_failover_backup(Some(&true_failover)));

    let unhealthy_least_test = json!({
        "any_on_backup": true,
        "groups": [{
            "tag": "bal-main",
            "type": "URLTest",
            "mode": "least_test",
            "primary": "de-1",
            "current": "uk-1",
            "on_backup": true,
            "primary_healthy": false,
            "primary_failures": 2,
            "primary_quarantine_rem_s": 0
        }]
    });
    assert!(!has_true_failover_backup(Some(&unhealthy_least_test)));

    let manual_selector = json!({
        "any_on_backup": true,
        "groups": [{
            "tag": "sel-main",
            "type": "Selector",
            "mode": "selector",
            "primary": "de-1",
            "current": "uk-1",
            "on_backup": true,
            "primary_healthy": false,
            "primary_failures": 3,
            "primary_quarantine_rem_s": 10
        }]
    });
    assert!(!has_true_failover_backup(Some(&manual_selector)));

    let priority_failover = json!({
        "any_on_backup": true,
        "groups": [{
            "tag": "bal-prio",
            "type": "URLTest",
            "mode": "priority",
            "primary": "de-1",
            "current": "uk-1",
            "on_backup": true,
            "primary_healthy": false,
            "primary_failures": 1,
            "primary_quarantine_rem_s": 0
        }]
    });
    assert!(has_true_failover_backup(Some(&priority_failover)));
}

#[test]
fn test_local_doctor_ignores_builtin_block_outbound_and_blocked_by_outbound() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    let tmp =
        std::env::temp_dir().join(format!("tachyon_doctor_block_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("mkdir");
    let state = AppState::load_or_create(tmp.join("tachyon.json")).expect("state");
    let health = json!({
        "outbounds": [
            {
                "tag": "block",
                "dial_ok": 0,
                "dial_fail": 1455,
                "last_err_class": "io_other",
                "last_err_detail": "blocked by outbound"
            },
            {
                "tag": "vless-de",
                "dial_ok": 120,
                "dial_fail": 0,
                "last_err_class": ""
            }
        ]
    });
    let report = rt.block_on(build_doctor_report(
        &state,
        None,
        Some(health),
        None,
        None,
        None,
    ));
    assert!(
        !report
            .findings
            .iter()
            .any(|f| f.id.contains("block") || f.quick_fix_id.contains("block")),
        "builtin block outbound must not trigger failure findings: {:?}",
        report.findings
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_explain_route_section_excluded_ips_allows_later_section() {
    let mut store = RouterStoreData::default();
    store.outbound_sources.clear();
    store.sections.clear();
    store.conditions.clear();
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "s1".to_string(),
        enabled: true,
        source_type: "socks".to_string(),
        server: "198.51.100.1".to_string(),
        server_port: 1080,
        ..Default::default()
    });
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "s2".to_string(),
        enabled: true,
        source_type: "socks".to_string(),
        server: "198.51.100.2".to_string(),
        server_port: 1081,
        ..Default::default()
    });
    store.sections.push(crate::store::RoutingSection {
        id: "sec1".to_string(),
        enabled: true,
        action: "proxy".to_string(),
        connection_type: "proxy".to_string(),
        outbound_source_refs: vec!["s1".to_string()],
        excluded_ips: vec!["192.168.1.50".to_string()],
        user_domains: vec!["example.com".to_string()],
        ..Default::default()
    });
    store.sections.push(crate::store::RoutingSection {
        id: "sec2".to_string(),
        enabled: true,
        action: "proxy".to_string(),
        connection_type: "proxy".to_string(),
        outbound_source_refs: vec!["s2".to_string()],
        user_domains: vec!["example.com".to_string()],
        ..Default::default()
    });

    let excluded_res = explain_route(&store, "192.168.1.50", "example.com", 443, "tcp");
    assert_eq!(excluded_res.matched_section_id, "sec2");
    assert_eq!(excluded_res.resolved_outbound, "s2");

    let other_res = explain_route(&store, "192.168.1.51", "example.com", 443, "tcp");
    assert_eq!(other_res.matched_section_id, "sec1");
    assert_eq!(other_res.resolved_outbound, "s1");
}

#[test]
fn test_flow_offload_guard_quick_fix_and_file_check() {
    assert!(is_known_quick_fix("sync_flow_offload_guard"));
    assert_eq!(quick_fix_risk_tier("sync_flow_offload_guard"), "safe");

    let store = RouterStoreData::default();
    let dir = std::env::temp_dir().join(format!("tachyon_diag_offload_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let inc_file = dir.join("ruleset-post").join("10-tachyon-offload.nft");
    let legacy_file = dir
        .join("chain-pre")
        .join("forward")
        .join("10-tachyon-offload.nft");
    unsafe {
        std::env::set_var("TACHYON_FW4_INCLUDE_ROOT", &dir);
    }
    assert!(!flow_offload_guard_installed(&store, false));
    std::fs::create_dir_all(inc_file.parent().unwrap()).unwrap();
    std::fs::write(
        &inc_file,
        "insert rule inet fw4 forward meta mark & 0x20000000 != 0 ct state established,related accept\n",
    )
    .unwrap();
    assert!(!flow_offload_guard_installed(&store, false));
    std::fs::write(
        &inc_file,
        crate::net_stack::compile_fw4_flow_offload_guard(&store, false),
    )
    .unwrap();
    assert!(flow_offload_guard_installed(&store, false));
    std::fs::create_dir_all(legacy_file.parent().unwrap()).unwrap();
    std::fs::write(
        &legacy_file,
        "meta mark & 0x20000000 != 0 ct state established,related accept\n",
    )
    .unwrap();
    assert!(!flow_offload_guard_installed(&store, false));
    unsafe {
        std::env::remove_var("TACHYON_FW4_INCLUDE_ROOT");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_doctor_fix_and_disruptive_quick_fix_risk_tiers() {
    assert!(is_known_quick_fix("doctor_fix"));
    assert_eq!(quick_fix_risk_tier("restore_native_internet"), "disruptive");
    assert_eq!(quick_fix_risk_tier("enable_safe_bypass"), "disruptive");
    assert_eq!(quick_fix_risk_tier("flush_nftables"), "disruptive");
    assert_eq!(quick_fix_risk_tier("fix_resolv_symlink"), "disruptive");
}

#[test]
fn test_assemble_doctor_report_no_false_config_drift_on_mismatched_hash_format() {
    let dir = std::env::temp_dir().join(format!("tachyon_diag_drift_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let state = AppState::load_or_create(dir.join("store.json")).unwrap();
    let store = RouterStoreData::default();

    let mut live = crate::store::LiveTelemetry {
        core_running: true,
        nft_table_active: true,
        wan_healthy: true,
        dns_healthy: true,
        desired_config_digest: "abc123desired".to_string(),
        applied_config_digest: "xyz789core".to_string(),
        config_drift: false,
        ..Default::default()
    };
    let health = json!({ "config_state": { "digest": "xyz789core" } });
    let report_clean = assemble_doctor_report(
        &state,
        &store,
        &live,
        None,
        Some(health.clone()),
        None,
        None,
        None,
        false,
        "",
        true,
    );
    assert!(
        !report_clean.findings.iter().any(|f| f.id == "config_drift"),
        "mismatched digest string formats must not raise false config_drift when watchdog reports false"
    );

    live.config_drift = true;
    let report_drift = assemble_doctor_report(
        &state,
        &store,
        &live,
        None,
        Some(health),
        None,
        None,
        None,
        false,
        "",
        true,
    );
    assert!(
        report_drift.findings.iter().any(|f| f.id == "config_drift"),
        "real watchdog config_drift must still produce finding"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_entware_diagnostics_no_false_openwrt_alerts_and_reports_entware_issues() {
    use crate::platform::{FirewallKind, PlatformKind, StorageInfo, StorageKind};

    let dir = std::env::temp_dir().join(format!("tachyon_diag_entware_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let state = AppState::load_or_create(dir.join("store.json")).unwrap();
    let mut store = RouterStoreData::default();
    store.settings.proxy_mode = "tproxy".to_string();
    store.settings.smart_queue = true;

    let live_ok = crate::store::LiveTelemetry {
        core_running: true,
        nft_table_active: true,
        wan_healthy: true,
        dns_healthy: true,
        ..Default::default()
    };
    let pctx_healthy = PlatformDoctorContext {
        platform: PlatformKind::KeeneticEntware,
        firewall_kind: FirewallKind::Iptables,
        storage: StorageInfo {
            kind: StorageKind::UsbExternal,
            fs_type: "ext4".to_string(),
            mount_point: "/opt".to_string(),
            device: "/dev/sda1".to_string(),
            is_posix: true,
        },
        runtime_dir: PathBuf::from("/var/run/tachyon"),
        runtime_tmpfs_ok: true,
        has_iptables: true,
        has_ipset: true,
        has_dev_tun: true,
    };
    let report_ok = assemble_doctor_report_with_platform(
        &state,
        &store,
        &live_ok,
        None,
        None,
        None,
        None,
        None,
        true,
        "",
        false,
        false,
        &pctx_healthy,
    );
    for forbidden in [
        "flow_offloading_conflict",
        "flow_offloading_guard_missing",
        "odhcpd_ipv6_dns_missing",
        "dnsmasq_cascade_broken",
        "resolv_conf_invalid",
        "entware_non_posix_storage",
        "entware_runtime_not_tmpfs",
        "keenetic_tproxy_ppe_hint",
    ] {
        assert!(
            !report_ok.findings.iter().any(|f| f.id == forbidden),
            "unexpected finding '{forbidden}' on healthy Keenetic Entware: {:?}",
            report_ok.findings
        );
    }

    let mut live_with_noise = live_ok.clone();
    live_with_noise.recent_flight_failures = 7;
    live_with_noise.anomalies_count = 4;
    let report_noise = assemble_doctor_report_with_platform(
        &state,
        &store,
        &live_with_noise,
        None,
        None,
        None,
        None,
        None,
        true,
        "",
        false,
        false,
        &pctx_healthy,
    );
    assert!(
        !report_noise
            .findings
            .iter()
            .any(|f| f.id == "keenetic_tproxy_ppe_hint"),
        "keenetic_tproxy_ppe_hint must not trigger solely on flight failures/anomalies when TProxy hooks are active"
    );

    // Now simulate broken Entware environment: FAT32 USB, /opt/tmp runtime, missing ipset, inactive iptables chains
    let live_bad = crate::store::LiveTelemetry {
        core_running: true,
        nft_table_active: false,
        wan_healthy: true,
        dns_healthy: true,
        ..Default::default()
    };
    let pctx_bad = PlatformDoctorContext {
        platform: PlatformKind::KeeneticEntware,
        firewall_kind: FirewallKind::Iptables,
        storage: StorageInfo {
            kind: StorageKind::UsbExternal,
            fs_type: "vfat".to_string(),
            mount_point: "/opt".to_string(),
            device: "/dev/sda1".to_string(),
            is_posix: false,
        },
        runtime_dir: PathBuf::from("/opt/tmp/tachyon"),
        runtime_tmpfs_ok: false,
        has_iptables: false,
        has_ipset: false,
        has_dev_tun: false,
    };
    let report_bad = assemble_doctor_report_with_platform(
        &state, &store, &live_bad, None, None, None, None, None, true, "", false, false, &pctx_bad,
    );
    for expected in [
        "entware_iptables_missing",
        "entware_ipset_missing",
        "entware_runtime_not_tmpfs",
        "entware_non_posix_storage",
        "keenetic_tproxy_ppe_hint",
    ] {
        assert!(
            report_bad.findings.iter().any(|f| f.id == expected),
            "missing expected Entware finding '{expected}': {:?}",
            report_bad
                .findings
                .iter()
                .map(|f| &f.id)
                .collect::<Vec<_>>()
        );
    }
    assert!(is_known_quick_fix("reconcile_firewall"));
    assert_eq!(quick_fix_risk_tier("reconcile_firewall"), "disruptive");

    let fw_node = report_ok
        .pipeline_nodes
        .iter()
        .find(|n| n.get("id").and_then(Value::as_str) == Some("nftables"))
        .expect("firewall pipeline node");
    assert_eq!(
        fw_node.get("label").and_then(Value::as_str),
        Some("iptables")
    );

    let subs_json = serde_json::to_string(&report_ok.subsystems).unwrap();
    let sub_dns = report_ok
        .subsystems
        .iter()
        .find(|s| {
            s.get("name")
                .and_then(Value::as_str)
                .is_some_and(|n| n.starts_with("3."))
        })
        .expect("subsystem 3");
    let sub_dns_detail = sub_dns.get("detail").and_then(Value::as_str).unwrap_or("");
    assert!(
        sub_dns_detail.contains("127.0.0.1:1053"),
        "expected 127.0.0.1:1053 in {sub_dns_detail}"
    );
    assert!(
        !sub_dns_detail.contains("127.0.0.42:53"),
        "unexpected 127.0.0.42:53 in {sub_dns_detail}"
    );

    let sub_13 = report_ok
        .subsystems
        .iter()
        .find(|s| {
            s.get("name")
                .and_then(Value::as_str)
                .is_some_and(|n| n.starts_with("13."))
        })
        .expect("subsystem 13");
    let sub_13_str = serde_json::to_string(sub_13).unwrap();
    assert!(
        sub_13_str.contains("TACHYON_DNS_NAT"),
        "expected TACHYON_DNS_NAT in {sub_13_str}"
    );
    assert!(
        sub_13_str.contains("127.0.0.1:1053"),
        "expected 127.0.0.1:1053 in {sub_13_str}"
    );
    assert!(
        !sub_13_str.to_lowercase().contains("dnsmasq"),
        "unexpected dnsmasq in {sub_13_str}"
    );
    assert_eq!(
        sub_13.get("fix_id").and_then(Value::as_str),
        Some("reconcile_firewall")
    );

    let sub_15 = report_ok
        .subsystems
        .iter()
        .find(|s| {
            s.get("name")
                .and_then(Value::as_str)
                .is_some_and(|n| n.starts_with("15."))
        })
        .expect("subsystem 15");
    let sub_15_str = serde_json::to_string(sub_15).unwrap();
    assert!(
        !sub_15_str.contains("Flow Offloading"),
        "unexpected Flow Offloading in {sub_15_str}"
    );
    assert_eq!(
        sub_15.get("fix_id").and_then(Value::as_str),
        Some("reconcile_firewall")
    );
    assert!(
        !subs_json.contains("127.0.0.42:53"),
        "unexpected 127.0.0.42:53 in {subs_json}"
    );

    let live_dns_bad = crate::store::LiveTelemetry {
        core_running: true,
        nft_table_active: true,
        wan_healthy: true,
        dns_healthy: false,
        dns_fail_streak: 2,
        ..Default::default()
    };
    let report_dns_bad = assemble_doctor_report_with_platform(
        &state,
        &store,
        &live_dns_bad,
        None,
        None,
        None,
        None,
        None,
        true,
        "",
        false,
        false,
        &pctx_healthy,
    );
    let dns_finding = report_dns_bad
        .findings
        .iter()
        .find(|f| f.id == "dns_unhealthy")
        .expect("dns_unhealthy finding");
    assert!(
        dns_finding.title.contains("127.0.0.1:1053"),
        "unexpected dns_unhealthy title: {}",
        dns_finding.title
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_normalize_route_target_urls_ports_and_ipv6() {
    assert_eq!(
        normalize_route_target("https://Example.COM:8443/path?a=1", 443),
        ("Example.COM".to_string(), 8443)
    );
    assert_eq!(
        normalize_route_target("http://example.org/hello", 443),
        ("example.org".to_string(), 443)
    );
    assert_eq!(
        normalize_route_target("[2001:4860:4860::8888]:853", 443),
        ("2001:4860:4860::8888".to_string(), 853)
    );
    assert_eq!(
        normalize_route_target("2001:4860:4860::8888", 443),
        ("2001:4860:4860::8888".to_string(), 443)
    );
    assert_eq!(
        normalize_route_target("1.1.1.1:8080", 443),
        ("1.1.1.1".to_string(), 8080)
    );
}

#[test]
fn test_explain_route_global_excluded_ips_private_ip_full_tunnel_and_bypass_before_match_all() {
    let mut store = RouterStoreData::default();
    store.settings.excluded_ips = vec!["192.168.1.250".to_string()];
    store.settings.routing_strategy = "full_tunnel".to_string();
    store.settings.default_tunnel_section = "sec_proxy".to_string();
    store.sections = vec![
        RoutingSection {
            id: "sec_bypass".to_string(),
            enabled: true,
            label: "Bypass RU".to_string(),
            action: "bypass".to_string(),
            connection_type: "bypass".to_string(),
            user_domains: vec!["example.ru".to_string()],
            outbound_source_refs: vec!["stale-proxy".to_string()],
            ..Default::default()
        },
        RoutingSection {
            id: "sec_proxy".to_string(),
            enabled: true,
            label: "Main Proxy".to_string(),
            action: "connection".to_string(),
            connection_type: "proxy".to_string(),
            user_domains: vec!["proxy-only.example".to_string()],
            outbound_source_refs: vec!["vless-nl".to_string()],
            match_all: true,
            ..Default::default()
        },
    ];

    // 1. Global excluded client always gets direct.
    let excl = explain_route(&store, "192.168.1.250", "youtube.com", 443, "tcp");
    assert_eq!(excl.matched_section_id, "excluded_client");
    assert_eq!(excl.selected_outbound, "direct");
    let excl_json =
        build_route_trace_json(&store, "192.168.1.250", "youtube.com", "", 443, "tcp", true);
    assert_eq!(
        excl_json["stages"]["1_client_classification"]["is_excluded"],
        true
    );
    assert_eq!(
        excl_json["stages"]["7_engine_outbound"]["server_address"],
        ""
    );

    // 2. Private/LAN destination never gets hijacked by match_all.
    let lan = explain_route(&store, "192.168.1.50", "192.168.1.1", 80, "tcp");
    assert_eq!(lan.matched_section_id, "local_lan");
    assert_eq!(lan.selected_outbound, "direct");
    let lan_json =
        build_route_trace_json(&store, "192.168.1.50", "192.168.1.1", "", 80, "tcp", true);
    assert_eq!(lan_json["verdict"], "local");
    assert_eq!(
        lan_json["stages"]["2_target_classification"]["is_private_ip"],
        true
    );
    assert_eq!(
        lan_json["stages"]["5_nftables_interception"]["intercepted"],
        false
    );

    // 3. Bypass section before match_all resolves to direct even with stale outbound_source_refs.
    let byp = explain_route(
        &store,
        "192.168.1.50",
        "https://sub.example.ru/test",
        443,
        "tcp",
    );
    assert_eq!(byp.matched_section_id, "sec_bypass");
    assert_eq!(byp.selected_outbound, "direct");
    let byp_json = build_route_trace_json(
        &store,
        "192.168.1.50",
        "https://sub.example.ru/test",
        "",
        443,
        "tcp",
        true,
    );
    assert_eq!(byp_json["verdict"], "direct");
    assert_eq!(byp_json["stages"]["4_dns_decision"]["mode"], "realip");
    assert_eq!(
        byp_json["stages"]["7_engine_outbound"]["server_address"],
        ""
    );

    // 4. Non-bypass traffic hits match_all proxy.
    let prx = explain_route(&store, "192.168.1.50", "example.com", 443, "tcp");
    assert_eq!(prx.matched_section_id, "sec_proxy");
    assert_eq!(prx.selected_outbound, "vless-nl");

    // 5. Full tunnel fallback when match_all is off.
    store.sections[1].match_all = false;
    let ft = explain_route(&store, "192.168.1.50", "unknown.example.org", 443, "tcp");
    assert_eq!(ft.matched_section_id, "sec_proxy");
    assert_eq!(ft.matched_condition_id, "full_tunnel");
    assert_eq!(ft.selected_outbound, "vless-nl");
}

#[test]
fn test_build_route_trace_json_desync_and_tun_mode() {
    let mut store = RouterStoreData::default();
    store.settings.proxy_mode = "tun".to_string();
    store.settings.tun_interface = "tun7".to_string();
    store.sections = vec![RoutingSection {
        id: "sec_desync".to_string(),
        enabled: true,
        label: "Desync".to_string(),
        action: "connection".to_string(),
        connection_type: "desync".to_string(),
        user_domains: vec!["video.example.com".to_string()],
        ..Default::default()
    }];

    let trace = build_route_trace_json(
        &store,
        "192.168.1.100",
        "video.example.com",
        "",
        443,
        "tcp",
        true,
    );
    assert_eq!(trace["verdict"], "desync");
    assert_eq!(trace["stages"]["5_nftables_interception"]["action"], "tun");
    assert_eq!(trace["stages"]["6_policy_routing"]["table"], "tun (tun7)");
    assert_eq!(
        trace["stages"]["7_engine_outbound"]["inbound_tag"],
        "tun-in"
    );
}

#[test]
fn test_trace_rules_two_mode_exact_presence_and_unmatched_leaves() {
    let store = RouterStoreData {
        conditions: vec![
            TrafficCondition {
                id: "c_dom".to_string(),
                enabled: true,
                name: "Example Domain".to_string(),
                condition_type: "atomic".to_string(),
                user_domains: vec!["example.com".to_string()],
                ..Default::default()
            },
            TrafficCondition {
                id: "c_port".to_string(),
                enabled: true,
                name: "HTTPS Port".to_string(),
                condition_type: "atomic".to_string(),
                ports: vec!["443".to_string()],
                ..Default::default()
            },
            TrafficCondition {
                id: "c_and".to_string(),
                enabled: true,
                name: "Domain AND Port".to_string(),
                condition_type: "all".to_string(),
                children: vec!["c_dom".to_string(), "c_port".to_string()],
                ..Default::default()
            },
        ],
        sections: vec![
            RoutingSection {
                id: "sec_bypass".to_string(),
                enabled: true,
                label: "Bypass".to_string(),
                action: "bypass".to_string(),
                connection_type: "bypass".to_string(),
                condition_refs: vec!["c_and".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_all".to_string(),
                enabled: true,
                label: "Catch All".to_string(),
                action: "connection".to_string(),
                connection_type: "proxy".to_string(),
                match_all: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    // Partial input (no port): c_and fails exact_match with unmatched_leaves=["port(443)"],
    // but matches in presence_conditions; winning_section falls through to sec_all.
    let partial = trace_rules_two_mode(
        &store,
        &json!({
            "mode": "presence",
            "search": "sub.example.com",
            "source_ip": "192.168.1.50"
        }),
    );
    assert_eq!(partial["ok"], true);
    assert_eq!(partial["mode"], "presence");
    let pres_conds = partial["presence_conditions"].as_array().unwrap();
    let and_pres = pres_conds.iter().find(|c| c["id"] == "c_and").unwrap();
    assert_eq!(and_pres["exact_match"], false);
    assert_eq!(and_pres["presence_match"], true);
    assert!(!and_pres["unmatched_leaves"].as_array().unwrap().is_empty());

    // Exact input with port=443: sec_bypass wins ahead of sec_all.
    let exact = trace_rules_two_mode(
        &store,
        &json!({
            "mode": "exact",
            "search": "sub.example.com",
            "source_ip": "192.168.1.50",
            "port": "443"
        }),
    );
    assert_eq!(exact["winning_section"]["id"], "sec_bypass");
    let exact_secs = exact["exact_sections"].as_array().unwrap();
    assert_eq!(exact_secs[0]["id"], "sec_bypass");
    assert_eq!(exact_secs[1]["id"], "sec_all");
}

#[test]
fn fix_dnsmasq_dropin_writes_static_hosts_and_removes_on_adguard_mode() {
    let dir = std::env::temp_dir().join(format!("tachyon_diag_dnsmasq_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let mut store = RouterStoreData::default();
    store.settings.hosts_enabled = true;
    store.settings.static_hosts = vec!["192.168.1.1 router.lan".to_string()];

    apply_fix_dnsmasq_dropins(&store, std::slice::from_ref(&dir), false);
    let written = std::fs::read_to_string(dir.join("tachyon.conf")).unwrap();
    assert!(written.contains("server=127.0.0.42#53"));
    assert!(written.contains("address=/router.lan/192.168.1.1"));

    apply_fix_dnsmasq_dropins(&store, std::slice::from_ref(&dir), true);
    assert!(
        !dir.join("tachyon.conf").exists(),
        "AdGuard Home mode must remove tachyon.conf"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_dns_selftest_and_redacted_diag_report() {
    let sock = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = sock.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let mut buf = [0u8; 512];
        for _ in 0..2 {
            let (n, peer) = sock.recv_from(&mut buf).await.unwrap();
            let mut resp = buf[..n].to_vec();
            resp[2] = 0x81;
            resp[3] = 0x80; // NOERROR
            resp[6] = 0x00;
            resp[7] = 0x01;
            resp.extend_from_slice(&[
                0xc0, 0x0c, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x3c, 0x00, 0x04, 93, 184,
                216, 34,
            ]);
            let _ = sock.send_to(&resp, peer).await;
        }
    });

    let selftest =
        run_dns_selftest_against(addr, 2, "example.com", std::time::Duration::from_millis(5)).await;
    server.await.unwrap();
    assert_eq!(selftest["total"], 2);
    assert_eq!(selftest["ok"], 2);
    assert_eq!(selftest["errors"], 0);

    let dir = std::env::temp_dir().join(format!(
        "tachyon_diag_redacted_{}_{}",
        std::process::id(),
        crate::crypto_gen::generate_hex(4)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let state = AppState::load_or_create(dir.join("store.json")).unwrap();
    #[cfg(feature = "tg-bot")]
    {
        let mut w = state.data.write().await;
        w.telegram.bot_token = "123456:SECRET_TELEGRAM_TOKEN".to_string();
    }
    let core = crate::core_mgr::CoreManager::new(Arc::clone(&state));
    let diag = build_diag_report(&state, &core, true).await;
    #[cfg(feature = "tg-bot")]
    {
        let rendered = serde_json::to_string(&diag).unwrap();
        assert!(!rendered.contains("SECRET_TELEGRAM_TOKEN"));
    }
    assert!(diag.get("config_plan").is_some());
    assert!(diag.get("doctor").is_some());
    assert!(diag.get("nodes_status").is_some());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_normalize_route_target_multibyte_utf8_no_panic() {
    assert_eq!(
        normalize_route_target("0.рф", 443),
        ("0.рф".to_string(), 443)
    );
    assert_eq!(normalize_route_target("яюэ", 443), ("яюэ".to_string(), 443));
    assert_eq!(
        normalize_route_target("https://0.рф/путь", 443),
        ("0.рф".to_string(), 443)
    );
}

#[test]
fn test_speedtest_and_mtu_helpers() {
    assert_eq!(
        speedtest_mirror_url("selectel", 1024),
        "https://speedtest.selectel.ru/100MB"
    );
    assert_eq!(
        speedtest_mirror_url("cachefly", 1024),
        "https://cachefly.cachefly.net/100mb.test"
    );
    assert_eq!(
        speedtest_mirror_url("cloudflare", 1024),
        "https://speed.cloudflare.com/__down?bytes=1024"
    );
    assert_eq!(
        speedtest_mirror_url("hetzner", 1024),
        "https://fsn1-speed.hetzner.com/100MB.bin"
    );
    assert_eq!(
        speedtest_mirror_url("", 1024),
        "https://speedtest.selectel.ru/100MB"
    );
    assert!(format_speedtest_curl_error(28, "selectel", "").contains("curl 28"));

    let pkt = build_icmp_echo_packet(0x1234, 7, 1400);
    assert_eq!(pkt.len(), 1408);
    assert_eq!(pkt[0], 8);
    assert_eq!(icmp_checksum(&pkt), 0);

    let mut reply_icmp = pkt.clone();
    reply_icmp[0] = 0; // Echo Reply
    assert_eq!(
        parse_icmp_echo_reply(&reply_icmp, false, None, 7),
        IcmpProbeReply::EchoReply
    );
    let mut ip_wrapped = vec![0x45u8; 20];
    ip_wrapped.extend_from_slice(&reply_icmp);
    assert_eq!(
        parse_icmp_echo_reply(&ip_wrapped, true, Some(0x1234), 7),
        IcmpProbeReply::EchoReply
    );
    let frag_needed = [3u8, 4, 0, 0, 0, 0, 5, 160];
    assert_eq!(
        parse_icmp_echo_reply(&frag_needed, false, None, 7),
        IcmpProbeReply::FragNeeded
    );

    assert_eq!(
        extract_ping_rtt_ms("64 bytes from 1.1.1.1: icmp_seq=1 ttl=57 time=14.6 ms"),
        Some(15)
    );
    assert_eq!(
        extract_ping_rtt_ms("Reply from 1.1.1.1: bytes=1400 time<1ms TTL=57"),
        Some(1)
    );
    assert_eq!(MTU_SCAN_SIZES.first().copied(), Some(1460));
    assert_eq!(MTU_SCAN_SIZES.last().copied(), Some(1280));
    let st = get_speedtest_status();
    assert!(st.get("running").is_some());
}

#[test]
fn test_match_list_tag_against_domain_excludes_russia_inside_from_ru_direct() {
    assert!(!match_list_tag_against_domain("russia_inside", "ya.ru"));
    assert!(!match_list_tag_against_domain(
        "russia_inside",
        "gosuslugi.ru"
    ));
    assert!(!match_list_tag_against_domain(
        "russia_inside",
        "example.su"
    ));

    for ru_tag in [
        "ru",
        "category-gov-ru",
        "ru_whitelist",
        "ru_only_inside",
        "ru_domains",
    ] {
        assert!(
            match_list_tag_against_domain(ru_tag, "ya.ru"),
            "tag {ru_tag} must match ya.ru"
        );
        assert!(
            match_list_tag_against_domain(ru_tag, "gosuslugi.ru"),
            "tag {ru_tag} must match gosuslugi.ru"
        );
    }

    assert!(match_list_tag_against_domain("twitch_ads", "twitch.tv"));
    assert!(match_list_tag_against_domain("twitch_ads", "www.twitch.tv"));
    assert!(match_list_tag_against_domain("twitch_ads", "gql.twitch.tv"));
    assert!(match_list_tag_against_domain(
        "twitch_ads",
        "usher.ttvnw.net"
    ));
    assert!(match_list_tag_against_domain(
        "twitch_ads",
        "edge.ads.twitch.tv"
    ));
    assert!(!match_list_tag_against_domain(
        "twitch_ads",
        "video-weaver.fra02.hls.ttvnw.net"
    ));
    assert!(!match_list_tag_against_domain(
        "twitch_ads",
        "irc-ws.chat.twitch.tv"
    ));
}

#[test]
fn test_reconcile_route_trace_with_engine_check_corrects_static_mismatch() {
    let mut store = RouterStoreData::default();
    store.settings.lang = "en".to_string();
    store.settings.fakeip_enabled = true;
    store.outbound_sources = vec![crate::store::OutboundSource {
        id: "vless_1".to_string(),
        enabled: true,
        source_type: "vless".to_string(),
        server: "198.51.100.10".to_string(),
        server_port: 443,
        ..Default::default()
    }];
    store.sections = vec![
        RoutingSection {
            id: "dynamic_vpn".to_string(),
            enabled: true,
            label: "Dynamic VPN".to_string(),
            action: "connection".to_string(),
            connection_type: "vless".to_string(),
            community_lists: vec!["russia_inside".to_string()],
            outbound_source_refs: vec!["vless_1".to_string()],
            ..Default::default()
        },
        RoutingSection {
            id: "sec_bal".to_string(),
            enabled: true,
            label: "Balanced Group".to_string(),
            action: "connection".to_string(),
            connection_type: "proxy".to_string(),
            user_domains: vec!["balanced.example".to_string()],
            balancer_refs: vec!["auto_best".to_string()],
            outbound_source_refs: vec!["vless_1".to_string()],
            ..Default::default()
        },
        RoutingSection {
            id: "sec_desync".to_string(),
            enabled: true,
            label: "Packet Tune".to_string(),
            action: "connection".to_string(),
            connection_type: "desync".to_string(),
            user_domains: vec!["desync.example".to_string()],
            ..Default::default()
        },
    ];

    // 1. Static falls back to Direct, core routes instagram.com through sel-dynamic_vpn.
    let mut ig_trace = build_route_trace_json(
        &store,
        "192.168.1.50",
        "instagram.com",
        "",
        443,
        "tcp",
        true,
    );
    assert_eq!(ig_trace["selected_outbound"], "direct");
    let engine_proxy = json!({
        "outbound": "sel-dynamic_vpn",
        "matched_rule": "rule_set=trs-russia_inside",
        "rule_evidence": "domain_suffix:instagram.com"
    });
    reconcile_route_trace_with_engine_check(&mut ig_trace, &store, &engine_proxy, true);
    assert_eq!(ig_trace["engine_reconciled"], true);
    assert_eq!(ig_trace["matched_section_id"], "dynamic_vpn");
    assert_eq!(ig_trace["matched_section"], "Dynamic VPN");
    assert_eq!(ig_trace["selected_outbound"], "sel-dynamic_vpn");
    assert_eq!(ig_trace["verdict"], "proxied");
    assert_eq!(
        ig_trace["stages"]["7_engine_outbound"]["outbound_tag"],
        "sel-dynamic_vpn"
    );
    assert_eq!(
        ig_trace["stages"]["7_engine_outbound"]["server_address"],
        "198.51.100.10"
    );
    assert!(
        ig_trace["matched_reason"]
            .as_str()
            .unwrap_or("")
            .contains("trs-russia_inside")
    );
    assert!(
        ig_trace["stages"]["3_section_matching"]["details"]
            .as_str()
            .unwrap_or("")
            .contains("domain_suffix:instagram.com")
    );
    assert!(
        ig_trace["explanation"]["en"]
            .as_str()
            .unwrap_or("")
            .contains("Dynamic VPN")
    );

    // 2. Static mistakenly routes ya.ru via proxy, core sends it direct.
    store.sections[0].match_all = true;
    let mut ya_trace =
        build_route_trace_json(&store, "192.168.1.50", "ya.ru", "", 443, "tcp", true);
    assert_eq!(ya_trace["selected_outbound"], "vless_1");
    let engine_direct = json!({
        "outbound": "direct",
        "matched_rule": "rule_set=trs-ru_whitelist"
    });
    reconcile_route_trace_with_engine_check(&mut ya_trace, &store, &engine_direct, true);
    assert_eq!(ya_trace["engine_reconciled"], true);
    assert_eq!(ya_trace["matched_section"], "Direct Route (Direct)");
    assert_eq!(ya_trace["selected_outbound"], "direct");
    assert_eq!(ya_trace["verdict"], "direct");
    assert_eq!(
        ya_trace["stages"]["7_engine_outbound"]["outbound_tag"],
        "direct"
    );
    assert!(
        ya_trace["matched_reason"]
            .as_str()
            .unwrap_or("")
            .contains("trs-ru_whitelist")
    );

    // 3. RU locale direct label + bal-/desync-/block tags + no-op when already direct.
    let mut ru_trace =
        build_route_trace_json(&store, "192.168.1.50", "ya.ru", "", 443, "tcp", true);
    reconcile_route_trace_with_engine_check(&mut ru_trace, &store, &engine_direct, false);
    assert_eq!(ru_trace["matched_section"], "Прямой маршрут (Direct)");
    assert_eq!(ru_trace["selected_outbound"], "direct");

    // Reconciling already-direct trace with direct keeps engine_reconciled = false.
    reconcile_route_trace_with_engine_check(&mut ru_trace, &store, &engine_direct, false);
    assert_eq!(ru_trace["engine_reconciled"], false);

    let engine_bal = json!({ "outbound": "bal-sec_bal-auto_best" });
    reconcile_route_trace_with_engine_check(&mut ru_trace, &store, &engine_bal, true);
    assert_eq!(ru_trace["engine_reconciled"], true);
    assert_eq!(ru_trace["matched_section"], "Balanced Group");
    assert_eq!(ru_trace["selected_outbound"], "bal-sec_bal-auto_best");

    let engine_desync = json!({ "outbound": "desync-sec-sec_desync" });
    reconcile_route_trace_with_engine_check(&mut ru_trace, &store, &engine_desync, true);
    assert_eq!(ru_trace["engine_reconciled"], true);
    assert_eq!(ru_trace["matched_section"], "Packet Tune");
    assert_eq!(ru_trace["selected_outbound"], "desync-sec-sec_desync");
    assert_eq!(ru_trace["verdict"], "desync");

    let engine_block = json!({ "outbound": "block" });
    reconcile_route_trace_with_engine_check(&mut ru_trace, &store, &engine_block, true);
    assert_eq!(ru_trace["engine_reconciled"], true);
    assert_eq!(ru_trace["selected_outbound"], "block");
    assert_eq!(ru_trace["verdict"], "block");
}

#[test]
fn test_reconcile_route_trace_with_engine_check_binary_trs_block_overrides_static_direct() {
    let store = RouterStoreData::default();
    let mut trace =
        build_route_trace_json(&store, "192.168.1.50", "adsrvr.org", "", 443, "tcp", true);
    assert_eq!(trace["selected_outbound"], "direct");
    let engine_block = json!({
        "outbound": "block",
        "matched_rule": "rule_set=trs-oisd_big"
    });
    reconcile_route_trace_with_engine_check(&mut trace, &store, &engine_block, true);
    assert_eq!(trace["engine_reconciled"], true);
    assert_eq!(trace["action"], "block");
    assert_eq!(trace["verdict"], "block");
    assert_eq!(trace["selected_outbound"], "block");
    assert!(
        trace["matched_reason"]
            .as_str()
            .unwrap_or("")
            .contains("trs-oisd_big")
    );
}

#[test]
fn test_route_trace_and_reconcile_expose_dns_upstream_fakeip_and_simulation_markers() {
    let mut store = RouterStoreData::default();
    store.settings.lang = "en".to_string();
    store.settings.fakeip_enabled = true;
    store.settings.dns_type = "doh".to_string();
    store.settings.dns_servers = vec!["https://1.1.1.1/dns-query".to_string()];
    store.sections = vec![RoutingSection {
        id: "dynamic_vpn".to_string(),
        enabled: true,
        label: "Dynamic VPN".to_string(),
        action: "connection".to_string(),
        connection_type: "vless".to_string(),
        user_domains: vec!["blocked.example".to_string()],
        outbound_source_refs: vec!["vless_1".to_string()],
        ..Default::default()
    }];
    store.outbound_sources = vec![crate::store::OutboundSource {
        id: "vless_1".to_string(),
        enabled: true,
        source_type: "vless".to_string(),
        server: "198.51.100.10".to_string(),
        server_port: 443,
        ..Default::default()
    }];

    let mut trace = build_route_trace_json(
        &store,
        "192.168.1.50",
        "blocked.example",
        "",
        443,
        "tcp",
        true,
    );
    assert_eq!(trace["trace_kind"], "simulation");
    assert_eq!(trace["dns_upstream"], "doh (https://1.1.1.1/dns-query)");
    assert_eq!(trace["dns_resolution"], "remote_proxy");
    assert!(trace["live_only_fields"].is_array());
    assert_eq!(
        trace["stages"]["4_dns_decision"]["dns_upstream"],
        "doh (https://1.1.1.1/dns-query)"
    );

    let expected_outbound = trace["runtime_outbound_tag"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            trace["selected_outbound"]
                .as_str()
                .unwrap_or("dynamic_vpn-out")
        })
        .to_string();
    let engine_same = json!({
        "outbound": expected_outbound,
        "matched_rule": "domain=blocked.example",
        "fake_ip": "198.18.0.42",
        "dns_upstream": "dns-routed",
        "dns_resolution": "remote_proxy",
        "destination_addresses": ["198.18.0.42", "93.184.216.34"],
        "trace_kind": "simulation",
        "live_only_fields": ["fake_ip", "resolved_ip"]
    });
    reconcile_route_trace_with_engine_check(&mut trace, &store, &engine_same, true);
    assert_eq!(trace["engine_reconciled"], false);
    assert_eq!(trace["fake_ip"], "198.18.0.42");
    assert_eq!(trace["resolved_ip"], "93.184.216.34");
    assert_eq!(trace["dns_upstream"], "dns-routed");
    assert_eq!(trace["dns_resolution"], "remote_proxy");
    assert_eq!(trace["stages"]["4_dns_decision"]["fake_ip"], "198.18.0.42");
    assert_eq!(
        trace["stages"]["4_dns_decision"]["resolved_ip"],
        "93.184.216.34"
    );
    assert_eq!(trace["stages"]["4_dns_decision"]["resolver"], "dns-routed");
}

#[test]
fn anomalies_detail_and_info_severity_not_promoted_to_root_cause() {
    let hosts = vec![
        json!({
            "host": "androidtvwatsonfe-pa.googleapis.com",
            "last_outbound": "direct-out",
            "last_err_class": "timeout",
            "fail_count": 5,
            "fail_rate_pct": 100
        }),
        json!({
            "host": "play.googleapis.com",
            "last_outbound": "direct-out",
            "last_err_class": "reset",
            "fail_count": 3,
            "fail_rate_pct": 75
        }),
    ];
    let detail = format_anomalies_detail(&hosts);
    assert!(detail.contains("androidtvwatsonfe-pa.googleapis.com"));
    assert!(detail.contains("outbound: direct-out"));
    assert!(detail.contains("ошибка: timeout"));
    assert!(detail.contains("отказов: 5 (100%)"));
    assert!(detail.contains("проверьте правила маршрутизации"));

    let mut findings = vec![
        DoctorFinding {
            id: "dns_upstream_errors".to_string(),
            severity: "warning".to_string(),
            subsystem: "dns".to_string(),
            title: "DNS errors".to_string(),
            ..Default::default()
        },
        DoctorFinding {
            id: "anomalies_hosts".to_string(),
            severity: "info".to_string(),
            subsystem: "outbounds".to_string(),
            title: "Anomalies".to_string(),
            ..Default::default()
        },
    ];
    let root_causes = apply_causal_suppression(&mut findings, true);
    assert!(
        root_causes.is_empty(),
        "info findings must not be promoted to root cause: {root_causes:?}"
    );
    assert!(!findings[1].root_cause);
}

#[test]
fn test_doctor_detects_dnsmasq_cascade_refused_timeout_and_stale() {
    let mut store = RouterStoreData::default();
    store.settings.dont_touch_dhcp = false;
    let tmp = std::env::temp_dir().join(format!(
        "tachyon-test-dnsmasq-cascade-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::create_dir_all(&tmp);
    let state = AppState::load_or_create(tmp.join("tachyon.json")).unwrap();
    let live = DoctorLiveSnapshot {
        core_running: true,
        nft_table_active: true,
        wan_healthy: true,
        dns_healthy: true,
        ..Default::default()
    };
    let pctx = PlatformDoctorContext {
        platform: crate::platform::PlatformKind::OpenWrt,
        firewall_kind: crate::platform::FirewallKind::Nftables,
        storage: crate::platform::StorageInfo {
            kind: crate::platform::StorageKind::InternalFlash,
            fs_type: "overlay".to_string(),
            mount_point: "/etc/tachyon".to_string(),
            device: "/dev/root".to_string(),
            is_posix: true,
        },
        runtime_dir: PathBuf::from("/tmp/tachyon-rs"),
        runtime_tmpfs_ok: true,
        has_iptables: false,
        has_ipset: false,
        has_dev_tun: true,
    };

    let refused = net_stack::DnsmasqCascadeStatus {
        dropin_present: true,
        dnsmasq_running: true,
        stale_process: false,
        probe_executed: true,
        probe_rcode: Some(net_stack::DNS_RCODE_REFUSED),
    };
    let report_refused = assemble_doctor_report_with_platform_snapshot(
        &state,
        &store,
        0,
        &live,
        None,
        None,
        None,
        None,
        None,
        false,
        "",
        true,
        false,
        &pctx,
        Some(&refused),
        None,
    );
    let f_refused = report_refused
        .findings
        .iter()
        .find(|f| f.id == "dnsmasq_cascade_broken")
        .expect("REFUSED must trigger dnsmasq_cascade_broken finding");
    assert_eq!(f_refused.severity, "critical");
    assert_eq!(f_refused.quick_fix_id, "fix_dnsmasq");
    assert!(f_refused.detail.contains("REFUSED"));
    let sub13_refused = report_refused
        .subsystems
        .iter()
        .find(|s| s["fix_id"] == "fix_dnsmasq")
        .expect("subsystem 13 present");
    assert_eq!(sub13_refused["status"], "err");

    let stale = net_stack::DnsmasqCascadeStatus {
        dropin_present: true,
        dnsmasq_running: true,
        stale_process: true,
        probe_executed: true,
        probe_rcode: Some(0),
    };
    let report_stale = assemble_doctor_report_with_platform_snapshot(
        &state,
        &store,
        0,
        &live,
        None,
        None,
        None,
        None,
        None,
        false,
        "",
        true,
        false,
        &pctx,
        Some(&stale),
        None,
    );
    let f_stale = report_stale
        .findings
        .iter()
        .find(|f| f.id == "dnsmasq_cascade_broken")
        .expect("stale dnsmasq must trigger dnsmasq_cascade_broken finding");
    assert_eq!(f_stale.severity, "warning");
    assert_eq!(f_stale.quick_fix_id, "fix_dnsmasq");
    let sub13_stale = report_stale
        .subsystems
        .iter()
        .find(|s| s["fix_id"] == "fix_dnsmasq")
        .expect("subsystem 13 present");
    assert_eq!(sub13_stale["status"], "warn");

    let healthy = net_stack::DnsmasqCascadeStatus {
        dropin_present: true,
        dnsmasq_running: true,
        stale_process: false,
        probe_executed: true,
        probe_rcode: Some(0),
    };
    let report_ok = assemble_doctor_report_with_platform_snapshot(
        &state,
        &store,
        0,
        &live,
        None,
        None,
        None,
        None,
        None,
        false,
        "",
        true,
        false,
        &pctx,
        Some(&healthy),
        None,
    );
    assert!(
        !report_ok
            .findings
            .iter()
            .any(|f| f.id == "dnsmasq_cascade_broken"),
        "healthy cascade must not trigger finding"
    );
    let sub13_ok = report_ok
        .subsystems
        .iter()
        .find(|s| s["fix_id"] == "fix_dnsmasq")
        .expect("subsystem 13 present");
    assert_eq!(sub13_ok["status"], "ok");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn yaml_runtime_readers_parse_groups_and_wg_inbound_tags() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon-diag-yaml-readers-{}-{}",
        std::process::id(),
        crate::store::unix_now_secs()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let yaml_path = dir.join("tachyon.yaml");
    std::fs::write(
        &yaml_path,
        "schema: tachyon/v1\nupstreams:\n  - id: sel-Main\n    type: select\n    members: [node-a, node-b]\n  - id: wg-srv\n    type: wireguard\n    peers:\n      - public_key: aaa\n        allowed_ips: [10.0.0.2/32]\nrouting:\n  final: direct\n  rules:\n    - inbound:wg-srv -> direct\n",
    )
    .unwrap();
    let p = yaml_path.to_string_lossy().to_string();
    let groups = read_selector_group_membership(&p);
    assert_eq!(
        groups.get("sel-Main"),
        Some(&vec!["node-a".to_string(), "node-b".to_string()])
    );
    let wg_tags = read_inbound_only_wireguard_endpoint_tags(&p);
    assert_eq!(wg_tags, vec!["wg-srv".to_string()]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_entware_iptables_doctor_detail_and_evidence_on_active_and_missing_chains() {
    use crate::net_stack_iptables::IptablesActiveCheck;
    use crate::platform::{FirewallKind, PlatformKind, StorageInfo, StorageKind};

    let tmp = std::env::temp_dir().join(format!(
        "tachyon-test-ipt-doctor-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::create_dir_all(&tmp);
    let state = AppState::load_or_create(tmp.join("tachyon.json")).unwrap();
    let mut store = RouterStoreData::default();
    store.settings.proxy_mode = "tproxy".to_string();

    let pctx = PlatformDoctorContext {
        platform: PlatformKind::KeeneticEntware,
        firewall_kind: FirewallKind::Iptables,
        storage: StorageInfo {
            kind: StorageKind::UsbExternal,
            fs_type: "ext4".to_string(),
            mount_point: "/opt".to_string(),
            device: "/dev/sda1".to_string(),
            is_posix: true,
        },
        runtime_dir: PathBuf::from("/var/run/tachyon"),
        runtime_tmpfs_ok: true,
        has_iptables: true,
        has_ipset: true,
        has_dev_tun: true,
    };

    // Even if stale live.nft_table_active was false, fresh active IptablesActiveCheck clears nft_missing.
    let stale_live = crate::store::LiveTelemetry {
        core_running: true,
        nft_table_active: false,
        wan_healthy: true,
        dns_healthy: true,
        ..Default::default()
    };
    let live_snap = DoctorLiveSnapshot::from(&stale_live);
    let check_ok = IptablesActiveCheck {
        active: true,
        ipv4_ok: true,
        ipv6_ok: true,
        ipv6_checked: true,
        iptables_bin: Some("/opt/sbin/iptables".to_string()),
        ip6tables_bin: Some("/opt/sbin/ip6tables".to_string()),
        missing: Vec::new(),
        errors: Vec::new(),
    };
    let report_ok = assemble_doctor_report_with_platform_snapshot(
        &state,
        &store,
        0,
        &live_snap,
        None,
        None,
        None,
        None,
        None,
        false,
        "",
        true,
        false,
        &pctx,
        None,
        Some(&check_ok),
    );
    assert!(
        !report_ok.findings.iter().any(|f| f.id == "nft_missing"),
        "active iptables/ip6tables check must not raise nft_missing"
    );
    let sub15_ok = report_ok
        .subsystems
        .iter()
        .find(|s| s["fix_id"] == "reconcile_firewall")
        .expect("subsystem 15 present");
    assert_eq!(sub15_ok["status"], "ok");

    // Real failure must surface missing table/family/jump and command errors in detail and evidence.
    let check_bad = IptablesActiveCheck {
        active: false,
        ipv4_ok: false,
        ipv6_ok: false,
        ipv6_checked: true,
        iptables_bin: Some("/opt/sbin/iptables".to_string()),
        ip6tables_bin: Some("/opt/sbin/ip6tables".to_string()),
        missing: vec![
            "IPv4 mangle: PREROUTING -> TACHYON_PREROUTING".to_string(),
            "IPv6 filter: FORWARD -> TACHYON_FORWARD".to_string(),
        ],
        errors: vec!["IPv6 nat: /opt/sbin/ip6tables -t nat -S: exit code 1".to_string()],
    };
    let report_bad = assemble_doctor_report_with_platform_snapshot(
        &state,
        &store,
        0,
        &live_snap,
        None,
        None,
        None,
        None,
        None,
        false,
        "",
        true,
        false,
        &pctx,
        None,
        Some(&check_bad),
    );
    let finding = report_bad
        .findings
        .iter()
        .find(|f| f.id == "nft_missing")
        .expect("missing iptables chains must raise nft_missing");
    assert!(
        finding
            .detail
            .contains("IPv4 mangle: PREROUTING -> TACHYON_PREROUTING")
    );
    assert!(
        finding
            .detail
            .contains("IPv6 filter: FORWARD -> TACHYON_FORWARD")
    );
    assert!(
        finding
            .detail
            .contains("/opt/sbin/ip6tables -t nat -S: exit code 1")
    );
    assert_eq!(finding.evidence["ipv4_ok"], false);
    assert_eq!(finding.evidence["ipv6_ok"], false);
    assert_eq!(finding.evidence["iptables_bin"], "/opt/sbin/iptables");
    assert_eq!(
        finding.evidence["missing"][0],
        "IPv4 mangle: PREROUTING -> TACHYON_PREROUTING"
    );
    assert_eq!(
        finding.evidence["errors"][0],
        "IPv6 nat: /opt/sbin/ip6tables -t nat -S: exit code 1"
    );
    let sub15_bad = report_bad
        .subsystems
        .iter()
        .find(|s| s["name"] == "15. Проверка правил Firewall")
        .expect("subsystem 15 present");
    assert_eq!(sub15_bad["status"], "warn");
    assert!(
        sub15_bad["detail"]
            .as_str()
            .unwrap_or("")
            .contains("IPv4 mangle: PREROUTING -> TACHYON_PREROUTING")
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn outbound_delta_burst_triggers_doctor_even_when_cumulative_dial_ok_dominates() {
    let now = unix_now_secs();
    let dir = std::env::temp_dir().join(format!(
        "tachyon_diag_delta_burst_{}_{}",
        std::process::id(),
        now
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let state = AppState::load_or_create(dir.join("store.json")).unwrap();
    let mut store = RouterStoreData::default();
    store.settings.lang = "en".to_string();
    store.settings.proxy_mode = "tun".to_string();
    store.settings.tun_mtu = 1480;

    // 1. Fresh quic_timeout burst (+4 fail, +0 ok) with high cumulative dial_ok = 5000.
    let mut live = crate::store::LiveTelemetry {
        core_running: true,
        core_pid: Some(9001),
        core_uptime_secs: 300,
        wan_healthy: true,
        dns_healthy: true,
        nft_table_active: true,
        outbound_health: vec![crate::store::OutboundHealthEntry {
            tag: "hy2-main".to_string(),
            kind: "hysteria2".to_string(),
            dial_ok: 5000,
            dial_fail: 4,
            last_err_class: "quic_timeout".to_string(),
            last_err_detail: "handshake timeout".to_string(),
            ..Default::default()
        }],
        ..Default::default()
    };
    live.outbound_deltas.insert(
        "hy2-main".to_string(),
        crate::store::OutboundDialDelta {
            prev_ok: 5000,
            prev_fail: 4,
            dial_ok_delta: 0,
            dial_fail_delta: 4,
            updated_at: now - 10,
        },
    );
    let health = json!({
        "outbounds": [{
            "tag": "hy2-main",
            "type": "hysteria2",
            "dial_ok": 5000,
            "dial_fail": 4,
            "last_err_class": "quic_timeout",
            "last_err_detail": "handshake timeout"
        }]
    });
    let report_with_core = assemble_doctor_report(
        &state,
        &store,
        &live,
        None,
        Some(health),
        None,
        None,
        None,
        false,
        "",
        true,
    );
    let err_finding = report_with_core
        .findings
        .iter()
        .find(|f| f.id == "outbound_err_quic_timeout_hy2-main")
        .expect("fresh delta burst must trigger even when cumulative dial_ok=5000");
    assert_eq!(err_finding.evidence["dial_ok"], 5000);
    assert_eq!(err_finding.evidence["dial_fail"], 4);
    assert_eq!(err_finding.evidence["dial_ok_delta"], 0);
    assert_eq!(err_finding.evidence["dial_fail_delta"], 4);
    assert_eq!(err_finding.evidence["protocol"], "hysteria2");
    assert_eq!(err_finding.evidence["hint"], "udp_mtu_or_brutal_cc");
    assert!(err_finding.detail.contains("MTU"));
    assert!(err_finding.detail.contains("up_mbps/down_mbps"));
    assert!(err_finding.detail.contains("tun_mtu=1480"));
    #[cfg(feature = "monitoring-full")]
    {
        let snap = DoctorLiveSnapshot::from(&live);
        assert!(snap.proxy_fault_present);
    }

    // 2. Standalone DoctorReport (health_val = None) must also surface delta bursts.
    let report_standalone = assemble_doctor_report(
        &state, &store, &live, None, None, None, None, None, false, "", true,
    );
    assert!(
        report_standalone
            .findings
            .iter()
            .any(|f| f.id == "outbound_err_quic_timeout_hy2-main"),
        "standalone DoctorReport must catch fresh delta bursts without health_val"
    );

    // 3. After counter reset on restart (delta = 0/0, low fail=2 < 3) or recovery -> no false positive.
    live.outbound_health[0].dial_ok = 1;
    live.outbound_health[0].dial_fail = 2;
    live.outbound_deltas.insert(
        "hy2-main".to_string(),
        crate::store::OutboundDialDelta {
            prev_ok: 1,
            prev_fail: 2,
            dial_ok_delta: 0,
            dial_fail_delta: 0,
            updated_at: now - 5,
        },
    );
    let report_reset = assemble_doctor_report(
        &state, &store, &live, None, None, None, None, None, false, "", true,
    );
    assert!(
        !report_reset
            .findings
            .iter()
            .any(|f| f.id.starts_with("outbound_err_")),
        "post-restart reset must not raise false positive"
    );
    #[cfg(feature = "monitoring-full")]
    {
        let snap_reset = DoctorLiveSnapshot::from(&live);
        assert!(!snap_reset.proxy_fault_present);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "monitoring-full")]
#[test]
fn proxy_fault_present_ignores_non_proxy_outbounds_and_intentional_blocks() {
    let now = unix_now_secs();
    let make_entry = |tag: &str, kind: &str, dial_ok: u64, dial_fail: u64, detail: &str| {
        crate::store::OutboundHealthEntry {
            tag: tag.to_string(),
            kind: kind.to_string(),
            dial_ok,
            dial_fail,
            last_err_class: "io_other".to_string(),
            last_err_detail: detail.to_string(),
            ..Default::default()
        }
    };
    let make_delta = |fail_delta: u64| crate::store::OutboundDialDelta {
        prev_ok: 0,
        prev_fail: fail_delta,
        dial_ok_delta: 0,
        dial_fail_delta: fail_delta,
        updated_at: now - 5,
    };

    let mut live = crate::store::LiveTelemetry {
        core_running: true,
        wan_healthy: true,
        dns_healthy: true,
        outbound_health: vec![
            make_entry("block", "block", 0, 1392, "blocked by outbound"),
            make_entry("block-out", "block", 0, 42, ""),
            make_entry("reject", "block", 0, 15, ""),
            make_entry("dns", "dns", 0, 12, ""),
            make_entry("dns-out", "dns", 0, 9, ""),
            make_entry("direct", "direct", 0, 20, ""),
            make_entry("direct-out", "direct", 0, 18, ""),
            make_entry("custom-rule-out", "vless", 0, 25, "blocked by outbound"),
        ],
        ..Default::default()
    };
    for tag in [
        "block",
        "block-out",
        "reject",
        "dns",
        "dns-out",
        "direct",
        "direct-out",
        "custom-rule-out",
    ] {
        live.outbound_deltas.insert(tag.to_string(), make_delta(10));
    }

    let snap = DoctorLiveSnapshot::from(&live);
    assert!(
        !snap.proxy_fault_present,
        "service/direct outbounds and intentional blocks must not trigger proxy_fault_present"
    );

    live.outbound_health.push(make_entry(
        "vless-main",
        "vless",
        0,
        5,
        "connection refused",
    ));
    let snap_with_proxy_fault = DoctorLiveSnapshot::from(&live);
    assert!(
        snap_with_proxy_fault.proxy_fault_present,
        "real proxy outbound failure must still trigger proxy_fault_present"
    );
}

#[test]
fn outbound_group_flapping_triggers_only_above_threshold_within_10m() {
    let now = unix_now_secs();
    let dir = std::env::temp_dir().join(format!(
        "tachyon_diag_flapping_{}_{}",
        std::process::id(),
        now
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let state = AppState::load_or_create(dir.join("store.json")).unwrap();
    let mut store = RouterStoreData::default();
    store.settings.lang = "en".to_string();
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "sub_quic".to_string(),
        enabled: true,
        name: "QUIC Sub".to_string(),
        source_type: "subscription".to_string(),
        cached_nodes: vec![crate::store::ParsedProxyNode {
            tag: "hy2-node-1".to_string(),
            protocol: "hysteria2".to_string(),
            outbound_json: json!({"type": "hysteria2", "tag": "hy2-node-1"}),
            ..Default::default()
        }],
        ..Default::default()
    });

    let mut live = crate::store::LiveTelemetry {
        core_running: true,
        wan_healthy: true,
        dns_healthy: true,
        nft_table_active: true,
        ..Default::default()
    };

    // 4 transitions within last 10m -> triggers with has_quic_member = true.
    live.group_selection_history.insert(
        "bal-Main-auto".to_string(),
        crate::store::GroupSelectionHistory {
            last_selected: "hy2-node-1".to_string(),
            switch_timestamps: vec![now - 400, now - 300, now - 150, now - 30],
            recent_targets: vec![
                "hy2-node-1".to_string(),
                "vless-node-2".to_string(),
                "hy2-node-1".to_string(),
                "vless-node-2".to_string(),
                "hy2-node-1".to_string(),
            ],
            last_seen_ts: now - 30,
        },
    );
    let report_flap = assemble_doctor_report(
        &state, &store, &live, None, None, None, None, None, false, "", true,
    );
    let flap = report_flap
        .findings
        .iter()
        .find(|f| f.id == "outbound_group_flapping_bal-Main-auto")
        .expect("4 transitions within 10m must raise flapping finding");
    assert_eq!(flap.subsystem, "outbounds");
    assert_eq!(flap.evidence["group"], "bal-Main-auto");
    assert_eq!(flap.evidence["switches_10m"], 4);
    assert_eq!(flap.evidence["has_quic_member"], true);
    assert!(flap.detail.contains("QUIC"));

    // Bilingual RU check
    store.settings.lang = "ru".to_string();
    let report_ru = assemble_doctor_report(
        &state, &store, &live, None, None, None, None, None, false, "", true,
    );
    let flap_ru = report_ru
        .findings
        .iter()
        .find(|f| f.id == "outbound_group_flapping_bal-Main-auto")
        .unwrap();
    assert!(flap_ru.title.contains("нестабильна"));
    assert!(flap_ru.detail.contains("QUIC-узлы"));

    // 2 recent switches + 2 expired (> 600s) switches -> must NOT trigger.
    live.group_selection_history.insert(
        "bal-Main-auto".to_string(),
        crate::store::GroupSelectionHistory {
            last_selected: "hy2-node-1".to_string(),
            switch_timestamps: vec![now - 900, now - 700, now - 100, now - 20],
            recent_targets: vec!["hy2-node-1".to_string(), "vless-node-2".to_string()],
            last_seen_ts: now - 20,
        },
    );
    let report_quiet = assemble_doctor_report(
        &state, &store, &live, None, None, None, None, None, false, "", true,
    );
    assert!(
        !report_quiet
            .findings
            .iter()
            .any(|f| f.id.starts_with("outbound_group_flapping_")),
        "expired or < 4 transitions must not trigger flapping"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn quic_config_audit_detects_real_issues_and_avoids_false_positives() {
    let dir = std::env::temp_dir().join(format!("tachyon_diag_quic_audit_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let state = AppState::load_or_create(dir.join("store.json")).unwrap();
    let live = crate::store::LiveTelemetry {
        core_running: true,
        wan_healthy: true,
        dns_healthy: true,
        nft_table_active: true,
        ..Default::default()
    };

    // Positive case: enabled Hy2 > 1000 Mbps, MASQUE MTU 1500, aggressive urltest on QUIC group.
    let mut store_bad = RouterStoreData::default();
    store_bad.settings.lang = "en".to_string();
    store_bad.outbound_sources = vec![
        crate::store::OutboundSource {
            id: "src_hy2".to_string(),
            enabled: true,
            name: "HY2 Sub".to_string(),
            source_type: "subscription".to_string(),
            cached_nodes: vec![crate::store::ParsedProxyNode {
                tag: "hy2-fast".to_string(),
                protocol: "hysteria2".to_string(),
                outbound_json: json!({
                    "type": "hysteria2",
                    "tag": "hy2-fast",
                    "up_mbps": 2500,
                    "down_mbps": 500
                }),
                ..Default::default()
            }],
            ..Default::default()
        },
        crate::store::OutboundSource {
            id: "src_masque".to_string(),
            enabled: true,
            name: "MASQUE".to_string(),
            source_type: "masque".to_string(),
            server: "162.159.198.2".to_string(),
            masque_mtu: 1500,
            ..Default::default()
        },
    ];
    store_bad.balancers.push(crate::store::BalancerConfig {
        id: "bal_quic".to_string(),
        enabled: true,
        name: "QUIC Auto".to_string(),
        balancer_type: "urltest".to_string(),
        mode: "least_test".to_string(),
        check_interval: 15,
        tolerance: 10,
        ..Default::default()
    });
    store_bad.sections.push(crate::store::RoutingSection {
        id: "Main".to_string(),
        enabled: true,
        label: "Main".to_string(),
        action: "proxy".to_string(),
        connection_type: "proxy".to_string(),
        outbound_source_refs: vec!["src_hy2".to_string()],
        balancer_refs: vec!["bal_quic".to_string()],
        ..Default::default()
    });

    let report_bad = assemble_doctor_report(
        &state, &store_bad, &live, None, None, None, None, None, false, "", true,
    );
    assert!(
        report_bad
            .findings
            .iter()
            .any(|f| f.id == "quic_hysteria2_brutal_rate"),
        "expected quic_hysteria2_brutal_rate, got: {:?}",
        report_bad
            .findings
            .iter()
            .map(|f| &f.id)
            .collect::<Vec<_>>()
    );
    assert!(
        report_bad
            .findings
            .iter()
            .any(|f| f.id == "quic_masque_mtu")
    );
    assert!(
        report_bad
            .findings
            .iter()
            .any(|f| f.id == "quic_urltest_aggressive_bal_quic")
    );

    // Negative case: disabled excessive sources, safe bounds (1000 Mbps, 1380 MTU),
    // aggressive urltest on VLESS-only section, and priority balancer on QUIC section.
    let mut store_ok = RouterStoreData::factory_defaults();
    store_ok
        .outbound_sources
        .push(crate::store::OutboundSource {
            id: "src_disabled".to_string(),
            enabled: false,
            name: "Disabled HY2".to_string(),
            source_type: "subscription".to_string(),
            cached_nodes: vec![crate::store::ParsedProxyNode {
                tag: "hy2-disabled".to_string(),
                protocol: "hysteria2".to_string(),
                outbound_json: json!({
                    "type": "hysteria2",
                    "tag": "hy2-disabled",
                    "up_mbps": 5000
                }),
                ..Default::default()
            }],
            ..Default::default()
        });
    store_ok
        .outbound_sources
        .push(crate::store::OutboundSource {
            id: "src_hy2_ok".to_string(),
            enabled: true,
            name: "HY2 Safe".to_string(),
            source_type: "subscription".to_string(),
            cached_nodes: vec![crate::store::ParsedProxyNode {
                tag: "hy2-ok".to_string(),
                protocol: "hysteria2".to_string(),
                outbound_json: json!({
                    "type": "hysteria2",
                    "tag": "hy2-ok",
                    "up_mbps": 1000,
                    "down_mbps": 1000
                }),
                ..Default::default()
            }],
            ..Default::default()
        });
    store_ok
        .outbound_sources
        .push(crate::store::OutboundSource {
            id: "src_vless".to_string(),
            enabled: true,
            name: "VLESS Only".to_string(),
            source_type: "subscription".to_string(),
            cached_nodes: vec![crate::store::ParsedProxyNode {
                tag: "vless-1".to_string(),
                protocol: "vless".to_string(),
                outbound_json: json!({"type": "vless", "tag": "vless-1"}),
                ..Default::default()
            }],
            ..Default::default()
        });
    store_ok
        .outbound_sources
        .push(crate::store::OutboundSource {
            id: "src_masque_ok".to_string(),
            enabled: true,
            name: "MASQUE OK".to_string(),
            source_type: "masque".to_string(),
            server: "162.159.198.2".to_string(),
            masque_mtu: 1380,
            ..Default::default()
        });
    store_ok.balancers.push(crate::store::BalancerConfig {
        id: "bal_vless_fast".to_string(),
        enabled: true,
        name: "VLESS Auto".to_string(),
        balancer_type: "urltest".to_string(),
        mode: "least_test".to_string(),
        check_interval: 15,
        tolerance: 10,
        ..Default::default()
    });
    store_ok.balancers.push(crate::store::BalancerConfig {
        id: "bal_quic_safe".to_string(),
        enabled: true,
        name: "QUIC Safe".to_string(),
        balancer_type: "urltest".to_string(),
        mode: "least_test".to_string(),
        check_interval: 60,
        tolerance: 150,
        ..Default::default()
    });
    store_ok.balancers.push(crate::store::BalancerConfig {
        id: "bal_quic_prio".to_string(),
        enabled: true,
        name: "QUIC Priority".to_string(),
        balancer_type: "priority".to_string(),
        mode: "priority".to_string(),
        check_interval: 15,
        tolerance: 10,
        ..Default::default()
    });
    store_ok.sections.push(crate::store::RoutingSection {
        id: "SecVless".to_string(),
        enabled: true,
        action: "proxy".to_string(),
        connection_type: "proxy".to_string(),
        outbound_source_refs: vec!["src_vless".to_string()],
        balancer_refs: vec!["bal_vless_fast".to_string()],
        ..Default::default()
    });
    store_ok.sections.push(crate::store::RoutingSection {
        id: "SecQuicOk".to_string(),
        enabled: true,
        action: "proxy".to_string(),
        connection_type: "proxy".to_string(),
        outbound_source_refs: vec!["src_hy2_ok".to_string()],
        balancer_refs: vec!["bal_quic_safe".to_string(), "bal_quic_prio".to_string()],
        ..Default::default()
    });

    let report_ok = assemble_doctor_report(
        &state, &store_ok, &live, None, None, None, None, None, false, "", true,
    );
    assert!(
        !report_ok.findings.iter().any(|f| f.id.starts_with("quic_")),
        "safe/non-QUIC/disabled configs must not emit quic_* findings: {:?}",
        report_ok.findings.iter().map(|f| &f.id).collect::<Vec<_>>()
    );

    // Compiled config fallback path: urltest + hysteria2 in core_config_path + run_local_doctor standalone.
    let cfg_path = dir.join("core-config.json");
    std::fs::write(
        &cfg_path,
        serde_json::to_string_pretty(&json!({
            "outbounds": [
                {
                    "type": "hysteria2",
                    "tag": "hy2-compiled",
                    "up_mbps": 1500,
                    "down_mbps": 500
                },
                {
                    "type": "urltest",
                    "tag": "ut-compiled-quic",
                    "outbounds": ["hy2-compiled", "vless-1"],
                    "interval": "15s",
                    "tolerance": 20
                }
            ]
        }))
        .unwrap(),
    )
    .unwrap();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let standalone = rt.block_on(async {
        {
            let mut d = state.data.write().await;
            d.settings.lang = "en".to_string();
            d.settings.core_config_path = cfg_path.to_string_lossy().into_owned();
            d.outbound_sources = store_bad.outbound_sources.clone();
            d.balancers = store_bad.balancers.clone();
            d.sections = store_bad.sections.clone();
        }
        {
            let now = unix_now_secs();
            let mut l = state.live.write().await;
            l.core_running = true;
            l.wan_healthy = true;
            l.dns_healthy = true;
            l.nft_table_active = true;
            l.outbound_health = vec![crate::store::OutboundHealthEntry {
                tag: "hy2-compiled".to_string(),
                kind: "hysteria2".to_string(),
                dial_ok: 2000,
                dial_fail: 2,
                last_err_class: "quic_timeout".to_string(),
                ..Default::default()
            }];
            l.outbound_deltas.insert(
                "hy2-compiled".to_string(),
                crate::store::OutboundDialDelta {
                    prev_ok: 2000,
                    prev_fail: 2,
                    dial_ok_delta: 0,
                    dial_fail_delta: 2,
                    updated_at: now - 5,
                },
            );
        }
        run_local_doctor(&state).await
    });
    for expected in [
        "outbound_err_quic_timeout_hy2-compiled",
        "quic_hysteria2_brutal_rate",
        "quic_masque_mtu",
        "quic_urltest_aggressive_bal_quic",
        "quic_urltest_aggressive_ut-compiled-quic",
    ] {
        assert!(
            standalone.findings.iter().any(|f| f.id == expected),
            "standalone run_local_doctor missing {expected}: {:?}",
            standalone
                .findings
                .iter()
                .map(|f| &f.id)
                .collect::<Vec<_>>()
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "server-inbounds")]
#[test]
fn doctor_snapshot_and_effective_inbounds_preserve_firewall_and_public_port() {
    let mut store = RouterStoreData::default();
    store.servers.push(crate::store::InboundServer {
        id: "srv_vless".to_string(),
        enabled: true,
        label: "VLESS Reality".to_string(),
        protocol: "vless".to_string(),
        listen: "0.0.0.0".to_string(),
        listen_port: 443,
        public_port: 8443,
        open_firewall_port: true,
        behind_reverse_proxy: false,
        server_uuid: "secret-uuid-should-not-leak".to_string(),
        password: "secret-password".to_string(),
        reality_private_key: "secret-private-key".to_string(),
        ..Default::default()
    });

    let (snapshot, _) = build_doctor_store_snapshot(&store);
    assert_eq!(snapshot.servers.len(), 1);
    let snap_srv = &snapshot.servers[0];
    assert_eq!(snap_srv.id, "srv_vless");
    assert!(snap_srv.open_firewall_port);
    assert_eq!(snap_srv.listen_port, 443);
    assert_eq!(snap_srv.public_port, 8443);
    assert!(snap_srv.server_uuid.is_empty());
    assert!(snap_srv.password.is_empty());
    assert!(snap_srv.reality_private_key.is_empty());

    let summary = build_effective_inbounds_summary(&store);
    assert_eq!(summary.len(), 1);
    assert_eq!(summary[0]["id"], "srv_vless");
    assert_eq!(summary[0]["open_firewall_port"], true);
    assert_eq!(summary[0]["listen_port"], 443);
    assert_eq!(summary[0]["public_port"], 8443);
    assert_eq!(summary[0]["effective_public_port"], 8443);
    assert_eq!(summary[0]["behind_reverse_proxy"], false);
}

#[test]
fn test_curl_proxy_probe_output_ok() {
    assert!(curl_proxy_probe_output_ok(
        Some(7),
        "curl: (7) Failed to connect"
    ));
    assert!(curl_proxy_probe_output_ok(Some(28), ""));
    assert!(curl_proxy_probe_output_ok(Some(0), ""));
    assert!(!curl_proxy_probe_output_ok(Some(4), ""));
    assert!(!curl_proxy_probe_output_ok(
        Some(4),
        "curl: (4) proxy support is disabled in this libcurl"
    ));
    assert!(!curl_proxy_probe_output_ok(Some(7), "feature not built in"));
    assert!(!curl_proxy_probe_output_ok(Some(2), "unknown option"));
    assert!(!curl_proxy_probe_output_ok(Some(127), "command not found"));
    assert!(!curl_proxy_probe_output_ok(None, ""));
}

#[tokio::test]
async fn test_build_bugreport_yaml_is_valid_yaml_and_masks_all_private_data() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon-bugreport-yaml-test-{}",
        std::process::id()
    ));
    let _ = std::fs::create_dir_all(&dir);
    let cfg_path = dir.join("tachyon.yaml");
    let state = crate::store::AppState::load_or_create(&cfg_path).expect("state");
    {
        let mut d = state.data.write().await;
        d.settings.clash_api_secret = "clash-super-secret".to_string();
        d.settings.agent_api_token = "agent-secret-token".to_string();
        d.outbound_sources.push(crate::store::OutboundSource {
            id: "src_test_sub".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            subscription_urls: vec![
                "https://private.sub.example/api/sub/superSecretSubTok".to_string(),
            ],
            hwid: "HWID-PRIVATE-999".to_string(),
            proxy_links: vec![
                "vless://11111111-2222-3333-4444-555555555555@203.0.113.77:443?pbk=privPbk#SecretNode"
                    .to_string(),
            ],
            ..Default::default()
        });
    }
    {
        let mut live = state.live.write().await;
        live.recent_logs.push(
            "dial tcp 203.0.113.88:443 vless://aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee@vpn.secret.test:443"
                .to_string(),
        );
    }
    let core = std::sync::Arc::new(crate::core_mgr::CoreManager::new(std::sync::Arc::clone(
        &state,
    )));
    let yaml = build_bugreport_yaml(&state, &core).await;
    assert!(yaml.starts_with("# Tachyon Bug Report (YAML)"));
    assert!(!yaml.contains("clash-super-secret"));
    assert!(!yaml.contains("agent-secret-token"));
    assert!(!yaml.contains("superSecretSubTok"));
    assert!(!yaml.contains("private.sub.example"));
    assert!(!yaml.contains("HWID-PRIVATE-999"));
    assert!(!yaml.contains("11111111-2222-3333-4444-555555555555"));
    assert!(!yaml.contains("203.0.113.77"));
    assert!(!yaml.contains("203.0.113.88"));
    assert!(!yaml.contains("vpn.secret.test"));
    assert!(yaml.contains("***"));

    let parsed = crate::yaml_codec::parse_yaml(&yaml).expect("valid YAML bugreport");
    assert_eq!(parsed["meta"]["schema"], "tachyon-bugreport/v1");
    assert!(parsed.get("system").is_some());
    assert!(parsed.get("doctor").is_some());
    assert!(parsed.get("telemetry").is_some());
    assert!(parsed.get("config").is_some());
    assert!(parsed.get("logs").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_diagnostics_v1_dsl_inbound_wireguard_and_fakeip_port() {
    let v1_doc = json!({
        "schema": "tachyon/v1",
        "listeners": [
            { "id": "tg-bot-in", "type": "mixed", "listen": "127.0.0.1:17899" },
            { "id": "service-mixed-in", "type": "mixed", "listen": "127.0.0.1:4534" }
        ],
        "upstreams": [
            {
                "id": "srv-wg-home",
                "type": "wireguard",
                "private_key": "aaaa",
                "peers": [{ "public_key": "bbbb" }]
            },
            { "id": "sel-MAIN", "type": "select", "members": ["direct"] },
            { "id": "direct", "type": "direct" }
        ],
        "routing": {
            "rules": [
                "listener:srv-wg-home -> sel-MAIN",
                "listener:tg-bot-in -> sel-MAIN"
            ],
            "default": "direct"
        }
    });
    assert_eq!(
        inbound_only_wireguard_endpoint_tags(&v1_doc),
        vec!["srv-wg-home".to_string()],
        "v1 listener:<tag> rule must mark WG server endpoint as inbound-only"
    );
    assert_eq!(
        read_fakeip_probe_proxy_port_from_str(&v1_doc.to_string()),
        17899,
        "v1 listener:tg-bot-in -> sel-MAIN must select tg-bot-in proxy port"
    );
}

#[test]
fn test_issue_804_explain_route_condition_operator_and_expression_parity() {
    let mut store = RouterStoreData::empty_base();
    store.outbound_sources = vec![crate::store::OutboundSource {
        id: "src_vpn".to_string(),
        enabled: true,
        name: "VPN".to_string(),
        source_type: "proxy_links".to_string(),
        proxy_links: vec![
            "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#VPN1"
                .to_string(),
        ],
        ..Default::default()
    }];
    store.conditions = vec![
        crate::store::TrafficCondition {
            id: "cond_alpha".to_string(),
            enabled: true,
            name: "Alpha".to_string(),
            condition_type: "atomic".to_string(),
            user_domains: vec!["alpha.example".to_string()],
            ..Default::default()
        },
        crate::store::TrafficCondition {
            id: "cond_beta".to_string(),
            enabled: true,
            name: "Beta".to_string(),
            condition_type: "atomic".to_string(),
            user_domains: vec!["beta.example".to_string()],
            ..Default::default()
        },
        crate::store::TrafficCondition {
            id: "cond_dev".to_string(),
            enabled: true,
            name: "Dev".to_string(),
            condition_type: "atomic".to_string(),
            client_ips: vec!["192.168.1.50/32".to_string()],
            ..Default::default()
        },
    ];
    store.sections = vec![crate::store::RoutingSection {
        id: "sec_test".to_string(),
        enabled: true,
        label: "Test Section".to_string(),
        action: "proxy".to_string(),
        connection_type: "proxy".to_string(),
        outbound_source_refs: vec!["src_vpn".to_string()],
        condition_refs: vec!["cond_alpha".to_string(), "cond_beta".to_string()],
        condition_operator: "or".to_string(),
        ..Default::default()
    }];

    // 1. OR matches either condition independently
    let r_alpha = explain_route(&store, "192.168.1.99", "alpha.example", 443, "tcp");
    assert_eq!(r_alpha.matched_section_id, "sec_test");
    let r_beta = explain_route(&store, "192.168.1.99", "beta.example", 443, "tcp");
    assert_eq!(r_beta.matched_section_id, "sec_test");
    let r_other = explain_route(&store, "192.168.1.99", "other.example", 443, "tcp");
    assert_ne!(r_other.matched_section_id, "sec_test");

    // 2. AND requires ALL active conditions to match simultaneously
    store.sections[0].condition_refs = vec!["cond_dev".to_string(), "cond_alpha".to_string()];
    store.sections[0].condition_operator = "and".to_string();
    let r_and_ok = explain_route(&store, "192.168.1.50", "alpha.example", 443, "tcp");
    assert_eq!(r_and_ok.matched_section_id, "sec_test");
    let r_and_wrong_client = explain_route(&store, "192.168.1.99", "alpha.example", 443, "tcp");
    assert_ne!(r_and_wrong_client.matched_section_id, "sec_test");
    let r_and_wrong_dest = explain_route(&store, "192.168.1.50", "beta.example", 443, "tcp");
    assert_ne!(r_and_wrong_dest.matched_section_id, "sec_test");

    // 3. NOT matches when NONE of the active referenced conditions match
    store.sections[0].condition_refs = vec!["cond_alpha".to_string(), "cond_beta".to_string()];
    store.sections[0].condition_operator = "not".to_string();
    let r_not_excluded = explain_route(&store, "192.168.1.50", "alpha.example", 443, "tcp");
    assert_ne!(r_not_excluded.matched_section_id, "sec_test");
    let r_not_matched = explain_route(&store, "192.168.1.50", "gamma.example", 443, "tcp");
    assert_eq!(r_not_matched.matched_section_id, "sec_test");

    // 4. Boolean condition_expression evaluates precedence accurately
    store.sections[0].condition_operator = "and".to_string();
    store.sections[0].condition_expression =
        "cond_alpha OR (cond_dev AND NOT cond_beta)".to_string();
    assert_eq!(
        explain_route(&store, "192.168.1.99", "alpha.example", 443, "tcp").matched_section_id,
        "sec_test"
    );
    assert_eq!(
        explain_route(&store, "192.168.1.50", "gamma.example", 443, "tcp").matched_section_id,
        "sec_test"
    );
    assert_ne!(
        explain_route(&store, "192.168.1.50", "beta.example", 443, "tcp").matched_section_id,
        "sec_test"
    );
    assert_ne!(
        explain_route(&store, "192.168.1.99", "gamma.example", 443, "tcp").matched_section_id,
        "sec_test"
    );
}

#[test]
fn test_is_private_or_local_target_ip_recognizes_default_legacy_and_custom_fakeip_v6() {
    let mut settings = crate::store::GlobalSettings::default();
    assert!(!is_private_or_local_target_ip("2001:2::1", &settings));
    assert!(!is_private_or_local_target_ip("fc00::1", &settings));
    assert!(is_private_or_local_target_ip(
        "fd12:3456:789a::1",
        &settings
    ));

    settings.fakeip_inet6_range = "fd12:3456:789a::/48".to_string();
    assert!(!is_private_or_local_target_ip(
        "fd12:3456:789a::1",
        &settings
    ));
    assert!(!is_private_or_local_target_ip("2001:2::1", &settings));
    assert!(!is_private_or_local_target_ip("fc00::1", &settings));
}

#[test]
fn test_fastnat_tun_conflict_and_deleted_binary_findings() {
    assert_eq!(parse_fastnat_proc_value("1\n"), Some(true));
    assert_eq!(parse_fastnat_proc_value("0\n"), Some(false));
    assert_eq!(parse_fastnat_proc_value("  "), None);

    let mut findings = Vec::new();
    append_fastnat_and_deleted_binary_findings(true, "tun", Some(true), true, false, &mut findings);
    assert!(
        findings
            .iter()
            .any(|f| f.id == "keenetic_fastnat_tun_conflict")
    );
    assert!(findings.iter().any(|f| f.id == "stale_deleted_binary"));

    let mut no_tun_findings = Vec::new();
    append_fastnat_and_deleted_binary_findings(
        true,
        "tproxy",
        Some(true),
        false,
        false,
        &mut no_tun_findings,
    );
    assert!(no_tun_findings.is_empty());
}

#[test]
fn test_build_bugreport_yaml_runs_on_512kib_stack() {
    std::thread::Builder::new()
        .name("bugreport-512k".into())
        .stack_size(512 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("build runtime");
            rt.block_on(async {
                let dir = std::env::temp_dir().join(format!(
                    "tachyon_bugreport_512k_{}_{:08x}",
                    std::process::id(),
                    rand::random::<u32>()
                ));
                std::fs::create_dir_all(&dir).unwrap();
                let state = AppState::load_or_create(dir.join("tachyon.yaml")).expect("state");
                let core = CoreManager::new(Arc::clone(&state));
                let yaml = Box::pin(build_bugreport_yaml(&state, &core)).await;
                assert!(yaml.starts_with("# Tachyon Bug Report (YAML)"));
                assert!(yaml.contains("tachyon-bugreport/v1"));
                let _ = std::fs::remove_dir_all(&dir);
            });
        })
        .expect("spawn 512k thread")
        .join()
        .expect("512k bugreport thread must not overflow stack or panic");
}

#[test]
fn test_trace_rules_two_mode_matches_port_ranges_and_exclude_port_ranges() {
    let mut store = RouterStoreData::empty_base();
    store.conditions.push(crate::store::TrafficCondition {
        id: "cond_discord_udp".into(),
        enabled: true,
        name: "Discord (UDP 19294-19344, 50000-50100)".into(),
        condition_type: "atomic".into(),
        ports: vec!["19294-19344".into(), "50000-50100".into()],
        ..Default::default()
    });
    store.sections.push(crate::store::RoutingSection {
        id: "sec_discord_udp".into(),
        label: "Discord (UDP)".into(),
        enabled: true,
        action: "proxy".into(),
        connection_type: "proxy".into(),
        condition_refs: vec!["cond_discord_udp".into()],
        exclude_ports: vec!["50050-50060".into()],
        ..Default::default()
    });

    // 1) Presence mode with single port inside range (50000) in the port field.
    let presence = trace_rules_two_mode(
        &store,
        &json!({ "mode": "presence", "search": "", "port": "50000" }),
    );
    assert_eq!(presence["presence_conditions"].as_array().unwrap().len(), 1);
    assert_eq!(presence["presence_sections"].as_array().unwrap().len(), 1);

    // 2) Exact mode with port inside second range (50100) wins the section.
    let exact = trace_rules_two_mode(
        &store,
        &json!({ "mode": "exact", "search": "", "port": "50100" }),
    );
    assert_eq!(exact["winning_section"]["id"], "sec_discord_udp");

    // 3) Range query in either `port` or `search` field matches overlapping ranges.
    let range_in_search = trace_rules_two_mode(
        &store,
        &json!({ "mode": "presence", "search": "19300-19310", "port": "" }),
    );
    assert_eq!(
        range_in_search["presence_conditions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // 4) Excluded port range on section skips section even when condition matches.
    let excluded = trace_rules_two_mode(
        &store,
        &json!({ "mode": "exact", "search": "", "port": "50055" }),
    );
    assert!(excluded["winning_section"].is_null());

    // 5) Port outside ranges does not match.
    let miss = trace_rules_two_mode(
        &store,
        &json!({ "mode": "presence", "search": "", "port": "50101" }),
    );
    assert!(miss["presence_conditions"].as_array().unwrap().is_empty());
}

#[test]
fn test_doctor_flags_busybox_clobbered_ip_symlink() {
    let mut findings = Vec::new();
    append_ip_symlink_busybox_finding(
        Some(("/sbin/ip", "/usr/libexec/ip-full")),
        false,
        &mut findings,
    );
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].id, "ip_symlink_busybox");
    assert!(findings[0].detail.contains("/usr/libexec/ip-full"));
    assert!(
        findings[0]
            .detail
            .contains("ln -sf /usr/libexec/ip-full /sbin/ip")
    );
}

#[test]
fn test_all_emitted_quick_fix_ids_exist_in_catalog() {
    let src_files = [
        include_str!("mod.rs"),
        include_str!("doctor.rs"),
        include_str!("quick_fix.rs"),
        include_str!("route_explain.rs"),
        include_str!("probes.rs"),
        include_str!("support_bundle.rs"),
        include_str!("speedtest_mtu.rs"),
        include_str!("../dns_doctor.rs"),
    ];
    let mut checked = 0usize;
    for src in src_files {
        // Restrict scan to production code before `#[cfg(test)]`
        let prod = src.split("#[cfg(test)]").next().unwrap_or(src);
        for line in prod.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("quick_fix_id:")
                && let Some(first_q) = rest.find('"')
                && let Some(end_q) = rest[first_q + 1..].find('"')
            {
                let fid = &rest[first_q + 1..first_q + 1 + end_q];
                if !fid.is_empty() && !fid.contains('{') {
                    assert!(
                        crate::remediation::is_known_fix(fid),
                        "quick_fix_id `{fid}` is missing from remediation::FIX_CATALOG"
                    );
                    checked += 1;
                }
            }
        }
        for needle in ["push_finding(", "push_finding_ev("] {
            let mut offset = 0usize;
            while let Some(rel) = prod[offset..].find(needle) {
                let start = offset + rel + needle.len();
                let mut depth = 1usize;
                let mut in_str = false;
                let mut esc = false;
                let mut args = Vec::new();
                let mut arg_start = start;
                let bytes = prod.as_bytes();
                let mut i = start;
                while i < bytes.len() && depth > 0 {
                    let b = bytes[i];
                    if in_str {
                        if esc {
                            esc = false;
                        } else if b == b'\\' {
                            esc = true;
                        } else if b == b'"' {
                            in_str = false;
                        }
                    } else {
                        match b {
                            b'"' => in_str = true,
                            b'(' | b'[' | b'{' => depth += 1,
                            b')' | b']' | b'}' => {
                                depth -= 1;
                                if depth == 0 {
                                    args.push(prod[arg_start..i].trim());
                                }
                            }
                            b',' if depth == 1 => {
                                args.push(prod[arg_start..i].trim());
                                arg_start = i + 1;
                            }
                            _ => {}
                        }
                    }
                    i += 1;
                }
                if let Some(raw_fid) = args.get(6)
                    && let Some(stripped) =
                        raw_fid.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
                    && !stripped.is_empty()
                    && !stripped.contains('{')
                {
                    assert!(
                        crate::remediation::is_known_fix(stripped),
                        "quick_fix_id `{stripped}` in {needle} is missing from remediation::FIX_CATALOG"
                    );
                    checked += 1;
                }
                offset = i.max(start);
            }
        }
    }
    assert!(
        checked >= 20,
        "expected to scan >=20 quick_fix_id literals, got {checked}"
    );
}

#[test]
fn test_remediation_helpers_and_routing_rules() {
    // RFC 2822 HTTP Date parser
    let ts = parse_http_date_rfc2822("Wed, 21 Oct 2015 07:28:00 GMT");
    assert_eq!(ts, Some(1_445_412_480));
    assert_eq!(parse_http_date_rfc2822("not a date"), None);

    // Policy routing table verification
    let ok_rules = "0:\tfrom all lookup local\n32765:\tfrom all fwmark 0x1 lookup 100\n";
    let ok_route = "local default dev lo scope host\n";
    assert!(check_routing_table_rules_output(ok_rules, ok_route, "tproxy").is_ok());
    assert!(check_routing_table_rules_output("0: from all lookup local\n", "", "tproxy").is_err());

    // Merlin rt_tables alias support (100 wan0)
    let merlin_rules =
        "0:\tfrom all lookup local\n98:\tfrom all fwmark 0x20000000/0x20000000 lookup wan0\n";
    let aliases = vec!["wan0".to_string()];
    assert!(
        check_routing_table_rules_output_with_aliases(merlin_rules, ok_route, "tproxy", &aliases)
            .is_ok()
    );
    assert!(
        check_routing_table_rules_output_with_aliases(merlin_rules, ok_route, "tproxy", &[])
            .is_err()
    );
    let wrong_table_rules =
        "0:\tfrom all lookup local\n98:\tfrom all fwmark 0x20000000/0x20000000 lookup 1000\n";
    assert!(
        check_routing_table_rules_output_with_aliases(
            wrong_table_rules,
            ok_route,
            "tproxy",
            &aliases
        )
        .is_err()
    );

    // Backup section with ignore_order_conflicts must not be hoisted above match_all
    let mut order_store = RouterStoreData::empty_base();
    order_store.sections.push(crate::store::RoutingSection {
        id: "ca_main".into(),
        enabled: true,
        action: "connection".into(),
        connection_type: "proxy".into(),
        match_all: true,
        ..Default::default()
    });
    order_store.sections.push(crate::store::RoutingSection {
        id: "backup_parked".into(),
        enabled: true,
        action: "connection".into(),
        connection_type: "proxy".into(),
        ignore_order_conflicts: true,
        ..Default::default()
    });
    order_store.sections.push(crate::store::RoutingSection {
        id: "specific_move".into(),
        enabled: true,
        action: "bypass".into(),
        connection_type: "direct".into(),
        ..Default::default()
    });
    assert_eq!(reorder_shadowed_sections_in_store(&mut order_store), 1);
    let ids: Vec<&str> = order_store.sections.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, vec!["specific_move", "ca_main", "backup_parked"]);

    // Non-colliding FakeIP CIDR selection
    let chosen = select_non_colliding_fakeip_cidr_with("198.18.0.0/15", |c| c == "198.18.0.0/15");
    assert!(chosen.is_some());
    assert_ne!(chosen, Some("198.18.0.0/15"));

    // tmpfs cleanup
    let dir = std::env::temp_dir().join(format!("tachyon_cleanup_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let old_file = dir.join("stale.tmp");
    std::fs::write(&old_file, b"stale data").unwrap();
    let removed = cleanup_tmpfs_dir_in(&dir);
    let _ = removed;
    let _ = std::fs::remove_dir_all(&dir);

    // Store mutators: hysteria2 brutal, masque mtu, quic urltest, shadowed sections
    let mut store = RouterStoreData::default();
    store.outbound_sources.push(crate::store::OutboundSource {
        id: "hy2_1".into(),
        source_type: "masque".into(),
        outbound_jsons: vec![
            json!({"type": "hysteria2", "up_mbps": 2000, "down_mbps": 2000}).to_string(),
        ],
        masque_mtu: 1500,
        ..Default::default()
    });
    assert!(clamp_hysteria2_brutal_in_store(&mut store, 50) > 0);
    let hy2_src = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "hy2_1")
        .unwrap();
    let clamped_hy2: Value = serde_json::from_str(&hy2_src.outbound_jsons[0]).unwrap();
    assert_eq!(clamped_hy2["up_mbps"], 50);
    assert_eq!(clamped_hy2["down_mbps"], 50);
    assert!(normalize_masque_mtu_in_store(&mut store) > 0);
    let hy2_src_after = store
        .outbound_sources
        .iter()
        .find(|s| s.id == "hy2_1")
        .unwrap();
    assert!(hy2_src_after.masque_mtu <= 1360);

    store.balancers.push(crate::store::BalancerConfig {
        id: "bal_1".into(),
        check_interval: 5,
        urltest_active_check_interval: "5s".into(),
        tolerance: 10,
        ..Default::default()
    });
    assert!(relax_quic_urltest_in_store(&mut store, Some("bal_1")) > 0);
    let bal = store.balancers.iter().find(|b| b.id == "bal_1").unwrap();
    assert!(bal.check_interval >= 30);

    let _ = reorder_shadowed_sections_in_store(&mut store);

    // BusyBox symlink repair (only exercises helper safely in temp dir)
    let sym_dir = std::env::temp_dir().join(format!("tachyon_sym_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&sym_dir);
    std::fs::create_dir_all(&sym_dir).unwrap();
    let fake_ip = sym_dir.join("ip");
    let fake_target = sym_dir.join("ip-full");
    std::fs::write(&fake_target, b"bin").unwrap();
    let _ = repair_busybox_ip_symlink_in(&fake_ip, &fake_target);
    let _ = std::fs::remove_dir_all(&sym_dir);
}

#[test]
fn test_apply_doctor_plan_respects_mode() {
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async {
                let dir =
                    std::env::temp_dir().join(format!("tachyon_plan_test_{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&dir);
                let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
                let core = CoreManager::new(Arc::clone(&state));
                // Add a config_change candidate via collect_plan_candidates check (pure)
                // and verify apply_doctor_plan executes cleanly in SafeOnly mode.
                let mut rep = DoctorReport::default();
                rep.findings.push(DoctorFinding {
                    id: "flow_offloading_conflict".into(),
                    severity: "warning".into(),
                    subsystem: "nftables".into(),
                    title: "Flow offloading conflict".into(),
                    quick_fix_id: "disable_flow_offloading".into(),
                    ..Default::default()
                });
                rep.findings.push(DoctorFinding {
                    id: "low_memory".into(),
                    severity: "warning".into(),
                    subsystem: "memory".into(),
                    title: "Low memory".into(),
                    quick_fix_id: "trim_core_memory".into(),
                    ..Default::default()
                });
                let cands = crate::remediation::collect_plan_candidates(&rep);
                assert!(cands.iter().any(|c| {
                    c.fix_id == "disable_flow_offloading"
                        && c.risk_tier == crate::remediation::RiskTier::ConfigChange
                }));
                let safe_res = Box::pin(crate::remediation::apply_doctor_plan(
                    &state,
                    &core,
                    crate::remediation::DoctorPlanMode::SafeOnly,
                    "test",
                ))
                .await;
                assert!(safe_res.final_report.checks_total > 0);
                assert_eq!(
                    safe_res.ok,
                    safe_res.failed.is_empty()
                        && (!safe_res.fixed.is_empty()
                            || (safe_res.skipped_needs_confirmation.is_empty()
                                && safe_res.advisory_only.is_empty()))
                );
                let _ = std::fs::remove_dir_all(&dir);
            });
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn doctor_store_snapshot_copies_nested_condition_children_and_enabled_matchers() {
    let mut store = RouterStoreData::empty_base();
    store.settings.bootstrap_dns_servers = vec!["77.88.8.8".to_string(), "1.1.1.1".to_string()];
    store.settings.rulesets_dir = "/tmp/rs".to_string();
    store.settings.lite_mode = true;
    store.settings.stream_enabled = true;
    store.sections = vec![
        RoutingSection {
            id: "sec_on".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            disable_fakeip: false,
            condition_refs: vec!["cond_parent".to_string()],
            community_lists: vec!["discord".to_string()],
            rule_set_urls: vec!["https://example.com/a.trs".to_string()],
            domains: vec!["a.example".to_string()],
            user_domains: vec!["b.example".to_string()],
            ..Default::default()
        },
        RoutingSection {
            id: "sec_off".to_string(),
            enabled: false,
            condition_refs: vec!["cond_off".to_string()],
            community_lists: vec!["unused".to_string()],
            domains: vec!["ignored.example".to_string()],
            ..Default::default()
        },
    ];
    store.conditions = vec![
        TrafficCondition {
            id: "cond_parent".to_string(),
            enabled: true,
            children: vec!["cond_child".to_string()],
            community_lists: vec!["telegram".to_string()],
            ..Default::default()
        },
        TrafficCondition {
            id: "cond_child".to_string(),
            enabled: true,
            user_domains: vec!["c.example".to_string()],
            user_subnets: vec!["10.20.0.0/16".to_string()],
            ..Default::default()
        },
        TrafficCondition {
            id: "cond_off".to_string(),
            enabled: true,
            community_lists: vec!["never".to_string()],
            ..Default::default()
        },
    ];

    let (snap, _) = build_doctor_store_snapshot(&store);
    assert_eq!(
        snap.settings.bootstrap_dns_servers,
        vec!["77.88.8.8", "1.1.1.1"]
    );
    assert_eq!(snap.settings.rulesets_dir, "/tmp/rs");
    assert!(snap.settings.lite_mode);
    assert!(snap.settings.stream_enabled);
    assert_eq!(snap.sections[0].community_lists, vec!["discord"]);
    assert_eq!(
        snap.sections[0].rule_set_urls,
        vec!["https://example.com/a.trs"]
    );
    assert_eq!(snap.sections[0].condition_refs, vec!["cond_parent"]);
    assert_eq!(snap.sections[0].domains, vec!["a.example"]);
    assert_eq!(snap.sections[0].user_domains, vec!["b.example"]);
    assert!(snap.sections[1].community_lists.is_empty());
    assert!(snap.sections[1].domains.is_empty());
    assert!(snap.sections[1].condition_refs.is_empty());
    assert_eq!(snap.conditions.len(), 2);
    let child = snap
        .conditions
        .iter()
        .find(|c| c.id == "cond_child")
        .expect("nested child condition must be included");
    assert_eq!(child.user_domains, vec!["c.example"]);
    assert_eq!(child.user_subnets, vec!["10.20.0.0/16"]);
}

#[cfg(feature = "monitoring-full")]
#[test]
fn doctor_store_snapshot_preserves_domains_for_route_guard_conflict() {
    let mut store = RouterStoreData::empty_base();
    let mut many_domains = vec!["conflict.example".to_string()];
    for i in 0..149 {
        many_domains.push(format!("extra-{i}.example"));
    }
    store.sections = vec![
        RoutingSection {
            id: "sec_proxy".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            domains: many_domains,
            ..Default::default()
        },
        RoutingSection {
            id: "sec_direct".to_string(),
            enabled: true,
            action: "direct".to_string(),
            user_domains: vec!["conflict.example".to_string()],
            ..Default::default()
        },
    ];
    let (snap, _) = build_doctor_store_snapshot(&store);
    assert_eq!(snap.sections[0].domains.len(), 128);
    assert_eq!(snap.sections[0].domains[0], "conflict.example");
    let prep = crate::config_gen::PreparedSources::build(&snap);
    let findings = crate::route_guard::analyze_route_guard(&snap, &prep);
    assert!(
        findings.iter().any(|f| f.code == "domain_conflict"),
        "expected domain_conflict on doctor snapshot"
    );
}

#[tokio::test]
async fn parametric_target_matching_and_no_false_rollback() {
    let (prefixes, arg) = crate::remediation::lookup_fix("reset_outbound_pool:nodeA")
        .map(|(s, a)| (s.resolves_prefixes, a))
        .unwrap();
    let findings_both = vec![
        DoctorFinding {
            id: "outbound_err_nodeA".to_string(),
            severity: "warning".to_string(),
            subsystem: "outbounds".to_string(),
            quick_fix_id: "reset_outbound_pool:nodeA".to_string(),
            ..Default::default()
        },
        DoctorFinding {
            id: "outbound_err_nodeB".to_string(),
            severity: "warning".to_string(),
            subsystem: "outbounds".to_string(),
            quick_fix_id: "reset_outbound_pool:nodeB".to_string(),
            ..Default::default()
        },
    ];
    assert_eq!(
        count_target_findings(&findings_both, "reset_outbound_pool:nodeA", prefixes, arg),
        1
    );
    let findings_only_b = vec![findings_both[1].clone()];
    assert_eq!(
        count_target_findings(&findings_only_b, "reset_outbound_pool:nodeA", prefixes, arg),
        0
    );

    // Also verify no false resolved/unresolved across siblings via verified executor.
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let _ = sock.read(&mut buf).await;
                let body = r#"{"ok":true,"closed_sessions":1}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    let dir = std::env::temp_dir().join(format!("tachyon_qfix_param_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let cfg_file = dir.join("core-cfg.json");
    std::fs::write(
        &cfg_file,
        json!({
            "experimental": {
                "clash_api": {
                    "external_controller": addr.to_string(),
                    "secret": ""
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
    {
        let mut d = state.data.write().await;
        d.settings.core_config_path = cfg_file.to_string_lossy().into_owned();
        d.settings.clash_api_addr = addr.to_string();
        d.settings.clash_api_secret.clear();
        d.sections.clear();
        d.outbound_sources.clear();
    }
    let core = CoreManager::new(Arc::clone(&state));

    // When nodeA fails (only nodeB exists in live telemetry), nodeA must not count nodeB as resolved.
    let before_b_only = DoctorReport {
        healthy: true,
        findings: findings_only_b,
        ..Default::default()
    };
    let (res_param, _) = Box::pin(apply_quick_fix_verified_with_before(
        &state,
        &core,
        "reset_outbound_pool:nodeA",
        false,
        true,
        "test",
        Some(Box::new(before_b_only)),
    ))
    .await
    .unwrap();
    assert!(res_param.ok);
    assert_eq!(res_param.status, "resolved");

    // Store unchanged on early failure: enable_default_desync and rollback_known_good must NOT set rolled_back.
    let (res_desync, _) = Box::pin(apply_quick_fix_verified_with_before(
        &state,
        &core,
        "enable_default_desync",
        false,
        true,
        "test",
        None,
    ))
    .await
    .unwrap();
    assert!(!res_desync.ok);
    assert!(!res_desync.rolled_back);
    assert_eq!(res_desync.status, "failed");

    let (res_lkg, _) = Box::pin(apply_quick_fix_verified_with_before(
        &state,
        &core,
        "rollback_known_good",
        false,
        true,
        "test",
        None,
    ))
    .await
    .unwrap();
    assert!(!res_lkg.ok);
    assert!(!res_lkg.rolled_back);
    assert_eq!(res_lkg.status, "failed");

    // When only nodeA is targeted and fails to clear while nodeB stays, status must be unresolved.
    let before_a_and_b = DoctorReport {
        healthy: true,
        findings: findings_both,
        ..Default::default()
    };
    {
        let mut live = state.live.write().await;
        live.outbound_health
            .push(crate::store::OutboundHealthEntry {
                tag: "nodeA".to_string(),
                dial_fail: 10,
                last_err_class: "timeout".to_string(),
                ..Default::default()
            });
    }
    let (res_unres, _) = Box::pin(apply_quick_fix_verified_with_before(
        &state,
        &core,
        "reset_outbound_pool:nodeA",
        false,
        true,
        "test",
        Some(Box::new(before_a_and_b)),
    ))
    .await
    .unwrap();
    assert!(!res_unres.rolled_back);
    if !res_unres.target_resolved {
        assert!(!res_unres.ok);
        assert_eq!(res_unres.status, "unresolved");
    }

    srv.abort();
    let _ = srv.await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn doctor_checks_passed_ignores_info_and_dedups_fakeip_collision() {
    let dir = std::env::temp_dir().join(format!("tachyon_diag_info_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let state = AppState::load_or_create(dir.join("store.json")).unwrap();
    let mut store = RouterStoreData::default();
    store.settings.fakeip_enabled = true;
    store.settings.fakeip_inet4_range = "192.168.0.0/16".to_string();
    store.settings.enable_watchdog = false;
    store.sections.clear();
    let live = crate::store::LiveTelemetry {
        core_running: true,
        dns_healthy: true,
        wan_healthy: true,
        nft_table_active: true,
        ..Default::default()
    };

    let rep_no_dp = assemble_doctor_report(
        &state,
        &store,
        &live,
        None,
        None,
        None,
        None,
        None,
        true,
        "config dhcp 'lan'\n option dhcpv6 'server'\n option ra_dns '1'\n",
        true,
    );
    assert!(rep_no_dp.checks_passed <= rep_no_dp.checks_total);
    assert_eq!(rep_no_dp.checks_total, rep_no_dp.subsystems.len());
    let info_count = rep_no_dp
        .findings
        .iter()
        .filter(|f| f.suppressed_by.is_none() && f.severity == "info")
        .count();
    let non_info_count = rep_no_dp
        .findings
        .iter()
        .filter(|f| f.suppressed_by.is_none() && f.severity != "info")
        .count();
    assert!(
        info_count > 0,
        "expected info findings (e.g. no_active_sections)"
    );
    assert_eq!(
        rep_no_dp.checks_passed,
        rep_no_dp
            .checks_total
            .saturating_sub(non_info_count.min(rep_no_dp.checks_total))
    );

    #[cfg(feature = "monitoring-full")]
    {
        let collision_count = rep_no_dp
            .findings
            .iter()
            .filter(|f| f.id == "dns_fakeip_subnet_collision")
            .count();
        assert!(
            collision_count <= 1,
            "dns_fakeip_subnet_collision must not duplicate"
        );

        let dp = crate::dns_doctor::DnsPathReport {
            fakeip_cidr_collision: true,
            fakeip_collision_detail: Some("overlaps 192.168.0.0/16".to_string()),
            ..Default::default()
        };
        let pctx = PlatformDoctorContext::detect_live();
        let rep_dp = assemble_doctor_report_core(
            &state,
            &store,
            0,
            &DoctorLiveSnapshot::from(&live),
            None,
            None,
            None,
            None,
            None,
            true,
            "config dhcp 'lan'\n option dhcpv6 'server'\n option ra_dns '1'\n",
            true,
            false,
            &pctx,
            None,
            None,
            None,
            Some(&dp),
        );
        let dp_collision_count = rep_dp
            .findings
            .iter()
            .filter(|f| f.id == "dns_fakeip_subnet_collision")
            .count();
        assert_eq!(
            dp_collision_count, 1,
            "expected exactly one fakeip collision finding"
        );
    }

    let sub11 = &rep_no_dp.subsystems[10];
    assert_eq!(sub11["fix_id"], "start_watchdog");
    let sub16 = &rep_no_dp.subsystems[15];
    assert_eq!(sub16["fix_id"], "fix_odhcpd_ipv6_dns");

    store.sections.push(RoutingSection {
        id: "active_sec".to_string(),
        enabled: true,
        action: "proxy".to_string(),
        ..Default::default()
    });
    let rep_with_sec = assemble_doctor_report(
        &state, &store, &live, None, None, None, None, None, true, "", true,
    );
    let sub5 = &rep_with_sec.subsystems[4];
    assert_ne!(sub5["fix_id"], "enable_default_desync");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn quick_fix_unresolved_status_and_incident_outcome() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = Vec::with_capacity(1024);
                let mut tmp = [0u8; 512];
                let mut header_end = None;
                let mut content_len = 0usize;
                loop {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end.is_none()
                        && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        header_end = Some(pos + 4);
                        let hdr = String::from_utf8_lossy(&buf[..pos]);
                        for line in hdr.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length")
                            {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    if let Some(end) = header_end
                        && buf.len() >= end + content_len
                    {
                        break;
                    }
                }
                let req = String::from_utf8_lossy(&buf);
                let body = if req.contains("/tachyon/health") {
                    r#"{"ok":true,"memory":{"pressure_level":"elevated"}}"#
                } else {
                    r#"{"ok":true}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let dir = std::env::temp_dir().join(format!("tachyon_qfix_unres_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let cfg_file = dir.join("core-cfg.json");
    std::fs::write(
        &cfg_file,
        json!({
            "experimental": {
                "clash_api": {
                    "external_controller": addr.to_string(),
                    "secret": ""
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
    {
        let mut d = state.data.write().await;
        d.settings.core_config_path = cfg_file.to_string_lossy().into_owned();
        d.settings.clash_api_addr = addr.to_string();
        d.settings.clash_api_secret.clear();
    }
    {
        let mut live = state.live.write().await;
        live.core_running = true;
        live.core_pressure_level = "elevated".to_string();
    }
    let core = CoreManager::new(Arc::clone(&state));
    let before = DoctorReport {
        healthy: true,
        findings: vec![DoctorFinding {
            id: "core_memory_pressure".to_string(),
            severity: "warning".to_string(),
            subsystem: "memory".to_string(),
            title: "Pressure".to_string(),
            quick_fix_id: "trim_core_memory".to_string(),
            ..Default::default()
        }],
        ..Default::default()
    };

    let (res, after_opt) = Box::pin(apply_quick_fix_verified_with_before(
        &state,
        &core,
        "trim_core_memory",
        false,
        true,
        "test",
        Some(Box::new(before)),
    ))
    .await
    .unwrap();
    assert!(!res.ok, "msg={}", res.message);
    assert_eq!(res.status, "unresolved", "msg={}", res.message);
    assert!(!res.target_resolved, "msg={}", res.message);
    assert!(after_opt.is_some());
    assert_eq!(
        state
            .live
            .read()
            .await
            .incidents
            .last()
            .map(|i| i.outcome.as_str()),
        Some("unresolved")
    );

    let plan = Box::pin(crate::remediation::apply_doctor_plan(
        &state,
        &core,
        crate::remediation::DoctorPlanMode::Selected(vec!["trim_core_memory".to_string()]),
        "test",
    ))
    .await;
    assert!(!plan.ok);
    assert!(
        plan.failed
            .iter()
            .any(|f| f.fix_id == "trim_core_memory" && f.status == "unresolved")
    );

    srv.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn quick_fix_guards_bootstrap_desync_flap_and_failover() {
    assert!(finalize_bootstrap_dns_selection(Vec::new()).is_err());
    assert_eq!(
        finalize_bootstrap_dns_selection(vec!["1.1.1.1".to_string()]).unwrap(),
        vec!["1.1.1.1".to_string()]
    );

    let dir = std::env::temp_dir().join(format!("tachyon_qfix_guards_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
    let core = CoreManager::new(Arc::clone(&state));

    // Empty store: enable_default_desync must fail without adding sources.
    state.data.write().await.sections.clear();
    state.data.write().await.outbound_sources.clear();
    assert!(
        apply_quick_fix(&state, &core, "enable_default_desync")
            .await
            .is_err()
    );
    assert!(state.data.read().await.outbound_sources.is_empty());

    // Only disabled block/reject sections: must fail and keep them disabled.
    state.data.write().await.sections = vec![
        RoutingSection {
            id: "blk".to_string(),
            enabled: false,
            action: "block".to_string(),
            ..Default::default()
        },
        RoutingSection {
            id: "rej".to_string(),
            enabled: false,
            connection_type: "reject".to_string(),
            ..Default::default()
        },
    ];
    assert!(
        apply_quick_fix(&state, &core, "enable_default_desync")
            .await
            .is_err()
    );
    assert!(state.data.read().await.sections.iter().all(|s| !s.enabled));

    // restore_primary_failover must fail when core API is unavailable.
    assert!(
        apply_quick_fix(&state, &core, "restore_primary_failover")
            .await
            .is_err()
    );

    // stabilize_flapping_group without :group fails when no flapping groups exist.
    assert!(
        apply_quick_fix(&state, &core, "stabilize_flapping_group")
            .await
            .is_err()
    );

    // With two flapping groups, argless stabilize_flapping_group picks the one with more switches.
    let now = unix_now_secs();
    {
        let mut live = state.live.write().await;
        live.group_selection_history.insert(
            "grp_low".to_string(),
            crate::store::GroupSelectionHistory {
                switch_timestamps: vec![now - 10, now - 20, now - 30],
                last_seen_ts: now - 10,
                ..Default::default()
            },
        );
        live.group_selection_history.insert(
            "grp_high".to_string(),
            crate::store::GroupSelectionHistory {
                switch_timestamps: vec![now - 5, now - 10, now - 15, now - 20, now - 25],
                last_seen_ts: now - 5,
                ..Default::default()
            },
        );
    }
    let msg = apply_quick_fix(&state, &core, "stabilize_flapping_group")
        .await
        .expect("argless stabilize_flapping_group should pick highest-flap group");
    assert!(msg.contains("grp_high"));
    let live = state.live.read().await;
    assert!(!live.group_selection_history.contains_key("grp_high"));
    assert!(live.group_selection_history.contains_key("grp_low"));
    drop(live);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_dry_run_preview_returns_real_diff_without_mutating_store() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon-qfix-dryrun-{}",
        unix_now_secs() ^ (std::process::id() as i64)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let store_path = dir.join("tachyon.json");
    let state = AppState::load_or_create(store_path.clone()).unwrap();
    {
        let mut d = state.data.write().await;
        d.settings.dns_type = "udp".to_string();
        d.settings.dns_servers = vec!["77.88.8.8".to_string()];
        d.settings.fakeip_inet4_range = "192.168.100.0/24".to_string();
        d.sections = vec![
            RoutingSection {
                id: "sec_all".to_string(),
                label: "All".to_string(),
                enabled: true,
                match_all: true,
                action: "proxy".to_string(),
                ..Default::default()
            },
            RoutingSection {
                id: "sec_dom".to_string(),
                label: "Video".to_string(),
                enabled: true,
                match_all: false,
                disable_fakeip: true,
                domains: vec!["example.com".to_string()],
                action: "proxy".to_string(),
                ..Default::default()
            },
        ];
    }
    let before_mem = state.data.read().await.clone();
    let before_bytes = std::fs::read(&store_path).unwrap_or_default();
    let core = CoreManager::new(Arc::clone(&state));

    let doh = Box::pin(apply_quick_fix_verified(
        &state,
        &core,
        "switch_to_doh",
        true,
        true,
    ))
    .await
    .unwrap();
    assert!(doh.ok && doh.dry_run);
    let doh_prev = doh.preview.expect("switch_to_doh preview");
    assert!(doh_prev.writes_flash);
    assert_eq!(doh_prev.restart_impact, "hot_reload");
    assert!(
        doh_prev
            .changes
            .iter()
            .any(|c| c.path == "settings.dns_type" && c.before == "udp" && c.after == "doh")
    );
    assert!(
        doh_prev
            .changes
            .iter()
            .any(|c| c.path == "settings.dns_servers" && c.after.contains("1.1.1.1/dns-query"))
    );

    let cidr = Box::pin(apply_quick_fix_verified(
        &state,
        &core,
        "fix_fakeip_cidr",
        true,
        true,
    ))
    .await
    .unwrap();
    let cidr_prev = cidr.preview.expect("fix_fakeip_cidr preview");
    assert!(cidr_prev.writes_flash);
    assert_eq!(cidr_prev.restart_impact, "cold_restart");
    assert!(cidr_prev.changes.iter().any(|c| {
        c.path == "settings.fakeip_inet4_range"
            && c.before == "192.168.100.0/24"
            && c.after != c.before
    }));

    let fakeip = Box::pin(apply_quick_fix_verified(
        &state,
        &core,
        "enable_fakeip_for_domain_sections",
        true,
        true,
    ))
    .await
    .unwrap();
    let fakeip_prev = fakeip
        .preview
        .expect("enable_fakeip_for_domain_sections preview");
    assert!(fakeip_prev.writes_flash);
    assert_eq!(fakeip_prev.restart_impact, "hot_reload");
    assert!(fakeip_prev.changes.iter().any(|c| {
        c.path == "sections[sec_dom].disable_fakeip" && c.before == "true" && c.after == "false"
    }));

    let order = Box::pin(apply_quick_fix_verified(
        &state,
        &core,
        "fix_route_guard_order",
        true,
        true,
    ))
    .await
    .unwrap();
    let order_prev = order.preview.expect("fix_route_guard_order preview");
    assert!(order_prev.writes_flash);
    assert_eq!(order_prev.restart_impact, "hot_reload");
    assert!(order_prev.changes.iter().any(|c| c.path == "sections"
        && c.before.contains("sec_all")
        && c.after.starts_with(r#"["sec_dom""#)));

    let after_mem = state.data.read().await.clone();
    let after_bytes = std::fs::read(&store_path).unwrap_or_default();
    assert!(!store_data_changed(&before_mem, &after_mem));
    assert_eq!(before_bytes, after_bytes);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_reselect_outbound_group_picks_fastest_alive_and_fails_when_all_dead() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let all_dead = Arc::new(AtomicBool::new(false));
    let recorded_put = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let all_dead_srv = Arc::clone(&all_dead);
    let recorded_put_srv = Arc::clone(&recorded_put);
    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let all_dead = Arc::clone(&all_dead_srv);
            let recorded_put = Arc::clone(&recorded_put_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("");
                let path = parts.next().unwrap_or("");
                let body = req.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");

                let (status, resp_body) = if method == "GET" && path == "/proxies/sel-Main" {
                    (
                        "200 OK",
                        r#"{"name":"sel-Main","type":"Selector","all":["DIRECT","node-slow","node-fast","node-dead"]}"#,
                    )
                } else if method == "GET" && path.starts_with("/group/sel-Main/delay") {
                    if all_dead.load(Ordering::SeqCst) {
                        (
                            "200 OK",
                            r#"{"DIRECT":1,"node-slow":0,"node-fast":0,"node-dead":0}"#,
                        )
                    } else {
                        (
                            "200 OK",
                            r#"{"DIRECT":1,"node-slow":240,"node-fast":45,"node-dead":0}"#,
                        )
                    }
                } else if method == "GET" && path == "/proxies/sel-DirectOnly" {
                    (
                        "200 OK",
                        r#"{"name":"sel-DirectOnly","type":"Selector","all":["DIRECT","block"]}"#,
                    )
                } else if method == "GET" && path.starts_with("/group/sel-DirectOnly/delay") {
                    ("200 OK", r#"{"DIRECT":1,"block":1}"#)
                } else if method == "PUT" && path == "/proxies/sel-Main" {
                    recorded_put.lock().unwrap().push(body.to_string());
                    ("204 No Content", "")
                } else {
                    ("404 Not Found", r#"{"message":"not found"}"#)
                };

                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let dir = std::env::temp_dir().join(format!("tachyon-reselect-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let cfg_file = dir.join("core-cfg.json");
    std::fs::write(
        &cfg_file,
        json!({
            "experimental": {
                "clash_api": { "external_controller": addr.to_string(), "secret": "" }
            }
        })
        .to_string(),
    )
    .unwrap();
    let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
    {
        let mut d = state.data.write().await;
        d.settings.core_config_path = cfg_file.to_string_lossy().into_owned();
        d.settings.clash_api_addr = addr.to_string();
        d.settings.clash_api_secret.clear();
    }
    let core = CoreManager::new(Arc::clone(&state));

    let msg = apply_quick_fix(&state, &core, "reselect_outbound_group:sel-Main")
        .await
        .expect("reselect should switch to fastest alive node");
    assert!(msg.contains("node-fast") && msg.contains("45"), "msg={msg}");
    {
        let puts = recorded_put.lock().unwrap();
        assert_eq!(puts.len(), 1);
        let parsed: Value = serde_json::from_str(&puts[0]).unwrap();
        assert_eq!(parsed["name"], "node-fast");
    }

    all_dead.store(true, Ordering::SeqCst);
    let err = apply_quick_fix(&state, &core, "reselect_outbound_group:sel-Main")
        .await
        .expect_err("reselect must fail when all group nodes are dead");
    assert!(err.to_string().contains("живых"));

    let empty_err = apply_quick_fix(&state, &core, "reselect_outbound_group:sel-DirectOnly")
        .await
        .expect_err("reselect must fail when group contains only DIRECT/block");
    assert!(
        empty_err.to_string().contains("выбираемых прокси-узлов"),
        "err={empty_err}"
    );

    srv.abort();
    let _ = srv.await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_reset_desync_cache_and_host_call_real_endpoints_and_check_ok() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let return_ok = Arc::new(AtomicBool::new(true));
    let calls = Arc::new(std::sync::Mutex::new(Vec::<(String, String, String)>::new()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let return_ok_srv = Arc::clone(&return_ok);
    let calls_srv = Arc::clone(&calls);
    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let return_ok = Arc::clone(&return_ok_srv);
            let calls = Arc::clone(&calls_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("").to_string();
                let body = req
                    .split_once("\r\n\r\n")
                    .map(|(_, b)| b.to_string())
                    .unwrap_or_default();
                calls
                    .lock()
                    .unwrap()
                    .push((method.clone(), path.clone(), body));
                let resp_body = if return_ok.load(Ordering::SeqCst) {
                    if method == "DELETE" {
                        r#"{"ok":true,"cleared":true}"#
                    } else {
                        r#"{"ok":true,"host":"example.org","action":"relearn"}"#
                    }
                } else {
                    r#"{"ok":false,"error":"rejected"}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let dir = std::env::temp_dir().join(format!("tachyon-desync-reset-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let cfg_file = dir.join("core-cfg.json");
    std::fs::write(
        &cfg_file,
        json!({
            "experimental": {
                "clash_api": { "external_controller": addr.to_string(), "secret": "" }
            }
        })
        .to_string(),
    )
    .unwrap();
    let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
    {
        let mut d = state.data.write().await;
        d.settings.core_config_path = cfg_file.to_string_lossy().into_owned();
        d.settings.clash_api_addr = addr.to_string();
        d.settings.clash_api_secret.clear();
    }
    let core = CoreManager::new(Arc::clone(&state));

    let msg_cache = apply_quick_fix(&state, &core, "reset_desync_cache")
        .await
        .expect("reset_desync_cache should succeed");
    assert!(msg_cache.contains("очищен"));

    let msg_host = apply_quick_fix(&state, &core, "reset_desync_host:example.org")
        .await
        .expect("reset_desync_host should succeed");
    assert!(msg_host.contains("example.org"));

    {
        let seen = calls.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].0, "DELETE");
        assert_eq!(seen[0].1, "/tachyon/desync/domains");
        assert_eq!(seen[1].0, "POST");
        assert_eq!(seen[1].1, "/tachyon/desync/domains");
        let parsed: Value = serde_json::from_str(&seen[1].2).unwrap();
        assert_eq!(parsed["host"], "example.org");
        assert_eq!(parsed["action"], "relearn");
    }

    return_ok.store(false, Ordering::SeqCst);
    assert!(
        apply_quick_fix(&state, &core, "reset_desync_cache")
            .await
            .is_err()
    );
    assert!(
        apply_quick_fix(&state, &core, "reset_desync_host:example.org")
            .await
            .is_err()
    );

    srv.abort();
    let _ = srv.await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn doctor_ignores_low_utilization_fakeip_evictions_and_unselected_wg_stale() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_doc_fp_{}_{}",
        std::process::id(),
        crate::crypto_gen::generate_hex(4)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cfg_path = dir.join("tachyon.yaml");
    std::fs::write(
        &cfg_path,
        concat!(
            "schema: tachyon/v1\n",
            "upstreams:\n",
            "  - id: sel-Main\n",
            "    type: select\n",
            "    members: [node-vless, node-wg-idle]\n",
            "  - id: node-vless\n",
            "    type: vless\n",
            "    server: 198.51.100.1:443\n",
            "  - id: node-wg-idle\n",
            "    type: wireguard\n",
            "    server: 198.51.100.2:51820\n",
        ),
    )
    .unwrap();

    let state = AppState::load_or_create(dir.join("store.json")).unwrap();
    let mut store = state.data.blocking_read().clone();
    store.settings.core_config_path = cfg_path.to_string_lossy().into_owned();
    store.sections.push(RoutingSection {
        id: "Main".to_string(),
        enabled: true,
        action: "proxy".to_string(),
        active_selected_tag: "node-vless".to_string(),
        ..Default::default()
    });
    let live = crate::store::LiveTelemetry {
        core_running: true,
        wan_healthy: true,
        dns_healthy: true,
        nft_table_active: true,
        ..Default::default()
    };

    let health_low_util = json!({
        "dns": {
            "fakeip": { "v4_used": 2058, "v4_cap": 16384, "v6_used": 2048, "v6_cap": 16384, "evictions": 1369 }
        },
        "outbounds": [
            { "tag": "sel-Main", "type": "selector", "selected": "node-vless" },
            { "tag": "node-vless", "type": "vless", "dial_ok": 10, "dial_fail": 0 },
            { "tag": "node-wg-idle", "type": "wireguard", "dial_ok": 1, "dial_fail": 0, "wg_last_handshake_age_secs": 650 }
        ]
    });

    let rep_clean = assemble_doctor_report(
        &state,
        &store,
        &live,
        None,
        Some(health_low_util),
        None,
        None,
        None,
        true,
        "",
        true,
    );
    assert!(
        !rep_clean
            .findings
            .iter()
            .any(|f| f.id == "fakeip_saturation"),
        "12% FakeIP utilization with cumulative evictions must not fire fakeip_saturation"
    );
    assert!(
        !rep_clean
            .findings
            .iter()
            .any(|f| f.id == "outbound_wg_stale_node-wg-idle"),
        "unselected pool WireGuard member must not fire outbound_wg_stale"
    );

    let health_high_util_and_active_wg = json!({
        "dns": {
            "fakeip": { "v4_used": 11000, "v4_cap": 16384, "evictions": 50 }
        },
        "outbounds": [
            { "tag": "sel-Main", "type": "selector", "selected": "node-wg-idle" },
            { "tag": "node-wg-idle", "type": "wireguard", "dial_ok": 1, "dial_fail": 0, "wg_last_handshake_age_secs": 650 }
        ]
    });
    let rep_warn = assemble_doctor_report(
        &state,
        &store,
        &live,
        None,
        Some(health_high_util_and_active_wg),
        None,
        None,
        None,
        true,
        "",
        true,
    );
    assert!(
        rep_warn
            .findings
            .iter()
            .any(|f| f.id == "fakeip_saturation"),
        "67% FakeIP utilization + evictions > 20 must fire fakeip_saturation"
    );
    assert!(
        rep_warn
            .findings
            .iter()
            .any(|f| f.id == "outbound_wg_stale_node-wg-idle"),
        "active selected WireGuard outbound with stale handshake must fire outbound_wg_stale"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_doctor_core_process_ok_when_health_present_and_err_without_health() {
    let dir = std::env::temp_dir().join(format!(
        "tachyon_doctor_core_proc_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::create_dir_all(&dir);
    let state = AppState::load_or_create(dir.join("store.json")).unwrap();
    let store = state.data.blocking_read().clone();
    let live = crate::store::LiveTelemetry {
        core_running: true,
        core_pid: Some(6911),
        core_binary_ok: true,
        ..Default::default()
    };

    let rep_ok = assemble_doctor_report(
        &state,
        &store,
        &live,
        None,
        Some(json!({ "ok": true })),
        None,
        None,
        None,
        true,
        "",
        true,
    );
    let ok_node = rep_ok
        .pipeline_nodes
        .iter()
        .find(|n| n.get("id").and_then(Value::as_str) == Some("core_process"))
        .expect("core_process node must exist");
    assert_eq!(ok_node.get("status").and_then(Value::as_str), Some("ok"));
    assert!(
        !rep_ok
            .findings
            .iter()
            .any(|f| f.id == "core_unresponsive" || f.id == "core_stopped")
    );

    let rep_no_health = assemble_doctor_report(
        &state, &store, &live, None, None, None, None, None, true, "", true,
    );
    assert!(
        rep_no_health
            .findings
            .iter()
            .any(|f| f.id == "core_unresponsive")
    );
    let err_node = rep_no_health
        .pipeline_nodes
        .iter()
        .find(|n| n.get("id").and_then(Value::as_str) == Some("core_process"))
        .expect("core_process node must exist");
    assert_eq!(err_node.get("status").and_then(Value::as_str), Some("err"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_issue_921_explain_route_respects_block_before_dns_section() {
    let mut store = RouterStoreData::empty_base();
    store.settings.proxy_mode = "tproxy".to_string();
    store.settings.selective_tproxy = true;
    store.settings.fakeip_enabled = true;
    store.sections = vec![
        RoutingSection {
            id: "sec_block".to_string(),
            enabled: true,
            label: "Block Ads".to_string(),
            action: "block".to_string(),
            connection_type: "block".to_string(),
            user_domains: vec!["an.yandex.ru".to_string()],
            ..Default::default()
        },
        RoutingSection {
            id: "sec_dns".to_string(),
            enabled: true,
            label: "Custom DNS".to_string(),
            action: "dns".to_string(),
            connection_type: "dns".to_string(),
            dns_type: "udp".to_string(),
            dns_servers: vec!["77.88.8.8".to_string()],
            user_domains: vec!["yandex.ru".to_string()],
            ..Default::default()
        },
    ];

    let blocked = explain_route(&store, "192.168.1.50", "an.yandex.ru", 443, "tcp");
    assert_eq!(blocked.matched_section_id, "sec_block");
    assert_eq!(blocked.resolved_outbound, "block");

    let allowed = explain_route(&store, "192.168.1.50", "ya.yandex.ru", 443, "tcp");
    assert_eq!(allowed.matched_section_id, "sec_dns");
    assert_eq!(allowed.resolved_outbound, "direct");
    assert_eq!(allowed.matched_condition_id, "dns_section_domain");
}

#[test]
fn test_bugreport_scrubs_bootstrap_domains_transport_peers_and_source_identity() {
    let mut report = json!({
        "config": {
            "control_plane": {
                "outbound_sources": [
                    {
                        "id": "https_secret_provider_1234567890",
                        "sub_title": "PrivateSubTitle",
                        "sub_announce": "PrivateAnnounce",
                        "merged_subscription_ids": ["https_secret_provider_1234567890"]
                    }
                ]
            },
            "data_plane": {
                "dns": {
                    "rules": [
                        { "domain": ["secret-node.example.net"], "server": "dns-bootstrap" },
                        "domain:secret-dsl.example.org -> dns-bootstrap",
                        { "domain": ["youtube.com"], "server": "dns-remote" }
                    ]
                },
                "upstreams": [
                    {
                        "type": "vless",
                        "transport": {
                            "type": "xhttp",
                            "host": "cdn.secret-host.example",
                            "path": "/secret-ws-path",
                            "service_name": "secret-grpc",
                            "headers": { "X-Secret": "hdr-val" }
                        }
                    },
                    {
                        "type": "wireguard",
                        "peers": [{ "address": "198.51.100.77" }]
                    }
                ]
            }
        }
    });
    support_bundle::scrub_bugreport_private_fields(&mut report);
    let masked = crate::crypto_gen::redact_json_value_stars(&report);
    let text = serde_json::to_string(&masked).unwrap();
    for leak in [
        "secret-node.example.net",
        "secret-dsl.example.org",
        "cdn.secret-host.example",
        "/secret-ws-path",
        "secret-grpc",
        "hdr-val",
        "198.51.100.77",
        "PrivateSubTitle",
        "PrivateAnnounce",
        "https_secret_provider_1234567890",
    ] {
        assert!(!text.contains(leak), "leaked {leak} in {text}");
    }
    assert!(text.contains("youtube.com"));
}
