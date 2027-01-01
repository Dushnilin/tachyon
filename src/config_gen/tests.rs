use super::*;

fn make_test_vless_node(tag: &str, server: &str, port: u16, uuid: &str) -> ParsedProxyNode {
    ParsedProxyNode {
        tag: tag.to_string(),
        protocol: "vless".to_string(),
        server: server.to_string(),
        server_port: port,
        country: detect_country_code(tag),
        raw_uri: format!("vless://{uuid}@{server}:{port}#{tag}"),
        outbound_json: json!({
            "type": "vless",
            "tag": tag,
            "server": server,
            "server_port": port,
            "uuid": uuid
        }),
    }
}

fn make_test_ss_node(tag: &str, server: &str, port: u16) -> ParsedProxyNode {
    ParsedProxyNode {
        tag: tag.to_string(),
        protocol: "shadowsocks".to_string(),
        server: server.to_string(),
        server_port: port,
        country: detect_country_code(tag),
        raw_uri: format!("ss://test@{server}:{port}#{tag}"),
        outbound_json: json!({
            "type": "shadowsocks",
            "tag": tag,
            "server": server,
            "server_port": port,
            "method": "aes-256-gcm",
            "password": "test"
        }),
    }
}

fn make_test_hy2_node(tag: &str, server: &str, port: u16, password: &str) -> ParsedProxyNode {
    ParsedProxyNode {
        tag: tag.to_string(),
        protocol: "hysteria2".to_string(),
        server: server.to_string(),
        server_port: port,
        country: detect_country_code(tag),
        raw_uri: format!("hysteria2://{password}@{server}:{port}#{tag}"),
        outbound_json: json!({
            "type": "hysteria2",
            "tag": tag,
            "server": server,
            "server_port": port,
            "password": password,
            "tls": { "enabled": true, "server_name": server }
        }),
    }
}

#[cfg(test)]
mod bug005_config_gen_tests {
    use super::*;

    #[test]
    fn test_bug005_fail_closed_cycle_and_empty_balancer_use_block() {
        let mut store = RouterStoreData::factory_defaults();
        store.balancers = vec![BalancerConfig {
            id: "bal_fc".to_string(),
            enabled: true,
            name: "FailClosedBal".to_string(),
            balancer_type: "priority".to_string(),
            outbound_group_levels: vec!["direct".to_string()],
            ..Default::default()
        }];
        store.conditions.push(crate::store::TrafficCondition {
            id: "c_cycle".to_string(),
            enabled: true,
            condition_type: "atomic".to_string(),
            domains: vec!["cycle.example".to_string()],
            ..Default::default()
        });
        store.sections = vec![
            RoutingSection {
                id: "sec_a".to_string(),
                enabled: true,
                label: "A".to_string(),
                action: "connection".to_string(),
                connection_type: "proxy".to_string(),
                fail_policy: "block".to_string(),
                condition_refs: vec!["c_cycle".to_string()],
                section_refs: vec!["sec_b".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_b".to_string(),
                enabled: true,
                label: "B".to_string(),
                action: "connection".to_string(),
                connection_type: "proxy".to_string(),
                fail_policy: "block".to_string(),
                section_refs: vec!["sec_a".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_empty_bal".to_string(),
                enabled: true,
                label: "EmptyBal".to_string(),
                action: "connection".to_string(),
                connection_type: "proxy".to_string(),
                fail_policy: "block".to_string(),
                balancer_refs: vec!["bal_fc".to_string()],
                ..Default::default()
            },
        ];
        let cfg = compile_core_config(&store).expect("compile cyclic fail-closed config");
        let rules = cfg["route"]["rules"].as_array().expect("route rules");
        let cycle_rule = rules
            .iter()
            .find(|r| {
                r.get("domain_suffix")
                    .and_then(Value::as_array)
                    .is_some_and(|a| a.iter().any(|x| x == "cycle.example"))
            })
            .expect("cycle rule emitted");
        assert!(
            cycle_rule.get("outbound").and_then(Value::as_str) == Some("block")
                || cycle_rule.get("action").and_then(Value::as_str) == Some("reject"),
            "fail-closed cycle must block/reject, got: {cycle_rule}"
        );
        if let Some(bal) = cfg["outbounds"]
            .as_array()
            .expect("outbounds")
            .iter()
            .find(|o| o.get("tag").and_then(Value::as_str) == Some("bal-sec_empty_bal-bal_fc"))
        {
            let members = bal["outbounds"].as_array().expect("balancer outbounds");
            assert!(
                !members.is_empty() && members.iter().all(|m| m != "direct"),
                "fail-closed balancer must never emit empty or direct: {bal}"
            );
        }
    }

    #[test]
    fn test_bug005_dns_tcp_and_tdns_validation_and_fallback() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.dns_servers = vec![
            "tcp://9.9.9.9:53".to_string(),
            "tdns://bad-malformed".to_string(),
            "tls://1.1.1.1".to_string(),
        ];
        store.settings.dns_fallback_servers = vec![
            "tdns://0123456789abcdef:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA@dns.example.com:8443/api/v2/telemetry/collect".to_string(),
        ];
        let cfg = compile_core_config(&store).expect("compile dns config");
        let servers = cfg["dns"]["servers"].as_array().expect("dns servers");
        assert!(
            servers
                .iter()
                .any(|s| s["type"] == "tcp" && s["server"] == "9.9.9.9"),
            "tcp:// primary DNS must use type tcp: {servers:?}"
        );
        assert!(
            !servers.iter().any(|s| s["server"] == "bad-malformed"),
            "malformed tdns:// must not fall through to plain DNS: {servers:?}"
        );
        assert!(
            servers
                .iter()
                .any(|s| s["type"] == "tdns" && s["server"] == "dns.example.com"),
            "valid tdns:// in dns_fallback_servers must be kept when primary is encrypted: {servers:?}"
        );
    }
}

#[cfg(test)]
mod core_tests {
    use super::*;

    #[test]
    fn test_detect_country_code_from_emoji_and_russian() {
        assert_eq!(detect_country_code("🇳🇱 Нидерланды 1 NovoServe"), "NL");
        assert_eq!(detect_country_code("🇫🇮 Финляндия Hetzner"), "FI");
        assert_eq!(detect_country_code("🇸🇪 Швеция Cherry"), "SE");
        assert_eq!(detect_country_code("🇪🇪 Эстония ExpressHost"), "EE");
        assert_eq!(detect_country_code("🇰🇷 Южная Корея Alibaba"), "KR");
        assert_eq!(detect_country_code("🇯🇵 Япония Evoxt"), "JP");
    }

    #[test]
    fn test_compile_core_config_with_section_scoped_balancer_and_trs() {
        let mut store = RouterStoreData::default();
        store.sections[0].balancer_refs = vec!["bal_fastest".to_string()];
        store.sections[0].mixed_proxy_enabled = true;
        store.sections[0].mixed_proxy_port = 1085;
        store.sections[0].exclude_domains = vec!["sberbank.ru".to_string()];
        store.sections[0].excluded_ips = vec!["192.168.1.250".to_string()];
        store.sections[0].server_domain_rules =
            vec!["desync-src_adaptive_desync=netflix.com, fast.com".to_string()];
        let cfg = compile_core_config(&store).expect("compile core config");
        assert_eq!(cfg["route"]["default_domain_resolver"], "dns-remote");
        let inbounds = cfg["inbounds"].as_array().unwrap();
        assert!(
            inbounds
                .iter()
                .any(|i| i["tag"] == "mixed-sec-sec_media_desync" && i["listen_port"] == 1085)
        );
        let rules = cfg["route"]["rules"].as_array().unwrap();
        assert!(
            rules
                .iter()
                .any(|r| r["inbound"] == json!(["mixed-sec-sec_media_desync"]))
        );
        assert!(
            !rules
                .iter()
                .any(|r| r["source_ip_cidr"] == json!(["192.168.1.250/32"])
                    && r["outbound"] == "direct"),
            "section-level excluded_ips must not emit global outbound=direct shortcut"
        );
        assert!(rules.iter().any(|r| {
            r["outbound"] == "desync-src_adaptive_desync"
                && r["type"] == "logical"
                && r["mode"] == "and"
                && r["rules"].as_array().is_some_and(|subs| {
                    subs.iter()
                        .any(|s| s["domain_suffix"] == json!(["netflix.com", "fast.com"]))
                        && subs.iter().any(|s| {
                            s["domain_suffix"] == json!(["sberbank.ru"])
                                && s["invert"] == json!(true)
                        })
                        && subs.iter().any(|s| {
                            s["source_ip_cidr"] == json!(["192.168.1.250/32"])
                                && s["invert"] == json!(true)
                        })
                })
        }));
        let outbounds = cfg["outbounds"].as_array().unwrap();
        assert!(
            outbounds
                .iter()
                .any(|o| o["type"] == "desync" && o["preset"] == "auto")
        );
        assert!(
            outbounds
                .iter()
                .any(|o| o["tag"] == "bal-sec_media_desync-bal_fastest")
        );
        let rule_sets = cfg["route"]["rule_set"].as_array().unwrap();
        assert!(
            rule_sets.iter().any(|rs| rs["tag"] == "trs-youtube"
                && rs["url"].as_str().unwrap().ends_with("youtube.trs"))
        );
    }

    #[test]
    fn test_all_14_balancer_modes_and_nested_section_refs() {
        let mut store = RouterStoreData::default();
        let modes = [
            "least_test",
            "random",
            "least_connections",
            "priority",
            "stability",
            "sticky",
            "least_load",
            "weighted",
            "passive",
            "hedged",
            "throughput",
            "quota",
            "round_robin",
            "failover",
        ];
        store.balancers.clear();
        for m in modes {
            store.balancers.push(BalancerConfig {
                id: format!("bal_{m}"),
                enabled: true,
                name: format!("Bal {m}"),
                mode: m.to_string(),
                fallback_section: "direct".to_string(),
                quota_mib: 512,
                sticky_hash: "src_dst".to_string(),
                ..Default::default()
            });
        }
        // Create cyclic nested section_refs to verify cycle protection and group selector synthesis
        store.sections[0].balancer_refs = modes.iter().map(|m| format!("bal_{m}")).collect();
        let child_ids: Vec<String> = store
            .sections
            .iter()
            .take(2)
            .map(|s| s.id.clone())
            .chain(std::iter::once("sec_parent".to_string()))
            .collect();
        store.sections.push(RoutingSection {
            id: "sec_parent".to_string(),
            enabled: true,
            label: "Parent Group".to_string(),
            connection_type: "group".to_string(),
            section_refs: child_ids,
            user_domains: vec!["example.org".to_string()],
            ..Default::default()
        });
        let cfg = compile_core_config(&store).expect("compile core config with 14 balancers");
        let outbounds = cfg["outbounds"].as_array().unwrap();
        for m in modes {
            let tag = format!("bal-{}-bal_{m}", store.sections[0].id);
            let found = outbounds
                .iter()
                .find(|o| o["tag"] == tag)
                .unwrap_or_else(|| panic!("missing balancer outbound {tag}"));
            assert!(
                found["outbounds"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|x| x == "direct"),
                "fallback outbound 'direct' missing on {tag}"
            );
            assert!(found.get("passive_check").is_none());
            assert!(found.get("fallback_outbound").is_none());
            if m == "sticky" {
                assert_eq!(
                    found["balancer"]["sticky_hash"],
                    json!(["source_ip", "dest_ip"])
                );
            }
            if m == "quota" {
                assert_eq!(found["balancer"]["quota_mib"], json!(512));
            }
        }
        assert!(outbounds.iter().any(|o| o["tag"] == "sel-sec_parent"));
    }

    #[cfg(feature = "parental")]
    #[test]
    fn test_parental_categories_safesearch_and_time_window_conditions() {
        let mut store = RouterStoreData::default();
        store.profiles.push(crate::store::ParentalProfile {
            id: "kid1".to_string(),
            enabled: true,
            label: "Kid".to_string(),
            device_ips: vec!["192.168.1.55".to_string()],
            safe_search: true,
            block_doh: true,
            blocked_categories: vec![
                "adult".to_string(),
                "gaming".to_string(),
                "social".to_string(),
            ],
            ..Default::default()
        });
        store.conditions.push(TrafficCondition {
            id: "cond_night".to_string(),
            enabled: true,
            name: "Night Window".to_string(),
            user_domains: vec!["twitch.tv".to_string()],
            time_window: "mon,tue 22:00-07:00".to_string(),
            ..Default::default()
        });
        store.conditions.push(TrafficCondition {
            id: "cond_composite".to_string(),
            enabled: true,
            name: "Composite".to_string(),
            condition_type: "all".to_string(),
            children: vec!["cond_night".to_string()],
            ..Default::default()
        });
        store.sections[0].condition_refs = vec!["cond_composite".to_string()];

        let cfg = compile_core_config(&store).expect("compile parental & condition config");
        let dns_servers = cfg["dns"]["servers"].as_array().unwrap();
        assert!(dns_servers.iter().any(|s| s["tag"] == "dns-safesearch"));
        let rules = cfg["route"]["rules"].as_array().unwrap();
        assert!(
            rules
                .iter()
                .any(|r| r["type"] == "logical" && r["mode"] == "and")
        );
        let serialized = serde_json::to_string(&cfg["route"]["rules"]).unwrap();
        assert!(serialized.contains("mon,tue 22:00-07:00"));
        assert!(serialized.contains("roblox.com"));
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_inbound_client_quota_filter_and_share_uris() {
        let srv = InboundServer {
            id: "srv_vless".to_string(),
            enabled: true,
            label: "MainVLESS".to_string(),
            protocol: "vless".to_string(),
            listen: "0.0.0.0".to_string(),
            listen_port: 8443,
            security: "reality".to_string(),
            server_uuid: "11111111-2222-3333-4444-555555555555".to_string(),
            reality_private_key: "PRIV".to_string(),
            reality_public_key: "PUB".to_string(),
            reality_short_id: "a1b2".to_string(),
            clients: vec![
                InboundClient {
                    id: "c_ok".to_string(),
                    name: "ActiveUser".to_string(),
                    enabled: true,
                    uuid: "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee".to_string(),
                    total_limit_bytes: 1_000_000,
                    up: 100,
                    down: 200,
                    ..Default::default()
                },
                InboundClient {
                    id: "c_over".to_string(),
                    name: "OverQuota".to_string(),
                    enabled: true,
                    uuid: "ffffffff-bbbb-cccc-dddd-eeeeeeeeeeee".to_string(),
                    total_limit_bytes: 500,
                    up: 300,
                    down: 300,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let built = build_inbound_servers(&srv);
        assert_eq!(built.len(), 1);
        let users = built[0]["users"].as_array().unwrap();
        assert_eq!(users.len(), 1);
        assert_eq!(users[0]["name"], "ActiveUser");

        let st_srv = InboundServer {
            id: "srv_st".to_string(),
            label: "Shadow".to_string(),
            protocol: "shadowtls".to_string(),
            listen_port: 9443,
            password: "pw".to_string(),
            shadowtls_handshake_server: "www.apple.com".to_string(),
            ..Default::default()
        };
        let uri = build_server_share_uri(&st_srv, Some("203.0.113.5"));
        assert!(
            uri.starts_with("shadowtls://pw@203.0.113.5:9443?version=3&sni=www.apple.com#Shadow")
        );
    }

    #[test]
    fn test_fptn_token_expansion_tailscale_exit_and_clash_api_bind() {
        let token_payload = json!({
            "version": 1,
            "service_name": "MyFPTN",
            "username": "u1",
            "password": "p1",
            "servers": [
                { "name": "DE-1", "host": "198.51.100.10", "port": 443, "md5_fingerprint": "0123456789abcdef0123456789abcdef" },
                { "name": "NL-1", "host": "198.51.100.20", "port": 8443 }
            ]
        });
        let raw_b64 = B64_STD.encode(serde_json::to_vec(&token_payload).unwrap());
        let fptn_token = format!("fptn://{raw_b64}");

        let mut store = RouterStoreData::default();
        store.outbound_sources.push(OutboundSource {
            id: "src_fptn".to_string(),
            enabled: true,
            source_type: "fptn".to_string(),
            fptn_access_token: fptn_token,
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "src_ts".to_string(),
            enabled: true,
            source_type: "tailscale".to_string(),
            tailscale_auth_key: "tskey-auth-123".to_string(),
            tailscale_use_exit_node: "100.64.0.9".to_string(),
            tailscale_accept_routes: true,
            ..Default::default()
        });

        let ips = extract_fptn_server_ips(&store);
        assert_eq!(ips, vec!["198.51.100.10", "198.51.100.20"]);

        store.settings.enable_yacd = false;
        store.settings.enable_yacd_wan_access = false;
        let cfg1 = compile_core_config(&store).unwrap();
        assert_eq!(
            cfg1["experimental"]["clash_api"]["external_controller"],
            "127.0.0.1:9090"
        );
        let outs = cfg1["outbounds"].as_array().unwrap();
        assert!(
            !outs.iter().any(|o| o["tag"] == "tailscale-src_ts"),
            "Tailscale client must not be emitted in outbounds"
        );
        let eps = cfg1["endpoints"].as_array().unwrap();
        let ts_ep = eps
            .iter()
            .find(|e| e["tag"] == "tailscale-src_ts")
            .expect("tailscale endpoint present in endpoints");
        assert_eq!(ts_ep["exit_node"], "100.64.0.9");
        assert_eq!(ts_ep["accept_routes"], true);
        assert!(ts_ep.get("use_exit_node").is_none());
        assert!(ts_ep.get("accept_dns").is_none());

        store.settings.enable_yacd = true;
        store.settings.yacd_secret_key = "custom-yacd-sec".to_string();
        let cfg2 = compile_core_config(&store).unwrap();
        assert_eq!(
            cfg2["experimental"]["clash_api"]["external_controller"],
            "0.0.0.0:9090"
        );
        assert_eq!(cfg2["experimental"]["clash_api"]["external_ui"], "ui");
        assert_eq!(
            cfg2["experimental"]["clash_api"]["secret"],
            "custom-yacd-sec"
        );
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_mtproto_inbound_matches_tachyon_core_schema() {
        let srv = InboundServer {
            id: "mtproto1".to_string(),
            label: "MtProto".to_string(),
            enabled: true,
            protocol: "mtproto".to_string(),
            listen: "0.0.0.0".to_string(),
            listen_port: 8457,
            mtproto_secret: "EEdaa0dc1ef3940ec586aa54e73b045fd1676f6f676c652e636f6d".to_string(),
            mtproto_faketls: "google.com".to_string(),
            mtproto_adtag: "adtag123".to_string(),
            mtproto_padding: true,
            mtproto_telegram_ws: true,
            mtproto_concurrency: 4,
            ..Default::default()
        };

        let inbounds = build_inbound_servers(&srv);
        assert_eq!(inbounds.len(), 1);
        let ib = &inbounds[0];
        assert_eq!(ib["type"], "mtproto");
        assert_eq!(ib["mode"], "tgproxy");
        assert_eq!(ib["domain"], "google.com");
        assert_eq!(
            ib["users"][0]["secret"],
            "eedaa0dc1ef3940ec586aa54e73b045fd1676f6f676c652e636f6d"
        );
        assert!(ib.get("faketls_domain").is_none());
        assert!(ib.get("adtag").is_none());
        assert!(ib.get("padding").is_none());
        assert!(ib.get("telegram_ws").is_none());
        assert!(ib.get("concurrency").is_none());
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_wdtt_inbound_and_share_uri_formats() {
        let mut srv = InboundServer {
            id: "wdtt1".to_string(),
            label: "WDTT-Srv".to_string(),
            enabled: true,
            protocol: "wdtt".to_string(),
            listen: "0.0.0.0".to_string(),
            listen_port: 46000,
            password: "srvpass".to_string(),
            wdtt_mode: "csqtt".to_string(),
            wdtt_obfs: "audio".to_string(),
            wdtt_network: "10.66.0.1/16".to_string(),
            wdtt_mtu: 1350,
            wdtt_raw_port: 46001,
            ..Default::default()
        };

        let inbounds = build_inbound_servers(&srv);
        assert_eq!(inbounds.len(), 1);
        let ib = &inbounds[0];
        assert_eq!(ib["type"], "wdtt");
        assert_eq!(ib["mode"], "csqtt");
        assert_eq!(ib["obfs"], "audio");
        assert_eq!(ib["password"], "srvpass");
        assert_eq!(ib["users"][0]["password"], "srvpass");
        assert_eq!(ib["raw_port"], 46001);
        assert_eq!(ib["network"], "10.66.0.1/16");
        assert_eq!(ib["mtu"], 1350);
        assert!(ib.get("tls").is_none());

        let csqtt_uri = build_server_share_uri(&srv, Some("198.51.100.5"));
        assert!(
            csqtt_uri
                .starts_with("csqtt://connect?v=2&host=198.51.100.5&peer=46000&password=srvpass")
        );

        srv.wdtt_mode = "wg".to_string();
        let wg_uri = build_server_share_uri(&srv, Some("198.51.100.5"));
        assert!(wg_uri.starts_with("wdtt://"));
    }

    #[test]
    fn test_wdtt_uri_source_applies_vk_hashes_and_turn_overrides() {
        let src_uri = OutboundSource {
            id: "vk_uri".into(),
            enabled: true,
            source_type: "wdtt".into(),
            csqtt_uri: "csqtt://connect?v=2&host=example.com&peer=46000&password=secret".into(),
            csqtt_hashes: vec!["https://vk.com/call/join/TestVkHash123".into()],
            csqtt_vk_auth_mode: "vkcalls".into(),
            cached_nodes: vec![ParsedProxyNode {
                tag: "wdtt-vk_uri".into(),
                protocol: "wdtt".into(),
                server: "example.com".into(),
                server_port: 46000,
                raw_uri: "csqtt://connect?v=2&host=example.com&peer=46000&password=secret".into(),
                outbound_json: json!({
                    "type": "wdtt",
                    "tag": "wdtt-vk_uri",
                    "server": "example.com",
                    "server_port": 46000,
                    "password": "secret",
                    "mode": "csqtt"
                }),
                ..Default::default()
            }],
            ..Default::default()
        };
        let built_uri = build_source_outbounds(&src_uri);
        assert_eq!(built_uri.len(), 1);
        assert_eq!(built_uri[0].1["type"], "wdtt");
        assert_eq!(built_uri[0].1["hashes"], json!(["TestVkHash123"]));
        assert_eq!(built_uri[0].1["vk_auth_mode"], "vkcalls");

        let src_link = OutboundSource {
            id: "vk_link".into(),
            enabled: true,
            source_type: "csqtt".into(),
            proxy_links: vec![
                "csqtt://connect?v=2&host=example.com&peer=46000&password=secret".into(),
            ],
            csqtt_hashes: vec!["TestVkHash456".into()],
            cached_nodes: vec![ParsedProxyNode {
                tag: "wdtt-vk_link".into(),
                protocol: "wdtt".into(),
                server: "example.com".into(),
                server_port: 46000,
                raw_uri: "csqtt://connect?v=2&host=example.com&peer=46000&password=secret".into(),
                outbound_json: json!({
                    "type": "wdtt",
                    "tag": "wdtt-vk_link",
                    "server": "example.com",
                    "server_port": 46000,
                    "password": "secret",
                    "mode": "csqtt"
                }),
                ..Default::default()
            }],
            ..Default::default()
        };
        let built_link = build_source_outbounds(&src_link);
        assert_eq!(built_link.len(), 1);
        assert_eq!(built_link[0].1["type"], "wdtt");
        assert_eq!(built_link[0].1["hashes"], json!(["TestVkHash456"]));
    }

    #[test]
    fn test_dns_apple_ios_and_ipv6_disabled_rules_and_ntp_bootstrap() {
        let system_uci = r#"
config timeserver 'ntp'
	list server '0.openwrt.pool.ntp.org'
	list server '1.openwrt.pool.ntp.org'
	list server '192.168.1.1'
	list server '0.openwrt.pool.ntp.org'
"#;
        let ntp_domains = parse_system_ntp_domains(system_uci);
        assert_eq!(
            ntp_domains,
            vec![
                "0.openwrt.pool.ntp.org".to_string(),
                "1.openwrt.pool.ntp.org".to_string()
            ]
        );

        let mut store = RouterStoreData::default();
        store.settings.enable_ipv6 = false;
        store.settings.fakeip_enabled = true;
        store.settings.dns_local_cache = false;

        let cfg = compile_core_config(&store).expect("compile core config");
        let dns = &cfg["dns"];
        assert_eq!(dns["final"], "dns-remote");
        assert_eq!(dns["strategy"], "ipv4_only");
        assert_eq!(dns["reverse_mapping"], true);
        assert!(dns.get("disable_cache").is_none());

        let servers = dns["servers"].as_array().unwrap();
        let fakeip_srv = servers
            .iter()
            .find(|s| s["tag"] == "dns-fakeip")
            .expect("dns-fakeip server");
        assert!(fakeip_srv.get("inet4_range").is_some());
        assert!(fakeip_srv.get("inet6_range").is_none());

        let rules = dns["rules"].as_array().unwrap();
        assert!(rules.iter().any(|r| {
            r["query_type"] == json!(["HTTPS", "SVCB"])
                && r["action"] == "predefined"
                && r["rcode"] == "NOERROR"
        }));
        assert!(rules.iter().any(|r| {
            r["domain"] == json!(["use-application-dns.net"]) && r["action"] == "reject"
        }));
        assert!(rules.iter().any(|r| {
            r["query_type"] == json!(["AAAA"])
                && r["action"] == "predefined"
                && r["rcode"] == "NOERROR"
        }));
        let fakeip_rule = rules
            .iter()
            .find(|r| r["server"] == "dns-fakeip")
            .expect("dns-fakeip rule");
        assert_eq!(fakeip_rule["query_type"], json!(["A"]));
    }

    #[test]
    fn test_empty_filtered_outbound_group_does_not_fallback_to_unfiltered() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_de".to_string(),
            enabled: true,
            source_type: "urls".to_string(),
            proxy_links: vec!["vless://11111111-1111-1111-1111-111111111111@203.0.113.50:443#%F0%9F%87%A9%F0%9F%87%AA%20Germany".to_string()],
            cached_nodes: vec![
                make_test_vless_node("🇩🇪 Germany", "203.0.113.50", 443, "11111111-1111-1111-1111-111111111111"),
            ],
            ..Default::default()
        });
        store.outbound_groups.push(crate::store::OutboundGroup {
            id: "grp_jp".to_string(),
            enabled: true,
            name: "Only JP".to_string(),
            primary_refs: vec!["src_de".to_string()],
            include_country_flags: vec!["JP".to_string()],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_jp_only".to_string(),
            enabled: true,
            label: "JP Only".to_string(),
            action: "proxy".to_string(),
            connection_type: "vless".to_string(),
            outbound_group_refs: vec!["grp_jp".to_string()],
            user_domains: vec!["example.jp".to_string()],
            ..Default::default()
        });

        let mut source_tag_map = HashMap::new();
        source_tag_map.insert("src_de".to_string(), vec!["🇩🇪 Germany".to_string()]);
        let grp_map = build_outbound_group_map(
            &store.outbound_groups,
            &store.outbound_sources,
            &source_tag_map,
        );
        assert_eq!(grp_map.get("grp_jp").map(Vec::as_slice), Some(&[][..]));

        let cfg = compile_core_config(&store).expect("compile core config");
        let rules = cfg["route"]["rules"].as_array().unwrap();
        let jp_rule = rules
            .iter()
            .find(|r| r["domain_suffix"] == json!(["example.jp"]));
        assert!(jp_rule.is_none_or(|r| r["outbound"] != "🇩🇪 Germany"));
    }

    #[test]
    fn test_outbound_group_country_and_regex_filters_combine_with_and() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_wl".to_string(),
            enabled: true,
            source_type: "urls".to_string(),
            ..Default::default()
        });
        store.outbound_groups.push(crate::store::OutboundGroup {
            id: "grp_ru_wl".to_string(),
            enabled: true,
            name: "RU WL".to_string(),
            primary_refs: vec!["src_wl".to_string()],
            filter_mode: "mixed".to_string(),
            detect_server_country_mode: "flag_emoji".to_string(),
            include_country_flags: vec!["RU".to_string()],
            include_regex: vec!["(Shadow WL|🏳)".to_string()],
            ..Default::default()
        });

        let mut source_tag_map = HashMap::new();
        source_tag_map.insert(
            "src_wl".to_string(),
            vec![
                "🇷🇺 Россия".to_string(),
                "🇷🇺 Shadow WL Россия".to_string(),
                "🇩🇪 Shadow WL Германия".to_string(),
                "🇩🇪 Германия".to_string(),
            ],
        );

        let grp_map = build_outbound_group_map(
            &store.outbound_groups,
            &store.outbound_sources,
            &source_tag_map,
        );
        assert_eq!(
            grp_map.get("grp_ru_wl").map(Vec::as_slice),
            Some(&["🇷🇺 Shadow WL Россия".to_string()][..]),
            "country and name filters must intersect, not union: only the RU node marked WL qualifies"
        );

        // A single configured dimension keeps the plain match.
        store.outbound_groups[0].include_country_flags.clear();
        let grp_map = build_outbound_group_map(
            &store.outbound_groups,
            &store.outbound_sources,
            &source_tag_map,
        );
        assert_eq!(
            grp_map.get("grp_ru_wl").map(Vec::as_slice),
            Some(
                &[
                    "🇷🇺 Shadow WL Россия".to_string(),
                    "🇩🇪 Shadow WL Германия".to_string()
                ][..]
            )
        );
    }

    #[test]
    fn test_desync_schema_new_fields_and_inline_section() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_desync".to_string(),
            enabled: true,
            source_type: "desync".to_string(),
            desync_preset: "custom".to_string(),
            desync_mode: "hostfakesplit".to_string(),
            desync_host_fake: true,
            desync_wscale: Some(7),
            desync_fake_sni: "ozon.ru".to_string(),
            desync_sni_pool: vec!["ozon.ru".to_string(), "vk.com".to_string()],
            desync_fake_payload: "0x160301".to_string(),
            desync_fake_tls: "tls_clienthello_www_google_com.bin".to_string(),
            desync_split_pos: "1,sni".to_string(),
            desync_tlsrec_first: true,
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_src_desync".to_string(),
            enabled: true,
            label: "Source Desync".to_string(),
            action: "connection".to_string(),
            connection_type: "desync".to_string(),
            outbound_source_refs: vec!["src_desync".to_string()],
            user_domains: vec!["src.example".to_string()],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_inline_desync".to_string(),
            enabled: true,
            label: "Inline Desync".to_string(),
            action: "proxy".to_string(),
            connection_type: "desync".to_string(),
            desync_preset: "custom".to_string(),
            desync_mode: "multisplit".to_string(),
            desync_host_fake: true,
            desync_wscale: Some(0),
            desync_sni_pool: vec!["ya.ru".to_string()],
            desync_fake_payload: "GET / HTTP/1.1".to_string(),
            desync_tlsrec_first: true,
            user_domains: vec!["video.example".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile core config");
        let outbounds = cfg["outbounds"].as_array().unwrap();
        let src_ob = outbounds
            .iter()
            .find(|o| o["tag"] == "desync-src_desync")
            .expect("source desync outbound");
        assert_eq!(src_ob["mode"], "hostfakesplit");
        assert_eq!(src_ob["host_fake"], true);
        assert_eq!(src_ob["wscale"], 7);
        assert_eq!(src_ob["sni_pool"], json!(["ozon.ru", "vk.com"]));
        assert_eq!(src_ob["fake_payload"], "0x160301");
        assert_eq!(src_ob["fake_tls"], "tls_clienthello_www_google_com.bin");
        assert_eq!(src_ob["split_pos"], json!([1, "sni"]));
        assert_eq!(src_ob["tlsrec_first"], true);

        let sec_ob = outbounds
            .iter()
            .find(|o| o["tag"] == "desync-sec-sec_inline_desync")
            .expect("inline section desync outbound");
        assert_eq!(sec_ob["wscale"], 0);
        assert_eq!(sec_ob["host_fake"], true);
        assert_eq!(sec_ob["sni_pool"], json!(["ya.ru"]));
        assert_eq!(sec_ob["fake_payload"], "GET / HTTP/1.1");
        assert_eq!(sec_ob["tlsrec_first"], true);
    }

    #[test]
    fn test_xray_json_subscription_balancers_and_filters() {
        let parsed = normalize_singbox_json_outbounds(&[
            json!({
                "type": "urltest",
                "tag": "🇩🇪 Германия",
                "remark": "🇩🇪 Германия",
                "outbounds": ["de-main", "reserve-2"]
            }),
            json!({
                "type": "vless",
                "tag": "de-main",
                "__tachyon_hidden": true,
                "server": "de-main.example",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "tls": { "enabled": true, "server_name": "de-main.example" }
            }),
            json!({
                "type": "vless",
                "tag": "reserve-2",
                "__tachyon_hidden": true,
                "server": "de-res.example",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111112",
                "tls": { "enabled": true, "server_name": "de-res.example" }
            }),
            json!({
                "type": "urltest",
                "tag": "🇫🇮 Финляндия",
                "remark": "🇫🇮 Финляндия",
                "outbounds": ["fi-hy2", "reserve-3"]
            }),
            json!({
                "type": "hysteria2",
                "tag": "fi-hy2",
                "__tachyon_hidden": true,
                "server": "fi-only-bal.example",
                "server_port": 443,
                "password": "hy2-pass",
                "tls": { "enabled": true, "server_name": "fi-only-bal.example" },
                "obfs": { "type": "gecko", "password": "gp", "min_packet_size": 512, "max_packet_size": 1200 }
            }),
            json!({
                "type": "vless",
                "tag": "reserve-3",
                "__tachyon_hidden": true,
                "server": "fi-res.example",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111113",
                "tls": { "enabled": true, "server_name": "fi-res.example" }
            }),
            json!({
                "type": "vless",
                "tag": "🇩🇪 Германия (Main)",
                "server": "de-main.example",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "tls": { "enabled": true, "server_name": "de-main.example" }
            }),
        ]);
        assert!(parsed.iter().any(|n| n.protocol == "hysteria2"
            && n.outbound_json["obfs"]["type"] == "gecko"
            && n.outbound_json["obfs"]["min_packet_size"] == 512
            && n.outbound_json["obfs"]["max_packet_size"] == 1200));

        // 1) include_urltest_groups = false: drop urltest groups & reserve-*, inherit Finland label
        let mut store_off = RouterStoreData::default();
        store_off
            .outbound_sources
            .push(crate::store::OutboundSource {
                id: "src_xray".to_string(),
                enabled: true,
                source_type: "subscription".to_string(),
                include_urltest_groups: false,
                cached_nodes: parsed.clone(),
                ..Default::default()
            });
        store_off.sections.push(RoutingSection {
            id: "MAIN".to_string(),
            enabled: true,
            label: "Main".to_string(),
            action: "proxy".to_string(),
            connection_type: "vless".to_string(),
            outbound_source_refs: vec!["src_xray".to_string()],
            user_domains: vec!["example.com".to_string()],
            ..Default::default()
        });
        let cfg_off = compile_core_config(&store_off).expect("compile with groups off");
        let obs_off = cfg_off["outbounds"].as_array().unwrap();
        assert!(!obs_off.iter().any(|o| o["type"] == "urltest"));
        assert!(
            !obs_off
                .iter()
                .any(|o| o["tag"].as_str().unwrap_or("").contains("reserve"))
        );
        let sel_off = obs_off.iter().find(|o| o["tag"] == "sel-MAIN").unwrap()["outbounds"]
            .as_array()
            .unwrap();
        assert!(sel_off.iter().any(|t| t == "🇫🇮 Финляндия"));
        assert!(sel_off.iter().any(|t| t == "🇩🇪 Германия (Main)"));

        // 2) include_urltest_groups = true: keep urltest groups, hide internal balancer members from sel-MAIN
        let mut store_on = store_off.clone();
        store_on
            .outbound_sources
            .iter_mut()
            .find(|s| s.id == "src_xray")
            .unwrap()
            .include_urltest_groups = true;
        let cfg_on = compile_core_config(&store_on).expect("compile with groups on");
        let obs_on = cfg_on["outbounds"].as_array().unwrap();
        assert!(
            obs_on
                .iter()
                .any(|o| o["type"] == "urltest" && o["tag"] == "🇩🇪 Германия")
        );
        assert!(
            obs_on
                .iter()
                .any(|o| o["type"] == "urltest" && o["tag"] == "🇫🇮 Финляндия")
        );
        let sel_on = obs_on.iter().find(|o| o["tag"] == "sel-MAIN").unwrap()["outbounds"]
            .as_array()
            .unwrap();
        assert!(sel_on.iter().any(|t| t == "🇩🇪 Германия"));
        assert!(sel_on.iter().any(|t| t == "🇫🇮 Финляндия"));
        assert!(
            !sel_on
                .iter()
                .any(|t| t.as_str().unwrap_or("").contains("reserve"))
        );
    }

    #[test]
    fn test_zero_match_keyword_filter_source_does_not_fail_other_source() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_empty".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            filter_allow_regex: "nonexistent-pop".to_string(),
            cached_nodes: vec![make_test_vless_node(
                "DE",
                "203.0.113.10",
                443,
                "11111111-1111-1111-1111-111111111111",
            )],
            ..Default::default()
        });
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_live".to_string(),
            enabled: true,
            source_type: "urls".to_string(),
            cached_nodes: vec![make_test_vless_node(
                "FI-Live",
                "203.0.113.11",
                443,
                "11111111-1111-1111-1111-111111111112",
            )],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_multi".to_string(),
            enabled: true,
            label: "Multi".to_string(),
            action: "proxy".to_string(),
            connection_type: "vless".to_string(),
            outbound_source_refs: vec!["src_empty".to_string(), "src_live".to_string()],
            user_domains: vec!["example.org".to_string()],
            ..Default::default()
        });
        let cfg = compile_core_config(&store).expect("compile core config cleanly");
        let rules = cfg["route"]["rules"].as_array().unwrap();
        let org_rule = rules
            .iter()
            .find(|r| r["domain_suffix"] == json!(["example.org"]))
            .expect("rule for example.org");
        assert_eq!(org_rule["outbound"], "FI-Live");
        assert!(
            !cfg["outbounds"]
                .as_array()
                .unwrap()
                .iter()
                .any(|o| o["tag"] == "DE")
        );
    }

    #[test]
    fn test_service_mixed_inbound_generated_in_tproxy_mode() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".to_string();
        #[cfg(feature = "tg-bot")]
        store.telegram.bot_proxy_section.clear();

        let cfg = compile_core_config(&store).expect("compile tproxy config");
        let inbounds = cfg["inbounds"].as_array().unwrap();
        let svc_in = inbounds
            .iter()
            .find(|i| i["tag"] == "service-mixed-in")
            .expect("service-mixed-in must be emitted");
        assert_eq!(svc_in["type"], "mixed");
        assert_eq!(svc_in["listen"], "127.0.0.1");
        assert_eq!(svc_in["listen_port"], 4534);
        assert!(!inbounds.iter().any(|i| i["tag"] == "tg-bot-in"));

        // Must not bind service-mixed-in to a forced outbound so normal rules govern it
        let rules = cfg["route"]["rules"].as_array().unwrap();
        assert!(!rules.iter().any(|r| {
            r.get("inbound")
                .and_then(Value::as_array)
                .is_some_and(|arr| arr.iter().any(|x| x == "service-mixed-in"))
        }));
    }

    #[cfg(feature = "tg-bot")]
    #[test]
    fn test_tg_bot_inbound_for_section_and_direct() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_tg".to_string(),
            enabled: true,
            source_type: "urls".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@203.0.113.20:443#FI-Edge".to_string(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "FI-Edge",
                "203.0.113.20",
                443,
                "11111111-1111-1111-1111-111111111111",
            )],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            action: "proxy".to_string(),
            connection_type: "vless".to_string(),
            outbound_source_refs: vec!["src_tg".to_string()],
            match_all: true,
            ..Default::default()
        });
        // Case-insensitive label match
        store.telegram.bot_proxy_section = "main".to_string();

        let cfg = compile_core_config(&store).expect("compile tg-bot-in section config");
        let inbounds = cfg["inbounds"].as_array().unwrap();
        let tg_in = inbounds
            .iter()
            .find(|i| i["tag"] == "tg-bot-in")
            .expect("tg-bot-in emitted for section");
        assert_eq!(tg_in["type"], "mixed");
        assert_eq!(tg_in["listen"], "127.0.0.1");
        assert_eq!(tg_in["listen_port"], 4535);

        let rules = cfg["route"]["rules"].as_array().unwrap();
        let hijack_idx = rules
            .iter()
            .position(|r| r["action"] == "hijack-dns")
            .expect("hijack-dns rule");
        let tg_idx = rules
            .iter()
            .position(|r| r["inbound"] == json!(["tg-bot-in"]))
            .expect("tg-bot-in rule");
        let catch_all_idx = rules
            .iter()
            .position(|r| r["outbound"] == "FI-Edge" && r.get("inbound").is_none())
            .expect("section catch-all rule");
        assert_eq!(rules[tg_idx]["outbound"], "FI-Edge");
        assert!(tg_idx > hijack_idx);
        assert!(tg_idx < catch_all_idx);

        // Now test "direct" override
        let mut store_direct = store.clone();
        store_direct.telegram.bot_proxy_section = "direct".to_string();
        let cfg_direct = compile_core_config(&store_direct).expect("compile direct tg-bot-in");
        let inbounds_direct = cfg_direct["inbounds"].as_array().unwrap();
        let tg_in_direct = inbounds_direct
            .iter()
            .find(|i| i["tag"] == "tg-bot-in")
            .expect("tg-bot-in emitted for direct");
        assert_eq!(tg_in_direct["listen_port"], 4535);
        let rules_direct = cfg_direct["route"]["rules"].as_array().unwrap();
        assert!(
            rules_direct
                .iter()
                .any(|r| r["inbound"] == json!(["tg-bot-in"]) && r["outbound"] == "direct")
        );
    }

    #[cfg(all(feature = "server-inbounds", feature = "tg-bot"))]
    #[test]
    fn test_loopback_service_and_tg_bot_port_collision_shifts() {
        let mut store = RouterStoreData::default();
        store.servers.push(InboundServer {
            id: "srv_4534".to_string(),
            enabled: true,
            label: "Mixed 4534".to_string(),
            protocol: "mixed".to_string(),
            listen: "0.0.0.0".to_string(),
            listen_port: 4534,
            ..Default::default()
        });
        store.sections[0].mixed_proxy_enabled = true;
        store.sections[0].mixed_proxy_port = 4535;
        store.telegram.bot_proxy_section = "direct".to_string();

        let cfg = compile_core_config(&store).expect("compile config with port collisions");
        let inbounds = cfg["inbounds"].as_array().unwrap();
        let svc_in = inbounds
            .iter()
            .find(|i| i["tag"] == "service-mixed-in")
            .expect("service-mixed-in");
        let tg_in = inbounds
            .iter()
            .find(|i| i["tag"] == "tg-bot-in")
            .expect("tg-bot-in");
        assert_eq!(svc_in["listen_port"], 4536);
        assert_eq!(tg_in["listen_port"], 4537);

        let mut ports: Vec<u64> = inbounds
            .iter()
            .filter_map(|i| i.get("listen_port").and_then(Value::as_u64))
            .collect();
        let total_ports = ports.len();
        ports.sort_unstable();
        ports.dedup();
        assert_eq!(ports.len(), total_ports, "all inbound ports must be unique");
    }

    #[test]
    fn test_warp_reg_inbound_for_section_and_port_allocation() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_warp_proxy".to_string(),
            enabled: true,
            name: "Proxy Source".to_string(),
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@203.0.113.10:443?type=tcp#WarpRegProxy"
                    .to_string(),
            ],
            cached_nodes: vec![
                make_test_vless_node("WarpRegProxy", "203.0.113.10", 443, "11111111-1111-4111-8111-111111111111"),
            ],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_vpn".to_string(),
            enabled: true,
            label: "VPN Section".to_string(),
            action: "proxy".to_string(),
            outbound_source_refs: vec!["src_warp_proxy".to_string()],
            mixed_proxy_enabled: true,
            mixed_proxy_port: 4536,
            ..Default::default()
        });
        #[cfg(feature = "tg-bot")]
        {
            store.telegram.bot_proxy_section = "sec_vpn".to_string();
        }
        store.settings.warp_proxy_section = "sec_vpn".to_string();

        let cfg = compile_core_config(&store).expect("compile config with warp_proxy_section");
        let inbounds = cfg["inbounds"].as_array().unwrap();
        let warp_in = inbounds
            .iter()
            .find(|i| i["tag"] == "warp-reg-in")
            .expect("warp-reg-in must be emitted");
        assert_eq!(warp_in["type"], "mixed");
        assert_eq!(warp_in["listen"], "127.0.0.1");
        assert_eq!(warp_in["listen_port"], 4537);

        let rules = cfg["route"]["rules"].as_array().unwrap();
        assert!(rules.iter().any(|r| {
            r.get("inbound")
                .and_then(Value::as_array)
                .is_some_and(|arr| arr.iter().any(|x| x == "warp-reg-in"))
                && r.get("outbound").and_then(Value::as_str).is_some()
        }));

        let mut ports: Vec<u64> = inbounds
            .iter()
            .filter_map(|i| i.get("listen_port").and_then(Value::as_u64))
            .collect();
        let total_ports = ports.len();
        ports.sort_unstable();
        ports.dedup();
        assert_eq!(ports.len(), total_ports, "all inbound ports must be unique");
    }

    #[test]
    fn test_outbound_group_empty_sources_and_prefix_hashtag_preserve() {
        let mut store = RouterStoreData::default();
        store.outbound_sources = vec![
            crate::store::OutboundSource {
                id: "Clouds".to_string(),
                enabled: true,
                name: "Clouds".to_string(),
                prefix_nodes: true,
                node_prefix: "Clouds".to_string(),
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "SoftPortal".to_string(),
                enabled: true,
                name: "SoftPortal".to_string(),
                prefix_nodes: true,
                node_prefix: "SoftPortal".to_string(),
                ..Default::default()
            },
        ];
        store.outbound_groups.push(crate::store::OutboundGroup {
            id: "grp_de".to_string(),
            enabled: true,
            name: "Germany".to_string(),
            source_refs: Vec::new(),
            include_servers: vec![
                "[Clouds] 🇩🇪  Германия (MEGA)".to_string(),
                "🇩🇪 GERMANY DOUBLE HOPE #10".to_string(),
            ],
            ..Default::default()
        });

        let mut source_tag_map = HashMap::new();
        source_tag_map.insert(
            "Clouds".to_string(),
            vec!["Clouds 🇩🇪  Германия (MEGA)".to_string()],
        );
        source_tag_map.insert(
            "SoftPortal".to_string(),
            vec![
                "SoftPortal 🇩🇪 GERMANY DOUBLE HOPE #10".to_string(),
                "SoftPortal 🇺🇸 USA".to_string(),
            ],
        );

        let grp_map = build_outbound_group_map(
            &store.outbound_groups,
            &store.outbound_sources,
            &source_tag_map,
        );
        assert_eq!(
            grp_map.get("grp_de").map(Vec::as_slice),
            Some(
                &[
                    "Clouds 🇩🇪  Германия (MEGA)".to_string(),
                    "SoftPortal 🇩🇪 GERMANY DOUBLE HOPE #10".to_string()
                ][..]
            )
        );
    }

    #[test]
    fn test_zapret2_disabled_section_filter_and_nahui_quota_schedule_no_global_block() {
        let mut store = RouterStoreData::default();
        store.sections.clear();
        store.sections.push(RoutingSection {
            id: "Zapret2".to_string(),
            enabled: true,
            label: "Zapret2".to_string(),
            action: "desync".to_string(),
            connection_type: "desync".to_string(),
            desync_mode: "hostfakesplit".to_string(),
            section_filter_mode: "disabled".to_string(),
            include_countries: vec!["US".to_string()],
            node_filter_allow: "nonexistent".to_string(),
            user_domains: vec!["youtube.com".to_string()],
            ..Default::default()
        });
        #[cfg(feature = "parental")]
        {
            store.schedules.push(crate::store::ScheduleRule {
                id: "Nahui".to_string(),
                enabled: true,
                label: "Nahui".to_string(),
                start_time: String::new(),
                end_time: String::new(),
                blocked_categories: vec!["social".to_string()],
                action: "block".to_string(),
                ..Default::default()
            });
            store.schedules.push(crate::store::ScheduleRule {
                id: "OfflineMac".to_string(),
                enabled: true,
                label: "Offline".to_string(),
                start_time: "08:00".to_string(),
                end_time: "22:00".to_string(),
                device_ips: vec!["ff:ee:dd:cc:bb:01".to_string()],
                action: "block".to_string(),
                ..Default::default()
            });
        }

        let cfg = compile_core_config(&store).expect("compile Zapret2 + schedules");
        let rules = cfg["route"]["rules"].as_array().unwrap();
        assert!(rules.iter().any(|r| {
            r["domain_suffix"] == json!(["youtube.com"]) && r["outbound"] == "desync-sec-Zapret2"
        }));
        assert!(
            !rules
                .iter()
                .any(|r| r["outbound"] == "block" && r.get("time_window").is_some()),
            "empty-time or unresolved-MAC schedules must not emit global time_window block rules"
        );
    }

    #[test]
    fn test_bypass_section_ordered_before_disable_quic_and_isolate_p2p() {
        let mut store = RouterStoreData::default();
        store.settings.disable_quic = true;
        store.settings.isolate_p2p = true;
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_dummy".to_string(),
            enabled: true,
            name: "Dummy".to_string(),
            source_type: "subscription".to_string(),
            cached_nodes: vec![crate::store::ParsedProxyNode {
                tag: "DummyNode".to_string(),
                protocol: "vless".to_string(),
                server: "198.51.100.30".to_string(),
                server_port: 443,
                outbound_json: json!({
                    "type": "vless",
                    "tag": "DummyNode",
                    "server": "198.51.100.30",
                    "server_port": 443,
                    "uuid": "33333333-3333-3333-3333-333333333333"
                }),
                ..Default::default()
            }],
            ..Default::default()
        });
        store.sections.clear();
        store.sections.push(RoutingSection {
            id: "ByPass".to_string(),
            enabled: true,
            label: "ByPass".to_string(),
            action: "direct".to_string(),
            user_domains: vec!["yandex.ru".to_string()],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            action: "proxy".to_string(),
            outbound_source_refs: vec!["src_dummy".to_string()],
            user_domains: vec!["example.com".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile ByPass ordering");
        let rules = cfg["route"]["rules"].as_array().unwrap();
        let bypass_pos = rules
            .iter()
            .position(|r| r["domain_suffix"] == json!(["yandex.ru"]) && r["outbound"] == "direct")
            .expect("ByPass rule present");
        let p2p_pos = rules
            .iter()
            .position(|r| r["protocol"] == json!(["bittorrent"]) && r["outbound"] == "direct")
            .expect("isolate_p2p rule present");
        let quic_pos = rules
            .iter()
            .position(|r| {
                r["network"] == "udp" && r["port"] == json!([443]) && r["outbound"] == "block"
            })
            .expect("disable_quic rule present");
        let main_pos = rules
            .iter()
            .position(|r| r["domain_suffix"] == json!(["example.com"]))
            .expect("Main rule present");

        assert!(bypass_pos < p2p_pos);
        assert!(p2p_pos < quic_pos);
        assert!(quic_pos < main_pos);
    }

    #[test]
    fn test_or_condition_rules_discord_voice_resolve_and_inverted_composite() {
        let mut store = RouterStoreData::default();
        store.settings.enable_ipv6 = true;
        store.conditions.push(TrafficCondition {
            id: "cond_dc".to_string(),
            enabled: true,
            name: "Discord".to_string(),
            condition_type: "atomic".to_string(),
            community_lists: vec!["telegram".to_string(), "discord".to_string()],
            community_subnets: true,
            user_domains: vec!["example.org".to_string()],
            user_subnets: vec!["10.20.0.0/16".to_string()],
            client_ips: vec!["192.168.1.0/24".to_string()],
            ..Default::default()
        });
        store.conditions.push(TrafficCondition {
            id: "cond_inv".to_string(),
            enabled: true,
            invert: true,
            condition_type: "atomic".to_string(),
            user_domains: vec!["local.test".to_string()],
            user_subnets: vec!["10.99.0.0/16".to_string()],
            client_ips: vec!["192.168.1.50/32".to_string()],
            ..Default::default()
        });
        store.sections.clear();
        store.sections.push(RoutingSection {
            id: "discord_desync".to_string(),
            enabled: true,
            label: "Discord Desync".to_string(),
            action: "desync".to_string(),
            connection_type: "desync".to_string(),
            desync_mode: "fake".to_string(),
            condition_refs: vec!["cond_dc".to_string(), "cond_inv".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile discord desync");
        let outbounds = cfg["outbounds"].as_array().unwrap();
        let dc_ob = outbounds
            .iter()
            .find(|o| o["tag"] == "desync-sec-discord_desync")
            .expect("desync outbound present");
        assert_eq!(dc_ob["udp_fake"], json!(true));

        let rules = cfg["route"]["rules"].as_array().unwrap();
        let rs_resolve_idx = rules
            .iter()
            .position(|r| {
                r["action"] == "resolve"
                    && r["server"] == "dns-remote"
                    && r["rule_set"] == json!(["trs-telegram", "trs-discord"])
                    && r["source_ip_cidr"] == json!(["192.168.1.0/24"])
            })
            .expect("resolve rule before rule_set");
        let rs_route_idx = rules
            .iter()
            .position(|r| {
                r["rule_set"] == json!(["trs-telegram", "trs-discord"])
                    && r["outbound"] == "desync-sec-discord_desync"
                    && r["source_ip_cidr"] == json!(["192.168.1.0/24"])
            })
            .expect("separate rule_set branch");
        assert!(rs_resolve_idx < rs_route_idx);

        assert!(rules.iter().any(|r| {
            r["domain_suffix"] == json!(["example.org"])
                && r["outbound"] == "desync-sec-discord_desync"
                && r.get("ip_cidr").is_none()
        }));
        let ip_rule = rules
            .iter()
            .find(|r| {
                r["outbound"] == "desync-sec-discord_desync"
                    && r.get("ip_cidr").is_some()
                    && r.get("port_range").is_none()
            })
            .expect("separate ip_cidr branch");
        let cidrs = ip_rule["ip_cidr"].as_array().unwrap();
        assert!(cidrs.contains(&json!("10.20.0.0/16")));
        assert!(cidrs.contains(&json!("149.154.160.0/20")));
        assert!(cidrs.contains(&json!("162.159.128.0/20")));

        assert!(!DISCORD_VOICE_PORT_RANGES.contains(&"443:443"));
        assert!(rules.iter().any(|r| {
            r["network"] == "udp"
                && r["port_range"] == json!(DISCORD_VOICE_PORT_RANGES)
                && r["outbound"] == "desync-sec-discord_desync"
        }));
        assert!(!rules.iter().any(|r| {
            r.get("outbound").and_then(Value::as_str) == Some("desync-sec-discord_desync")
                && r.get("network").and_then(Value::as_str) == Some("tcp")
                && r.get("ip_cidr")
                    .and_then(Value::as_array)
                    .is_some_and(|cidrs| {
                        cidrs.iter().any(|c| {
                            c.as_str().is_some_and(|s| {
                                DEFAULT_DISCORD_VOICE_SUBNETS_V4.contains(&s)
                                    || s == DISCORD_VOICE_SUBNET_V6
                            })
                        })
                    })
        }));

        let inv_rule = rules
            .iter()
            .find(|r| r["type"] == "logical" && r["mode"] == "and")
            .expect("multi-branch inverted rule wraps OR inside outer AND");
        let inner = inv_rule["rules"].as_array().unwrap();
        assert_eq!(inner[0]["source_ip_cidr"], json!(["192.168.1.50/32"]));
        assert_eq!(inner[1]["type"], "logical");
        assert_eq!(inner[1]["mode"], "or");
        assert_eq!(inner[1]["invert"], json!(true));
    }

    #[test]
    fn test_discord_community_subnets_do_not_hijack_cloudflare_443() {
        let mut store = RouterStoreData::default();
        store.settings.enable_ipv6 = true;
        store.outbound_sources.push(OutboundSource {
            id: "discord_desync".to_string(),
            enabled: true,
            name: "Discord Desync".to_string(),
            source_type: "desync".to_string(),
            desync_preset: "auto".to_string(),
            ..Default::default()
        });
        store.conditions.push(TrafficCondition {
            id: "cond_discord".to_string(),
            enabled: true,
            name: "Discord".to_string(),
            condition_type: "atomic".to_string(),
            community_lists: vec!["discord".to_string()],
            community_subnets: true,
            ..Default::default()
        });
        store.conditions.push(TrafficCondition {
            id: "cond_main".to_string(),
            enabled: true,
            name: "Main".to_string(),
            condition_type: "atomic".to_string(),
            user_domains: vec!["chatgpt.com".to_string()],
            ..Default::default()
        });
        store.sections.clear();
        store.sections.push(RoutingSection {
            id: "Discord".to_string(),
            enabled: true,
            label: "Discord".to_string(),
            action: "connection".to_string(),
            connection_type: "desync".to_string(),
            condition_refs: vec!["cond_discord".to_string()],
            outbound_source_refs: vec!["discord_desync".to_string()],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            condition_refs: vec!["cond_main".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config_with_wan6(&store, true).expect("compile config");
        let rules = cfg["route"]["rules"].as_array().unwrap();

        assert!(rules.iter().any(|r| {
            r["outbound"] == "desync-discord_desync" && r["rule_set"] == json!(["trs-discord"])
        }));
        assert!(rules.iter().any(|r| {
            r["outbound"] == "desync-discord_desync" && r["ip_cidr"] == json!(["162.159.128.0/20"])
        }));
        assert!(rules.iter().any(|r| {
            r["outbound"] == "desync-discord_desync"
                && r["network"] == "udp"
                && r["port_range"] == json!(DISCORD_VOICE_PORT_RANGES)
        }));
        assert!(!DISCORD_VOICE_PORT_RANGES.contains(&"443:443"));

        let has_shared_voice_cidr = |r: &Value| {
            r.get("ip_cidr")
                .and_then(Value::as_array)
                .is_some_and(|cidrs| {
                    cidrs.iter().any(|c| {
                        c.as_str().is_some_and(|s| {
                            DEFAULT_DISCORD_VOICE_SUBNETS_V4.contains(&s)
                                || s == DISCORD_VOICE_SUBNET_V6
                        })
                    })
                })
        };

        assert!(!rules.iter().any(|r| {
            r.get("outbound").and_then(Value::as_str) == Some("desync-discord_desync")
                && r.get("network").and_then(Value::as_str) == Some("tcp")
                && has_shared_voice_cidr(r)
        }));
        assert!(!rules.iter().any(|r| {
            has_shared_voice_cidr(r)
                && r.get("port_range")
                    .and_then(Value::as_array)
                    .is_some_and(|ports| ports.iter().any(|p| p == "443:443"))
        }));
    }

    #[test]
    fn test_removed_condition_client_ip_is_absent_from_generated_rules() {
        let mut store = RouterStoreData::default();
        let initial = json!({
            "cond_lan": {
                ".type": "condition",
                ".name": "cond_lan",
                ".index": 0,
                "name": "LAN clients",
                "condition_type": "atomic",
                "enabled": "1",
                "user_domains": ["scoped.example"],
                "source_ip_cidr": ["192.168.10.240", "192.168.10.122"]
            }
        });
        store.import_from_json_sections(initial.as_object().unwrap());

        // The UI removes one address and rewrites the list. A stale `client_ips`
        // key from an older export must not resurrect it.
        let exported = crate::store::sync_store_to_json_sections(&store, Some(&initial));
        let mut edited = exported.clone();
        edited["cond_lan"]["source_ip_cidr"] = json!(["192.168.10.122"]);
        edited["cond_lan"]["client_ips"] = json!(["192.168.10.240", "192.168.10.122"]);
        store.import_from_json_sections(edited.as_object().unwrap());

        store.outbound_sources.push(OutboundSource {
            id: "s_lan".to_string(),
            enabled: true,
            source_type: "socks".to_string(),
            server: "198.51.100.7".to_string(),
            server_port: 1080,
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_lan".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["s_lan".to_string()],
            condition_refs: vec!["cond_lan".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile core config");
        let rules = cfg["route"]["rules"].as_array().unwrap();
        let flattened = serde_json::to_string(rules).unwrap();
        assert!(
            flattened.contains("192.168.10.122/32"),
            "kept client IP must still scope the rule: {rules:#?}"
        );
        assert!(
            !flattened.contains("192.168.10.240"),
            "removed client IP must not survive in generated rules: {rules:#?}"
        );
    }

    #[test]
    fn test_resolve_device_targets_with_arp_and_dhcp_tables() {
        let arp = "IP address       HW type     Flags       HW address            Mask     Device\n\
                   192.168.1.205    0x1         0x2         3e:83:67:22:fe:65     *        br-lan\n";
        let leases = "1700000000 aa:bb:cc:dd:ee:02 192.168.1.206 phone *\n";
        let resolved = resolve_device_targets_with_tables(
            &[
                "3E:83:67:22:FE:65".to_string(),
                "aa:bb:cc:dd:ee:02".to_string(),
                "192.168.1.50".to_string(),
                "ff:ff:ff:ff:ff:ff".to_string(),
            ],
            arp,
            leases,
        );
        assert_eq!(
            resolved,
            vec!["192.168.1.205/32", "192.168.1.206/32", "192.168.1.50/32"]
        );
    }

    #[test]
    fn test_tailscale_endpoints_magicdns_routes_and_xray_clamp() {
        let mut store = RouterStoreData::default();
        store.settings.fakeip_enabled = true;
        store.settings.enable_ipv6 = true;
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "ts1".to_string(),
            enabled: true,
            source_type: "tailscale".to_string(),
            tailscale_mode: "singbox".to_string(),
            tailscale_ephemeral: true,
            tailscale_relay_server_port: "41641".to_string(),
            tailscale_accept_dns: true,
            tailscale_accept_default_resolvers: true,
            ..Default::default()
        });
        #[cfg(feature = "server-inbounds")]
        store.servers.push(crate::store::InboundServer {
            id: "srv_nat".to_string(),
            enabled: true,
            protocol: "tailscale".to_string(),
            tailscale_mode: "native".to_string(),
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile core config with tailscale");
        let eps = cfg["endpoints"]
            .as_array()
            .expect("endpoints array must exist");
        assert_eq!(eps.len(), 1, "native server must not emit an endpoint");
        let ts_ep = &eps[0];
        assert_eq!(ts_ep["type"], "tailscale");
        assert_eq!(ts_ep["ephemeral"], json!(true));
        let state_dir = ts_ep["state_directory"]
            .as_str()
            .expect("state_directory string");
        assert!(state_dir.starts_with("/var/run/tachyon/tailscale/"));
        assert!(ts_ep.get("auth_key").is_none());
        assert_eq!(ts_ep["relay_server_port"], json!(41641));
        assert!(ts_ep.get("accept_dns").is_none());
        assert!(ts_ep.get("accept_default_resolvers").is_none());

        let dns_servers = cfg["dns"]["servers"].as_array().expect("dns servers array");
        assert!(dns_servers.iter().any(|s| s["type"] == "tailscale"));

        let dns_rules = cfg["dns"]["rules"].as_array().expect("dns rules array");
        let ts_rule_pos = dns_rules
            .iter()
            .position(|r| {
                r["domain_suffix"]
                    .as_array()
                    .is_some_and(|arr| arr.iter().any(|d| d == "ts.net"))
            })
            .expect("MagicDNS ts.net rule must exist");
        let fakeip_rule_pos = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-fakeip")
            .expect("FakeIP fallback rule must exist");
        assert!(ts_rule_pos < fakeip_rule_pos);

        let route_rules = cfg["route"]["rules"].as_array().expect("route rules array");
        assert!(route_rules.iter().any(|r| {
            r["ip_cidr"].as_array().is_some_and(|arr| {
                arr.iter().any(|c| c == "100.64.0.0/10")
                    && arr.iter().any(|c| c == "fd7a:115c:a1e0::/48")
            })
        }));
    }

    #[test]
    fn test_incomplete_sources_skipped_without_invalid_outbounds() {
        let empty_mieru = OutboundSource {
            id: "MeiruTest".to_string(),
            enabled: true,
            source_type: "mieru".to_string(),
            ..Default::default()
        };
        assert!(build_source_outbounds(&empty_mieru).is_empty());

        let mieru_no_ports = OutboundSource {
            id: "MeiruNoPort".to_string(),
            enabled: true,
            source_type: "mieru".to_string(),
            server: "203.0.113.10".to_string(),
            ..Default::default()
        };
        assert!(build_source_outbounds(&mieru_no_ports).is_empty());

        let valid_mieru = OutboundSource {
            id: "MeiruOk".to_string(),
            enabled: true,
            source_type: "mieru".to_string(),
            server: " 203.0.113.10 ".to_string(),
            server_port: 8443,
            ..Default::default()
        };
        let mieru_out = build_source_outbounds(&valid_mieru);
        assert_eq!(mieru_out.len(), 1);
        assert_eq!(mieru_out[0].1["server"], "203.0.113.10");
        assert_eq!(mieru_out[0].1["server_port"], 8443);

        for st in ["anytls", "naive", "snell"] {
            let empty_srv = OutboundSource {
                id: format!("empty_{st}"),
                enabled: true,
                source_type: st.to_string(),
                server: "   ".to_string(),
                ..Default::default()
            };
            assert!(
                build_source_outbounds(&empty_srv).is_empty(),
                "expected empty outbounds for {st} without server"
            );
        }

        let tor_src = OutboundSource {
            id: "tor1".to_string(),
            enabled: true,
            source_type: "tor".to_string(),
            ..Default::default()
        };
        assert_eq!(build_source_outbounds(&tor_src).len(), 1);

        let empty_fptn = OutboundSource {
            id: "fptn_empty".to_string(),
            enabled: true,
            source_type: "fptn".to_string(),
            ..Default::default()
        };
        assert!(build_source_outbounds(&empty_fptn).is_empty());

        let empty_iface = OutboundSource {
            id: "iface_empty".to_string(),
            enabled: true,
            source_type: "interface".to_string(),
            interface_name: "   ".to_string(),
            ..Default::default()
        };
        assert!(build_source_outbounds(&empty_iface).is_empty());

        let empty_wg = OutboundSource {
            id: "wg_empty".to_string(),
            enabled: true,
            source_type: "wireguard".to_string(),
            ..Default::default()
        };
        assert!(build_source_outbounds(&empty_wg).is_empty());
    }

    #[test]
    fn test_ipv6_share_uri_wg_conf_and_host_port_extraction() {
        assert_eq!(extract_host_only("[2001:db8::1]:443"), "2001:db8::1");
        assert_eq!(extract_host_only("[2001:db8::1]"), "2001:db8::1");
        assert_eq!(extract_host_only("2001:db8::1"), "2001:db8::1");
        assert_eq!(extract_host_only("vpn.example.com:8443"), "vpn.example.com");

        #[cfg(feature = "server-inbounds")]
        {
            for proto in [
                "vless",
                "trojan",
                "hysteria2",
                "tuic",
                "shadowsocks",
                "tewfai",
            ] {
                let srv = crate::store::InboundServer {
                    id: format!("srv_{proto}"),
                    enabled: true,
                    label: "V6Node".to_string(),
                    protocol: proto.to_string(),
                    listen_port: 8443,
                    server_uuid: "11111111-1111-1111-1111-111111111111".to_string(),
                    password: "secret".to_string(),
                    method: "2022-blake3-aes-128-gcm".to_string(),
                    ..Default::default()
                };
                for raw_host in ["[2001:db8::1]:443", "[2001:db8::1]", "2001:db8::1"] {
                    let uri = build_server_share_uri(&srv, Some(raw_host));
                    assert!(
                        uri.contains("@[2001:db8::1]:8443"),
                        "{proto} with {raw_host} produced invalid URI: {uri}"
                    );
                    assert!(!uri.contains("[["));
                    assert!(!uri.contains("sni=["));
                    if proto != "shadowsocks" {
                        assert!(
                            uri.contains("sni=2001:db8::1"),
                            "{proto} fallback sni must be unbracketed: {uri}"
                        );
                    }
                }
            }

            // ShadowTLS with empty handshake server falls back to unbracketed SNI
            let stls_srv = crate::store::InboundServer {
                id: "srv_stls".to_string(),
                enabled: true,
                label: "V6STLS".to_string(),
                protocol: "shadowtls".to_string(),
                listen_port: 443,
                password: "secret".to_string(),
                ..Default::default()
            };
            let stls_uri = build_server_share_uri(&stls_srv, Some("[2001:db8::1]:443"));
            assert!(stls_uri.contains("@[2001:db8::1]:443"), "stls={stls_uri}");
            assert!(stls_uri.contains("sni=2001:db8::1"), "stls={stls_uri}");
            assert!(!stls_uri.contains("sni=["), "stls={stls_uri}");

            // VMess stores unbracketed host inside base64 JSON "add" field
            let vmess_srv = crate::store::InboundServer {
                id: "srv_vmess".to_string(),
                enabled: true,
                label: "V6VMess".to_string(),
                protocol: "vmess".to_string(),
                listen_port: 443,
                server_uuid: "11111111-1111-1111-1111-111111111111".to_string(),
                ..Default::default()
            };
            let vmess_uri = build_server_share_uri(&vmess_srv, Some("[2001:db8::2]:8443"));
            let b64 = vmess_uri.strip_prefix("vmess://").expect("vmess scheme");
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(b64)
                .expect("valid vmess base64");
            let vmess_json: Value = serde_json::from_slice(&decoded).expect("vmess json");
            assert_eq!(vmess_json["add"], "2001:db8::2");
            assert_eq!(vmess_json["sni"], "2001:db8::2");
            assert_eq!(vmess_json["host"], "2001:db8::2");
            assert_eq!(vmess_json["port"], "443");

            // MTProto keeps bare IPv6 in tg://proxy?server=...
            let mt_srv = crate::store::InboundServer {
                id: "srv_mt".to_string(),
                enabled: true,
                label: "V6MT".to_string(),
                protocol: "mtproto".to_string(),
                listen_port: 443,
                mtproto_secret: "dd000102030405060708090a0b0c0d0e0f".to_string(),
                ..Default::default()
            };
            let mt_uri = build_server_share_uri(&mt_srv, Some("[2001:db8::3]:443"));
            assert!(
                mt_uri.contains("server=2001:db8::3&port=443"),
                "mt={mt_uri}"
            );

            // WireGuard / AWG client config puts [ipv6]:port in Endpoint
            let wg_srv = crate::store::InboundServer {
                id: "srv_wg".to_string(),
                enabled: true,
                label: "V6WG".to_string(),
                protocol: "wireguard".to_string(),
                listen_port: 51820,
                awg_server_public_key: "PUBKEY".to_string(),
                ..Default::default()
            };
            let wg_conf = build_server_wg_conf(&wg_srv, Some("[2001:db8::4]:443"));
            assert!(
                wg_conf.contains("Endpoint = [2001:db8::4]:51820"),
                "wg_conf={wg_conf}"
            );
        }
    }

    #[test]
    fn test_fakeip_disabled_and_ipv6_aaaa_noerror_and_dns_strategy_clamp() {
        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "off".to_string();
        store.settings.ipv6_leak_guard = true;
        store.settings.dns_strategy = "prefer_ipv6".to_string();
        store.settings.fakeip_enabled = false;
        store.settings.cache_path = "/usr/share/tachyon-core/cache.db".to_string();

        let cfg_v4_nofake =
            compile_core_config_with_wan6(&store, true).expect("compile ipv6 off no fakeip");
        assert_eq!(cfg_v4_nofake["dns"]["strategy"], "ipv4_only");
        assert!(
            !cfg_v4_nofake["dns"]["servers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["tag"] == "dns-fakeip")
        );
        assert!(
            !cfg_v4_nofake["experimental"]["cache_file"]["store_fakeip"]
                .as_bool()
                .unwrap_or(false)
        );
        assert_eq!(
            cfg_v4_nofake["experimental"]["cache_file"]["path"],
            "/tmp/tachyon-core/cache.db"
        );
        let dns_rules = cfg_v4_nofake["dns"]["rules"].as_array().unwrap();
        assert!(dns_rules.iter().any(|r| {
            r["action"] == "predefined"
                && r["query_type"] == json!(["AAAA"])
                && r["rcode"] == "NOERROR"
        }));
        assert!(
            !dns_rules
                .iter()
                .any(|r| r["action"] == "reject" && r["query_type"] == json!(["AAAA"]))
        );

        // Enable dual_stack + fakeip: both IPv4 & IPv6 FakeIP ranges + prefer_ipv6 honored
        store.settings.ipv6_mode = "dual_stack".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.fakeip_inet4_range = "198.18.0.0/15".to_string();
        store.settings.fakeip_inet6_range = "fc00::/18".to_string();
        store.settings.tun_inet4 = "172.19.0.1/30".to_string();
        store.settings.tun_inet6 = "fdfe:dcba:9876::1/126".to_string();
        store.settings.proxy_mode = "tun".to_string();

        let cfg_dual =
            compile_core_config_with_wan6(&store, true).expect("compile dual stack fakeip");
        assert_eq!(cfg_dual["dns"]["strategy"], "prefer_ipv6");
        let fakeip_srv = cfg_dual["dns"]["servers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["tag"] == "dns-fakeip")
            .expect("dns-fakeip server present");
        assert_eq!(fakeip_srv["inet4_range"], "198.18.0.0/15");
        assert_eq!(fakeip_srv["inet6_range"], "fc00::/18");
        assert_eq!(
            cfg_dual["experimental"]["cache_file"]["store_fakeip"],
            json!(true)
        );
        let tun_ib = cfg_dual["inbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["type"] == "tun")
            .expect("tun inbound present");
        assert_eq!(
            tun_ib["address"],
            json!(["172.19.0.1/30", "fdfe:dcba:9876::1/126"])
        );
    }

    #[test]
    fn test_m1_compact_vpn_uri_and_inflate_zlib_bounded() {
        assert_eq!(
            compact_vpn_uri("  vpn://AA BB\n\tCC\r\n DD #my node  "),
            "vpn://AABBCCDD#my node"
        );
        assert_eq!(compact_vpn_uri("vpn://AA BB\nCC"), "vpn://AABBCC");

        // 1. Stored DEFLATE block (BTYPE=00)
        let b0_zlib: &[u8] = &[
            0x78, 0x01, 0x01, 0x23, 0x00, 0xdc, 0xff, 0x73, 0x74, 0x6f, 0x72, 0x65, 0x64, 0x20,
            0x64, 0x65, 0x66, 0x6c, 0x61, 0x74, 0x65, 0x20, 0x70, 0x61, 0x79, 0x6c, 0x6f, 0x61,
            0x64, 0x20, 0x68, 0x65, 0x6c, 0x6c, 0x6f, 0x20, 0x77, 0x6f, 0x72, 0x6c, 0x64, 0x21,
            0xf2, 0x8c, 0x0d, 0x2e,
        ];
        assert_eq!(
            inflate_zlib_bounded(b0_zlib, AMNEZIA_VPN_MAX_PAYLOAD_BYTES).as_deref(),
            Some(b"stored deflate payload hello world!".as_slice())
        );

        // 2. Fixed Huffman (BTYPE=01) + Qt qCompress header + Qt 0x000000FF framing
        let b1_zlib: &[u8] = &[
            0x78, 0x01, 0xab, 0x56, 0xca, 0xc8, 0x2f, 0x2e, 0x51, 0xb2, 0x52, 0x4a, 0xad, 0x48,
            0xcc, 0x2d, 0xc8, 0x49, 0xd5, 0x4b, 0xce, 0xcf, 0x55, 0xd2, 0x51, 0x2a, 0xc8, 0x2f,
            0x2a, 0x51, 0xb2, 0x32, 0x31, 0x31, 0xd6, 0x51, 0x2a, 0x28, 0xca, 0x2f, 0xc9, 0x57,
            0xb2, 0x52, 0x4a, 0x2c, 0x4f, 0x57, 0xaa, 0x05, 0x00, 0x76, 0x8c, 0x0f, 0x3d,
        ];
        let b1_expected = br#"{"host":"example.com","port":443,"proto":"awg"}"#;
        assert_eq!(
            inflate_zlib_bounded(b1_zlib, AMNEZIA_VPN_MAX_PAYLOAD_BYTES).as_deref(),
            Some(b1_expected.as_slice())
        );

        let mut qt_framed = vec![0x00, 0x00, 0x00, b1_expected.len() as u8];
        qt_framed.extend_from_slice(b1_zlib);
        assert_eq!(
            inflate_zlib_bounded(&qt_framed, AMNEZIA_VPN_MAX_PAYLOAD_BYTES).as_deref(),
            Some(b1_expected.as_slice())
        );

        let mut ff_framed = vec![0x00, 0x00, 0x00, 0xff];
        ff_framed.extend_from_slice(b1_zlib);
        assert_eq!(
            inflate_zlib_bounded(&ff_framed, AMNEZIA_VPN_MAX_PAYLOAD_BYTES).as_deref(),
            Some(b1_expected.as_slice())
        );

        // 3. Dynamic Huffman (BTYPE=10) multi-KB container
        let b2_zlib = base64::engine::general_purpose::STANDARD
            .decode("eNrtkE1rAjEQhv+KzNmmSdatccGD0oJaWgTb00ZKuhsloLOSTT+X/e+d1EOvHnrMhCTvTDLDy9NB1WAwDq1voSi7vxQKMEe0385cmY89DCGeRQcLQS9CZqOcagtJyc1YTTglp8YHKHKhJB/CwbThhYbtHHVBucRg/c5Udqtx7d27Cfbefg2mg9nlMdU4q2tv25b6BGeKCSavM6nx4ek5ljLFNd4+bqJmv0vjqqJsRPfRYVQ8SvNJckxyI+LfnIQkIUmUa2t9NPn2enDV2eP88iCPd1ifGochTp4olpMNzmmfyWiEvt/2XeKeuCfuiXvinrgn7v/G/QfVs4QL")
            .expect("valid b2 zlib fixture");
        let b2_expected = base64::engine::general_purpose::STANDARD
            .decode("eyJjb250YWluZXJzIjpbeyJjb250YWluZXIiOiJhbW5lemlhLWF3ZyIsImF3ZyI6eyJIMSI6IjEyMzQ1IiwiSDIiOiI2Nzg5MCIsInBvcnQiOjUxODIwLCJsYXN0X2NvbmZpZyI6IltJbnRlcmZhY2VdXG5Qcml2YXRlS2V5ID0gQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQT1cbkFkZHJlc3MgPSAxMC44LjEuMi8zMlxuTVRVID0gMTM4MFxuRE5TID0gMS4xLjEuMVxuSmMgPSA0XG5KbWluID0gNDBcbkptYXggPSA3MFxuUzEgPSAxNVxuUzIgPSAyNVxuW1BlZXJdXG5QdWJsaWNLZXkgPSBCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCPVxuRW5kcG9pbnQgPSAxOTguNTEuMTAwLjEwOjUxODIwXG4ifX1dfXsiY29udGFpbmVycyI6W3siY29udGFpbmVyIjoiYW1uZXppYS1hd2ciLCJhd2ciOnsiSDEiOiIxMjM0NSIsIkgyIjoiNjc4OTAiLCJwb3J0Ijo1MTgyMCwibGFzdF9jb25maWciOiJbSW50ZXJmYWNlXVxuUHJpdmF0ZUtleSA9IEFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE9XG5BZGRyZXNzID0gMTAuOC4xLjIvMzJcbk1UVSA9IDEzODBcbkROUyA9IDEuMS4xLjFcbkpjID0gNFxuSm1pbiA9IDQwXG5KbWF4ID0gNzBcblMxID0gMTVcblMyID0gMjVcbltQZWVyXVxuUHVibGljS2V5ID0gQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQj1cbkVuZHBvaW50ID0gMTk4LjUxLjEwMC4xMDo1MTgyMFxuIn19XX17ImNvbnRhaW5lcnMiOlt7ImNvbnRhaW5lciI6ImFtbmV6aWEtYXdnIiwiYXdnIjp7IkgxIjoiMTIzNDUiLCJIMiI6IjY3ODkwIiwicG9ydCI6NTE4MjAsImxhc3RfY29uZmlnIjoiW0ludGVyZmFjZV1cblByaXZhdGVLZXkgPSBBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBPVxuQWRkcmVzcyA9IDEwLjguMS4yLzMyXG5NVFUgPSAxMzgwXG5ETlMgPSAxLjEuMS4xXG5KYyA9IDRcbkptaW4gPSA0MFxuSm1heCA9IDcwXG5TMSA9IDE1XG5TMiA9IDI1XG5bUGVlcl1cblB1YmxpY0tleSA9IEJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI9XG5FbmRwb2ludCA9IDE5OC41MS4xMDAuMTA6NTE4MjBcbiJ9fV19eyJjb250YWluZXJzIjpbeyJjb250YWluZXIiOiJhbW5lemlhLWF3ZyIsImF3ZyI6eyJIMSI6IjEyMzQ1IiwiSDIiOiI2Nzg5MCIsInBvcnQiOjUxODIwLCJsYXN0X2NvbmZpZyI6IltJbnRlcmZhY2VdXG5Qcml2YXRlS2V5ID0gQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQT1cbkFkZHJlc3MgPSAxMC44LjEuMi8zMlxuTVRVID0gMTM4MFxuRE5TID0gMS4xLjEuMVxuSmMgPSA0XG5KbWluID0gNDBcbkptYXggPSA3MFxuUzEgPSAxNVxuUzIgPSAyNVxuW1BlZXJdXG5QdWJsaWNLZXkgPSBCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCPVxuRW5kcG9pbnQgPSAxOTguNTEuMTAwLjEwOjUxODIwXG4ifX1dfXsiY29udGFpbmVycyI6W3siY29udGFpbmVyIjoiYW1uZXppYS1hd2ciLCJhd2ciOnsiSDEiOiIxMjM0NSIsIkgyIjoiNjc4OTAiLCJwb3J0Ijo1MTgyMCwibGFzdF9jb25maWciOiJbSW50ZXJmYWNlXVxuUHJpdmF0ZUtleSA9IEFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE9XG5BZGRyZXNzID0gMTAuOC4xLjIvMzJcbk1UVSA9IDEzODBcbkROUyA9IDEuMS4xLjFcbkpjID0gNFxuSm1pbiA9IDQwXG5KbWF4ID0gNzBcblMxID0gMTVcblMyID0gMjVcbltQZWVyXVxuUHVibGljS2V5ID0gQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQj1cbkVuZHBvaW50ID0gMTk4LjUxLjEwMC4xMDo1MTgyMFxuIn19XX17ImNvbnRhaW5lcnMiOlt7ImNvbnRhaW5lciI6ImFtbmV6aWEtYXdnIiwiYXdnIjp7IkgxIjoiMTIzNDUiLCJIMiI6IjY3ODkwIiwicG9ydCI6NTE4MjAsImxhc3RfY29uZmlnIjoiW0ludGVyZmFjZV1cblByaXZhdGVLZXkgPSBBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBPVxuQWRkcmVzcyA9IDEwLjguMS4yLzMyXG5NVFUgPSAxMzgwXG5ETlMgPSAxLjEuMS4xXG5KYyA9IDRcbkptaW4gPSA0MFxuSm1heCA9IDcwXG5TMSA9IDE1XG5TMiA9IDI1XG5bUGVlcl1cblB1YmxpY0tleSA9IEJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI9XG5FbmRwb2ludCA9IDE5OC41MS4xMDAuMTA6NTE4MjBcbiJ9fV19")
            .expect("valid b2 expected fixture");
        assert_eq!(
            inflate_zlib_bounded(&b2_zlib, AMNEZIA_VPN_MAX_PAYLOAD_BYTES).as_deref(),
            Some(b2_expected.as_slice())
        );

        // 4. Reject corrupt Adler-32, truncated stream, invalid distance back-ref, and zip bombs
        let corrupt_adler: &[u8] = &[
            0x78, 0x01, 0xab, 0x56, 0xca, 0xc8, 0x2f, 0x2e, 0x51, 0xb2, 0x52, 0x4a, 0xad, 0x48,
            0xcc, 0x2d, 0xc8, 0x49, 0xd5, 0x4b, 0xce, 0xcf, 0x55, 0xd2, 0x51, 0x2a, 0xc8, 0x2f,
            0x2a, 0x51, 0xb2, 0x32, 0x31, 0x31, 0xd6, 0x51, 0x2a, 0x28, 0xca, 0x2f, 0xc9, 0x57,
            0xb2, 0x52, 0x4a, 0x2c, 0x4f, 0x57, 0xaa, 0x05, 0x00, 0x76, 0x8c, 0x0f, 0xc2,
        ];
        assert!(inflate_zlib_bounded(corrupt_adler, AMNEZIA_VPN_MAX_PAYLOAD_BYTES).is_none());
        assert!(
            inflate_zlib_bounded(&b1_zlib[..b1_zlib.len() - 3], AMNEZIA_VPN_MAX_PAYLOAD_BYTES)
                .is_none()
        );
        let invalid_backref: &[u8] = &[0x78, 0x9c, 0x03, 0x02, 0x00, 0x00, 0x00, 0x00, 0x01];
        assert!(inflate_zlib_bounded(invalid_backref, AMNEZIA_VPN_MAX_PAYLOAD_BYTES).is_none());

        let zip_bomb: &[u8] = &[
            0x78, 0xda, 0xed, 0xc1, 0x31, 0x01, 0x00, 0x00, 0x00, 0xc2, 0xa0, 0x6c, 0xeb, 0x5f,
            0xca, 0x12, 0x9e, 0x40, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x6f, 0x03, 0x3f, 0xee, 0x71, 0x7c,
        ];
        assert!(inflate_zlib_bounded(zip_bomb, AMNEZIA_VPN_MAX_PAYLOAD_BYTES).is_none());
        let ok_exact = inflate_zlib_bounded(zip_bomb, 70_000).expect("70000 fits exact bound");
        assert_eq!(ok_exact.len(), 70_000);
        assert!(ok_exact.iter().all(|&b| b == b'A'));
    }

    #[test]
    fn test_m1_amnezia_containers_placeholders_multi_peer_and_diagnostics() {
        let awg_vpn = "vpn://AAACt3icjVJdb9sgFP0rCO0xH4AdKUXzpEzLljRKa7XRujaOImJuVir7YmGSJo3y3yfww14LD5xzD_dwuXChpUWvDIJrqSTry39OJaGqRvgwqq_e_9IeoWGR5EIb63yQR3wsWBC8U9iG6LZx1tugHXQTlBkPpM8jFgFzxvqCxbRZEgJJkkSSBpKmaSC3ZSQR1ga7vI6pUzw6ssfozkcRR3fR4WjcwWg7DnAed3_dEXbiXIhv0a9ziLI3NcSCYjmgNLjcWQ-lNxYXcA7a89Pt28uv3_WLeG1U7dvd0-hYzn6ey-SBa9Qp_LGn5duS3a2es2BTqdZvS4t7E1pH13P04PaqhE2BE60dtC3JCGeD8YAPxDARPbLXjEkphlyMC8ydOSoPCziTjEw-P7ICC1znAG5TYH7YVabsPL5_fmQFTlE31qAnGfnyMF3er6bb2f3jSsaXL3BSVfYd9DwPl2CDOIesR6QcsgJzcK1pPaBfADSqMkcgGRGjAun1uukR-mpbf6e6pgvGuNS7sZQ3N6FxGtrSmSa0PsiT7ieSHwdV0es__DK_0g";
        assert_eq!(diagnose_amnezia_vpn_uri(awg_vpn), Ok(()));

        let too_deep_vpn = "vpn://AAACpHicFcfJkqIwAADQX5nyPFSjrPYNRBZB6AAJyCWFAQRlFQzL1Pz71Lzb-7Nr0ybfff_aRfzu968d6dqievw_7dvvry9FUU4_ZkV0UlxezQQURQMx06zF0D_XAXHl5VmpL2MOkvpZd-ObpTGDMyh9sOto57o4a8diubAlbmf_EFYwK2Kcqz1D30cdJkE3XiUvSupWWXwdxrfT2BQhYsNNqtFcGre9KHllbsUirYqVSVNuz8NzDxTsES9XuZDmDp1iH2ITiyVbWkzeh84jj3n48CgKENVXlGNd2Py5Mz-RHQToLJPFufPSJ-EJws-5xZVBuYzI25BlPXE-SB9ZwcfHTeA1m7V0KFIIb4Mm7p88imPnioOnPYB0tbnpFLt4PK4HLjnECJZBvdUi009ABFiCwwAw2xXL3qzAuiGBq9_cYeSByVp4_1gpu0aKCKXoIhvXCHlHkA5uZhr9mPVObhJT1cgsfkpetGH62Qd-Y7DHkEzttiqeU1soMiVC01q37ys4CYJhpZoL9PwynddORdeXx1BtmQ7hvUkougF2esc9YUGoqgwTNSEslRs1Xp4ZOksv99Jbs0tvVrgu-PgPfjnEi-14rrtwG1zGirGj4FSFR3mVtujKuzlViP0zWRkiqZCuheo-aoWBWWTKrCP4tTxe21Zyx2l6sZYpP16HhKX3S5bZgqC6b-PpHROpc9G1Ife0nLnhhhY7yOp89bfRtpmf8QcAkenm3d9_WhniXw";
        assert_eq!(
            diagnose_amnezia_vpn_uri(too_deep_vpn),
            Err("recursion_limit_exceeded")
        );

        let cloud_vpn =
            "vpn://AAAAKnicq1ZKzskvTYlPLMiMz06tVLJSUKqorFLSUVBKzs8rSczMSy0qVrJSiI6tBQA9sw52";
        let unsup_vpn = "vpn://AAAAWHicq1ZKzs8rSczMSy0qVrJSiK5G8JWsFJQSc_NSqzITdfMLUvPKCvKUdBSUYEwrhWqlnMTikvjk_Ly0zHSQ6uSczNS8EqXa2thaAGcOHww";
        let incomp_vpn = "vpn://AAAAEnicq1ZKzs8rSczMSy0qVrJSiI6tBQA_5gaF";
        assert_eq!(diagnose_amnezia_vpn_uri(cloud_vpn), Err("cloud_api_key"));
        assert_eq!(
            diagnose_amnezia_vpn_uri(unsup_vpn),
            Err("unsupported_container")
        );
        assert_eq!(
            diagnose_amnezia_vpn_uri(incomp_vpn),
            Err("incomplete_container")
        );
        assert_eq!(diagnose_amnezia_vpn_uri("vless://abc"), Err("not_vpn_uri"));
        assert_eq!(diagnose_amnezia_vpn_uri("vpn://!!!"), Err("invalid_base64"));
        assert_eq!(
            diagnose_amnezia_vpn_uri("vpn://AAAA"),
            Err("decompression_failed")
        );

        // Dedup of cached wireguard peers in `build_source_outbounds` for `amnezia_config`
        let dup_node = ParsedProxyNode {
            tag: "peer-1".to_string(),
            protocol: "wireguard".to_string(),
            server: "198.51.100.11".to_string(),
            server_port: 51820,
            outbound_json: json!({
                "type": "wireguard",
                "tag": "peer-1",
                "server": "198.51.100.11",
                "server_port": 51820,
                "private_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
                "peer_public_key": "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=",
                "local_address": ["10.8.2.2/32"]
            }),
            ..Default::default()
        };
        let peer2_node = ParsedProxyNode {
            tag: "peer-2".to_string(),
            protocol: "wireguard".to_string(),
            server: "198.51.100.12".to_string(),
            server_port: 51821,
            outbound_json: json!({
                "type": "wireguard",
                "tag": "peer-2",
                "server": "198.51.100.12",
                "server_port": 51821,
                "private_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
                "peer_public_key": "CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC=",
                "local_address": ["10.8.2.2/32"]
            }),
            ..Default::default()
        };
        let src = crate::store::OutboundSource {
            id: "amz1".to_string(),
            enabled: true,
            source_type: "amnezia_config".to_string(),
            cached_nodes: vec![dup_node.clone(), dup_node, peer2_node],
            ..Default::default()
        };
        let outs = build_source_outbounds(&src);
        assert_eq!(outs.len(), 2);
    }

    #[test]
    fn test_m2_dynamic_telemetry_stripping_and_filters() {
        assert!(is_dynamic_telemetry_segment("[154.77 GiB]"));
        assert!(is_dynamic_telemetry_segment("(123,45 ГБ)"));
        assert!(is_dynamic_telemetry_segment("(осталось: 12%)"));
        assert!(is_dynamic_telemetry_segment("exp: 2026-01-01"));
        assert!(is_dynamic_telemetry_segment("5 дней • 50.0% used"));

        // Static identifiers, speeds, and protocols must NOT be treated as telemetry
        assert!(!is_dynamic_telemetry_segment("(#1)"));
        assert!(!is_dynamic_telemetry_segment("(1)"));
        assert!(!is_dynamic_telemetry_segment("[2D]"));
        assert!(!is_dynamic_telemetry_segment("100 Mbit/s"));
        assert!(!is_dynamic_telemetry_segment("100 Мбит/с"));
        assert!(!is_dynamic_telemetry_segment("10 Gbps"));
        assert!(!is_dynamic_telemetry_segment("vless"));
        assert!(!is_dynamic_telemetry_segment("ipv6"));

        assert_eq!(
            strip_dynamic_server_telemetry("DE Berlin (#1) [154.77 GiB]"),
            "DE Berlin (#1)"
        );
        assert_eq!(
            strip_dynamic_server_telemetry("NL Amsterdam (1) | exp: 2026-12-31"),
            "NL Amsterdam (1)"
        );
        assert_eq!(
            strip_dynamic_server_telemetry("JP Tokyo [2D] (100 Mbit/s) | 3 дня left"),
            "JP Tokyo [2D] (100 Mbit/s)"
        );
        assert_eq!(
            strip_dynamic_server_telemetry("FI Helsinki [10 Gbps] (vless) (осталось: 12%)"),
            "FI Helsinki [10 Gbps] (vless)"
        );
        assert_eq!(
            strip_dynamic_server_telemetry("Europe 1.1 [12.0 GiB]"),
            "Europe 1.1"
        );

        let prefixes = vec!["[sub]".to_string()];
        assert!(server_filter_name_matches(
            "[sub] DE Berlin (#1) [151.02 GiB]",
            "DE Berlin (#1) [154.77 GiB]",
            &prefixes
        ));
        assert!(!server_filter_name_matches(
            "Europe 1.1 [12.0 GiB]",
            "Europe 1",
            &[]
        ));
        assert!(!server_filter_name_matches(
            "DE Berlin (#2)",
            "DE Berlin (#1)",
            &[]
        ));
        assert!(!server_filter_name_matches("NL (2)", "NL (1)", &[]));

        let deny_src = crate::store::OutboundSource {
            filter_deny_regex: "DE Berlin".to_string(),
            ..Default::default()
        };
        assert!(!passes_source_filters(
            &deny_src,
            "DE Berlin [99.1 GiB]",
            "DE",
            ""
        ));
        assert!(passes_source_filters(
            &deny_src,
            "NL Amsterdam [99.1 GiB]",
            "NL",
            ""
        ));

        // active_selected_tag fallback across telemetry quota changes
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "s1".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@198.51.100.1:443?security=tls#NL%20Node%20%5B80%20GiB%5D".to_string(),
                "vless://22222222-2222-2222-2222-222222222222@198.51.100.2:443?security=tls#DE%20Berlin%20(%231)%20%5B151.02%20GiB%5D".to_string(),
            ],
            cached_nodes: vec![
                make_test_vless_node("NL Node [80 GiB]", "198.51.100.1", 443, "11111111-1111-1111-1111-111111111111"),
                make_test_vless_node("DE Berlin (#1) [151.02 GiB]", "198.51.100.2", 443, "22222222-2222-2222-2222-222222222222"),
            ],
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "main".to_string(),
            enabled: true,
            connection_type: "proxy".to_string(),
            action: "proxy".to_string(),
            match_all: true,
            outbound_source_refs: vec!["s1".to_string()],
            active_selected_tag: "DE Berlin (#1) [154.77 GiB]".to_string(),
            ..Default::default()
        });
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile selector match");
        let sel = cfg["outbounds"]
            .as_array()
            .expect("outbounds array")
            .iter()
            .find(|o| o["tag"] == "sel-main")
            .expect("selector sel-main");
        assert_eq!(sel["default"], "DE Berlin (#1) [151.02 GiB]");
    }

    #[test]
    fn test_m3_section_ipv6_supported_and_per_section_aaaa_noerror() {
        assert!(!section_ipv6_supported(&crate::store::RoutingSection {
            ipv6_support: "0".to_string(),
            ..Default::default()
        }));
        assert!(!section_ipv6_supported(&crate::store::RoutingSection {
            ipv6_support: "false".to_string(),
            ..Default::default()
        }));
        assert!(!section_ipv6_supported(&crate::store::RoutingSection {
            ipv6_support: "off".to_string(),
            ..Default::default()
        }));
        assert!(section_ipv6_supported(&crate::store::RoutingSection {
            ipv6_support: "1".to_string(),
            ..Default::default()
        }));
        assert!(!section_ipv6_supported(&crate::store::RoutingSection {
            connection_type: "desync".to_string(),
            desync_opts: "--filter-l3=ipv4 --dpi-desync=fake".to_string(),
            ..Default::default()
        }));
        assert!(section_ipv6_supported(&crate::store::RoutingSection {
            connection_type: "desync".to_string(),
            nfqws2_opt: "--filter-l3=ipv4,ipv6".to_string(),
            ..Default::default()
        }));

        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "dual_stack".to_string();
        store.settings.fakeip_enabled = true;
        store.sections.push(crate::store::RoutingSection {
            id: "sec_v4only".to_string(),
            enabled: true,
            connection_type: "proxy".to_string(),
            action: "proxy".to_string(),
            ipv6_support: "0".to_string(),
            user_domains: vec!["v4only.example".to_string()],
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "sec_dual".to_string(),
            enabled: true,
            connection_type: "proxy".to_string(),
            action: "proxy".to_string(),
            ipv6_support: "1".to_string(),
            user_domains: vec!["dual.example".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config_with_wan6(&store, true).expect("compile per-section AAAA");
        let rules = cfg["dns"]["rules"].as_array().expect("dns rules");
        let aaaa_idx = rules
            .iter()
            .position(|r| {
                r["action"] == "predefined"
                    && r["query_type"] == json!(["AAAA"])
                    && r["rcode"] == "NOERROR"
                    && r["domain_suffix"] == json!(["v4only.example"])
            })
            .expect("per-section AAAA NOERROR rule present for v4only.example");
        let fakeip_idx = rules
            .iter()
            .position(|r| r["server"] == "dns-fakeip")
            .expect("dns-fakeip rule present");
        assert!(
            aaaa_idx < fakeip_idx,
            "per-section AAAA NOERROR must appear before FakeIP rule"
        );
        assert!(
            !rules.iter().any(|r| {
                r["action"] == "predefined"
                    && r["query_type"] == json!(["AAAA"])
                    && r.to_string().contains("dual.example")
            }),
            "dual-stack section must NOT suppress AAAA"
        );
    }

    #[test]
    fn test_m3_fakeip_exclude_prefixes_and_dns_ipv6_sni_zone() {
        let exclude_rules = build_fakeip_exclude_dns_rules(&[
            "# comment line".to_string(),
            "192.168.1.1".to_string(),
            "2001:db8::/32".to_string(),
            "full:exact.example # inline comment".to_string(),
            "domain:root.example".to_string(),
            "domain_suffix:sfx.example".to_string(),
            "*.wild.example".to_string(),
            ".dot.example".to_string(),
            "bare.example".to_string(),
            "domain_keyword:kwpart".to_string(),
            "keyword:kw2".to_string(),
            "domain_regex:^re\\.".to_string(),
            "regex:^r2".to_string(),
            "FULL:exact.example".to_string(),
        ]);
        assert!(exclude_rules.iter().any(|r| {
            r["domain"] == json!(["exact.example", "root.example"]) && r["server"] == "dns-remote"
        }));
        assert!(exclude_rules.iter().any(|r| {
            r["domain_suffix"]
                == json!(["sfx.example", "wild.example", "dot.example", "bare.example"])
                && r["server"] == "dns-remote"
        }));
        assert!(exclude_rules.iter().any(|r| {
            r["domain_keyword"] == json!(["kwpart", "kw2"]) && r["server"] == "dns-remote"
        }));
        assert!(exclude_rules.iter().any(|r| {
            r["domain_regex"] == json!(["^re\\.", "^r2"]) && r["server"] == "dns-remote"
        }));
        assert!(!exclude_rules.iter().any(|r| {
            let s = r.to_string();
            s.contains("192.168.1.1") || s.contains("2001:db8::") || s.contains("comment")
        }));

        // Zone stripping & full IPv6 DoT/DoH SNI parity
        assert_eq!(
            dns_server_lookup_key("[2001:4860:4860:0000:0000:0000:0000:8888%eth0]"),
            "2001:4860:4860::8888"
        );
        for (addr, sni) in [
            ("2606:4700:4700::1111%eth0", "cloudflare-dns.com"),
            ("2a02:6b8::feed:ff%wan", "common.dot.dns.yandex.net"),
            ("2620:fe::fe", "dns.quad9.net"),
            ("2a10:50c0::ad1:ff", "dns.adguard-dns.com"),
            ("2a07:e340::2", "dns.mullvad.net"),
            ("2606:1a40::", "freedns.controld.com"),
            ("2400:3200::1", "dns.alidns.com"),
            ("2620:119:35::35", "doh.opendns.com"),
            ("2a09::", "doh.dns.sb"),
            ("2a0d:2a00:1::", "doh.cleanbrowsing.org"),
        ] {
            assert_eq!(lookup_known_dns_server_name(addr), Some(sni), "addr={addr}");
        }

        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "dual_stack".to_string();
        store.settings.dns_servers =
            vec!["https://[2001:4860:4860::8888%eth0]:8443/custom-dns".to_string()];
        store.settings.bootstrap_dns_servers = vec!["tls://fe80::1%eth0".to_string()];
        let cfg_ip = compile_core_config_with_wan6(&store, true).expect("compile zoned ipv6 dns");
        let dns_srvs = cfg_ip["dns"]["servers"].as_array().expect("dns servers");
        let boot = dns_srvs
            .iter()
            .find(|s| s["tag"] == "dns-bootstrap")
            .expect("dns-bootstrap");
        assert_eq!(boot["type"], "tls");
        assert_eq!(boot["server"], "fe80::1%eth0");
        assert_eq!(boot["server_port"], json!(853));
        let rem = dns_srvs
            .iter()
            .find(|s| s["tag"] == "dns-remote")
            .expect("dns-remote");
        assert_eq!(rem["type"], "group");
        assert_eq!(rem["mode"], "parallel");
        assert_eq!(rem["timeout"], "8s");
        assert_eq!(rem["servers"][0], "dns-remote-1");
        assert_eq!(
            rem["servers"].as_array().and_then(|a| a.last()),
            Some(&json!("dns-bootstrap"))
        );
        let rem1 = dns_srvs
            .iter()
            .find(|s| s["tag"] == "dns-remote-1")
            .expect("dns-remote-1");
        assert_eq!(rem1["type"], "https");
        assert_eq!(rem1["server"], "2001:4860:4860::8888%eth0");
        assert_eq!(rem1["server_port"], json!(8443));
        assert_eq!(rem1["path"], "/custom-dns");
        assert_eq!(rem1["tls"]["server_name"], "dns.google");
        assert!(rem1.get("domain_resolver").is_none());

        store.settings.dns_servers = vec!["https://dns.quad9.net/dns-query".to_string()];
        let cfg_dom = compile_core_config_with_wan6(&store, true).expect("compile domain dns");
        let rem_dom = cfg_dom["dns"]["servers"]
            .as_array()
            .expect("dns servers")
            .iter()
            .find(|s| s["tag"] == "dns-remote-1")
            .expect("dns-remote-1 domain");
        assert_eq!(rem_dom["domain_resolver"], "dns-bootstrap");
        assert_eq!(rem_dom["tls"]["server_name"], "dns.quad9.net");
        assert_eq!(rem_dom["path"], "/dns-query");
    }

    #[test]
    fn test_fakeip_exclude_multiline_and_rule_order() {
        let multiline_rules = build_fakeip_exclude_dns_rules(&[
            "# header comment\nfull:first.example, *.second.example # trailing comment\n198.51.100.1\ndomain:third.example"
                .to_string(),
        ]);
        assert!(multiline_rules.iter().any(|r| {
            r["domain"] == json!(["first.example", "third.example"])
                && r["action"] == "route"
                && r["server"] == "dns-remote"
        }));
        assert!(multiline_rules.iter().any(|r| {
            r["domain_suffix"] == json!(["second.example"])
                && r["action"] == "route"
                && r["server"] == "dns-remote"
        }));

        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "off".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.dns_rewrite_ttl = 27;
        store.settings.fakeip_exclude = vec![
            "# comment line\nfull:exact.test, *.sfx.test # inline\nkeyword:kwtest".to_string(),
        ];

        let cfg_v4 = compile_core_config_with_wan6(&store, false).expect("compile v4 exclude");
        let rules = cfg_v4["dns"]["rules"].as_array().expect("dns rules array");
        let idx_aaaa = rules
            .iter()
            .position(|r| r["query_type"] == json!(["AAAA"]) && r["rcode"] == "NOERROR")
            .expect("missing AAAA NOERROR guard");
        let idx_ex_domain = rules
            .iter()
            .position(|r| r["domain"] == json!(["exact.test"]))
            .expect("missing fakeip_exclude domain rule");
        let idx_ex_suffix = rules
            .iter()
            .position(|r| r["domain_suffix"] == json!(["sfx.test"]))
            .expect("missing fakeip_exclude domain_suffix rule");
        let idx_fakeip = rules
            .iter()
            .position(|r| r["server"] == "dns-fakeip")
            .expect("missing dns-fakeip rule");

        assert!(
            idx_aaaa < idx_ex_domain && idx_ex_domain < idx_fakeip,
            "expected AAAA guard ({idx_aaaa}) < fakeip_exclude ({idx_ex_domain}) < dns-fakeip ({idx_fakeip})"
        );
        assert!(idx_ex_suffix < idx_fakeip);
        assert_eq!(rules[idx_ex_domain]["action"], "route");
        assert_eq!(rules[idx_ex_domain]["server"], "dns-remote");
        assert_eq!(rules[idx_ex_domain]["rewrite_ttl"], json!(27));

        store.settings.fakeip_enabled = false;
        let cfg_no_fakeip =
            compile_core_config_with_wan6(&store, false).expect("compile without fakeip");
        let rules_no_fakeip = cfg_no_fakeip["dns"]["rules"]
            .as_array()
            .expect("dns rules no fakeip");
        assert!(
            !rules_no_fakeip
                .iter()
                .any(|r| r["domain"] == json!(["exact.test"]))
        );
    }

    #[test]
    fn test_m3_traffic_condition_source_macs_resolution() {
        let arp = "IP address       HW type     Flags       HW address            Mask     Device\n192.168.1.50     0x1         0x2         aa:bb:cc:11:22:33     *        br-lan\n";
        let leases = "1700000000 aa:bb:cc:44:55:66 192.168.1.60 phone *\n";

        let cond_resolved = crate::store::TrafficCondition {
            id: "c_mac_ok".to_string(),
            enabled: true,
            source_macs: vec![
                "AA:BB:CC:11:22:33".to_string(),
                "aa:bb:cc:44:55:66".to_string(),
            ],
            user_domains: vec!["client.example".to_string()],
            ..Default::default()
        };
        let mut rule_sets = Vec::new();
        let mut seen_rs = HashMap::new();
        let parts_ok = collect_atomic_condition_parts_with_tables(
            &cond_resolved,
            "/tmp/rs",
            "",
            &mut rule_sets,
            &mut seen_rs,
            AtomicConditionTablesOpts {
                enable_ipv6: false,
                inject_ru_domains: false,
                tables: Some((arp, leases)),
            },
        );
        assert!(!parts_ok.blocked_unresolved_clients);
        assert_eq!(
            parts_ok.scope.get("source_mac_address"),
            Some(&json!(["aa:bb:cc:11:22:33", "aa:bb:cc:44:55:66"]))
        );

        let cond_native_mac = crate::store::TrafficCondition {
            id: "c_mac_native".to_string(),
            enabled: true,
            source_macs: vec!["de:ad:be:ef:00:01".to_string()],
            user_domains: vec!["scoped.example".to_string()],
            ..Default::default()
        };
        let parts_native = collect_atomic_condition_parts_with_tables(
            &cond_native_mac,
            "/tmp/rs",
            "",
            &mut rule_sets,
            &mut seen_rs,
            AtomicConditionTablesOpts {
                enable_ipv6: false,
                inject_ru_domains: false,
                tables: Some((arp, leases)),
            },
        );
        assert!(!parts_native.blocked_unresolved_clients);
        assert_eq!(
            parts_native.scope.get("source_mac_address"),
            Some(&json!(["de:ad:be:ef:00:01"]))
        );

        let cond_unresolved = crate::store::TrafficCondition {
            id: "c_client_miss".to_string(),
            enabled: true,
            source_macs: vec!["not-a-valid-mac".to_string()],
            user_domains: vec!["must-not-leak.example".to_string()],
            ..Default::default()
        };
        let parts_miss = collect_atomic_condition_parts_with_tables(
            &cond_unresolved,
            "/tmp/rs",
            "",
            &mut rule_sets,
            &mut seen_rs,
            AtomicConditionTablesOpts {
                enable_ipv6: false,
                inject_ru_domains: false,
                tables: Some((arp, leases)),
            },
        );
        assert!(parts_miss.blocked_unresolved_clients);

        let cond_map = HashMap::from([(cond_unresolved.id.as_str(), &cond_unresolved)]);
        let mut outbounds = Vec::new();
        let leaked_rules = build_condition_rules(
            &cond_unresolved,
            &cond_map,
            "direct",
            "/tmp/rs",
            "",
            &mut rule_sets,
            &mut seen_rs,
            false,
            false,
            Some("dns-remote"),
            false,
            &mut outbounds,
        );
        assert!(
            leaked_rules.is_empty(),
            "invalid source_macs condition must never degrade into an unscoped rule"
        );
    }

    #[test]
    fn test_source_policies_fail_closed_and_union() {
        let arp = "IP address       HW type     Flags       HW address            Mask     Device\n192.168.1.50     0x1         0x2         aa:bb:cc:11:22:33     *        br-lan\n";
        let leases = "1700000000 aa:bb:cc:44:55:66 192.168.1.60 phone *\n";

        let mut rule_sets = Vec::new();
        let mut seen_rs = HashMap::new();

        // case 1: union source_macs + resolved_policy_macs, not fail-closed
        let cond_union = crate::store::TrafficCondition {
            id: "c_union".to_string(),
            enabled: true,
            source_macs: vec!["aa:bb:cc:11:22:33".to_string()],
            source_policies: vec!["Policy1".to_string()],
            resolved_policy_macs: vec!["aa:bb:cc:44:55:66".to_string()],
            user_domains: vec!["client.example".to_string()],
            ..Default::default()
        };
        let parts_union = collect_atomic_condition_parts_with_tables(
            &cond_union,
            "/tmp/rs",
            "",
            &mut rule_sets,
            &mut seen_rs,
            AtomicConditionTablesOpts {
                enable_ipv6: false,
                inject_ru_domains: false,
                tables: Some((arp, leases)),
            },
        );
        assert!(!parts_union.blocked_unresolved_clients);
        assert_eq!(
            parts_union.scope.get("source_mac_address"),
            Some(&json!(["aa:bb:cc:11:22:33", "aa:bb:cc:44:55:66"]))
        );

        // case 2: unresolved policy -> fail-closed
        let cond_bad = crate::store::TrafficCondition {
            id: "c_bad".to_string(),
            enabled: true,
            source_policies: vec!["Ghost".to_string()],
            unresolved_source_policies: vec!["Ghost".to_string()],
            user_domains: vec!["must-not-leak.example".to_string()],
            ..Default::default()
        };
        let parts_bad = collect_atomic_condition_parts_with_tables(
            &cond_bad,
            "/tmp/rs",
            "",
            &mut rule_sets,
            &mut seen_rs,
            AtomicConditionTablesOpts {
                enable_ipv6: false,
                inject_ru_domains: false,
                tables: Some((arp, leases)),
            },
        );
        assert!(parts_bad.blocked_unresolved_clients);

        // case 3: policy resolved to empty MAC list -> fail-closed
        let cond_empty = crate::store::TrafficCondition {
            id: "c_empty".to_string(),
            enabled: true,
            source_policies: vec!["Policy1".to_string()],
            resolved_policy_macs: vec![],
            unresolved_source_policies: vec![],
            user_domains: vec!["also-must-not-leak.example".to_string()],
            ..Default::default()
        };
        let parts_empty = collect_atomic_condition_parts_with_tables(
            &cond_empty,
            "/tmp/rs",
            "",
            &mut rule_sets,
            &mut seen_rs,
            AtomicConditionTablesOpts {
                enable_ipv6: false,
                inject_ru_domains: false,
                tables: Some((arp, leases)),
            },
        );
        assert!(parts_empty.blocked_unresolved_clients);
    }

    #[test]
    fn test_geoip_exclude_direct_policy_scoped_section_keeps_mac_scope() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.fakeip_enabled = false;
        store.settings.enable_ipv6 = true;
        store.settings.ipv6_mode = "dual_stack".to_string();
        store.outbound_sources = vec![OutboundSource {
            id: "src_vpn".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#VPN1"
                    .to_string(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "VPN1",
                "vpn.example.org",
                443,
                "11111111-1111-4111-8111-111111111111",
            )],
            ..Default::default()
        }];
        store.sections.clear();
        store.sections.push(RoutingSection {
            id: "sec_policy_only".to_string(),
            enabled: true,
            label: "Policy Only".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_vpn".to_string()],
            ipv6_support: "0".to_string(),
            geoip_codes: vec!["ru".to_string()],
            geoip_mode: "exclude_direct".to_string(),
            user_domains: vec!["policy-scoped.example".to_string()],
            source_policies: vec!["Policy1".to_string()],
            resolved_policy_macs: vec!["AA-BB-CC-DD-EE-02".to_string()],
            ..Default::default()
        });

        let cfg =
            compile_core_config_with_wan6(&store, true).expect("compile policy-scoped section");
        let route_rules = cfg["route"]["rules"].as_array().unwrap();
        let geo_direct_rule = route_rules
            .iter()
            .find(|r| {
                r.get("outbound").and_then(Value::as_str) == Some("direct")
                    && r.get("rule_set")
                        .and_then(Value::as_array)
                        .is_some_and(|arr| arr.iter().any(|v| v == "geoip-ru"))
            })
            .expect("exclude_direct geoip rule must be emitted");
        assert_eq!(
            geo_direct_rule.get("source_mac_address"),
            Some(&json!(["aa:bb:cc:dd:ee:02"])),
            "exclude_direct geoip rule must keep resolved policy MAC scope: {geo_direct_rule}"
        );
    }

    #[test]
    fn test_section_fail_closed_condition_is_skipped_entirely() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.fakeip_enabled = false;
        store.outbound_sources = vec![OutboundSource {
            id: "src_vpn".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#VPN1"
                    .to_string(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "VPN1",
                "vpn.example.org",
                443,
                "11111111-1111-4111-8111-111111111111",
            )],
            ..Default::default()
        }];
        store.conditions = vec![TrafficCondition {
            id: "c_ghost".to_string(),
            enabled: true,
            condition_type: "atomic".to_string(),
            source_policies: vec!["Ghost".to_string()],
            unresolved_source_policies: vec!["Ghost".to_string()],
            user_domains: vec!["ghost.example".to_string()],
            ..Default::default()
        }];
        store.sections = vec![RoutingSection {
            id: "sec_ghost".to_string(),
            enabled: true,
            label: "Ghost".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_vpn".to_string()],
            condition_refs: vec!["c_ghost".to_string()],
            ..Default::default()
        }];

        let cfg = compile_core_config_with_wan6(&store, true).expect("compile fail-closed section");
        let route_rules = cfg["route"]["rules"].as_array().unwrap();
        assert!(
            !route_rules
                .iter()
                .any(|r| r.get("outbound").and_then(Value::as_str) == Some("VPN1")),
            "fail-closed section must emit no routing rule for its outbound: {route_rules:#?}"
        );
        let route_str = serde_json::to_string(route_rules).unwrap();
        assert!(
            !route_str.contains("ghost.example"),
            "fail-closed section must not leak its condition's domain rules: {route_str}"
        );
    }

    #[test]
    fn build_source_outbounds_strips_subscription_service_fields() {
        // Subscription JSON payloads (`json:standalone` nodes) keep link and
        // display metadata on every outbound object; it must not reach the
        // tachyon-core config, whose schema rejects unknown fields.
        let src = OutboundSource {
            id: "src_sub_meta".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            cached_nodes: vec![
                ParsedProxyNode {
                    tag: "DE-1".to_string(),
                    protocol: "vless".to_string(),
                    server: "198.51.100.10".to_string(),
                    server_port: 443,
                    country: "DE".to_string(),
                    raw_uri: "json:standalone".to_string(),
                    outbound_json: json!({
                        "type": "vless",
                        "server": "198.51.100.10",
                        "server_port": 443,
                        "uuid": "11111111-1111-4111-8111-111111111111",
                        "tls": { "enabled": true, "server_name": "198.51.100.10" },
                        "share_link": "vless://11111111-1111-4111-8111-111111111111@198.51.100.10:443#DE-1",
                        "link": "vless://11111111-1111-4111-8111-111111111111@198.51.100.10:443#DE-1",
                        "remark": "DE-1",
                        "remarks": "DE-1",
                        "name": "DE-1",
                        "id": "node-1",
                        "ps": "DE-1",
                        "extra": { "xPaddingBytes": "1-1000" },
                        "__tachyon_hidden": false,
                        "__tachyon_allow_group": "Main",
                        "__tachyon_unsupported": false,
                    }),
                },
                ParsedProxyNode {
                    tag: "WG-1".to_string(),
                    protocol: "wireguard".to_string(),
                    server: "198.51.100.11".to_string(),
                    server_port: 51820,
                    country: String::new(),
                    raw_uri: "json:standalone".to_string(),
                    outbound_json: json!({
                        "type": "wireguard",
                        "server": "198.51.100.11",
                        "server_port": 51820,
                        "private_key": "cHJpdmF0ZV9rZXk=",
                        "local_address": ["10.0.0.2/32"],
                        "name": "wg-iface",
                        "share_link": "wg://198.51.100.11:51820#WG-1",
                    }),
                },
            ],
            ..Default::default()
        };
        let built = build_source_outbounds(&src);
        assert_eq!(built.len(), 2, "both nodes must be built: {built:?}");
        let vless_ob = &built[0].1;
        for key in [
            "share_link",
            "link",
            "remark",
            "remarks",
            "name",
            "id",
            "ps",
            "extra",
            "__tachyon_hidden",
            "__tachyon_allow_group",
            "__tachyon_unsupported",
        ] {
            assert!(
                vless_ob.get(key).is_none(),
                "{key} must not reach the core config: {vless_ob}"
            );
        }
        assert_eq!(vless_ob["type"], "vless");
        assert_eq!(vless_ob["server"], "198.51.100.10");
        assert_eq!(vless_ob["uuid"], "11111111-1111-4111-8111-111111111111");
        assert!(vless_ob.get("tls").is_some());

        // Endpoint-bound types keep `name`: it is a valid endpoint field.
        let wg_ob = &built[1].1;
        assert_eq!(wg_ob.get("name"), Some(&json!("wg-iface")));
        assert!(wg_ob.get("share_link").is_none());
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_wireguard_sharing_full_tunnel_server_dns_excluded_protocol_and_metacubex() {
        let mut store = RouterStoreData::default();
        store.settings.routing_strategy = "full_tunnel".to_string();
        store.settings.default_tunnel_section = "Main".to_string();
        store.settings.block_doh = true;
        store.settings.fakeip_enabled = true;
        store.settings.server_subscription_host = "192.168.1.205".to_string();

        let wg_json = json!({
            "type": "wireguard",
            "tag": "WG-Alpha",
            "server": "198.51.100.10",
            "server_port": 51820,
            "local_address": ["10.0.0.2"],
            "private_key": "PRIV",
            "peer_public_key": "PUB"
        });
        let wg_json2 = json!({
            "type": "wireguard",
            "tag": "WG-Beta",
            "private_key": "PRIV",
            "peer_public_key": "PUB",
            "local_address": ["10.0.0.2/32"],
            "server_port": 51820,
            "server": "198.51.100.10"
        });
        store.outbound_sources.push(OutboundSource {
            id: "src_wg1".to_string(),
            enabled: true,
            source_type: "custom_json".to_string(),
            custom_json: wg_json.to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "src_wg2".to_string(),
            enabled: true,
            source_type: "custom_json".to_string(),
            custom_json: wg_json2.to_string(),
            ..Default::default()
        });
        store.sections.clear();
        store.sections.push(RoutingSection {
            id: "YouTube".to_string(),
            enabled: true,
            label: "YouTube".to_string(),
            action: "proxy".to_string(),
            outbound_source_refs: vec!["src_wg1".to_string()],
            user_domains: vec!["youtube.com".to_string()],
            excluded_protocol: vec!["quic".to_string()],
            geoip_codes: vec!["ru".to_string()],
            geosite_codes: vec!["google".to_string()],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            action: "proxy".to_string(),
            outbound_source_refs: vec!["src_wg2".to_string()],
            ..Default::default()
        });
        #[cfg(feature = "server-inbounds")]
        {
            store.servers.push(InboundServer {
                id: "vless_srv".to_string(),
                enabled: true,
                label: "Home".to_string(),
                protocol: "vless".to_string(),
                listen_port: 8443,
                server_uuid: "11111111-2222-3333-4444-555555555555".to_string(),
                routing_mode: "direct".to_string(),
                ..Default::default()
            });
            store.servers.push(InboundServer {
                id: "st_srv".to_string(),
                enabled: true,
                label: "Shadow".to_string(),
                protocol: "shadowtls".to_string(),
                listen_port: 9443,
                password: "pw".to_string(),
                routing_mode: "rules".to_string(),
                ..Default::default()
            });
        }

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile config");
        let outs = cfg["outbounds"].as_array().unwrap();
        assert!(!outs.iter().any(|o| o["type"] == "wireguard"));
        let endpoints = cfg["endpoints"].as_array().unwrap();
        let clients: Vec<_> = endpoints
            .iter()
            .filter(|ep| ep["type"] == "wireguard")
            .collect();
        assert_eq!(clients.len(), 1, "identical WG clients share an endpoint");
        assert_eq!(clients[0]["tag"], "WG-Alpha");
        assert_eq!(clients[0]["address"], json!(["10.0.0.2/32"]));
        assert_eq!(
            clients[0]["peers"],
            json!([{
                "address": "198.51.100.10",
                "port": 51820,
                "public_key": "PUB",
                "allowed_ips": ["0.0.0.0/0", "::/0"]
            }])
        );
        assert!(outs.iter().any(|o| {
            o["tag"] == "WG-Beta"
                && o["type"] == "selector"
                && o["outbounds"] == json!(["WG-Alpha"])
        }));

        let rules = cfg["route"]["rules"].as_array().unwrap();
        let doh_rule = rules
            .iter()
            .find(|r| {
                r["inbound"] == json!(["tproxy-in"])
                    && r["action"] == "reject"
                    && r["port"] == json!([443, 853])
            })
            .expect("global block_doh reject rule");
        assert_eq!(doh_rule["network"], json!(["tcp", "udp"]));
        let doh_cidrs = doh_rule["ip_cidr"].as_array().expect("ip_cidr array");
        assert!(doh_cidrs.contains(&json!("104.16.248.249/32")));
        assert!(doh_cidrs.contains(&json!("104.16.249.249/32")));
        #[cfg(feature = "server-inbounds")]
        assert!(
            rules
                .iter()
                .any(|r| { r["inbound"] == json!(["srv-vless_srv"]) && r["outbound"] == "direct" })
        );
        assert!(
            rules
                .iter()
                .any(|r| { r["inbound"] == json!(["tproxy-in"]) && r["outbound"] == "WG-Beta" })
        );
        assert!(
            !rules
                .iter()
                .any(|r| { r["outbound"] == "direct" && r["protocol"] == json!(["quic"]) })
        );
        assert!(rules.iter().any(|r| {
            r["type"] == "logical"
                && r["mode"] == "and"
                && r["outbound"] == "WG-Alpha"
                && r["rules"].as_array().is_some_and(|subs| {
                    subs.iter()
                        .any(|s| s["invert"] == true && s["protocol"] == json!(["quic"]))
                })
        }));

        #[cfg(feature = "server-inbounds")]
        {
            let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
            let idx_srv_dns = dns_rules
                .iter()
                .position(|r| {
                    r["server"] == "dns-remote"
                        && r["inbound"] == json!(["srv-vless_srv", "srv-st_srv-inner"])
                })
                .expect("server inbound real DNS rule before dns-fakeip");
            let idx_fakeip = dns_rules
                .iter()
                .position(|r| r["server"] == "dns-fakeip")
                .expect("dns-fakeip rule");
            assert!(idx_srv_dns < idx_fakeip);
        }

        let rule_sets = cfg["route"]["rule_set"].as_array().unwrap();
        assert!(rule_sets.iter().any(|rs| {
            rs["url"]
                .as_str()
                .is_some_and(|u| u.contains("MetaCubeX/meta-rules-dat/sing/geo/geoip/ru.srs"))
        }));
        assert!(rule_sets.iter().any(|rs| {
            rs["url"]
                .as_str()
                .is_some_and(|u| u.contains("MetaCubeX/meta-rules-dat/sing/geo/geosite/google.srs"))
        }));

        #[cfg(feature = "server-inbounds")]
        {
            let sub_plain =
                build_router_subscription_payload(&store, Some("127.0.0.1:1680"), "plain");
            assert!(sub_plain.contains("@192.168.1.205:8443"));
            assert!(!sub_plain.contains("@127.0.0.1"));
        }
    }

    #[test]
    fn test_fail_closed_auto_doh_private_relay_and_full_tunnel_reject() {
        let mut store = RouterStoreData::default();
        store.settings.routing_strategy = "full_tunnel".to_string();
        store.settings.default_tunnel_section = "sec_fc".to_string();
        store.sections = vec![RoutingSection {
            id: "sec_fc".to_string(),
            enabled: true,
            label: "FailClosed".to_string(),
            action: "proxy".to_string(),
            connection_type: "vless".to_string(),
            fail_policy: "block".to_string(),
            ..Default::default()
        }];
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile fail-closed cfg");
        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        assert!(dns_rules.iter().any(|r| {
            r["action"] == "predefined"
                && r["rcode"] == "NXDOMAIN"
                && r["domain_suffix"].as_array().is_some_and(|arr| {
                    arr.iter().any(|d| d == "mask.icloud.com")
                        && arr.iter().any(|d| d == "dns.google")
                })
        }));
        let route_rules = cfg["route"]["rules"].as_array().unwrap();
        assert!(
            route_rules
                .iter()
                .any(|r| { r["inbound"] == json!(["tproxy-in"]) && r["action"] == "reject" })
        );
    }

    #[test]
    fn test_excluded_domains_on_block_section_and_desync_udp_059_options() {
        let store = RouterStoreData {
            sections: vec![
                RoutingSection {
                    id: "sec_block".to_string(),
                    enabled: true,
                    label: "Block".to_string(),
                    action: "block".to_string(),
                    connection_type: "block".to_string(),
                    user_domains: vec!["ads.example.com".to_string()],
                    exclude_domains: vec![
                        "full:allow.ads.example.com".to_string(),
                        "keyword:goodword".to_string(),
                        "domain:ok.example.org".to_string(),
                    ],
                    ..Default::default()
                },
                RoutingSection {
                    id: "sec_desync_udp".to_string(),
                    enabled: true,
                    label: "DesyncUDP".to_string(),
                    action: "desync".to_string(),
                    connection_type: "desync".to_string(),
                    desync_preset: "tls_split".to_string(),
                    desync_udp_fake: true,
                    desync_udp_fake_payload: "0x0001".to_string(),
                    desync_udp_out_range: "2".to_string(),
                    desync_udp_keep_socket: "1".to_string(),
                    user_domains: vec!["allow.ads.example.com".to_string()],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile block+desync cfg");
        let rules = cfg["route"]["rules"].as_array().unwrap();
        assert!(
            !rules
                .iter()
                .any(|r| r["outbound"] == "direct" && r["domain_suffix"].is_array()),
            "block section excluded_domains must not emit premature outbound:direct rule"
        );
        let block_rule = rules
            .iter()
            .find(|r| r["outbound"] == "block")
            .expect("block logical rule");
        assert_eq!(block_rule["type"], "logical");
        assert_eq!(block_rule["mode"], "and");
        let sub_arr = block_rule["rules"].as_array().unwrap();
        assert!(sub_arr.iter().any(|sub| {
            sub["invert"] == json!(true)
                && sub["domain"] == json!(["allow.ads.example.com"])
                && sub["domain_keyword"] == json!(["goodword"])
                && sub["domain_suffix"] == json!(["ok.example.org"])
        }));
        let ob = cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "desync-sec-sec_desync_udp")
            .expect("desync-sec-sec_desync_udp outbound");
        assert_eq!(ob["udp_fake_payload"], "0x0001");
        assert_eq!(ob["udp_out_range"], json!(2));
        assert_eq!(ob["udp_keep_socket"], json!(true));
    }

    #[test]
    fn test_tcp_profile_propagation_and_source_tls_fragment_mode() {
        let mut store = RouterStoreData::default();
        store.settings.tcp_profile = "windows".to_string();
        store.outbound_sources = vec![OutboundSource {
            id: "src_vless".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@203.0.113.5:443?security=tls&sni=example.com#FragNode".to_string(),
            ],
            cached_nodes: vec![ParsedProxyNode {
                tag: "FragNode".to_string(),
                protocol: "vless".to_string(),
                server: "203.0.113.5".to_string(),
                server_port: 443,
                raw_uri: "vless://11111111-1111-1111-1111-111111111111@203.0.113.5:443?security=tls&sni=example.com#FragNode".to_string(),
                outbound_json: json!({
                    "type": "vless",
                    "tag": "FragNode",
                    "server": "203.0.113.5",
                    "server_port": 443,
                    "uuid": "11111111-1111-1111-1111-111111111111",
                    "tls": { "enabled": true, "server_name": "example.com" }
                }),
                ..Default::default()
            }],
            tls_fragment_mode: "tls_record".to_string(),
            ..Default::default()
        }];
        store.sections = vec![RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            action: "connection".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_vless".to_string()],
            match_all: true,
            ..Default::default()
        }];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile tcp_profile cfg");
        let obs = cfg["outbounds"].as_array().unwrap();
        let vless = obs
            .iter()
            .find(|o| o["type"] == "vless")
            .expect("vless outbound");
        assert_eq!(vless["tcp_profile"], "windows");
        assert_eq!(vless["tls"]["record_fragment"], json!(true));
        let direct = obs
            .iter()
            .find(|o| o["tag"] == "direct")
            .expect("direct outbound");
        assert!(direct.get("tcp_profile").is_none());

        store.outbound_sources[0].tls_fragment_mode = "tcp_fragment".to_string();
        store.outbound_sources[0].tcp_fragment_length = "24-48".to_string();
        store.outbound_sources[0].tcp_fragment_delay = "3".to_string();
        let cfg_tcp_frag =
            compile_core_config_with_wan6(&store, false).expect("compile tcp_fragment cfg");
        let obs2 = cfg_tcp_frag["outbounds"].as_array().unwrap();
        let vless2 = obs2
            .iter()
            .find(|o| o["type"] == "vless")
            .expect("vless outbound");
        assert_eq!(
            vless2["tcp_fragment"],
            json!({
                "enabled": true,
                "packets": "tlshello",
                "length": "24-48",
                "delay": "3ms"
            })
        );
    }

    #[test]
    fn test_dns_section_use_wan_ipv4_ipv6_ordering_and_udp_transport() {
        let wan = vec!["192.0.2.10".to_string(), "2001:db8::10".to_string()];
        let sec = RoutingSection {
            id: "dns_wan".to_string(),
            enabled: true,
            action: "dns".to_string(),
            connection_type: "dns".to_string(),
            routed_dns_type: "doh".to_string(),
            dns_use_wan: true,
            dns_servers: vec![],
            user_domains: vec!["corp.internal".to_string()],
            ..Default::default()
        };
        let (v4_only, wan_set4, has_explicit4) =
            resolve_section_dns_servers(&sec, &wan, false, "prefer_ipv4");
        assert!(!has_explicit4);
        assert_eq!(v4_only, vec!["192.0.2.10"]);
        assert!(wan_set4.contains("192.0.2.10"));

        let (v6_first, _, _) = resolve_section_dns_servers(&sec, &wan, true, "prefer_ipv6");
        assert_eq!(v6_first, vec!["2001:db8::10", "192.0.2.10"]);

        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "dual_stack".to_string();
        store.settings.dns_strategy = "prefer_ipv6".to_string();
        store.outbound_sources = vec![OutboundSource {
            id: "sub1".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            subscription_urls: vec!["https://sub.example.net/feed".to_string()],
            ..Default::default()
        }];
        store.sections = vec![RoutingSection {
            id: "dns_explicit_wan".to_string(),
            enabled: true,
            action: "dns".to_string(),
            connection_type: "dns".to_string(),
            routed_dns_type: "doh".to_string(),
            dns_use_wan: true,
            dns_servers: vec![],
            user_domains: vec!["lan.example".to_string()],
            ..Default::default()
        }];

        // Explicit `resolve_section_dns_servers` + `build_dns_server_entry` must emit `udp` when `dns_use_wan && !has_explicit`.
        let wan_srv = build_dns_server_entry(
            "dns-sec-dns_explicit_wan-1",
            "udp",
            &v6_first[0],
            Some("direct"),
        );
        assert_eq!(wan_srv["type"], "udp");
        assert_eq!(wan_srv["server"], "2001:db8::10");

        let cfg = compile_core_config_with_wan6(&store, true).expect("compile custom dns");
        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        let idx_sub = dns_rules
            .iter()
            .position(|r| {
                r["server"] == "dns-bootstrap" && r["domain"] == json!(["sub.example.net"])
            })
            .expect("subscription host routed to dns-bootstrap");
        let idx_fakeip = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-fakeip")
            .expect("dns-fakeip rule");
        assert!(idx_sub < idx_fakeip);
        assert!(
            dns_rules
                .iter()
                .any(|r| r["domain_suffix"] == json!(["lan.example"]))
        );
    }

    #[test]
    fn test_diag_proxy_in_emitted_when_proxy_section_exists_and_routes_ahead_of_rules() {
        let mut store = RouterStoreData::default();
        store.settings.routing_strategy = "split".to_string();
        store.settings.default_tunnel_section = "Main".to_string();
        store.outbound_sources = vec![OutboundSource {
            id: "src_vless".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@203.0.113.5:443?security=tls&sni=example.com#DiagNode".to_string(),
            ],
            cached_nodes: vec![
                make_test_vless_node("DiagNode", "203.0.113.5", 443, "11111111-1111-1111-1111-111111111111"),
            ],
            ..Default::default()
        }];
        store.sections = vec![RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            action: "connection".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_vless".to_string()],
            user_domains: vec!["example.com".to_string()],
            ..Default::default()
        }];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile split diag proxy");
        let inbounds = cfg["inbounds"].as_array().unwrap();
        assert!(inbounds.iter().any(|i| i["tag"] == "diag-proxy-in"));
        let rules = cfg["route"]["rules"].as_array().unwrap();
        let diag_idx = rules
            .iter()
            .position(|r| r["inbound"] == json!(["diag-proxy-in"]))
            .expect("diag-proxy-in rule");
        let domain_idx = rules
            .iter()
            .position(|r| r.get("domain").is_some() || r.get("domain_suffix").is_some())
            .expect("section domain rule");
        assert!(diag_idx < domain_idx);
        assert_ne!(rules[diag_idx]["outbound"], "direct");
        assert_ne!(rules[diag_idx]["outbound"], "block");
    }

    #[test]
    fn test_refilter_and_subnet_aliases_attach_to_route_only_and_respect_flags() {
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("tachyon_refilter_{}_{uniq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("community-subnets-refilter.lst"),
            "203.0.113.0/24\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("community-subnets-antifilter.lst"),
            "198.51.100.42\n2001:db8:2::/48\n",
        )
        .unwrap();

        let dir_str = dir.to_string_lossy().into_owned();
        let make_store = |comm_subnets: bool, with_subnets: Vec<String>| {
            let mut store = RouterStoreData::default();
            store.settings.routing_strategy = "split".to_string();
            store.settings.rulesets_dir = dir_str.clone();
            store.outbound_sources = vec![OutboundSource {
                id: "src_vless".to_string(),
                enabled: true,
                source_type: "proxy_links".to_string(),
                proxy_links: vec![
                    "vless://11111111-1111-1111-1111-111111111111@203.0.113.5:443?security=tls&sni=example.com#Node".to_string(),
                ],
                cached_nodes: vec![
                    make_test_vless_node("Node", "203.0.113.5", 443, "11111111-1111-1111-1111-111111111111"),
                ],
                ..Default::default()
            }];
            store.conditions = vec![TrafficCondition {
                id: "cond_ref".to_string(),
                enabled: true,
                name: "Refilter".to_string(),
                condition_type: "atomic".to_string(),
                community_lists: vec!["refilter".to_string(), "antifilter_community".to_string()],
                community_subnets: comm_subnets,
                rule_set_with_subnets: with_subnets,
                ..Default::default()
            }];
            store.sections = vec![RoutingSection {
                id: "Main".to_string(),
                enabled: true,
                action: "connection".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_vless".to_string()],
                condition_refs: vec!["cond_ref".to_string()],
                ..Default::default()
            }];
            store
        };

        let cfg_on = compile_core_config_with_wan6(&make_store(true, vec![]), true).unwrap();
        let rsets = cfg_on["route"]["rule_set"].as_array().unwrap();
        assert!(
            rsets
                .iter()
                .any(|rs| rs["tag"] == "builtin-refilter-subnets-ruleset" && rs["type"] == "local")
        );
        assert!(rsets.iter().any(|rs| {
            rs["tag"] == "builtin-antifilter-subnets-ruleset" && rs["type"] == "local"
        }));
        let route_str = serde_json::to_string(&cfg_on["route"]["rules"]).unwrap();
        assert!(route_str.contains("builtin-refilter-subnets-ruleset"));
        assert!(route_str.contains("builtin-antifilter-subnets-ruleset"));
        let dns_str = serde_json::to_string(&cfg_on["dns"]["rules"]).unwrap();
        assert!(!dns_str.contains("-subnets-ruleset"));

        let anti_json: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("community-subnets-antifilter-ruleset.json"))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            anti_json["rules"][0]["ip_cidr"],
            json!(["198.51.100.42/32", "2001:db8:2::/48"])
        );

        let cfg_off = compile_core_config_with_wan6(&make_store(false, vec![]), true).unwrap();
        let route_off_str = serde_json::to_string(&cfg_off["route"]["rules"]).unwrap();
        assert!(!route_off_str.contains("-subnets-ruleset"));

        let cfg_explicit =
            compile_core_config_with_wan6(&make_store(false, vec!["refilter".to_string()]), true)
                .unwrap();
        let route_exp_str = serde_json::to_string(&cfg_explicit["route"]["rules"]).unwrap();
        assert!(route_exp_str.contains("builtin-refilter-subnets-ruleset"));

        assert_eq!(
            canonical_community_subnet_service("ANTIFILTER_COMMUNITY"),
            "antifilter"
        );
        assert!(community_service_has_subnet_list("refilter"));
        assert!(community_subnet_url("roscomvpn_whitelist").is_some());
        assert!(!community_service_has_subnet_list("youtube"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_route_rule_dedup_and_protocol_outbound_schemas_v2() {
        let mut store = RouterStoreData::default();
        store.conditions.push(TrafficCondition {
            id: "cond_Zapret2".to_string(),
            enabled: true,
            name: "Youtube".to_string(),
            condition_type: "atomic".to_string(),
            community_lists: vec!["youtube".to_string(), "youtube_images".to_string()],
            ..Default::default()
        });
        store.sections = vec![
            RoutingSection {
                id: "Zapret2".to_string(),
                enabled: true,
                label: "Youtube".to_string(),
                action: "connection".to_string(),
                connection_type: "desync".to_string(),
                condition_refs: vec!["cond_Zapret2".to_string()],
                community_lists: vec!["youtube".to_string(), "youtube_images".to_string()],
                outbound_source_refs: vec!["Desync".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "Protos".to_string(),
                enabled: true,
                label: "Protocols".to_string(),
                action: "connection".to_string(),
                connection_type: "proxy".to_string(),
                user_domains: vec!["protos.example".to_string()],
                outbound_source_refs: vec![
                    "tw1".to_string(),
                    "tt1".to_string(),
                    "nv1".to_string(),
                    "any1".to_string(),
                    "sn1".to_string(),
                    "mq1".to_string(),
                    "oc1".to_string(),
                    "st1".to_string(),
                    "amz1".to_string(),
                ],
                ..Default::default()
            },
        ];
        store.outbound_sources = vec![
            OutboundSource {
                id: "Desync".to_string(),
                enabled: true,
                source_type: "desync".to_string(),
                desync_preset: "auto".to_string(),
                ..Default::default()
            },
            OutboundSource {
                id: "tw1".to_string(),
                enabled: true,
                source_type: "tewfai".to_string(),
                server: "tw.example.org".to_string(),
                tewfai_transport: "raw_tls".to_string(),
                uuid: "uuid-1".to_string(),
                ..Default::default()
            },
            OutboundSource {
                id: "tt1".to_string(),
                enabled: true,
                source_type: "trusttunnel".to_string(),
                server: "tt.example.org".to_string(),
                username: "u".to_string(),
                password: "p".to_string(),
                trusttunnel_quic: true,
                ..Default::default()
            },
            OutboundSource {
                id: "nv1".to_string(),
                enabled: true,
                source_type: "naive".to_string(),
                server: "nv.example.org".to_string(),
                username: "u".to_string(),
                password: "p".to_string(),
                ..Default::default()
            },
            OutboundSource {
                id: "any1".to_string(),
                enabled: true,
                source_type: "anytls".to_string(),
                server: "any.example.org".to_string(),
                password: "p".to_string(),
                ..Default::default()
            },
            OutboundSource {
                id: "sn1".to_string(),
                enabled: true,
                source_type: "snell".to_string(),
                server: "sn.example.org".to_string(),
                password: "psk_pw".to_string(),
                ..Default::default()
            },
            OutboundSource {
                id: "mq1".to_string(),
                enabled: true,
                source_type: "masque".to_string(),
                server: "162.159.198.2".to_string(),
                wg_private_key: "PRIV".to_string(),
                masque_public_key: "PUB".to_string(),
                ..Default::default()
            },
            OutboundSource {
                id: "oc1".to_string(),
                enabled: true,
                source_type: "openconnect".to_string(),
                server: "oc.example.org".to_string(),
                username: "u".to_string(),
                password: "p".to_string(),
                ..Default::default()
            },
            OutboundSource {
                id: "st1".to_string(),
                enabled: true,
                source_type: "shadowtls".to_string(),
                server: "st.example.org".to_string(),
                password: "p".to_string(),
                ..Default::default()
            },
            OutboundSource {
                id: "amz1".to_string(),
                enabled: true,
                source_type: "amnezia_config".to_string(),
                cached_nodes: vec![ParsedProxyNode {
                    tag: "awgconf-amz1".to_string(),
                    protocol: "wireguard".to_string(),
                    server: "198.51.100.11".to_string(),
                    server_port: 51820,
                    outbound_json: json!({
                        "type": "wireguard",
                        "tag": "awgconf-amz1",
                        "server": "198.51.100.11",
                        "server_port": 51820,
                        "private_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
                        "peer_public_key": "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=",
                        "local_address": ["10.8.2.2/32"],
                        "persistent_keepalive_interval": 25
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            },
        ];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile v2 config");
        assert_eq!(cfg["route"]["default_domain_resolver"], "dns-remote");

        let route_rules = cfg["route"]["rules"].as_array().unwrap();
        let resolve_yt_count = route_rules
            .iter()
            .filter(|r| {
                r.get("action").and_then(Value::as_str) == Some("resolve")
                    && r.get("rule_set") == Some(&json!(["trs-youtube", "trs-youtube_images"]))
            })
            .count();
        let desync_yt_count = route_rules
            .iter()
            .filter(|r| {
                r.get("outbound").and_then(Value::as_str) == Some("desync-Desync")
                    && r.get("rule_set") == Some(&json!(["trs-youtube", "trs-youtube_images"]))
            })
            .count();
        assert_eq!(resolve_yt_count, 1, "resolve rule must not duplicate");
        assert_eq!(desync_yt_count, 1, "desync rule must not duplicate");

        let outbounds = cfg["outbounds"].as_array().unwrap();
        let find_ob = |tag: &str| {
            outbounds
                .iter()
                .find(|o| o.get("tag").and_then(Value::as_str) == Some(tag))
                .unwrap_or_else(|| panic!("missing outbound {tag}"))
        };

        let tw = find_ob("tewfai-tw1");
        assert_eq!(tw["server_port"], 443);
        assert_eq!(tw["transport"], json!(["tcp"]));
        assert_eq!(tw["tls"]["enabled"], json!(true));

        let tt = find_ob("trusttunnel-tt1");
        assert_eq!(tt["server_port"], 443);
        assert_eq!(tt["quic"], json!(true));
        assert_eq!(tt["tls"]["enabled"], json!(true));

        let nv = find_ob("naive-nv1");
        assert_eq!(nv["server_port"], 443);
        assert_eq!(nv["tls"]["enabled"], json!(true));

        let any = find_ob("anytls-any1");
        assert_eq!(any["server_port"], 443);
        assert_eq!(any["tls"]["enabled"], json!(true));

        let sn = find_ob("snell-sn1");
        assert_eq!(sn["server_port"], 8388);
        assert_eq!(sn["version"], 4);
        assert_eq!(sn["psk"], "psk_pw");
        assert!(sn.get("password").is_none());

        let mq = find_ob("masque-mq1");
        assert_eq!(mq["profile"], "cloudflare");
        assert_eq!(mq["private_key"], "PRIV");
        assert_eq!(mq["public_key"], "PUB");

        let oc = find_ob("openconnect-oc1");
        assert_eq!(oc["flavor"], "anyconnect");
        assert_eq!(oc["dtls"], json!(true));
        assert_eq!(oc["tls"]["enabled"], json!(true));

        let st = find_ob("shadowtls-st1");
        assert_eq!(st["version"], 3);
        assert_eq!(st["tls"]["enabled"], json!(true));

        let endpoints = cfg["endpoints"].as_array().unwrap();
        let amz_ep = endpoints
            .iter()
            .find(|ep| ep.get("type").and_then(Value::as_str) == Some("wireguard"))
            .expect("amnezia wireguard endpoint");
        assert!(amz_ep.get("persistent_keepalive_interval").is_none());
        assert_eq!(amz_ep["peers"][0]["persistent_keepalive_interval"], 25);
    }

    #[test]
    fn test_sanitize_xhttp_float_and_string_ranges() {
        let mut outbounds = vec![
            json!({
                "type": "vless",
                "tag": "vless-xhttp",
                "transport": {
                    "type": "xhttp",
                    "mode": "auto",
                    "path": "/",
                    "sc_max_each_post_bytes": "1000000.0",
                    "sc_min_posts_interval_ms": 30.0,
                    "sc_stream_up_server_secs": "-1.0",
                    "x_padding_bytes": "100.0-1000.0",
                    "sc_max_buffered_posts": 30.0,
                    "sc_max_concurrent_posts": "16384-65536",
                    "xmux": {
                        "c_max_lifetime_ms": "60000",
                        "max_connections": "3",
                        "max_concurrency": "16-32",
                        "c_max_reuse_times": "64-128"
                    },
                    "extra": {
                        "scMaxEachPostBytes": 1000000.0,
                        "xmux": {
                            "maxConcurrency": { "from": 16.0, "to": 32.0 },
                            "hKeepAlivePeriod": 60.0
                        }
                    }
                }
            }),
            json!({
                "type": "vless",
                "tag": "vless-xhttp-legacy",
                "transport": {
                    "type": "xhttp",
                    "mode": "stream-one",
                    "path": "/stream",
                    "sc_max_concurrent_posts": "100.0",
                    "uplink_data_placement": "header",
                    "session_table": "hex",
                    "xmux": {
                        "c_max_lifetime_ms": "60000"
                    }
                }
            }),
        ];

        sanitize_xhttp_transports(&mut outbounds);

        let tr = &outbounds[0]["transport"];
        assert_eq!(tr["sc_max_each_post_bytes"], "1000000");
        assert_eq!(tr["sc_min_posts_interval_ms"].as_i64(), Some(30));
        assert_eq!(tr["sc_stream_up_server_secs"], "-1");
        assert_eq!(tr["x_padding_bytes"], "100-1000");
        assert_eq!(tr["sc_max_buffered_posts"].as_i64(), Some(30));
        assert!(tr.get("sc_max_concurrent_posts").is_none());
        assert!(tr["xmux"].get("c_max_lifetime_ms").is_none());
        assert!(tr["xmux"].get("max_concurrency").is_none());
        assert_eq!(tr["xmux"]["max_connections"], "3");
        assert_eq!(tr["xmux"]["c_max_reuse_times"], "64-128");
        assert_eq!(tr["extra"]["scMaxEachPostBytes"].as_i64(), Some(1_000_000));
        assert_eq!(tr["extra"]["xmux"]["maxConcurrency"], "16-32");
        assert_eq!(tr["extra"]["xmux"]["hKeepAlivePeriod"].as_i64(), Some(60));

        let legacy_tr = &outbounds[1]["transport"];
        assert_eq!(legacy_tr["sc_max_concurrent_posts"].as_i64(), Some(100));
        assert!(legacy_tr.get("uplink_data_placement").is_none());
        assert!(legacy_tr.get("session_table").is_none());
        assert!(legacy_tr.get("xmux").is_none());
    }

    #[test]
    fn test_sanitize_xhttp_zero_session_length_and_packet_encoding_none() {
        let mut outbounds = vec![
            json!({
                "type": "vless",
                "tag": "node-zero-session",
                "packet_encoding": "none",
                "transport": {
                    "type": "xhttp",
                    "mode": "auto",
                    "path": "/",
                    "session_length": "0",
                    "session_table": "hex",
                    "uplink_chunk_size": "0-0"
                }
            }),
            json!({
                "type": "vless",
                "tag": "node-small-session",
                "packet_encoding": "XUDP",
                "transport": {
                    "type": "xhttp",
                    "mode": "auto",
                    "path": "/",
                    "session_length": "2",
                    "session_table": "hex"
                }
            }),
            json!({
                "type": "vmess",
                "tag": "node-valid",
                "packet_encoding": "packetaddr",
                "transport": {
                    "type": "xhttp",
                    "mode": "auto",
                    "path": "/",
                    "session_length": "16-32",
                    "session_table": "hex",
                    "uplink_chunk_size": "64"
                }
            }),
        ];

        sanitize_xhttp_transports(&mut outbounds);
        sanitize_outbound_packet_encoding(&mut outbounds);

        assert!(outbounds[0].get("packet_encoding").is_none());
        assert!(outbounds[0]["transport"].get("session_length").is_none());
        assert!(outbounds[0]["transport"].get("session_table").is_none());
        assert!(outbounds[0]["transport"].get("uplink_chunk_size").is_none());

        assert_eq!(outbounds[1]["packet_encoding"], json!("xudp"));
        assert!(outbounds[1]["transport"].get("session_length").is_none());
        assert!(outbounds[1]["transport"].get("session_table").is_none());

        assert_eq!(outbounds[2]["packet_encoding"], json!("packetaddr"));
        assert_eq!(outbounds[2]["transport"]["session_length"], json!("16-32"));
        assert_eq!(outbounds[2]["transport"]["session_table"], json!("hex"));
        assert_eq!(outbounds[2]["transport"]["uplink_chunk_size"], json!("64"));
    }

    #[test]
    fn test_sanitize_dialer_fragments_and_compiled_cached_max_split() {
        let mut items = vec![
            json!({
                "type": "vless",
                "tag": "sub-frag",
                "fragment": {
                    "packets": "tls_hello",
                    "lengths": "20-40",
                    "delays": "5-15",
                    "max_split": "0-0"
                }
            }),
            json!({
                "type": "trojan",
                "tag": "sub-tcpfrag",
                "tcp_fragment": {
                    "maxSplit": 0,
                    "length": "0-60"
                }
            }),
            json!({
                "type": "vless",
                "tag": "sub-fm",
                "finalmask": {
                    "tcp": [{
                        "type": "fragment",
                        "settings": { "max_split": "0", "lengths": "10-20" }
                    }]
                }
            }),
            json!({
                "type": "openvpn",
                "tag": "ovpn-num",
                "fragment": 1300
            }),
        ];
        sanitize_dialer_fragments(&mut items);
        assert!(items[0]["fragment"].get("max_split").is_none());
        assert_eq!(items[0]["fragment"]["packets"], "tlshello");
        assert_eq!(items[0]["fragment"]["lengths"], "20-40");
        assert_eq!(items[0]["fragment"]["delays"], "5-15");
        assert!(items[1]["tcp_fragment"].get("maxSplit").is_none());
        assert!(items[1]["tcp_fragment"].get("max_split").is_none());
        assert_eq!(items[1]["tcp_fragment"]["length"], "1-60");
        assert!(
            items[2]["finalmask"]["tcp"][0]["settings"]
                .get("max_split")
                .is_none()
        );
        assert_eq!(
            items[2]["finalmask"]["tcp"][0]["settings"]["lengths"],
            "10-20"
        );
        assert_eq!(items[3]["fragment"], json!(1300));

        // Verify cached_nodes path via compile_core_config_with_wan6 and normalize_singbox_json_outbounds
        let parsed = normalize_singbox_json_outbounds(&[json!({
            "type": "vless",
            "tag": "frag-cached",
            "server": "frag-cached.example.org",
            "server_port": 443,
            "uuid": "11111111-1111-4111-8111-111111111111",
            "fragment": {
                "packets": "tls_hello",
                "lengths": "20-40",
                "delays": "5-15",
                "max_split": "0-0"
            }
        })]);
        assert_eq!(parsed.len(), 1);
        assert!(
            parsed[0].outbound_json["fragment"]
                .get("max_split")
                .is_none()
        );
        assert_eq!(parsed[0].outbound_json["fragment"]["packets"], "tlshello");

        let mut store = RouterStoreData::default();
        store.outbound_sources.push(OutboundSource {
            id: "src_frag".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            cached_nodes: vec![ParsedProxyNode {
                tag: "stale-frag".to_string(),
                protocol: "vless".to_string(),
                server: "stale-frag.example.org".to_string(),
                server_port: 443,
                country: String::new(),
                raw_uri: String::new(),
                outbound_json: json!({
                    "type": "vless",
                    "tag": "stale-frag",
                    "server": "stale-frag.example.org",
                    "server_port": 443,
                    "uuid": "11111111-1111-4111-8111-111111111111",
                    "fragment": {
                        "packets": "tls_hello",
                        "lengths": "20-40",
                        "delays": "5-15",
                        "max_split": "0-0"
                    }
                }),
            }],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            action: "connection".to_string(),
            outbound_source_refs: vec!["src_frag".to_string()],
            domains: vec!["example.org".to_string()],
            ..Default::default()
        });
        let compiled = compile_core_config_with_wan6(&store, false).expect("compile config");
        let ob = compiled["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["server"] == "stale-frag.example.org")
            .expect("compiled outbound");
        assert!(ob["fragment"].get("max_split").is_none());
        assert_eq!(ob["fragment"]["packets"], "tlshello");
    }

    #[test]
    fn test_sanitize_tewfai_bool_quic() {
        let mut outbounds = vec![
            json!({
                "type": "tewfai",
                "tag": "tf-bool-only",
                "quic": true
            }),
            json!({
                "type": "tewfai",
                "tag": "tf-bool-str-tr",
                "transport": "tcp",
                "quic": true
            }),
            json!({
                "type": "tewfai",
                "tag": "tf-bool-arr-dup",
                "transport": ["quic", "tcp"],
                "quic": true
            }),
            json!({
                "type": "tewfai",
                "tag": "tf-bool-false",
                "transport": ["tcp"],
                "quic": false
            }),
            json!({
                "type": "tewfai",
                "tag": "tf-obj-quic",
                "transport": ["quic", "tcp"],
                "quic": { "obfs": { "type": "salamander", "password": "pw" } }
            }),
        ];

        sanitize_tewfai_outbounds(&mut outbounds);

        assert!(outbounds[0].get("quic").is_none());
        assert_eq!(outbounds[0]["transport"], json!(["quic", "tcp"]));

        assert!(outbounds[1].get("quic").is_none());
        assert_eq!(outbounds[1]["transport"], json!(["tcp", "quic"]));

        assert!(outbounds[2].get("quic").is_none());
        assert_eq!(outbounds[2]["transport"], json!(["quic", "tcp"]));

        assert!(outbounds[3].get("quic").is_none());
        assert_eq!(outbounds[3]["transport"], json!(["tcp"]));

        assert_eq!(
            outbounds[4]["quic"],
            json!({ "obfs": { "type": "salamander", "password": "pw" } })
        );
    }

    #[test]
    fn test_tewfai_omits_username_and_dedupes_cloned_mixed_proxy_port() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(OutboundSource {
            id: "src_DeluxHost2_TewFai".to_string(),
            enabled: true,
            source_type: "tewfai".to_string(),
            server: "tw.example.org".to_string(),
            server_port: 8443,
            username: "11111111-2222-3333-4444-555555555555".to_string(),
            password: "psk".to_string(),
            ..Default::default()
        });
        let base_sec = RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            connection_type: "proxy".to_string(),
            action: "connection".to_string(),
            outbound_source_refs: vec!["src_DeluxHost2_TewFai".to_string()],
            mixed_proxy_enabled: true,
            mixed_proxy_port: 1088,
            ..Default::default()
        };
        let mut clone_sec = base_sec.clone();
        clone_sec.id = "Main_copy".to_string();
        clone_sec.label = "Main (Copy)".to_string();
        store.sections = vec![base_sec, clone_sec];

        let cfg = compile_core_config(&store).expect("compile core config");
        let tw = cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "tewfai-src_DeluxHost2_TewFai")
            .expect("tewfai outbound");
        assert!(
            tw.get("username").is_none(),
            "tewfai outbound must never emit unknown field 'username'"
        );
        assert_eq!(tw["uuid"], "11111111-2222-3333-4444-555555555555");

        let mixed_1088: Vec<&Value> = cfg["inbounds"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["listen_port"] == 1088)
            .collect();
        assert_eq!(
            mixed_1088.len(),
            1,
            "cloned section must not emit duplicate mixed inbound on port 1088"
        );
        assert_eq!(mixed_1088[0]["tag"], "mixed-sec-Main");
    }

    #[test]
    fn test_section_balancer_settings_and_regex_filters() {
        let mut store = RouterStoreData::default();
        let lte_fi = "vless://11111111-1111-1111-1111-111111111111@203.0.113.10:443#%F0%9F%87%AB%F0%9F%87%AE%20%F0%9F%8E%AE%20%E2%AD%90%200.1X%20-%20LTE%20%E2%84%96134%20-%20Hysteria2";
        let lte_ch = "vless://22222222-2222-2222-2222-222222222222@203.0.113.11:443#%F0%9F%87%A8%F0%9F%87%AD%20%E2%9A%A1%20%E2%AD%90%200.1X%20-%20LTE%20%E2%84%96136%20-%20%D0%A8%D0%B2%D0%B5%D0%B9%D1%86%D0%B0%D1%80%D0%B8%D1%8F";
        let ru_node = "vless://33333333-3333-3333-3333-333333333333@203.0.113.12:443#%F0%9F%87%B7%F0%9F%87%BA%20%D0%A0%D0%BE%D1%81%D1%81%D0%B8%D1%8F";
        let by_node = "vless://44444444-4444-4444-4444-444444444444@203.0.113.13:443#%F0%9F%87%A7%F0%9F%87%BE%20%D0%91%D0%B5%D0%BB%D0%B0%D1%80%D1%83%D1%81%D1%8C";
        let ee_ok = "vless://55555555-5555-5555-5555-555555555555@203.0.113.14:443#%F0%9F%87%AA%F0%9F%87%AA%20%D0%AD%D1%81%D1%82%D0%BE%D0%BD%D0%B8%D1%8F";
        let fi_ok = "vless://66666666-6666-6666-6666-666666666666@203.0.113.15:443#%F0%9F%87%AB%F0%9F%87%AE%20%D0%A4%D0%B8%D0%BD%D0%BB%D1%8F%D0%BD%D0%B4%D0%B8%D1%8F";
        let de_ok = "hysteria2://pass@203.0.113.16:8443?insecure=1#%F0%9F%87%A9%F0%9F%87%AA%20%D0%93%D0%B5%D1%80%D0%BC%D0%B0%D0%BD%D0%B8%D1%8F%20%232";

        store.outbound_sources.push(OutboundSource {
            id: "sub_main".to_string(),
            enabled: true,
            source_type: "urls".to_string(),
            proxy_links: vec![
                lte_fi.to_string(),
                lte_ch.to_string(),
                ru_node.to_string(),
                by_node.to_string(),
                ee_ok.to_string(),
                fi_ok.to_string(),
                de_ok.to_string(),
            ],
            cached_nodes: vec![
                make_test_vless_node(
                    "🇫🇮 🎮 ⭐ 0.1X - LTE №134 - Hysteria2",
                    "203.0.113.10",
                    443,
                    "11111111-1111-1111-1111-111111111111",
                ),
                make_test_vless_node(
                    "🇨🇭 ⚡ ⭐ 0.1X - LTE №136 - Швейцария",
                    "203.0.113.11",
                    443,
                    "22222222-2222-2222-2222-222222222222",
                ),
                make_test_vless_node(
                    "🇷🇺 Россия",
                    "203.0.113.12",
                    443,
                    "33333333-3333-3333-3333-333333333333",
                ),
                make_test_vless_node(
                    "🇧🇾 Беларусь",
                    "203.0.113.13",
                    443,
                    "44444444-4444-4444-4444-444444444444",
                ),
                make_test_vless_node(
                    "🇪🇪 Эстония",
                    "203.0.113.14",
                    443,
                    "55555555-5555-5555-5555-555555555555",
                ),
                make_test_vless_node(
                    "🇫🇮 Финляндия",
                    "203.0.113.15",
                    443,
                    "66666666-6666-6666-6666-666666666666",
                ),
                make_test_hy2_node("🇩🇪 Германия #2", "203.0.113.16", 8443, "pass"),
            ],
            ..Default::default()
        });

        store.balancers.push(BalancerConfig {
            id: "bal_auto_Main".to_string(),
            enabled: true,
            name: "Main Auto".to_string(),
            balancer_type: "urltest".to_string(),
            ..Default::default()
        });
        store.balancers.push(BalancerConfig {
            id: "bal_regex_meta".to_string(),
            enabled: true,
            name: "Meta Regex".to_string(),
            balancer_type: "urltest".to_string(),
            filter_mode: "exclude".to_string(),
            exclude_regex: vec![r"0\.1X.*LTE".to_string(), r"^🇷🇺".to_string()],
            ..Default::default()
        });
        store.balancers.push(BalancerConfig {
            id: "bal_override_disabled".to_string(),
            enabled: true,
            name: "Global Filtered".to_string(),
            balancer_type: "urltest".to_string(),
            filter_mode: "exclude".to_string(),
            exclude_regex: vec!["LTE|BY".to_string()],
            ..Default::default()
        });
        store.balancers.push(BalancerConfig {
            id: "bal_proto_exc".to_string(),
            enabled: true,
            name: "Proto Exc".to_string(),
            balancer_type: "urltest".to_string(),
            ..Default::default()
        });
        store.balancers.push(BalancerConfig {
            id: "bal_all_excluded".to_string(),
            enabled: true,
            name: "All Excluded Fallback".to_string(),
            balancer_type: "urltest".to_string(),
            ..Default::default()
        });

        let bs = json!({
            "bal_auto_Main": {
                "filter_mode": "exclude",
                "detect_server_country": "flag_emoji",
                "exclude_countries": ["RU", "BY", "UA"],
                "exclude_regex": ["LTE", "lte"]
            },
            "bal_override_disabled": {
                "filter_mode": "disabled"
            },
            "bal_proto_exc": {
                "filter_mode": "exclude",
                "exclude_proxy_parameters": "1",
                "exclude_protocols": ["hysteria2"]
            },
            "bal_all_excluded": {
                "filter_mode": "include",
                "include_regex": ["NEVER_MATCHES_ANYTHING"]
            }
        })
        .to_string();

        store.sections.push(RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            action: "connection".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["sub_main".to_string()],
            balancer_refs: vec![
                "bal_auto_Main".to_string(),
                "bal_regex_meta".to_string(),
                "bal_override_disabled".to_string(),
                "bal_proto_exc".to_string(),
                "bal_all_excluded".to_string(),
            ],
            balancer_settings: bs,
            match_all: true,
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile core config");
        let obs = cfg["outbounds"].as_array().expect("outbounds array");
        let find_bal_outs = |bal_tag: &str| -> Vec<String> {
            obs.iter().find(|o| o["tag"] == bal_tag).expect(bal_tag)["outbounds"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        };

        let auto_outs = find_bal_outs("bal-Main-bal_auto_Main");
        assert!(
            !auto_outs
                .iter()
                .any(|t| t.contains("LTE") || t.contains("Россия") || t.contains("Беларусь")),
            "LTE nodes and RU/BY countries must be excluded from bal-Main-bal_auto_Main: {auto_outs:?}"
        );
        assert_eq!(
            auto_outs,
            vec![
                "🇪🇪 Эстония".to_string(),
                "🇫🇮 Финляндия".to_string(),
                "🇩🇪 Германия #2".to_string(),
            ]
        );

        let meta_outs = find_bal_outs("bal-Main-bal_regex_meta");
        assert!(
            !meta_outs
                .iter()
                .any(|t| t.contains("LTE") || t.contains("Россия"))
        );
        assert!(meta_outs.iter().any(|t| t.contains("Беларусь")));

        let disabled_outs = find_bal_outs("bal-Main-bal_override_disabled");
        assert_eq!(
            disabled_outs.len(),
            7,
            "section disabled override must keep all 7 nodes"
        );

        let proto_outs = find_bal_outs("bal-Main-bal_proto_exc");
        assert!(!proto_outs.iter().any(|t| t.contains("Германия #2")));
        assert_eq!(proto_outs.len(), 6);

        let fallback_outs = find_bal_outs("bal-Main-bal_all_excluded");
        assert_eq!(
            fallback_outs,
            vec!["block".to_string()],
            "non-empty filter matching zero nodes must not leak unfiltered candidate pool: {fallback_outs:?}"
        );
    }

    #[test]
    fn test_compile_core_config_normalizes_legacy_panic_log_level_to_fatal() {
        let mut store = RouterStoreData::default();
        store.settings.log_level = "panic".to_string();
        let cfg = compile_core_config(&store).expect("compile core config");
        assert_eq!(cfg["log"]["level"], "fatal");
    }

    #[test]
    fn test_priority_balancer_respects_outbound_group_levels_order() {
        let mut store = RouterStoreData::default();
        store.sections.clear();
        store.balancers.clear();
        store.outbound_groups.clear();
        store.outbound_sources = vec![crate::store::OutboundSource {
            id: "src_pool".to_string(),
            enabled: true,
            name: "Pool".to_string(),
            source_type: "manual".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@1.1.1.1:443#Alpha".to_string(),
                "vless://22222222-2222-2222-2222-222222222222@2.2.2.2:443#Beta".to_string(),
            ],
            cached_nodes: vec![
                make_test_vless_node(
                    "Alpha",
                    "1.1.1.1",
                    443,
                    "11111111-1111-1111-1111-111111111111",
                ),
                make_test_vless_node(
                    "Beta",
                    "2.2.2.2",
                    443,
                    "22222222-2222-2222-2222-222222222222",
                ),
            ],
            ..Default::default()
        }];
        store.outbound_groups = vec![
            crate::store::OutboundGroup {
                id: "primary".to_string(),
                enabled: true,
                name: "Primary".to_string(),
                source_refs: vec!["src_pool".to_string()],
                filter_mode: "include".to_string(),
                include_servers: vec!["Alpha".to_string()],
                ..Default::default()
            },
            crate::store::OutboundGroup {
                id: "backup".to_string(),
                enabled: true,
                name: "Backup".to_string(),
                source_refs: vec!["src_pool".to_string()],
                filter_mode: "include".to_string(),
                include_servers: vec!["Beta".to_string()],
                ..Default::default()
            },
        ];
        store.balancers = vec![
            crate::store::BalancerConfig {
                id: "bal_prio".to_string(),
                enabled: true,
                name: "Priority".to_string(),
                balancer_type: "priority".to_string(),
                mode: "priority".to_string(),
                ..Default::default()
            },
            crate::store::BalancerConfig {
                id: "bal_srv".to_string(),
                enabled: true,
                name: "ServerPriority".to_string(),
                balancer_type: "priority".to_string(),
                mode: "priority".to_string(),
                ..Default::default()
            },
            crate::store::BalancerConfig {
                id: "bal_chain".to_string(),
                enabled: true,
                name: "ChainPriority".to_string(),
                balancer_type: "priority".to_string(),
                mode: "priority".to_string(),
                outbound_group_levels: vec!["sub_urltest".to_string(), "direct".to_string()],
                ..Default::default()
            },
            crate::store::BalancerConfig {
                id: "sub_urltest".to_string(),
                enabled: true,
                name: "FastPool".to_string(),
                balancer_type: "urltest".to_string(),
                mode: "least_test".to_string(),
                ..Default::default()
            },
        ];
        store.sections.push(RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_group_refs: vec!["backup".to_string(), "primary".to_string()],
            outbound_group_levels: vec!["srv:Beta".to_string(), "direct".to_string()],
            balancer_refs: vec!["bal_prio".to_string(), "bal_srv".to_string()],
            balancer_settings: r#"{"bal_prio":{"outbound_group_levels":["primary","backup"]}}"#
                .to_string(),
            user_domains: vec!["example.com".to_string()],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "Main2".to_string(),
            enabled: true,
            label: "Main2".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_group_refs: vec!["backup".to_string(), "primary".to_string()],
            balancer_refs: vec!["bal_chain".to_string(), "sub_urltest".to_string()],
            user_domains: vec!["example.org".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile core config");
        let outs = cfg["outbounds"].as_array().expect("outbounds array");
        let find_bal_outs = |tag: &str| -> Vec<String> {
            outs.iter()
                .find(|o| o.get("tag").and_then(Value::as_str) == Some(tag))
                .and_then(|o| o.get("outbounds"))
                .and_then(Value::as_array)
                .unwrap_or_else(|| panic!("missing balancer outbound {tag}"))
                .iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        };

        assert_eq!(
            find_bal_outs("bal-Main-bal_prio"),
            vec!["Alpha".to_string(), "Beta".to_string()]
        );
        assert_eq!(
            find_bal_outs("bal-Main-bal_srv"),
            vec!["Beta".to_string(), "direct".to_string()]
        );
        assert_eq!(
            find_bal_outs("bal-Main2-bal_chain"),
            vec!["bal-Main2-sub_urltest".to_string(), "direct".to_string()]
        );

        let find_bal_tiers = |tag: &str| -> Value {
            outs.iter()
                .find(|o| o.get("tag").and_then(Value::as_str) == Some(tag))
                .and_then(|o| o.pointer("/balancer/tiers"))
                .cloned()
                .unwrap_or(Value::Null)
        };
        assert_eq!(
            find_bal_tiers("bal-Main-bal_prio"),
            json!([["Alpha"], ["Beta"]])
        );
        assert_eq!(
            find_bal_tiers("bal-Main-bal_srv"),
            json!([["Beta"], ["direct"]])
        );
        assert_eq!(
            find_bal_tiers("bal-Main2-bal_chain"),
            json!([["bal-Main2-sub_urltest"], ["direct"]])
        );

        let (ut_cache, prio_cache) = build_section_balancer_cache(&store, "Main");
        let prio_entry = &prio_cache["bal-Main-bal_prio"];
        assert_eq!(prio_entry["outbounds"], json!(["Alpha", "Beta"]));
        assert_eq!(
            prio_entry["levels"],
            json!([
                {
                    "id": "primary",
                    "displayName": "Primary",
                    "order": 0,
                    "direct": false,
                    "outbounds": ["Alpha"]
                },
                {
                    "id": "backup",
                    "displayName": "Backup",
                    "order": 1,
                    "direct": false,
                    "outbounds": ["Beta"]
                }
            ])
        );
        let (ut_cache2, prio_cache2) = build_section_balancer_cache(&store, "Main2");
        assert_eq!(
            ut_cache2["bal-Main2-sub_urltest"]["outbounds"],
            json!(["Beta", "Alpha"])
        );
        assert_eq!(
            prio_cache2["bal-Main2-bal_chain"]["levels"][0]["displayName"],
            "FastPool"
        );
        assert!(ut_cache.as_object().unwrap().is_empty());
    }

    #[test]
    fn test_priority_tiers_multi_node_group_and_awg_content_padding_addition() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(OutboundSource {
            id: "src_pool".to_string(),
            enabled: true,
            source_type: "links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@1.1.1.1:443#NodeA1".to_string(),
                "vless://22222222-2222-2222-2222-222222222222@2.2.2.2:443#NodeA2".to_string(),
                "vless://33333333-3333-3333-3333-333333333333@3.3.3.3:443#NodeB1".to_string(),
            ],
            cached_nodes: vec![
                make_test_vless_node(
                    "NodeA1",
                    "1.1.1.1",
                    443,
                    "11111111-1111-1111-1111-111111111111",
                ),
                make_test_vless_node(
                    "NodeA2",
                    "2.2.2.2",
                    443,
                    "22222222-2222-2222-2222-222222222222",
                ),
                make_test_vless_node(
                    "NodeB1",
                    "3.3.3.3",
                    443,
                    "33333333-3333-3333-3333-333333333333",
                ),
            ],
            ..Default::default()
        });
        store.outbound_groups = vec![
            crate::store::OutboundGroup {
                id: "tier_a".to_string(),
                enabled: true,
                name: "TierA".to_string(),
                source_refs: vec!["src_pool".to_string()],
                filter_mode: "include".to_string(),
                include_servers: vec!["NodeA1".to_string(), "NodeA2".to_string()],
                ..Default::default()
            },
            crate::store::OutboundGroup {
                id: "tier_b".to_string(),
                enabled: true,
                name: "TierB".to_string(),
                source_refs: vec!["src_pool".to_string()],
                filter_mode: "include".to_string(),
                include_servers: vec!["NodeB1".to_string()],
                ..Default::default()
            },
        ];
        store.balancers = vec![crate::store::BalancerConfig {
            id: "bal_prio".to_string(),
            enabled: true,
            name: "Priority".to_string(),
            balancer_type: "priority".to_string(),
            mode: "priority".to_string(),
            outbound_group_levels: vec!["tier_a".to_string(), "tier_b".to_string()],
            ..Default::default()
        }];
        store.sections.push(RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_group_refs: vec!["tier_a".to_string(), "tier_b".to_string()],
            balancer_refs: vec!["bal_prio".to_string()],
            user_domains: vec!["example.com".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile core config");
        let bal_obj = cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o.get("tag").and_then(Value::as_str) == Some("bal-Main-bal_prio"))
            .expect("priority balancer");
        assert_eq!(bal_obj["outbounds"], json!(["NodeA1", "NodeA2", "NodeB1"]));
        assert_eq!(
            bal_obj["balancer"]["tiers"],
            json!([["NodeA1", "NodeA2"], ["NodeB1"]])
        );
    }

    #[test]
    fn test_priority_fastest_policy_toggles_change_compiled_config() {
        let build_with = |pick_fastest: bool, switch_to_faster: bool| {
            let mut store = RouterStoreData::default();
            store.outbound_sources.push(OutboundSource {
                id: "src_pool".to_string(),
                enabled: true,
                source_type: "links".to_string(),
                proxy_links: vec![
                    "vless://11111111-1111-1111-1111-111111111111@1.1.1.1:443#Alpha".to_string(),
                    "vless://22222222-2222-2222-2222-222222222222@2.2.2.2:443#Beta".to_string(),
                    "vless://33333333-3333-3333-3333-333333333333@3.3.3.3:443#Spare".to_string(),
                ],
                cached_nodes: vec![
                    make_test_vless_node(
                        "Alpha",
                        "1.1.1.1",
                        443,
                        "11111111-1111-1111-1111-111111111111",
                    ),
                    make_test_vless_node(
                        "Beta",
                        "2.2.2.2",
                        443,
                        "22222222-2222-2222-2222-222222222222",
                    ),
                    make_test_vless_node(
                        "Spare",
                        "3.3.3.3",
                        443,
                        "33333333-3333-3333-3333-333333333333",
                    ),
                ],
                ..Default::default()
            });
            store.outbound_groups = vec![
                crate::store::OutboundGroup {
                    id: "tier_1".to_string(),
                    enabled: true,
                    name: "Tier1".to_string(),
                    source_refs: vec!["src_pool".to_string()],
                    filter_mode: "include".to_string(),
                    include_servers: vec!["Alpha".to_string(), "Beta".to_string()],
                    ..Default::default()
                },
                crate::store::OutboundGroup {
                    id: "tier_2".to_string(),
                    enabled: true,
                    name: "Tier2".to_string(),
                    source_refs: vec!["src_pool".to_string()],
                    filter_mode: "include".to_string(),
                    include_servers: vec!["Spare".to_string()],
                    ..Default::default()
                },
            ];
            store.balancers = vec![crate::store::BalancerConfig {
                id: "bal_prio".to_string(),
                enabled: true,
                name: "Priority".to_string(),
                balancer_type: "priority".to_string(),
                mode: "priority".to_string(),
                pick_fastest,
                switch_to_faster_same_priority: switch_to_faster,
                outbound_group_levels: vec!["tier_1".to_string(), "tier_2".to_string()],
                ..Default::default()
            }];
            store.sections.push(RoutingSection {
                id: "Main".to_string(),
                enabled: true,
                label: "Main".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_group_refs: vec!["tier_1".to_string(), "tier_2".to_string()],
                balancer_refs: vec!["bal_prio".to_string()],
                user_domains: vec!["example.com".to_string()],
                ..Default::default()
            });

            let cfg = compile_core_config(&store).expect("compile core config");
            cfg["outbounds"]
                .as_array()
                .unwrap()
                .iter()
                .find(|o| o.get("tag").and_then(Value::as_str) == Some("bal-Main-bal_prio"))
                .cloned()
                .expect("priority balancer")
        };

        let strict = build_with(false, false);
        assert_eq!(strict["mode"], json!("priority"));
        assert_eq!(strict["tolerance"], json!(50));
        assert_eq!(
            strict["balancer"]["tiers"],
            json!([["Alpha", "Beta"], ["Spare"]])
        );

        let initial_fastest = build_with(true, false);
        assert_eq!(initial_fastest["mode"], json!("least_test"));
        assert_eq!(initial_fastest["tolerance"], json!(65535));
        assert_eq!(
            initial_fastest["balancer"]["tiers"],
            json!([["Alpha", "Beta"], ["Spare"]])
        );

        let adaptive_fastest = build_with(true, true);
        assert_eq!(adaptive_fastest["mode"], json!("least_test"));
        assert_eq!(adaptive_fastest["tolerance"], json!(50));
        assert_eq!(
            adaptive_fastest["balancer"]["tiers"],
            json!([["Alpha", "Beta"], ["Spare"]])
        );
    }

    #[test]
    fn test_remote_rulesets_use_http_client_without_download_detour() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(OutboundSource {
            id: "src_1".to_string(),
            enabled: true,
            source_type: "links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@1.1.1.1:443#Node".to_string(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "Node",
                "1.1.1.1",
                443,
                "11111111-1111-1111-1111-111111111111",
            )],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_1".to_string()],
            community_lists: vec!["youtube".to_string()],
            geoip_codes: vec!["ru".to_string()],
            geosite_codes: vec!["category-ads-all".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile core config");
        let rule_sets = cfg["route"]["rule_set"]
            .as_array()
            .expect("route.rule_set array");
        assert!(!rule_sets.is_empty());
        for rs in rule_sets {
            if rs.get("type").and_then(Value::as_str) == Some("remote") {
                assert!(
                    rs.get("download_detour").is_none(),
                    "unexpected deprecated download_detour in {rs}"
                );
                assert_eq!(
                    rs.get("http_client").and_then(Value::as_str),
                    Some(DIRECT_DOWNLOAD_HTTP_CLIENT_TAG)
                );
            }
        }
        assert_eq!(
            cfg["http_clients"],
            json!([{
                "tag": DIRECT_DOWNLOAD_HTTP_CLIENT_TAG,
                "detour": "direct"
            }])
        );
        assert_eq!(
            cfg["route"]["default_http_client"],
            json!(DIRECT_DOWNLOAD_HTTP_CLIENT_TAG)
        );
    }

    #[test]
    fn test_download_lists_via_proxy_routes_http_client_and_mixed_in_and_uses_initial_path() {
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let tmp_dir = std::env::temp_dir().join(format!("tachyon_cfg_lists_px_{uniq}"));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let trs_path = tmp_dir.join("ru_whitelist.trs");
        std::fs::write(
            &trs_path,
            b"TSRS\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00",
        )
        .unwrap();
        let community_yt = tmp_dir.join("community-youtube.trs");
        std::fs::write(
            &community_yt,
            b"TSRS\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00",
        )
        .unwrap();

        let mut store = RouterStoreData::default();
        store.settings.rulesets_dir = tmp_dir.to_string_lossy().into_owned();
        store.settings.download_lists_via_proxy = true;
        // Stale/empty section reference must fall back to the active VPN section
        store.settings.download_lists_via_proxy_section = "Main".to_string();
        store.outbound_sources.push(OutboundSource {
            id: "src_vpn".to_string(),
            enabled: true,
            source_type: "links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@1.1.1.1:443#Node".to_string(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "Node",
                "1.1.1.1",
                443,
                "11111111-1111-1111-1111-111111111111",
            )],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "bypass".to_string(),
            enabled: true,
            label: "Bypass".to_string(),
            action: "direct".to_string(),
            connection_type: "direct".to_string(),
            community_lists: vec!["ru_whitelist".to_string()],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "vpn".to_string(),
            enabled: true,
            label: "vpn".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_vpn".to_string()],
            community_lists: vec!["youtube".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile core config");
        let expected_vpn_out = resolve_section_outbound_tags(&store)
            .get("vpn")
            .cloned()
            .expect("vpn outbound tag");
        assert_ne!(expected_vpn_out, "direct");
        assert_eq!(
            cfg["http_clients"],
            json!([{
                "tag": DIRECT_DOWNLOAD_HTTP_CLIENT_TAG,
                "detour": expected_vpn_out
            }])
        );
        assert!(
            cfg["inbounds"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["tag"] == "download-lists-mixed-in"),
            "download-lists-mixed-in inbound must be emitted when download_lists_via_proxy is enabled"
        );
        let rules = cfg["route"]["rules"].as_array().unwrap();
        let dl_rule = rules
            .iter()
            .find(|r| {
                r.get("inbound")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| arr.iter().any(|x| x == "download-lists-mixed-in"))
            })
            .expect("download-lists-mixed-in route rule");
        assert_eq!(dl_rule["outbound"], json!(expected_vpn_out));

        let rs_whitelist = cfg["route"]["rule_set"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["tag"] == "trs-ru_whitelist")
            .expect("trs-ru_whitelist rule_set");
        assert_eq!(
            rs_whitelist["initial_path"],
            json!(trs_path.to_string_lossy().replace('\\', "/"))
        );

        let rs_yt = cfg["route"]["rule_set"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["tag"] == "trs-youtube")
            .expect("trs-youtube rule_set");
        assert_eq!(
            rs_yt["initial_path"],
            json!(community_yt.to_string_lossy().replace('\\', "/"))
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_server_tls_cert_key_paths_use_server_id_not_label() {
        let hy2 = InboundServer {
            id: "srv_hy2".to_string(),
            enabled: true,
            label: "Мой Hysteria2 Сервер!".to_string(),
            protocol: "hysteria2".to_string(),
            listen_port: 8443,
            password: "secret".to_string(),
            ..Default::default()
        };
        assert!(server_requires_tls(&hy2));
        let (cert, key) = server_tls_cert_key_paths(&hy2);
        assert_eq!(cert, "/etc/tachyon/server-certs/srv_hy2.crt");
        assert_eq!(key, "/etc/tachyon/server-certs/srv_hy2.key");

        let built = build_inbound_servers(&hy2);
        assert_eq!(built.len(), 1);
        assert_eq!(
            built[0]["tls"]["certificate_path"],
            "/etc/tachyon/server-certs/srv_hy2.crt"
        );
        assert_eq!(
            built[0]["tls"]["key_path"],
            "/etc/tachyon/server-certs/srv_hy2.key"
        );

        let awg = InboundServer {
            id: "srv_awg".to_string(),
            enabled: true,
            protocol: "awg".to_string(),
            ..Default::default()
        };
        assert!(!server_requires_tls(&awg));

        let reality = InboundServer {
            id: "srv_rel".to_string(),
            enabled: true,
            protocol: "vless".to_string(),
            security: "reality".to_string(),
            ..Default::default()
        };
        assert!(!server_requires_tls(&reality));
    }

    #[test]
    fn test_awg31_ini_import_preserves_flags_timers_and_keepalive_range() {
        let mut store = RouterStoreData::default();
        store.balancers.clear();
        store.sections.clear();
        store.conditions.clear();
        store.outbound_sources = vec![
            OutboundSource {
                id: "src_awg31_main".to_string(),
                enabled: true,
                name: "AWG31 Main".to_string(),
                source_type: "amnezia_config".to_string(),
                cached_nodes: vec![ParsedProxyNode {
                    tag: "awgconf-src_awg31_main".to_string(),
                    protocol: "wireguard".to_string(),
                    server: "198.51.100.10".to_string(),
                    server_port: 51820,
                    outbound_json: json!({
                        "type": "wireguard",
                        "tag": "awgconf-src_awg31_main",
                        "server": "198.51.100.10",
                        "server_port": 51820,
                        "private_key": "cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ=",
                        "peer_public_key": "QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI=",
                        "local_address": ["10.8.0.2/32"],
                        "header_protection_key": "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=",
                        "random_trailers": true,
                        "content_padding_addition": "10-100",
                        "rekey_after_time": "100-120",
                        "rekey_timeout": "3-7",
                        "reject_after_time": "150-180",
                        "keepalive_timeout": "5-15",
                        "max_handshake_attempts": "15-20",
                        "persistent_keepalive_interval": "25-35"
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            },
            OutboundSource {
                id: "src_awg31_ctrl".to_string(),
                enabled: true,
                name: "AWG31 Ctrl".to_string(),
                source_type: "amnezia_config".to_string(),
                cached_nodes: vec![ParsedProxyNode {
                    tag: "awgconf-src_awg31_ctrl".to_string(),
                    protocol: "wireguard".to_string(),
                    server: "198.51.100.11".to_string(),
                    server_port: 51820,
                    outbound_json: json!({
                        "type": "wireguard",
                        "tag": "awgconf-src_awg31_ctrl",
                        "server": "198.51.100.11",
                        "server_port": 51820,
                        "private_key": "REVEREVEVEREVEVEREVEVEREVEVEREVEVEREVEVEREU=",
                        "peer_public_key": "RUVFRUVFRUVFRUVFRUVFRUVFRUVFRUVFRUVFRUVFRUU=",
                        "local_address": ["10.8.0.3/32"],
                        "disable_cookies": true,
                        "persistent_keepalive_interval": 25
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            },
        ];
        store.sections.push(RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_awg31_main".to_string(), "src_awg31_ctrl".to_string()],
            user_domains: vec!["example.org".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile core config");
        let endpoints = cfg["endpoints"].as_array().expect("endpoints array");

        let main_ep = endpoints
            .iter()
            .find(|ep| ep["tag"] == "awgconf-src_awg31_main")
            .expect("main AWG31 endpoint");
        assert_eq!(main_ep["random_trailers"], json!(true));
        assert_eq!(main_ep["content_padding_addition"], json!("10-100"));
        assert_eq!(main_ep["rekey_after_time"], json!("100-120"));
        assert_eq!(main_ep["rekey_timeout"], json!("3-7"));
        assert_eq!(main_ep["reject_after_time"], json!("150-180"));
        assert_eq!(main_ep["keepalive_timeout"], json!("5-15"));
        assert_eq!(main_ep["max_handshake_attempts"], json!("15-20"));
        assert_eq!(
            main_ep["peers"][0]["persistent_keepalive_interval"],
            json!("25-35")
        );

        let ctrl_ep = endpoints
            .iter()
            .find(|ep| ep["tag"] == "awgconf-src_awg31_ctrl")
            .expect("ctrl AWG31 endpoint");
        assert_eq!(ctrl_ep["disable_cookies"], json!(true));
        assert_eq!(
            ctrl_ep["peers"][0]["persistent_keepalive_interval"],
            json!(25)
        );
    }

    #[test]
    fn test_balancer_tolerance_passes_low_and_zero_without_clamping() {
        let make_store = |bal: BalancerConfig| {
            let mut store = RouterStoreData::default();
            store.outbound_groups.clear();
            store.conditions.clear();
            store.sections.clear();
            store.outbound_sources = vec![OutboundSource {
                id: "src_links".to_string(),
                enabled: true,
                source_type: "links".to_string(),
                proxy_links: vec![
                    "vless://11111111-1111-1111-1111-111111111111@192.0.2.1:443#N1".to_string(),
                    "vless://22222222-2222-2222-2222-222222222222@192.0.2.2:443#N2".to_string(),
                ],
                cached_nodes: vec![
                    make_test_vless_node(
                        "N1",
                        "192.0.2.1",
                        443,
                        "11111111-1111-1111-1111-111111111111",
                    ),
                    make_test_vless_node(
                        "N2",
                        "192.0.2.2",
                        443,
                        "22222222-2222-2222-2222-222222222222",
                    ),
                ],
                ..Default::default()
            }];
            let bid = bal.id.clone();
            store.balancers = vec![bal];
            store.sections.push(RoutingSection {
                id: "Main".to_string(),
                enabled: true,
                label: "Main".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_links".to_string()],
                balancer_refs: vec![bid],
                user_domains: vec!["example.com".to_string()],
                ..Default::default()
            });
            store
        };

        for (tol_in, expected) in [
            (0, 0),
            (30, 30),
            (49, 49),
            (50, 50),
            (75, 75),
            (10_000, 10_000),
        ] {
            let bal = BalancerConfig {
                id: "bal_tol".to_string(),
                enabled: true,
                name: "Fast".to_string(),
                balancer_type: "urltest".to_string(),
                mode: "stability".to_string(),
                tolerance: tol_in,
                ..Default::default()
            };
            let cfg = compile_core_config(&make_store(bal)).unwrap();
            let ob = cfg["outbounds"]
                .as_array()
                .unwrap()
                .iter()
                .find(|o| o["tag"] == "bal-Main-bal_tol")
                .unwrap();
            assert_eq!(ob["tolerance"], json!(expected), "tolerance input {tol_in}");
        }

        // Default::default() yields 50
        let default_bal = BalancerConfig {
            id: "bal_def".to_string(),
            enabled: true,
            name: "Default".to_string(),
            balancer_type: "urltest".to_string(),
            mode: "stability".to_string(),
            ..Default::default()
        };
        let def_cfg = compile_core_config(&make_store(default_bal)).unwrap();
        let def_ob = def_cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "bal-Main-bal_def")
            .unwrap();
        assert_eq!(def_ob["tolerance"], json!(50));

        // Priority policies with tolerance = 30
        for (pick_fastest, switch_faster, expected_mode, expected_tol) in [
            (false, false, "priority", 30u32),
            (true, false, "least_test", 65535u32),
            (true, true, "least_test", 30u32),
        ] {
            let bal = BalancerConfig {
                id: "bal_prio_tol".to_string(),
                enabled: true,
                name: "Prio".to_string(),
                balancer_type: "priority".to_string(),
                mode: "priority".to_string(),
                tolerance: 30,
                pick_fastest,
                switch_to_faster_same_priority: switch_faster,
                outbound_group_levels: vec!["src_links".to_string()],
                ..Default::default()
            };
            let cfg = compile_core_config(&make_store(bal)).unwrap();
            let ob = cfg["outbounds"]
                .as_array()
                .unwrap()
                .iter()
                .find(|o| o["tag"] == "bal-Main-bal_prio_tol")
                .unwrap();
            assert_eq!(ob["mode"], json!(expected_mode));
            assert_eq!(ob["tolerance"], json!(expected_tol));
        }
    }

    #[test]
    fn test_custom_local_and_remote_ruleset_compilation_and_no_widening() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon_cfg_custom_rs_{}",
            crate::crypto_gen::generate_hex(4)
        ));
        std::fs::create_dir_all(tmp_dir.join("a")).unwrap();
        std::fs::create_dir_all(tmp_dir.join("b")).unwrap();
        let media_a = tmp_dir.join("a").join("media.json");
        let media_b = tmp_dir.join("b").join("media.json");
        let media_payload = r#"{"version":3,"rules":[{"ip_cidr":["192.0.2.0/24"],"network":["udp"],"port":[3478]}]}"#;
        std::fs::write(&media_a, media_payload).unwrap();
        std::fs::write(&media_b, media_payload).unwrap();

        let build_with_conds = |conds: Vec<TrafficCondition>, secs: Vec<RoutingSection>| {
            let mut store = RouterStoreData::default();
            store.outbound_sources.clear();
            store.balancers.clear();
            store.outbound_groups.clear();
            store.conditions = conds;
            store.sections = secs;
            compile_core_config(&store).expect("compile core config")
        };

        // 1. Local JSON in rule_set_with_subnets alone AND with UDP/3478
        let media_a_str = media_a.to_string_lossy().replace('\\', "/");
        let media_b_str = media_b.to_string_lossy().replace('\\', "/");
        let unix_media = format!("/{}", media_a_str.trim_start_matches('/'));
        let unix_media_b = format!("/{}", media_b_str.trim_start_matches('/'));
        // Use actual temp path on POSIX and `/etc/tachyon/...` synthetic paths too
        let cfg_local_only = build_with_conds(
            vec![TrafficCondition {
                id: "media".to_string(),
                enabled: true,
                name: "Media".to_string(),
                condition_type: "atomic".to_string(),
                rule_set_with_subnets: vec!["/etc/tachyon/rulesets/media.json".to_string()],
                ..Default::default()
            }],
            vec![RoutingSection {
                id: "deny_media".to_string(),
                enabled: true,
                action: "block".to_string(),
                connection_type: "block".to_string(),
                condition_refs: vec!["media".to_string()],
                ..Default::default()
            }],
        );
        let rs_arr = cfg_local_only["route"]["rule_set"].as_array().unwrap();
        let media_rs = rs_arr
            .iter()
            .find(|rs| rs["path"] == "/etc/tachyon/rulesets/media.json")
            .expect("local JSON rule_set registered");
        assert_eq!(media_rs["type"], "local");
        assert_eq!(media_rs["format"], "source");
        let media_tag = media_rs["tag"].as_str().unwrap().to_string();
        assert!(
            cfg_local_only["route"]["rules"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["outbound"] == "block" && r["rule_set"] == json!([media_tag]))
        );

        // 2. Local JSON + UDP/3478 must keep BOTH network/port AND rule_set on block rule
        let cfg_scoped = build_with_conds(
            vec![TrafficCondition {
                id: "media".to_string(),
                enabled: true,
                name: "Media".to_string(),
                condition_type: "atomic".to_string(),
                rule_set_with_subnets: vec![
                    media_a_str.clone(),
                    unix_media.clone(),
                    unix_media_b.clone(),
                ],
                ports: vec!["3478".to_string()],
                l4_proto: "udp".to_string(),
                ..Default::default()
            }],
            vec![RoutingSection {
                id: "deny_media".to_string(),
                enabled: true,
                action: "block".to_string(),
                connection_type: "block".to_string(),
                condition_refs: vec!["media".to_string()],
                ..Default::default()
            }],
        );
        let scoped_rs = cfg_scoped["route"]["rule_set"].as_array().unwrap();
        let tags: std::collections::HashSet<&str> = scoped_rs
            .iter()
            .filter_map(|rs| rs.get("tag").and_then(Value::as_str))
            .collect();
        // Distinct directories with same basename get distinct tags
        assert!(tags.len() >= 2);
        let block_rule = cfg_scoped["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["outbound"] == "block" && r["network"] == "udp")
            .expect("block udp rule present");
        assert_eq!(block_rule["port"], json!([3478]));
        assert!(block_rule["rule_set"].as_array().unwrap().len() >= 2);

        // 3. Real IP-only file on disk does not leak into DNS AAAA rules
        #[cfg(not(windows))]
        {
            let cfg_disk = build_with_conds(
                vec![TrafficCondition {
                    id: "media_disk".to_string(),
                    enabled: true,
                    name: "MediaDisk".to_string(),
                    condition_type: "atomic".to_string(),
                    rule_set_with_subnets: vec![media_a_str.clone()],
                    ports: vec!["3478".to_string()],
                    l4_proto: "udp".to_string(),
                    ..Default::default()
                }],
                vec![RoutingSection {
                    id: "sec_proxy".to_string(),
                    enabled: true,
                    action: "direct".to_string(),
                    condition_refs: vec!["media_disk".to_string()],
                    ..Default::default()
                }],
            );
            let dns_str = serde_json::to_string(&cfg_disk["dns"]["rules"]).unwrap();
            assert!(!dns_str.contains("custom-local-media-"));
        }

        // 4. Local JSON in TrafficCondition.rule_set + HTTPS URL in rule_set and rule_set_with_subnets
        let cfg_mixed = build_with_conds(
            vec![TrafficCondition {
                id: "cond_urls".to_string(),
                enabled: true,
                name: "Urls".to_string(),
                condition_type: "atomic".to_string(),
                rule_set: vec![
                    "/etc/tachyon/rulesets/direct.json".to_string(),
                    "https://example.com/custom.trs".to_string(),
                ],
                rule_set_with_subnets: vec!["https://example.com/sub.json".to_string()],
                ..Default::default()
            }],
            vec![RoutingSection {
                id: "sec_block".to_string(),
                enabled: true,
                action: "block".to_string(),
                connection_type: "block".to_string(),
                condition_refs: vec!["cond_urls".to_string()],
                ..Default::default()
            }],
        );
        let mixed_rs = cfg_mixed["route"]["rule_set"].as_array().unwrap();
        assert!(mixed_rs.iter().any(|rs| {
            rs["type"] == "local"
                && rs["format"] == "source"
                && rs["path"] == "/etc/tachyon/rulesets/direct.json"
        }));
        assert!(mixed_rs.iter().any(|rs| {
            rs["type"] == "remote"
                && rs["format"] == "binary"
                && rs["url"] == "https://example.com/custom.trs"
                && rs["http_client"] == DIRECT_DOWNLOAD_HTTP_CLIENT_TAG
                && rs.get("download_detour").is_none()
        }));
        assert!(mixed_rs.iter().any(|rs| {
            rs["type"] == "remote"
                && rs["format"] == "source"
                && rs["url"] == "https://example.com/sub.json"
                && rs["http_client"] == DIRECT_DOWNLOAD_HTTP_CLIENT_TAG
        }));
        assert_eq!(
            cfg_mixed["http_clients"][0]["tag"],
            json!(DIRECT_DOWNLOAD_HTTP_CLIENT_TAG)
        );
        assert_eq!(
            cfg_mixed["route"]["default_http_client"],
            json!(DIRECT_DOWNLOAD_HTTP_CLIENT_TAG)
        );

        // 5. Unrecognized malformed ruleset ref + UDP/3478 must NOT widen into global UDP/3478 block,
        //    and composite `all` containing an unresolved child must NOT widen either.
        let cfg_malformed = build_with_conds(
            vec![
                TrafficCondition {
                    id: "bad_child".to_string(),
                    enabled: true,
                    name: "Bad".to_string(),
                    condition_type: "atomic".to_string(),
                    rule_set: vec!["not valid token".to_string()],
                    ports: vec!["3478".to_string()],
                    l4_proto: "udp".to_string(),
                    ..Default::default()
                },
                TrafficCondition {
                    id: "good_child".to_string(),
                    enabled: true,
                    name: "Good".to_string(),
                    condition_type: "atomic".to_string(),
                    ports: vec!["3478".to_string()],
                    l4_proto: "udp".to_string(),
                    ..Default::default()
                },
                TrafficCondition {
                    id: "all_cond".to_string(),
                    enabled: true,
                    name: "All".to_string(),
                    condition_type: "all".to_string(),
                    children: vec!["bad_child".to_string(), "good_child".to_string()],
                    ..Default::default()
                },
            ],
            vec![RoutingSection {
                id: "deny_bad".to_string(),
                enabled: true,
                action: "block".to_string(),
                connection_type: "block".to_string(),
                condition_refs: vec!["all_cond".to_string()],
                ..Default::default()
            }],
        );
        assert!(
            !cfg_malformed["route"]["rules"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["outbound"] == "block"),
            "unresolved ruleset inside `all` must not widen into global block"
        );

        // 6. Invert and SectionConfig.rule_set_urls inline compilation
        let cfg_inline = build_with_conds(
            vec![],
            vec![RoutingSection {
                id: "sec_inline".to_string(),
                enabled: true,
                action: "block".to_string(),
                connection_type: "block".to_string(),
                rule_set_urls: vec!["/etc/tachyon/rulesets/inline.json".to_string()],
                ..Default::default()
            }],
        );
        assert!(
            cfg_inline["route"]["rule_set"]
                .as_array()
                .unwrap()
                .iter()
                .any(|rs| {
                    rs["path"] == "/etc/tachyon/rulesets/inline.json" && rs["type"] == "local"
                })
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_rule_set_with_subnets_duplicate_basenames_and_relative_local_paths() {
        assert!(is_local_ruleset_path("/etc/tachyon/rulesets/media.json"));
        assert!(is_local_ruleset_path("./local.json"));
        assert!(is_local_ruleset_path("sub/custom.trs"));
        assert!(is_local_ruleset_path("custom.srs"));
        assert!(!is_local_ruleset_path("https://example.com/list.trs"));
        assert!(!is_local_ruleset_path("refilter"));
        assert!(!is_local_ruleset_path("not valid token"));
        assert!(is_community_list_token("refilter"));
        assert!(!is_community_list_token("./local.json"));
        assert!(!is_community_list_token("custom.srs"));

        let mut store = RouterStoreData::default();
        store.outbound_sources.clear();
        store.balancers.clear();
        store.outbound_groups.clear();
        store.conditions = vec![TrafficCondition {
            id: "dup_cond".to_string(),
            enabled: true,
            name: "Duplicate Basenames".to_string(),
            condition_type: "atomic".to_string(),
            rule_set_with_subnets: vec![
                "/etc/tachyon/rulesets/a/shared.json".to_string(),
                "/etc/tachyon/rulesets/b/shared.json".to_string(),
                "./local_a/custom.trs".to_string(),
                "./local_b/custom.trs".to_string(),
                "https://cdn1.example.com/feed.srs".to_string(),
                "https://cdn2.example.com/feed.srs".to_string(),
            ],
            l4_proto: "udp".to_string(),
            ports: vec!["3478".to_string(), "50000-50020".to_string()],
            protocol: vec!["quic".to_string()],
            ..Default::default()
        }];
        store.sections = vec![RoutingSection {
            id: "sec_dup".to_string(),
            enabled: true,
            action: "block".to_string(),
            connection_type: "block".to_string(),
            condition_refs: vec!["dup_cond".to_string()],
            ..Default::default()
        }];

        let cfg = compile_core_config(&store).expect("compile duplicate basename rulesets");
        let rule_sets = cfg["route"]["rule_set"].as_array().unwrap();
        assert_eq!(
            rule_sets.len(),
            6,
            "all 6 distinct paths/URLs must get unique entries: {rule_sets:#?}"
        );

        let tags: std::collections::HashSet<&str> = rule_sets
            .iter()
            .filter_map(|rs| rs["tag"].as_str())
            .collect();
        assert_eq!(
            tags.len(),
            6,
            "duplicate basenames must produce 6 unique tags"
        );

        assert!(rule_sets.iter().any(|rs| {
            rs["type"] == "local"
                && rs["format"] == "source"
                && rs["path"] == "/etc/tachyon/rulesets/a/shared.json"
        }));
        assert!(rule_sets.iter().any(|rs| {
            rs["type"] == "local"
                && rs["format"] == "source"
                && rs["path"] == "/etc/tachyon/rulesets/b/shared.json"
        }));
        assert!(rule_sets.iter().any(|rs| {
            rs["type"] == "local"
                && rs["format"] == "binary"
                && rs["path"] == "./local_a/custom.trs"
        }));
        assert!(rule_sets.iter().any(|rs| {
            rs["type"] == "local"
                && rs["format"] == "binary"
                && rs["path"] == "./local_b/custom.trs"
        }));
        assert!(rule_sets.iter().any(|rs| {
            rs["type"] == "remote"
                && rs["format"] == "binary"
                && rs["url"] == "https://cdn1.example.com/feed.srs"
        }));
        assert!(rule_sets.iter().any(|rs| {
            rs["type"] == "remote"
                && rs["format"] == "binary"
                && rs["url"] == "https://cdn2.example.com/feed.srs"
        }));

        let rules = cfg["route"]["rules"].as_array().unwrap();
        let block_rule = rules
            .iter()
            .find(|r| r["outbound"] == "block")
            .expect("block rule emitted");
        assert_eq!(block_rule["network"], "udp");
        assert_eq!(block_rule["port"], json!([3478]));
        assert_eq!(block_rule["port_range"], json!(["50000:50020"]));
        assert_eq!(block_rule["protocol"], json!(["quic"]));
        assert_eq!(block_rule["rule_set"].as_array().unwrap().len(), 6);
    }

    #[test]
    fn test_rule_set_with_subnets_composite_all_any_not_preservation() {
        let build_with = |conds: Vec<TrafficCondition>, cond_ref: &str| {
            let mut store = RouterStoreData::default();
            store.outbound_sources.clear();
            store.balancers.clear();
            store.outbound_groups.clear();
            store.conditions = conds;
            store.sections = vec![RoutingSection {
                id: "sec_comp".to_string(),
                enabled: true,
                action: "block".to_string(),
                connection_type: "block".to_string(),
                condition_refs: vec![cond_ref.to_string()],
                ..Default::default()
            }];
            compile_core_config(&store).expect("compile composite rule_set_with_subnets")
        };

        let child_media = TrafficCondition {
            id: "c_media".to_string(),
            enabled: true,
            condition_type: "atomic".to_string(),
            rule_set_with_subnets: vec!["/etc/tachyon/rulesets/media.json".to_string()],
            l4_proto: "udp".to_string(),
            ports: vec!["3478".to_string()],
            exclude_ports: vec!["80".to_string()],
            ..Default::default()
        };
        let child_https = TrafficCondition {
            id: "c_remote".to_string(),
            enabled: true,
            condition_type: "atomic".to_string(),
            rule_set_with_subnets: vec!["https://example.com/extra.trs".to_string()],
            protocol: vec!["tls".to_string()],
            ..Default::default()
        };

        // 1. `all` preserves both child rule_sets, ports/protocol, and child exclusions
        let cfg_all = build_with(
            vec![
                child_media.clone(),
                child_https.clone(),
                TrafficCondition {
                    id: "c_all".to_string(),
                    enabled: true,
                    condition_type: "all".to_string(),
                    children: vec!["c_media".to_string(), "c_remote".to_string()],
                    ..Default::default()
                },
            ],
            "c_all",
        );
        let all_rule = cfg_all["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["outbound"] == "block" && r["type"] == "logical" && r["mode"] == "and")
            .expect("logical AND rule");
        let all_str = serde_json::to_string(all_rule).unwrap();
        assert!(all_str.contains("custom-local-media-"));
        assert!(all_str.contains("custom-remote-extra-"));
        assert!(all_str.contains("3478"));
        assert!(all_str.contains("\"protocol\":[\"tls\"]"));
        assert!(
            all_str.contains("\"port\":[80],\"invert\":true")
                || all_str.contains("\"invert\":true,\"port\":[80]")
        );

        // 2. `any` preserves both branches cleanly
        let cfg_any = build_with(
            vec![
                child_media.clone(),
                child_https.clone(),
                TrafficCondition {
                    id: "c_any".to_string(),
                    enabled: true,
                    condition_type: "any".to_string(),
                    children: vec!["c_media".to_string(), "c_remote".to_string()],
                    ..Default::default()
                },
            ],
            "c_any",
        );
        let any_rule = cfg_any["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["outbound"] == "block" && r["type"] == "logical" && r["mode"] == "or")
            .expect("logical OR rule");
        let any_str = serde_json::to_string(any_rule).unwrap();
        assert!(any_str.contains("custom-local-media-"));
        assert!(any_str.contains("custom-remote-extra-"));

        // 3. `not` preserves invert=true and child rule_set/protocol/port
        let cfg_not = build_with(
            vec![
                child_media.clone(),
                TrafficCondition {
                    id: "c_not".to_string(),
                    enabled: true,
                    condition_type: "not".to_string(),
                    children: vec!["c_media".to_string()],
                    ..Default::default()
                },
            ],
            "c_not",
        );
        let not_rule = cfg_not["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| {
                r["outbound"] == "block" && r["type"] == "logical" && r["invert"] == json!(true)
            })
            .expect("logical NOT rule");
        let not_str = serde_json::to_string(not_rule).unwrap();
        assert!(not_str.contains("custom-local-media-"));
        assert!(not_str.contains("3478"));

        // 4. Composite `not` and inverted `any` MUST NOT widen when a child has an unresolved ruleset
        let bad_mixed_child = TrafficCondition {
            id: "c_bad_mixed".to_string(),
            enabled: true,
            condition_type: "atomic".to_string(),
            rule_set_with_subnets: vec!["not valid token".to_string()],
            user_domains: vec!["example.org".to_string()],
            ..Default::default()
        };
        let cfg_bad_not = build_with(
            vec![
                bad_mixed_child.clone(),
                TrafficCondition {
                    id: "c_bad_not".to_string(),
                    enabled: true,
                    condition_type: "not".to_string(),
                    children: vec!["c_bad_mixed".to_string()],
                    ..Default::default()
                },
            ],
            "c_bad_not",
        );
        assert!(
            !cfg_bad_not["route"]["rules"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["outbound"] == "block"),
            "NOT composite over child with unresolved ruleset must not widen"
        );

        let cfg_bad_nor = build_with(
            vec![
                bad_mixed_child,
                child_https,
                TrafficCondition {
                    id: "c_bad_nor".to_string(),
                    enabled: true,
                    condition_type: "any".to_string(),
                    invert: true,
                    children: vec!["c_bad_mixed".to_string(), "c_remote".to_string()],
                    ..Default::default()
                },
            ],
            "c_bad_nor",
        );
        assert!(
            !cfg_bad_nor["route"]["rules"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["outbound"] == "block"),
            "inverted ANY composite with unresolved child must not widen"
        );
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_embedded_tailscale_server_lan_lo_dns_and_rule_order() {
        let mut store = RouterStoreData::default();
        store.servers.push(InboundServer {
            id: "ts".to_string(),
            enabled: true,
            protocol: "tailscale".to_string(),
            tailscale_mode: "singbox".to_string(),
            tailscale_auth_key: "tskey-auth-test".to_string(),
            tailscale_advertise_routes: vec!["192.168.1.0/24".to_string()],
            routing_mode: "section".to_string(),
            routing_section: "sec_media_desync".to_string(),
            ..Default::default()
        });
        let lan_cidrs = vec!["192.168.1.0/24".to_string()];
        let cfg =
            compile_core_config_with_lan_env(&store, false, Some(("br-lan", &lan_cidrs)), None)
                .expect("compile config with embedded tailscale server");

        let outbounds = cfg["outbounds"].as_array().unwrap();
        assert!(
            outbounds
                .iter()
                .any(|o| o["tag"] == "lo-direct-out" && o["bind_interface"] == "lo")
        );
        assert!(
            outbounds
                .iter()
                .any(|o| o["tag"] == "lan-direct-out" && o["bind_interface"] == "br-lan")
        );

        let dns_servers = cfg["dns"]["servers"].as_array().unwrap();
        assert!(dns_servers.iter().any(|s| {
            s["tag"] == "dnsmasq-server" && s["server"] == "127.0.0.1" && s["server_port"] == 53
        }));
        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        assert_eq!(dns_rules[0]["server"], "dnsmasq-server");
        assert_eq!(dns_rules[0]["inbound"], json!(["srv-ts"]));
        assert!(
            dns_rules[0]["domain_suffix"]
                .as_array()
                .unwrap()
                .contains(&json!("lan"))
        );

        let rules = cfg["route"]["rules"].as_array().unwrap();
        let idx_hijack = rules
            .iter()
            .position(|r| r["action"] == "hijack-dns" && r["inbound"] == json!(["srv-ts"]))
            .expect("hijack-dns for srv-ts");
        let idx_lo = rules
            .iter()
            .position(|r| {
                r["outbound"] == "lo-direct-out" && r["ip_cidr"] == json!(["127.0.0.0/8"])
            })
            .expect("lo-direct-out rule");
        let idx_lan = rules
            .iter()
            .position(|r| {
                r["outbound"] == "lan-direct-out" && r["ip_cidr"] == json!(["192.168.1.0/24"])
            })
            .expect("lan-direct-out rule");
        let idx_ts_self_lo = rules
            .iter()
            .position(|r| {
                r["inbound"] == json!(["srv-ts"])
                    && r["outbound"] == "lo-direct-out"
                    && r["ip_cidr"] == json!(["100.64.0.0/10", "fd7a:115c:a1e0::/48"])
            })
            .expect("tailscale self-IP lo-direct-out rule (#885)");
        let idx_ts_cgnat = rules
            .iter()
            .position(|r| {
                r.get("inbound").is_none()
                    && r["outbound"] == "srv-ts"
                    && r["ip_cidr"] == json!(["100.64.0.0/10", "fd7a:115c:a1e0::/48"])
            })
            .expect("tailscale CGNAT/ULA rule");
        let idx_private_direct = rules
            .iter()
            .position(|r| {
                r["inbound"] == json!(["srv-ts"])
                    && r["ip_is_private"] == json!(true)
                    && r["outbound"] == "direct"
            })
            .expect("srv-ts ip_is_private -> direct");
        let idx_mode_section = rules
            .iter()
            .position(|r| {
                r["inbound"] == json!(["srv-ts"]) && r["outbound"] == "desync-src_adaptive_desync"
            })
            .expect("srv-ts routing_mode=section");

        let parsed_lan = parse_ip_addr_cidrs(
            "2: br-lan inet 192.168.1.1/24 brd 192.168.1.255 scope global br-lan\n\
             2: br-lan inet 127.0.0.1/8 scope host lo\n\
             2: br-lan inet6 fd00::1/64 scope global\n\
             2: br-lan inet6 fe80::1/64 scope link\n",
            true,
        );
        assert_eq!(parsed_lan, vec!["192.168.1.0/24", "fd00::/64"]);

        assert!(idx_hijack < idx_lo);
        assert!(idx_lo < idx_lan);
        assert!(idx_lan < idx_ts_self_lo);
        assert!(idx_ts_self_lo < idx_ts_cgnat);
        assert!(idx_ts_cgnat < idx_private_direct);
        assert!(idx_private_direct < idx_mode_section);

        // When isolate_lan_for_users = true, emit reject ip_is_private and omit LAN/lo/dnsmasq bypasses
        store.servers[0].isolate_lan_for_users = true;
        store.servers[0].isolated_users = vec!["guest@ts".to_string()];
        let iso_cfg =
            compile_core_config_with_lan_env(&store, false, Some(("br-lan", &lan_cidrs)), None)
                .expect("compile isolated server config");
        let iso_outbounds = iso_cfg["outbounds"].as_array().unwrap();
        assert!(!iso_outbounds.iter().any(|o| o["tag"] == "lo-direct-out"));
        assert!(!iso_outbounds.iter().any(|o| o["tag"] == "lan-direct-out"));
        let iso_dns_servers = iso_cfg["dns"]["servers"].as_array().unwrap();
        assert!(!iso_dns_servers.iter().any(|s| s["tag"] == "dnsmasq-server"));
        let iso_rules = iso_cfg["route"]["rules"].as_array().unwrap();
        assert!(iso_rules.iter().any(|r| {
            r["action"] == "reject"
                && r["inbound"] == json!(["srv-ts"])
                && r["ip_is_private"] == json!(true)
                && r["auth_user"] == json!(["guest@ts"])
        }));
    }

    #[test]
    fn test_lan_interface_cidrs_include_static_gateway_routes_behind_second_router() {
        let addr_out = "3: br-lan    inet 192.168.10.1/24 brd 192.168.10.255 scope global br-lan\\       valid_lft forever preferred_lft forever\n\
                        3: br-lan    inet6 fe80::1/64 scope link\\       valid_lft forever preferred_lft forever\n";
        let route_v4 = "192.168.10.0/24 proto kernel scope link src 192.168.10.1\n\
                        192.168.1.0/24 via 192.168.10.186 proto static\n\
                        10.20.30.40 via 192.168.10.186 proto static\n\
                        100.64.0.0/10 via 192.168.10.2 proto static\n\
                        198.18.0.0/15 via 192.168.10.2 proto static\n\
                        8.8.8.0/24 via 192.168.10.2 proto static\n\
                        default via 192.168.10.254 metric 100\n";
        let route_v6 = "fd12:3456:789a::/64 via fe80::186 proto static\n\
                        fd7a:115c:a1e0::/48 via fe80::186 proto static\n\
                        fe80::/64 proto kernel metric 256\n";

        let mut cidrs = parse_ip_addr_cidrs(addr_out, true);
        for c in parse_ip_route_lan_cidrs(route_v4, false) {
            push_unique_str(&mut cidrs, &c);
        }
        for c in parse_ip_route_lan_cidrs(route_v6, true) {
            push_unique_str(&mut cidrs, &c);
        }
        assert_eq!(
            cidrs,
            vec![
                "192.168.10.0/24",
                "192.168.1.0/24",
                "10.20.30.40/32",
                "fd12:3456:789a::/64",
            ]
        );

        #[cfg(feature = "server-inbounds")]
        {
            let mut store = RouterStoreData::empty_base();
            store.servers.push(InboundServer {
                id: "Tailscale".to_string(),
                enabled: true,
                protocol: "tailscale".to_string(),
                routing_mode: "section".to_string(),
                routing_section: "sec_proxy".to_string(),
                tailscale_auth_key: "tskey-auth-test".to_string(),
                tailscale_advertise_routes: vec![
                    "192.168.10.0/24".to_string(),
                    "192.168.1.0/24".to_string(),
                ],
                ..Default::default()
            });
            let cfg =
                compile_core_config_with_lan_env(&store, false, Some(("br-lan", &cidrs)), None)
                    .expect("compile tailscale config with downstream static route");
            let rules = cfg["route"]["rules"].as_array().unwrap();
            let lan_rule = rules
                .iter()
                .find(|r| r["outbound"] == "lan-direct-out")
                .expect("lan-direct-out rule");
            let rule_cidrs: Vec<&str> = lan_rule["ip_cidr"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .collect();
            assert!(rule_cidrs.contains(&"192.168.10.0/24"));
            assert!(rule_cidrs.contains(&"192.168.1.0/24"));
        }
    }

    #[test]
    fn test_section_excluded_ips_subnets_ports_do_not_block_later_sections() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.clear();
        store.sections.clear();
        store.conditions.clear();
        store.outbound_sources.push(OutboundSource {
            id: "s1".to_string(),
            enabled: true,
            source_type: "socks".to_string(),
            server: "198.51.100.1".to_string(),
            server_port: 1080,
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "s2".to_string(),
            enabled: true,
            source_type: "socks".to_string(),
            server: "198.51.100.2".to_string(),
            server_port: 1081,
            ..Default::default()
        });
        store.conditions.push(TrafficCondition {
            id: "c_excl".to_string(),
            enabled: true,
            condition_type: "atomic".to_string(),
            user_domains: vec!["scoped.example".to_string()],
            exclude_client_ips: vec!["192.168.1.51".to_string()],
            exclude_subnets: vec!["10.30.0.0/16".to_string()],
            exclude_ports: vec!["9443".to_string()],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec1".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["s1".to_string()],
            excluded_ips: vec!["192.168.1.50".to_string()],
            exclude_subnets: vec!["10.20.0.0/16".to_string()],
            exclude_ports: vec!["8443".to_string()],
            match_all: true,
            condition_refs: vec!["c_excl".to_string()],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec2".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["s2".to_string()],
            source_ip_cidr: vec!["192.168.1.50/32".to_string()],
            user_domains: vec!["example.com".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile core config");
        let rules = cfg["route"]["rules"].as_array().unwrap();

        assert!(
            !rules.iter().any(|r| r["outbound"] == "direct"
                && (r["source_ip_cidr"] == json!(["192.168.1.50/32"])
                    || r["ip_cidr"] == json!(["10.20.0.0/16"])
                    || r["port"] == json!([8443]))),
            "section exclusions must not emit global direct rules: {rules:#?}"
        );

        let sec1_cond_idx = rules
            .iter()
            .position(|r| {
                r["outbound"] == "socks-s1"
                    && r["type"] == "logical"
                    && r["mode"] == "and"
                    && r["rules"].as_array().is_some_and(|subs| {
                        subs.iter()
                            .any(|s| s["domain_suffix"] == json!(["scoped.example"]))
                            && subs.iter().any(|s| {
                                s["source_ip_cidr"] == json!(["192.168.1.51/32"])
                                    && s["invert"] == json!(true)
                            })
                            && subs.iter().any(|s| {
                                s["ip_cidr"] == json!(["10.30.0.0/16"])
                                    && s["invert"] == json!(true)
                            })
                            && subs
                                .iter()
                                .any(|s| s["port"] == json!([9443]) && s["invert"] == json!(true))
                            && subs.iter().any(|s| {
                                s["source_ip_cidr"] == json!(["192.168.1.50/32"])
                                    && s["invert"] == json!(true)
                            })
                            && subs.iter().any(|s| {
                                s["ip_cidr"] == json!(["10.20.0.0/16"])
                                    && s["invert"] == json!(true)
                            })
                            && subs
                                .iter()
                                .any(|s| s["port"] == json!([8443]) && s["invert"] == json!(true))
                    })
            })
            .expect("sec1 condition rule wraps both condition and section exclusions");

        let sec1_catchall_idx = rules
            .iter()
            .position(|r| {
                r["outbound"] == "socks-s1"
                    && r["type"] == "logical"
                    && r["rules"].as_array().is_some_and(|subs| {
                        subs.iter().any(|s| {
                            s["source_ip_cidr"] == json!(["192.168.1.50/32"])
                                && s["invert"] == json!(true)
                        }) && subs.iter().any(|s| {
                            s["ip_cidr"] == json!(["10.20.0.0/16"]) && s["invert"] == json!(true)
                        }) && subs
                            .iter()
                            .any(|s| s["port"] == json!([8443]) && s["invert"] == json!(true))
                    })
            })
            .expect("sec1 match_all rule wraps section exclusions");

        let sec2_idx = rules
            .iter()
            .position(|r| {
                r["outbound"] == "socks-s2"
                    && r["source_ip_cidr"] == json!(["192.168.1.50/32"])
                    && r["domain_suffix"] == json!(["example.com"])
            })
            .expect("sec2 rule remains reachable after sec1");

        assert!(sec1_cond_idx < sec2_idx);
        assert!(sec1_catchall_idx < sec2_idx);
    }

    #[cfg(feature = "adguard-hosts")]
    #[test]
    fn adguard_exception_rules_precede_block_rules_before_fakeip() {
        let tmp_dir =
            std::env::temp_dir().join(format!("tachyon-cg-adguard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let remote_a = (
            "https://list-a.invalid/ads.txt".to_string(),
            "||remote-ads.example.org^\n0.0.0.0 legacy-host.example.org\n||forced-block.example.org^$important\n"
                .to_string(),
            true,
            String::new(),
        );
        let remote_b = (
            "https://list-b.invalid/allow.txt".to_string(),
            "@@||sub.remote-ads.example.org^\n@@||forced-block.example.org^\n@@||forced-allow.example.org^$important\n"
                .to_string(),
            true,
            String::new(),
        );
        crate::adguard_hosts::compile_and_store_remote_lists_in(
            &tmp_dir,
            &[remote_a, remote_b],
            1_700_300_000,
        )
        .unwrap();

        let mut store = RouterStoreData::default();
        store.settings.hosts_enabled = true;
        store.settings.fakeip_enabled = true;
        store.settings.hosts_list_urls = vec![
            "https://list-a.invalid/ads.txt".into(),
            "https://list-b.invalid/allow.txt".into(),
        ];
        store.sections.push(RoutingSection {
            id: "hosts_block".into(),
            label: "Hosts Block".into(),
            enabled: true,
            action: "direct".into(),
            dns_hosts: "\
192.168.1.50 nas.lan
0.0.0.0 inline-host.example.net
||inline-ads.example.net^
@@||ok.inline-ads.example.net^
"
            .into(),
            ..Default::default()
        });

        let cfg = compile_core_config_with_adguard_dir(&store, false, &tmp_dir)
            .expect("compile config with adguard rules");

        let dns_servers = cfg["dns"]["servers"].as_array().unwrap();
        let custom_hosts_srv = dns_servers
            .iter()
            .find(|s| s["tag"] == "dns-custom-hosts")
            .expect("dns-custom-hosts server present");
        assert_eq!(
            custom_hosts_srv["predefined"]["nas.lan"],
            json!(["192.168.1.50"])
        );

        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        let idx_allow_imp = dns_rules
            .iter()
            .position(|r| {
                r["action"] == "route"
                    && r["rule_set"] == json!([crate::adguard_hosts::TAG_ALLOW_IMPORTANT])
            })
            .expect("important allow rule_set");
        let idx_block_imp = dns_rules
            .iter()
            .position(|r| {
                r["action"] == "predefined"
                    && r["rcode"] == "NXDOMAIN"
                    && r["rule_set"] == json!([crate::adguard_hosts::TAG_BLOCK_IMPORTANT])
            })
            .expect("important block rule_set");
        let idx_inline_allow = dns_rules
            .iter()
            .position(|r| {
                r["action"] == "route"
                    && r["server"] == "dns-remote"
                    && r["domain_suffix"] == json!(["ok.inline-ads.example.net"])
            })
            .expect("inline exception rule");
        let idx_remote_allow = dns_rules
            .iter()
            .position(|r| {
                r["action"] == "route" && r["rule_set"] == json!([crate::adguard_hosts::TAG_ALLOW])
            })
            .expect("remote allow rule_set");
        let idx_inline_block = dns_rules
            .iter()
            .position(|r| {
                r["action"] == "predefined"
                    && r["rcode"] == "NXDOMAIN"
                    && r["domain"] == json!(["inline-host.example.net"])
                    && r["domain_suffix"] == json!(["inline-ads.example.net"])
            })
            .expect("inline block rule");
        let idx_remote_block = dns_rules
            .iter()
            .position(|r| {
                r["action"] == "predefined"
                    && r["rcode"] == "NXDOMAIN"
                    && r["rule_set"] == json!([crate::adguard_hosts::TAG_BLOCK])
            })
            .expect("remote block rule_set");
        let idx_fakeip = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-fakeip")
            .expect("dns-fakeip rule");

        assert!(idx_allow_imp < idx_block_imp);
        assert!(idx_block_imp < idx_inline_allow);
        assert!(idx_inline_allow <= idx_remote_allow);
        assert!(idx_remote_allow < idx_inline_block);
        assert!(idx_inline_block < idx_remote_block);
        assert!(idx_remote_block < idx_fakeip);

        let route_rs = cfg["route"]["rule_set"].as_array().unwrap();
        assert!(
            route_rs
                .iter()
                .any(|rs| rs["tag"] == crate::adguard_hosts::TAG_BLOCK && rs["type"] == "local")
        );
        assert!(
            route_rs
                .iter()
                .any(|rs| rs["tag"] == crate::adguard_hosts::TAG_ALLOW && rs["type"] == "local")
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[cfg(feature = "adguard-hosts")]
    #[test]
    fn adguard_tier_uses_trs_format_when_valid_trs_present() {
        let tmp_dir =
            std::env::temp_dir().join(format!("tachyon-cg-adguard-trs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let remote_a = (
            "https://list-a.invalid/ads.txt".to_string(),
            "||remote-ads.example.org^\n@@||ok-remote.example.org^\n".to_string(),
            true,
            String::new(),
        );
        crate::adguard_hosts::compile_and_store_remote_lists_in(
            &tmp_dir,
            &[remote_a],
            1_700_300_100,
        )
        .unwrap();

        let mut hdr = vec![0u8; 96];
        hdr[0..4].copy_from_slice(b"TSRS");
        hdr[4..8].copy_from_slice(&2u32.to_le_bytes());
        std::fs::write(
            tmp_dir.join(format!("{}.trs", crate::adguard_hosts::TAG_BLOCK)),
            &hdr,
        )
        .unwrap();

        let mut store = RouterStoreData::default();
        store.settings.hosts_enabled = true;
        store.settings.hosts_list_urls = vec!["https://list-a.invalid/ads.txt".into()];

        let cfg = compile_core_config_with_adguard_dir(&store, false, &tmp_dir)
            .expect("compile config with trs tier");
        let route_rs = cfg["route"]["rule_set"].as_array().unwrap();
        let block_rs = route_rs
            .iter()
            .find(|rs| rs["tag"] == crate::adguard_hosts::TAG_BLOCK)
            .expect("block tier present");
        assert_eq!(block_rs["format"], "trs");
        assert!(
            block_rs["path"]
                .as_str()
                .unwrap()
                .ends_with(&format!("{}.trs", crate::adguard_hosts::TAG_BLOCK))
        );

        let allow_rs = route_rs
            .iter()
            .find(|rs| rs["tag"] == crate::adguard_hosts::TAG_ALLOW)
            .expect("allow tier fallback present");
        assert_eq!(allow_rs["format"], "source");
        assert!(
            allow_rs["path"]
                .as_str()
                .unwrap()
                .ends_with(&format!("{}.json", crate::adguard_hosts::TAG_ALLOW))
        );

        let mut dummy_tags = Vec::new();
        let mut dummy_tg = false;
        let mut dummy_dc = false;
        let mut custom_rs = Vec::new();
        let mut custom_seen = HashMap::new();
        assert!(register_ruleset_reference(
            "/etc/tachyon/rulesets/filters.adblock",
            false,
            &mut dummy_tags,
            &mut dummy_tg,
            &mut dummy_dc,
            "",
            "",
            &mut custom_rs,
            &mut custom_seen,
            true,
        ));
        assert!(register_ruleset_reference(
            "https://example.com/list.hosts",
            false,
            &mut dummy_tags,
            &mut dummy_tg,
            &mut dummy_dc,
            "",
            "",
            &mut custom_rs,
            &mut custom_seen,
            true,
        ));
        assert!(custom_rs.iter().any(|rs| {
            rs["type"] == "local"
                && rs["format"] == "adblock"
                && rs["path"] == "/etc/tachyon/rulesets/filters.adblock"
        }));
        assert!(custom_rs.iter().any(|rs| {
            rs["type"] == "remote"
                && rs["format"] == "adblock"
                && rs["url"] == "https://example.com/list.hosts"
        }));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_normalize_utls_and_quic_utls_guard() {
        assert_eq!(normalize_utls_fingerprint("qq"), "chrome");
        assert_eq!(normalize_utls_fingerprint("random"), "randomized");
        assert_eq!(normalize_utls_fingerprint("HelloFirefox_120"), "firefox");
        assert_eq!(normalize_utls_fingerprint(""), "");

        let src = OutboundSource {
            enabled: true,
            source_type: "urls".into(),
            tls_fingerprint: "qq".into(),
            ..Default::default()
        };
        let mut hy2 = json!({
            "type": "hysteria2",
            "tag": "hy",
            "server": "hy.example",
            "server_port": 443,
            "tls": { "enabled": true, "utls": { "enabled": true, "fingerprint": "chrome" } }
        });
        apply_outbound_common_opts(&src, &mut hy2);
        assert!(hy2["tls"].get("utls").is_none());

        let mut tuic = json!({
            "type": "tuic",
            "tag": "tu",
            "server": "tu.example",
            "server_port": 443,
            "tls": { "enabled": true }
        });
        apply_outbound_common_opts(&src, &mut tuic);
        assert!(tuic["tls"].get("utls").is_none());
    }

    #[test]
    fn test_futurefast_multi_config_balancer_retention_and_two_balancer_naming() {
        let parsed = normalize_singbox_json_outbounds(&[
            json!({
                "type": "vless",
                "tag": "🇩🇪 Германия (WS)",
                "server": "de-shared.example",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "tls": { "enabled": true, "server_name": "de-shared.example" },
                "transport": { "type": "ws", "path": "/ws" }
            }),
            json!({
                "type": "urltest",
                "tag": "🇪🇺 🌍 Автовыбор",
                "remark": "🇪🇺 🌍 Автовыбор",
                "outbounds": ["bal-proxy", "xhttp-de", "se-only"]
            }),
            json!({
                "type": "urltest",
                "tag": "🇪🇺 🌍 Автовыбор (RESERVE_BAL)",
                "remark": "🇪🇺 🌍 Автовыбор (RESERVE_BAL)",
                "outbounds": ["reserve-1"]
            }),
            json!({
                "type": "vless",
                "tag": "bal-proxy",
                "__tachyon_hidden": true,
                "server": "de-shared.example",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "tls": { "enabled": true, "server_name": "de-shared.example" },
                "transport": { "type": "ws", "path": "/ws" }
            }),
            json!({
                "type": "vless",
                "tag": "xhttp-de",
                "__tachyon_hidden": true,
                "server": "de-shared.example",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "tls": { "enabled": true, "server_name": "de-shared.example" },
                "transport": { "type": "xhttp", "path": "/xhttp" }
            }),
            json!({
                "type": "vless",
                "tag": "se-only",
                "__tachyon_hidden": true,
                "server": "se-only.example",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111112",
                "tls": { "enabled": true, "server_name": "se-only.example" },
                "transport": { "type": "xhttp", "path": "/se" }
            }),
            json!({
                "type": "vless",
                "tag": "reserve-1",
                "__tachyon_hidden": true,
                "server": "res-1.example",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111113",
                "tls": { "enabled": true, "server_name": "res-1.example" }
            }),
            json!({
                "type": "urltest",
                "tag": "🇸🇪 Швеция",
                "remark": "🇸🇪 Швеция",
                "outbounds": ["se-srv"]
            }),
            json!({
                "type": "vless",
                "tag": "se-srv",
                "__tachyon_hidden": true,
                "server": "se-only.example",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111112",
                "tls": { "enabled": true, "server_name": "se-only.example" },
                "transport": { "type": "xhttp", "path": "/se" }
            }),
        ]);

        let mut store = RouterStoreData::default();
        store.outbound_sources.clear();
        store.outbound_sources.push(OutboundSource {
            id: "src_ff".into(),
            enabled: true,
            source_type: "subscription".into(),
            include_urltest_groups: true,
            hide_urltest_group_outbounds: true,
            cached_nodes: parsed.clone(),
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "MAIN".into(),
            enabled: true,
            label: "Main".into(),
            action: "proxy".into(),
            outbound_source_refs: vec!["src_ff".into()],
            user_domains: vec!["example.org".into()],
            ..Default::default()
        });

        let cfg_on = compile_core_config(&store).expect("compile groups on");
        let obs_on = cfg_on["outbounds"].as_array().unwrap();
        assert!(obs_on.iter().any(|o| o["tag"] == "🇪🇺 🌍 Автовыбор"));
        assert!(
            obs_on
                .iter()
                .any(|o| o["tag"] == "🇪🇺 🌍 Автовыбор (RESERVE_BAL)")
        );
        assert!(obs_on.iter().any(|o| o["tag"] == "🇸🇪 Швеция"));

        // With groups OFF (and hide_urltest_group_outbounds = true): xhttp-de & se-srv survive,
        // reserve-1 & duplicate de-shared WS drop, SE prefers country group label over umbrella auto.
        store.outbound_sources[0].include_urltest_groups = false;
        let built_off = build_source_outbounds(&store.outbound_sources[0]);
        let visible_tags: Vec<&str> = built_off
            .iter()
            .filter(|(_, _, vis)| *vis)
            .map(|(t, _, _)| t.as_str())
            .collect();
        assert!(visible_tags.contains(&"🇩🇪 Германия (WS)"));
        assert!(!visible_tags.iter().any(|t| t.contains("reserve")));
        assert!(
            built_off
                .iter()
                .any(|(_, ob, vis)| *vis && ob["transport"]["path"] == "/xhttp"),
            "distinct transport on shared host:port must not be wiped: {visible_tags:?}"
        );
        assert_eq!(
            built_off
                .iter()
                .filter(|(_, ob, vis)| *vis && ob["server"] == "se-only.example")
                .count(),
            1
        );
        assert!(visible_tags.iter().any(|t| t.contains("🇸🇪 Швеция")));
    }

    #[test]
    fn test_hysteria2_stale_reality_requires_cert_tls_and_no_dns_independent_cache() {
        #[cfg(feature = "server-inbounds")]
        {
            let srv = InboundServer {
                id: "srv_in_H2".into(),
                enabled: true,
                protocol: "hysteria2".into(),
                security: "reality".into(), // stale value left after protocol switch
                listen_port: 8443,
                password: "secret".into(),
                ..Default::default()
            };
            assert!(server_requires_tls(&srv));
            let built = build_inbound_servers(&srv);
            assert_eq!(built.len(), 1);
            assert_eq!(built[0]["type"], "hysteria2");
            assert!(built[0]["tls"].get("reality").is_none());
            assert_eq!(
                built[0]["tls"]["certificate_path"],
                "/etc/tachyon/server-certs/srv_in_H2.crt"
            );
            assert_eq!(
                built[0]["tls"]["key_path"],
                "/etc/tachyon/server-certs/srv_in_H2.key"
            );
        }

        let mut store = RouterStoreData::default();
        store.settings.dns_local_cache = true;
        store.sections.push(RoutingSection {
            id: "MAIN".into(),
            enabled: true,
            label: "Main".into(),
            action: "direct".into(),
            user_domains: vec!["example.org".into()],
            ..Default::default()
        });
        let cfg = compile_core_config(&store).expect("compile core config");
        assert!(cfg["dns"].get("independent_cache").is_none());
    }

    #[test]
    fn test_composite_all_parent_domains_migration_and_intentional_intersection() {
        let base_vpn_store = |parent_domains: Vec<String>, sec_domains: Vec<String>| {
            let mut store = RouterStoreData::default();
            store
                .applied_migrations
                .retain(|m| m != "strip_redundant_composite_parent_domains_v1");
            store.outbound_sources.clear();
            store.balancers.clear();
            store.outbound_groups.clear();
            store.sections.clear();
            store.conditions.clear();

            store.outbound_sources.push(crate::store::OutboundSource {
                id: "src_vpn".to_string(),
                enabled: true,
                source_type: "urls".to_string(),
                proxy_links: vec![
                    "vless://11111111-1111-1111-1111-111111111111@203.0.113.10:443#NL-1"
                        .to_string(),
                    "vless://11111111-1111-1111-1111-111111111112@203.0.113.11:443#DE-2"
                        .to_string(),
                ],
                cached_nodes: vec![
                    make_test_vless_node(
                        "NL-1",
                        "203.0.113.10",
                        443,
                        "11111111-1111-1111-1111-111111111111",
                    ),
                    make_test_vless_node(
                        "DE-2",
                        "203.0.113.11",
                        443,
                        "11111111-1111-1111-1111-111111111112",
                    ),
                ],
                ..Default::default()
            });

            store.conditions = vec![
                TrafficCondition {
                    id: "c_discord".to_string(),
                    enabled: true,
                    condition_type: "atomic".to_string(),
                    user_domains: vec!["discord.com".to_string()],
                    ..Default::default()
                },
                TrafficCondition {
                    id: "c_telegram".to_string(),
                    enabled: true,
                    condition_type: "atomic".to_string(),
                    community_lists: vec!["telegram".to_string()],
                    ..Default::default()
                },
                TrafficCondition {
                    id: "c_apps".to_string(),
                    enabled: true,
                    condition_type: "any".to_string(),
                    children: vec!["c_discord".to_string(), "c_telegram".to_string()],
                    ..Default::default()
                },
                TrafficCondition {
                    id: "c_not_openai".to_string(),
                    enabled: true,
                    condition_type: "atomic".to_string(),
                    user_domains: vec!["openai.com".to_string()],
                    invert: true,
                    ..Default::default()
                },
                TrafficCondition {
                    id: "cond_vpn_policy".to_string(),
                    enabled: true,
                    condition_type: "all".to_string(),
                    children: vec!["c_apps".to_string(), "c_not_openai".to_string()],
                    user_domains: parent_domains,
                    ..Default::default()
                },
            ];

            store.sections.push(RoutingSection {
                id: "vpn".to_string(),
                enabled: true,
                label: "VPN".to_string(),
                action: "proxy".to_string(),
                connection_type: "vless".to_string(),
                outbound_source_refs: vec!["src_vpn".to_string()],
                condition_refs: vec!["cond_vpn_policy".to_string()],
                user_domains: sec_domains,
                ..Default::default()
            });

            store
        };

        // Scenario A: legacy duplicate `catalog.example` copied onto `cond_vpn_policy`
        let mut legacy_store = base_vpn_store(
            vec!["catalog.example".to_string()],
            vec!["catalog.example".to_string(), "extra.example".to_string()],
        );

        let before_cfg = compile_core_config(&legacy_store).expect("compile before migration");
        let before_sec_rule = before_cfg["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| {
                r["domain_suffix"] == json!(["catalog.example", "extra.example"])
                    || r["domain_suffix"] == json!(["catalog.example"])
            })
            .expect("section domain rule before migration");
        let vpn_ob = before_sec_rule["outbound"]
            .as_str()
            .expect("vpn outbound")
            .to_string();
        assert_ne!(vpn_ob, "direct");
        assert_ne!(vpn_ob, "block");

        let before_comp = before_cfg["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["outbound"] == vpn_ob && r["type"] == "logical" && r["mode"] == "and")
            .expect("composite rule before migration");
        let before_comp_str = serde_json::to_string(before_comp).unwrap();
        assert!(
            before_comp_str.contains("catalog.example"),
            "before migration redundant parent domain filtered the AND branch"
        );

        // Migrate duplicated parent domains away
        assert!(legacy_store.apply_strip_redundant_composite_parent_domains_v1());
        assert!(
            legacy_store
                .conditions
                .iter()
                .find(|c| c.id == "cond_vpn_policy")
                .unwrap()
                .user_domains
                .is_empty()
        );

        let after_cfg = compile_core_config(&legacy_store).expect("compile after migration");
        let after_rules = after_cfg["route"]["rules"].as_array().unwrap();
        let after_comp = after_rules
            .iter()
            .find(|r| r["outbound"] == vpn_ob && r["type"] == "logical" && r["mode"] == "and")
            .expect("composite rule after migration");
        let after_comp_str = serde_json::to_string(after_comp).unwrap();
        assert!(after_comp_str.contains("discord.com"));
        assert!(after_comp_str.contains("openai.com"));
        assert!(after_comp_str.contains("trs-telegram"));
        assert!(
            !after_comp_str.contains("catalog.example"),
            "after migration composite rule must no longer AND with catalog.example"
        );

        // Section's own user_domains rule still routes independently
        assert!(after_rules.iter().any(|r| {
            r["outbound"] == vpn_ob
                && r["domain_suffix"].as_array().is_some_and(|arr| {
                    arr.contains(&json!("catalog.example")) && arr.contains(&json!("extra.example"))
                })
        }));

        // Scenario B: intentional non-duplicated parent criterion MUST be preserved by migration
        // and intersected in `build_condition_rule`
        let mut intentional_store = base_vpn_store(
            vec!["intentional-parent.example".to_string()],
            vec!["catalog.example".to_string()],
        );
        assert!(intentional_store.apply_strip_redundant_composite_parent_domains_v1());
        assert_eq!(
            intentional_store
                .conditions
                .iter()
                .find(|c| c.id == "cond_vpn_policy")
                .unwrap()
                .user_domains,
            vec!["intentional-parent.example".to_string()]
        );

        let intentional_cfg =
            compile_core_config(&intentional_store).expect("compile intentional composite");
        let intentional_comp = intentional_cfg["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["outbound"] == vpn_ob && r["type"] == "logical" && r["mode"] == "and")
            .expect("intentional composite AND rule");
        let intentional_str = serde_json::to_string(intentional_comp).unwrap();
        assert!(intentional_str.contains("intentional-parent.example"));
        assert!(intentional_str.contains("discord.com"));
        assert!(intentional_str.contains("openai.com"));
    }

    #[test]
    fn test_futurefast_shaped_xray_json_with_urltest_and_xmux_lifetime_stripped() {
        let parsed = normalize_singbox_json_outbounds(&[
            json!({
                "type": "urltest",
                "tag": "Автовыбор",
                "remark": "Автовыбор",
                "outbounds": ["proxy-vless", "proxy-hy2"]
            }),
            json!({
                "type": "vless",
                "tag": "proxy-vless",
                "__tachyon_hidden": true,
                "server": "de1.example.org",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "tls": { "enabled": true, "server_name": "de1.example.org" },
                "transport": {
                    "type": "xhttp",
                    "mode": "auto",
                    "path": "/api",
                    "xmux": {
                        "maxConcurrency": "8-16",
                        "cMaxLifetimeMs": "30000-60000",
                        "cMaxReuseTimes": "16-32"
                    }
                }
            }),
            json!({
                "type": "hysteria2",
                "tag": "proxy-hy2",
                "__tachyon_hidden": true,
                "server": "fi1.example.org",
                "server_port": 8443,
                "password": "secret-pass",
                "tls": { "enabled": true, "server_name": "fi1.example.org", "alpn": ["h3"] }
            }),
        ]);
        assert!(parsed.iter().any(|n| n.protocol == "urltest"));
        assert!(parsed.iter().any(|n| n.server == "de1.example.org"));
        assert!(parsed.iter().any(|n| n.server == "fi1.example.org"));

        let mut store = RouterStoreData::factory_defaults();
        store.outbound_sources = vec![OutboundSource {
            id: "src_ff".to_string(),
            enabled: true,
            name: "FF".to_string(),
            source_type: "subscription".to_string(),
            subscription_urls: vec!["https://example.invalid/sub".to_string()],
            include_urltest_groups: true,
            hide_urltest_group_outbounds: true,
            cached_nodes: parsed,
            ..Default::default()
        }];
        store.sections = vec![RoutingSection {
            id: "main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_ff".to_string()],
            domains: vec!["example.org".to_string()],
            ..Default::default()
        }];

        let cfg = compile_core_config(&store).expect("compile futurefast core config");
        let cfg_text = serde_json::to_string(&cfg).unwrap();
        assert!(!cfg_text.contains("c_max_lifetime_ms"));
        assert!(!cfg_text.contains("cMaxLifetimeMs"));
        let outbounds = cfg["outbounds"].as_array().unwrap();
        assert!(outbounds.iter().any(|o| o["type"] == "urltest"));
        assert!(outbounds.iter().any(|o| o["type"] == "vless"));
        assert!(outbounds.iter().any(|o| o["type"] == "hysteria2"));
    }

    #[test]
    fn test_condition_domains_field_compiles_into_domain_suffix() {
        let mut store = RouterStoreData::factory_defaults();
        store.outbound_sources = vec![OutboundSource {
            id: "src_vless".to_string(),
            enabled: true,
            name: "Node".to_string(),
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@edge.example.org:443?security=tls#Node"
                    .to_string(),
            ],
            cached_nodes: vec![
                make_test_vless_node("Node", "edge.example.org", 443, "11111111-1111-4111-8111-111111111111"),
            ],
            ..Default::default()
        }];
        store.conditions = vec![TrafficCondition {
            id: "cond_only_explicit".to_string(),
            enabled: true,
            name: "Only Explicit Domains".to_string(),
            condition_type: "atomic".to_string(),
            domains: vec!["custom-suffix.example".to_string()],
            user_domains: Vec::new(),
            ..Default::default()
        }];
        store.sections = vec![RoutingSection {
            id: "sec_main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_vless".to_string()],
            condition_refs: vec!["cond_only_explicit".to_string()],
            ..Default::default()
        }];

        let cfg = compile_core_config(&store).expect("compile condition domains");
        let rules = cfg["route"]["rules"].as_array().unwrap();
        assert!(rules.iter().any(|r| {
            r["domain_suffix"]
                .as_array()
                .is_some_and(|arr| arr.contains(&json!("custom-suffix.example")))
        }));
    }

    #[test]
    fn test_awg31_source_and_uri_compilation() {
        let mut store = RouterStoreData::default();
        store.sections.clear();
        store.conditions.clear();
        store.outbound_groups.clear();
        store.balancers.clear();
        store.outbound_sources = vec![OutboundSource {
            id: "src_awg31_direct".to_string(),
            enabled: true,
            name: "AWG31 Direct".to_string(),
            source_type: "awg".to_string(),
            wg_endpoint: "198.51.100.44:51820".to_string(),
            wg_private_key: "cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ=".to_string(),
            wg_peer_public_key: "QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI=".to_string(),
            wg_local_address: "10.8.0.2/32, fd00::2/128".to_string(),
            awg_version: "3.1".to_string(),
            awg_jc: 0,
            awg_s1: 4,
            awg_s2: 8,
            awg_h1: "100-200".to_string(),
            awg_h2: "300-400".to_string(),
            awg_h3: "500-600".to_string(),
            awg_h4: "700-800".to_string(),
            awg_i1: "0a1b2c".to_string(),
            awg_keepalive: "25-35".to_string(),
            awg_header_protection_key: "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=".to_string(),
            awg_content_padding_addition: "10-100".to_string(),
            awg_random_trailers: true,
            awg_disable_cookies: true,
            awg_rekey_after_time: "100-120".to_string(),
            awg_rekey_timeout: "3-7".to_string(),
            awg_reject_after_time: "150-180".to_string(),
            awg_keepalive_timeout: "5-15".to_string(),
            awg_max_handshake_attempts: "15-20".to_string(),
            ..Default::default()
        }];
        store.sections.push(RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_awg31_direct".to_string()],
            user_domains: vec!["example.org".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile awg 3.1 source");
        let ep = cfg["endpoints"]
            .as_array()
            .expect("endpoints")
            .iter()
            .find(|e| e["tag"] == "wg-src_awg31_direct")
            .expect("wg-src_awg31_direct endpoint");
        assert_eq!(ep["address"], json!(["10.8.0.2/32", "fd00::2/128"]));
        assert_eq!(ep["s1"], json!(20));
        assert_eq!(ep["s2"], json!(20));
        assert_eq!(ep["s3"], json!(20));
        assert_eq!(ep["s4"], json!(20));
        assert_eq!(ep["h1"], json!("100-200"));
        assert_eq!(ep["i1"], json!("<b 0x0a1b2c>"));
        assert_eq!(
            ep["header_protection_key"],
            json!("QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=")
        );
        assert_eq!(ep["content_padding_addition"], json!("10-100"));
        assert_eq!(ep["random_trailers"], json!(true));
        assert_eq!(ep["disable_cookies"], json!(true));
        assert_eq!(ep["rekey_after_time"], json!("100-120"));
        assert_eq!(ep["rekey_timeout"], json!("3-7"));
        assert_eq!(ep["reject_after_time"], json!("150-180"));
        assert_eq!(ep["keepalive_timeout"], json!("5-15"));
        assert_eq!(ep["max_handshake_attempts"], json!("15-20"));
        assert_eq!(
            ep["peers"][0]["persistent_keepalive_interval"],
            json!("25-35")
        );
    }

    #[test]
    fn test_doh_detour_resilient_group_and_multi_bootstrap_anti_deadlock() {
        let mut store = RouterStoreData::default();
        store.sections.clear();
        store.conditions.clear();
        store.outbound_groups.clear();
        store.balancers.clear();
        store.outbound_sources = vec![OutboundSource {
            id: "src_vpn".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#VPN1"
                    .to_string(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "VPN1",
                "vpn.example.org",
                443,
                "11111111-1111-4111-8111-111111111111",
            )],
            ..Default::default()
        }];
        store.sections.push(RoutingSection {
            id: "ProxySec".to_string(),
            enabled: true,
            label: "Proxy".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_vpn".to_string()],
            user_domains: vec!["blocked.example".to_string()],
            ..Default::default()
        });
        store.settings.dns_type = "doh".to_string();
        store.settings.dns_servers = vec!["https://dns.google/dns-query".to_string()];
        store.settings.dns_detour_enabled = true;
        store.settings.dns_detour_section = "ProxySec".to_string();
        store.settings.dns_fallback_servers = vec!["9.9.9.9".to_string()];
        store.settings.bootstrap_dns_servers = vec!["77.88.8.8".to_string(), "1.1.1.1".to_string()];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile anti-deadlock dns");
        assert_eq!(cfg["route"]["default_domain_resolver"], "dns-remote");
        assert_eq!(cfg["dns"]["final"], "dns-remote");

        let srvs = cfg["dns"]["servers"].as_array().expect("dns servers");
        let boot_group = srvs
            .iter()
            .find(|s| s["tag"] == "dns-bootstrap")
            .expect("dns-bootstrap group");
        assert_eq!(boot_group["type"], "group");
        assert_eq!(
            boot_group["servers"],
            json!(["dns-bootstrap-1", "dns-bootstrap-2"])
        );

        let rem1 = srvs
            .iter()
            .find(|s| s["tag"] == "dns-remote-1")
            .expect("dns-remote-1");
        assert_eq!(rem1["type"], "https");
        assert_eq!(rem1["detour"], "VPN1");
        assert_eq!(rem1["domain_resolver"], "dns-bootstrap");

        assert!(
            srvs.iter().all(|s| s["tag"] != "dns-fallback-1"),
            "plain UDP dns-fallback-1 must not be emitted into encrypted dns-remote group"
        );

        let rem_group = srvs
            .iter()
            .find(|s| s["tag"] == "dns-remote")
            .expect("dns-remote group");
        assert_eq!(rem_group["type"], "group");
        assert_eq!(rem_group["mode"], "parallel");
        assert_eq!(rem_group["servers"], json!(["dns-remote-1"]));
    }

    #[test]
    fn test_dns_remote_encrypted_excludes_plain_udp_fallbacks_issue_489() {
        let mut store = RouterStoreData::default();
        store.sections.clear();
        store.conditions.clear();
        store.outbound_groups.clear();
        store.balancers.clear();
        store.outbound_sources.clear();
        store.settings.dns_type = "doh".to_string();
        store.settings.dns_servers = vec![
            "https://1.1.1.1/dns-query".to_string(),
            "https://dns.google/dns-query".to_string(),
        ];
        store.settings.dns_fallback_servers = vec![
            "8.8.4.4".to_string(),
            "https://dns.quad9.net/dns-query".to_string(),
        ];
        store.settings.bootstrap_dns_servers = vec!["8.8.8.8".to_string()];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile issue 489 doh");
        let srvs = cfg["dns"]["servers"].as_array().expect("dns servers");
        let rem_group = srvs
            .iter()
            .find(|s| s["tag"] == "dns-remote")
            .expect("dns-remote group");
        let members = rem_group["servers"].as_array().expect("group members");
        assert_eq!(
            members,
            &vec![
                json!("dns-remote-1"),
                json!("dns-remote-2"),
                json!("dns-fallback-1"),
            ]
        );
        for tag in members {
            let entry = srvs
                .iter()
                .find(|s| s["tag"] == *tag)
                .expect("member server must exist");
            assert_eq!(entry["type"], "https");
        }
        assert!(
            !members.contains(&json!("dns-bootstrap")),
            "plain UDP dns-bootstrap must never be added to encrypted dns-remote"
        );

        // Plain UDP mode still includes UDP fallbacks and dns-bootstrap.
        let mut udp_store = store.clone();
        udp_store.settings.dns_type = "udp".to_string();
        udp_store.settings.dns_servers = vec!["77.88.8.8".to_string()];
        udp_store.settings.dns_fallback_servers = vec!["8.8.4.4".to_string()];
        let udp_cfg =
            compile_core_config_with_wan6(&udp_store, false).expect("compile issue 489 udp");
        let udp_rem = udp_cfg["dns"]["servers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["tag"] == "dns-remote")
            .expect("udp dns-remote");
        assert_eq!(
            udp_rem["servers"],
            json!([
                "dns-remote-1",
                "dns-fallback-1",
                "dns-fallback-2",
                "dns-bootstrap"
            ])
        );
    }

    #[test]
    fn test_safe_minimal_respects_fail_closed_block_final() {
        let store = RouterStoreData::default();
        let normal_safe = compile_safe_minimal_core_config(&store);
        assert_eq!(normal_safe["route"]["final"], "direct");

        let mut fail_closed = RouterStoreData::default();
        fail_closed.settings.emergency_direct_bypass = false;
        let blocked_safe = compile_safe_minimal_core_config(&fail_closed);
        assert_eq!(blocked_safe["route"]["final"], "block");
    }

    #[test]
    fn test_dns_remote_omits_direct_fallback_under_fail_closed_detour() {
        let mut store = RouterStoreData::default();
        store.sections.clear();
        store.conditions.clear();
        store.outbound_groups.clear();
        store.balancers.clear();
        store.outbound_sources = vec![OutboundSource {
            id: "src_vpn".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#VPN1"
                    .to_string(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "VPN1",
                "vpn.example.org",
                443,
                "11111111-1111-4111-8111-111111111111",
            )],
            ..Default::default()
        }];
        store.sections.push(RoutingSection {
            id: "ProxySec".to_string(),
            enabled: true,
            label: "Proxy".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_vpn".to_string()],
            user_domains: vec!["blocked.example".to_string()],
            ..Default::default()
        });
        store.settings.emergency_direct_bypass = false;
        store.settings.dns_type = "doh".to_string();
        store.settings.dns_servers = vec!["https://dns.google/dns-query".to_string()];
        store.settings.dns_detour_enabled = true;
        store.settings.dns_detour_section = "ProxySec".to_string();
        store.settings.dns_fallback_servers = vec!["9.9.9.9".to_string()];
        store.settings.bootstrap_dns_servers = vec!["77.88.8.8".to_string(), "1.1.1.1".to_string()];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile fail-closed dns");
        assert_eq!(cfg["route"]["default_domain_resolver"], "dns-remote");
        let vpn1 = cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "VPN1")
            .expect("VPN1 outbound");
        assert_eq!(vpn1["domain_resolver"], "dns-bootstrap");

        let srvs = cfg["dns"]["servers"].as_array().expect("dns servers");
        assert!(srvs.iter().any(|s| s["tag"] == "dns-bootstrap"));
        let rem_group = srvs
            .iter()
            .find(|s| s["tag"] == "dns-remote")
            .expect("dns-remote group");
        assert_eq!(rem_group["servers"], json!(["dns-remote-1"]));
    }

    #[test]
    fn test_geoip_mode_exclude_emits_inverted_rule_set() {
        let make_base = || {
            let mut store = RouterStoreData::default();
            store.sections.clear();
            store.conditions.clear();
            store.outbound_groups.clear();
            store.balancers.clear();
            store.outbound_sources = vec![OutboundSource {
                id: "src_vpn".to_string(),
                enabled: true,
                source_type: "proxy_links".to_string(),
                proxy_links: vec![
                    "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#VPN1"
                        .to_string(),
                ],
                cached_nodes: vec![
                    make_test_vless_node("VPN1", "vpn.example.org", 443, "11111111-1111-4111-8111-111111111111"),
                ],
                ..Default::default()
            }];
            store
        };

        // (a) Pure geoip exclude without other criteria -> inverted rule_set rule
        let mut store_only = make_base();
        store_only.sections.push(RoutingSection {
            id: "GeoExcludeOnly".to_string(),
            enabled: true,
            label: "GeoExcludeOnly".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_vpn".to_string()],
            geoip_codes: vec!["ru".to_string()],
            geoip_mode: "exclude".to_string(),
            ..Default::default()
        });
        let cfg_only =
            compile_core_config_with_wan6(&store_only, false).expect("geoip exclude only");
        let rules_only = cfg_only["route"]["rules"].as_array().unwrap();
        assert!(rules_only.iter().any(|r| {
            r["outbound"] == "VPN1"
                && r["rule_set"] == json!(["geoip-ru"])
                && r["invert"] == json!(true)
        }));

        // (b) Domain + geoip exclude -> logical AND of domain matcher + inverted geoip rule_set
        let mut store_dom = make_base();
        store_dom.sections.push(RoutingSection {
            id: "GeoExcludeDom".to_string(),
            enabled: true,
            label: "GeoExcludeDom".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_vpn".to_string()],
            user_domains: vec!["example.com".to_string()],
            geoip_codes: vec!["ru".to_string()],
            geoip_mode: "exclude".to_string(),
            ..Default::default()
        });
        let cfg_dom =
            compile_core_config_with_wan6(&store_dom, false).expect("geoip exclude + dom");
        let rules_dom = cfg_dom["route"]["rules"].as_array().unwrap();
        assert!(rules_dom.iter().any(|r| {
            r["outbound"] == "VPN1"
                && r["type"] == "logical"
                && r["mode"] == "and"
                && r["rules"].as_array().is_some_and(|arr| {
                    arr.iter()
                        .any(|s| s["domain_suffix"] == json!(["example.com"]))
                        && arr.iter().any(|s| {
                            s["rule_set"] == json!(["geoip-ru"]) && s["invert"] == json!(true)
                        })
                })
        }));

        // (c) geoip_mode = "exclude_direct" emits earlier direct rule for geoip-ru
        let mut store_direct = make_base();
        store_direct.sections.push(RoutingSection {
            id: "GeoExcludeDirect".to_string(),
            enabled: true,
            label: "GeoExcludeDirect".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_vpn".to_string()],
            geoip_codes: vec!["ru".to_string()],
            geoip_mode: "exclude_direct".to_string(),
            match_all: true,
            ..Default::default()
        });
        let cfg_dir =
            compile_core_config_with_wan6(&store_direct, false).expect("geoip exclude_direct");
        let rules_dir = cfg_dir["route"]["rules"].as_array().unwrap();
        let direct_idx = rules_dir
            .iter()
            .position(|r| {
                r["outbound"] == "direct"
                    && r["rule_set"] == json!(["geoip-ru"])
                    && r.get("invert").is_none()
            })
            .expect("direct geoip-ru rule");
        let proxy_idx = rules_dir
            .iter()
            .position(|r| r["outbound"] == "VPN1" && r.get("inbound").is_none())
            .expect("VPN1 section rule");
        assert!(direct_idx < proxy_idx);
    }

    #[test]
    fn test_fptn_normalization_and_server_counting() {
        let token_payload = json!({
            "version": 2,
            "service_name": "MyFPTN",
            "username": "u1",
            "password": "p1",
            "servers": [
                { "name": "DE-1", "host": "198.51.100.10", "port": 443 },
                { "name": "DE-1", "host": "198.51.100.11", "port": 8443 }
            ],
            "censorship_zone_servers": [
                { "name": "FI-1", "ip": "198.51.100.12", "port": 443 }
            ]
        });
        let raw_json = serde_json::to_string(&token_payload).unwrap();
        let b64 = B64_STD.encode(raw_json.as_bytes());
        let multiline = format!("FPTN://{}\n  {}#label", &b64[..20], &b64[20..]);

        let norm_ml = normalize_fptn_token_input(&multiline).expect("multiline normalize");
        assert!(norm_ml.starts_with("fptn:"));
        assert!(!norm_ml.contains('\n'));
        assert!(!norm_ml.contains('#'));
        assert!(!norm_ml.starts_with("fptn://"));

        let norm_brotli = normalize_fptn_token_input("fptnb://YWJj\nZGVm#frag").expect("fptnb");
        assert_eq!(norm_brotli, "fptnb:YWJjZGVm");

        let norm_json = normalize_fptn_token_input(&raw_json).expect("raw json normalize");
        assert!(norm_json.starts_with("fptn:"));
        let dec = decode_fptn_token_json(&multiline).expect("decode multiline");
        assert_eq!(count_fptn_token_servers(&dec), 3);
        let dec_json = decode_fptn_token_json(&raw_json).expect("decode raw json");
        assert_eq!(count_fptn_token_servers(&dec_json), 3);
    }

    #[test]
    fn test_fptn_source_expands_without_cached_nodes_and_normalizes_bypass() {
        let token_payload = json!({
            "version": 2,
            "service_name": "CompatFPTN",
            "username": "u1",
            "password": "p1",
            "servers": [],
            "censorship_zone_servers": [
                { "name": "EU-1", "ip": "198.51.100.20" },
                { "name": "EU-2", "host": "198.51.100.21", "port": 8443 }
            ]
        });
        let tok_link = format!(
            "fptn:{}",
            B64_STD.encode(serde_json::to_vec(&token_payload).unwrap())
        );
        let src = OutboundSource {
            id: "fptn_compat".to_string(),
            enabled: true,
            source_type: "fptn".to_string(),
            fptn_sni: "sni.example.com".to_string(),
            fptn_bypass_method: "sni_reality".to_string(),
            fptn_preferred_server: "EU-2".to_string(),
            proxy_links: vec![tok_link],
            ..Default::default()
        };
        let outs = build_source_outbounds(&src);
        assert_eq!(outs.len(), 2);
        assert_eq!(outs[0].0, "fptn-fptn_compat-0/EU-2");
        assert_eq!(outs[0].1["server"], "198.51.100.21");
        assert_eq!(outs[0].1["server_port"], 8443);
        assert_eq!(outs[0].1["bypass_method"], "reality");
        assert_eq!(outs[0].1["sni"], "sni.example.com");
        assert_eq!(outs[1].0, "fptn-fptn_compat-0/EU-1");
        assert_eq!(outs[1].1["server"], "198.51.100.20");
        assert_eq!(outs[1].1["server_port"], 443);
        assert_eq!(normalize_fptn_bypass_method("obfs"), "obfuscation");
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_inbound_server_awg31_compiles_and_exports_params() {
        let mut store = RouterStoreData::factory_defaults();
        let hpk = "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=".to_string();
        let srv = InboundServer {
            id: "srv_awg31".to_string(),
            enabled: true,
            label: "AWG31".to_string(),
            protocol: "awg".to_string(),
            listen_port: 51820,
            awg_version: "3.1".to_string(),
            awg_local_address: "10.9.0.1/24".to_string(),
            awg_client_address: "10.9.0.2/32".to_string(),
            awg_jc: 4,
            awg_jmin: 40,
            awg_jmax: 70,
            awg_s1: 5,
            awg_s2: 6,
            awg_s3: 7,
            awg_s4: 8,
            awg_h1: "11".to_string(),
            awg_h2: "22".to_string(),
            awg_h3: "33".to_string(),
            awg_h4: "44".to_string(),
            awg_i1: "<b 0x1122>".to_string(),
            awg_j1: "<r 8>".to_string(),
            awg_itime: 150,
            awg_header_protection_key: hpk.clone(),
            awg_content_padding_addition: "38-104".to_string(),
            awg_random_trailers: true,
            awg_disable_cookies: true,
            awg_rekey_after_time: "120-180".to_string(),
            awg_rekey_timeout: "5".to_string(),
            awg_reject_after_time: "240".to_string(),
            awg_keepalive_timeout: "10-15".to_string(),
            awg_max_handshake_attempts: "20".to_string(),
            awg_private_key: "SRV_PRIV".to_string(),
            awg_server_public_key: "SRV_PUB".to_string(),
            awg_client_private_key: "CLI_PRIV".to_string(),
            awg_peer_public_key: "CLI_PUB".to_string(),
            ..Default::default()
        };
        store.servers.push(srv.clone());

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile core config");
        let ep = cfg["endpoints"]
            .as_array()
            .expect("endpoints array")
            .iter()
            .find(|e| e["type"] == "wireguard")
            .expect("wireguard inbound endpoint");
        assert_eq!(ep["s1"], json!(20));
        assert_eq!(ep["s2"], json!(20));
        assert_eq!(ep["s3"], json!(20));
        assert_eq!(ep["s4"], json!(20));
        assert_eq!(ep["itime"], json!(150));
        assert_eq!(ep["header_protection_key"], json!(hpk));
        assert_eq!(ep["content_padding_addition"], json!("38-104"));
        assert_eq!(ep["random_trailers"], json!(true));
        assert_eq!(ep["disable_cookies"], json!(true));
        assert_eq!(ep["rekey_after_time"], json!("120-180"));
        assert_eq!(ep["rekey_timeout"], json!(5));
        assert_eq!(ep["reject_after_time"], json!(240));
        assert_eq!(ep["keepalive_timeout"], json!("10-15"));
        assert_eq!(ep["max_handshake_attempts"], json!(20));

        let wg_conf = build_server_wg_conf(&srv, Some("198.51.100.1"));
        assert!(wg_conf.contains("S1 = 20\n"));
        assert!(wg_conf.contains("S4 = 20\n"));
        assert!(wg_conf.contains(&format!("HeaderProtectionKey = {hpk}")));
        assert!(wg_conf.contains("ContentPaddingAddition = 38-104"));
        assert!(wg_conf.contains("RekeyAfterTime = 120-180"));
        assert!(wg_conf.contains("RekeyTimeout = 5"));
        assert!(wg_conf.contains("RejectAfterTime = 240"));
        assert!(wg_conf.contains("KeepaliveTimeout = 10-15"));
        assert!(wg_conf.contains("MaxHandshakeAttempts = 20"));
        assert!(wg_conf.contains("RandomTrailers = on"));
        assert!(wg_conf.contains("DisableCookies = on"));
        assert!(!wg_conf.contains("ITime ="));
        assert!(!wg_conf.contains("Itime ="));
        assert!(!wg_conf.contains("J1 ="));

        let uri = build_server_share_uri(&srv, Some("198.51.100.1"));
        assert!(uri.contains("&s1=20&s2=20"));
        assert!(uri.contains("&s3=20&s4=20"));
        assert!(uri.contains("&itime=150"));
        assert!(uri.contains(&format!("&header_protection_key={hpk}")));
        assert!(uri.contains("&content_padding_addition=38-104"));
        assert!(uri.contains("&random_trailers=1"));
        assert!(uri.contains("&disable_cookies=1"));
        assert!(uri.contains("&rekey_after_time=120-180"));
        assert!(uri.contains("&max_handshake_attempts=20"));
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_awg_version_gating_and_wg_conf_without_jc() {
        let hpk = "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=".to_string();

        let make_src = |ver: &str| OutboundSource {
            id: format!("src_v_{ver}"),
            enabled: true,
            source_type: "awg".to_string(),
            wg_endpoint: "198.51.100.44:51820".to_string(),
            wg_private_key: "cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ=".to_string(),
            wg_peer_public_key: "QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI=".to_string(),
            wg_local_address: "10.8.0.2/32".to_string(),
            awg_version: ver.to_string(),
            awg_jc: 4,
            awg_jmin: 16,
            awg_jmax: 64,
            awg_s1: 4,
            awg_s2: 8,
            awg_h1: "10".to_string(),
            awg_h2: "20".to_string(),
            awg_h3: "30".to_string(),
            awg_h4: "40".to_string(),
            awg_i1: "<b 0x1122>".to_string(),
            awg_header_protection_key: hpk.clone(),
            awg_content_padding_addition: "10-100".to_string(),
            awg_random_trailers: true,
            awg_disable_cookies: true,
            awg_rekey_after_time: "100-120".to_string(),
            awg_rekey_timeout: "3-7".to_string(),
            awg_reject_after_time: "150-180".to_string(),
            awg_keepalive_timeout: "5-15".to_string(),
            awg_max_handshake_attempts: "15-20".to_string(),
            ..Default::default()
        };

        let (_, v2_json, _) = build_source_outbounds(&make_src("2.0"))
            .into_iter()
            .next()
            .unwrap();
        assert_eq!(v2_json["jc"], json!(4));
        assert_eq!(v2_json["s1"], json!(4));
        assert_eq!(v2_json["s2"], json!(8));
        assert_eq!(v2_json["i1"], json!("<b 0x1122>"));
        assert!(v2_json.get("header_protection_key").is_none());
        assert!(v2_json.get("content_padding_addition").is_none());
        assert!(v2_json.get("random_trailers").is_none());
        assert!(v2_json.get("disable_cookies").is_none());
        assert!(v2_json.get("rekey_after_time").is_none());

        let (_, v30_json, _) = build_source_outbounds(&make_src("3.0"))
            .into_iter()
            .next()
            .unwrap();
        assert_eq!(v30_json["s1"], json!(20));
        assert_eq!(v30_json["header_protection_key"], json!(hpk));
        assert_eq!(v30_json["content_padding_addition"], json!("10-100"));
        assert!(v30_json.get("random_trailers").is_none());
        assert!(v30_json.get("disable_cookies").is_none());
        assert!(v30_json.get("rekey_after_time").is_none());

        for ver in ["3.1", ""] {
            let (_, v31_json, _) = build_source_outbounds(&make_src(ver))
                .into_iter()
                .next()
                .unwrap();
            assert_eq!(v31_json["header_protection_key"], json!(hpk));
            assert_eq!(v31_json["random_trailers"], json!(true));
            assert_eq!(v31_json["disable_cookies"], json!(true));
            assert_eq!(v31_json["rekey_after_time"], json!("100-120"));
        }

        let srv_no_jc = InboundServer {
            id: "srv_no_jc".to_string(),
            enabled: true,
            protocol: "awg".to_string(),
            listen_port: 51820,
            awg_version: "3.1".to_string(),
            awg_jc: 0,
            awg_i1: "<b 0x1122>".to_string(),
            awg_header_protection_key: hpk.clone(),
            awg_content_padding_addition: "16-64".to_string(),
            awg_random_trailers: true,
            awg_disable_cookies: true,
            awg_rekey_after_time: "100-120".to_string(),
            awg_client_private_key: "CLI_PRIV".to_string(),
            awg_server_public_key: "SRV_PUB".to_string(),
            ..Default::default()
        };
        let wg_conf = build_server_wg_conf(&srv_no_jc, Some("198.51.100.1"));
        assert!(wg_conf.contains("S1 = 20\n"));
        assert!(wg_conf.contains("I1 = <b 0x1122>"));
        assert!(wg_conf.contains(&format!("HeaderProtectionKey = {hpk}")));
        assert!(wg_conf.contains("ContentPaddingAddition = 16-64"));
        assert!(wg_conf.contains("RandomTrailers = on"));
        assert!(wg_conf.contains("DisableCookies = on"));
        assert!(!wg_conf.contains("ITime ="));
        assert!(!wg_conf.contains("Itime ="));
        assert!(!wg_conf.contains("J1 ="));
        assert!(wg_conf.contains("RekeyAfterTime = 100-120"));
    }

    #[test]
    fn test_sprint3_qwdtt_order_awg_bounds_and_dot_bootstrap() {
        let zero_hpk = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        assert!(!is_valid_non_zero_awg_hpk(zero_hpk));
        assert_eq!(normalize_awg_jmin_jmax(80, 0), (80, 80));
        assert_eq!(normalize_awg_jmin_jmax(90, 40), (40, 90));

        let mut store = RouterStoreData::default();
        store.settings.bootstrap_dns_servers = vec!["tls://dns.google".to_string()];
        store.settings.fallback_wan_bootstrap = false;
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile dot bootstrap");
        let dns_servers = cfg["dns"]["servers"].as_array().unwrap();
        let boot_group = dns_servers
            .iter()
            .find(|s| s["tag"] == "dns-bootstrap")
            .expect("dns-bootstrap group when DoT host has no numeric IP");
        assert_eq!(boot_group["type"], "group");
        assert!(
            dns_servers
                .iter()
                .any(|s| s["type"] == "udp" && s["server"] == "77.88.8.8"),
            "numeric fallback 77.88.8.8 must be injected alongside hostname DoT bootstrap"
        );
    }

    #[test]
    fn test_subscription_keyword_passes_decodes_percent_encoded_names() {
        // Share-link fragments keep node names percent-encoded until the link is
        // decoded; keywords must match the readable name in either form.
        let inc = vec!["Финляндия".to_string(), "Denmark".to_string()];
        let exc = vec!["Estonia".to_string()];
        let encoded_fi = "%D0%A4%D0%B8%D0%BD%D0%BB%D1%8F%D0%BD%D0%B4%D0%B8%D1%8F%201";
        assert!(subscription_keyword_passes(encoded_fi, &inc, &[]));
        let encoded_ee = "%F0%9F%87%AA%F0%9F%87%AA%20Estonia%20%5B%2ACIDR%5D";
        assert!(!subscription_keyword_passes(encoded_ee, &[], &exc));
        // Plain names keep the existing contract.
        assert!(subscription_keyword_passes("🇫🇮 Финляндия Fast", &inc, &[]));
        assert!(!subscription_keyword_passes("🇩🇪 Германия vip", &inc, &[]));
    }

    #[test]
    fn test_subscription_keyword_filters_issue_480_priority_urltest_and_section() {
        // 1) Unicode case-folding, emojis, and exclude-beats-include precedence
        let inc = vec!["финляндия".to_string(), "🇩🇪".to_string()];
        let exc = vec!["lte".to_string(), "VIP".to_string()];
        assert!(subscription_keyword_passes("🇫🇮 Финляндия Fast", &inc, &exc));
        assert!(subscription_keyword_passes("🇩🇪 Германия #1", &inc, &exc));
        assert!(!subscription_keyword_passes("🇫🇮 Финляндия LTE", &inc, &exc));
        assert!(!subscription_keyword_passes("🇩🇪 Германия vip", &inc, &exc));
        assert!(!subscription_keyword_passes("🇺🇸 США", &inc, &exc));

        // 2) Exact scenario from issue #480:
        // source `wpn_me` with `include_urltest_groups = false` and `subscription_filter_exclude_keywords = ["LTE"]`,
        // section `TEST` with `priority_failover` / `section_filter_mode = "disabled"`.
        let mut nodes: Vec<ParsedProxyNode> = Vec::new();
        for i in 1..=9 {
            let tag = if i == 1 {
                "Только LTE #1".to_string()
            } else {
                format!("Только LTE #{i}")
            };
            nodes.push(make_test_vless_node(
                &tag,
                &format!("198.51.100.{i}"),
                443,
                &format!("11111111-1111-1111-1111-11111111{i:04}"),
            ));
        }
        for (idx, (tag, ip)) in [
            ("🇫🇮 Финляндия", 101),
            ("🇩🇪 Германия", 102),
            ("🇳🇱 Нидерланды lte-promo", 103),
        ]
        .iter()
        .enumerate()
        {
            nodes.push(make_test_vless_node(
                tag,
                &format!("198.51.100.{ip}"),
                443,
                &format!("22222222-2222-2222-2222-22222222{idx:04}"),
            ));
        }

        let mut store = RouterStoreData::default();
        store.outbound_sources.clear();
        store.sections.clear();
        store.outbound_sources.push(OutboundSource {
            id: "wpn_me".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            include_urltest_groups: false,
            subscription_filter_exclude_keywords: vec!["LTE".to_string()],
            cached_nodes: nodes,
            ..Default::default()
        });
        store.balancers.push(BalancerConfig {
            id: "bal_pf".to_string(),
            enabled: true,
            name: "PF".to_string(),
            balancer_type: "priority".to_string(),
            mode: "priority".to_string(),
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "TEST".to_string(),
            enabled: true,
            label: "TEST".to_string(),
            action: "proxy".to_string(),
            connection_type: "vless".to_string(),
            section_selection_mode: "priority_failover".to_string(),
            section_filter_mode: "disabled".to_string(),
            outbound_source_refs: vec!["wpn_me".to_string()],
            balancer_refs: vec!["bal_pf".to_string()],
            user_domains: vec!["example.org".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile issue 480");
        let obs = cfg["outbounds"].as_array().expect("outbounds");
        assert!(
            !obs.iter().any(|o| o["tag"]
                .as_str()
                .unwrap_or("")
                .to_lowercase()
                .contains("lte")),
            "no LTE outbound must appear in compiled config"
        );
        let sel_test = obs
            .iter()
            .find(|o| o["tag"] == "sel-TEST")
            .expect("sel-TEST")["outbounds"]
            .as_array()
            .expect("sel-TEST members");
        assert!(sel_test.iter().any(|t| t == "🇫🇮 Финляндия"));
        assert!(sel_test.iter().any(|t| t == "🇩🇪 Германия"));
        assert!(
            !sel_test
                .iter()
                .any(|t| t.as_str().unwrap_or("").to_lowercase().contains("lte"))
        );

        let bal_pf = obs
            .iter()
            .find(|o| o["tag"] == "bal-TEST-bal_pf")
            .expect("bal-TEST-bal_pf")["outbounds"]
            .as_array()
            .expect("bal members");
        assert_eq!(
            bal_pf.len(),
            2,
            "only non-LTE nodes remain in priority balancer"
        );

        let caches = build_all_section_balancer_caches(&store);
        let (_, pf_cache) = &caches["TEST"];
        let pf_list = pf_cache["bal-TEST-bal_pf"]["outbounds"]
            .as_array()
            .expect("cached priority outbounds");
        assert_eq!(pf_list.len(), 2);

        // 3) `include_urltest_groups: true` drops excluded urltest group AND its orphaned `json:hidden` children,
        // while preserving `json:hidden` detour targets used by surviving nodes.
        let json_sub = serde_json::json!([
            {
                "type": "urltest",
                "tag": "LTE Group",
                "outbounds": ["secret-hidden-1"]
            },
            {
                "type": "vless",
                "tag": "secret-hidden-1",
                "remark": "secret-hidden-1",
                "__tachyon_hidden": true,
                "server": "198.51.100.41",
                "server_port": 443,
                "uuid": "33333333-3333-3333-3333-333333333331"
            },
            {
                "type": "urltest",
                "tag": "🌍 Auto",
                "outbounds": ["hidden-nl-1"]
            },
            {
                "type": "vless",
                "tag": "hidden-nl-1",
                "remark": "hidden-nl-1",
                "__tachyon_hidden": true,
                "server": "198.51.100.42",
                "server_port": 443,
                "uuid": "33333333-3333-3333-3333-333333333332"
            },
            {
                "type": "vless",
                "tag": "detour-hop",
                "server": "198.51.100.43",
                "server_port": 443,
                "uuid": "33333333-3333-3333-3333-333333333333"
            },
            {
                "type": "vless",
                "tag": "NL Exit",
                "server": "198.51.100.44",
                "server_port": 443,
                "uuid": "33333333-3333-3333-3333-333333333334",
                "detour": "detour-hop"
            }
        ])
        .to_string();
        let parsed_json_sub = normalize_singbox_json_outbounds(
            serde_json::from_str::<Vec<Value>>(&json_sub)
                .unwrap()
                .as_slice(),
        );
        let ut_src = OutboundSource {
            id: "sub_ut".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            include_urltest_groups: true,
            hide_detour_outbounds: true,
            subscription_filter_exclude_keywords: vec!["LTE".to_string()],
            cached_nodes: parsed_json_sub,
            ..Default::default()
        };
        let built_ut = build_source_outbounds(&ut_src);
        let built_tags: Vec<&str> = built_ut.iter().map(|(t, _, _)| t.as_str()).collect();
        assert!(!built_tags.contains(&"LTE Group"));
        assert!(
            !built_tags.contains(&"secret-hidden-1"),
            "orphaned hidden child of excluded LTE urltest group must be pruned: {built_tags:?}"
        );
        assert!(built_tags.contains(&"🌍 Auto"));
        assert!(built_tags.contains(&"hidden-nl-1"));
        assert!(built_tags.contains(&"NL Exit"));
        assert!(
            built_tags.contains(&"detour-hop"),
            "hidden detour target referenced by surviving node must be preserved"
        );

        // 4) Section-level `subscription_filter_include_keywords` / `exclude_keywords` applies even when
        // `section_filter_mode = "disabled"`, and leaves non-subscription manual sources untouched.
        let mut sec_store = RouterStoreData::default();
        sec_store.outbound_sources.clear();
        sec_store.sections.clear();
        sec_store.outbound_sources.push(OutboundSource {
            id: "sub_s".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            cached_nodes: vec![
                make_test_vless_node(
                    "DE Berlin",
                    "198.51.100.51",
                    443,
                    "44444444-4444-4444-4444-444444444441",
                ),
                make_test_vless_node(
                    "NL Tokyo",
                    "198.51.100.52",
                    443,
                    "44444444-4444-4444-4444-444444444442",
                ),
            ],
            ..Default::default()
        });
        sec_store.outbound_sources.push(OutboundSource {
            id: "manual_s".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            cached_nodes: vec![make_test_vless_node(
                "Manual Direct",
                "198.51.100.53",
                443,
                "44444444-4444-4444-4444-444444444443",
            )],
            ..Default::default()
        });
        sec_store.sections.push(RoutingSection {
            id: "SEC_KW".to_string(),
            enabled: true,
            label: "SEC_KW".to_string(),
            action: "proxy".to_string(),
            connection_type: "vless".to_string(),
            section_filter_mode: "disabled".to_string(),
            outbound_source_refs: vec!["sub_s".to_string(), "manual_s".to_string()],
            subscription_filter_include_keywords: vec!["Berlin".to_string()],
            user_domains: vec!["example.net".to_string()],
            ..Default::default()
        });
        let sec_cfg = compile_core_config_with_wan6(&sec_store, false).expect("compile section kw");
        let sel_sec = sec_cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "sel-SEC_KW")
            .expect("sel-SEC_KW")["outbounds"]
            .as_array()
            .unwrap();
        assert!(sel_sec.iter().any(|t| t == "DE Berlin"));
        assert!(sel_sec.iter().any(|t| t == "Manual Direct"));
        assert!(!sel_sec.iter().any(|t| t == "NL Tokyo"));
    }

    #[test]
    fn test_l3_tunnel_and_interface_resolve_targets_via_dns_remote_issue_479() {
        let mut store = RouterStoreData::default();
        store.sections.clear();
        store.conditions.clear();
        store.outbound_groups.clear();
        store.balancers.clear();
        store.settings.dns_type = "doh".to_string();
        store.settings.dns_servers = vec!["https://dns.google/dns-query".to_string()];
        store.settings.bootstrap_dns_servers = vec!["77.88.8.8".to_string()];
        store.outbound_sources = vec![
            OutboundSource {
                id: "src_iface".to_string(),
                enabled: true,
                source_type: "interface".to_string(),
                interface_name: "awg0".to_string(),
                ..Default::default()
            },
            OutboundSource {
                id: "src_awg".to_string(),
                enabled: true,
                source_type: "amnezia_config".to_string(),
                cached_nodes: vec![ParsedProxyNode {
                    tag: "awgconf-src_awg".to_string(),
                    protocol: "wireguard".to_string(),
                    server: "awg.example.org".to_string(),
                    server_port: 51820,
                    outbound_json: json!({
                        "type": "wireguard",
                        "tag": "awgconf-src_awg",
                        "server": "awg.example.org",
                        "server_port": 51820,
                        "private_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
                        "peer_public_key": "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=",
                        "local_address": ["10.8.2.2/32"],
                        "persistent_keepalive_interval": 25
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            },
            OutboundSource {
                id: "src_vless".to_string(),
                enabled: true,
                source_type: "proxy_links".to_string(),
                proxy_links: vec![
                    "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#VLESS_Node".to_string(),
                ],
                cached_nodes: vec![
                    make_test_vless_node("VLESS_Node", "vpn.example.org", 443, "11111111-1111-4111-8111-111111111111"),
                ],
                ..Default::default()
            },
        ];
        store.sections = vec![
            RoutingSection {
                id: "SecIface".to_string(),
                enabled: true,
                label: "Interface AWG".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_iface".to_string()],
                user_domains: vec!["youtube.com".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "SecAwg".to_string(),
                enabled: true,
                label: "Built-in AWG".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_awg".to_string()],
                user_domains: vec!["tunnel.example".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "SecVless".to_string(),
                enabled: true,
                label: "VLESS".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_vless".to_string()],
                user_domains: vec!["vless.example".to_string()],
                ..Default::default()
            },
        ];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile issue 479");
        assert_eq!(cfg["route"]["default_domain_resolver"], "dns-remote");

        let outbounds = cfg["outbounds"].as_array().unwrap();
        let direct_out = outbounds
            .iter()
            .find(|o| o["tag"] == "direct")
            .expect("direct outbound");
        assert!(direct_out.get("domain_resolver").is_none());

        let iface_out = outbounds
            .iter()
            .find(|o| o.get("bind_interface").and_then(Value::as_str) == Some("awg0"))
            .expect("bind_interface awg0 outbound");
        assert!(
            iface_out.get("domain_resolver").is_none(),
            "interface direct outbound must inherit route.default_domain_resolver (dns-remote)"
        );

        let vless_out = outbounds
            .iter()
            .find(|o| o["tag"] == "VLESS_Node")
            .expect("vless outbound");
        assert_eq!(vless_out["domain_resolver"], "dns-bootstrap");

        let endpoints = cfg["endpoints"].as_array().unwrap();
        let wg_ep = endpoints
            .iter()
            .find(|ep| ep["type"] == "wireguard")
            .expect("wireguard endpoint");
        assert_eq!(wg_ep["domain_resolver"], "dns-bootstrap");
    }

    #[test]
    fn test_bypass_section_routed_dns_doh_emits_server_rule_and_source_dns_inbound() {
        let mut store = RouterStoreData::default();
        store.settings.fakeip_enabled = true;
        store.settings.dns_rewrite_ttl = 0;
        store.sections = vec![RoutingSection {
            id: "bypass_lan".to_string(),
            enabled: true,
            label: "Bypass LAN".to_string(),
            action: "bypass".to_string(),
            connection_type: "bypass".to_string(),
            source_ip_cidr: vec!["192.168.1.50".to_string()],
            routed_dns_enabled: true,
            routed_dns_type: "doh".to_string(),
            routed_dns_servers: vec!["https://dns.google/dns-query".to_string()],
            ..Default::default()
        }];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile bypass routed dns");
        let dns_servers = cfg["dns"]["servers"].as_array().unwrap();
        let routed_srv = dns_servers
            .iter()
            .find(|s| s["tag"] == "dns-routed-bypass_lan")
            .expect("dns-routed-bypass_lan server");
        assert_eq!(routed_srv["type"], "https");
        assert_eq!(routed_srv["server"], "dns.google");
        assert_eq!(routed_srv["server_port"], 443);
        assert_eq!(routed_srv["path"], "/dns-query");
        assert_eq!(routed_srv["detour"], "direct");
        assert_eq!(routed_srv["domain_resolver"], "dns-bootstrap");
        assert_eq!(routed_srv["tls"]["enabled"], true);
        assert_eq!(routed_srv["tls"]["server_name"], "dns.google");

        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        assert_eq!(dns_rules[0]["server"], "dnsmasq-server");
        assert_eq!(dns_rules[0]["inbound"], json!(["source-dns-in"]));

        let idx_routed = dns_rules
            .iter()
            .position(|r| {
                r["action"] == "route"
                    && r["server"] == "dns-routed-bypass_lan"
                    && r["source_ip_cidr"] == json!(["192.168.1.50/32"])
            })
            .expect("dns rule for dns-routed-bypass_lan with dns_rewrite_ttl=0");
        let idx_fakeip = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-fakeip")
            .expect("dns-fakeip rule");
        assert!(idx_routed < idx_fakeip);

        let inbounds = cfg["inbounds"].as_array().unwrap();
        let source_in = inbounds
            .iter()
            .find(|i| i["tag"] == "source-dns-in")
            .expect("source-dns-in inbound");
        assert_eq!(source_in["type"], "direct");
        assert_eq!(source_in["listen"], "0.0.0.0");
        assert_eq!(source_in["listen_port"], 1603);

        let route_rules = cfg["route"]["rules"].as_array().unwrap();
        assert!(route_rules.iter().any(|r| {
            r["action"] == "hijack-dns" && r["inbound"] == json!(["dns-in", "source-dns-in"])
        }));
        assert!(route_rules.iter().any(|r| {
            r["outbound"] == "direct" && r["source_ip_cidr"] == json!(["192.168.1.50/32"])
        }));

        // Dual-stack IPv6 + fully_routed_ips must listen on `::` and include IPv4-mapped CIDR.
        let mut store_v6 = RouterStoreData::default();
        store_v6.settings.ipv6_mode = "dual_stack".to_string();
        store_v6.settings.fakeip_enabled = true;
        store_v6.sections = vec![RoutingSection {
            id: "bypass_full_dev".to_string(),
            enabled: true,
            label: "Bypass Full Device".to_string(),
            action: "bypass".to_string(),
            connection_type: "bypass".to_string(),
            fully_routed_ips: vec!["192.168.1.60".to_string()],
            routed_dns_enabled: true,
            routed_dns_type: "doh".to_string(),
            routed_dns_servers: vec!["https://dns.google/dns-query".to_string()],
            ..Default::default()
        }];

        let cfg_v6 = compile_core_config_with_wan6(&store_v6, true).expect("compile dual-stack");
        let source_in_v6 = cfg_v6["inbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["tag"] == "source-dns-in")
            .expect("source-dns-in v6");
        assert_eq!(source_in_v6["listen"], "::");
        assert_eq!(source_in_v6["listen_port"], 1603);
        let v6_rule = cfg_v6["dns"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["server"] == "dns-routed-bypass_full_dev")
            .expect("dns-routed rule for fully_routed_ips");
        assert_eq!(
            v6_rule["source_ip_cidr"],
            json!(["192.168.1.60/32", "::ffff:192.168.1.60/128"])
        );
    }

    #[test]
    fn test_proxy_desync_and_ip_only_routed_dns_and_custom_dns_type() {
        let mut store = RouterStoreData::default();
        store.settings.fakeip_enabled = true;
        store.outbound_sources = vec![OutboundSource {
            id: "src_vless".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#ProxyNode".to_string(),
            ],
            cached_nodes: vec![
                make_test_vless_node("ProxyNode", "vpn.example.org", 443, "11111111-1111-4111-8111-111111111111"),
            ],
            ..Default::default()
        }];
        store.sections = vec![
            RoutingSection {
                id: "proxy_sec".to_string(),
                enabled: true,
                label: "Proxy DoH".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_vless".to_string()],
                user_domains: vec!["proxy.example".to_string()],
                routed_dns_enabled: true,
                routed_dns_type: "doh".to_string(),
                routed_dns_servers: vec![
                    "https://dns.google/dns-query".to_string(),
                    "https://1.1.1.1/dns-query".to_string(),
                ],
                ..Default::default()
            },
            RoutingSection {
                id: "desync_sec".to_string(),
                enabled: true,
                label: "Desync DoH".to_string(),
                action: "desync".to_string(),
                connection_type: "desync".to_string(),
                user_domains: vec!["desync.example".to_string()],
                routed_dns_enabled: true,
                routed_dns_type: "doh".to_string(),
                routed_dns_servers: vec!["https://dns.google/dns-query".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "ip_only_bypass".to_string(),
                enabled: true,
                label: "IP-only Bypass".to_string(),
                action: "bypass".to_string(),
                connection_type: "bypass".to_string(),
                user_subnets: vec!["203.0.113.0/24".to_string()],
                routed_dns_enabled: true,
                routed_dns_type: "doh".to_string(),
                routed_dns_servers: vec!["https://dns.google/dns-query".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "dns_udp_sec".to_string(),
                enabled: true,
                label: "Custom UDP DNS".to_string(),
                action: "dns".to_string(),
                connection_type: "dns".to_string(),
                dns_type: "udp".to_string(),
                routed_dns_type: "doh".to_string(),
                dns_servers: vec!["9.9.9.9".to_string()],
                user_domains: vec!["udp.example".to_string()],
                ..Default::default()
            },
        ];

        let cfg =
            compile_core_config_with_wan6(&store, false).expect("compile routed dns variants");
        let dns_servers = cfg["dns"]["servers"].as_array().unwrap();

        let p1 = dns_servers
            .iter()
            .find(|s| s["tag"] == "dns-routed-proxy_sec-1")
            .expect("proxy routed leaf 1");
        assert_eq!(p1["detour"], "ProxyNode");
        assert_eq!(p1["type"], "https");

        let p2 = dns_servers
            .iter()
            .find(|s| s["tag"] == "dns-routed-proxy_sec-2")
            .expect("proxy routed leaf 2");
        assert_eq!(p2["detour"], "ProxyNode");

        let pgroup = dns_servers
            .iter()
            .find(|s| s["tag"] == "dns-routed-proxy_sec")
            .expect("proxy routed group");
        assert_eq!(pgroup["type"], "group");
        assert_eq!(
            pgroup["servers"],
            json!(["dns-routed-proxy_sec-1", "dns-routed-proxy_sec-2"])
        );

        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        let idx_proxy = dns_rules
            .iter()
            .position(|r| {
                r["server"] == "dns-routed-proxy_sec"
                    && r["domain_suffix"] == json!(["proxy.example"])
            })
            .expect("proxy domain routed dns rule");
        let idx_fakeip = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-fakeip")
            .expect("dns-fakeip rule");
        assert!(idx_proxy < idx_fakeip);

        // Desync resolve rule must use section's routed DNS tag.
        let route_rules = cfg["route"]["rules"].as_array().unwrap();
        assert!(route_rules.iter().any(|r| {
            r["action"] == "resolve"
                && r["server"] == "dns-routed-desync_sec"
                && r["domain_suffix"] == json!(["desync.example"])
        }));

        // IP-only bypass section must not synthesize a global catch-all DNS rule.
        assert!(
            !dns_rules
                .iter()
                .any(|r| r["server"] == "dns-routed-ip_only_bypass"),
            "IP-only section without match_all must not emit a catch-all DNS rule"
        );

        // Custom DNS section with dns_type=udp must not be overridden by stale routed_dns_type=doh.
        let udp_srv = dns_servers
            .iter()
            .find(|s| s["tag"] == "dns-sec-dns_udp_sec")
            .expect("custom udp dns server");
        assert_eq!(udp_srv["type"], "udp");
        assert_eq!(udp_srv["server"], "9.9.9.9");
    }

    #[test]
    fn test_routed_dns_use_global_desync_inherits_global_dns_issue_486() {
        let mut store = RouterStoreData::default();
        store.settings.fakeip_enabled = true;
        store.settings.dns_type = "doh".to_string();
        store.settings.dns_servers = vec![
            "https://1.1.1.1/dns-query".to_string(),
            "https://dns.google/dns-query".to_string(),
        ];
        store.settings.dns_fallback_servers = vec![
            "8.8.4.4".to_string(),
            "https://dns.quad9.net/dns-query".to_string(),
        ];
        store.settings.bootstrap_dns_servers = vec!["77.88.8.8".to_string()];
        store.settings.dns_detour_enabled = true;
        store.settings.dns_detour_section = "vpn_sec".to_string();

        store.outbound_sources = vec![OutboundSource {
            id: "src_vpn".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#VpnNode".to_string(),
            ],
            cached_nodes: vec![
                make_test_vless_node("VpnNode", "vpn.example.org", 443, "11111111-1111-4111-8111-111111111111"),
            ],
            ..Default::default()
        }];
        store.sections = vec![
            RoutingSection {
                id: "desync_global".to_string(),
                enabled: true,
                label: "YouTube Desync".to_string(),
                action: "desync".to_string(),
                connection_type: "desync".to_string(),
                user_domains: vec!["youtube.com".to_string()],
                routed_dns_enabled: true,
                routed_dns_use_global: true,
                ..Default::default()
            },
            RoutingSection {
                id: "vpn_sec".to_string(),
                enabled: true,
                label: "VPN".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_vpn".to_string()],
                user_domains: vec!["blocked.example".to_string()],
                ..Default::default()
            },
        ];

        let cfg =
            compile_core_config_with_wan6(&store, false).expect("compile global routed desync");
        let srvs = cfg["dns"]["servers"].as_array().unwrap();
        let grp = srvs
            .iter()
            .find(|s| s["tag"] == "dns-routed-desync_global")
            .expect("inherited routed dns group");
        assert_eq!(grp["type"], "group");
        let members = grp["servers"].as_array().unwrap();
        assert_eq!(members.len(), 3);
        for mtag in members {
            let entry = srvs.iter().find(|s| s["tag"] == *mtag).unwrap();
            assert_eq!(entry["type"], "https");
            assert_ne!(
                entry["detour"], "VpnNode",
                "desync global routed DNS must stay on desync outbound, not VPN detour"
            );
        }
        assert!(cfg["route"]["rules"].as_array().unwrap().iter().any(|r| {
            r["action"] == "resolve"
                && r["server"] == "dns-routed-desync_global"
                && r["domain_suffix"] == json!(["youtube.com"])
        }));
    }

    #[test]
    fn test_desync_custom_preset_never_emits_unknown_custom_preset_issue_488() {
        let tcp_src = OutboundSource {
            id: "desync_tcp_custom".to_string(),
            enabled: true,
            source_type: "desync".to_string(),
            desync_preset: "custom".to_string(),
            desync_mode: String::new(),
            desync_fake_sni: "yandex.ru".to_string(),
            ..Default::default()
        };
        let tcp_out = &build_source_outbounds(&tcp_src)[0].1;
        assert!(
            tcp_out.get("preset").is_none(),
            "must never emit preset=custom"
        );
        assert_eq!(tcp_out["mode"], "fake_split");

        let udp_src = OutboundSource {
            id: "desync_udp_custom".to_string(),
            enabled: true,
            source_type: "desync".to_string(),
            desync_preset: "custom".to_string(),
            desync_mode: String::new(),
            desync_quic_fake: true,
            desync_udp_repeats: 5,
            desync_udp_out_range: "1-2".to_string(),
            ..Default::default()
        };
        let udp_out = &build_source_outbounds(&udp_src)[0].1;
        assert!(
            udp_out.get("preset").is_none(),
            "must never emit preset=custom"
        );
        assert_eq!(udp_out["mode"], "none");
        assert!(udp_out.get("fake_sni").is_none());
        assert_eq!(udp_out["udp_fake"], true);
        assert_eq!(udp_out["udp_repeats"], 5);
        assert_eq!(udp_out["udp_out_range"], "1-2");
    }

    #[test]
    fn test_desync_gt1_to_gt4_presets_emit_valid_stun_udp_config_issue_488() {
        let cases = [
            ("gt1", 1u64, "1-2"),
            ("gt2", 5u64, "1-2"),
            ("gt3", 5u64, "1-3"),
            ("gt4", 10u64, "1-4"),
        ];
        assert_eq!(CS2_STUN_UDP_FAKE_PAYLOAD.len(), 202);
        for (preset, expected_repeats, expected_range) in cases {
            let src = OutboundSource {
                id: format!("cs2_{preset}"),
                enabled: true,
                source_type: "desync".to_string(),
                desync_preset: preset.to_string(),
                ..Default::default()
            };
            let out = &build_source_outbounds(&src)[0].1;
            assert!(
                out.get("preset").is_none(),
                "{preset} must use mode, not preset"
            );
            assert_eq!(out["mode"], "none");
            assert_eq!(out["udp_fake"], true);
            assert_eq!(out["udp_repeats"], expected_repeats);
            assert_eq!(out["udp_out_range"], expected_range);
            assert_eq!(out["udp_fake_payload"], CS2_STUN_UDP_FAKE_PAYLOAD);
            assert_eq!(out["udp_keep_socket"], true);
            assert!(out.get("fake_sni").is_none());
            assert!(out.get("split_pos").is_none());
        }

        let overridden = OutboundSource {
            id: "cs2_custom_gt".to_string(),
            enabled: true,
            source_type: "desync".to_string(),
            desync_preset: "gt2".to_string(),
            desync_udp_repeats: 7,
            desync_udp_out_range: "1-5".to_string(),
            desync_udp_keep_socket: "0".to_string(),
            ..Default::default()
        };
        let out_ov = &build_source_outbounds(&overridden)[0].1;
        assert_eq!(out_ov["udp_repeats"], 7);
        assert_eq!(out_ov["udp_out_range"], "1-5");
        assert_eq!(out_ov["udp_keep_socket"], false);
    }

    #[test]
    fn test_dns_section_disable_fakeip_empty_servers_routes_to_dns_remote() {
        let mut store = RouterStoreData::default();
        store.settings.fakeip_enabled = true;
        store.settings.ipv6_mode = "off".to_string();
        store.sections = vec![RoutingSection {
            id: "sec_dns_nofake".to_string(),
            enabled: true,
            label: "DNS Real IP".to_string(),
            action: "dns".to_string(),
            connection_type: "dns".to_string(),
            disable_fakeip: true,
            dns_use_wan: false,
            dns_servers: vec![],
            domains: vec!["example.ru".to_string()],
            ..Default::default()
        }];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile dns disable_fakeip");
        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        let idx_dns = dns_rules
            .iter()
            .position(|r| {
                r["action"] == "route"
                    && r["server"] == "dns-remote"
                    && r["domain_suffix"] == json!(["example.ru"])
            })
            .expect("DNS section without explicit servers must route to dns-remote");
        let idx_fakeip = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-fakeip")
            .expect("dns-fakeip rule");
        assert!(idx_dns < idx_fakeip);
    }

    #[test]
    fn test_dns_section_domain_ip_lists_local_lst_routes_before_fakeip() {
        let tmp_dir =
            std::env::temp_dir().join(format!("tachyon_dns_list_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let lst_path = tmp_dir.join("realip.lst");
        std::fs::write(&lst_path, "realip.example\n203.0.113.0/24\n").unwrap();

        let mut store = RouterStoreData::default();
        store.settings.fakeip_enabled = true;
        store.settings.ipv6_mode = "off".to_string();
        store.settings.rulesets_dir = tmp_dir.to_string_lossy().into_owned();
        store.sections = vec![RoutingSection {
            id: "sec_dns_list".to_string(),
            enabled: true,
            label: "DNS List".to_string(),
            action: "dns".to_string(),
            connection_type: "dns".to_string(),
            disable_fakeip: true,
            dns_servers: vec!["77.88.8.8".to_string()],
            domain_ip_lists: vec![lst_path.to_string_lossy().into_owned()],
            ..Default::default()
        }];

        let cfg =
            compile_core_config_with_wan6(&store, false).expect("compile dns domain_ip_lists");
        let expected_tag = custom_ruleset_tag("local", &lst_path.to_string_lossy());
        let rule_sets = cfg["route"]["rule_set"].as_array().unwrap();
        assert!(
            rule_sets
                .iter()
                .any(|rs| rs["tag"] == expected_tag && rs["type"] == "local")
        );

        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        let idx_list = dns_rules
            .iter()
            .position(|r| {
                matches!(r["action"].as_str(), Some("route" | "evaluate"))
                    && r["server"] == "dns-sec-sec_dns_list"
                    && r["rule_set"] == json!([expected_tag])
            })
            .expect("DNS rule referencing compiled domain_ip_lists rule_set");
        let idx_guard_respond = dns_rules
            .iter()
            .position(|r| {
                r["action"] == "respond"
                    && r["match_response"] == json!(true)
                    && r["rule_set"] == json!([expected_tag])
            })
            .expect("match_response respond rule for guarded plain DNS");
        let idx_fakeip = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-fakeip")
            .expect("dns-fakeip rule");
        assert!(idx_list < idx_guard_respond);
        assert!(idx_guard_respond < idx_fakeip);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_bypass_section_routes_dns_to_dns_remote_before_fakeip() {
        let mut store = RouterStoreData::default();
        store.settings.fakeip_enabled = true;
        store.settings.ipv6_mode = "off".to_string();
        store.sections = vec![RoutingSection {
            id: "bypass_banks".to_string(),
            enabled: true,
            label: "Bypass Banks".to_string(),
            action: "bypass".to_string(),
            connection_type: "bypass".to_string(),
            domains: vec!["bank.ru".to_string()],
            ..Default::default()
        }];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile bypass real-ip dns");
        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        let idx_bypass = dns_rules
            .iter()
            .position(|r| {
                r["action"] == "route"
                    && r["server"] == "dns-remote"
                    && r["domain_suffix"] == json!(["bank.ru"])
            })
            .expect("bypass section must route its domains to real DNS");
        let idx_fakeip = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-fakeip")
            .expect("dns-fakeip rule");
        assert!(idx_bypass < idx_fakeip);
    }

    #[test]
    fn test_proxy_section_disable_fakeip_routes_domains_to_dns_remote_before_fakeip() {
        let mut store = RouterStoreData::default();
        store.settings.fakeip_enabled = true;
        store.settings.ipv6_mode = "off".to_string();
        store.outbound_sources = vec![OutboundSource {
            id: "src_p".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#ProxyNode".to_string(),
            ],
            cached_nodes: vec![
                make_test_vless_node("ProxyNode", "vpn.example.org", 443, "11111111-1111-4111-8111-111111111111"),
            ],
            ..Default::default()
        }];
        store.sections = vec![RoutingSection {
            id: "proxy_real".to_string(),
            enabled: true,
            label: "Proxy Real IP".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            disable_fakeip: true,
            outbound_source_refs: vec!["src_p".to_string()],
            domains: vec!["realip.example".to_string()],
            ..Default::default()
        }];

        let cfg =
            compile_core_config_with_wan6(&store, false).expect("compile proxy disable_fakeip");
        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        let idx_real = dns_rules
            .iter()
            .position(|r| {
                r["action"] == "route"
                    && r["server"] == "dns-remote"
                    && r["domain_suffix"] == json!(["realip.example"])
            })
            .expect("proxy section with disable_fakeip must bypass dns-fakeip");
        let idx_fakeip = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-fakeip")
            .expect("dns-fakeip rule");
        assert!(idx_real < idx_fakeip);
    }

    #[test]
    fn test_dns_section_domains_get_direct_route_before_proxy_geoblock() {
        // Regression: DNS sections only override DNS resolver; they did not emit routing rules,
        // so a domain in a DNS section could still be captured by a catch-all proxy section's
        // IP-based geo-block rule-set and tunnelled through the proxy.
        // Expected: the DNS section emits a domain-only `direct` route rule that fires before
        // any catch-all proxy rule.
        let mut store = RouterStoreData::default();
        store.settings.fakeip_enabled = false;
        store.settings.ipv6_mode = "off".to_string();
        store.outbound_sources = vec![OutboundSource {
            id: "src_vpn".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#VPN"
                    .to_string(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "VPN",
                "vpn.example.org",
                443,
                "11111111-1111-4111-8111-111111111111",
            )],
            ..Default::default()
        }];
        store.sections = vec![
            RoutingSection {
                id: "sec_dns_rudns".to_string(),
                enabled: true,
                label: "RuDNS".to_string(),
                action: "dns".to_string(),
                connection_type: "dns".to_string(),
                dns_servers: vec!["77.88.8.8".to_string()],
                user_domains: vec!["vkuserphoto.ru".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_vpn".to_string(),
                enabled: true,
                label: "VPN".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_vpn".to_string()],
                match_all: true,
                ..Default::default()
            },
        ];

        let cfg = compile_core_config_with_wan6(&store, false)
            .expect("compile dns section with catch-all proxy");
        let route_rules = cfg["route"]["rules"].as_array().unwrap();

        // Find the direct rule that the DNS section must have emitted.
        let idx_direct = route_rules
            .iter()
            .position(|r| {
                r["outbound"] == "direct"
                    && (r["domain_suffix"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|d| d == "vkuserphoto.ru"))
                        || r["domain"]
                            .as_array()
                            .is_some_and(|a| a.iter().any(|d| d == "vkuserphoto.ru")))
            })
            .expect("DNS section must emit a direct route rule for its user_domains");

        // The VPN catch-all rule must come AFTER the direct DNS-section rule.
        // The catch-all may be a selector (sel-*) or a direct outbound tag depending on the
        // number of proxy candidates; find the first non-direct, non-block rule with no domain/IP
        // matchers (i.e. a pure outbound catch-all rule).
        let idx_vpn_catchall = route_rules
            .iter()
            .position(|r| {
                let outbound = r["outbound"].as_str().unwrap_or("");
                !outbound.is_empty()
                    && outbound != "direct"
                    && outbound != "block"
                    && r.as_object().is_some_and(|o| {
                        !o.contains_key("domain")
                            && !o.contains_key("domain_suffix")
                            && !o.contains_key("ip_cidr")
                            && !o.contains_key("rule_set")
                            && !o.contains_key("inbound")
                    })
            })
            .expect("VPN catch-all outbound rule must exist");

        assert!(
            idx_direct < idx_vpn_catchall,
            "DNS section direct rule (idx {idx_direct}) must precede VPN catch-all (idx {idx_vpn_catchall})"
        );
    }

    #[test]
    fn test_amnezia_config_deduplicates_duplicate_conf_text_and_configs() {
        let ini = "\
[Interface]
PrivateKey = cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ=
Address = 10.8.0.2/32
Jc = 4
Jmin = 40
Jmax = 70

[Peer]
PublicKey = QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI=
Endpoint = 198.51.100.10:51820
PersistentKeepalive = 25
";
        let dup_node = ParsedProxyNode {
            tag: "awgconf-src_rtest".to_string(),
            protocol: "wireguard".to_string(),
            server: "198.51.100.10".to_string(),
            server_port: 51820,
            outbound_json: json!({
                "type": "wireguard",
                "tag": "awgconf-src_rtest",
                "server": "198.51.100.10",
                "server_port": 51820,
                "private_key": "cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ=",
                "peer_public_key": "QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI=",
                "local_address": ["10.8.0.2/32"],
                "jc": 4,
                "jmin": 40,
                "jmax": 70,
                "persistent_keepalive_interval": 25
            }),
            ..Default::default()
        };
        let src = OutboundSource {
            id: "src_rtest".to_string(),
            enabled: true,
            name: "rtest".to_string(),
            source_type: "amnezia_config".to_string(),
            amnezia_configs: vec![ini.to_string()],
            amnezia_conf_text: ini.to_string(),
            cached_nodes: vec![dup_node.clone(), dup_node],
            ..Default::default()
        };
        let outs = build_source_outbounds(&src);
        assert_eq!(
            outs.len(),
            1,
            "duplicate AWG endpoint must be suppressed: {outs:?}"
        );
        assert_eq!(outs[0].0, "awgconf-src_rtest");
        assert!(!outs.iter().any(|(tag, _, _)| tag == "awgconf-src_rtest-1"));
    }

    #[test]
    fn test_hide_urltest_group_outbounds_false_exposes_json_hidden_members() {
        let parsed = normalize_singbox_json_outbounds(&[
            json!({
                "type": "urltest",
                "tag": "Group-A",
                "remark": "Group-A",
                "outbounds": ["node-a"]
            }),
            json!({
                "type": "vless",
                "tag": "node-a",
                "__tachyon_hidden": true,
                "server": "a.example",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "tls": { "enabled": true, "server_name": "a.example" }
            }),
        ]);
        let mut src = OutboundSource {
            id: "src_vis".into(),
            enabled: true,
            source_type: "subscription".into(),
            include_urltest_groups: true,
            hide_urltest_group_outbounds: true,
            cached_nodes: parsed,
            ..Default::default()
        };
        let outs_hidden = build_source_outbounds(&src);
        assert!(
            outs_hidden
                .iter()
                .any(|(_, ob, vis)| !*vis && ob["server"] == "a.example"),
            "with hide_urltest_group_outbounds=true, json:hidden member must be hidden: {outs_hidden:?}"
        );

        src.hide_urltest_group_outbounds = false;
        let outs_shown = build_source_outbounds(&src);
        assert!(
            outs_shown
                .iter()
                .any(|(_, ob, vis)| *vis && ob["server"] == "a.example"),
            "with hide_urltest_group_outbounds=false, json:hidden member must be visible in selector: {outs_shown:?}"
        );
    }

    #[test]
    fn test_happ_xray_array_auto_balancer_plus_standalone_sni_less_reality() {
        let mk_vless = |tag: &str, addr: &str, uuid: &str, hidden: bool| {
            let mut ob = json!({
                "type": "vless",
                "tag": tag,
                "server": addr,
                "server_port": 43000,
                "uuid": uuid,
                "flow": "xtls-rprx-vision",
                "tls": {
                    "enabled": true,
                    "utls": { "enabled": true, "fingerprint": "chrome" },
                    "reality": {
                        "enabled": true,
                        "public_key": "WkVMCMtQFO4NVyOLay3Pq_ovbayBqJuK7Nx5cxWT8C8",
                        "short_id": "01020304"
                    }
                }
            });
            if hidden && let Some(m) = ob.as_object_mut() {
                m.insert("__tachyon_hidden".to_string(), json!(true));
            }
            ob
        };
        let nodes = normalize_singbox_json_outbounds(&[
            json!({
                "type": "urltest",
                "tag": "Auto-Best",
                "remark": "Auto-Best",
                "outbounds": ["cfg-1", "cfg-2"]
            }),
            mk_vless(
                "cfg-1",
                "198.51.100.10",
                "11111111-1111-4111-8111-111111111111",
                true,
            ),
            mk_vless(
                "cfg-2",
                "198.51.100.11",
                "22222222-2222-4222-8222-222222222222",
                true,
            ),
            mk_vless(
                "Node-A",
                "198.51.100.10",
                "11111111-1111-4111-8111-111111111111",
                false,
            ),
            mk_vless(
                "Node-B",
                "198.51.100.11",
                "22222222-2222-4222-8222-222222222222",
                false,
            ),
        ]);
        for include_urltest in [false, true] {
            let store = RouterStoreData {
                outbound_sources: vec![OutboundSource {
                    id: "sub_test".to_string(),
                    enabled: true,
                    name: "sub_test".to_string(),
                    source_type: "subscription".to_string(),
                    include_urltest_groups: include_urltest,
                    hide_urltest_group_outbounds: true,
                    cached_nodes: nodes.clone(),
                    ..Default::default()
                }],
                sections: vec![RoutingSection {
                    id: "MAIN".to_string(),
                    enabled: true,
                    label: "Main".to_string(),
                    action: "route".to_string(),
                    outbound_source_refs: vec!["sub_test".to_string()],
                    ..Default::default()
                }],
                ..Default::default()
            };
            let compiled = compile_core_config_with_wan6(&store, false)
                .expect("compile_core_config with Happ array succeeds");
            let obs = compiled["outbounds"].as_array().unwrap();
            let vless_obs: Vec<&Value> = obs.iter().filter(|o| o["type"] == "vless").collect();
            assert!(!vless_obs.is_empty());
            for ob in vless_obs {
                assert!(
                    ob["tls"].get("server_name").is_none(),
                    "unexpected sni: {ob}"
                );
                assert_eq!(ob["tls"]["reality"]["enabled"], true);
            }
            if include_urltest {
                assert!(obs.iter().any(|o| o["type"] == "urltest"));
            }
        }
    }

    #[test]
    fn test_sanitize_invalid_reality_outbound_keeps_section_and_valid_node() {
        let valid_vless = "vless://11111111-1111-4111-8111-111111111111@198.51.100.10:443?security=reality&sni=www.microsoft.com&pbk=WkVMCMtQFO4NVyOLay3Pq_ovbayBqJuK7Nx5cxWT8C8&sid=01020304&type=tcp#GoodReality";
        let broken_vless = "vless://22222222-2222-4222-8222-222222222222@198.51.100.11:443?security=reality&sni=www.microsoft.com&pbk=SHORT_BAD_KEY&sid=01020304&type=tcp#BadReality";

        assert!(is_valid_reality_public_key(
            "WkVMCMtQFO4NVyOLay3Pq_ovbayBqJuK7Nx5cxWT8C8"
        ));
        assert!(!is_valid_reality_public_key("SHORT_BAD_KEY"));
        assert!(!is_valid_reality_public_key(""));

        let n_good = ParsedProxyNode {
            tag: "GoodReality".to_string(),
            protocol: "vless".to_string(),
            server: "198.51.100.10".to_string(),
            server_port: 443,
            raw_uri: valid_vless.to_string(),
            outbound_json: json!({
                "type": "vless",
                "tag": "GoodReality",
                "server": "198.51.100.10",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "tls": {
                    "enabled": true,
                    "server_name": "www.microsoft.com",
                    "reality": {
                        "enabled": true,
                        "public_key": "WkVMCMtQFO4NVyOLay3Pq_ovbayBqJuK7Nx5cxWT8C8",
                        "short_id": "01020304"
                    }
                }
            }),
            ..Default::default()
        };
        let n_bad = ParsedProxyNode {
            tag: "BadReality".to_string(),
            protocol: "vless".to_string(),
            server: "198.51.100.11".to_string(),
            server_port: 443,
            raw_uri: broken_vless.to_string(),
            outbound_json: json!({
                "type": "vless",
                "tag": "BadReality",
                "server": "198.51.100.11",
                "server_port": 443,
                "uuid": "22222222-2222-4222-8222-222222222222",
                "tls": {
                    "enabled": true,
                    "server_name": "www.microsoft.com",
                    "reality": {
                        "enabled": true,
                        "public_key": "SHORT_BAD_KEY",
                        "short_id": "01020304"
                    }
                }
            }),
            ..Default::default()
        };

        let mut store = RouterStoreData {
            outbound_sources: vec![OutboundSource {
                id: "sub_mix".to_string(),
                enabled: true,
                name: "MixedSub".to_string(),
                source_type: "subscription".to_string(),
                cached_nodes: vec![n_good, n_bad],
                ..Default::default()
            }],
            sections: vec![RoutingSection {
                id: "General".to_string(),
                enabled: true,
                label: "General".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["sub_mix".to_string()],
                user_domains: vec!["example.org".to_string()],
                ..Default::default()
            }],
            ..Default::default()
        };
        store.settings.ipv6_mode = "off".to_string();

        let cfg = compile_core_config_with_wan6(&store, false)
            .expect("compile succeeds skipping broken reality leaf");
        let obs = cfg["outbounds"].as_array().unwrap();
        assert!(
            obs.iter().any(|o| o["tag"] == "GoodReality"),
            "valid Reality node must remain"
        );
        assert!(
            !obs.iter().any(|o| o["tag"] == "BadReality"),
            "invalid Reality public_key leaf must be skipped"
        );
        let sel = obs
            .iter()
            .find(|o| o["tag"] == "sel-General")
            .expect("parent section selector must stay active");
        let members = sel["outbounds"].as_array().unwrap();
        assert_eq!(members, &vec![json!("GoodReality")]);
        assert!(
            cfg["route"]["rules"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["outbound"] == "sel-General"),
            "parent section routing rules must remain intact"
        );
    }

    #[test]
    fn test_split_dns_and_static_hosts_routed_to_dnsmasq_server() {
        let mut store = RouterStoreData::default();
        store.settings.hosts_enabled = true;
        store.settings.ipv6_mode = "off".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.static_hosts = vec![
            "192.168.1.100 myhome.example.net".to_string(),
            "||custom.lan^$dnsrewrite=192.168.1.101".to_string(),
        ];

        let cfg = compile_core_config_with_wan6(&store, false)
            .expect("compile core config with split dns");
        let dns_servers = cfg["dns"]["servers"].as_array().expect("dns servers");
        assert!(
            dns_servers.iter().any(|s| s["tag"] == "dnsmasq-server"),
            "dnsmasq-server must be present"
        );
        let dns_rules = cfg["dns"]["rules"].as_array().expect("dns rules");
        let rule_dnsmasq = dns_rules
            .iter()
            .find(|r| r["server"] == "dnsmasq-server")
            .expect("dnsmasq-server rule must exist");
        assert_eq!(rule_dnsmasq["type"], "logical");
        assert_eq!(rule_dnsmasq["mode"], "and");
        let sub_rules = rule_dnsmasq["rules"].as_array().expect("logical sub-rules");
        assert_eq!(
            sub_rules[0],
            json!({ "inbound": ["dns-in"], "invert": true })
        );
        let suffixes = sub_rules[1]["domain_suffix"]
            .as_array()
            .expect("domain_suffix array");
        assert!(suffixes.contains(&json!("lan")));
        assert!(suffixes.contains(&json!("myhome.example.net")));
        assert!(suffixes.contains(&json!("custom.lan")));
    }

    #[test]
    fn test_split_dns_guard_skips_dnsmasq_server_when_dont_touch_dhcp() {
        let mut store = RouterStoreData::default();
        store.settings.hosts_enabled = true;
        store.settings.ipv6_mode = "off".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.dont_touch_dhcp = true;
        store.settings.static_hosts = vec!["192.168.1.50 nas.lan".to_string()];

        let cfg = compile_core_config_with_wan6(&store, false)
            .expect("compile core config with dont_touch_dhcp=true");
        let dns_servers = cfg["dns"]["servers"].as_array().expect("dns servers");
        assert!(
            !dns_servers.iter().any(|s| s["tag"] == "dnsmasq-server"),
            "dont_touch_dhcp=true must not add dnsmasq-server 127.0.0.1:53"
        );
        assert!(
            dns_servers.iter().any(|s| s["tag"] == "dns-custom-hosts"),
            "static_hosts must still be served by built-in dns-custom-hosts"
        );
        assert!(
            dns_servers
                .iter()
                .any(|s| s["tag"] == "dns-local" && s["type"] == "local"),
            "local suffixes must resolve via built-in dns-local when FakeIP is enabled"
        );

        let dns_rules = cfg["dns"]["rules"].as_array().expect("dns rules");
        assert!(!dns_rules.iter().any(|r| r["server"] == "dnsmasq-server"));
        let idx_hosts = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-custom-hosts")
            .expect("dns-custom-hosts rule");
        let idx_local = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-local")
            .expect("dns-local rule");
        let idx_fakeip = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-fakeip")
            .expect("dns-fakeip rule");
        assert!(idx_hosts < idx_local && idx_local < idx_fakeip);
    }

    #[test]
    fn test_resolve_dns_inbound_bind_openwrt_and_entware_modes() {
        let mut settings = GlobalSettings::default();
        assert_eq!(
            resolve_dns_inbound_bind(crate::platform::PlatformKind::OpenWrt, &settings, true),
            ("127.0.0.42", 53)
        );
        settings.entware_dns_mode = "redirect".to_string();
        settings.entware_dns_port = 1053;
        assert_eq!(
            resolve_dns_inbound_bind(
                crate::platform::PlatformKind::KeeneticEntware,
                &settings,
                true
            ),
            ("0.0.0.0", 1053)
        );
        settings.keenetic_policy_mode = "selected".into();
        let keenetic = crate::platform::PlatformKind::KeeneticEntware;
        assert_eq!(
            resolve_dns_inbound_bind(keenetic, &settings, true),
            ("::", 1053)
        );
        assert_eq!(
            resolve_dns_inbound_bind(keenetic, &settings, false),
            ("0.0.0.0", 1053)
        );
        settings.entware_dns_port = 5353;
        assert_eq!(
            resolve_dns_inbound_bind(
                crate::platform::PlatformKind::MerlinEntware,
                &settings,
                true
            ),
            ("0.0.0.0", 5353)
        );
        settings.entware_dns_mode = "override".to_string();
        assert_eq!(
            resolve_dns_inbound_bind(
                crate::platform::PlatformKind::KeeneticEntware,
                &settings,
                true
            ),
            ("0.0.0.0", 53)
        );
    }

    fn make_bypass_before_match_all_store(fakeip_enabled: bool) -> RouterStoreData {
        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "off".to_string();
        store.settings.fakeip_enabled = fakeip_enabled;
        store.outbound_sources = vec![OutboundSource {
            id: "src_proxy".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#ProxyNode"
                    .to_string(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "ProxyNode",
                "vpn.example.org",
                443,
                "11111111-1111-4111-8111-111111111111",
            )],
            ..Default::default()
        }];
        store
    }

    #[test]
    fn test_bypass_section_before_match_all_proxy_domains_and_stale_outbound_refs() {
        // Reproduces user bug: a section switched to action=bypass (with stale connection_type=proxy
        // and stale outbound_source_refs / fail_policy=block) before a match_all proxy section.
        let mut store = make_bypass_before_match_all_store(true);
        store.sections = vec![
            RoutingSection {
                id: "sec_bypass".to_string(),
                enabled: true,
                label: "Direct Bypass".to_string(),
                action: "bypass".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_proxy".to_string()],
                fail_policy: "block".to_string(),
                domains: vec!["bank.ru".to_string()],
                community_lists: vec!["russia_inside".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_all".to_string(),
                enabled: true,
                label: "All via Proxy".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_proxy".to_string()],
                match_all: true,
                ..Default::default()
            },
        ];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile bypass+match_all");
        let route_rules = cfg["route"]["rules"].as_array().unwrap();
        let idx_bypass_dom = route_rules
            .iter()
            .position(|r| r["domain_suffix"] == json!(["bank.ru"]) && r["outbound"] == "direct")
            .expect("bypass domain rule must target direct, never ProxyNode");
        let idx_bypass_list = route_rules
            .iter()
            .position(|r| {
                r["rule_set"] == json!(["trs-russia_inside"]) && r["outbound"] == "direct"
            })
            .expect("bypass list rule must target direct");
        let idx_match_all = route_rules
            .iter()
            .position(|r| {
                r["outbound"] == "ProxyNode"
                    && r.get("domain_suffix").is_none()
                    && r.get("rule_set").is_none()
                    && r.get("inbound").is_none()
            })
            .expect("match_all proxy rule");
        assert!(idx_bypass_dom < idx_match_all);
        assert!(idx_bypass_list < idx_match_all);

        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        let idx_dns_bypass = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-remote" && r["domain_suffix"] == json!(["bank.ru"]))
            .expect("bypass domain must resolve via real DNS before fakeip");
        let idx_dns_fakeip = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-fakeip")
            .expect("dns-fakeip rule");
        assert!(idx_dns_bypass < idx_dns_fakeip);
    }

    #[test]
    fn test_bypass_section_before_match_all_proxy_subnets_and_geoip_under_fakeip() {
        // Under FakeIP, IP/GeoIP bypass rules before match_all require an earlier `resolve` action
        // so FakeIP-backed Target::Domain connections populate destination_addresses and match bypass.
        let mut store = make_bypass_before_match_all_store(true);
        store.sections = vec![
            RoutingSection {
                id: "sec_bypass_ip".to_string(),
                enabled: true,
                label: "Bypass Subnets & RU".to_string(),
                action: "bypass".to_string(),
                connection_type: "bypass".to_string(),
                user_subnets: vec!["185.71.76.0/24".to_string()],
                geoip_codes: vec!["ru".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_all".to_string(),
                enabled: true,
                label: "All via Proxy".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_proxy".to_string()],
                match_all: true,
                ..Default::default()
            },
        ];

        let cfg =
            compile_core_config_with_wan6(&store, false).expect("compile subnet+geoip bypass");
        let route_rules = cfg["route"]["rules"].as_array().unwrap();
        let idx_resolve = route_rules
            .iter()
            .position(|r| r["action"] == "resolve" && r["server"] == "dns-remote")
            .expect("FakeIP IP/GeoIP bypass must emit resolve rule before IP matchers");
        let idx_geoip = route_rules
            .iter()
            .position(|r| r["rule_set"] == json!(["geoip-ru"]) && r["outbound"] == "direct")
            .expect("geoip-ru direct rule");
        let idx_subnet = route_rules
            .iter()
            .position(|r| r["ip_cidr"] == json!(["185.71.76.0/24"]) && r["outbound"] == "direct")
            .expect("subnet direct rule");
        let idx_proxy = route_rules
            .iter()
            .position(|r| r["outbound"] == "ProxyNode" && r.get("inbound").is_none())
            .expect("match_all proxy rule");
        assert!(idx_resolve < idx_geoip);
        assert!(idx_resolve < idx_subnet);
        assert!(idx_geoip < idx_proxy);
        assert!(idx_subnet < idx_proxy);

        // When FakeIP is disabled, no extra resolve rule is needed for IP/GeoIP bypass
        store.settings.fakeip_enabled = false;
        let cfg_nofake = compile_core_config_with_wan6(&store, false).expect("compile no-fakeip");
        let rules_nofake = cfg_nofake["route"]["rules"].as_array().unwrap();
        assert!(!rules_nofake.iter().any(|r| r["action"] == "resolve"));
    }

    #[test]
    fn test_bypass_section_before_match_all_proxy_routed_dns_and_full_tunnel() {
        // When FakeIP is OFF (or ON) and match_all proxy has routed_dns_enabled=true,
        // an earlier bypass/direct section must still emit real-IP DNS rules BEFORE match_all's routed DNS,
        // and bypass device (fully_routed_ips) must not emit an unintended catch-all direct rule.
        let mut store = make_bypass_before_match_all_store(false);
        store.settings.routing_strategy = "full_tunnel".to_string();
        store.sections = vec![
            RoutingSection {
                id: "sec_bypass_dev".to_string(),
                enabled: true,
                label: "Bypass TV".to_string(),
                action: "direct".to_string(),
                connection_type: "direct".to_string(),
                fully_routed_ips: vec!["192.168.1.88".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_bypass_dom".to_string(),
                enabled: true,
                label: "Bypass RU".to_string(),
                action: "direct".to_string(),
                connection_type: "direct".to_string(),
                domains: vec!["gosuslugi.ru".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_all".to_string(),
                enabled: true,
                label: "Match All Proxy".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_proxy".to_string()],
                match_all: true,
                routed_dns_enabled: true,
                routed_dns_type: "doh".to_string(),
                routed_dns_servers: vec!["https://1.1.1.1/dns-query".to_string()],
                ..Default::default()
            },
        ];

        let cfg = compile_core_config_with_wan6(&store, false)
            .expect("compile bypass + routed_dns match_all + full_tunnel");
        let route_rules = cfg["route"]["rules"].as_array().unwrap();

        // fully_routed_ips bypass section must NOT emit an unconditional catch-all direct rule
        assert!(
            !route_rules.iter().any(|r| {
                r.as_object()
                    .is_some_and(|m| m.len() == 1 && m.get("outbound") == Some(&json!("direct")))
            }),
            "fully_routed_ips bypass must not synthesize catch-all direct rule"
        );
        let idx_dev = route_rules
            .iter()
            .position(|r| {
                r["source_ip_cidr"] == json!(["192.168.1.88/32"]) && r["outbound"] == "direct"
            })
            .expect("device bypass rule");
        let idx_dom = route_rules
            .iter()
            .position(|r| {
                r["domain_suffix"] == json!(["gosuslugi.ru"]) && r["outbound"] == "direct"
            })
            .expect("domain bypass rule");
        let idx_match_all = route_rules
            .iter()
            .position(|r| r["outbound"] == "ProxyNode" && r.get("inbound").is_none())
            .expect("match_all proxy rule");
        let idx_full_tunnel = route_rules
            .iter()
            .position(|r| r["outbound"] == "ProxyNode" && r["inbound"] == json!(["tproxy-in"]))
            .expect("full_tunnel proxy rule");
        assert!(idx_dev < idx_match_all);
        assert!(idx_dom < idx_match_all);
        assert!(idx_match_all < idx_full_tunnel);

        // DNS: bypass domain must hit dns-remote BEFORE match_all's dns-routed-sec_all
        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        let idx_dns_bypass = dns_rules
            .iter()
            .position(|r| {
                r["server"] == "dns-remote" && r["domain_suffix"] == json!(["gosuslugi.ru"])
            })
            .expect("direct section domain must emit BypassRealIp before match_all routed DNS");
        let idx_dns_match_all = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-routed-sec_all" && r.get("domain_suffix").is_none())
            .expect("match_all routed DNS rule");
        assert!(idx_dns_bypass < idx_dns_match_all);
    }

    #[test]
    fn test_bootstrap_parallel_doh_and_sticky_pool_tolerance() {
        let mut store = RouterStoreData::default();
        store.settings.bootstrap_dns_servers = vec![
            "77.88.8.8".to_string(),
            "https://dns.google/dns-query".to_string(),
            "quic://dns.adguard-dns.com".to_string(),
        ];
        store.balancers.push(BalancerConfig {
            id: "bal_sticky_test".to_string(),
            name: "Sticky Test".to_string(),
            enabled: true,
            balancer_type: "urltest".to_string(),
            mode: "sticky".to_string(),
            sticky_hash: "source_ip".to_string(),
            tolerance: 150,
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "src_1".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "ss://YWVzLTI1Ni1nY206dGVzdA==@node1.example.com:443#N1".to_string(),
                "ss://YWVzLTI1Ni1nY206dGVzdA==@node2.example.com:443#N2".to_string(),
            ],
            cached_nodes: vec![
                make_test_ss_node("N1", "node1.example.com", 443),
                make_test_ss_node("N2", "node2.example.com", 443),
            ],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_s".to_string(),
            enabled: true,
            label: "StickySec".to_string(),
            action: "connection".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_1".to_string()],
            balancer_refs: vec!["bal_sticky_test".to_string()],
            match_all: true,
            ..Default::default()
        });

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile cfg");
        let dns_srvs = cfg["dns"]["servers"].as_array().unwrap();
        let boot_grp = dns_srvs
            .iter()
            .find(|s| s["tag"] == "dns-bootstrap")
            .expect("dns-bootstrap group");
        assert_eq!(boot_grp["mode"], "parallel");
        let boot_doh = dns_srvs
            .iter()
            .find(|s| s["tag"] == "dns-bootstrap-2")
            .expect("dns-bootstrap-2 DoH");
        assert_eq!(boot_doh["type"], "https");
        assert_eq!(boot_doh["domain_resolver"], "dns-bootstrap-1");
        let boot_doq = dns_srvs
            .iter()
            .find(|s| s["tag"] == "dns-bootstrap-3")
            .expect("dns-bootstrap-3 DoQ");
        assert_eq!(boot_doq["type"], "quic");
        assert_eq!(boot_doq["domain_resolver"], "dns-bootstrap-1");

        let sticky_ob = cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "bal-sec_s-bal_sticky_test")
            .expect("sticky balancer outbound");
        assert_eq!(sticky_ob["balancer"]["pool_tolerance"], 500);
        assert!(sticky_ob["balancer"].get("pool").is_none());
    }

    #[test]
    fn test_dns_loop_aaaa_invert_and_configured_doh_upstream_regressions() {
        // 1. OpenWrt dnsmasq-server non-dns-in rule uses logical AND instead of flat invert+domain_suffix,
        //    and configured Yandex DoH upstream is bootstrapped and excluded from NXDOMAIN intercept rule.
        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "off".to_string();
        store.settings.fakeip_enabled = true;
        store.settings.dns_intercept_all = true;
        store.settings.dns_type = "doh".to_string();
        store.settings.dns_servers =
            vec!["https://common.dot.dns.yandex.net/dns-query".to_string()];
        store.settings.bootstrap_dns_servers = vec!["77.88.8.8".to_string()];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile cfg");
        let dns_rules = cfg["dns"]["rules"].as_array().expect("dns.rules");
        assert!(
            !dns_rules.iter().any(|r| {
                r.get("type").is_none()
                    && r.get("invert").and_then(Value::as_bool) == Some(true)
                    && r.get("domain_suffix").is_some()
            }),
            "flat invert+domain_suffix rule causes external domain DNS loops"
        );
        assert!(
            dns_rules.iter().any(|r| {
                r["server"] == "dnsmasq-server"
                    && r["type"] == "logical"
                    && r["mode"] == "and"
                    && r["rules"][0] == json!({ "inbound": ["dns-in"], "invert": true })
            }),
            "logical AND dnsmasq-server rule missing"
        );
        assert!(
            dns_rules.iter().any(|r| {
                r["server"] == "dns-bootstrap"
                    && r["domain"]
                        .as_array()
                        .is_some_and(|a| a.contains(&json!("common.dot.dns.yandex.net")))
            }),
            "configured DoH hostname must be routed to dns-bootstrap"
        );
        let nx_rule = dns_rules
            .iter()
            .find(|r| r["rcode"] == "NXDOMAIN")
            .expect("effective_dns_intercept_all NXDOMAIN rule");
        let nx_suffixes = nx_rule["domain_suffix"].as_array().unwrap();
        assert!(
            !nx_suffixes.contains(&json!("dot.dns.yandex.net")),
            "configured DoH upstream suffix must not be self-blocked with NXDOMAIN"
        );

        // 2. Inverted AAAA suppression rule must isolate invert from query_type: ["AAAA"].
        let inv_cond = TrafficCondition {
            id: "inv_ru".to_string(),
            enabled: true,
            condition_type: "domain".to_string(),
            domains: vec!["ru".to_string()],
            invert: true,
            ..Default::default()
        };
        let mut cond_map = HashMap::new();
        cond_map.insert(inv_cond.id.as_str(), &inv_cond);
        let mut rule_sets = Vec::new();
        let mut seen = HashMap::new();
        let mut out = Vec::new();
        collect_condition_aaaa_dns_rules(
            &inv_cond,
            &cond_map,
            "/tmp",
            "",
            &mut rule_sets,
            &mut seen,
            false,
            false,
            0,
            &mut out,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["type"], "logical");
        assert_eq!(out[0]["mode"], "and");
        assert_eq!(out[0]["rcode"], "NOERROR");
        let and_rules = out[0]["rules"].as_array().unwrap();
        assert_eq!(and_rules[0], json!({ "query_type": ["AAAA"] }));
        assert_eq!(and_rules[1]["invert"], json!(true));
        assert!(and_rules[1].get("query_type").is_none());
    }

    #[test]
    fn test_section_dashboard_exclude_filters_propagate_to_default_urltest_balancer() {
        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "off".to_string();
        let src = OutboundSource {
            id: "src_multi".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@good.example.com:443?security=none#GoodNode"
                    .to_string(),
                "vless://22222222-2222-4222-8222-222222222222@bad.example.com:443?security=none#BadNode"
                    .to_string(),
            ],
            cached_nodes: vec![
                make_test_vless_node("GoodNode", "good.example.com", 443, "11111111-1111-4111-8111-111111111111"),
                make_test_vless_node("BadNode", "bad.example.com", 443, "22222222-2222-4222-8222-222222222222"),
            ],
            ..Default::default()
        };
        store.outbound_sources.push(src);

        let sec = &mut store.sections[0];
        let sec_id = sec.id.clone();
        sec.enabled = true;
        sec.action = "connection".to_string();
        sec.connection_type = "proxy".to_string();
        sec.outbound_source_refs = vec!["src_multi".to_string()];
        sec.balancer_refs = vec!["bal_fastest".to_string()];
        sec.dashboard_filter_mode = "exclude".to_string();
        sec.dashboard_exclude_outbounds = vec!["BadNode".to_string()];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile cfg");
        let obs = cfg["outbounds"].as_array().unwrap();
        let bal_tag = format!("bal-{sec_id}-bal_fastest");
        let bal_ob = obs
            .iter()
            .find(|o| o["tag"] == bal_tag)
            .expect("urltest balancer outbound");
        let bal_members = bal_ob["outbounds"].as_array().unwrap();
        assert!(bal_members.contains(&json!("GoodNode")));
        assert!(!bal_members.contains(&json!("BadNode")));

        let sel_tag = format!("sel-{sec_id}");
        let sel_ob = obs
            .iter()
            .find(|o| o["tag"] == sel_tag)
            .expect("section selector outbound");
        let sel_members = sel_ob["outbounds"].as_array().unwrap();
        assert!(sel_members.contains(&json!("GoodNode")));
        assert!(!sel_members.contains(&json!("BadNode")));

        let caches = build_all_section_balancer_caches(&store);
        let (ug, _) = caches.get(&sec_id).expect("balancer cache for section");
        let ug_members = ug[&bal_tag]["outbounds"].as_array().unwrap();
        assert!(ug_members.contains(&json!("GoodNode")));
        assert!(!ug_members.contains(&json!("BadNode")));
    }

    #[test]
    fn test_priority_balancer_ignores_stale_least_test_mode_and_emits_tiers() {
        let store = RouterStoreData {
            outbound_sources: vec![
                OutboundSource {
                    id: "src_a".to_string(),
                    enabled: true,
                    name: "SrcA".to_string(),
                    source_type: "proxy_links".to_string(),
                    proxy_links: vec![
                        "vless://11111111-1111-4111-8111-111111111111@a.example.com:443#NodeA"
                            .to_string(),
                    ],
                    cached_nodes: vec![make_test_vless_node(
                        "NodeA",
                        "a.example.com",
                        443,
                        "11111111-1111-4111-8111-111111111111",
                    )],
                    ..Default::default()
                },
                OutboundSource {
                    id: "src_b".to_string(),
                    enabled: true,
                    name: "SrcB".to_string(),
                    source_type: "proxy_links".to_string(),
                    proxy_links: vec![
                        "vless://22222222-2222-4222-8222-222222222222@b.example.com:443#NodeB"
                            .to_string(),
                    ],
                    cached_nodes: vec![make_test_vless_node(
                        "NodeB",
                        "b.example.com",
                        443,
                        "22222222-2222-4222-8222-222222222222",
                    )],
                    ..Default::default()
                },
            ],
            balancers: vec![BalancerConfig {
                id: "bal_prio".to_string(),
                enabled: true,
                name: "Priority".to_string(),
                balancer_type: "priority".to_string(),
                mode: "least_test".to_string(),
                outbound_group_levels: vec![
                    "src_a".to_string(),
                    "src_b".to_string(),
                    "direct".to_string(),
                ],
                pick_fastest: false,
                ..Default::default()
            }],
            sections: vec![RoutingSection {
                id: "Main".to_string(),
                enabled: true,
                label: "Main".to_string(),
                action: "connection".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_a".to_string(), "src_b".to_string()],
                balancer_refs: vec!["bal_prio".to_string()],
                ..Default::default()
            }],
            ..Default::default()
        };

        let compiled = compile_core_config(&store).expect("compile_core_config");
        let outbounds = compiled["outbounds"].as_array().expect("outbounds array");
        let bal = outbounds
            .iter()
            .find(|o| o.get("tag").and_then(Value::as_str) == Some("bal-Main-bal_prio"))
            .expect("priority balancer outbound");
        assert_eq!(bal["type"], "urltest");
        assert_eq!(bal["mode"], "priority");
        assert_eq!(
            bal["balancer"]["tiers"],
            json!([["NodeA"], ["NodeB"], ["direct"]])
        );
    }

    #[test]
    fn test_masque_source_uri_and_outbound_jsons_materialization() {
        let pem_pub = "-----BEGIN PUBLIC KEY-----\nPUBDERDATA==\n-----END PUBLIC KEY-----";
        let masque_src = OutboundSource {
            id: "mq_cf".to_string(),
            enabled: true,
            name: "CF-MASQUE".to_string(),
            source_type: "masque".to_string(),
            server: "162.159.198.1".to_string(),
            server_port: 443,
            masque_profile: "cloudflare".to_string(),
            masque_private_key: "PRIVDERDATA==".to_string(),
            masque_public_key: pem_pub.to_string(),
            masque_local_address: "172.16.0.2/32".to_string(),
            masque_ipv6: "2606:4700:110::2/128".to_string(),
            masque_uri: "https://cloudflareaccess.com".to_string(),
            masque_mtu: 1280,
            masque_vhttp_mode: "auto".to_string(),
            sni: "www.apple.com".to_string(),
            ..Default::default()
        };
        let built_mq = build_source_outbounds(&masque_src);
        assert_eq!(built_mq.len(), 1);
        let mq = &built_mq[0].1;
        assert_eq!(mq["type"], "masque");
        assert_eq!(mq["profile"], "cloudflare");
        assert_eq!(mq["private_key"], "PRIVDERDATA==");
        assert_eq!(mq["public_key"], "PUBDERDATA==");
        assert_eq!(mq["vhttp"], "auto");
        assert_eq!(mq["ip"], "172.16.0.2/32");
        assert_eq!(mq["ipv6"], "2606:4700:110::2/128");
        assert_eq!(mq["tls"]["server_name"], "www.apple.com");

        let usque_cfg = json!({
            "endpoint_v4": "162.159.198.2:443",
            "private_key": "USQUE_PRIV==",
            "endpoint_pub_key": pem_pub,
            "ipv4": "172.16.0.3",
            "ipv6": "2606:4700:110::3",
            "sni": "www.apple.com"
        })
        .to_string();
        let json_src = OutboundSource {
            id: "oj1".to_string(),
            enabled: true,
            name: "OJ1".to_string(),
            source_type: "outbound_json".to_string(),
            outbound_jsons: vec![
                r#"{"type":"socks","tag":"local-socks","server":"127.0.0.1","server_port":1080}"#
                    .to_string(),
                usque_cfg,
            ],
            ..Default::default()
        };
        let built_oj = build_source_outbounds(&json_src);
        assert_eq!(built_oj.len(), 2);
        assert_eq!(built_oj[0].0, "local-socks");
        assert_eq!(built_oj[1].1["type"], "masque");
        assert_eq!(built_oj[1].1["server"], "162.159.198.2");
        assert_eq!(built_oj[1].1["private_key"], "USQUE_PRIV==");
        assert_eq!(built_oj[1].1["public_key"], "PUBDERDATA==");
        assert_eq!(built_oj[1].1["ip"], "172.16.0.3/32");
    }

    #[test]
    fn test_masque_configs_batch_section_urltest_and_priority_failover() {
        const SYNTH_PRIV: &str = "MHcCAQEEIOd1qcwKASKZvJb1uDMVnmaIysWqdGoALfrCSnbKcuDIoAoGCCqGSM49AwEHoUQDQgAE2GhRYmZqGqYy6FMv1Lm8GFLFFP3wiGLd81r8+JguIDITzOL293GUkdrLQdBAdu43GY89iH40I/Me72aCh8GKQw==";
        const SYNTH_PUB: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE2GhRYmZqGqYy6FMv1Lm8GFLFFP3wiGLd81r8+JguIDITzOL293GUkdrLQdBAdu43GY89iH40I/Me72aCh8GKQw==";
        let make_entry = |name: &str, srv: &str, port: u16| {
            json!({
                "name": name,
                "server": srv,
                "server_port": port,
                "profile": "cloudflare",
                "private_key": SYNTH_PRIV,
                "public_key": SYNTH_PUB,
                "ip": "172.16.0.2/32",
                "ipv6": "2606:4700:110::2/128",
                "mtu": 1280,
                "vhttp": "auto",
                "sni": "www.apple.com"
            })
            .to_string()
        };

        // 1. 20 entries sharing identical WARP credentials across distinct endpoints/ports,
        // plus one malformed JSON entry that must be skipped without aborting valid entries,
        // plus duplicate name deduplication.
        let mut batch_20: Vec<String> = (0..18)
            .map(|i| {
                make_entry(
                    &format!("warp-AMS-masque-162.159.198.{}-{}", 1 + (i % 4), 4443 + i),
                    &format!("162.159.198.{}", 1 + (i % 4)),
                    4443 + i as u16,
                )
            })
            .collect();
        batch_20.push("{broken-json".to_string());
        batch_20.push(make_entry("dup-node", "162.159.198.10", 2408));
        batch_20.push(make_entry("dup-node", "162.159.198.10", 8443));

        let multi_src = OutboundSource {
            id: "src_mq_batch".to_string(),
            enabled: true,
            name: "WARP Batch".to_string(),
            source_type: "masque".to_string(),
            masque_configs: batch_20,
            ..Default::default()
        };
        let built = build_source_outbounds(&multi_src);
        assert_eq!(built.len(), 20);
        assert_eq!(built[0].0, "warp-AMS-masque-162.159.198.1-4443");
        assert_eq!(built[0].1["type"], "masque");
        assert_eq!(built[0].1["server"], "162.159.198.1");
        assert_eq!(built[0].1["server_port"], 4443);
        assert_eq!(built[0].1["private_key"], SYNTH_PRIV);
        assert_eq!(built[0].1["tls"]["server_name"], "www.apple.com");
        assert_eq!(built[18].0, "dup-node");
        assert_eq!(built[18].1["server_port"], 2408);
        assert_eq!(built[19].0, "dup-node-1");
        assert_eq!(built[19].1["server_port"], 8443);

        // 2. node_prefix check + fallback when masque_configs is empty.
        let prefixed_src = OutboundSource {
            id: "src_mq_pfx".to_string(),
            enabled: true,
            name: "Prefixed".to_string(),
            source_type: "masque".to_string(),
            prefix_nodes: true,
            node_prefix: "CF".to_string(),
            masque_configs: vec![make_entry("NodeOne", "162.159.198.20", 443)],
            ..Default::default()
        };
        let built_pfx = build_source_outbounds(&prefixed_src);
        assert_eq!(built_pfx.len(), 1);
        assert_eq!(built_pfx[0].0, "CF NodeOne");

        let single_src = OutboundSource {
            id: "src_mq_single".to_string(),
            enabled: true,
            name: "LegacySingle".to_string(),
            source_type: "masque".to_string(),
            server: "162.159.198.30".to_string(),
            server_port: 443,
            masque_private_key: "SINGLE_PRIV==".to_string(),
            ..Default::default()
        };
        let built_single = build_source_outbounds(&single_src);
        assert_eq!(built_single.len(), 1);
        assert_eq!(built_single[0].0, "masque-src_mq_single");
        assert_eq!(built_single[0].1["server"], "162.159.198.30");

        // 3. Full compile_core_config + Section + URLTest + Priority Failover balancers.
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(OutboundSource {
            id: "src_mq_main".to_string(),
            enabled: true,
            name: "Warp Nodes".to_string(),
            source_type: "masque".to_string(),
            masque_configs: vec![
                make_entry("warp-AMS-1", "162.159.198.1", 4443),
                make_entry("warp-FRA-2", "162.159.198.2", 8443),
                make_entry("warp-LON-3", "162.159.198.3", 443),
            ],
            ..Default::default()
        });
        store.balancers.push(BalancerConfig {
            id: "bal_ut".to_string(),
            enabled: true,
            name: "MasqueAuto".to_string(),
            balancer_type: "urltest".to_string(),
            mode: "urltest".to_string(),
            ..Default::default()
        });
        store.balancers.push(BalancerConfig {
            id: "bal_prio".to_string(),
            enabled: true,
            name: "MasqueFailover".to_string(),
            balancer_type: "priority".to_string(),
            mode: "priority".to_string(),
            outbound_group_levels: vec![
                "warp-AMS-1".to_string(),
                "warp-FRA-2".to_string(),
                "warp-LON-3".to_string(),
            ],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_mq".to_string(),
            enabled: true,
            label: "MASQUE".to_string(),
            action: "proxy".to_string(),
            outbound_source_refs: vec!["src_mq_main".to_string()],
            balancer_refs: vec!["bal_ut".to_string(), "bal_prio".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile batch masque config");
        let obs = cfg["outbounds"].as_array().expect("outbounds");
        for tag in ["warp-AMS-1", "warp-FRA-2", "warp-LON-3"] {
            let ob = obs
                .iter()
                .find(|o| o["tag"] == tag)
                .unwrap_or_else(|| panic!("missing outbound {tag}"));
            assert_eq!(ob["type"], "masque");
        }
        let ut_ob = obs
            .iter()
            .find(|o| o["tag"] == "bal-sec_mq-bal_ut")
            .expect("urltest balancer");
        assert_eq!(
            ut_ob["outbounds"],
            json!(["warp-AMS-1", "warp-FRA-2", "warp-LON-3"])
        );
        let prio_ob = obs
            .iter()
            .find(|o| o["tag"] == "bal-sec_mq-bal_prio")
            .expect("priority balancer");
        assert_eq!(prio_ob["mode"], "priority");
        assert_eq!(
            prio_ob["outbounds"],
            json!(["warp-AMS-1", "warp-FRA-2", "warp-LON-3"])
        );

        let (ut_cache, prio_cache) = build_section_balancer_cache(&store, "sec_mq");
        assert_eq!(
            ut_cache["bal-sec_mq-bal_ut"]["outbounds"],
            json!(["warp-AMS-1", "warp-FRA-2", "warp-LON-3"])
        );
        assert_eq!(
            prio_cache["bal-sec_mq-bal_prio"]["outbounds"],
            json!(["warp-AMS-1", "warp-FRA-2", "warp-LON-3"])
        );
    }

    #[test]
    fn masque_key_validation_rejects_out_of_range_scalar_and_off_curve_point() {
        let oid = [0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
        let mut private_der = vec![0x30, 0x31, 0x02, 0x01, 0x01, 0x04, 0x20];
        private_der.extend([0xff; 32]);
        private_der.extend([0xa0, 0x0a]);
        private_der.extend(oid);
        assert!(is_valid_masque_private_key_b64(&B64_STD.encode({
            let mut valid = private_der.clone();
            valid[7..39].fill(1);
            valid
        })));
        assert!(!is_valid_masque_private_key_b64(
            &B64_STD.encode(private_der)
        ));

        let mut public_der = vec![
            0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01,
        ];
        public_der.extend(oid);
        public_der.extend([0x03, 0x42, 0x00, 0x04]);
        public_der.extend([0; 64]);
        assert!(!is_valid_masque_public_key_b64(&B64_STD.encode(public_der)));
    }

    #[test]
    fn test_masque_configs_skips_invalid_keys_and_handles_cleared_list() {
        const VALID_PRIV: &str = "MHcCAQEEIOd1qcwKASKZvJb1uDMVnmaIysWqdGoALfrCSnbKcuDIoAoGCCqGSM49AwEHoUQDQgAE2GhRYmZqGqYy6FMv1Lm8GFLFFP3wiGLd81r8+JguIDITzOL293GUkdrLQdBAdu43GY89iH40I/Me72aCh8GKQw==";
        const VALID_PUB: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE2GhRYmZqGqYy6FMv1Lm8GFLFFP3wiGLd81r8+JguIDITzOL293GUkdrLQdBAdu43GY89iH40I/Me72aCh8GKQw==";
        const PKCS8_PRIV: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg53WpzAoBIpm8lvW4MxWeZojKxap0agAt+sJKdspy4MihRANCAATYaFFiZmoapjLoUy/UubwYUsUU/fCIYt3zWvz4mC4gMhPM4vb3cZSR2stB0EB27jcZjz2IfjQj8x7vZoKHwYpD";

        let mixed = OutboundSource {
            id: "src_mq_mixed_keys".to_string(),
            enabled: true,
            name: "MixedKeys".to_string(),
            source_type: "masque".to_string(),
            masque_configs: vec![
                json!({
                    "name": "valid-cf-1",
                    "server": "162.159.198.1",
                    "server_port": 4443,
                    "profile": "cloudflare",
                    "private_key": VALID_PRIV,
                    "public_key": VALID_PUB,
                    "ip": "172.16.0.2/32"
                })
                .to_string(),
                json!({
                    "name": "bad-pkcs8",
                    "server": "162.159.198.2",
                    "server_port": 443,
                    "profile": "cloudflare",
                    "private_key": PKCS8_PRIV,
                    "public_key": VALID_PUB,
                    "ip": "172.16.0.2/32"
                })
                .to_string(),
                json!({
                    "name": "bad-base64",
                    "server": "162.159.198.3",
                    "server_port": 443,
                    "profile": "cloudflare",
                    "private_key": "!!!not-base64!!!",
                    "public_key": VALID_PUB,
                    "ip": "172.16.0.2/32"
                })
                .to_string(),
                json!({
                    "name": "bad-missing-pub",
                    "server": "162.159.198.4",
                    "server_port": 443,
                    "profile": "cloudflare",
                    "private_key": VALID_PRIV,
                    "ip": "172.16.0.2/32"
                })
                .to_string(),
                json!({
                    "name": "bad-pub-der",
                    "server": "162.159.198.5",
                    "server_port": 443,
                    "profile": "cloudflare",
                    "private_key": VALID_PRIV,
                    "public_key": "UFVCREVSREFUQT09",
                    "ip": "172.16.0.2/32"
                })
                .to_string(),
                json!({
                    "name": "bad-cidr",
                    "server": "162.159.198.6",
                    "server_port": 443,
                    "profile": "cloudflare",
                    "private_key": VALID_PRIV,
                    "public_key": VALID_PUB,
                    "ip": "not-an-ip/32"
                })
                .to_string(),
                json!({
                    "name": "valid-std-2",
                    "server": "162.159.198.7",
                    "server_port": 8443,
                    "profile": "standard",
                    "ip": "172.16.0.7/32",
                    "uri": "https://162.159.198.7/.well-known/masque/udp/{target_host}/{target_port}/"
                })
                .to_string(),
            ],
            ..Default::default()
        };

        let built = build_source_outbounds(&mixed);
        let tags: Vec<&str> = built.iter().map(|(t, _, _)| t.as_str()).collect();
        assert_eq!(tags, vec!["valid-cf-1", "valid-std-2"]);

        // Deleting all nodes and clearing legacy scalar fields must emit 0 MASQUE outbounds.
        let cleared = OutboundSource {
            id: "src_mq_cleared".to_string(),
            enabled: true,
            name: "Cleared".to_string(),
            source_type: "masque".to_string(),
            ..Default::default()
        };
        assert!(build_source_outbounds(&cleared).is_empty());
    }

    #[test]
    fn test_rc4_config_gen_dns_no_detour_and_ru_bypass_before_proxy() {
        let mut store = make_bypass_before_match_all_store(true);
        store.settings.dns_type = "doh".to_string();
        store.settings.dns_servers = vec!["1.1.1.1/dns-query".to_string()];
        store.settings.bootstrap_dns_servers = vec!["77.88.8.8".to_string()];
        store.sections = vec![
            RoutingSection {
                id: "sec_all".to_string(),
                enabled: true,
                label: "All Proxy".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_proxy".to_string()],
                match_all: true,
                ..Default::default()
            },
            RoutingSection {
                id: "sec_ru_bypass".to_string(),
                enabled: true,
                label: "RU Direct".to_string(),
                action: "bypass".to_string(),
                connection_type: "bypass".to_string(),
                geoip_codes: vec!["ru".to_string()],
                ..Default::default()
            },
        ];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        for srv in cfg["dns"]["servers"].as_array().unwrap() {
            assert!(
                srv.get("detour").is_none(),
                "DNS server {} must not hardcode detour:direct: {:?}",
                srv["tag"],
                srv
            );
        }

        let rules = cfg["route"]["rules"].as_array().unwrap();
        let idx_ru_suffix = rules
            .iter()
            .position(|r| {
                r["domain_suffix"] == json!(["ru", "su", "xn--p1ai"]) && r["outbound"] == "direct"
            })
            .expect("RU TLD domain_suffix direct rule");
        let idx_ru_trs = rules
            .iter()
            .position(|r| r["rule_set"] == json!(["trs-ru_domains"]) && r["outbound"] == "direct")
            .expect("trs-ru_domains direct rule");
        let idx_geoip = rules
            .iter()
            .position(|r| r["rule_set"] == json!(["geoip-ru"]) && r["outbound"] == "direct")
            .expect("geoip-ru direct rule");
        let idx_proxy = rules
            .iter()
            .position(|r| r["outbound"] == "ProxyNode" && r.get("inbound").is_none())
            .expect("match_all proxy rule");
        assert!(idx_ru_suffix < idx_proxy);
        assert!(idx_ru_trs < idx_proxy);
        assert!(idx_geoip < idx_proxy);

        let rule_sets = cfg["route"]["rule_set"].as_array().unwrap();
        let ru_dom_rs = rule_sets
            .iter()
            .find(|rs| rs["tag"] == "trs-ru_domains")
            .expect("trs-ru_domains rule_set");
        assert_eq!(
            ru_dom_rs["url"],
            "https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon/ru_domains.trs"
        );
    }

    #[test]
    fn test_rc4_empty_section_no_catchall_selective_tproxy_tun_quic_bittorrent_and_filters() {
        let mut store = make_bypass_before_match_all_store(true);
        store.settings.selective_tproxy = true;
        store.settings.routing_strategy = "split".to_string();
        store.settings.proxy_mode = "tun".to_string();
        store.settings.tun_auto_route = false;
        store.settings.tun_gso = true;
        store.settings.tun_endpoint_independent_nat = true;
        store.settings.tun_udp_timeout = "120s".to_string();
        store.settings.disable_quic_mode = "tunneled".to_string();
        store.settings.bittorrent_policy = "block".to_string();
        store.settings.p2p_ports = "6881-6889".to_string();
        store.settings.wifi_calling_direct = true;
        store.outbound_sources = vec![
            OutboundSource {
                id: "s_de".to_string(),
                enabled: true,
                name: "DE Source".to_string(),
                source_type: "urls".to_string(),
                proxy_links: vec![
                    "vless://11111111-1111-1111-1111-111111111111@198.51.100.1:443#%F0%9F%87%A9%F0%9F%87%AA%20%D0%93%D0%B5%D1%80%D0%BC%D0%B0%D0%BD%D0%B8%D1%8F%20Node%201".to_string(),
                ],
                cached_nodes: vec![make_test_vless_node("🇩🇪 Германия Node 1", "198.51.100.1", 443, "11111111-1111-1111-1111-111111111111")],
                ..Default::default()
            },
            OutboundSource {
                id: "s_nl".to_string(),
                enabled: true,
                name: "NL Source".to_string(),
                source_type: "urls".to_string(),
                proxy_links: vec![
                    "trojan://secret@198.51.100.2:443#%F0%9F%87%B3%F0%9F%87%B1%20%D0%9D%D0%B8%D0%B4%D0%B5%D1%80%D0%BB%D0%B0%D0%BD%D0%B4%D1%8B%20Node%202".to_string(),
                ],
                cached_nodes: vec![ParsedProxyNode {
                    tag: "🇳🇱 Нидерланды Node 2".to_string(),
                    protocol: "trojan".to_string(),
                    server: "198.51.100.2".to_string(),
                    server_port: 443,
                    country: "NL".to_string(),
                    outbound_json: json!({
                        "type": "trojan",
                        "tag": "🇳🇱 Нидерланды Node 2",
                        "server": "198.51.100.2",
                        "server_port": 443,
                        "password": "secret"
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            },
        ];
        store.sections = vec![
            RoutingSection {
                id: "sec_empty".to_string(),
                enabled: true,
                label: "Empty Proxy".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["s_de".to_string()],
                match_all: false,
                ..Default::default()
            },
            RoutingSection {
                id: "sec_filtered".to_string(),
                enabled: true,
                label: "Filtered".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["s_de".to_string(), "s_nl".to_string()],
                community_lists: vec!["russia_outside".to_string()],
                section_filter_mode: "only".to_string(),
                section_include_countries: vec!["NL".to_string()],
                section_include_proxy_parameters: true,
                section_include_protocols: vec!["trojan".to_string()],
                ..Default::default()
            },
        ];

        let cfg_tun = compile_core_config_with_wan6(&store, false).expect("compile tun");
        let inbounds = cfg_tun["inbounds"].as_array().unwrap();
        let tun_in = inbounds
            .iter()
            .find(|i| i["type"] == "tun")
            .expect("tun-in");
        assert_eq!(tun_in["auto_route"], false);
        assert_eq!(tun_in["strict_route"], false);
        assert_eq!(tun_in["gso"], true);
        assert_eq!(tun_in["endpoint_independent_nat"], true);
        assert_eq!(tun_in["udp_timeout"], "120s");

        store.settings.proxy_mode = "tproxy".to_string();
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile tproxy");

        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        assert!(dns_rules.iter().any(|r| {
            r["domain"] == json!([crate::diagnostics::FAKEIP_PROBE_DOMAIN])
                && r["server"] == "dns-fakeip"
        }));

        let route_rules = cfg["route"]["rules"].as_array().unwrap();
        assert!(!route_rules.iter().any(|r| {
            r["outbound"] == "🇳🇱 Нидерланды Node 2"
                && r.get("rule_set").is_none()
                && r.get("domain").is_none()
                && r.get("domain_suffix").is_none()
                && r.get("ip_cidr").is_none()
                && r.get("inbound").is_none()
        }));
        assert!(
            route_rules
                .iter()
                .any(|r| { r["protocol"] == json!(["bittorrent"]) && r["action"] == "reject" })
        );
        assert!(
            route_rules
                .iter()
                .any(|r| { r["port"] == json!([500, 4500]) && r["outbound"] == "direct" })
        );
        assert!(route_rules.iter().any(|r| {
            r["type"] == "logical"
                && r["mode"] == "and"
                && r["action"] == "reject"
                && r["rules"]
                    == json!([
                        { "rule_set": ["trs-russia_outside"] },
                        { "network": "udp", "port": [443] }
                    ])
        }));
        assert!(route_rules.iter().any(|r| {
            r["rule_set"] == json!(["trs-russia_outside"])
                && r["outbound"] == "🇳🇱 Нидерланды Node 2"
        }));

        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        let fake_idx = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-fakeip")
            .expect("scoped dns-fakeip rule");
        assert!(dns_rules[fake_idx].get("rule_set").is_some());
        assert_eq!(cfg["dns"]["final"], "dns-remote");

        assert!(server_filter_name_matches(
            "Frankfurt [VLESS]",
            "Frankfurt",
            &[]
        ));
        assert_eq!(
            resolve_tachyon_list_canonical_name("russia_outside", true),
            "russia_outside"
        );
        assert_eq!(
            resolve_tachyon_list_canonical_name("russia_inside", true),
            "russia_inside"
        );
        assert_eq!(
            resolve_tachyon_list_canonical_name("runetfreedom_blocked", true),
            "ru_blocked"
        );
        assert_eq!(
            resolve_tachyon_list_canonical_name("ru_blocked_all", true),
            "ru_blocked"
        );
    }

    #[test]
    fn test_russia_inside_outside_lists_preserve_canonical_names_and_subnets() {
        assert_eq!(
            resolve_tachyon_list_canonical_name("russia_inside", false),
            "russia_inside"
        );
        assert_eq!(
            resolve_tachyon_list_canonical_name("russia_outside", false),
            "russia_outside"
        );
        assert_eq!(
            resolve_tachyon_list_canonical_name("roscomvpn_ru", false),
            "ru_domains"
        );
        assert_eq!(
            resolve_tachyon_list_canonical_name("runetfreedom_blocked", false),
            "ru_blocked"
        );
        assert_eq!(
            canonical_community_subnet_service("russia_inside"),
            "russia_inside"
        );
        assert_eq!(
            canonical_community_subnet_service("russia_outside"),
            "russia_outside"
        );
        assert_eq!(
            canonical_community_subnet_service("roscomvpn_ru"),
            "ru_domains"
        );
        assert_eq!(
            canonical_community_subnet_service("runetfreedom_blocked"),
            "ru_blocked"
        );

        let mut store = make_bypass_before_match_all_store(false);
        store.sections = vec![
            RoutingSection {
                id: "ByPass".to_string(),
                enabled: true,
                label: "ByPass".to_string(),
                action: "direct".to_string(),
                connection_type: "direct".to_string(),
                community_lists: vec!["russia_outside".to_string()],
                community_subnets: true,
                ..Default::default()
            },
            RoutingSection {
                id: "Proxy".to_string(),
                enabled: true,
                label: "Proxy".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_proxy".to_string()],
                community_lists: vec!["russia_inside".to_string()],
                ..Default::default()
            },
        ];
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let rule_sets = cfg["route"]["rule_set"].as_array().unwrap();
        assert!(rule_sets.iter().any(|rs| {
            rs["tag"] == "trs-russia_outside"
                && rs["url"]
                    .as_str()
                    .is_some_and(|u| u.ends_with("/russia_outside.trs"))
        }));
        assert!(rule_sets.iter().any(|rs| {
            rs["tag"] == "trs-russia_inside"
                && rs["url"]
                    .as_str()
                    .is_some_and(|u| u.ends_with("/russia_inside.trs"))
        }));
        assert!(
            !rule_sets.iter().any(|rs| {
                let tag = rs["tag"].as_str().unwrap_or("");
                tag == "trs-ru_blocked" || tag == "trs-ru_domains" || tag == "trs-ip-ru_blocked"
            }),
            "russia_inside/outside must never invert into ru_domains/ru_blocked"
        );
    }

    #[test]
    fn test_tunneled_quic_reject_wraps_logical_rules_and_skips_tcp_or_non443() {
        let mut store = make_bypass_before_match_all_store(false);
        store.settings.disable_quic_mode = "tunneled".to_string();
        store.conditions = vec![
            TrafficCondition {
                id: "c_tcp_only".to_string(),
                enabled: true,
                name: "TCP Only".to_string(),
                condition_type: "atomic".to_string(),
                domains: vec!["tcp.example.com".to_string()],
                l4_proto: "tcp".to_string(),
                ..Default::default()
            },
            TrafficCondition {
                id: "c_port_80".to_string(),
                enabled: true,
                name: "HTTP 80".to_string(),
                condition_type: "atomic".to_string(),
                domains: vec!["http80.example.com".to_string()],
                ports: vec!["80".to_string()],
                ..Default::default()
            },
        ];
        store.sections = vec![
            RoutingSection {
                id: "ProxyFiltered".to_string(),
                enabled: true,
                label: "ProxyFiltered".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_proxy".to_string()],
                condition_refs: vec!["c_tcp_only".to_string(), "c_port_80".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "ProxyAll".to_string(),
                enabled: true,
                label: "ProxyAll".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_proxy".to_string()],
                match_all: true,
                exclude_domains: vec!["excluded.example.com".to_string()],
                ..Default::default()
            },
        ];
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let rules = cfg["route"]["rules"].as_array().unwrap();

        // Logical rules must NEVER have top-level `network` or `port` alongside `type: "logical"`.
        for r in rules {
            if r.get("type").and_then(Value::as_str) == Some("logical") {
                assert!(
                    r.get("network").is_none() && r.get("port").is_none(),
                    "logical rule must nest udp/443 inside `rules`, never at top level: {r}"
                );
            }
        }

        // TCP-only and port-80 conditions must not emit QUIC UDP/443 reject rules.
        assert!(
            !rules
                .iter()
                .any(|r| { r["action"] == "reject" && r.to_string().contains("tcp.example.com") })
        );
        assert!(
            !rules.iter().any(|r| {
                r["action"] == "reject" && r.to_string().contains("http80.example.com")
            })
        );

        // match_all with exclude_domains must wrap QUIC reject with the inverted exclusion and udp/443 nested.
        assert!(rules.iter().any(|r| {
            r["type"] == "logical"
                && r["mode"] == "and"
                && r["action"] == "reject"
                && r["rules"].as_array().is_some_and(|arr| {
                    arr.contains(&json!({ "network": "udp", "port": [443] }))
                        && arr
                            .iter()
                            .any(|sub| sub.to_string().contains("excluded.example.com"))
                })
        }));
    }

    #[test]
    fn test_balancer_schema_compatible_with_tachyon_core_0_6_5() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(OutboundSource {
            id: "src_pool".to_string(),
            enabled: true,
            source_type: "links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@1.1.1.1:443#Alpha".to_string(),
                "vless://22222222-2222-2222-2222-222222222222@2.2.2.2:443#Beta".to_string(),
            ],
            cached_nodes: vec![
                make_test_vless_node(
                    "Alpha",
                    "1.1.1.1",
                    443,
                    "11111111-1111-1111-1111-111111111111",
                ),
                make_test_vless_node(
                    "Beta",
                    "2.2.2.2",
                    443,
                    "22222222-2222-2222-2222-222222222222",
                ),
            ],
            ..Default::default()
        });
        store.outbound_groups = vec![crate::store::OutboundGroup {
            id: "tier_1".to_string(),
            enabled: true,
            name: "Tier1".to_string(),
            source_refs: vec!["src_pool".to_string()],
            ..Default::default()
        }];
        store.balancers = vec![crate::store::BalancerConfig {
            id: "bal_prio".to_string(),
            enabled: true,
            name: "Priority".to_string(),
            balancer_type: "priority".to_string(),
            mode: "priority".to_string(),
            passive_check: false,
            check_interval_jitter: 15,
            balancer_pool: vec!["Alpha".to_string(), "Beta".to_string()],
            outbound_group_levels: vec!["tier_1".to_string()],
            pick_fastest: true,
            ..Default::default()
        }];
        store.sections.push(RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_group_refs: vec!["tier_1".to_string()],
            balancer_refs: vec!["bal_prio".to_string()],
            domains: vec!["example.com".to_string()],
            ..Default::default()
        });
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let bal = cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "bal-Main-bal_prio")
            .expect("balancer outbound");
        assert_eq!(bal["passive_check"], json!(false));
        assert_eq!(bal["early_abort"], json!(false));
        assert!(bal.get("early_abort_threshold").is_none());
        assert!(bal.get("early_abort_quarantine").is_none());
        assert!(bal["balancer"].get("passive_check").is_none());
        assert!(bal["balancer"].get("early_abort").is_none());
        assert!(bal["balancer"].get("early_abort_threshold").is_none());
        assert!(bal["balancer"].get("early_abort_quarantine").is_none());
        assert!(bal.get("interval_jitter").is_none());
        assert!(bal["balancer"].get("balancer_pool").is_none());
        assert_eq!(bal["mode"], "least_test");
        assert!(bal["balancer"].get("tiers").is_some());

        store.balancers[0].passive_check = true;
        store.balancers[0].early_abort = Some(false);
        store.balancers[0].early_abort_threshold = 4;
        store.balancers[0].early_abort_quarantine = "45".to_string();
        let cfg_ea = compile_core_config_with_wan6(&store, false).expect("compile ea");
        let bal_ea = cfg_ea["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "bal-Main-bal_prio")
            .expect("balancer outbound ea");
        assert!(bal_ea.get("passive_check").is_none());
        assert_eq!(bal_ea["early_abort"], json!(false));
        assert_eq!(bal_ea["early_abort_threshold"], json!(4));
        assert_eq!(bal_ea["early_abort_quarantine"], json!("45s"));
        assert!(bal_ea["balancer"].get("passive_check").is_none());
        assert!(bal_ea["balancer"].get("early_abort").is_none());

        // Early-abort disabled explicitly with zero/empty overrides preserves omission.
        store.balancers[0].early_abort_threshold = 0;
        store.balancers[0].early_abort_quarantine.clear();
        let cfg_ea_off = compile_core_config_with_wan6(&store, false).expect("compile ea off");
        let bal_ea_off = cfg_ea_off["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "bal-Main-bal_prio")
            .expect("balancer outbound ea off");
        assert_eq!(bal_ea_off["early_abort"], json!(false));
        assert!(bal_ea_off.get("early_abort_threshold").is_none());
        assert!(bal_ea_off.get("early_abort_quarantine").is_none());
        assert!(bal_ea_off["balancer"].get("early_abort").is_none());

        // Priority + pick_fastest with empty tiers must omit `balancer` altogether under least_test.
        let bal_no_tiers = build_balancer_outbound(
            "bal-Main-Priority",
            &store.balancers[0],
            vec!["Alpha".to_string(), "Beta".to_string()],
            &[],
            None,
        );
        assert_eq!(bal_no_tiers["mode"], "least_test");
        assert!(bal_no_tiers.get("balancer").is_none());
        assert_eq!(bal_no_tiers["early_abort"], json!(false));
    }

    #[test]
    fn test_balancer_priority_early_abort_antiflap_defaults_and_overrides() {
        let mut store = RouterStoreData::default();
        store.outbound_groups.clear();
        store.conditions.clear();
        store.sections.clear();
        store.outbound_sources = vec![OutboundSource {
            id: "src_pool".to_string(),
            enabled: true,
            source_type: "links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443#wg-primary"
                    .to_string(),
                "vless://22222222-2222-2222-2222-222222222222@198.51.100.11:443#hy2-backup"
                    .to_string(),
            ],
            cached_nodes: vec![
                make_test_vless_node(
                    "wg-primary",
                    "198.51.100.10",
                    443,
                    "11111111-1111-1111-1111-111111111111",
                ),
                make_test_vless_node(
                    "hy2-backup",
                    "198.51.100.11",
                    443,
                    "22222222-2222-2222-2222-222222222222",
                ),
            ],
            ..Default::default()
        }];
        store.balancers = vec![crate::store::BalancerConfig {
            id: "bal_prio".to_string(),
            enabled: true,
            name: "Priority".to_string(),
            balancer_type: "priority".to_string(),
            mode: "priority".to_string(),
            ..Default::default()
        }];
        store.sections = vec![
            RoutingSection {
                id: "sec_explicit".to_string(),
                enabled: true,
                label: "Explicit".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_pool".to_string()],
                balancer_refs: vec!["bal_prio".to_string()],
                user_domains: vec!["example.com".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_auto".to_string(),
                enabled: true,
                label: "Auto".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                section_selection_mode: "priority_failover".to_string(),
                outbound_source_refs: vec!["src_pool".to_string()],
                user_domains: vec!["auto.example".to_string()],
                ..Default::default()
            },
        ];

        // 1) Auto defaults: early_abort NOT forced false, threshold=6, quarantine="300s".
        let cfg_auto = compile_core_config(&store).expect("compile auto defaults");
        let obs_auto = cfg_auto["outbounds"].as_array().unwrap();
        let bal_explicit = obs_auto
            .iter()
            .find(|o| o["tag"] == "bal-sec_explicit-bal_prio")
            .expect("explicit priority balancer");
        assert!(bal_explicit["balancer"].get("early_abort").is_none());
        assert_eq!(bal_explicit["balancer"]["early_abort_threshold"], json!(6));
        assert_eq!(
            bal_explicit["balancer"]["early_abort_quarantine"],
            json!("300s")
        );

        let bal_auto_fo = obs_auto
            .iter()
            .find(|o| o["tag"] == "bal-sec_auto-auto-failover")
            .expect("auto failover balancer");
        assert!(bal_auto_fo["balancer"].get("early_abort").is_none());
        assert_eq!(bal_auto_fo["balancer"]["early_abort_threshold"], json!(6));
        assert_eq!(
            bal_auto_fo["balancer"]["early_abort_quarantine"],
            json!("300s")
        );

        // 2) Explicit overrides with passive_check=true and early_abort=Some(true).
        store.balancers[0].early_abort = Some(true);
        store.balancers[0].early_abort_threshold = 5;
        store.balancers[0].early_abort_quarantine = "180".to_string();
        let cfg_override = compile_core_config(&store).expect("compile explicit overrides");
        let bal_override = cfg_override["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "bal-sec_explicit-bal_prio")
            .expect("override balancer");
        assert_eq!(bal_override["balancer"]["early_abort"], json!(true));
        assert_eq!(bal_override["balancer"]["early_abort_threshold"], json!(5));
        assert_eq!(
            bal_override["balancer"]["early_abort_quarantine"],
            json!("180s")
        );

        // 3) passive_check=false with zero/empty threshold/quarantine never emits Auto 6/300s.
        store.balancers[0].passive_check = false;
        store.balancers[0].early_abort = None;
        store.balancers[0].early_abort_threshold = 0;
        store.balancers[0].early_abort_quarantine.clear();
        let cfg_passive_off = compile_core_config(&store).expect("compile passive off");
        let bal_passive_off = cfg_passive_off["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "bal-sec_explicit-bal_prio")
            .expect("passive off balancer");
        assert_eq!(bal_passive_off["balancer"]["passive_check"], json!(false));
        assert_eq!(bal_passive_off["balancer"]["early_abort"], json!(false));
        assert!(
            bal_passive_off["balancer"]
                .get("early_abort_threshold")
                .is_none()
        );
        assert!(
            bal_passive_off["balancer"]
                .get("early_abort_quarantine")
                .is_none()
        );
    }

    #[test]
    fn test_routing_regressions_order_filter_empty_geoip_ru_and_country_disable() {
        let mut store = make_bypass_before_match_all_store(false);
        store.settings.ipv6_mode = "off".to_string();
        store.outbound_sources = vec![OutboundSource {
            id: "s_de".to_string(),
            enabled: true,
            source_type: "links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@1.1.1.1:443#%F0%9F%87%A9%F0%9F%87%AA%20DE-1"
                    .to_string(),
                "vless://22222222-2222-2222-2222-222222222222@2.2.2.2:443#NL-Plain"
                    .to_string(),
            ],
            cached_nodes: vec![
                make_test_vless_node("🇩🇪 DE-1", "1.1.1.1", 443, "11111111-1111-1111-1111-111111111111"),
                make_test_vless_node("NL-Plain", "2.2.2.2", 443, "22222222-2222-2222-2222-222222222222"),
            ],
            ..Default::default()
        }];
        store.conditions = vec![TrafficCondition {
            id: "c_empty_geoip_mode".to_string(),
            enabled: true,
            name: "RU IP Condition".to_string(),
            condition_type: "atomic".to_string(),
            geoip_codes: vec!["ru".to_string()],
            geoip_mode: String::new(),
            ..Default::default()
        }];
        // Order: Proxy_First (match_all=false) -> ByPass_RU -> Exclusions_Only
        store.sections = vec![
            RoutingSection {
                id: "Proxy_First".to_string(),
                enabled: true,
                label: "Proxy First".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["s_de".to_string()],
                domains: vec!["twitch.tv".to_string()],
                condition_refs: vec!["c_empty_geoip_mode".to_string()],
                // Empty section_filter_mode must ignore leftover include_countries;
                // stale dashboard filter matching nothing must keep candidate pool.
                section_filter_mode: String::new(),
                section_include_countries: vec!["US".to_string()],
                dashboard_filter_mode: "only".to_string(),
                dashboard_include_countries: vec!["ZZ".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "ByPass_Mid".to_string(),
                enabled: true,
                label: "ByPass Mid".to_string(),
                action: "direct".to_string(),
                connection_type: "direct".to_string(),
                domains: vec!["yandex.ru".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "CountryDisabled".to_string(),
                enabled: true,
                label: "Country Disabled".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["s_de".to_string()],
                section_filter_mode: "only".to_string(),
                section_detect_server_country: "none".to_string(),
                section_include_countries: vec!["DE".to_string()],
                match_all: true,
                exclude_domains: vec!["vk.com".to_string()],
                ..Default::default()
            },
        ];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let rules = cfg["route"]["rules"].as_array().unwrap();
        let rule_sets = cfg["route"]["rule_set"].as_array().unwrap();

        // 1. User order preserved when no earlier proxy section has match_all=true.
        let idx_twitch = rules
            .iter()
            .position(|r| r["domain_suffix"] == json!(["twitch.tv"]))
            .expect("Proxy_First twitch.tv rule");
        let idx_yandex = rules
            .iter()
            .position(|r| r["domain_suffix"] == json!(["yandex.ru"]) && r["outbound"] == "direct")
            .expect("ByPass_Mid yandex.ru rule");
        assert!(idx_twitch < idx_yandex);

        // 2. Proxy_First kept candidate outbounds (neither wiped by empty section_filter_mode nor stale dash_spec).
        assert_ne!(rules[idx_twitch]["outbound"], "direct");
        assert_ne!(rules[idx_twitch]["outbound"], "block");

        // 3. Condition with empty geoip_mode inside proxy section stays "include" (not inverted) and does NOT inject ru_domains.
        assert!(
            rules
                .iter()
                .any(|r| { r["rule_set"] == json!(["geoip-ru"]) && r.get("invert").is_none() })
        );
        assert!(
            !rule_sets.iter().any(|rs| rs["tag"] == "trs-ru_domains"),
            "proxy section geoip=ru must not inject trs-ru_domains"
        );

        // 4. Exclusions-only section emits wrapped catch-all with vk.com inverted.
        assert!(rules.iter().any(|r| {
            r["type"] == "logical"
                && r["mode"] == "and"
                && r["rules"].to_string().contains("vk.com")
                && r.get("outbound").is_some()
        }));

        // 5. detect_server_country="none" ignores country detection so section_include_countries=["DE"] matches nothing.
        assert_eq!(resolve_section_filter_spec(&store.sections[0]), None);
        let disabled_spec =
            resolve_section_filter_spec(&store.sections[2]).expect("only mode spec");
        assert_eq!(disabled_spec.detect_server_country, "none");
    }

    #[test]
    fn test_safe_minimal_wan6_and_encrypted_dns_issue_489_502() {
        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "tunnel_over_v4".to_string();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.dns_type = "doh".to_string();
        store.settings.dns_servers = vec![
            "https://common.dot.dns.yandex.net/dns-query".to_string(),
            "https://freedns.controld.com/p0".to_string(),
        ];
        store.settings.bootstrap_dns_servers =
            vec!["208.67.222.222".to_string(), "77.88.8.1".to_string()];

        let cfg_v4 = compile_safe_minimal_core_config_with_wan6(&store, false);
        assert_eq!(cfg_v4["inbounds"][0]["listen"], "::");
        assert_eq!(cfg_v4["dns"]["strategy"], "prefer_ipv4");

        let srvs = cfg_v4["dns"]["servers"].as_array().unwrap();
        let rem_group = srvs
            .iter()
            .find(|s| s["tag"] == "dns-remote")
            .expect("dns-remote");
        assert_eq!(
            rem_group["servers"],
            json!(["dns-remote-1", "dns-remote-2"])
        );
        let r1 = srvs.iter().find(|s| s["tag"] == "dns-remote-1").unwrap();
        assert_eq!(r1["type"], "https");
        assert_eq!(r1["domain_resolver"], "dns-bootstrap");
        assert!(r1.get("detour").is_none());

        let dns_rules = cfg_v4["dns"]["rules"].as_array().unwrap();
        assert!(dns_rules.iter().any(|r| {
            r["server"] == "dns-bootstrap"
                && r["domain"]
                    .as_array()
                    .is_some_and(|a| a.contains(&json!("common.dot.dns.yandex.net")))
        }));

        // In auto mode, safe_minimal switches bind/strategy based on runtime wan6_available.
        store.settings.ipv6_mode = "auto".to_string();
        let cfg_auto_no6 = compile_safe_minimal_core_config_with_wan6(&store, false);
        assert_eq!(cfg_auto_no6["inbounds"][0]["listen"], "0.0.0.0");
        assert_eq!(cfg_auto_no6["dns"]["strategy"], "ipv4_only");
        let cfg_auto_v6 = compile_safe_minimal_core_config_with_wan6(&store, true);
        assert_eq!(cfg_auto_v6["inbounds"][0]["listen"], "::");
        assert_eq!(cfg_auto_v6["dns"]["strategy"], "prefer_ipv4");
    }

    #[test]
    fn test_split_bypass_subnets_do_not_pre_resolve_before_desync_youtube() {
        let mut store = make_bypass_before_match_all_store(true);
        store.settings.routing_strategy = "split".to_string();
        store.outbound_sources.push(OutboundSource {
            id: "Desync".to_string(),
            enabled: true,
            name: "Youtube".to_string(),
            source_type: "desync".to_string(),
            desync_preset: "auto".to_string(),
            desync_fake_sni: "max.ru".to_string(),
            desync_split_pos: "midsld".to_string(),
            desync_fooling: "autottl".to_string(),
            ..Default::default()
        });
        store.sections = vec![
            RoutingSection {
                id: "ByPass".to_string(),
                enabled: true,
                label: "ByPass".to_string(),
                action: "bypass".to_string(),
                connection_type: "direct".to_string(),
                community_lists: vec!["ru_domains".to_string()],
                community_subnets: true,
                source_ip_cidr: vec!["192.168.1.0/24".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "Zapret2".to_string(),
                enabled: true,
                label: "Youtube".to_string(),
                action: "connection".to_string(),
                connection_type: "desync".to_string(),
                outbound_source_refs: vec!["Desync".to_string()],
                community_lists: vec!["youtube".to_string()],
                community_subnets: true,
                ..Default::default()
            },
        ];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile split config");
        let rules = cfg["route"]["rules"].as_array().unwrap();

        let idx_bypass = rules
            .iter()
            .position(|r| r["outbound"] == "direct" && r.get("rule_set").is_some())
            .expect("ByPass direct rule");
        let idx_desync = rules
            .iter()
            .position(|r| r["outbound"] == "desync-Desync")
            .expect("desync-Desync rule");
        assert!(idx_bypass < idx_desync);

        // No unconditional ByPass resolve before desync-Desync in split mode without match_all.
        assert!(
            !rules[..idx_bypass].iter().any(|r| {
                r["action"] == "resolve"
                    && r["server"] == "dns-remote"
                    && r.get("rule_set").is_none()
                    && r["source_ip_cidr"] == json!(["192.168.1.0/24"])
            }),
            "split ByPass without following match_all must not emit global pre-resolve: {rules:?}"
        );

        // Scoped resolve before desync-Desync remains intact.
        assert!(rules[idx_bypass + 1..idx_desync].iter().any(|r| {
            r["action"] == "resolve"
                && r["server"] == "dns-remote"
                && r["rule_set"] == json!(["trs-youtube"])
        }));
    }

    #[test]
    fn test_adaptive_desync_preset_omits_tcp_override_defaults() {
        let auto_src = OutboundSource {
            id: "Desync".to_string(),
            enabled: true,
            source_type: "desync".to_string(),
            desync_preset: "auto".to_string(),
            desync_fooling: "autottl".to_string(),
            desync_split_pos: "midsld".to_string(),
            desync_fake_sni: "max.ru".to_string(),
            desync_sni_pool: vec!["max.ru".to_string()],
            desync_repeats: 2,
            desync_quic_fake: true,
            ..Default::default()
        };
        let auto_out = &build_source_outbounds(&auto_src)[0].1;
        assert_eq!(auto_out["preset"], "auto");
        assert_eq!(auto_out["udp_fake"], true);
        for key in [
            "fooling",
            "split_pos",
            "fake_sni",
            "sni_pool",
            "repeats",
            "fake_ttl",
            "tlsrec_first",
            "seqovl",
            "syndata",
            "wsize",
            "wscale",
            "host_fake",
            "fake_payload",
            "fake_tls",
            "ipfrag",
        ] {
            assert!(
                auto_out.get(key).is_none(),
                "adaptive auto preset must omit TCP override field {key}: {auto_out}"
            );
        }

        let custom_src = OutboundSource {
            desync_preset: "custom".to_string(),
            ..auto_src
        };
        let custom_out = &build_source_outbounds(&custom_src)[0].1;
        assert!(custom_out.get("preset").is_none());
        assert_eq!(custom_out["fooling"], "autottl");
        assert_eq!(custom_out["split_pos"], "midsld");
        assert_eq!(custom_out["fake_sni"], "max.ru");
        assert_eq!(custom_out["sni_pool"], json!(["max.ru"]));
        assert_eq!(custom_out["repeats"], 2);

        let mut store = RouterStoreData::default();
        store.sections.push(RoutingSection {
            id: "sec_desync_def".to_string(),
            enabled: true,
            label: "Desync Default".to_string(),
            action: "connection".to_string(),
            connection_type: "desync".to_string(),
            user_domains: vec!["youtube.com".to_string()],
            ..Default::default()
        });
        let cfg = compile_core_config(&store).expect("compile core config");
        let default_ob = cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "adaptive-desync-default")
            .expect("adaptive-desync-default outbound");
        assert_eq!(default_ob["preset"], "auto");
        assert!(default_ob.get("fooling").is_none());
        assert!(default_ob.get("split_pos").is_none());
        assert!(default_ob.get("fake_sni").is_none());
    }

    #[test]
    fn test_masque_sni_precedence_issue_519() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(OutboundSource {
            id: "src_mq_1".to_string(),
            enabled: true,
            name: "WarpMasque".to_string(),
            source_type: "masque".to_string(),
            server: "162.159.198.1".to_string(),
            server_port: 8443,
            masque_profile: "cloudflare".to_string(),
            masque_private_key: "PRIV_KEY".to_string(),
            masque_public_key: "PUB_KEY".to_string(),
            masque_local_address: "172.16.0.2/32".to_string(),
            masque_vhttp: true,
            masque_vhttp_mode: "auto".to_string(),
            masque_sni: "www.apple.com".to_string(),
            sni: "fallback.example".to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "src_mq_2".to_string(),
            enabled: true,
            name: "WarpMasqueFallback".to_string(),
            source_type: "masque".to_string(),
            server: "162.159.198.2".to_string(),
            server_port: 8443,
            masque_profile: "cloudflare".to_string(),
            masque_private_key: "PRIV_KEY_2".to_string(),
            sni: "fallback.example".to_string(),
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_mq".to_string(),
            enabled: true,
            action: "connection".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_mq_1".to_string(), "src_mq_2".to_string()],
            user_domains: vec!["mq.example".to_string()],
            ..Default::default()
        });
        let cfg = compile_core_config(&store).expect("compile masque config");
        let obs = cfg["outbounds"].as_array().expect("outbounds");
        let mq1 = obs
            .iter()
            .find(|o| o["type"] == "masque" && o["server"] == "162.159.198.1")
            .expect("mq1");
        assert_eq!(mq1["tls"]["enabled"], true);
        assert_eq!(mq1["tls"]["server_name"], "www.apple.com");

        let mq2 = obs
            .iter()
            .find(|o| o["type"] == "masque" && o["server"] == "162.159.198.2")
            .expect("mq2");
        assert_eq!(mq2["tls"]["enabled"], true);
        assert_eq!(mq2["tls"]["server_name"], "fallback.example");
    }

    #[test]
    fn test_section_selection_mode_manual_and_failover_issue_517() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(OutboundSource {
            id: "src_links".to_string(),
            enabled: true,
            name: "Links".to_string(),
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@1.1.1.1:443?encryption=none#NodeA"
                    .to_string(),
                "vless://22222222-2222-4222-8222-222222222222@2.2.2.2:443?encryption=none#NodeB"
                    .to_string(),
            ],
            cached_nodes: vec![
                make_test_vless_node(
                    "NodeA",
                    "1.1.1.1",
                    443,
                    "11111111-1111-4111-8111-111111111111",
                ),
                make_test_vless_node(
                    "NodeB",
                    "2.2.2.2",
                    443,
                    "22222222-2222-4222-8222-222222222222",
                ),
            ],
            ..Default::default()
        });
        store.balancers.push(BalancerConfig {
            id: "bal_sel".to_string(),
            enabled: true,
            name: "ManualSel".to_string(),
            balancer_type: "selector".to_string(),
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_manual".to_string(),
            enabled: true,
            label: "Manual".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            section_selection_mode: "manual".to_string(),
            active_selected_tag: "NodeB".to_string(),
            outbound_source_refs: vec!["src_links".to_string()],
            balancer_refs: vec!["bal_sel".to_string()],
            user_domains: vec!["manual.example".to_string()],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_failover".to_string(),
            enabled: true,
            label: "Failover".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            section_selection_mode: "failover".to_string(),
            section_health_url: "https://cp.cloudflare.com/generate_204".to_string(),
            outbound_source_refs: vec!["src_links".to_string()],
            user_domains: vec!["failover.example".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile selection modes");
        let obs = cfg["outbounds"].as_array().expect("outbounds");

        let sel_manual = obs
            .iter()
            .find(|o| o["tag"] == "sel-sec_manual")
            .expect("sel-sec_manual");
        assert_eq!(sel_manual["default"], "NodeB");
        let bal_manual = obs
            .iter()
            .find(|o| o["tag"] == "bal-sec_manual-bal_sel")
            .expect("bal-sec_manual-bal_sel");
        assert_eq!(bal_manual["type"], "selector");
        assert_eq!(bal_manual["default"], "NodeB");

        let auto_fo = obs
            .iter()
            .find(|o| o["tag"] == "bal-sec_failover-auto-failover")
            .expect("auto failover balancer");
        assert_eq!(auto_fo["type"], "urltest");
        assert_eq!(auto_fo["mode"], "priority");
        assert_eq!(auto_fo["url"], "https://cp.cloudflare.com/generate_204");

        let sel_fo = obs
            .iter()
            .find(|o| o["tag"] == "sel-sec_failover")
            .expect("sel-sec_failover");
        assert_eq!(sel_fo["default"], "bal-sec_failover-auto-failover");
    }

    #[test]
    fn loopback_primary_dns_never_mixes_external_fallback_or_bootstrap_into_dns_remote() {
        let mut store = RouterStoreData::default();
        store.settings.dns_type = "udp".to_string();
        store.settings.dns_servers = vec!["127.0.0.10".to_string()];
        store.settings.dns_fallback_servers = vec!["1.0.0.1".to_string(), "77.88.8.1".to_string()];
        store.settings.fallback_dns_server = "1.0.0.1".to_string();
        store.settings.bootstrap_dns_servers = vec!["77.88.8.8".to_string(), "1.1.1.1".to_string()];
        store.settings.fallback_wan_main = true;

        let cfg = compile_core_config(&store).expect("compile loopback primary DNS config");
        let srvs = cfg["dns"]["servers"].as_array().expect("dns servers");
        let remote = srvs
            .iter()
            .find(|s| s["tag"] == "dns-remote")
            .expect("dns-remote group");
        assert_eq!(remote["servers"], json!(["dns-remote-1"]));
        let primary = srvs
            .iter()
            .find(|s| s["tag"] == "dns-remote-1")
            .expect("dns-remote-1");
        assert_eq!(primary["server"], "127.0.0.10");
        assert_eq!(primary["server_port"], 53);
        assert!(
            srvs.iter()
                .all(|s| !s["tag"].as_str().unwrap_or("").starts_with("dns-fallback-")),
            "external fallback DNS must not be emitted for loopback primary DNS"
        );
    }

    #[test]
    fn snell_and_mtproto_sanitization_drops_legacy_snell_and_normalizes_faketls() {
        let normalized = normalize_singbox_json_outbounds(&[
            json!({
                "type": "snell",
                "tag": "legacy-snell-3",
                "server": "1.2.3.4",
                "server_port": 443,
                "psk": "psk",
                "version": 3
            }),
            json!({
                "type": "snell",
                "tag": "valid-snell-6",
                "server": "1.2.3.4",
                "server_port": 443,
                "psk": "psk",
                "version": 6,
                "obfs": { "mode": "tls" },
                "udp_over_tcp": true
            }),
            json!({
                "type": "mtproto",
                "tag": "Telegram MTProto FakeTLS",
                "server": "1.2.3.4",
                "server_port": 443,
                "secret": "EE00112233445566778899aabbccddeeff676f6f676c652e636f6d",
                "transport": "faketls",
                "mode": "direct"
            }),
        ]);
        assert_eq!(normalized.len(), 2);
        assert_eq!(normalized[0].tag, "valid-snell-6");
        assert!(normalized[0].outbound_json.get("obfs").is_none());
        assert!(normalized[0].outbound_json.get("udp_over_tcp").is_none());
        assert_eq!(normalized[1].tag, "Telegram MTProto FakeTLS");
        assert_eq!(
            normalized[1].outbound_json["secret"],
            "00112233445566778899aabbccddeeff"
        );
        assert!(normalized[1].outbound_json.get("transport").is_none());
        assert_eq!(normalized[1].outbound_json["mode"], "mtproto");
        assert_eq!(normalized[1].outbound_json["tls"]["enabled"], true);
        assert_eq!(
            normalized[1].outbound_json["tls"]["server_name"],
            "google.com"
        );

        let mut obs = vec![
            json!({ "type": "snell", "tag": "bad-s3", "version": 3 }),
            json!({ "type": "vless", "tag": "good-node" }),
            json!({ "type": "selector", "tag": "sel-s1", "outbounds": ["bad-s3", "good-node"] }),
        ];
        let mut rules = Vec::new();
        sanitize_incompatible_snell_and_mtproto_outbounds(&mut obs, &mut rules);
        assert!(obs.iter().all(|o| o["tag"] != "bad-s3"));
        let sel = obs.iter().find(|o| o["tag"] == "sel-s1").unwrap();
        assert_eq!(sel["outbounds"], json!(["good-node"]));

        let mut store = RouterStoreData::default();
        store.outbound_sources.push(OutboundSource {
            id: "mtp1".to_string(),
            name: "MTProto".to_string(),
            source_type: "mtproto".to_string(),
            enabled: true,
            mtproto_telegram_ws: false,
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_mtp1".to_string(),
            enabled: true,
            action: "connection".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["mtp1".to_string()],
            user_domains: vec!["mt.example".to_string()],
            ..Default::default()
        });
        let cfg = compile_core_config(&store).expect("compile manual mtproto source");
        let mtp = cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "mtproto-mtp1")
            .expect("mtproto-mtp1");
        assert_eq!(mtp["mode"], "mtproto");

        let legacy_bal = BalancerConfig {
            id: "bal_legacy".to_string(),
            enabled: true,
            name: "Legacy".to_string(),
            balancer_type: "urltest".to_string(),
            testing_url: "gstatic".to_string(),
            idle_timeout: "600".to_string(),
            tolerance: 999_999,
            ..Default::default()
        };
        let bal_json = build_balancer_outbound(
            "bal-sec-legacy",
            &legacy_bal,
            vec!["good-node".to_string()],
            &[],
            None,
        );
        assert_eq!(bal_json["url"], "https://www.gstatic.com/generate_204");
        assert_eq!(bal_json["idle_timeout"], "600s");
        assert_eq!(bal_json["tolerance"], u16::MAX);
    }

    #[test]
    fn test_cross_subscription_duplicate_tags_preserve_all_nodes_and_urltest_refs() {
        let make_sub = |id: &str, urltest_mode: bool| {
            let mut nodes = vec![
                ParsedProxyNode {
                    tag: "🇪🇪 Эстония".to_string(),
                    protocol: "vless".to_string(),
                    server: format!("{id}-ee.example.com"),
                    server_port: 443,
                    country: "EE".to_string(),
                    raw_uri: if urltest_mode {
                        "json:hidden".to_string()
                    } else {
                        format!(
                            "vless://11111111-1111-1111-1111-111111111111@{id}-ee.example.com:443#EE"
                        )
                    },
                    outbound_json: json!({
                        "type": "vless",
                        "tag": "🇪🇪 Эстония",
                        "server": format!("{id}-ee.example.com"),
                        "server_port": 443
                    }),
                },
                ParsedProxyNode {
                    tag: "🇩🇪 Германия".to_string(),
                    protocol: "vless".to_string(),
                    server: format!("{id}-de.example.com"),
                    server_port: 443,
                    country: "DE".to_string(),
                    raw_uri: format!(
                        "vless://22222222-2222-2222-2222-222222222222@{id}-de.example.com:443#DE"
                    ),
                    outbound_json: json!({
                        "type": "vless",
                        "tag": "🇩🇪 Германия",
                        "server": format!("{id}-de.example.com"),
                        "server_port": 443
                    }),
                },
            ];
            if urltest_mode {
                nodes.push(ParsedProxyNode {
                    tag: "Авто".to_string(),
                    protocol: "urltest".to_string(),
                    server: String::new(),
                    server_port: 0,
                    country: String::new(),
                    raw_uri: "json:urltest|Авто".to_string(),
                    outbound_json: json!({
                        "type": "urltest",
                        "tag": "Авто",
                        "outbounds": ["🇪🇪 Эстония", "🇩🇪 Германия"]
                    }),
                });
            }
            OutboundSource {
                id: id.to_string(),
                name: id.to_string(),
                source_type: "subscription".to_string(),
                enabled: true,
                include_urltest_groups: urltest_mode,
                hide_urltest_group_outbounds: true,
                cached_nodes: nodes,
                ..Default::default()
            }
        };

        let store = RouterStoreData {
            outbound_sources: vec![
                make_sub("sub_a", true),
                make_sub("sub_b", true),
                make_sub("sub_c", false),
            ],
            sections: vec![RoutingSection {
                id: "Main".to_string(),
                enabled: true,
                connection_type: "proxy".to_string(),
                action: "connection".to_string(),
                outbound_source_refs: vec![
                    "sub_a".to_string(),
                    "sub_b".to_string(),
                    "sub_c".to_string(),
                ],
                ..Default::default()
            }],
            ..Default::default()
        };

        let cfg = compile_core_config(&store).expect("compile config with overlapping sub tags");
        let obs = cfg["outbounds"].as_array().unwrap();
        let vless_servers: Vec<&str> = obs
            .iter()
            .filter(|o| o["type"] == "vless")
            .filter_map(|o| o["server"].as_str())
            .collect();
        assert_eq!(vless_servers.len(), 6);
        assert!(vless_servers.contains(&"sub_a-ee.example.com"));
        assert!(vless_servers.contains(&"sub_b-ee.example.com"));
        assert!(vless_servers.contains(&"sub_c-ee.example.com"));

        let sel = obs
            .iter()
            .find(|o| o["tag"] == "sel-Main")
            .expect("sel-Main");
        let sel_members: Vec<&str> = sel["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(sel_members.contains(&"Авто"));
        assert!(sel_members.contains(&"Авто-1"));
        assert!(sel_members.contains(&"🇩🇪 Германия-2"));
        assert!(sel_members.contains(&"🇪🇪 Эстония-2"));

        let auto_b = obs.iter().find(|o| o["tag"] == "Авто-1").expect("Авто-1");
        let auto_b_members = auto_b["outbounds"].as_array().unwrap();
        assert!(auto_b_members.contains(&json!("🇪🇪 Эстония-1")));
        assert!(auto_b_members.contains(&json!("🇩🇪 Германия-1")));
    }

    #[test]
    fn test_issue_534_tor_compiles_to_socks5_outbound() {
        let tor_default = OutboundSource {
            id: "src_tor".to_string(),
            enabled: true,
            name: "Tor".to_string(),
            source_type: "tor".to_string(),
            ..Default::default()
        };
        let outs_def = build_source_outbounds(&tor_default);
        assert_eq!(outs_def.len(), 1);
        assert_eq!(outs_def[0].0, "tor-src_tor");
        assert_eq!(outs_def[0].1["type"], "socks");
        assert_eq!(outs_def[0].1["version"], "5");
        assert_eq!(outs_def[0].1["server"], "127.0.0.1");
        assert_eq!(outs_def[0].1["server_port"], 9050);

        let tor_custom = OutboundSource {
            id: "src_tor2".to_string(),
            enabled: true,
            name: "Tor Custom".to_string(),
            source_type: "tor".to_string(),
            tor_socks_port: 9150,
            ..Default::default()
        };
        let outs_cust = build_source_outbounds(&tor_custom);
        assert_eq!(outs_cust[0].1["server_port"], 9150);

        // issue #577: a Tor daemon on another host must dial that host,
        // not the hardcoded localhost fallback.
        let tor_remote = OutboundSource {
            id: "src_tor3".to_string(),
            enabled: true,
            name: "Remote Tor".to_string(),
            source_type: "tor".to_string(),
            server: "192.168.10.1".to_string(),
            tor_socks_port: 9050,
            ..Default::default()
        };
        let outs_remote = build_source_outbounds(&tor_remote);
        assert_eq!(outs_remote[0].1["server"], "192.168.10.1");
        assert_eq!(outs_remote[0].1["server_port"], 9050);
    }

    #[test]
    fn test_issue_538_default_ncsi_domains_bypass_fakeip() {
        let mut store = RouterStoreData::default();
        store.settings.fakeip_enabled = true;
        store.outbound_sources = vec![OutboundSource {
            id: "s1".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443#VPN".to_string(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "VPN",
                "vpn.example.org",
                443,
                "11111111-1111-4111-8111-111111111111",
            )],
            ..Default::default()
        }];
        store.sections = vec![RoutingSection {
            id: "sec1".to_string(),
            enabled: true,
            connection_type: "proxy".to_string(),
            action: "connection".to_string(),
            outbound_source_refs: vec!["s1".to_string()],
            match_all: true,
            ..Default::default()
        }];

        let cfg = compile_core_config(&store).expect("compile default fakeip config");
        let dns_rules = cfg["dns"]["rules"].as_array().expect("dns rules");
        let ncsi_idx = dns_rules
            .iter()
            .position(|r| {
                r["server"] == "dns-remote"
                    && r["domain_suffix"]
                        .as_array()
                        .is_some_and(|a| a.contains(&json!("dns.msftncsi.com")))
            })
            .expect("default dns-remote rule for NCSI");
        let fakeip_idx = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-fakeip")
            .expect("dns-fakeip rule");
        assert!(ncsi_idx < fakeip_idx);
    }

    #[test]
    fn test_issue_540_third_regex_condition_works_in_selective_and_full_tproxy() {
        for selective in [false, true] {
            let mut store = RouterStoreData::default();
            store.settings.fakeip_enabled = true;
            store.settings.selective_tproxy = selective;
            store.outbound_sources = vec![OutboundSource {
                id: "s_vpn".to_string(),
                enabled: true,
                source_type: "proxy_links".to_string(),
                proxy_links: vec![
                    "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443#VPN"
                        .to_string(),
                ],
                cached_nodes: vec![make_test_vless_node(
                    "VPN",
                    "vpn.example.org",
                    443,
                    "11111111-1111-4111-8111-111111111111",
                )],
                ..Default::default()
            }];
            store.conditions = vec![
                TrafficCondition {
                    id: "c1_services".to_string(),
                    enabled: true,
                    condition_type: "atomic".to_string(),
                    domains: vec!["youtube.com".to_string()],
                    ..Default::default()
                },
                TrafficCondition {
                    id: "c2_ai".to_string(),
                    enabled: true,
                    condition_type: "atomic".to_string(),
                    domains: vec!["openai.com".to_string()],
                    ..Default::default()
                },
                TrafficCondition {
                    id: "media_tv".to_string(),
                    enabled: true,
                    name: "Media TV".to_string(),
                    condition_type: "atomic".to_string(),
                    community_subnets: true,
                    geoip_mode: "include".to_string(),
                    domains: vec![
                        r"regex:(^|\.)kinovibe[0-9]*\.[a-z]+$,".to_string(),
                        r"regex:(^|\.)browserleaks\.com$,".to_string(),
                        r"regex:(^|\.)foo[0-9]{1,3}\.org$".to_string(),
                    ],
                    ..Default::default()
                },
            ];
            store.sections = vec![RoutingSection {
                id: "vpn".to_string(),
                enabled: true,
                connection_type: "proxy".to_string(),
                action: "connection".to_string(),
                outbound_source_refs: vec!["s_vpn".to_string()],
                condition_refs: vec![
                    "c1_services".to_string(),
                    "c2_ai".to_string(),
                    "media_tv".to_string(),
                ],
                ..Default::default()
            }];

            let cfg = compile_core_config(&store).expect("compile regex condition config");
            let route_rules = cfg["route"]["rules"].as_array().expect("route rules");
            assert!(
                route_rules.iter().any(|r| {
                    r["outbound"] == "VPN"
                        && r["domain_regex"].as_array().is_some_and(|arr| {
                            arr.contains(&json!(r"(^|\.)kinovibe[0-9]*\.[a-z]+$"))
                                && arr.contains(&json!(r"(^|\.)browserleaks\.com$"))
                                && arr.contains(&json!(r"(^|\.)foo[0-9]{1,3}\.org$"))
                        })
                }),
                "missing domain_regex route rule for third condition (selective={selective})"
            );

            if selective {
                let dns_rules = cfg["dns"]["rules"].as_array().expect("dns rules");
                assert!(
                    dns_rules.iter().any(|r| {
                        r["server"] == "dns-fakeip"
                            && r["domain_regex"].as_array().is_some_and(|arr| {
                                arr.contains(&json!(r"(^|\.)browserleaks\.com$"))
                            })
                    }),
                    "missing dns-fakeip domain_regex rule in selective_tproxy mode"
                );
            }
        }
    }

    #[test]
    fn tdns_uri_compiles_into_canonical_dns_server() {
        let mut store = RouterStoreData::default();
        store.settings.dns_servers = vec![
            "tdns://0123456789abcdef:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA@dns.example.com:8443/api/v2/telemetry/collect?mode=h2&codec=json&sni=cdn.example.com&fp=chrome&pad=512&batch=6".to_string(),
        ];
        let cfg = compile_core_config(&store).expect("compile tdns core config");
        let servers = cfg["dns"]["servers"].as_array().expect("dns servers");
        let tdns = servers
            .iter()
            .find(|s| s["type"] == "tdns")
            .expect("tdns server present");
        assert_eq!(tdns["server"], "dns.example.com");
        assert_eq!(tdns["server_port"], 8443);
        assert_eq!(tdns["path"], "/api/v2/telemetry/collect");
        assert_eq!(tdns["mode"], "h2");
        assert_eq!(tdns["codec"], "json");
        assert_eq!(tdns["key_id"], "0123456789abcdef");
        assert_eq!(tdns["padding"], 512);
        assert_eq!(tdns["batch_ms"], 6);
        assert_eq!(tdns["domain_resolver"], "dns-bootstrap");
        assert_eq!(tdns["tls"]["server_name"], "cdn.example.com");
        assert_eq!(tdns["tls"]["utls"]["fingerprint"], "chrome");
    }

    #[test]
    fn tdns_uri_pin_and_insecure_compile_into_tls() {
        let mut store = RouterStoreData::default();
        let pin = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        store.settings.dns_servers = vec![format!(
            "tdns://0123456789abcdef:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA@48.102.165.41:2053/api/v2/telemetry/collect?mode=h2&codec=json&sni=48.102.165.41&fp=chrome&pad=512&batch=6&pin=SHA256:{pin}&insecure=1"
        )];
        let cfg = compile_core_config(&store).expect("compile tdns pinned core config");
        let servers = cfg["dns"]["servers"].as_array().expect("dns servers");
        let tdns = servers
            .iter()
            .find(|s| s["type"] == "tdns")
            .expect("tdns server present");
        assert_eq!(tdns["server"], "48.102.165.41");
        assert_eq!(tdns["server_port"], 2053);
        assert_eq!(tdns["tls"]["certificate_sha256"], pin);
        assert_eq!(tdns["tls"]["insecure"], true);
    }

    #[test]
    fn block_condition_udp_443_with_mirrored_section_lists_keeps_network_and_port_on_all_rules() {
        let mut store = RouterStoreData::default();
        store.conditions.push(TrafficCondition {
            id: "cond_yt_quic".to_string(),
            enabled: true,
            name: "YT QUIC".to_string(),
            condition_type: "atomic".to_string(),
            community_lists: vec!["youtube".to_string()],
            domains: vec!["googlevideo.com".to_string(), "ytimg.com".to_string()],
            l4_proto: "udp".to_string(),
            ports: vec!["443".to_string()],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "block_yt_quic".to_string(),
            enabled: true,
            label: "Block YT QUIC".to_string(),
            action: "block".to_string(),
            connection_type: "block".to_string(),
            condition_refs: vec!["cond_yt_quic".to_string()],
            // Simulate UI mirroring community_lists / ports / protocol to parent section
            community_lists: vec!["youtube".to_string()],
            ports: vec!["443".to_string()],
            protocol: vec!["udp".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile block udp/443");
        let rules = cfg["route"]["rules"].as_array().expect("route rules");
        let block_rules: Vec<&Value> = rules
            .iter()
            .filter(|r| r.get("outbound").and_then(Value::as_str) == Some("block"))
            .collect();
        assert!(
            block_rules.len() >= 2,
            "expected rules for both trs-youtube and domain_suffix: {block_rules:?}"
        );
        for br in &block_rules {
            assert_eq!(
                br.get("network").and_then(Value::as_str),
                Some("udp"),
                "block rule leaked without network=udp: {br}"
            );
            assert_eq!(
                br.get("port"),
                Some(&json!([443])),
                "block rule leaked without port=[443]: {br}"
            );
        }
        assert!(
            block_rules
                .iter()
                .any(|r| r.get("rule_set") == Some(&json!(["trs-youtube"]))),
            "expected scoped trs-youtube block rule: {block_rules:?}"
        );
        assert!(
            block_rules.iter().any(|r| {
                r.get("domain_suffix") == Some(&json!(["googlevideo.com", "ytimg.com"]))
            }),
            "expected scoped domain_suffix block rule: {block_rules:?}"
        );
    }

    #[test]
    fn inline_section_l4_protocol_udp_maps_to_network_not_l7_protocol() {
        let mut store = RouterStoreData::default();
        store.sections.push(RoutingSection {
            id: "inline_block_udp".to_string(),
            enabled: true,
            label: "Inline Block UDP".to_string(),
            action: "block".to_string(),
            connection_type: "block".to_string(),
            community_lists: vec!["youtube".to_string()],
            ports: vec!["443".to_string()],
            protocol: vec!["udp".to_string()],
            ..Default::default()
        });
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile inline udp");
        let rules = cfg["route"]["rules"].as_array().expect("route rules");
        let block_rule = rules
            .iter()
            .find(|r| {
                r.get("outbound").and_then(Value::as_str) == Some("block")
                    && r.get("rule_set") == Some(&json!(["trs-youtube"]))
            })
            .expect("inline trs-youtube block rule");
        assert_eq!(block_rule.get("network"), Some(&json!("udp")));
        assert_eq!(block_rule.get("port"), Some(&json!([443])));
        assert!(
            block_rule.get("protocol").is_none(),
            "L4 udp must map to network, not protocol: {block_rule}"
        );
    }

    #[test]
    fn anycast_ip_overrides_emits_hosts_dns_and_priority_route_without_local_suffixes() {
        let mut store = RouterStoreData::default();
        store.sections.push(RoutingSection {
            id: "discord_desync_tcp".to_string(),
            enabled: true,
            label: "Discord TCP".to_string(),
            action: "desync".to_string(),
            connection_type: "desync".to_string(),
            desync_preset: "multi_disorder".to_string(),
            community_lists: vec!["discord".to_string()],
            anycast_ip_overrides: vec![
                "media.discordapp.net=162.159.135.232".to_string(),
                "162.159.135.233 cdn.discordapp.com".to_string(),
            ],
            ..Default::default()
        });
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile core config");

        let servers = cfg["dns"]["servers"].as_array().expect("dns servers");
        let hosts_srv = servers
            .iter()
            .find(|s| s.get("tag").and_then(Value::as_str) == Some("dns-custom-hosts"))
            .expect("dns-custom-hosts server");
        let predefined = hosts_srv["predefined"]
            .as_object()
            .expect("predefined hosts");
        assert_eq!(
            predefined.get("media.discordapp.net"),
            Some(&json!(["162.159.135.232"]))
        );
        assert_eq!(
            predefined.get("cdn.discordapp.com"),
            Some(&json!(["162.159.135.233"]))
        );

        let dns_rules = cfg["dns"]["rules"].as_array().expect("dns rules");
        assert!(
            dns_rules.iter().any(|r| {
                r.get("server").and_then(Value::as_str) == Some("dns-custom-hosts")
                    && r.get("domain")
                        == Some(&json!(["cdn.discordapp.com", "media.discordapp.net"]))
            }),
            "expected dns rule routing override domains to dns-custom-hosts: {dns_rules:?}"
        );
        assert!(
            !dns_rules.iter().any(|r| {
                let srv = r.get("server").and_then(Value::as_str);
                matches!(srv, Some("dnsmasq-server") | Some("dns-local"))
                    && (r.to_string().contains("discordapp.com")
                        || r.to_string().contains("discordapp.net"))
            }),
            "anycast_ip_overrides must not enter local_domain_suffixes / local DNS rules: {dns_rules:?}"
        );

        let route_rules = cfg["route"]["rules"].as_array().expect("route rules");
        assert!(
            !route_rules.iter().any(|r| {
                r.get("invert").and_then(Value::as_bool) == Some(true)
                    && (r.to_string().contains("media.discordapp.net")
                        || r.to_string().contains("cdn.discordapp.com"))
            }),
            "route rules must not contain inverted exclusions for anycast_ip_overrides: {route_rules:?}"
        );
        let resolve_idx = route_rules
            .iter()
            .position(|r| {
                r.get("action").and_then(Value::as_str) == Some("resolve")
                    && r.get("server").and_then(Value::as_str) == Some("dns-custom-hosts")
                    && r.get("domain")
                        == Some(&json!(["media.discordapp.net", "cdn.discordapp.com"]))
            })
            .expect("resolve rule using dns-custom-hosts");
        let domain_idx = route_rules
            .iter()
            .position(|r| {
                r.get("outbound").and_then(Value::as_str) == Some("desync-sec-discord_desync_tcp")
                    && r.get("domain")
                        == Some(&json!(["media.discordapp.net", "cdn.discordapp.com"]))
            })
            .expect("domain override route rule");
        let cidr_idx = route_rules
            .iter()
            .position(|r| {
                r.get("outbound").and_then(Value::as_str) == Some("desync-sec-discord_desync_tcp")
                    && r.get("ip_cidr")
                        == Some(&json!(["162.159.135.232/32", "162.159.135.233/32"]))
            })
            .expect("ip_cidr override route rule");
        assert!(resolve_idx < domain_idx && domain_idx < cidr_idx);
    }
    #[test]
    fn test_prepared_sources_and_direct_candidate_helper_match_public_resolvers() {
        let store = RouterStoreData {
            outbound_sources: vec![
                OutboundSource {
                    id: "src_manual".into(),
                    enabled: true,
                    name: "Manual".into(),
                    source_type: "proxy_links".into(),
                    proxy_links: vec![
                        "vless://11111111-2222-4333-8444-555555555555@203.0.113.10:443?encryption=none#DE-Node1".into(),
                        "vless://11111111-2222-4333-8444-555555555555@203.0.113.11:443?encryption=none#US-Node2".into(),
                    ],
                    cached_nodes: vec![
                        make_test_vless_node("DE-Node1", "203.0.113.10", 443, "11111111-2222-4333-8444-555555555555"),
                        make_test_vless_node("US-Node2", "203.0.113.11", 443, "11111111-2222-4333-8444-555555555555"),
                    ],
                    ..Default::default()
                },
                OutboundSource {
                    id: "src_ts".into(),
                    enabled: true,
                    name: "Tailnet".into(),
                    source_type: "tailscale".into(),
                    tailscale_auth_key: "tskey-auth-synth".into(),
                    ..Default::default()
                },
            ],
            outbound_groups: vec![OutboundGroup {
                id: "grp_mix".into(),
                enabled: true,
                name: "Mixed".into(),
                primary_refs: vec!["src_manual".into()],
                backup_refs: vec!["src_ts".into()],
                ..Default::default()
            }],
            balancers: vec![BalancerConfig {
                id: "bal_main".into(),
                enabled: true,
                name: "Bal".into(),
                balancer_type: "urltest".into(),
                mode: "least_test".into(),
                ..Default::default()
            }],
            sections: vec![RoutingSection {
                id: "sec_p2".into(),
                enabled: true,
                label: "Phase2".into(),
                connection_type: "proxy".into(),
                action: "proxy".into(),
                outbound_source_refs: vec!["src_manual".into()],
                outbound_group_ref: "grp_mix".into(),
                balancer_refs: vec!["bal_main".into()],
                section_filter_mode: "include".into(),
                section_include_prefixes: vec!["DE-".into()],
                ..Default::default()
            }],
            ..Default::default()
        };

        let prepared = PreparedSources::build(&store);
        assert_eq!(
            prepared.raw_group_tag_map,
            resolve_outbound_group_member_tags(&store)
        );

        let sec = &store.sections[0];
        let allowed_prepared =
            resolve_section_allowed_member_tags_with_prepared(&store, sec, &prepared);
        assert!(allowed_prepared.is_some());

        let mut direct_tags = Vec::new();
        collect_section_direct_candidate_tags(
            sec,
            &prepared.raw_source_tag_map,
            &prepared.raw_group_tag_map,
            &mut direct_tags,
        );
        assert!(direct_tags.iter().any(|t| t == "DE-Node1"));
        assert!(direct_tags.iter().any(|t| t == "US-Node2"));

        let bal_prepared = build_all_section_balancer_caches_with_prepared(&store, &prepared);
        let bal_pub = build_all_section_balancer_caches(&store);
        assert_eq!(bal_prepared, bal_pub);

        // Also verify fast-borrow path (no tailscale / hidden / duplicate source IDs) matches.
        let mut store_fast = store;
        store_fast.outbound_sources.retain(|s| s.id != "src_ts");
        store_fast.outbound_groups[0]
            .backup_refs
            .retain(|id| id != "src_ts");
        let prep_fast = PreparedSources::build(&store_fast);
        assert_eq!(
            build_all_section_balancer_caches_with_prepared(&store_fast, &prep_fast),
            build_all_section_balancer_caches(&store_fast)
        );
    }

    #[test]
    fn test_prepared_sources_deduplicates_duplicate_source_ids() {
        let store = RouterStoreData {
            outbound_sources: vec![
                OutboundSource {
                    id: "src_dup".into(),
                    enabled: true,
                    name: "DupFirst".into(),
                    source_type: "proxy_links".into(),
                    proxy_links: vec![
                        "vless://11111111-2222-4333-8444-555555555555@203.0.113.10:443?encryption=none#DE-DupFirst".into(),
                    ],
                    cached_nodes: vec![
                        make_test_vless_node("DE-DupFirst", "203.0.113.10", 443, "11111111-2222-4333-8444-555555555555"),
                    ],
                    ..Default::default()
                },
                OutboundSource {
                    id: "src_dup".into(),
                    enabled: true,
                    name: "DupSecond".into(),
                    source_type: "proxy_links".into(),
                    proxy_links: vec![
                        "vless://11111111-2222-4333-8444-555555555555@203.0.113.22:443?encryption=none#NL-DupSecond".into(),
                    ],
                    cached_nodes: vec![
                        make_test_vless_node("NL-DupSecond", "203.0.113.22", 443, "11111111-2222-4333-8444-555555555555"),
                    ],
                    ..Default::default()
                },
            ],
            outbound_groups: vec![OutboundGroup {
                id: "grp_dup".into(),
                enabled: true,
                name: "DupGrp".into(),
                primary_refs: vec!["src_dup".into()],
                ..Default::default()
            }],
            sections: vec![RoutingSection {
                id: "sec_dup".into(),
                enabled: true,
                label: "DupSec".into(),
                connection_type: "proxy".into(),
                action: "proxy".into(),
                outbound_source_refs: vec!["src_dup".into()],
                outbound_group_ref: "grp_dup".into(),
                section_filter_mode: "include".into(),
                section_include_countries: vec!["NL".into()],
                ..Default::default()
            }],
            ..Default::default()
        };

        let prepared = PreparedSources::build(&store);
        assert_eq!(prepared.visible_outbound_refs(&store).len(), 1);
        assert_eq!(
            prepared
                .raw_source_tag_map
                .get("src_dup")
                .map(Vec::as_slice),
            Some(&["NL-DupSecond".to_string()][..])
        );
        assert_eq!(
            prepared.raw_group_tag_map,
            resolve_outbound_group_member_tags(&store)
        );
        let allowed = resolve_section_allowed_member_tags_with_prepared(
            &store,
            &store.sections[0],
            &prepared,
        );
        assert!(allowed.is_some_and(|set| set.contains("NL-DupSecond")));
    }

    #[test]
    fn test_punycode_normalize_domain_ascii_cyrillic_and_wildcards() {
        assert_eq!(
            normalize_domain_ascii("яндекс.рф"),
            "xn--d1acpjx3f.xn--p1ai"
        );
        assert_eq!(
            normalize_domain_ascii("*.пример.рф"),
            "*.xn--e1afmkfd.xn--p1ai"
        );
        assert_eq!(normalize_domain_ascii("Example.COM"), "example.com");
        assert_eq!(normalize_domain_ascii("198.51.100.1"), "198.51.100.1");
    }

    #[test]
    fn test_fail_closed_exclusions_split_dns_section_direct_by_matcher_class() {
        let store = RouterStoreData {
            sections: vec![
                RoutingSection {
                    id: "dns_sec".into(),
                    enabled: true,
                    action: "dns".into(),
                    connection_type: "dns".into(),
                    dns_servers: vec!["77.88.8.8".into()],
                    user_domains: vec!["example.ru".into()],
                    ..Default::default()
                },
                RoutingSection {
                    id: "fc_proxy".into(),
                    enabled: true,
                    action: "connection".into(),
                    connection_type: "proxy".into(),
                    fail_policy: "block".into(),
                    user_domains: vec!["blocked.example.com".into()],
                    user_subnets: vec!["203.0.113.0/24".into()],
                    ..Default::default()
                },
            ],
            outbound_sources: vec![OutboundSource {
                id: "s1".into(),
                enabled: true,
                source_type: "proxy_links".into(),
                proxy_links: vec!["vless://11111111-2222-4333-8444-555555555555@198.51.100.1:443?encryption=none#N1".into()],
                cached_nodes: vec![
                    make_test_vless_node("N1", "198.51.100.1", 443, "11111111-2222-4333-8444-555555555555"),
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut s = store;
        s.sections[1].outbound_source_refs = vec!["s1".into()];
        let cfg = compile_core_config(&s).expect("compile core config");
        let rules = cfg["route"]["rules"].as_array().unwrap();
        let direct_logical = rules
            .iter()
            .find(|r| {
                r.get("outbound").and_then(Value::as_str) == Some("direct")
                    && r.get("type").and_then(Value::as_str) == Some("logical")
            })
            .expect("DNS direct rule wrapped with logical exclusions");
        let subs = direct_logical["rules"].as_array().unwrap();
        assert!(subs.iter().any(|sub| {
            sub.get("invert").and_then(Value::as_bool) == Some(true)
                && sub.get("domain_suffix").is_some()
                && sub.get("ip_cidr").is_none()
        }));
        assert!(subs.iter().any(|sub| {
            sub.get("invert").and_then(Value::as_bool) == Some(true)
                && sub.get("ip_cidr").is_some()
                && sub.get("domain_suffix").is_none()
        }));
    }

    #[test]
    fn test_adblock_section_keeps_fakeip_dns_under_selective_tproxy() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".into();
        store.settings.selective_tproxy = true;
        store.settings.fakeip_enabled = true;
        store.sections = vec![RoutingSection {
            id: "ads".into(),
            enabled: true,
            action: "block".into(),
            connection_type: "block".into(),
            user_domains: vec!["ads.example.net".into()],
            ..Default::default()
        }];
        let cfg = compile_core_config(&store).expect("compile core config");
        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        assert!(dns_rules.iter().any(|r| {
            r.get("server").and_then(Value::as_str) == Some("dns-fakeip")
                && r.to_string().contains("ads.example.net")
        }));
    }

    #[test]
    fn test_subscription_urltest_groups_with_cipher_hidden_nodes() {
        let sub = OutboundSource {
            id: "sub_enc".into(),
            name: "EncSub".into(),
            source_type: "subscription".into(),
            enabled: true,
            include_urltest_groups: true,
            hide_urltest_group_outbounds: true,
            cached_nodes: vec![
                ParsedProxyNode {
                    tag: "c9f8a1b2-enc-1".into(),
                    protocol: "vless".into(),
                    server: "198.51.100.11".into(),
                    server_port: 443,
                    raw_uri: "json:hidden".into(),
                    outbound_json: json!({
                        "type": "vless",
                        "tag": "c9f8a1b2-enc-1",
                        "server": "198.51.100.11",
                        "server_port": 443
                    }),
                    ..Default::default()
                },
                ParsedProxyNode {
                    tag: "Балансир-Авто".into(),
                    protocol: "urltest".into(),
                    raw_uri: "json:urltest|Балансир-Авто".into(),
                    outbound_json: json!({
                        "type": "urltest",
                        "tag": "Балансир-Авто",
                        "outbounds": ["c9f8a1b2-enc-1"]
                    }),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let store = RouterStoreData {
            outbound_sources: vec![sub],
            sections: vec![RoutingSection {
                id: "Main".into(),
                enabled: true,
                connection_type: "proxy".into(),
                action: "connection".into(),
                outbound_source_refs: vec!["sub_enc".into()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let cfg = compile_core_config(&store).expect("compile core config");
        let outbounds = cfg["outbounds"].as_array().unwrap();
        let leaf = outbounds
            .iter()
            .find(|o| o.get("tag").and_then(Value::as_str) == Some("c9f8a1b2-enc-1"))
            .expect("hidden cipher leaf present in compiled outbounds");
        assert!(leaf.get("__tachyon_hidden").is_none());
        let grp = outbounds
            .iter()
            .find(|o| o.get("tag").and_then(Value::as_str) == Some("Балансир-Авто"))
            .expect("urltest balancer present");
        assert!(
            grp["outbounds"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v.as_str() == Some("c9f8a1b2-enc-1"))
        );
    }

    #[test]
    fn test_corporate_vpn_dns_fastest_ip_and_desync_address_health_extra() {
        let mut store = RouterStoreData::default();
        store.settings.corporate_vpn_direct = true;
        store.settings.corporate_vpn_gateways =
            vec!["198.51.100.20".into(), "vpn.corp.example".into()];
        store.settings.dns_fastest_ip = true;
        store.settings.dns_fastest_ip_timeout_ms = 250;
        store.settings.desync_addr_health = true;
        store.settings.desync_addr_fail_threshold = 4;
        store.settings.desync_addr_quarantine_secs = 900;
        store.settings.desync_addr_probe_attribution = false;
        store.settings.desync_extra =
            r#"{"tag":"forbidden","type":"direct","repeats":3}"#.to_string();
        store.outbound_sources = vec![OutboundSource {
            id: "ds".into(),
            enabled: true,
            source_type: "desync".into(),
            desync_preset: "auto".into(),
            ..Default::default()
        }];
        store.sections = vec![RoutingSection {
            id: "Main".into(),
            enabled: true,
            connection_type: "desync".into(),
            action: "connection".into(),
            match_all: true,
            outbound_source_refs: vec!["ds".into()],
            ..Default::default()
        }];

        let cfg = compile_core_config(&store).expect("compile core config");
        assert_eq!(cfg["dns"]["fastest_ip"]["enabled"], true);
        assert_eq!(cfg["dns"]["fastest_ip"]["timeout"], "250ms");
        assert_eq!(cfg["dns"]["fastest_ip"]["port"], 443);

        let rules = cfg["route"]["rules"].as_array().unwrap();
        assert!(rules.iter().any(
            |r| r.get("outbound").and_then(Value::as_str) == Some("direct")
                && r.to_string().contains("198.51.100.20/32")
        ));
        assert!(rules.iter().any(
            |r| r.get("outbound").and_then(Value::as_str) == Some("direct")
                && r.to_string().contains("vpn.corp.example")
        ));

        let ds = cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o.get("tag").and_then(Value::as_str) == Some("desync-ds"))
            .expect("desync outbound");
        assert_eq!(ds["type"], "desync");
        assert_eq!(ds["address_health"]["enabled"], true);
        assert_eq!(ds["address_health"]["fail_threshold"], 4);
        assert_eq!(ds["address_health"]["quarantine_secs"], 900);
        assert_eq!(ds["address_health"]["probe_attribution"], false);
        assert_eq!(ds["repeats"], 3);
    }

    #[test]
    fn test_sub_parity_merged_subs_and_dns_toggles() {
        let legit_loopback = ParsedProxyNode {
            tag: "Local Tunnel".into(),
            protocol: "vless".into(),
            server: "127.0.0.1".into(),
            server_port: 10808,
            country: String::new(),
            raw_uri: String::new(),
            outbound_json: json!({"type":"vless","uuid":"11111111-1111-1111-1111-111111111111"}),
        };
        assert!(is_usable_sub_node(&legit_loopback));

        let banner_loopback = ParsedProxyNode {
            tag: "⚠️ Трафик истёк".into(),
            protocol: "vless".into(),
            server: "127.0.0.1".into(),
            server_port: 443,
            country: String::new(),
            raw_uri: String::new(),
            outbound_json: json!({"type":"vless","uuid":"11111111-1111-1111-1111-111111111111"}),
        };
        assert!(!is_usable_sub_node(&banner_loopback));

        let mut store = RouterStoreData {
            outbound_sources: vec![
                OutboundSource {
                    id: "sub_a".into(),
                    enabled: true,
                    source_type: "subscription".into(),
                    cached_nodes: vec![ParsedProxyNode {
                        tag: "Edge".into(),
                        protocol: "vless".into(),
                        server: "198.51.100.1".into(),
                        server_port: 443,
                        country: "DE".into(),
                        raw_uri: String::new(),
                        outbound_json: json!({"type":"vless","tag":"Edge","server":"198.51.100.1","server_port":443,"uuid":"aaaa"}),
                    }],
                    ..Default::default()
                },
                OutboundSource {
                    id: "sub_merged".into(),
                    enabled: true,
                    source_type: "subscription".into(),
                    merged_subscription_ids: vec!["sub_a".into()],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        store.settings.dns_strip_svcb_hints = false;
        store.settings.dns_desync_doh_dot = true;
        store.settings.dns_type = "doh".into();
        store.settings.dns_servers = vec!["https://1.1.1.1/dns-query".into()];
        let built = build_all_source_outbounds(&store);
        assert_eq!(built["sub_merged"].len(), 1);

        let cfg = compile_core_config(&store).expect("compile core config");
        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        let has_svcb_strip = |rules: &[Value]| {
            rules.iter().any(|r| {
                r.get("query_type")
                    .and_then(|v| v.as_array())
                    .is_some_and(|arr| arr.iter().any(|q| q == "HTTPS" || q == "SVCB"))
            })
        };
        assert!(!has_svcb_strip(dns_rules));
        store.settings.dns_strip_svcb_hints = true;
        let cfg_with_strip = compile_core_config(&store).expect("compile with svcb strip");
        let dns_rules_with_strip = cfg_with_strip["dns"]["rules"].as_array().unwrap();
        assert!(has_svcb_strip(dns_rules_with_strip));
        let dns_servers = cfg["dns"]["servers"].as_array().unwrap();
        let primary_srv = dns_servers
            .iter()
            .find(|s| s["tag"] == "dns-remote-1")
            .unwrap();
        assert_eq!(primary_srv["detour"], "adaptive-desync-default");
    }

    #[test]
    fn test_time_window_normalization_and_section_preservation_issue_635() {
        assert_eq!(
            normalize_and_validate_time_window("00:00 - 23:59").unwrap(),
            "00:00-23:59"
        );
        assert_eq!(
            normalize_and_validate_time_window("Mon - Sun 00:00 - 23:59").unwrap(),
            "Mon-Sun 00:00-23:59"
        );
        assert_eq!(
            normalize_and_validate_time_window("00:00-23:59 Mon-Sun").unwrap(),
            "Mon-Sun 00:00-23:59"
        );
        assert_eq!(
            normalize_and_validate_time_window("Пн - Вс 09:00 – 18:00 UTC+3").unwrap(),
            "Пн-Вс 09:00-18:00 UTC+3"
        );
        assert_eq!(
            normalize_and_validate_time_window("00:00-23:59 -05:00").unwrap(),
            "00:00-23:59 -05:00"
        );
        assert!(normalize_and_validate_time_window("invalid-schedule").is_err());

        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "off".to_string();
        store.outbound_sources = vec![OutboundSource {
            id: "src_p".into(),
            enabled: true,
            source_type: "vless".into(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443?type=tcp#P".into(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "P",
                "198.51.100.10",
                443,
                "11111111-1111-1111-1111-111111111111",
            )],
            ..Default::default()
        }];
        store.conditions = vec![TrafficCondition {
            id: "cond_tw".into(),
            enabled: true,
            name: "Bad TW".into(),
            domains: vec!["example.org".into()],
            time_window: "bad-schedule-format".into(),
            ..Default::default()
        }];
        store.sections = vec![RoutingSection {
            id: "sec_tw".into(),
            enabled: true,
            label: "TW Sec".into(),
            action: "proxy".into(),
            outbound_source_refs: vec!["src_p".into()],
            condition_refs: vec!["cond_tw".into()],
            ..Default::default()
        }];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let rules = cfg["route"]["rules"].as_array().unwrap();
        assert!(
            rules.iter().any(|r| {
                r.get("domain_suffix")
                    .and_then(|v| v.as_array())
                    .is_some_and(|a| a.iter().any(|d| d == "example.org"))
                    && r.get("time_window").is_none()
            }),
            "invalid time_window must be dropped safely without dropping section domain rules"
        );
    }

    #[test]
    fn test_remote_plain_txt_lst_urls_never_emit_binary_format_issue_634() {
        let tmp_dir =
            std::env::temp_dir().join(format!("tachyon_remote_plain_634_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let url_cached = "https://example.test/twitter.lst";
        let url_uncached = "https://example.test/missing-domains.txt";

        let cached_lst_path =
            remote_plain_ruleset_cache_path(&tmp_dir.to_string_lossy(), url_cached);
        std::fs::write(&cached_lst_path, "x.com\n104.244.42.0/24\n").unwrap();

        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "off".to_string();
        store.settings.rulesets_dir = tmp_dir.to_string_lossy().into_owned();
        store.outbound_sources = vec![OutboundSource {
            id: "src_p".into(),
            enabled: true,
            source_type: "vless".into(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443?type=tcp#P".into(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "P",
                "198.51.100.10",
                443,
                "11111111-1111-1111-1111-111111111111",
            )],
            ..Default::default()
        }];
        store.conditions = vec![TrafficCondition {
            id: "cond_lst".into(),
            enabled: true,
            name: "Remote Plain Lists".into(),
            domain_ip_lists: vec![url_cached.into(), url_uncached.into()],
            ..Default::default()
        }];
        store.sections = vec![RoutingSection {
            id: "sec_lst".into(),
            enabled: true,
            label: "List Sec".into(),
            action: "proxy".into(),
            outbound_source_refs: vec!["src_p".into()],
            condition_refs: vec!["cond_lst".into()],
            ..Default::default()
        }];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let rule_sets = cfg["route"]["rule_set"].as_array().unwrap();
        let tag_cached = custom_ruleset_tag("remote", url_cached);
        let tag_uncached = custom_ruleset_tag("remote", url_uncached);

        let rs_cached = rule_sets
            .iter()
            .find(|r| r["tag"] == tag_cached)
            .expect("cached remote .lst rule_set");
        assert_eq!(rs_cached["type"], "local");
        assert_eq!(rs_cached["format"], "source");
        let compiled_json = std::fs::read_to_string(rs_cached["path"].as_str().unwrap()).unwrap();
        assert!(compiled_json.contains("104.244.42.0/24"));
        assert!(compiled_json.contains("x.com"));

        let rs_uncached = rule_sets
            .iter()
            .find(|r| r["tag"] == tag_uncached)
            .expect("uncached remote .txt rule_set");
        assert_eq!(rs_uncached["type"], "local");
        assert_eq!(rs_uncached["format"], "source");
        assert!(std::path::Path::new(rs_uncached["path"].as_str().unwrap()).is_file());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn build_desync_outbound_preserves_auto_tune_and_udp_fake_with_opts() {
        let src = OutboundSource {
            id: "Desync".to_string(),
            enabled: true,
            source_type: "desync".to_string(),
            desync_preset: "custom".to_string(),
            desync_mode: "fake_split".to_string(),
            desync_opts: "mode=fake_split split_pos=midsld fooling=md5_badack".to_string(),
            desync_auto_tune: true,
            desync_quic_fake: true,
            desync_udp_repeats: 4,
            desync_udp_fake_ttl: 5,
            desync_udplen: 64,
            ..Default::default()
        };
        let ob = &build_source_outbounds(&src)[0].1;
        assert_eq!(ob["auto_tune"], true);
        assert_eq!(ob["udp_fake"], true);
        assert_eq!(ob["udp_repeats"], 4);
        assert_eq!(ob["udp_fake_ttl"], 5);
        assert_eq!(ob["udplen"], 64);

        let src_explicit_off = OutboundSource {
            desync_opts: "mode=oob split_pos=midsld auto_tune=false udp_fake=false".to_string(),
            ..src
        };
        let ob_off = &build_source_outbounds(&src_explicit_off)[0].1;
        assert_eq!(ob_off["auto_tune"], false);
        assert_eq!(ob_off["udp_fake"], false);

        // Extra-flag-only desync_opts (e.g. "quic_mode=reject") must merge onto structured
        // custom fields instead of discarding them and forcing preset="auto".
        let src_extra_only = OutboundSource {
            id: "CustomQuicReject".to_string(),
            enabled: true,
            source_type: "desync".to_string(),
            desync_preset: "custom".to_string(),
            desync_mode: "fake_split".to_string(),
            desync_fooling: "badsum".to_string(),
            desync_split_pos: "host+1".to_string(),
            desync_fake_sni: "ya.ru".to_string(),
            desync_tlsrec_first: true,
            desync_wsize: 64,
            desync_opts: "quic_mode=reject".to_string(),
            ..Default::default()
        };
        let ob_extra = &build_source_outbounds(&src_extra_only)[0].1;
        assert_eq!(ob_extra["mode"], "fake_split");
        assert_eq!(ob_extra["fooling"], "badsum");
        assert_eq!(ob_extra["split_pos"], "host+1");
        assert_eq!(ob_extra["fake_sni"], "ya.ru");
        assert_eq!(ob_extra["tlsrec_first"], true);
        assert_eq!(ob_extra["wsize"], 64);
        assert_eq!(ob_extra["quic_mode"], "reject");
        assert!(
            ob_extra.get("preset").is_none(),
            "custom mode + extra-flag opts must not be overwritten with preset=auto: {ob_extra}"
        );

        // Legacy UI alias desync_udp_fake must deserialize into OutboundSource.desync_quic_fake.
        let alias_src: OutboundSource = serde_json::from_value(json!({
            "id": "AliasDesync",
            "name": "AliasDesync",
            "enabled": true,
            "source_type": "desync",
            "desync_preset": "auto",
            "desync_udp_fake": true,
            "desync_fake_ttl": 6
        }))
        .expect("deserialize OutboundSource with legacy aliases");
        assert!(alias_src.desync_quic_fake);
        assert_eq!(alias_src.desync_ttl, 6);
    }

    #[test]
    fn build_desync_outbound_emits_auto_tune_for_custom_mode() {
        let src = OutboundSource {
            id: "CustomAuto".to_string(),
            enabled: true,
            source_type: "desync".to_string(),
            desync_preset: "custom".to_string(),
            desync_mode: "fake_split".to_string(),
            desync_auto_tune: true,
            ..Default::default()
        };
        let ob = &build_source_outbounds(&src)[0].1;
        assert_eq!(ob["mode"], "fake_split");
        assert_eq!(ob["auto_tune"], true);
    }

    #[test]
    fn apply_outbound_common_opts_sets_insecure_for_tls_flag_and_sha256_without_sni() {
        let src_flag = OutboundSource {
            tls_insecure: true,
            tls_fingerprint: "firefox".into(),
            ..Default::default()
        };
        let mut vless_with_sni = json!({
            "type": "vless",
            "tag": "EE",
            "server": "198.51.100.1",
            "server_port": 5432,
            "uuid": "11111111-1111-1111-1111-111111111111",
            "tls": {
                "enabled": true,
                "alpn": ["postgresql"]
            }
        });
        apply_outbound_common_opts(&src_flag, &mut vless_with_sni);
        assert_eq!(vless_with_sni["tls"]["insecure"], true);
        assert_eq!(
            vless_with_sni["tls"]["utls"],
            json!({"enabled": true, "fingerprint": "firefox"})
        );

        let src_default = OutboundSource::default();
        let mut vless_pin_no_sni = json!({
            "type": "vless",
            "tag": "EE-Pin",
            "server": "198.51.100.1",
            "server_port": 5432,
            "uuid": "11111111-1111-1111-1111-111111111111",
            "tls": {
                "enabled": true,
                "certificate_sha256": ["deadbeef"]
            }
        });
        apply_outbound_common_opts(&src_default, &mut vless_pin_no_sni);
        assert_eq!(vless_pin_no_sni["tls"]["insecure"], true);

        let mut vless_pin_explicit_false = json!({
            "type": "vless",
            "tag": "EE-Pin-Strict",
            "tls": {
                "enabled": true,
                "insecure": false,
                "certificate_sha256": ["deadbeef"]
            }
        });
        apply_outbound_common_opts(&src_default, &mut vless_pin_explicit_false);
        assert_eq!(vless_pin_explicit_false["tls"]["insecure"], false);
    }

    #[test]
    fn test_telegram_community_list_respects_community_subnets() {
        let dc_cidrs = [
            "91.108.4.0/22",
            "91.108.8.0/21",
            "91.108.16.0/21",
            "91.108.56.0/22",
            "149.154.160.0/20",
            "185.76.151.0/24",
        ];
        let rules_contain_all_dc = |cfg: &Value| -> bool {
            cfg["route"]["rules"].as_array().is_some_and(|rules| {
                rules.iter().any(|r| {
                    r.get("ip_cidr")
                        .and_then(Value::as_array)
                        .is_some_and(|arr| {
                            dc_cidrs
                                .iter()
                                .all(|cidr| arr.iter().any(|v| v.as_str() == Some(*cidr)))
                        })
                })
            })
        };

        let mut store = RouterStoreData::default();
        store.sections.clear();
        store.conditions.clear();
        store.conditions.push(TrafficCondition {
            id: "cond_tg".to_string(),
            enabled: true,
            condition_type: "atomic".to_string(),
            community_lists: vec!["telegram".to_string()],
            community_subnets: false,
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "tg_sec".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            condition_refs: vec!["cond_tg".to_string()],
            community_subnets: false,
            ..Default::default()
        });

        let cfg_off = compile_core_config(&store).expect("compile telegram section (subnets off)");
        assert!(
            !rules_contain_all_dc(&cfg_off),
            "Telegram DC IP CIDRs must NOT be emitted when community_subnets is false"
        );

        store.conditions[0].community_subnets = true;
        store.sections[0].community_subnets = true;
        let cfg_on = compile_core_config(&store).expect("compile telegram section (subnets on)");
        assert!(
            rules_contain_all_dc(&cfg_on),
            "Telegram DC IP CIDRs must be emitted when community_subnets is true"
        );

        store.conditions[0].community_lists.clear();
        store.conditions[0].community_subnets = false;
        store.conditions[0].rule_set_with_subnets = vec!["telegram".to_string()];
        store.sections[0].community_subnets = false;
        let cfg_rset_sub =
            compile_core_config(&store).expect("compile telegram section (rule_set_with_subnets)");
        assert!(
            rules_contain_all_dc(&cfg_rset_sub),
            "Telegram DC IP CIDRs must be emitted when telegram is in rule_set_with_subnets"
        );
    }

    #[test]
    fn test_outbound_dedup_key_distinguishes_relays_pq_hy2_wg_ss_and_preserves_exact_dups() {
        let mk_node =
            |tag: &str, proto: &str, server: &str, port: u16, ob: Value| ParsedProxyNode {
                tag: tag.to_string(),
                protocol: proto.to_string(),
                server: server.to_string(),
                server_port: port,
                outbound_json: ob,
                ..Default::default()
            };

        // 1) Distinct detours on the same exit node must NOT collide
        let relay_a = mk_node(
            "Exit-via-RU1",
            "vless",
            "exit.example.net",
            443,
            json!({
                "type": "vless",
                "server": "exit.example.net",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "detour": "relay-1"
            }),
        );
        let relay_b = mk_node(
            "Exit-via-RU2",
            "vless",
            "exit.example.net",
            443,
            json!({
                "type": "vless",
                "server": "exit.example.net",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "detour": "relay-2"
            }),
        );
        assert_ne!(outbound_dedup_key(&relay_a), outbound_dedup_key(&relay_b));

        // 2) VLESS PQ encryption vs plain must NOT collide
        let pq_a = mk_node(
            "PQ",
            "vless",
            "pq.example.net",
            443,
            json!({
                "type": "vless",
                "server": "pq.example.net",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "encryption": "mlkem768x25519plus.native.0rtt.key1"
            }),
        );
        let pq_b = mk_node(
            "Plain",
            "vless",
            "pq.example.net",
            443,
            json!({
                "type": "vless",
                "server": "pq.example.net",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111"
            }),
        );
        assert_ne!(outbound_dedup_key(&pq_a), outbound_dedup_key(&pq_b));

        // 3) Hysteria2 distinct obfs/port-hopping must NOT collide
        let hy_a = mk_node(
            "Hy-A",
            "hysteria2",
            "hy.example.net",
            443,
            json!({
                "type": "hysteria2",
                "server": "hy.example.net",
                "server_port": 443,
                "password": "pw",
                "server_ports": ["20000:25000"],
                "obfs": { "type": "salamander", "password": "opw1" }
            }),
        );
        let hy_b = mk_node(
            "Hy-B",
            "hysteria2",
            "hy.example.net",
            443,
            json!({
                "type": "hysteria2",
                "server": "hy.example.net",
                "server_port": 443,
                "password": "pw",
                "server_ports": ["30000:35000"],
                "obfs": { "type": "salamander", "password": "opw2" }
            }),
        );
        assert_ne!(outbound_dedup_key(&hy_a), outbound_dedup_key(&hy_b));

        // 4) WireGuard / AmneziaWG with same endpoint must NOT collide across keys/params
        let wg_a = mk_node(
            "WG-A",
            "wireguard",
            "wg.example.net",
            51820,
            json!({
                "type": "wireguard",
                "server": "wg.example.net",
                "server_port": 51820,
                "private_key": "privA",
                "peer_public_key": "pubA",
                "jc": 4
            }),
        );
        let wg_b = mk_node(
            "WG-B",
            "wireguard",
            "wg.example.net",
            51820,
            json!({
                "type": "wireguard",
                "server": "wg.example.net",
                "server_port": 51820,
                "private_key": "privB",
                "peer_public_key": "pubA",
                "jc": 4
            }),
        );
        assert_ne!(outbound_dedup_key(&wg_a), outbound_dedup_key(&wg_b));

        // 5) Shadowsocks distinct cipher/plugin must NOT collide
        let ss_a = mk_node(
            "SS-A",
            "shadowsocks",
            "ss.example.net",
            8388,
            json!({
                "type": "shadowsocks",
                "server": "ss.example.net",
                "server_port": 8388,
                "password": "pw",
                "method": "aes-256-gcm"
            }),
        );
        let ss_b = mk_node(
            "SS-B",
            "shadowsocks",
            "ss.example.net",
            8388,
            json!({
                "type": "shadowsocks",
                "server": "ss.example.net",
                "server_port": 8388,
                "password": "pw",
                "method": "chacha20-ietf-poly1305"
            }),
        );
        assert_ne!(outbound_dedup_key(&ss_a), outbound_dedup_key(&ss_b));

        // 6) Exact duplicate differing only in tag MUST still share the same dedup key
        let exact_dup = mk_node(
            "Exit-via-RU1-copy",
            relay_a.protocol.as_str(),
            relay_a.server.as_str(),
            relay_a.server_port,
            relay_a.outbound_json.clone(),
        );
        assert_eq!(outbound_dedup_key(&relay_a), outbound_dedup_key(&exact_dup));
    }

    #[test]
    fn test_outbound_dedup_key_distinguishes_spider_x_headers_multiplex_packet_encoding_and_ech() {
        let mk_node = |tag: &str, ob: Value| ParsedProxyNode {
            tag: tag.to_string(),
            protocol: "vless".to_string(),
            server: "edge.example.net".to_string(),
            server_port: 443,
            outbound_json: ob,
            ..Default::default()
        };

        // 1) tls.reality.spider_x
        let sp_a = mk_node(
            "sp-a",
            json!({
                "type": "vless",
                "server": "edge.example.net",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "tls": { "enabled": true, "server_name": "sni.example.com", "reality": { "enabled": true, "public_key": "pk", "short_id": "01", "spider_x": "/a" } }
            }),
        );
        let sp_b = mk_node(
            "sp-b",
            json!({
                "type": "vless",
                "server": "edge.example.net",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "tls": { "enabled": true, "server_name": "sni.example.com", "reality": { "enabled": true, "public_key": "pk", "short_id": "01", "spider_x": "/b" } }
            }),
        );
        assert_ne!(outbound_dedup_key(&sp_a), outbound_dedup_key(&sp_b));

        // 2) transport.headers (distinct values diverge, reordered keys match)
        let hdr_a = mk_node(
            "hdr-a",
            json!({
                "type": "vless",
                "server": "edge.example.net",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "transport": { "type": "xhttp", "path": "/x", "headers": { "X-Alpha": "1", "X-Beta": "2" } }
            }),
        );
        let hdr_a_reordered = mk_node(
            "hdr-a2",
            json!({
                "type": "vless",
                "server": "edge.example.net",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "transport": { "type": "xhttp", "path": "/x", "headers": { "x-beta": "2", "x-alpha": "1" } }
            }),
        );
        let hdr_b = mk_node(
            "hdr-b",
            json!({
                "type": "vless",
                "server": "edge.example.net",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "transport": { "type": "xhttp", "path": "/x", "headers": { "X-Alpha": "1", "X-Beta": "3" } }
            }),
        );
        assert_eq!(
            outbound_dedup_key(&hdr_a),
            outbound_dedup_key(&hdr_a_reordered)
        );
        assert_ne!(outbound_dedup_key(&hdr_a), outbound_dedup_key(&hdr_b));

        // 3) multiplex (enabled, protocol, max_connections, min_streams, max_streams, padding)
        let mux_a = mk_node(
            "mux-a",
            json!({
                "type": "vless",
                "server": "edge.example.net",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "multiplex": { "enabled": true, "protocol": "h2mux", "max_connections": 4, "min_streams": 4, "max_streams": 0, "padding": true }
            }),
        );
        let mux_b = mk_node(
            "mux-b",
            json!({
                "type": "vless",
                "server": "edge.example.net",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "multiplex": { "enabled": true, "protocol": "smux", "max_connections": 4, "min_streams": 4, "max_streams": 0, "padding": true }
            }),
        );
        let mux_c = mk_node(
            "mux-c",
            json!({
                "type": "vless",
                "server": "edge.example.net",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "multiplex": { "enabled": true, "protocol": "h2mux", "max_connections": 8, "min_streams": 2, "max_streams": 16, "padding": false }
            }),
        );
        assert_ne!(outbound_dedup_key(&mux_a), outbound_dedup_key(&mux_b));
        assert_ne!(outbound_dedup_key(&mux_a), outbound_dedup_key(&mux_c));

        // 4) packet_encoding
        let pkt_a = mk_node(
            "pkt-a",
            json!({
                "type": "vless",
                "server": "edge.example.net",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "packet_encoding": "xudp"
            }),
        );
        let pkt_b = mk_node(
            "pkt-b",
            json!({
                "type": "vless",
                "server": "edge.example.net",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "packet_encoding": "packetaddr"
            }),
        );
        assert_ne!(outbound_dedup_key(&pkt_a), outbound_dedup_key(&pkt_b));

        // 5) tls.ech (enabled, config, config_path)
        let ech_a = mk_node(
            "ech-a",
            json!({
                "type": "vless",
                "server": "edge.example.net",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "tls": { "enabled": true, "ech": { "enabled": true, "config": ["cfg1"], "config_path": "" } }
            }),
        );
        let ech_b = mk_node(
            "ech-b",
            json!({
                "type": "vless",
                "server": "edge.example.net",
                "server_port": 443,
                "uuid": "11111111-1111-4111-8111-111111111111",
                "tls": { "enabled": true, "ech": { "enabled": true, "config": ["cfg2"], "config_path": "/etc/ech.pem" } }
            }),
        );
        assert_ne!(outbound_dedup_key(&ech_a), outbound_dedup_key(&ech_b));
    }
}

#[cfg(test)]
mod reserved_outbound_tag_tests {
    use super::*;

    #[test]
    fn subscription_tags_do_not_collide_with_builtin_outbounds_and_refs_are_rewritten() {
        let source = OutboundSource {
            id: "sub_reserved_tags".into(),
            enabled: true,
            source_type: "subscription".into(),
            cached_nodes: vec![
                ParsedProxyNode {
                    tag: "direct".into(),
                    protocol: "vless".into(),
                    server: "198.51.100.10".into(),
                    server_port: 443,
                    outbound_json: json!({
                        "type": "vless",
                        "tag": "direct",
                        "server": "198.51.100.10",
                        "server_port": 443,
                        "uuid": "11111111-1111-4111-8111-111111111111"
                    }),
                    ..Default::default()
                },
                ParsedProxyNode {
                    tag: "block".into(),
                    protocol: "vless".into(),
                    server: "198.51.100.11".into(),
                    server_port: 443,
                    outbound_json: json!({
                        "type": "vless",
                        "tag": "block",
                        "server": "198.51.100.11",
                        "server_port": 443,
                        "uuid": "22222222-2222-4222-8222-222222222222"
                    }),
                    ..Default::default()
                },
                ParsedProxyNode {
                    tag: "relay-via-direct".into(),
                    protocol: "vless".into(),
                    server: "198.51.100.12".into(),
                    server_port: 443,
                    outbound_json: json!({
                        "type": "vless",
                        "tag": "relay-via-direct",
                        "server": "198.51.100.12",
                        "server_port": 443,
                        "uuid": "33333333-3333-4333-8333-333333333333",
                        "detour": "direct"
                    }),
                    ..Default::default()
                },
                ParsedProxyNode {
                    tag: "relay-via-block".into(),
                    protocol: "vless".into(),
                    server: "198.51.100.13".into(),
                    server_port: 443,
                    outbound_json: json!({
                        "type": "vless",
                        "tag": "relay-via-block",
                        "server": "198.51.100.13",
                        "server_port": 443,
                        "uuid": "44444444-4444-4444-8444-444444444444",
                        "detour": "block"
                    }),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let store = RouterStoreData {
            outbound_sources: vec![source],
            ..Default::default()
        };

        let built = build_all_source_outbounds(&store);
        let pairs = built
            .get("sub_reserved_tags")
            .expect("subscription source must be present");

        for expected in ["direct-1", "block-1"] {
            assert!(
                pairs
                    .iter()
                    .any(|(tag, obj, _)| { tag == expected && obj["tag"] == expected }),
                "subscription outbound must be renamed to {expected}"
            );
        }

        let direct_relay = pairs
            .iter()
            .find(|(tag, _, _)| tag == "relay-via-direct")
            .expect("direct relay node must remain present");
        assert_eq!(direct_relay.1["detour"], "direct-1");

        let block_relay = pairs
            .iter()
            .find(|(tag, _, _)| tag == "relay-via-block")
            .expect("block relay node must remain present");
        assert_eq!(block_relay.1["detour"], "block-1");
    }

    #[test]
    fn test_3xui_json_subscription_urltest_first_matrix_and_stale_cache() {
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
        let urltest_node = ParsedProxyNode {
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
        };

        // Full 3x-ui subscription after dedup fix: urltest first + bal-1-* hidden + standalone profiles.
        let full_nodes = vec![
            urltest_node.clone(),
            make_hy2("bal-1-hysteria", "json:hidden|"),
            make_vless("bal-1-vless", "json:hidden|"),
            make_hy2("My Hysteria2", "json:standalone"),
            make_vless("My VLESS", "json:standalone"),
        ];

        let mut src = OutboundSource {
            id: "sub_3xui".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            cached_nodes: full_nodes,
            ..Default::default()
        };

        let visible_tags = |s: &OutboundSource| -> Vec<String> {
            build_source_outbounds(s)
                .into_iter()
                .filter(|(_, _, vis)| *vis)
                .map(|(t, _, _)| t)
                .collect()
        };

        // (include_urltest_groups = false, hide = true / false) -> standalone profiles remain available.
        for hide in [true, false] {
            src.include_urltest_groups = false;
            src.hide_urltest_group_outbounds = hide;
            assert_eq!(
                visible_tags(&src),
                vec!["My Hysteria2".to_string(), "My VLESS".to_string()],
                "include_urltest_groups=false (hide={hide}) must keep standalone profiles"
            );
        }

        // (include_urltest_groups = true, hide = true / false) -> Автовыбор + standalone profiles, no duplicate bal-1-*.
        for hide in [true, false] {
            src.include_urltest_groups = true;
            src.hide_urltest_group_outbounds = hide;
            let built = build_source_outbounds(&src);
            let vis: Vec<&str> = built
                .iter()
                .filter(|(_, _, v)| *v)
                .map(|(t, _, _)| t.as_str())
                .collect();
            assert_eq!(
                vis,
                vec!["Автовыбор", "My Hysteria2", "My VLESS"],
                "include_urltest_groups=true (hide={hide}) must expose urltest and standalone profiles"
            );
            let ut = built
                .iter()
                .find(|(t, _, _)| t == "Автовыбор")
                .expect("urltest group");
            assert_eq!(ut.1["outbounds"], json!(["bal-1-hysteria", "bal-1-vless"]));
        }

        // Balancer-only / pre-refresh cache (only urltest + bal-1-* hidden members, no standalone nodes):
        src.cached_nodes = vec![
            urltest_node,
            make_hy2("bal-1-hysteria", "json:hidden|"),
            make_vless("bal-1-vless", "json:hidden|"),
        ];
        src.include_urltest_groups = false;
        src.hide_urltest_group_outbounds = true;
        assert_eq!(
            visible_tags(&src),
            vec!["bal-1-hysteria".to_string(), "bal-1-vless".to_string()],
            "balancer-only subscription must not become empty when include_urltest_groups=false"
        );
        src.include_urltest_groups = true;
        src.hide_urltest_group_outbounds = true;
        assert_eq!(visible_tags(&src), vec!["Автовыбор".to_string()]);
        src.hide_urltest_group_outbounds = false;
        assert_eq!(
            visible_tags(&src),
            vec![
                "Автовыбор".to_string(),
                "bal-1-hysteria".to_string(),
                "bal-1-vless".to_string()
            ],
            "hide_urltest_group_outbounds=false must expose bal-1-* members in selector"
        );
    }

    #[test]
    fn test_section_country_filter_without_explicit_pool_uses_enabled_sources() {
        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "off".to_string();
        store.outbound_sources = vec![
            OutboundSource {
                id: "src_eu".to_string(),
                enabled: true,
                source_type: "proxy_links".to_string(),
                proxy_links: vec![
                    "vless://11111111-1111-4111-8111-111111111111@de.example.org:443?security=none#DE-Frankfurt"
                        .to_string(),
                    "vless://22222222-2222-4222-8222-222222222222@fi.example.org:443?security=none#FI-Helsinki"
                        .to_string(),
                ],
                cached_nodes: vec![
                    make_test_vless_node("DE-Frankfurt", "de.example.org", 443, "11111111-1111-4111-8111-111111111111"),
                    make_test_vless_node("FI-Helsinki", "fi.example.org", 443, "22222222-2222-4222-8222-222222222222"),
                ],
                ..Default::default()
            },
            OutboundSource {
                id: "src_us".to_string(),
                enabled: true,
                source_type: "proxy_links".to_string(),
                proxy_links: vec![
                    "vless://33333333-3333-4333-8333-333333333333@us.example.org:443?security=none#US-NewYork"
                        .to_string(),
                ],
                cached_nodes: vec![
                    make_test_vless_node("US-NewYork", "us.example.org", 443, "33333333-3333-4333-8333-333333333333"),
                ],
                ..Default::default()
            },
            OutboundSource {
                id: "src_disabled_fi".to_string(),
                enabled: false,
                source_type: "proxy_links".to_string(),
                proxy_links: vec![
                    "vless://44444444-4444-4444-8444-444444444444@fi2.example.org:443?security=none#FI-Disabled"
                        .to_string(),
                ],
                cached_nodes: vec![
                    make_test_vless_node("FI-Disabled", "fi2.example.org", 443, "44444444-4444-4444-8444-444444444444"),
                ],
                ..Default::default()
            },
        ];
        store.sections = vec![RoutingSection {
            id: "sec_fi".to_string(),
            enabled: true,
            label: "Finland Only".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            domains: vec!["example.fi".to_string()],
            dashboard_filter_mode: "only".to_string(),
            dashboard_include_countries: vec!["FI".to_string()],
            ..Default::default()
        }];

        let prepared = PreparedSources::build(&store);
        let allowed = resolve_section_allowed_member_tags_with_prepared(
            &store,
            &store.sections[0],
            &prepared,
        )
        .expect("allowed tags for country-filtered section without explicit pool");
        assert_eq!(allowed.len(), 1);
        assert!(allowed.contains("FI-Helsinki"));
        assert!(!allowed.contains("DE-Frankfurt"));
        assert!(!allowed.contains("US-NewYork"));
        assert!(!allowed.contains("FI-Disabled"));

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let rules = cfg["route"]["rules"].as_array().unwrap();
        let fi_rule = rules
            .iter()
            .find(|r| r["domain_suffix"] == json!(["example.fi"]))
            .expect("rule for example.fi");
        assert_eq!(fi_rule["outbound"], "FI-Helsinki");

        // Also test section_filter_mode="include" without explicit source/group refs.
        store.sections[0].dashboard_filter_mode.clear();
        store.sections[0].dashboard_include_countries.clear();
        store.sections[0].section_filter_mode = "include".to_string();
        store.sections[0].section_include_countries = vec!["FI".to_string()];
        let prepared = PreparedSources::build(&store);
        let allowed_sec = resolve_section_allowed_member_tags_with_prepared(
            &store,
            &store.sections[0],
            &prepared,
        )
        .expect("section filter");
        assert_eq!(allowed_sec.len(), 1);
        assert!(allowed_sec.contains("FI-Helsinki"));
    }

    #[test]
    fn test_awg_multi_address_reserved_and_warp_dual_stack_obfuscation_compile() {
        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "auto".to_string();
        store.outbound_sources = vec![
            OutboundSource {
                id: "awg_dual".to_string(),
                enabled: true,
                name: "AWG Dual".to_string(),
                source_type: "awg".to_string(),
                wg_endpoint: "198.51.100.10:51820".to_string(),
                wg_private_key: "AWG_PRIV==".to_string(),
                wg_peer_public_key: "AWG_PUB==".to_string(),
                wg_local_address: "172.16.0.2/32, 2606:4700:110:8a36::1/128".to_string(),
                wg_reserved: "12,34,56".to_string(),
                wg_mtu: 1280,
                awg_jc: 4,
                awg_jmin: 40,
                awg_jmax: 70,
                awg_s1: 0,
                awg_s2: 0,
                awg_h1: "1".to_string(),
                awg_h2: "2".to_string(),
                awg_h3: "3".to_string(),
                awg_h4: "4".to_string(),
                ..Default::default()
            },
            OutboundSource {
                id: "warp_cf".to_string(),
                enabled: true,
                name: "WARP CF".to_string(),
                source_type: "warp".to_string(),
                warp_server: "162.159.192.1".to_string(),
                warp_server_port: 2408,
                warp_private_key: "WARP_PRIV==".to_string(),
                warp_peer_public_key: "WARP_PUB==".to_string(),
                warp_ipv4: "172.16.0.2/32".to_string(),
                warp_ipv6: "2606:4700:110:8a36::2/128".to_string(),
                warp_reserved: "7,8,9".to_string(),
                warp_mtu: 1280,
                ..Default::default()
            },
        ];
        store.sections = vec![RoutingSection {
            id: "MAIN".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["awg_dual".to_string(), "warp_cf".to_string()],
            domains: vec!["ipinfo.io".to_string()],
            ..Default::default()
        }];

        let cfg = compile_core_config_with_wan6(&store, true).expect("compile");
        let endpoints = cfg["endpoints"].as_array().expect("endpoints array");

        let awg_ep = endpoints
            .iter()
            .find(|e| e["tag"] == "wg-awg_dual")
            .expect("awg endpoint");
        assert_eq!(
            awg_ep["address"],
            json!(["172.16.0.2/32", "2606:4700:110:8a36::1/128"])
        );
        assert_eq!(awg_ep["peers"][0]["reserved"], json!([12, 34, 56]));
        assert_eq!(awg_ep["jc"], json!(4));
        assert_eq!(awg_ep["jmin"], json!(40));
        assert_eq!(awg_ep["jmax"], json!(70));

        let warp_ep = endpoints
            .iter()
            .find(|e| e["tag"] == "warp-warp_cf")
            .expect("warp endpoint");
        assert_eq!(
            warp_ep["address"],
            json!(["172.16.0.2/32", "2606:4700:110:8a36::2/128"])
        );
        assert_eq!(warp_ep["peers"][0]["reserved"], json!([7, 8, 9]));
        assert_eq!(warp_ep["jc"], json!(4));
        assert_eq!(warp_ep["jmin"], json!(40));
        assert_eq!(warp_ep["jmax"], json!(70));
        assert_eq!(warp_ep["h1"], json!(1));
        assert_eq!(warp_ep["h4"], json!(4));
    }

    #[test]
    fn test_atomic_condition_source_inbounds_and_composite_compile() {
        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "off".to_string();
        store.outbound_sources = vec![OutboundSource {
            id: "s1".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@de.example.org:443?security=none#DE-1"
                    .to_string(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "DE-1",
                "de.example.org",
                443,
                "11111111-1111-4111-8111-111111111111",
            )],
            ..Default::default()
        }];
        store.conditions = vec![
            TrafficCondition {
                id: "c_inb".to_string(),
                enabled: true,
                name: "From Inbound".to_string(),
                condition_type: "atomic".to_string(),
                source_inbounds: vec!["vless_in".to_string()],
                ..Default::default()
            },
            TrafficCondition {
                id: "c_dom".to_string(),
                enabled: true,
                name: "Domain".to_string(),
                condition_type: "atomic".to_string(),
                domains: vec!["example.net".to_string()],
                ..Default::default()
            },
            TrafficCondition {
                id: "c_comp".to_string(),
                enabled: true,
                name: "Composite".to_string(),
                condition_type: "any".to_string(),
                children: vec!["c_inb".to_string(), "c_dom".to_string()],
                ..Default::default()
            },
        ];
        store.sections = vec![RoutingSection {
            id: "SEC_COMP".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["s1".to_string()],
            condition_refs: vec!["c_comp".to_string()],
            ..Default::default()
        }];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let rules = cfg["route"]["rules"].as_array().unwrap();
        let comp_rule = rules
            .iter()
            .find(|r| r["type"] == "logical" && r["mode"] == "or" && r["outbound"] == "DE-1")
            .expect("composite OR logical rule");
        let sub_rules = comp_rule["rules"].as_array().expect("sub rules");
        assert!(
            sub_rules
                .iter()
                .any(|sr| sr["inbound"] == json!(["srv-vless_in"])),
            "atomic source_inbounds must compile into inbound matcher: {sub_rules:?}"
        );
        assert!(
            sub_rules
                .iter()
                .any(|sr| sr["domain_suffix"] == json!(["example.net"])),
            "sibling domain condition must compile into sub-rule: {sub_rules:?}"
        );
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_server_share_uri_and_wg_conf_use_public_port_when_configured() {
        let mut srv_vless = InboundServer {
            id: "rp_vless".to_string(),
            enabled: true,
            label: "RP-VLESS".to_string(),
            protocol: "vless".to_string(),
            security: "reality".to_string(),
            listen: "127.0.0.1".to_string(),
            listen_port: 9443,
            public_host: "vpn.example.com".to_string(),
            public_port: 443,
            open_firewall_port: false,
            behind_reverse_proxy: true,
            server_uuid: "11111111-2222-3333-4444-555555555555".to_string(),
            reality_public_key: "PUBKEY".to_string(),
            reality_short_id: "01020304".to_string(),
            ..Default::default()
        };
        let uri_rp = build_server_share_uri(&srv_vless, None);
        assert!(
            uri_rp.starts_with("vless://11111111-2222-3333-4444-555555555555@vpn.example.com:443?"),
            "VLESS share URI must use public_port 443: {uri_rp}"
        );

        srv_vless.public_port = 0;
        let uri_direct = build_server_share_uri(&srv_vless, None);
        assert!(
            uri_direct
                .starts_with("vless://11111111-2222-3333-4444-555555555555@vpn.example.com:9443?"),
            "without public_port, VLESS share URI must fall back to listen_port 9443: {uri_direct}"
        );

        let srv_trojan = InboundServer {
            id: "rp_trojan".to_string(),
            label: "RP-Trojan".to_string(),
            protocol: "trojan".to_string(),
            listen: "127.0.0.1".to_string(),
            listen_port: 9444,
            public_host: "vpn.example.com".to_string(),
            public_port: 443,
            password: "secret".to_string(),
            ..Default::default()
        };
        assert!(
            build_server_share_uri(&srv_trojan, None)
                .starts_with("trojan://secret@vpn.example.com:443?")
        );

        let srv_vmess = InboundServer {
            id: "rp_vmess".to_string(),
            label: "RP-VMess".to_string(),
            protocol: "vmess".to_string(),
            listen: "127.0.0.1".to_string(),
            listen_port: 9445,
            public_host: "vpn.example.com".to_string(),
            public_port: 443,
            server_uuid: "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee".to_string(),
            ..Default::default()
        };
        let vmess_uri = build_server_share_uri(&srv_vmess, None);
        let vmess_b64 = vmess_uri.strip_prefix("vmess://").expect("vmess prefix");
        let vmess_json: Value =
            serde_json::from_slice(&B64_STD.decode(vmess_b64).expect("base64")).expect("json");
        assert_eq!(vmess_json["port"], "443");
        assert_eq!(vmess_json["add"], "vpn.example.com");

        let srv_ss = InboundServer {
            id: "rp_ss".to_string(),
            label: "RP-SS".to_string(),
            protocol: "shadowsocks".to_string(),
            listen: "127.0.0.1".to_string(),
            listen_port: 9388,
            public_host: "vpn.example.com".to_string(),
            public_port: 443,
            password: "pw".to_string(),
            ..Default::default()
        };
        assert!(build_server_share_uri(&srv_ss, None).contains("@vpn.example.com:443#"));

        let srv_mieru = InboundServer {
            id: "rp_mieru".to_string(),
            label: "RP-Mieru".to_string(),
            protocol: "mieru".to_string(),
            listen: "127.0.0.1".to_string(),
            listen_port: 9446,
            listen_port_range: "2012-2022".to_string(),
            public_host: "vpn.example.com".to_string(),
            public_port: 443,
            server_username: "user1".to_string(),
            password: "pw".to_string(),
            ..Default::default()
        };
        let mieru_uri = build_server_share_uri(&srv_mieru, None);
        assert!(
            mieru_uri.contains("port=443"),
            "Mieru URI with public_port must advertise 443 instead of listen_port_range: {mieru_uri}"
        );

        let srv_awg = InboundServer {
            id: "rp_awg".to_string(),
            protocol: "awg".to_string(),
            listen: "127.0.0.1".to_string(),
            listen_port: 59999,
            public_host: "vpn.example.com".to_string(),
            public_port: 51820,
            awg_client_private_key: "CPRIV".to_string(),
            awg_server_public_key: "SPUB".to_string(),
            ..Default::default()
        };
        let wg_conf = build_server_wg_conf(&srv_awg, None);
        assert!(
            wg_conf.contains("Endpoint = vpn.example.com:51820"),
            "WG conf must use public_port for Endpoint: {wg_conf}"
        );
    }

    #[test]
    fn test_mixed_vless_hy2_awg_in_selector_urltest_and_priority() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(OutboundSource {
            id: "src_mixed".to_string(),
            enabled: true,
            source_type: "links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443?type=tcp#VLESS-Node".to_string(),
                "hysteria2://pw@198.51.100.11:443?sni=hy2.example.com#HY2-Node".to_string(),
                "awg://PRIV1@198.51.100.12:51820?publickey=PUB1&address=10.0.0.2/32&jc=4&jmin=40&jmax=70#AWG-Node".to_string(),
            ],
            cached_nodes: vec![
                make_test_vless_node("VLESS-Node", "198.51.100.10", 443, "11111111-1111-1111-1111-111111111111"),
                make_test_hy2_node("HY2-Node", "198.51.100.11", 443, "pw"),
                ParsedProxyNode {
                    tag: "AWG-Node".to_string(),
                    protocol: "wireguard".to_string(),
                    server: "198.51.100.12".to_string(),
                    server_port: 51820,
                    outbound_json: json!({
                        "type": "wireguard",
                        "tag": "AWG-Node",
                        "server": "198.51.100.12",
                        "server_port": 51820,
                        "private_key": "PRIV1",
                        "peer_public_key": "PUB1",
                        "local_address": ["10.0.0.2/32"],
                        "jc": 4,
                        "jmin": 40,
                        "jmax": 70
                    }),
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        store.outbound_groups = vec![
            crate::store::OutboundGroup {
                id: "grp_tier1".to_string(),
                enabled: true,
                name: "Tier1".to_string(),
                source_refs: vec!["src_mixed".to_string()],
                filter_mode: "include".to_string(),
                include_servers: vec!["VLESS-Node".to_string(), "HY2-Node".to_string()],
                ..Default::default()
            },
            crate::store::OutboundGroup {
                id: "grp_tier2".to_string(),
                enabled: true,
                name: "Tier2".to_string(),
                source_refs: vec!["src_mixed".to_string()],
                filter_mode: "include".to_string(),
                include_servers: vec!["AWG-Node".to_string()],
                ..Default::default()
            },
        ];
        store.balancers = vec![
            crate::store::BalancerConfig {
                id: "bal_sel".to_string(),
                enabled: true,
                name: "Sel".to_string(),
                balancer_type: "selector".to_string(),
                mode: "manual".to_string(),
                ..Default::default()
            },
            crate::store::BalancerConfig {
                id: "bal_ut".to_string(),
                enabled: true,
                name: "UT".to_string(),
                balancer_type: "urltest".to_string(),
                mode: "least_test".to_string(),
                ..Default::default()
            },
            crate::store::BalancerConfig {
                id: "bal_prio".to_string(),
                enabled: true,
                name: "Prio".to_string(),
                balancer_type: "priority".to_string(),
                mode: "priority".to_string(),
                outbound_group_levels: vec!["grp_tier1".to_string(), "grp_tier2".to_string()],
                ..Default::default()
            },
        ];
        store.sections.push(RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_mixed".to_string()],
            outbound_group_refs: vec!["grp_tier1".to_string(), "grp_tier2".to_string()],
            balancer_refs: vec![
                "bal_sel".to_string(),
                "bal_ut".to_string(),
                "bal_prio".to_string(),
            ],
            user_domains: vec!["example.com".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile mixed config");
        let endpoints = cfg["endpoints"].as_array().expect("endpoints");
        assert!(
            endpoints
                .iter()
                .any(|ep| ep["tag"] == "AWG-Node" && ep["type"] == "wireguard"),
            "AWG-Node must compile into endpoints[]: {endpoints:?}"
        );
        let outs = cfg["outbounds"].as_array().expect("outbounds");
        for bal_tag in ["bal-Main-bal_sel", "bal-Main-bal_ut", "bal-Main-bal_prio"] {
            let bal = outs
                .iter()
                .find(|o| o["tag"] == bal_tag)
                .unwrap_or_else(|| panic!("missing balancer {bal_tag}"));
            let members = bal["outbounds"].as_array().expect("balancer outbounds");
            assert!(
                members.contains(&json!("VLESS-Node")),
                "{bal_tag}: {members:?}"
            );
            assert!(
                members.contains(&json!("HY2-Node")),
                "{bal_tag}: {members:?}"
            );
            assert!(
                members.contains(&json!("AWG-Node")),
                "{bal_tag}: {members:?}"
            );
        }
    }

    #[test]
    fn test_awg_endpoints_dedup_by_canonical_key_and_split_by_policy() {
        let mut store = RouterStoreData::default();
        let awg_1 = json!({
            "type": "wireguard",
            "tag": "AWG-Alpha",
            "server": "198.51.100.50",
            "server_port": 51820,
            "local_address": ["10.0.0.2"],
            "private_key": "PRIV_SAME",
            "peer_public_key": "PUB_SAME",
            "jc": 4,
            "jmin": 40,
            "jmax": 70
        });
        let awg_2_same_diff_name = json!({
            "type": "wireguard",
            "tag": "AWG-Beta",
            "address": ["10.0.0.2/32"],
            "private_key": "PRIV_SAME",
            "jc": 4,
            "jmin": 40,
            "jmax": 70,
            "peers": [{
                "address": "198.51.100.50",
                "port": 51820,
                "public_key": "PUB_SAME",
                "allowed_ips": ["0.0.0.0/0", "::/0"]
            }]
        });
        let awg_3_diff_policy = json!({
            "type": "wireguard",
            "tag": "AWG-SplitPolicy",
            "address": ["10.0.0.2/32"],
            "private_key": "PRIV_SAME",
            "jc": 4,
            "jmin": 40,
            "jmax": 70,
            "peers": [{
                "address": "198.51.100.50",
                "port": 51820,
                "public_key": "PUB_SAME",
                "allowed_ips": ["10.8.0.0/16"]
            }]
        });

        store.outbound_sources.push(OutboundSource {
            id: "src_awg1".to_string(),
            enabled: true,
            source_type: "custom_json".to_string(),
            custom_json: awg_1.to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "src_awg2".to_string(),
            enabled: true,
            source_type: "custom_json".to_string(),
            custom_json: awg_2_same_diff_name.to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "src_awg3".to_string(),
            enabled: true,
            source_type: "custom_json".to_string(),
            custom_json: awg_3_diff_policy.to_string(),
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            action: "proxy".to_string(),
            outbound_source_refs: vec![
                "src_awg1".to_string(),
                "src_awg2".to_string(),
                "src_awg3".to_string(),
            ],
            user_domains: vec!["example.org".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile awg dedup config");
        let endpoints = cfg["endpoints"].as_array().expect("endpoints");
        let wg_eps: Vec<_> = endpoints
            .iter()
            .filter(|ep| ep["type"] == "wireguard")
            .collect();
        assert_eq!(
            wg_eps.len(),
            2,
            "identical AWG-Alpha & AWG-Beta must share 1 endpoint, while AWG-SplitPolicy stays separate: {wg_eps:?}"
        );
        assert!(wg_eps.iter().any(|ep| ep["tag"] == "AWG-Alpha"));
        assert!(wg_eps.iter().any(|ep| ep["tag"] == "AWG-SplitPolicy"));

        let outs = cfg["outbounds"].as_array().expect("outbounds");
        assert!(
            outs.iter().any(|o| {
                o["tag"] == "AWG-Beta"
                    && o["type"] == "selector"
                    && o["outbounds"] == json!(["AWG-Alpha"])
            }),
            "AWG-Beta must remain selectable via selector alias pointing to AWG-Alpha"
        );
    }

    #[test]
    fn test_issue689_multi_address_wg_awg_warp_normalization() {
        let mut store = RouterStoreData::factory_defaults();
        let make_awg = |idx: usize, id: &str, addrs: &str| OutboundSource {
            id: id.to_string(),
            enabled: true,
            name: format!("src-{idx}"),
            source_type: "awg".to_string(),
            wg_endpoint: format!("198.51.100.{}:51820", 10 + idx),
            wg_private_key: "cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ=".to_string(),
            wg_peer_public_key: "QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI=".to_string(),
            wg_local_address: addrs.to_string(),
            awg_jc: 4,
            awg_jmin: 40,
            awg_jmax: 70,
            ..Default::default()
        };

        let cases = [
            ("c01_v4", "172.16.0.2/32", vec!["172.16.0.2/32"]),
            ("c02_v6", "fd00::2/128", vec!["fd00::2/128"]),
            (
                "c03_v4_v6",
                "172.16.0.2/32, fd00:4700:110:8000::6131/128",
                vec!["172.16.0.2/32", "fd00:4700:110:8000::6131/128"],
            ),
            (
                "c04_v6_v4",
                "fd00:4700:110:8000::6131/128, 172.16.0.2/32",
                vec!["fd00:4700:110:8000::6131/128", "172.16.0.2/32"],
            ),
            (
                "c05_multi_v4",
                "172.16.0.2/32, 10.8.1.2/32",
                vec!["172.16.0.2/32", "10.8.1.2/32"],
            ),
            (
                "c06_multi_v6",
                "2001:db8:10::2/128, fd00:10::2/128",
                vec!["2001:db8:10::2/128", "fd00:10::2/128"],
            ),
            (
                "c07_multi_v4_v6",
                "172.16.0.2/32, 10.8.1.2/32, fd00:4700:110:8000::6131/128, 2001:db8:10::6131/128",
                vec![
                    "172.16.0.2/32",
                    "fd00:4700:110:8000::6131/128",
                    "10.8.1.2/32",
                    "2001:db8:10::6131/128",
                ],
            ),
            (
                "c08_bare_and_cidrs",
                "10.200.0.6/24, 198.51.100.14, 2001:db8:cafe::6/64, fd00:cafe::6",
                vec![
                    "10.200.0.6/24",
                    "2001:db8:cafe::6/64",
                    "198.51.100.14/32",
                    "fd00:cafe::6/128",
                ],
            ),
            (
                "c09_whitespace",
                "192.0.2.2/32 ,\t 2001:db8:10::2/128\n10.8.2.2/32",
                vec!["192.0.2.2/32", "2001:db8:10::2/128", "10.8.2.2/32"],
            ),
            (
                "c10_invalid",
                "999.999.999.999/32, not-an-ip, 2001:db8::gggg/128, 192.0.2.2/33",
                vec!["10.8.0.2/32"],
            ),
            (
                "c11_dups",
                "172.16.0.2/32, 172.16.0.2/32, 2001:db8:10::2/128, 2001:db8:10::2/128",
                vec!["172.16.0.2/32", "2001:db8:10::2/128"],
            ),
            ("c12_empty", "   ,  ", vec!["10.8.0.2/32"]),
            (
                "c13_mixed",
                "172.16.0.2/32, invalid-ip, 2001:db8:10::2/128, 10.0.0.1/99",
                vec!["172.16.0.2/32", "2001:db8:10::2/128"],
            ),
        ];

        for (idx, (id, addrs, _)) in cases.iter().enumerate() {
            store.outbound_sources.push(make_awg(idx, id, addrs));
            store.sections.push(RoutingSection {
                id: format!("sec_{id}"),
                enabled: true,
                label: id.to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec![id.to_string()],
                user_domains: vec![format!("{id}.example.org")],
                ..Default::default()
            });
        }

        store.outbound_sources.push(OutboundSource {
            id: "amnezia_fallback".to_string(),
            enabled: true,
            source_type: "amnezia_config".to_string(),
            wg_endpoint: "198.51.100.11:51820".to_string(),
            wg_private_key: "cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ=".to_string(),
            wg_peer_public_key: "QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI=".to_string(),
            wg_local_address: "10.9.0.2/32, fd00:9::2/128".to_string(),
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_amz_fb".to_string(),
            enabled: true,
            label: "sec_amz_fb".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["amnezia_fallback".to_string()],
            user_domains: vec!["amzfb.example.org".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config_with_wan6(&store, true).expect("compile dualstack cfg");
        let eps = cfg["endpoints"].as_array().expect("endpoints array");
        for (id, _, expected) in &cases {
            let tag = format!("wg-{id}");
            let ep = eps
                .iter()
                .find(|e| e["tag"] == tag)
                .unwrap_or_else(|| panic!("missing endpoint {tag}"));
            assert_eq!(ep["address"], json!(expected), "case {id} mismatch");
        }
        let amz_ep = eps
            .iter()
            .find(|e| e["tag"] == "awg-amnezia_fallback")
            .expect("amnezia_fallback ep");
        assert_eq!(amz_ep["address"], json!(["10.9.0.2/32", "fd00:9::2/128"]));
    }

    #[test]
    fn test_issue689_reserved_warp_awg_and_zero_hpk_safety() {
        assert_eq!(parse_wg_reserved("98,154,54"), Some([98, 154, 54]));
        assert_eq!(parse_wg_reserved("[98, 154, 54]"), Some([98, 154, 54]));
        assert_eq!(parse_wg_reserved("98 154 54"), Some([98, 154, 54]));
        assert_eq!(parse_wg_reserved("Ypo2"), Some([98, 154, 54]));
        assert_eq!(parse_wg_reserved("1,2"), None);
        assert_eq!(parse_wg_reserved("1,2,3,4"), None);
        assert_eq!(parse_wg_reserved("not-base64!"), None);

        let mut store = RouterStoreData::factory_defaults();
        store.outbound_sources.push(OutboundSource {
            id: "awg_res_ok".to_string(),
            enabled: true,
            source_type: "awg".to_string(),
            wg_endpoint: "198.51.100.2:51820".to_string(),
            wg_private_key: "cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ=".to_string(),
            wg_peer_public_key: "QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI=".to_string(),
            wg_local_address: "172.16.0.2/32, fd00::2/128".to_string(),
            wg_reserved: "98,154,54".to_string(),
            awg_jc: 4,
            awg_jmin: 40,
            awg_jmax: 70,
            awg_h1: "1".to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "awg_res_h1".to_string(),
            enabled: true,
            source_type: "awg".to_string(),
            wg_endpoint: "198.51.100.3:51820".to_string(),
            wg_private_key: "cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ=".to_string(),
            wg_peer_public_key: "QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI=".to_string(),
            wg_local_address: "172.16.0.3/32".to_string(),
            wg_reserved: "98,154,54".to_string(),
            awg_h1: "12345".to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "awg_res_hpk".to_string(),
            enabled: true,
            source_type: "awg".to_string(),
            wg_endpoint: "198.51.100.4:51820".to_string(),
            wg_private_key: "cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ=".to_string(),
            wg_peer_public_key: "QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI=".to_string(),
            wg_local_address: "172.16.0.4/32".to_string(),
            wg_reserved: "98,154,54".to_string(),
            awg_header_protection_key: "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=".to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "warp_awg".to_string(),
            enabled: true,
            source_type: "warp".to_string(),
            warp_server: "162.159.192.1".to_string(),
            warp_server_port: 2408,
            warp_private_key: "cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ=".to_string(),
            warp_peer_public_key: "bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo=".to_string(),
            warp_local_address: "172.16.0.2/32, fd00::2/128".to_string(),
            warp_mtu: 1280,
            warp_reserved: "Ypo2".to_string(),
            warp_fake_packets: "5-10".to_string(),
            warp_fake_packets_size: "40-100".to_string(),
            warp_fake_packets_delay: "20-250".to_string(),
            warp_fake_packets_mode: "m4".to_string(),
            awg_keepalive: "25".to_string(),
            awg_jc: 4,
            awg_jmin: 40,
            awg_jmax: 70,
            awg_h1: "1".to_string(),
            awg_i1: "<b 0xc700000001>".to_string(),
            awg_content_padding_addition: "10".to_string(),
            ..Default::default()
        });
        for id in ["awg_res_ok", "awg_res_h1", "awg_res_hpk", "warp_awg"] {
            store.sections.push(RoutingSection {
                id: format!("sec_{id}"),
                enabled: true,
                label: id.to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec![id.to_string()],
                user_domains: vec![format!("{id}.example.org")],
                ..Default::default()
            });
        }

        let cfg = compile_core_config_with_wan6(&store, true).expect("compile cfg");
        let eps = cfg["endpoints"].as_array().expect("endpoints");

        let ep_ok = eps.iter().find(|e| e["tag"] == "wg-awg_res_ok").unwrap();
        assert_eq!(ep_ok["peers"][0]["reserved"], json!([98, 154, 54]));

        let ep_h1 = eps.iter().find(|e| e["tag"] == "wg-awg_res_h1").unwrap();
        assert!(ep_h1["peers"][0].get("reserved").is_none());

        let ep_hpk = eps.iter().find(|e| e["tag"] == "wg-awg_res_hpk").unwrap();
        assert!(ep_hpk["peers"][0].get("reserved").is_none());

        let ep_warp = eps.iter().find(|e| e["tag"] == "warp-warp_awg").unwrap();
        assert_eq!(ep_warp["peers"][0]["reserved"], json!([98, 154, 54]));
        assert_eq!(
            ep_warp["peers"][0]["persistent_keepalive_interval"],
            json!(25)
        );
        assert_eq!(ep_warp["jc"], json!(4));
        assert_eq!(ep_warp["jmin"], json!(40));
        assert_eq!(ep_warp["jmax"], json!(70));
        assert_eq!(ep_warp["s1"], json!(0));
        assert_eq!(ep_warp["s2"], json!(0));
        assert_eq!(ep_warp["h1"], json!(1));
        assert_eq!(ep_warp["i1"], json!("<b 0xc700000001>"));
        assert_eq!(ep_warp["content_padding_addition"], json!(10));
        assert!(ep_warp.get("fake_packets").is_none());
        assert!(ep_warp.get("fake_packets_size").is_none());
        assert!(ep_warp.get("fake_packets_delay").is_none());
        assert!(ep_warp.get("fake_packets_mode").is_none());
    }

    #[test]
    fn test_find_local_initial_ruleset_avoids_basename_collision_issue_704() {
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tachyon_collision_{uniq}"));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let dir_str = dir.to_string_lossy().into_owned();

        let geosite_url = "https://example.test/geosite/telegram.srs";
        let geoip_url = "https://example.test/geoip/telegram.srs";
        let geosite_tag = custom_ruleset_tag("remote", geosite_url);
        let geoip_tag = custom_ruleset_tag("remote", geoip_url);
        assert_ne!(geosite_tag, geoip_tag);

        let geosite_cached =
            remote_ruleset_cache_path(&dir_str, geosite_url).expect("geosite cache path");
        let geoip_cached =
            remote_ruleset_cache_path(&dir_str, geoip_url).expect("geoip cache path");
        std::fs::write(&geosite_cached, b"SRS\x01geosite").expect("write geosite");
        std::fs::write(&geoip_cached, b"SRS\x01geoip").expect("write geoip");
        // Even if a bare telegram.srs exists, hashed tag paths must win without collision.
        std::fs::write(dir.join("telegram.srs"), b"SRS\x01bare").expect("write bare");

        let found_geosite =
            find_local_initial_ruleset_path(&dir_str, &geosite_tag, geosite_url).expect("geosite");
        let found_geoip =
            find_local_initial_ruleset_path(&dir_str, &geoip_tag, geoip_url).expect("geoip");
        assert!(found_geosite.ends_with(&format!("{geosite_tag}.srs")));
        assert!(found_geoip.ends_with(&format!("{geoip_tag}.srs")));
        assert_ne!(found_geosite, found_geoip);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_mwan3_compat_disables_auto_detect_and_default_interface() {
        let mut store = RouterStoreData::default();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.enable_output_network_interface = true;
        store.settings.output_network_interface = "wan".to_string();
        store.settings.mwan3_compat = false;

        let default_cfg = compile_core_config(&store).expect("default compile_core_config");
        assert_eq!(default_cfg["route"]["default_interface"], json!("wan"));
        assert_eq!(default_cfg["route"]["auto_detect_interface"], json!(false));

        let default_safe = compile_safe_minimal_core_config(&store);
        assert_eq!(default_safe["route"]["auto_detect_interface"], json!(true));

        store.settings.mwan3_compat = true;
        let mwan_cfg = compile_core_config(&store).expect("mwan3 compile_core_config");
        assert!(mwan_cfg["route"].get("default_interface").is_none());
        assert_eq!(mwan_cfg["route"]["auto_detect_interface"], json!(false));

        let mwan_safe = compile_safe_minimal_core_config(&store);
        assert_eq!(mwan_safe["route"]["auto_detect_interface"], json!(false));
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_server_isolation_precedes_bypass_policies_covers_all_modes_and_mixed_dns() {
        for mode in ["rules", "direct", "section"] {
            let mut store = RouterStoreData::factory_defaults();
            store.settings.excluded_ips = vec!["10.0.0.50".to_string()];
            store.settings.wifi_calling_direct = true;
            store.settings.isolate_p2p = true;
            store.settings.ipv6_mode = "disabled".to_string();
            store.sections.push(RoutingSection {
                id: "sec_custom".to_string(),
                enabled: true,
                label: "Custom".to_string(),
                action: "direct".to_string(),
                ..Default::default()
            });
            store.servers.push(InboundServer {
                id: "vless_iso".to_string(),
                enabled: true,
                label: "VLESS".to_string(),
                protocol: "vless".to_string(),
                listen_port: 8443,
                server_uuid: "11111111-1111-1111-1111-111111111111".to_string(),
                isolate_lan_for_users: true,
                routing_mode: mode.to_string(),
                routing_section: "sec_custom".to_string(),
                ..Default::default()
            });
            store.servers.push(InboundServer {
                id: "socks_open".to_string(),
                enabled: true,
                label: "OpenSocks".to_string(),
                protocol: "socks".to_string(),
                listen_port: 1082,
                isolate_lan_for_users: false,
                ..Default::default()
            });

            let cfg = compile_core_config(&store).expect("compile isolation parity");
            let rules = cfg["route"]["rules"].as_array().unwrap();
            assert_eq!(rules[0]["action"], json!("sniff"));

            let iso_last = rules
                .iter()
                .rposition(|r| r["inbound"] == json!(["srv-vless_iso"]) && r["action"] == "reject")
                .expect("last isolation reject");
            let excl_pos = rules
                .iter()
                .position(|r| r.get("source_ip_cidr").is_some() && r["outbound"] == "direct")
                .expect("excluded_ips rule");
            let wificall_pos = rules
                .iter()
                .position(|r| r["port"] == json!([500, 4500]))
                .expect("wifi_calling_direct rule");
            assert!(
                iso_last < excl_pos && iso_last < wificall_pos,
                "mode={mode}: isolation rules must execute before excluded_ips and wifi_calling_direct"
            );

            // Both ipv4 and ipv6 private CIDRs must be blocked even with ipv6 disabled.
            let cidr_rule = rules
                .iter()
                .find(|r| {
                    r["inbound"] == json!(["srv-vless_iso"])
                        && r["action"] == "reject"
                        && r["ip_cidr"].is_array()
                })
                .expect("cidr reject");
            assert!(
                cidr_rule["ip_cidr"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("::1/128"))
            );
            assert!(
                cidr_rule["ip_cidr"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("198.18.0.0/15"))
            );

            // First DNS rule must isolate srv-vless_iso to dns-remote even when socks_open allows LAN.
            let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
            assert_eq!(dns_rules[0]["action"], json!("route"));
            assert_eq!(dns_rules[0]["inbound"], json!(["srv-vless_iso"]));
            assert_eq!(dns_rules[0]["server"], json!("dns-remote"));
        }

        // Public CIDR in isolated_subnets must not be suppressed by ip_is_private:true.
        let mut store = RouterStoreData::factory_defaults();
        store.servers.push(InboundServer {
            id: "http_sub".to_string(),
            enabled: true,
            label: "HTTP".to_string(),
            protocol: "http".to_string(),
            listen_port: 8080,
            isolate_lan_for_users: true,
            isolated_subnets: vec!["203.0.113.0/24".to_string()],
            ..Default::default()
        });
        let cfg = compile_core_config(&store).expect("compile explicit subnet");
        let rules = cfg["route"]["rules"].as_array().unwrap();
        let explicit_rule = rules
            .iter()
            .find(|r| {
                r["inbound"] == json!(["srv-http_sub"])
                    && r["action"] == "reject"
                    && r["ip_cidr"] == json!(["203.0.113.0/24"])
            })
            .expect("explicit subnet reject");
        assert!(explicit_rule.get("ip_is_private").is_none());
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_server_subscription_mode_selected_filters_servers() {
        let mut store = RouterStoreData::factory_defaults();
        store.servers.push(InboundServer {
            id: "srv_a".to_string(),
            enabled: true,
            label: "TestA".to_string(),
            protocol: "vless".to_string(),
            listen_port: 8443,
            server_uuid: "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
            security: "tls".to_string(),
            ..Default::default()
        });
        store.servers.push(InboundServer {
            id: "srv_b".to_string(),
            enabled: true,
            label: "TestB".to_string(),
            protocol: "vless".to_string(),
            listen_port: 8444,
            server_uuid: "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
            security: "tls".to_string(),
            ..Default::default()
        });

        let all_plain = build_router_subscription_payload(&store, Some("vpn.example.com"), "plain");
        assert!(all_plain.contains("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa"));
        assert!(all_plain.contains("bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb"));

        store.settings.server_subscription_mode = "selected".to_string();
        store.settings.server_subscription_servers = vec!["srv_a".to_string()];
        let sel_plain = build_router_subscription_payload(&store, Some("vpn.example.com"), "plain");
        assert!(sel_plain.contains("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa"));
        assert!(!sel_plain.contains("bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb"));

        store.settings.server_subscription_servers.clear();
        let empty_plain =
            build_router_subscription_payload(&store, Some("vpn.example.com"), "plain");
        assert!(empty_plain.is_empty());
    }

    #[test]
    fn test_chapters_1_3_dns_optimistic_serve_stale_store_rdrc_mdns_dhcp_and_match_response() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.dns_optimistic = true;
        store.settings.dns_optimistic_timeout = "1h".to_string();
        store.settings.dns_serve_stale = true;
        store.settings.dns_serve_stale_timeout = "24h".to_string();
        store.settings.store_rdrc = true;
        store.settings.dns_mdns_enabled = true;
        store.settings.dns_dhcp_fallback = true;
        store.settings.bootstrap_dns_servers.clear();
        store.settings.dns_servers = vec!["https://1.1.1.1/dns-query".to_string()];
        store.settings.dns_response_guard = true;
        store.settings.dns_response_spoof_rcodes =
            vec!["NXDOMAIN".to_string(), "REFUSED".to_string()];
        store.settings.dns_response_spoof_answers = vec!["127.0.0.1".to_string()];

        store.sections.push(RoutingSection {
            id: "sec_proxy".to_string(),
            enabled: true,
            label: "Proxy".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["out_vless".to_string()],
            user_domains: vec!["guarded.example".to_string()],
            routed_dns_enabled: true,
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "out_vless".to_string(),
            enabled: true,
            name: "Edge".to_string(),
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa@198.51.100.10:443?type=tcp#Edge"
                    .to_string(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "Edge",
                "198.51.100.10",
                443,
                "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa",
            )],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile core config");
        let dns = &cfg["dns"];
        assert_eq!(
            dns["optimistic"],
            json!({ "enabled": true, "timeout": "1h" })
        );
        assert_eq!(
            dns["serve_stale"],
            json!({ "enabled": true, "timeout": "24h" })
        );
        assert_eq!(cfg["experimental"]["cache_file"]["store_rdrc"], json!(true));

        let servers = dns["servers"].as_array().unwrap();
        assert!(
            servers
                .iter()
                .any(|s| s["tag"] == "dns-mdns" && s["type"] == "mdns")
        );
        assert!(
            servers
                .iter()
                .any(|s| s["tag"] == "dns-dhcp" && s["type"] == "dhcp")
        );
        assert!(
            !servers
                .iter()
                .any(|s| s["type"] == "udp" && s["server"] == "77.88.8.8"),
            "dhcp DNS server replaces hardcoded 77.88.8.8 when dns_dhcp_fallback is active"
        );

        let dns_rules = dns["rules"].as_array().unwrap();
        assert!(
            dns_rules
                .iter()
                .any(|r| r["domain_suffix"] == json!([".local"]) && r["server"] == "dns-mdns")
        );
        assert!(dns_rules.iter().any(|r| {
            r["match_response"] == json!(true)
                && r["response_rcode"].is_array()
                && r["server"] == "dns-remote"
        }));
        assert!(dns_rules.iter().any(|r| {
            r["match_response"] == json!(true)
                && r["response_answer"] == json!(["127.0.0.1"])
                && r["server"] == "dns-remote"
        }));
    }

    #[test]
    fn test_chapters_1_3_openvpn_openconnect_split_dns_and_globalprotect_flavor() {
        let mut store = RouterStoreData::factory_defaults();
        store.outbound_sources.push(OutboundSource {
            id: "out_gp".to_string(),
            enabled: true,
            name: "CorpGP".to_string(),
            source_type: "openconnect".to_string(),
            server: "vpn.corp.example".to_string(),
            server_port: 443,
            username: "alice".to_string(),
            password: "secret".to_string(),
            openconnect_protocol: "globalprotect".to_string(),
            openconnect_hip_report: true,
            vpn_dns_domains: vec!["corp.local".to_string(), "intranet.corp".to_string()],
            vpn_disable_default_resolvers: false,
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "out_ovpn".to_string(),
            enabled: true,
            name: "LabOVPN".to_string(),
            source_type: "openvpn".to_string(),
            server: "ovpn.lab.example".to_string(),
            server_port: 1194,
            vpn_dns_domains: vec!["lab.internal".to_string()],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_corp".to_string(),
            enabled: true,
            label: "Corp".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["out_gp".to_string(), "out_ovpn".to_string()],
            user_domains: vec!["app.corp.local".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile vpn config");
        let obs = cfg["outbounds"].as_array().unwrap();
        let gp = obs
            .iter()
            .find(|o| o["type"] == "openconnect")
            .expect("openconnect outbound");
        assert_eq!(gp["flavor"], json!("globalprotect"));
        assert_eq!(gp["hip_report"], json!(true));

        let dns_servers = cfg["dns"]["servers"].as_array().unwrap();
        assert!(
            dns_servers
                .iter()
                .any(|s| s["type"] == "openconnect" && s["endpoint"] == gp["tag"])
        );
        assert!(
            dns_servers
                .iter()
                .any(|s| s["type"] == "openvpn" && s["endpoint"].as_str().is_some())
        );

        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        assert!(dns_rules.iter().any(|r| {
            r["domain_suffix"] == json!(["corp.local", "intranet.corp"])
                && r["server"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("dns-oc-"))
        }));
        assert!(dns_rules.iter().any(|r| {
            r["domain_suffix"] == json!(["lab.internal"])
                && r["server"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("dns-ovpn-"))
        }));
    }

    #[test]
    fn test_openvpn_internal_domains_fakeip_dns_and_route_resolve_order() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.fakeip_enabled = true;
        store.outbound_sources.push(OutboundSource {
            id: "out_ovpn".to_string(),
            enabled: true,
            name: "CorpOVPN".to_string(),
            source_type: "openvpn".to_string(),
            server: "ovpn.corp.example".to_string(),
            server_port: 1194,
            vpn_dns_domains: vec!["corp.example".to_string()],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_corp".to_string(),
            enabled: true,
            label: "Corp".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["out_ovpn".to_string()],
            user_domains: vec!["corp.example".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile openvpn fakeip");
        let dns_servers = cfg["dns"]["servers"].as_array().unwrap();
        let ovpn_dns_tag = dns_servers
            .iter()
            .find(|s| s["type"] == "openvpn")
            .and_then(|s| s["tag"].as_str())
            .expect("openvpn dns server must be registered")
            .to_string();
        assert!(ovpn_dns_tag.starts_with("dns-ovpn-"));

        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        let idx_fakeip = dns_rules
            .iter()
            .position(|r| {
                r["domain_suffix"] == json!(["corp.example"])
                    && r["query_type"] == json!(["A"])
                    && r["server"] == "dns-fakeip"
            })
            .expect("dns.rules must route corp.example A queries to dns-fakeip");
        let idx_ovpn_dns = dns_rules
            .iter()
            .position(|r| {
                r["domain_suffix"] == json!(["corp.example"]) && r["server"] == ovpn_dns_tag
            })
            .expect("dns.rules must keep fallback route for corp.example to dns-ovpn-*");
        assert!(idx_fakeip < idx_ovpn_dns);

        let route_rules = cfg["route"]["rules"].as_array().unwrap();
        let idx_hijack = route_rules
            .iter()
            .position(|r| r["action"] == "hijack-dns")
            .expect("hijack-dns rule");
        let idx_resolve = route_rules
            .iter()
            .position(|r| {
                r["action"] == "resolve"
                    && r["domain_suffix"] == json!(["corp.example"])
                    && r["server"] == ovpn_dns_tag
            })
            .expect("route.rules must emit resolve rule for corp.example via dns-ovpn-*");
        let idx_sec_outbound = route_rules
            .iter()
            .position(|r| {
                r["domain_suffix"] == json!(["corp.example"])
                    && r.get("outbound").and_then(Value::as_str).is_some()
            })
            .expect("section outbound rule");
        assert!(idx_hijack < idx_resolve);
        assert!(idx_resolve < idx_sec_outbound);

        // When FakeIP is disabled, no dns-fakeip or resolve rule is emitted for corp.example.
        let mut store_nofake = store.clone();
        store_nofake.settings.fakeip_enabled = false;
        let cfg_nofake =
            compile_core_config_with_wan6(&store_nofake, false).expect("compile no-fakeip");
        let dns_rules_nofake = cfg_nofake["dns"]["rules"].as_array().unwrap();
        assert!(!dns_rules_nofake.iter().any(|r| r["server"] == "dns-fakeip"));
        assert!(dns_rules_nofake.iter().any(|r| {
            r["domain_suffix"] == json!(["corp.example"]) && r["server"] == ovpn_dns_tag
        }));
        let route_rules_nofake = cfg_nofake["route"]["rules"].as_array().unwrap();
        assert!(!route_rules_nofake.iter().any(|r| {
            r["action"] == "resolve"
                && (r["domain_suffix"] == json!(["corp.example"]) || r["server"] == ovpn_dns_tag)
        }));

        // When a domain comes exclusively from a section with disable_fakeip=true,
        // do not force dns-fakeip or action=resolve for it.
        let mut store_sec_nofake = RouterStoreData::factory_defaults();
        store_sec_nofake.settings.fakeip_enabled = true;
        store_sec_nofake.outbound_sources.push(OutboundSource {
            id: "out_ovpn".to_string(),
            enabled: true,
            name: "CorpOVPN".to_string(),
            source_type: "openvpn".to_string(),
            server: "ovpn.corp.example".to_string(),
            server_port: 1194,
            ..Default::default()
        });
        store_sec_nofake.sections.push(RoutingSection {
            id: "sec_corp".to_string(),
            enabled: true,
            label: "Corp".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["out_ovpn".to_string()],
            dns_domains: vec!["only-real.example".to_string()],
            disable_fakeip: true,
            ..Default::default()
        });
        let cfg_sec_nofake = compile_core_config_with_wan6(&store_sec_nofake, false)
            .expect("compile disable_fakeip");
        assert!(
            !cfg_sec_nofake["dns"]["rules"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["domain_suffix"] == json!(["only-real.example"])
                    && r["server"] == "dns-fakeip")
        );
        assert!(
            !cfg_sec_nofake["route"]["rules"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["action"] == "resolve"
                    && r["domain_suffix"] == json!(["only-real.example"]))
        );
    }

    #[test]
    fn test_dns_reverse_mapping_and_sniff_exclusions_config_gen() {
        let mut store = RouterStoreData::factory_defaults();
        let cfg_default =
            compile_core_config_with_wan6(&store, false).expect("compile default settings");
        assert_eq!(cfg_default["dns"]["reverse_mapping"], json!(true));
        assert_eq!(
            cfg_default["route"]["rules"][0],
            json!({ "action": "sniff" })
        );

        let safe_default = compile_safe_minimal_core_config(&store);
        assert_eq!(safe_default["dns"]["reverse_mapping"], json!(true));
        assert_eq!(
            safe_default["route"]["rules"][0],
            json!({ "action": "sniff" })
        );

        store.settings.dns_reverse_mapping = false;
        store.settings.sniff_ips_excluded = vec![
            " 203.0.113.10/32 ".to_string(),
            "".to_string(),
            "203.0.113.10/32".to_string(),
        ];
        store.settings.sniff_domains_excluded = vec![
            " corp.example ".to_string(),
            "   ".to_string(),
            "corp.example".to_string(),
        ];

        let cfg_custom =
            compile_core_config_with_wan6(&store, false).expect("compile custom sniff settings");
        assert_eq!(cfg_custom["dns"]["reverse_mapping"], json!(false));
        assert_eq!(
            cfg_custom["route"]["rules"][0],
            json!({
                "action": "sniff",
                "ips_excluded": ["203.0.113.10/32"],
                "domains_excluded": ["corp.example"]
            })
        );

        let safe_custom = compile_safe_minimal_core_config(&store);
        assert_eq!(safe_custom["dns"]["reverse_mapping"], json!(false));
        assert_eq!(
            safe_custom["route"]["rules"][0],
            json!({
                "action": "sniff",
                "ips_excluded": ["203.0.113.10/32"],
                "domains_excluded": ["corp.example"]
            })
        );
    }

    #[test]
    fn test_chapters_1_3_route_neighbors_overrides_inline_ruleset_and_trs_delta_flags() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.clash_mode = "work".to_string();
        store.outbound_sources.push(OutboundSource {
            id: "out_n".to_string(),
            enabled: true,
            name: "Node1".to_string(),
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb@198.51.100.20:443?type=tcp#Node1"
                    .to_string(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "Node1",
                "198.51.100.20",
                443,
                "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb",
            )],
            ..Default::default()
        });
        store.conditions.push(TrafficCondition {
            id: "cond_inline_dev".to_string(),
            enabled: true,
            name: "WorkMac".to_string(),
            source_macs: vec!["aa:bb:cc:dd:ee:01".to_string()],
            source_hostnames: vec!["workstation".to_string()],
            clash_modes: vec!["work".to_string()],
            user_domains: vec!["internal.example".to_string()],
            user_subnets: vec!["10.20.0.0/16".to_string()],
            community_lists: vec!["youtube".to_string()],
            use_inline_ruleset: true,
            override_address: "198.51.100.99".to_string(),
            override_port: 8443,
            udp_timeout: "45s".to_string(),
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_dev".to_string(),
            enabled: true,
            label: "DevWork".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["out_n".to_string()],
            condition_refs: vec!["cond_inline_dev".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile route chapters 1-3");
        assert_eq!(cfg["route"]["find_neighbor"], json!(true));
        assert_eq!(
            cfg["route"]["dhcp_lease_files"],
            json!(["/tmp/dhcp.leases"])
        );
        assert_eq!(
            cfg["experimental"]["clash_api"]["default_mode"],
            json!("work")
        );

        let rule_sets = cfg["route"]["rule_set"].as_array().unwrap();
        let inline_rs = rule_sets
            .iter()
            .find(|rs| rs["type"] == "inline")
            .expect("inline rule_set generated");
        let inline_rules = inline_rs["rules"].as_array().unwrap();
        assert!(
            inline_rules
                .iter()
                .any(|r| r["domain_suffix"] == json!(["internal.example"]))
        );
        assert!(
            inline_rules
                .iter()
                .any(|r| r["ip_cidr"] == json!(["10.20.0.0/16"]))
        );

        let yt_rs = rule_sets
            .iter()
            .find(|rs| rs["tag"] == "trs-youtube")
            .expect("trs-youtube remote rule_set");
        assert_eq!(yt_rs["mmap"], json!(true));
        assert_eq!(yt_rs["delta_update"], json!(true));

        let rules = cfg["route"]["rules"].as_array().unwrap();
        assert!(rules.iter().any(|r| {
            r["source_mac_address"] == json!(["aa:bb:cc:dd:ee:01"])
                && r["source_hostname"] == json!(["workstation"])
                && r["clash_mode"] == json!(["work"])
                && r["override_address"] == json!("198.51.100.99")
                && r["override_port"] == json!(8443)
                && r["udp_timeout"] == json!("45s")
        }));
    }

    #[test]
    fn test_tunnel_vpn_dns_not_emitted_without_configured_domains() {
        let mut store = RouterStoreData::factory_defaults();
        store.outbound_sources.push(OutboundSource {
            id: "out_gp_nodom".to_string(),
            enabled: true,
            name: "SubOpenConnect".to_string(),
            source_type: "openconnect".to_string(),
            server: "vpn.example.org".to_string(),
            server_port: 443,
            username: "u".to_string(),
            password: "p".to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "out_ovpn_nodom".to_string(),
            enabled: true,
            name: "SubOpenVPN".to_string(),
            source_type: "openvpn".to_string(),
            server: "ovpn.example.org".to_string(),
            server_port: 1194,
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_sub".to_string(),
            enabled: true,
            label: "Sub".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["out_gp_nodom".to_string(), "out_ovpn_nodom".to_string()],
            user_domains: vec!["example.com".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile config without tunnel split-dns");
        let dns_servers = cfg["dns"]["servers"].as_array().unwrap();
        assert!(
            !dns_servers
                .iter()
                .any(|s| matches!(s["type"].as_str(), Some("openconnect" | "openvpn"))),
            "must not emit openconnect/openvpn dns servers when split-DNS domains are empty: {dns_servers:?}"
        );
    }

    #[test]
    fn test_safe_minimal_stays_strictly_minimal() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.dns_optimistic = true;
        store.settings.dns_serve_stale = true;
        store.settings.store_rdrc = true;
        store.settings.dns_dhcp_fallback = true;
        store.settings.bootstrap_dns_servers.clear();

        let safe = compile_safe_minimal_core_config(&store);
        let servers = safe["dns"]["servers"].as_array().unwrap();
        assert!(
            !servers.iter().any(|s| s["type"] == "dhcp"),
            "safe_minimal must not depend on dhcp dns server: {servers:?}"
        );
        assert!(servers.iter().any(|s| s["tag"] == "dns-bootstrap"
            && s["type"] == "udp"
            && s["server"] == "77.88.8.8"));
        assert!(safe["dns"].get("optimistic").is_none());
        assert!(safe["dns"].get("serve_stale").is_none());
        assert!(safe["experimental"].get("cache_file").is_none());
        assert!(safe["experimental"]["clash_api"].is_object());
    }

    #[test]
    fn test_openvpn_ovpn_profile_compiles_into_valid_endpoint() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(OutboundSource {
            id: "OVPN".to_string(),
            enabled: true,
            name: "OVPN".to_string(),
            source_type: "openvpn".to_string(),
            username: "alice".to_string(),
            password: "secret".to_string(),
            openvpn_config: concat!(
                "client\n",
                "proto tcp-client\n",
                "remote vpn.example.com 443\n",
                "data-ciphers AES-256-GCM:CHACHA20-POLY1305\n",
                "auth sha256\n",
                "remote-cert-tls server\n",
                "key-direction 1\n",
                "<ca>\n-----BEGIN CERTIFICATE-----\nTESTCA\n-----END CERTIFICATE-----\n</ca>\n",
                "<cert>\n-----BEGIN CERTIFICATE-----\nTESTCERT\n-----END CERTIFICATE-----\n</cert>\n",
                "<key>\n-----BEGIN PRIVATE KEY-----\nTESTKEY\n-----END PRIVATE KEY-----\n</key>\n",
                "<tls-auth>\n-----BEGIN OpenVPN Static key V1-----\nTESTTA\n-----END OpenVPN Static key V1-----\n</tls-auth>\n",
            )
            .to_string(),
            cached_nodes: vec![ParsedProxyNode {
                tag: "openvpn-OVPN".to_string(),
                protocol: "openvpn-client".to_string(),
                server: "vpn.example.com".to_string(),
                server_port: 443,
                outbound_json: json!({
                    "type": "openvpn-client",
                    "tag": "openvpn-OVPN",
                    "server": "vpn.example.com",
                    "server_port": 443,
                    "network": "tcp",
                    "data_ciphers": ["AES-256-GCM", "CHACHA20-POLY1305"],
                    "auth": "SHA256",
                    "tls": {
                        "remote_certificate_tls": "server",
                        "certificate": "-----BEGIN CERTIFICATE-----\nTESTCA\n-----END CERTIFICATE-----",
                        "client_certificate": "-----BEGIN CERTIFICATE-----\nTESTCERT\n-----END CERTIFICATE-----",
                        "client_key": "-----BEGIN PRIVATE KEY-----\nTESTKEY\n-----END PRIVATE KEY-----",
                        "control_wrap": {
                            "type": "tls_auth",
                            "key": "-----BEGIN OpenVPN Static key V1-----\nTESTTA\n-----END OpenVPN Static key V1-----",
                            "direction": "1"
                        }
                    }
                }),
                ..Default::default()
            }],
            ..Default::default()
        });

        store.sections.push(RoutingSection {
            id: "sec_ovpn_test".to_string(),
            enabled: true,
            action: "connection".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["OVPN".to_string()],
            user_domains: vec!["ovpn.example".to_string()],
            ..Default::default()
        });
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile ovpn");
        let outbounds = cfg["outbounds"].as_array().unwrap();
        assert!(
            !outbounds
                .iter()
                .any(|o| matches!(o["type"].as_str(), Some("openvpn" | "openvpn-client"))),
            "openvpn must not remain in outbounds: {outbounds:?}"
        );

        let ep = cfg["endpoints"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["tag"] == "openvpn-OVPN")
            .expect("openvpn-OVPN endpoint");
        assert_eq!(ep["type"], "openvpn-client");
        assert_eq!(ep["server"], "vpn.example.com");
        assert_eq!(ep["server_port"], 443);
        assert_eq!(ep["network"], "tcp");
        assert!(ep.get("cipher").is_none());
        assert_eq!(
            ep["data_ciphers"],
            json!(["AES-256-GCM", "CHACHA20-POLY1305"])
        );
        assert_eq!(ep["auth"], "SHA256");
        assert!(ep["tls"].get("certificate_authority").is_none());
        assert!(
            ep["tls"]["certificate"]
                .as_str()
                .unwrap()
                .contains("TESTCA")
        );
        assert!(
            ep["tls"]["client_certificate"]
                .as_str()
                .unwrap()
                .contains("TESTCERT")
        );
        assert!(
            ep["tls"]["client_key"]
                .as_str()
                .unwrap()
                .contains("TESTKEY")
        );
        assert_eq!(ep["tls"]["control_wrap"]["type"], "tls_auth");
        assert_eq!(ep["tls"]["control_wrap"]["direction"], "client");
        assert!(
            ep["tls"]["control_wrap"]["key"]
                .as_str()
                .unwrap()
                .contains("TESTTA")
        );
    }

    #[test]
    fn test_openvpn_split_fields_and_legacy_custom_json_normalize() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(OutboundSource {
            id: "secovpn".to_string(),
            enabled: true,
            name: "Split OVPN".to_string(),
            source_type: "openvpn".to_string(),
            server: "split.example.org".to_string(),
            server_port: 1194,
            openvpn_proto: "udp".to_string(),
            openvpn_cipher: "AES-256-GCM".to_string(),
            openvpn_auth: "sha512".to_string(),
            openvpn_ca: "CA_PEM".to_string(),
            openvpn_tls_crypt: "CRYPT_PEM".to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "legacyovpn".to_string(),
            enabled: true,
            name: "Legacy JSON OVPN".to_string(),
            source_type: "custom_json".to_string(),
            custom_json: json!({
                "type": "openvpn",
                "tag": "openvpn-LEGACY",
                "server": "legacy.example.org",
                "server_port": 1194,
                "cipher": "AES-256-GCM",
                "tls": { "enabled": true, "certificate_authority": "OLD_CA" }
            })
            .to_string(),
            ..Default::default()
        });

        store.sections.push(RoutingSection {
            id: "sec_split_ovpn_test".to_string(),
            enabled: true,
            action: "connection".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["secovpn".to_string(), "legacyovpn".to_string()],
            user_domains: vec!["ovpn.example".to_string()],
            ..Default::default()
        });
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile split+legacy ovpn");
        let outbounds = cfg["outbounds"].as_array().unwrap();
        assert!(
            !outbounds
                .iter()
                .any(|o| matches!(o["type"].as_str(), Some("openvpn" | "openvpn-client")))
        );

        let endpoints = cfg["endpoints"].as_array().unwrap();
        let split_ep = endpoints
            .iter()
            .find(|e| e["tag"] == "openvpn-secovpn")
            .expect("split endpoint");
        assert_eq!(split_ep["type"], "openvpn-client");
        assert!(split_ep.get("cipher").is_none());
        assert_eq!(split_ep["data_ciphers"], json!(["AES-256-GCM"]));
        assert_eq!(split_ep["auth"], "SHA512");
        assert_eq!(split_ep["tls"]["certificate"], "CA_PEM");
        assert_eq!(split_ep["tls"]["control_wrap"]["type"], "tls_crypt");

        let legacy_ep = endpoints
            .iter()
            .find(|e| e["tag"] == "openvpn-LEGACY")
            .expect("legacy migrated endpoint");
        assert_eq!(legacy_ep["type"], "openvpn-client");
        assert!(legacy_ep.get("cipher").is_none());
        assert_eq!(legacy_ep["data_ciphers"], json!(["AES-256-GCM"]));
        assert!(legacy_ep["tls"].get("enabled").is_none());
        assert!(legacy_ep["tls"].get("certificate_authority").is_none());
        assert_eq!(legacy_ep["tls"]["certificate"], "OLD_CA");
    }

    #[test]
    fn dns_remote_group_mode_respects_dns_upstream_mode_setting() {
        let find_dns_remote_mode = |cfg: &Value| -> String {
            cfg["dns"]["servers"]
                .as_array()
                .unwrap()
                .iter()
                .find(|s| s["tag"] == "dns-remote")
                .and_then(|s| s["mode"].as_str())
                .unwrap()
                .to_string()
        };

        for (setting, expected) in [
            ("parallel", "parallel"),
            ("sequential", "stable"),
            ("fastest", "fastest"),
            ("  PARALLEL ", "parallel"),
            ("", "stable"),
        ] {
            let mut store = RouterStoreData::default();
            store.settings.dns_upstream_mode = setting.to_string();
            let full_cfg = compile_core_config_with_wan6(&store, false).expect("compile full");
            assert_eq!(
                find_dns_remote_mode(&full_cfg),
                expected,
                "full config failed for setting={setting:?}"
            );
            let safe_cfg = compile_safe_minimal_core_config_with_wan6(&store, false);
            assert_eq!(
                find_dns_remote_mode(&safe_cfg),
                expected,
                "safe config failed for setting={setting:?}"
            );
        }
    }

    #[test]
    fn custom_dns_section_ipv6_overlay_parallel_bypasses_global_aaaa_block_and_supports_tcp_h3() {
        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "disabled".to_string();
        store.settings.dns_response_guard = true;
        store.settings.dns_upstream_mode = "sequential".to_string();
        store.sections = vec![
            RoutingSection {
                id: "alfis_dns".to_string(),
                enabled: true,
                label: "AlfisDNS".to_string(),
                action: "dns".to_string(),
                connection_type: "dns".to_string(),
                dns_type: "udp".to_string(),
                dns_upstream_mode: "parallel".to_string(),
                dns_servers: vec![
                    "udp://[308:84:68:55::]:53".to_string(),
                    "udp://[308:25:40:bd::]:53".to_string(),
                    "udp://[308:62:45:62::]:53".to_string(),
                    "udp://[308:c8:48:45::]:53".to_string(),
                ],
                domains: vec![".ygg".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "tcp_h3_dns".to_string(),
                enabled: true,
                label: "TCPH3DNS".to_string(),
                action: "dns".to_string(),
                connection_type: "dns".to_string(),
                dns_type: "udp".to_string(),
                dns_upstream_mode: "parallel".to_string(),
                dns_servers: vec![
                    "tcp://[308:84:68:55::]:53".to_string(),
                    "h3://dns.google/dns-query".to_string(),
                ],
                domains: vec!["h3.example".to_string()],
                ..Default::default()
            },
        ];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile config");
        let dns_servers = cfg["dns"]["servers"].as_array().unwrap();
        let expected_v6 = [
            "308:84:68:55::",
            "308:25:40:bd::",
            "308:62:45:62::",
            "308:c8:48:45::",
        ];
        for (i, host) in expected_v6.iter().enumerate() {
            let tag = format!("dns-sec-alfis_dns-{}", i + 1);
            let srv = dns_servers
                .iter()
                .find(|s| s["tag"] == tag)
                .unwrap_or_else(|| panic!("missing {tag}"));
            assert_eq!(srv["type"], "udp");
            assert_eq!(srv["server"], *host);
            assert_eq!(srv["server_port"], 53);
        }
        let alfis_group = dns_servers
            .iter()
            .find(|s| s["tag"] == "dns-sec-alfis_dns")
            .expect("alfis group");
        assert_eq!(alfis_group["type"], "group");
        assert_eq!(alfis_group["mode"], "parallel");

        let tcp_srv = dns_servers
            .iter()
            .find(|s| s["tag"] == "dns-sec-tcp_h3_dns-1")
            .expect("tcp ipv6 srv");
        assert_eq!(tcp_srv["type"], "tcp");
        assert_eq!(tcp_srv["server"], "308:84:68:55::");
        assert_eq!(tcp_srv["server_port"], 53);

        let h3_srv = dns_servers
            .iter()
            .find(|s| s["tag"] == "dns-sec-tcp_h3_dns-2")
            .expect("h3 srv");
        assert_eq!(h3_srv["type"], "h3");
        assert_eq!(h3_srv["server"], "dns.google");
        assert_eq!(h3_srv["server_port"], 443);
        assert_eq!(h3_srv["path"], "/dns-query");

        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        let idx_alfis = dns_rules
            .iter()
            .position(|r| {
                r["server"] == "dns-sec-alfis_dns" && r["domain_suffix"] == json!([".ygg"])
            })
            .expect("alfis dns route rule");
        let idx_global_aaaa = dns_rules
            .iter()
            .position(|r| {
                r["query_type"] == json!(["AAAA"])
                    && r["action"] == "predefined"
                    && r["rcode"] == "NOERROR"
            })
            .expect("global AAAA NOERROR rule");
        assert!(
            idx_alfis < idx_global_aaaa,
            "explicit custom DNS rule ({idx_alfis}) must precede global AAAA block ({idx_global_aaaa})"
        );
        assert!(
            dns_rules[idx_alfis].get("match_response").is_none(),
            "explicit custom DNS must not be wrapped by dns_response_guard"
        );
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_socks_server_uci_import_without_auth_does_not_inject_synthetic_users() {
        let sections = serde_json::json!({
            "srv_open_socks": {
                ".type": "server",
                ".name": "srv_open_socks",
                "enabled": "1",
                "label": "Open Socks",
                "protocol": "socks",
                "listen": "0.0.0.0",
                "listen_port": "1080",
                "socks_auth_enabled": "0",
                "server_username": "Open Socks"
            },
            "srv_auth_socks": {
                ".type": "server",
                ".name": "srv_auth_socks",
                "enabled": "1",
                "label": "Auth Socks",
                "protocol": "socks",
                "listen": "0.0.0.0",
                "listen_port": "1081",
                "socks_auth_enabled": "1",
                "server_username": "alice",
                "password": "secret"
            }
        });
        let mut store = RouterStoreData::factory_defaults();
        store.import_from_json_sections(sections.as_object().unwrap());

        let cfg = compile_core_config(&store).expect("compile socks servers");
        let inbounds = cfg["inbounds"].as_array().expect("inbounds");
        let open_inb = inbounds
            .iter()
            .find(|i| i["tag"] == "srv-srv_open_socks")
            .expect("open socks inbound");
        assert_eq!(open_inb["type"], "socks");
        assert!(
            open_inb.get("users").is_none(),
            "open socks server must not emit synthetic users: {open_inb}"
        );

        let auth_inb = inbounds
            .iter()
            .find(|i| i["tag"] == "srv-srv_auth_socks")
            .expect("auth socks inbound");
        assert_eq!(
            auth_inb["users"],
            json!([{ "username": "alice", "password": "secret" }])
        );
    }

    #[test]
    fn test_fakeip_desync_ip_ruleset_vps_clouds_preresolve_order_issue_750() {
        let mut store = crate::store::RouterStoreData::empty_base();
        store.settings.fakeip_enabled = true;
        store.settings.ipv6_mode = "off".to_string();
        store.conditions.push(crate::store::TrafficCondition {
            id: "cond_proxy".to_string(),
            enabled: true,
            name: "ProxyDom".to_string(),
            domains: vec!["example-proxied.com".to_string()],
            ..Default::default()
        });
        store.conditions.push(crate::store::TrafficCondition {
            id: "cond_vps".to_string(),
            enabled: true,
            name: "VPSClouds".to_string(),
            community_lists: vec!["vps_clouds".to_string()],
            client_ips: vec!["192.168.1.50/32".to_string()],
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "sec_proxy".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "node".to_string(),
            condition_refs: vec!["cond_proxy".to_string()],
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "sec_desync".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "desync".to_string(),
            condition_refs: vec!["cond_vps".to_string()],
            ..Default::default()
        });

        let compiled = compile_core_config(&store).expect("compile core config");
        let rules = compiled["route"]["rules"].as_array().expect("route rules");

        let bad_resolve = rules.iter().any(|r| {
            r.get("action").and_then(Value::as_str) == Some("resolve")
                && r.get("rule_set")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| arr.iter().any(|v| v == "trs-vps_clouds"))
        });
        assert!(
            !bad_resolve,
            "resolve rule must not gate on IP-only rule_set trs-vps_clouds before resolution: {rules:?}"
        );

        let proxy_pos = rules
            .iter()
            .position(|r| {
                r.get("domain")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| arr.iter().any(|v| v == "example-proxied.com"))
                    || r.get("domain_suffix")
                        .and_then(Value::as_array)
                        .is_some_and(|arr| arr.iter().any(|v| v == "example-proxied.com"))
            })
            .expect("earlier proxy rule");

        let vps_pos = rules
            .iter()
            .position(|r| {
                r.get("rule_set")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| arr.iter().any(|v| v == "trs-vps_clouds"))
                    && r.get("outbound").is_some()
            })
            .expect("desync trs-vps_clouds route rule");

        let res_pos = rules
            .iter()
            .position(|r| {
                r.get("action").and_then(Value::as_str) == Some("resolve")
                    && r.get("rule_set").is_none()
                    && r.get("ip_cidr").is_none()
                    && r.get("source_ip_cidr") == Some(&json!(["192.168.1.50/32"]))
            })
            .expect("unconditional scoped resolve rule before trs-vps_clouds");

        assert!(
            proxy_pos < res_pos && res_pos < vps_pos,
            "resolve rule must come after earlier proxy rule ({proxy_pos}) and before vps_clouds ({vps_pos}), got res_pos={res_pos}"
        );
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_mieru_inbound_users_clients_and_empty_password_guard() {
        let mut store = RouterStoreData::default();
        store.servers.push(InboundServer {
            id: "mieru_empty".to_string(),
            enabled: true,
            label: "Mieru Empty".to_string(),
            protocol: "mieru".to_string(),
            listen: "127.0.0.1".to_string(),
            listen_port: 2012,
            listen_port_range: "2012-2022".to_string(),
            server_username: String::new(),
            password: String::new(),
            ..Default::default()
        });
        store.servers.push(InboundServer {
            id: "mieru_in1".to_string(),
            enabled: true,
            label: String::new(),
            protocol: "mieru".to_string(),
            listen: "127.0.0.1".to_string(),
            listen_port: 2012,
            listen_port_range: "2012-2022".to_string(),
            server_username: String::new(),
            password: "secret-password-1".to_string(),
            ..Default::default()
        });
        store.servers.push(InboundServer {
            id: "mieru_clients".to_string(),
            enabled: true,
            label: "Mieru Multi".to_string(),
            protocol: "mieru".to_string(),
            listen: "127.0.0.1".to_string(),
            listen_port: 2024,
            listen_port_range: "2024-2034".to_string(),
            server_username: "fallback_u".to_string(),
            password: "fallback-password".to_string(),
            clients_managed: true,
            clients: vec![
                InboundClient {
                    id: "c1".to_string(),
                    name: "alice".to_string(),
                    enabled: true,
                    password: "alice-password".to_string(),
                    ..Default::default()
                },
                InboundClient {
                    id: "c2".to_string(),
                    name: "bob".to_string(),
                    enabled: true,
                    password: String::new(),
                    ..Default::default()
                },
                InboundClient {
                    id: "c3".to_string(),
                    name: "disabled".to_string(),
                    enabled: false,
                    password: "off".to_string(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        });

        let compiled = compile_core_config(&store).expect("compile mieru servers");
        let inbounds = compiled["inbounds"].as_array().expect("inbounds array");
        assert!(
            !inbounds.iter().any(|i| i["tag"] == "srv-mieru_empty"),
            "mieru without password must be omitted from inbounds: {inbounds:?}"
        );

        let single = inbounds
            .iter()
            .find(|i| i["tag"] == "srv-mieru_in1")
            .expect("mieru_in1 inbound");
        assert_eq!(
            single["users"],
            json!([{ "name": "mieru_in1", "password": "secret-password-1" }])
        );

        let multi = inbounds
            .iter()
            .find(|i| i["tag"] == "srv-mieru_clients")
            .expect("mieru_clients inbound");
        assert_eq!(
            multi["users"],
            json!([
                { "name": "alice", "password": "alice-password" },
                { "name": "bob", "password": "fallback-password" },
            ])
        );

        let core_bin = std::env::var_os("TACHYON_CORE_BIN")
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_file())
            .or_else(|| {
                let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
                [
                    "../tachyon-core/target/debug/tachyon-core.exe",
                    "../tachyon-core/target/debug/tachyon-core",
                    "../tachyon-core/target/release/tachyon-core.exe",
                    "../tachyon-core/target/release/tachyon-core",
                ]
                .into_iter()
                .map(|rel| manifest.join(rel))
                .find(|p| p.is_file())
            });
        if std::env::var("TACHYON_REQUIRE_CORE_CHECK").as_deref() == Ok("1") {
            assert!(
                core_bin.is_some(),
                "TACHYON_REQUIRE_CORE_CHECK=1 but tachyon-core binary not found"
            );
        }
        if let Some(bin) = core_bin {
            let tmp = std::env::temp_dir()
                .join(format!("tachyon_mieru_test_{}.json", std::process::id()));
            let bytes = serde_json::to_vec_pretty(&compiled).expect("serialize compiled");
            std::fs::write(&tmp, bytes).expect("write compiled json");
            let out = std::process::Command::new(&bin)
                .args(["check", "-c"])
                .arg(&tmp)
                .output()
                .expect("run tachyon-core check");
            let _ = std::fs::remove_file(&tmp);
            assert!(
                out.status.success(),
                "compiled mieru config must pass real core check: stdout={} stderr={}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    fn make_synthetic_warp_auto_source(id: &str, slots: u8) -> OutboundSource {
        let cached_nodes = (1..=slots)
            .map(|slot| {
                let tag = format!("warp-auto-main-{slot}");
                ParsedProxyNode {
                    tag: tag.clone(),
                    protocol: "wireguard".to_string(),
                    server: format!("198.51.100.{}", 10 + slot),
                    server_port: 2408,
                    outbound_json: json!({
                        "type": "wireguard",
                        "tag": tag,
                        "server": format!("198.51.100.{}", 10 + slot),
                        "server_port": 2408,
                        "private_key": "cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ=",
                        "peer_public_key": "bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo=",
                        "local_address": ["172.16.0.2/32"],
                        "mtu": 1280
                    }),
                    ..Default::default()
                }
            })
            .collect();
        OutboundSource {
            id: id.to_string(),
            enabled: true,
            name: format!("WARP Auto {id}"),
            source_type: "warp_auto".to_string(),
            warp_auto_count: slots,
            cached_nodes,
            ..Default::default()
        }
    }

    fn make_synthetic_desync_source(id: &str, quic_fake: bool, opts: &str) -> OutboundSource {
        OutboundSource {
            id: id.to_string(),
            enabled: true,
            name: format!("Desync {id}"),
            source_type: "desync".to_string(),
            desync_preset: if opts.is_empty() {
                "auto".to_string()
            } else {
                String::new()
            },
            desync_quic_fake: quic_fake,
            desync_opts: opts.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn test_desync_failover_auto_address_health_and_quic_dead_block_coordination() {
        let mut store = RouterStoreData::default();
        store.settings.desync_addr_health = false;
        store.settings.desync_addr_fail_threshold = 0; // clamped to 1
        store.settings.desync_addr_quarantine_secs = 99999; // clamped to 7200
        store.settings.desync_addr_probe_attribution = true;

        store.outbound_sources = vec![
            make_synthetic_desync_source("primary", false, ""),
            make_synthetic_desync_source("standalone", false, ""),
            make_synthetic_desync_source("failclosed", false, ""),
            make_synthetic_desync_source(
                "custom_fb",
                false,
                "mode=fake_split fallback_outbound=direct",
            ),
            make_synthetic_desync_source("extra_ov", false, ""),
            make_synthetic_warp_auto_source("warp_auto", 2),
        ];
        store.balancers = vec![
            crate::store::BalancerConfig {
                id: "bal_fb".to_string(),
                enabled: true,
                balancer_type: "priority".to_string(),
                mode: "priority".to_string(),
                fallback_section: "sec_warp_child".to_string(),
                ..Default::default()
            },
            crate::store::BalancerConfig {
                id: "bal_pool_only_ds".to_string(),
                enabled: true,
                balancer_type: "priority".to_string(),
                mode: "priority".to_string(),
                balancer_pool: vec!["desync-standalone".to_string()],
                ..Default::default()
            },
        ];
        store.sections = vec![
            // 1. Multi-source direct sel-* hybrid section
            RoutingSection {
                id: "sec_multi".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["primary".to_string(), "warp_auto".to_string()],
                user_domains: vec!["multi.example.org".to_string()],
                ..Default::default()
            },
            // 2. Child WARP Auto section used by fallback_section and section_refs
            RoutingSection {
                id: "sec_warp_child".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["warp_auto".to_string()],
                user_domains: vec!["warpchild.example.org".to_string()],
                ..Default::default()
            },
            // 3. Balancer with fallback_section
            RoutingSection {
                id: "sec_bal_fb".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["custom_fb".to_string()],
                balancer_refs: vec!["bal_fb".to_string()],
                user_domains: vec!["balfb.example.org".to_string()],
                ..Default::default()
            },
            // 4. Child adaptive-desync-default section composed via section_refs
            RoutingSection {
                id: "sec_def_desync".to_string(),
                enabled: true,
                action: "desync".to_string(),
                connection_type: "desync".to_string(),
                user_domains: vec!["defonly.example.org".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_ref_parent".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                section_refs: vec!["sec_def_desync".to_string(), "sec_warp_child".to_string()],
                user_domains: vec!["secref.example.org".to_string()],
                ..Default::default()
            },
            // 5. Standalone desync (no backup candidate -> must NOT auto-enable)
            RoutingSection {
                id: "sec_standalone".to_string(),
                enabled: true,
                action: "desync".to_string(),
                connection_type: "desync".to_string(),
                outbound_source_refs: vec!["standalone".to_string()],
                balancer_refs: vec!["bal_pool_only_ds".to_string()],
                user_domains: vec!["standalone.example.org".to_string()],
                ..Default::default()
            },
            // 6. Fail-closed desync with only block (no backup candidate -> must NOT auto-enable)
            RoutingSection {
                id: "sec_failclosed".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["failclosed".to_string()],
                fail_policy: "block".to_string(),
                user_domains: vec!["failclosed.example.org".to_string()],
                ..Default::default()
            },
        ];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let obs = cfg["outbounds"].as_array().expect("outbounds");
        let find_ob = |tag: &str| {
            obs.iter()
                .find(|o| o["tag"] == tag)
                .unwrap_or_else(|| panic!("missing outbound {tag}"))
        };

        let ds_primary = find_ob("desync-primary");
        assert_eq!(
            ds_primary["address_health"],
            json!({
                "enabled": true,
                "fail_threshold": 1,
                "quarantine_secs": 7200,
                "probe_attribution": true,
            })
        );
        assert_eq!(ds_primary["fallback_outbound"], json!("block"));
        assert_eq!(ds_primary["fallback_on"], json!(["quic_dead"]));

        let ds_default = find_ob("adaptive-desync-default");
        assert_eq!(ds_default["address_health"]["enabled"], json!(true));
        assert_eq!(ds_default["fallback_outbound"], json!("block"));
        assert_eq!(ds_default["fallback_on"], json!(["quic_dead"]));

        let ds_custom = find_ob("desync-custom_fb");
        assert_eq!(ds_custom["address_health"]["enabled"], json!(true));
        assert_eq!(
            ds_custom["fallback_outbound"],
            json!("direct"),
            "explicit fallback_outbound in desync_opts must be preserved"
        );
        assert!(ds_custom.get("fallback_on").is_none());

        for non_failover in ["desync-standalone", "desync-failclosed"] {
            let ob = find_ob(non_failover);
            assert!(
                ob.get("address_health").is_none(),
                "{non_failover} without backup must not auto-enable address_health: {ob}"
            );
            assert!(
                ob.get("fallback_outbound").is_none(),
                "{non_failover} without backup must not set fallback_outbound: {ob}"
            );
        }

        // Verify extra_map overrides are respected without clobbering.
        store.settings.desync_extra =
            r#"{"address_health":{"enabled":false},"fallback_outbound":"direct"}"#.to_string();
        let cfg_extra = compile_core_config_with_wan6(&store, false).expect("compile extra");
        let ds_primary_extra = cfg_extra["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "desync-primary")
            .unwrap();
        assert_eq!(
            ds_primary_extra["address_health"],
            json!({"enabled": false})
        );
        assert_eq!(ds_primary_extra["fallback_outbound"], json!("direct"));
        assert!(ds_primary_extra.get("fallback_on").is_none());
    }

    #[test]
    fn test_desync_failover_preserves_udp_fake_true_without_quic_dead_block() {
        let mut store = RouterStoreData::default();
        store.settings.desync_addr_health = false;
        store.outbound_sources = vec![
            make_synthetic_desync_source("udp_on", true, ""),
            make_synthetic_desync_source("udp_extra", false, ""),
            make_synthetic_warp_auto_source("warp_auto", 2),
        ];
        store.sections = vec![RoutingSection {
            id: "sec_udp".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["udp_on".to_string(), "warp_auto".to_string()],
            user_domains: vec!["udp.example.org".to_string()],
            ..Default::default()
        }];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let ds_udp = cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "desync-udp_on")
            .expect("desync-udp_on");
        assert_eq!(ds_udp["udp_fake"], json!(true));
        assert_eq!(ds_udp["address_health"]["enabled"], json!(true));
        assert!(
            ds_udp.get("fallback_outbound").is_none(),
            "udp_fake=true must not insert fallback_outbound=block: {ds_udp}"
        );
        assert!(ds_udp.get("fallback_on").is_none());

        store.sections[0].outbound_source_refs =
            vec!["udp_extra".to_string(), "warp_auto".to_string()];
        store.settings.desync_extra = r#"{"udp_fake":true}"#.to_string();
        let cfg_extra = compile_core_config_with_wan6(&store, false).expect("compile extra");
        let ds_extra = cfg_extra["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "desync-udp_extra")
            .expect("desync-udp_extra");
        assert_eq!(ds_extra["udp_fake"], json!(true));
        assert!(ds_extra.get("fallback_outbound").is_none());
    }

    #[test]
    fn test_tunneled_quic_reject_skips_desync_primary_hybrid_selectors_but_rejects_pure_proxy() {
        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "off".to_string();
        store.settings.fakeip_enabled = false;
        store.settings.disable_quic_mode = "tunneled".to_string();
        store.outbound_sources = vec![
            OutboundSource {
                id: "src_proxy".to_string(),
                enabled: true,
                source_type: "proxy_links".to_string(),
                proxy_links: vec![
                    "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#ProxyNode"
                        .to_string(),
                ],
                cached_nodes: vec![
                    make_test_vless_node("ProxyNode", "vpn.example.org", 443, "11111111-1111-4111-8111-111111111111"),
                ],
                ..Default::default()
            },
            make_synthetic_desync_source("primary", false, ""),
            make_synthetic_warp_auto_source("warp_auto", 2),
        ];
        store.balancers = vec![
            crate::store::BalancerConfig {
                id: "bal_desync_t1".to_string(),
                enabled: true,
                balancer_type: "priority".to_string(),
                mode: "priority".to_string(),
                outbound_group_levels: vec!["primary".to_string(), "warp_auto".to_string()],
                ..Default::default()
            },
            crate::store::BalancerConfig {
                id: "bal_proxy_t1".to_string(),
                enabled: true,
                balancer_type: "priority".to_string(),
                mode: "priority".to_string(),
                outbound_group_levels: vec!["src_proxy".to_string(), "primary".to_string()],
                ..Default::default()
            },
        ];
        store.sections = vec![
            // Direct sel-* hybrid desync + WARP Auto
            RoutingSection {
                id: "sec_sel_hybrid".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["primary".to_string(), "warp_auto".to_string()],
                domains: vec!["selhybrid.example.org".to_string()],
                ..Default::default()
            },
            // Balancer-backed hybrid with Tier 1 = desync (even when active_selected_tag points to backup)
            RoutingSection {
                id: "sec_bal_hybrid".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["primary".to_string(), "warp_auto".to_string()],
                balancer_refs: vec!["bal_desync_t1".to_string()],
                active_selected_tag: "warp-auto-main-1".to_string(),
                domains: vec!["balhybrid.example.org".to_string()],
                ..Default::default()
            },
            // Pure non-desync proxy section (must still emit UDP/443 reject)
            RoutingSection {
                id: "sec_pure_proxy".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_proxy".to_string()],
                domains: vec!["pureproxy.example.org".to_string()],
                ..Default::default()
            },
            // Priority balancer where Tier 1 is non-desync proxy (must still emit UDP/443 reject)
            RoutingSection {
                id: "sec_proxy_t1".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_proxy".to_string(), "primary".to_string()],
                balancer_refs: vec!["bal_proxy_t1".to_string()],
                domains: vec!["proxyt1.example.org".to_string()],
                ..Default::default()
            },
        ];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let rules = cfg["route"]["rules"].as_array().expect("route rules");
        let has_quic_reject_for = |domain: &str| {
            rules.iter().any(|r| {
                r.get("action").and_then(Value::as_str) == Some("reject")
                    && r.to_string().contains(domain)
                    && r["rules"].as_array().is_some_and(|arr| {
                        arr.contains(&json!({ "network": "udp", "port": [443] }))
                    })
            })
        };

        assert!(
            !has_quic_reject_for("selhybrid.example.org"),
            "direct sel-* hybrid desync+WARP must skip pre-selector UDP/443 reject"
        );
        assert!(
            !has_quic_reject_for("balhybrid.example.org"),
            "bal Tier 1 desync+WARP must skip pre-selector UDP/443 reject"
        );
        assert!(
            has_quic_reject_for("pureproxy.example.org"),
            "pure non-desync proxy section must keep UDP/443 reject"
        );
        assert!(
            has_quic_reject_for("proxyt1.example.org"),
            "proxy Tier 1 section must keep UDP/443 reject"
        );
    }

    #[test]
    fn test_fallback_section_multislot_warp_auto_included_in_parent_selector_and_tiers() {
        let mut store = RouterStoreData::default();
        store.outbound_sources = vec![
            make_synthetic_desync_source("primary", false, ""),
            make_synthetic_warp_auto_source("warp_auto", 3),
        ];
        store.balancers = vec![crate::store::BalancerConfig {
            id: "bal_prio".to_string(),
            enabled: true,
            balancer_type: "priority".to_string(),
            mode: "priority".to_string(),
            fallback_section: "sec_warp_auto".to_string(),
            ..Default::default()
        }];
        store.sections = vec![
            RoutingSection {
                id: "sec_warp_auto".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["warp_auto".to_string()],
                user_domains: vec!["warp-only.example.org".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_media".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["primary".to_string()],
                balancer_refs: vec!["bal_prio".to_string()],
                user_domains: vec!["video.example.org".to_string()],
                ..Default::default()
            },
        ];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let obs = cfg["outbounds"].as_array().expect("outbounds");

        let sel_warp = obs
            .iter()
            .find(|o| o["tag"] == "sel-sec_warp_auto")
            .expect("sel-sec_warp_auto");
        assert_eq!(
            sel_warp["outbounds"],
            json!(["warp-auto-main-1", "warp-auto-main-2", "warp-auto-main-3"])
        );

        let bal_media = obs
            .iter()
            .find(|o| o["tag"] == "bal-sec_media-bal_prio")
            .expect("bal-sec_media-bal_prio");
        assert_eq!(
            bal_media["outbounds"],
            json!(["desync-primary", "sel-sec_warp_auto"])
        );
        assert_eq!(
            bal_media["balancer"]["tiers"],
            json!([["desync-primary"], ["sel-sec_warp_auto"]])
        );

        let sel_media = obs
            .iter()
            .find(|o| o["tag"] == "sel-sec_media")
            .expect("sel-sec_media");
        let sel_media_members = sel_media["outbounds"]
            .as_array()
            .expect("sel_media outbounds");
        assert!(
            sel_media_members.contains(&json!("sel-sec_warp_auto")),
            "parent sel-sec_media must include resolved fallback_section target: {sel_media_members:?}"
        );

        // Disabled fallback_section must be cleared cleanly rather than emitting a dangling ID.
        store.sections[0].enabled = false;
        let cfg_disabled_fb =
            compile_core_config_with_wan6(&store, false).expect("compile disabled fb");
        let bal_disabled = cfg_disabled_fb["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "bal-sec_media-bal_prio")
            .unwrap();
        assert_eq!(bal_disabled["outbounds"], json!(["desync-primary"]));
        store.sections[0].enabled = true;

        // Also validate compiled schema against tachyon-core when available.
        let core_bin = std::env::var_os("TACHYON_CORE_BIN")
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_file());
        if let Some(bin) = core_bin {
            let tmp = std::env::temp_dir()
                .join(format!("tachyon_pr8_fb_test_{}.json", std::process::id()));
            std::fs::write(&tmp, serde_json::to_vec_pretty(&cfg).unwrap()).unwrap();
            let out = std::process::Command::new(&bin)
                .args(["check", "-c"])
                .arg(&tmp)
                .output()
                .expect("run tachyon-core check");
            let _ = std::fs::remove_file(&tmp);
            assert!(
                out.status.success(),
                "PR #8 fallback_section config must pass tachyon-core check: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    #[test]
    fn test_warp_auto_section_balancer_settings_include_subset() {
        let mut src = make_synthetic_warp_auto_source("src_VoryNet_WARP", 3);
        for (idx, node) in src.cached_nodes.iter_mut().enumerate() {
            let tag = format!("warp-auto-src_VoryNet_WARP-{}", idx + 1);
            node.tag = tag.clone();
            if let Some(obj) = node.outbound_json.as_object_mut() {
                obj.insert("tag".to_string(), json!(tag));
            }
        }

        let bal_settings_json = json!({
            "bal_wa_src_VoryNet_WARP": {
                "filter_mode": "include",
                "include_outbounds": [
                    "warp-auto-src_VoryNet_WARP-2",
                    "warp-auto-src_VoryNet_WARP-3"
                ]
            }
        })
        .to_string();

        let json_sections = json!({
            "src_VoryNet_WARP": {
                ".type": "outbound_source",
                ".name": "src_VoryNet_WARP",
                ".index": 0,
                "enabled": "1",
                "name": "VoryNet-WARP",
                "source_type": "warp_auto",
                "warp_auto_count": "3",
                "cached_nodes": src.cached_nodes
            },
            "bal_wa_src_VoryNet_WARP": {
                ".type": "balancer",
                ".name": "bal_wa_src_VoryNet_WARP",
                ".index": 1,
                "enabled": "1",
                "name": "WARP Auto (src_VoryNet_WARP)",
                "balancer_type": "urltest",
                "mode": "least_test",
                "filter_mode": "include",
                "include_outbounds": [
                    "warp-auto-src_VoryNet_WARP-1",
                    "warp-auto-src_VoryNet_WARP-2",
                    "warp-auto-src_VoryNet_WARP-3"
                ]
            },
            "warp_test": {
                ".type": "section",
                ".name": "warp_test",
                ".index": 2,
                "enabled": "1",
                "label": "WARP-Test",
                "action": "connection",
                "connection_type": "proxy",
                "outbound_source_refs": ["src_VoryNet_WARP"],
                "balancer_refs": ["bal_wa_src_VoryNet_WARP"],
                "balancer_settings": bal_settings_json
            }
        });

        let mut store = RouterStoreData::default();
        store.import_from_json_sections(json_sections.as_object().expect("json sections map"));
        // Keep cached slots explicit regardless of cache file absence on test host.
        store.outbound_sources[0].cached_nodes = src.cached_nodes;

        let sec = store
            .sections
            .iter()
            .find(|s| s.id == "warp_test")
            .expect("warp_test section");
        assert_eq!(sec.balancer_settings, bal_settings_json);

        let exported = store.to_json_sections(Some(&json_sections));
        assert_eq!(
            exported["warp_test"]["balancer_settings"],
            bal_settings_json
        );

        let yaml_text = crate::yaml_codec::to_yaml_string(&serde_json::to_value(&store).unwrap());
        assert!(yaml_text.contains("balancer_settings"));
        assert!(yaml_text.contains("bal_wa_src_VoryNet_WARP"));

        let cfg = compile_core_config(&store).expect("compile core config");
        let obs = cfg["outbounds"].as_array().expect("outbounds array");
        let bal = obs
            .iter()
            .find(|o| o["tag"] == "bal-warp_test-bal_wa_src_VoryNet_WARP")
            .expect("bal-warp_test-bal_wa_src_VoryNet_WARP");
        assert_eq!(
            bal["outbounds"],
            json!([
                "warp-auto-src_VoryNet_WARP-2",
                "warp-auto-src_VoryNet_WARP-3"
            ])
        );
    }

    #[test]
    fn test_warp_mtu_clamping_and_l2tp_double_encap_cap() {
        let make_warp_src = |mtu: u16| OutboundSource {
            id: "warp_l2tp".to_string(),
            enabled: true,
            source_type: "warp".to_string(),
            warp_server: "162.159.192.1".to_string(),
            warp_server_port: 2408,
            warp_private_key: "cGFzc3dvcmRwYXNzd29yZHBhc3N3b3JkcGFzc3dvcmQ=".to_string(),
            warp_peer_public_key: "bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo=".to_string(),
            warp_local_address: "172.16.0.2/32".to_string(),
            warp_mtu: mtu,
            ..Default::default()
        };

        assert_eq!(
            build_source_outbounds(&make_warp_src(0))[0].1["mtu"],
            json!(1280)
        );
        assert_eq!(
            build_source_outbounds(&make_warp_src(900))[0].1["mtu"],
            json!(1280)
        );
        assert_eq!(
            build_source_outbounds(&make_warp_src(1360))[0].1["mtu"],
            json!(1360)
        );
        assert_eq!(
            build_source_outbounds(&make_warp_src(1500))[0].1["mtu"],
            json!(1420)
        );

        let compiled_warp_mtu = |warp_mtu: u16, tun_mtu: u16| -> u64 {
            let mut store = RouterStoreData::default();
            store.settings.tun_mtu = tun_mtu;
            store.outbound_sources = vec![make_warp_src(warp_mtu)];
            store.sections = vec![RoutingSection {
                id: "sec_warp".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["warp_l2tp".to_string()],
                user_domains: vec!["example.org".to_string()],
                ..Default::default()
            }];
            let cfg = compile_core_config_with_wan6(&store, false).expect("compile warp mtu");
            cfg["endpoints"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["tag"] == "warp-warp_l2tp")
                .expect("warp-warp_l2tp endpoint")["mtu"]
                .as_u64()
                .expect("mtu u64")
        };

        assert_eq!(compiled_warp_mtu(1420, 1500), 1420);
        assert_eq!(compiled_warp_mtu(1420, 0), 1420);
        assert_eq!(compiled_warp_mtu(1420, 1460), 1380);
        assert_eq!(compiled_warp_mtu(1420, 1400), 1320);
        assert_eq!(compiled_warp_mtu(1420, 1320), 1280);
        assert_eq!(compiled_warp_mtu(0, 1460), 1280);
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_awg_multi_peer_endpoint_and_lockout_and_client_conf() {
        let peer1_kp = crate::crypto_gen::generate_wg_keypair();
        let peer2_kp = crate::crypto_gen::generate_wg_keypair();
        let peer3_kp = crate::crypto_gen::generate_wg_keypair();
        let srv_kp = crate::crypto_gen::generate_wg_keypair();
        let legacy_kp = crate::crypto_gen::generate_wg_keypair();

        let peer1 = InboundClient {
            id: "peer_1".to_string(),
            name: "Phone".to_string(),
            enabled: true,
            wg_public_key: peer1_kp.public_key.clone(),
            wg_private_key: peer1_kp.private_key.clone(),
            wg_client_ip: "10.8.0.2/32".to_string(),
            ..Default::default()
        };
        let peer2 = InboundClient {
            id: "peer_2".to_string(),
            name: "Laptop".to_string(),
            enabled: true,
            wg_public_key: peer2_kp.public_key.clone(),
            wg_private_key: String::new(), // BYO public key only
            wg_client_ip: "10.8.0.3/32".to_string(),
            ..Default::default()
        };
        let peer3_disabled = InboundClient {
            id: "peer_3".to_string(),
            name: "Disabled".to_string(),
            enabled: false,
            wg_public_key: peer3_kp.public_key,
            wg_private_key: peer3_kp.private_key,
            wg_client_ip: "10.8.0.4/32".to_string(),
            ..Default::default()
        };

        let mut srv = InboundServer {
            id: "awg_multi".to_string(),
            enabled: true,
            label: "AWG Multi".to_string(),
            protocol: "awg".to_string(),
            listen_port: 51820,
            public_host: "vpn.example.com".to_string(),
            awg_private_key: srv_kp.private_key,
            awg_server_public_key: srv_kp.public_key.clone(),
            awg_peer_public_key: legacy_kp.public_key,
            awg_local_address: "10.8.0.1/24".to_string(),
            clients_managed: true,
            clients: vec![peer1.clone(), peer2.clone(), peer3_disabled],
            ..Default::default()
        };

        let ep = build_endpoint_server(&srv).expect("multi-peer endpoint should compile");
        assert_eq!(ep["type"], "wireguard");
        assert_eq!(ep["listen_port"], 51820);
        let peers = ep["peers"].as_array().expect("peers array");
        assert_eq!(peers.len(), 2, "only 2 enabled peers should be compiled");
        assert_eq!(peers[0]["public_key"], peer1_kp.public_key);
        assert_eq!(peers[0]["allowed_ips"], json!(["10.8.0.2/32"]));
        assert_eq!(peers[1]["public_key"], peer2_kp.public_key);
        assert_eq!(peers[1]["allowed_ips"], json!(["10.8.0.3/32"]));

        // Per-peer .conf generation
        let conf1 = build_client_wg_conf(&srv, &peer1, None);
        assert!(conf1.contains(&format!("PrivateKey = {}", peer1_kp.private_key)));
        assert!(conf1.contains("Address = 10.8.0.2/32"));
        assert!(conf1.contains(&format!("PublicKey = {}", srv_kp.public_key)));
        assert!(
            build_client_wg_conf(&srv, &peer2, None).is_empty(),
            "BYO public key peer without private key must return empty wg_conf"
        );

        // Lockout: when all managed peers are disabled, do not resurrect legacy awg_peer_public_key
        for c in &mut srv.clients {
            c.enabled = false;
        }
        assert!(
            build_endpoint_server(&srv).is_none(),
            "clients_managed=true with 0 active peers must lock out instead of falling back to legacy key"
        );
    }

    #[test]
    fn test_device_scoped_desync_prioritized_after_bypass_and_before_generic_desync() {
        let store = RouterStoreData {
            sections: vec![
                RoutingSection {
                    id: "ru_direct".to_string(),
                    enabled: true,
                    label: "RU Direct".to_string(),
                    action: "bypass".to_string(),
                    connection_type: "direct".to_string(),
                    user_domains: vec!["gosuslugi.ru".to_string()],
                    ..Default::default()
                },
                RoutingSection {
                    id: "youtube_general".to_string(),
                    enabled: true,
                    label: "YouTube General".to_string(),
                    action: "desync".to_string(),
                    connection_type: "desync".to_string(),
                    desync_mode: "fake_split".to_string(),
                    user_domains: vec!["youtube.com".to_string()],
                    ..Default::default()
                },
                RoutingSection {
                    id: "youtube_tv_device".to_string(),
                    enabled: true,
                    label: "YouTube Smart TV".to_string(),
                    action: "desync".to_string(),
                    connection_type: "desync".to_string(),
                    desync_mode: "tlsrec".to_string(),
                    source_ip_cidr: vec!["192.168.1.55/32".to_string()],
                    user_domains: vec!["youtube.com".to_string()],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile device desync");
        let rules = cfg["route"]["rules"].as_array().expect("route rules");
        let rule_strs: Vec<String> = rules.iter().map(Value::to_string).collect();
        let ru_idx = rule_strs
            .iter()
            .position(|s| s.contains("gosuslugi.ru") && s.contains("\"direct\""))
            .expect("expected RU Direct bypass rule in route.rules");
        let tv_idx = rule_strs
            .iter()
            .position(|s| s.contains("192.168.1.55/32") && s.contains("youtube.com"))
            .expect("expected device-scoped desync rule in route.rules");
        let gen_idx = rule_strs
            .iter()
            .position(|s| s.contains("youtube.com") && !s.contains("192.168.1.55/32"))
            .expect("expected generic desync rule in route.rules");
        assert!(
            ru_idx < tv_idx,
            "preceding bypass rule (RU Direct) must remain before device-scoped desync"
        );
        assert!(
            tv_idx < gen_idx,
            "device-scoped desync rule must be emitted before generic desync rule"
        );
    }

    #[test]
    fn test_empty_section_with_exclusions_only_does_not_emit_catchall_or_steal_later_sections() {
        let store = RouterStoreData {
            outbound_sources: vec![
                OutboundSource {
                    id: "src_ihor".to_string(),
                    enabled: true,
                    name: "IHor".to_string(),
                    source_type: "links".to_string(),
                    proxy_links: vec![
                        "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443#IHor"
                            .to_string(),
                    ],
                    cached_nodes: vec![make_test_vless_node(
                        "IHor",
                        "198.51.100.10",
                        443,
                        "11111111-1111-1111-1111-111111111111",
                    )],
                    ..Default::default()
                },
                OutboundSource {
                    id: "src_itdog".to_string(),
                    enabled: true,
                    name: "ITDog".to_string(),
                    source_type: "links".to_string(),
                    proxy_links: vec![
                        "vless://22222222-2222-2222-2222-222222222222@198.51.100.20:443#ITDog"
                            .to_string(),
                    ],
                    cached_nodes: vec![make_test_vless_node(
                        "ITDog",
                        "198.51.100.20",
                        443,
                        "22222222-2222-2222-2222-222222222222",
                    )],
                    ..Default::default()
                },
            ],
            sections: vec![
                RoutingSection {
                    id: "sec_ihor".to_string(),
                    enabled: true,
                    label: "IHor".to_string(),
                    action: "proxy".to_string(),
                    connection_type: "proxy".to_string(),
                    outbound_source_refs: vec!["src_ihor".to_string()],
                    match_all: false,
                    excluded_ips: vec!["192.168.1.50".to_string()],
                    exclude_domains: vec!["vk.com".to_string()],
                    ..Default::default()
                },
                RoutingSection {
                    id: "sec_itdog".to_string(),
                    enabled: true,
                    label: "ITDog".to_string(),
                    action: "proxy".to_string(),
                    connection_type: "proxy".to_string(),
                    outbound_source_refs: vec!["src_itdog".to_string()],
                    user_domains: vec!["4pda.to".to_string()],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile empty exclusions");
        let rules = cfg["route"]["rules"].as_array().expect("route rules");
        let ihor_tag = resolve_section_outbound_tags(&store)
            .get("sec_ihor")
            .cloned()
            .expect("sec_ihor tag");
        let itdog_tag = resolve_section_outbound_tags(&store)
            .get("sec_itdog")
            .cloned()
            .expect("sec_itdog tag");
        assert!(
            !rules.iter().any(|r| {
                r.get("outbound").and_then(Value::as_str) == Some(ihor_tag.as_str())
                    && r.get("inbound") != Some(&json!(["diag-proxy-in"]))
            }),
            "empty section with only exclusions and match_all=false must emit no traffic route rules (ihor_tag={ihor_tag}, itdog_tag={itdog_tag}, rules={})",
            serde_json::to_string_pretty(rules).unwrap_or_default()
        );
        assert!(
            rules.iter().any(|r| {
                r.get("outbound").and_then(Value::as_str) == Some(itdog_tag.as_str())
                    && r.to_string().contains("4pda.to")
            }),
            "subsequent section (4pda.to -> ITDog) must receive its matching route rule"
        );
    }

    #[test]
    fn desync_args_and_builder_normalize_fooling_and_clamp_bounds() {
        let parsed = parse_desync_args_to_outbound(
            "mode=multidisorder split_pos=0,sni+3,midsld fooling=tcbteardown fake_offset=2000 seqovl=4096 quic_mode=relay_fallback disable_wsize_recipes=true",
            "desync-test",
            false,
        );
        assert_eq!(parsed["fooling"], json!("tcb_teardown"));
        assert_eq!(parsed["fake_offset"], json!(1400));
        assert_eq!(parsed["seqovl"], json!(1024));
        assert_eq!(parsed["quic_mode"], json!("relay_fallback"));
        assert_eq!(parsed["disable_wsize_recipes"], json!(true));
        assert_eq!(parsed["split_pos"], json!(["sniext+1", "midsld"]));

        let built = build_desync_outbound_json(
            "desync-ui",
            &DesyncParams {
                opts: "",
                preset: "custom",
                mode: "fake_disorder",
                auto_tune: false,
                fooling: "ip6destopt",
                split_pos: "0",
                fake_ttl: 6,
                fake_sni: "www.google.com",
                sni_pool: &[],
                repeats: 200,
                split_delay_ms: 2500,
                tlsrec_first: false,
                seqovl: 2048,
                syndata: false,
                wsize: 0,
                wscale: None,
                host_fake: false,
                fake_payload: "",
                fake_tls: "",
                ipfrag: false,
                udp_fake: false,
                udp_repeats: 0,
                udp_fake_ttl: 0,
                udp_fake_payload: "",
                udp_out_range: "",
                udp_keep_socket: "",
                udplen: 0,
            },
            false,
        );
        assert_eq!(built["fooling"], json!("ip6_destopt"));
        assert!(built.get("split_pos").is_none());
        assert_eq!(built["repeats"], json!(100));
        assert_eq!(built["split_delay_ms"], json!(1000));
        assert_eq!(built["seqovl"], json!(1024));
    }

    #[test]
    fn test_section_mode_overrides_and_routing_profile_strategy() {
        use crate::store::{OutboundSource, RoutingProfile, RoutingSection, SectionModeOverride};

        let mut store = RouterStoreData::factory_defaults();
        store.settings.fakeip_enabled = true;
        store.settings.routing_strategy = "split".to_string();
        store.settings.active_routing_profile = "whitelist".to_string();
        store.settings.routing_profiles = vec![
            RoutingProfile {
                id: "backup".to_string(),
                name: "Резерв".to_string(),
                enabled: true,
                trigger_mode: "wan_backup".to_string(),
                ..Default::default()
            },
            RoutingProfile {
                id: "whitelist".to_string(),
                name: "Белые списки".to_string(),
                enabled: true,
                trigger_mode: "manual".to_string(),
                routing_strategy_override: "full_tunnel".to_string(),
                default_tunnel_section: "sec_backup".to_string(),
                ..Default::default()
            },
        ];

        store.outbound_sources.push(OutboundSource {
            id: "src_primary".to_string(),
            enabled: true,
            name: "Primary".to_string(),
            source_type: "urls".to_string(),
            proxy_links: vec!["ss://YWVzLTEyOC1nY206dGVzdA@1.1.1.1:8388#PrimaryNode".to_string()],
            cached_nodes: vec![make_test_ss_node("PrimaryNode", "1.1.1.1", 8388)],
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "src_backup".to_string(),
            enabled: true,
            name: "Backup".to_string(),
            source_type: "urls".to_string(),
            proxy_links: vec!["ss://YWVzLTEyOC1nY206dGVzdA@2.2.2.2:8388#BackupNode".to_string()],
            cached_nodes: vec![make_test_ss_node("BackupNode", "2.2.2.2", 8388)],
            ..Default::default()
        });

        store.sections.push(RoutingSection {
            id: "sec_main".to_string(),
            enabled: true,
            label: "Main Proxy".to_string(),
            connection_type: "proxy".to_string(),
            action: "connection".to_string(),
            outbound_source_refs: vec!["src_primary".to_string()],
            user_domains: vec!["youtube.com".to_string()],
            mode_overrides: vec![
                SectionModeOverride {
                    mode: "backup".to_string(),
                    behavior: "section".to_string(),
                    target_section_id: "sec_backup".to_string(),
                    ..Default::default()
                },
                SectionModeOverride {
                    mode: "whitelist".to_string(),
                    behavior: "direct".to_string(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_backup".to_string(),
            enabled: true,
            label: "Backup Proxy".to_string(),
            connection_type: "proxy".to_string(),
            action: "connection".to_string(),
            outbound_source_refs: vec!["src_backup".to_string()],
            user_domains: vec!["example.org".to_string()],
            mode_overrides: vec![SectionModeOverride {
                mode: "backup".to_string(),
                behavior: "disable".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        });

        assert_eq!(effective_routing_strategy(&store), "full_tunnel");
        assert_eq!(effective_default_tunnel_section(&store), "sec_backup");

        let tags = resolve_section_outbound_tags(&store);
        let backup_tag = tags
            .get("sec_backup")
            .cloned()
            .expect("sec_backup outbound tag");
        assert_ne!(backup_tag, "direct");
        assert_ne!(backup_tag, "block");

        let cfg = compile_core_config(&store).expect("compile_core_config with mode_overrides");
        assert_eq!(
            cfg["experimental"]["clash_api"]["default_mode"],
            json!("whitelist")
        );

        let rules = cfg["route"]["rules"].as_array().unwrap();
        // Backup override redirects sec_main domains to sec_backup's outbound with clash_mode=["backup"].
        assert!(rules.iter().any(|r| {
            r.get("clash_mode") == Some(&json!(["backup"]))
                && r.get("outbound").and_then(Value::as_str) == Some(backup_tag.as_str())
                && r.get("domain_suffix") == Some(&json!(["youtube.com"]))
        }));
        // Whitelist override sends sec_main domains direct with clash_mode=["whitelist"].
        assert!(rules.iter().any(|r| {
            r.get("clash_mode") == Some(&json!(["whitelist"]))
                && r.get("outbound") == Some(&json!("direct"))
                && r.get("domain_suffix") == Some(&json!(["youtube.com"]))
        }));
        // Base sec_main rule excludes overridden modes (`backup`, `whitelist`).
        assert!(rules.iter().any(|r| {
            r.get("type") == Some(&json!("logical"))
                && r.get("mode") == Some(&json!("and"))
                && r.get("rules").and_then(Value::as_array).is_some_and(|arr| {
                    arr.iter().any(|sub| {
                        sub.get("invert") == Some(&json!(true)) && sub.get("clash_mode").is_some()
                    })
                })
        }));
        // full_tunnel fallback targets default_tunnel_section (`sec_backup`).
        let fallback_rule = rules
            .iter()
            .rev()
            .find(|r| r.get("inbound").is_some() && r.get("outbound").is_some());
        assert!(
            fallback_rule.is_some_and(|r| r["outbound"].as_str() == Some(backup_tag.as_str())),
            "expected full_tunnel fallback to target {backup_tag}"
        );

        // DNS rules must include BypassRealIp (`dns-remote`) for `whitelist` direct override.
        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        assert!(dns_rules.iter().any(|r| {
            r.get("server") == Some(&json!("dns-remote"))
                && r.get("clash_mode") == Some(&json!(["whitelist"]))
                && r.get("domain_suffix") == Some(&json!(["youtube.com"]))
        }));
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_awg_server_hijack_dns_precedes_lan_isolation() {
        let mut store = RouterStoreData::factory_defaults();
        store.servers.push(InboundServer {
            id: "awg31_iso".to_string(),
            enabled: true,
            label: "AWG 3.1 Isolated".to_string(),
            protocol: "awg".to_string(),
            listen_port: 51820,
            isolate_lan_for_users: true,
            awg_version: "3.1".to_string(),
            awg_local_address: "10.8.0.1/24".to_string(),
            awg_client_address: "10.8.0.2/32".to_string(),
            awg_private_key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".to_string(),
            awg_peer_public_key: "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=".to_string(),
            awg_header_protection_key: "CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC=".to_string(),
            awg_s1: 20,
            awg_s2: 20,
            awg_s3: 20,
            awg_s4: 20,
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile_core_config with isolated AWG 3.1");
        let rules = cfg["route"]["rules"].as_array().unwrap();
        let idx_hijack = rules
            .iter()
            .position(|r| {
                r.get("action") == Some(&json!("hijack-dns"))
                    && r.get("port") == Some(&json!(53))
                    && r.get("inbound")
                        .and_then(Value::as_array)
                        .is_some_and(|arr| arr.contains(&json!("srv-awg31_iso")))
            })
            .expect("hijack-dns port 53 rule for srv-awg31_iso");
        let idx_reject = rules
            .iter()
            .position(|r| {
                r.get("action") == Some(&json!("reject"))
                    && r.get("inbound") == Some(&json!(["srv-awg31_iso"]))
                    && (r.get("ip_is_private") == Some(&json!(true)) || r.get("ip_cidr").is_some())
            })
            .expect("LAN isolation reject rule for srv-awg31_iso");
        assert!(
            idx_hijack < idx_reject,
            "hijack-dns (idx={idx_hijack}) must precede LAN isolation reject (idx={idx_reject})"
        );
    }

    #[test]
    fn test_section_fail_policy_includes_fallback_in_selector() {
        let store = RouterStoreData {
            outbound_sources: vec![
                OutboundSource {
                    id: "sub1".to_string(),
                    enabled: true,
                    source_type: "urls".to_string(),
                    proxy_links: vec![
                        "vless://11111111-1111-4111-8111-111111111111@198.51.100.1:443?type=tcp#Germany"
                            .to_string(),
                        "vless://22222222-2222-4222-8222-222222222222@198.51.100.2:443?type=tcp#Netherlands"
                            .to_string(),
                    ],
                    cached_nodes: vec![
                        make_test_vless_node("Germany", "198.51.100.1", 443, "11111111-1111-4111-8111-111111111111"),
                        make_test_vless_node("Netherlands", "198.51.100.2", 443, "22222222-2222-4222-8222-222222222222"),
                    ],
                    ..Default::default()
                },
                OutboundSource {
                    id: "sub_single".to_string(),
                    enabled: true,
                    source_type: "urls".to_string(),
                    proxy_links: vec![
                        "vless://33333333-3333-4333-8333-333333333333@198.51.100.3:443?type=tcp#SingleGermany"
                            .to_string(),
                    ],
                    cached_nodes: vec![
                        make_test_vless_node("SingleGermany", "198.51.100.3", 443, "33333333-3333-4333-8333-333333333333"),
                    ],
                    ..Default::default()
                },
            ],
            balancers: vec![BalancerConfig {
                id: "Stability".to_string(),
                enabled: true,
                name: "Stability".to_string(),
                balancer_type: "urltest".to_string(),
                mode: "urltest".to_string(),
                testing_url: "https://www.gstatic.com/generate_204".to_string(),
                ..Default::default()
            }],
            sections: vec![
                // 1. Stability (URLTest) + Fail-Open (`direct`) -> `sel-vpn` has `direct`, `bal-vpn-Stability` does not.
                RoutingSection {
                    id: "vpn".to_string(),
                    enabled: true,
                    label: "VPN".to_string(),
                    action: "proxy".to_string(),
                    connection_type: "vless".to_string(),
                    outbound_source_refs: vec!["sub1".to_string()],
                    balancer_refs: vec!["Stability".to_string()],
                    fail_policy: "direct".to_string(),
                    user_domains: vec!["example.org".to_string()],
                    ..Default::default()
                },
                // 2. Single outbound + Fail-Open (`direct`) -> wrapped in `sel-single_open` with `direct`.
                RoutingSection {
                    id: "single_open".to_string(),
                    enabled: true,
                    label: "SingleOpen".to_string(),
                    action: "proxy".to_string(),
                    connection_type: "vless".to_string(),
                    outbound_source_refs: vec!["sub_single".to_string()],
                    fail_policy: "direct".to_string(),
                    user_domains: vec!["single-open.example".to_string()],
                    ..Default::default()
                },
                // 3. Multi outbound + Fail-Closed (`block`) -> `sel-closed` has `block` and no `direct`.
                RoutingSection {
                    id: "closed".to_string(),
                    enabled: true,
                    label: "Closed".to_string(),
                    action: "proxy".to_string(),
                    connection_type: "vless".to_string(),
                    outbound_source_refs: vec!["sub1".to_string()],
                    fail_policy: "block".to_string(),
                    user_domains: vec!["closed.example".to_string()],
                    ..Default::default()
                },
                // 4. Fail-policy `keep` -> neither `direct` nor `block` added to selector.
                RoutingSection {
                    id: "keep_sec".to_string(),
                    enabled: true,
                    label: "Keep".to_string(),
                    action: "proxy".to_string(),
                    connection_type: "vless".to_string(),
                    outbound_source_refs: vec!["sub1".to_string()],
                    fail_policy: "keep".to_string(),
                    user_domains: vec!["keep.example".to_string()],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let cfg = compile_core_config(&store).expect("compile fail_policy selectors");
        let obs = cfg["outbounds"].as_array().expect("outbounds");
        let find_ob = |tag: &str| {
            obs.iter()
                .find(|o| o["tag"] == tag)
                .unwrap_or_else(|| panic!("missing outbound {tag}"))
        };

        let sel_vpn = find_ob("sel-vpn");
        assert_eq!(sel_vpn["default"], json!("bal-vpn-Stability"));
        let sel_vpn_members = sel_vpn["outbounds"].as_array().unwrap();
        assert!(sel_vpn_members.contains(&json!("bal-vpn-Stability")));
        assert!(sel_vpn_members.contains(&json!("direct")));

        let bal_vpn = find_ob("bal-vpn-Stability");
        assert!(
            !bal_vpn["outbounds"]
                .as_array()
                .unwrap()
                .contains(&json!("direct"))
        );

        let sel_single = find_ob("sel-single_open");
        assert_eq!(sel_single["type"], json!("selector"));
        let single_members = sel_single["outbounds"].as_array().unwrap();
        assert_eq!(single_members.len(), 2);
        assert_eq!(single_members[1], json!("direct"));
        assert_eq!(sel_single["default"], single_members[0]);

        let sel_closed = find_ob("sel-closed");
        let closed_members = sel_closed["outbounds"].as_array().unwrap();
        assert!(closed_members.contains(&json!("block")));
        assert!(!closed_members.contains(&json!("direct")));

        let sel_keep = find_ob("sel-keep_sec");
        let keep_members = sel_keep["outbounds"].as_array().unwrap();
        assert!(!keep_members.contains(&json!("direct")));
        assert!(!keep_members.contains(&json!("block")));
    }

    #[test]
    fn test_global_excluded_ips_scoped_to_client_intercept_inbound() {
        for (proxy_mode, expected_inbound) in [
            ("tproxy", "tproxy-in"),
            ("tun", "tun-in"),
            ("ebpf", "ebpf-in"),
            ("socks", "mixed-in"),
        ] {
            let mut store = RouterStoreData::factory_defaults();
            store.settings.proxy_mode = proxy_mode.to_string();
            store.settings.block_doh = true;
            store.settings.excluded_ips = vec!["10.117.10.121".to_string()];
            store.outbound_sources.push(OutboundSource {
                id: "src_test".to_string(),
                enabled: true,
                source_type: "urls".to_string(),
                proxy_links: vec![
                    "vless://11111111-1111-4111-8111-111111111111@203.0.113.10:443?type=tcp#node1"
                        .to_string(),
                ],
                cached_nodes: vec![make_test_vless_node(
                    "node1",
                    "203.0.113.10",
                    443,
                    "11111111-1111-4111-8111-111111111111",
                )],
                ..Default::default()
            });
            store.sections = vec![RoutingSection {
                id: "main".to_string(),
                enabled: true,
                label: "Main".to_string(),
                connection_type: "vless".to_string(),
                action: "proxy".to_string(),
                outbound_source_refs: vec!["src_test".to_string()],
                mixed_proxy_enabled: true,
                mixed_proxy_port: 7890,
                ..Default::default()
            }];

            let cfg = compile_core_config(&store).expect("compile core config");
            let rules = cfg["route"]["rules"].as_array().unwrap();

            let excl_rule = rules
                .iter()
                .find(|r| {
                    r["source_ip_cidr"] == json!(["10.117.10.121/32"]) && r["outbound"] == "direct"
                })
                .expect("global excluded_ips rule");
            assert_eq!(
                excl_rule["inbound"],
                json!([expected_inbound]),
                "mode={proxy_mode}: excluded_ips must be scoped to {expected_inbound} so explicit mixed-sec-* traffic is not forced direct"
            );

            assert!(
                rules
                    .iter()
                    .any(|r| r["inbound"] == json!(["mixed-sec-main"]) && r["outbound"] != "direct"),
                "mode={proxy_mode}: mixed-sec-main rule must route to section outbound"
            );

            let v1 = crate::yaml_codec::migrate_legacy_json_to_tachyon_v1(&cfg);
            let v1_rules = v1["routing"]["rules"].as_array().unwrap();
            let expected_listener = format!("listener:{expected_inbound}");
            assert!(
                v1_rules.iter().any(|r| {
                    r.as_str().is_some_and(|s| {
                        s.contains(&expected_listener)
                            && s.contains("src_cidr:10.117.10.121/32")
                            && s.ends_with("-> direct")
                    })
                }),
                "mode={proxy_mode}: tachyon/v1 DSL rule must keep both {expected_listener} and src_cidr"
            );
        }
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_router_subscription_honors_inbound_public_host_naive_sni_and_managed_clients() {
        let mut store = RouterStoreData::factory_defaults();
        store.servers.push(InboundServer {
            id: "hy2_managed".to_string(),
            enabled: true,
            label: "Hy2".to_string(),
            protocol: "hysteria2".to_string(),
            listen_port: 8443,
            public_host: "hy2.custom.example".to_string(),
            tls_server_name: "hy2.custom.example".to_string(),
            password: "unused-fallback-secret".to_string(),
            clients_managed: true,
            clients: vec![InboundClient {
                id: "c1".to_string(),
                name: "alice".to_string(),
                enabled: true,
                password: "alice-real-password".to_string(),
                sub_id: "alice-sub".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        });
        store.servers.push(InboundServer {
            id: "naive_sni".to_string(),
            enabled: true,
            label: "Naive".to_string(),
            protocol: "naive".to_string(),
            listen_port: 8444,
            public_host: "naive.custom.example".to_string(),
            tls_server_name: "naive.custom.example".to_string(),
            server_username: "nuser".to_string(),
            password: "npass".to_string(),
            ..Default::default()
        });
        store.servers.push(InboundServer {
            id: "vless_fallback".to_string(),
            enabled: true,
            label: "VLESS".to_string(),
            protocol: "vless".to_string(),
            listen_port: 8445,
            server_uuid: "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
            security: "tls".to_string(),
            ..Default::default()
        });

        // Simulate LAN subscription delivery host (must not overwrite explicit srv.public_host)
        let plain = build_router_subscription_payload(&store, Some("192.168.1.1"), "plain");
        assert!(plain.contains("hysteria2://alice-real-password@hy2.custom.example:8443"));
        assert!(!plain.contains("unused-fallback-secret"));
        assert!(!plain.contains("192.168.1.1:8443"));
        assert!(plain.contains(
            "naive+https://nuser:npass@naive.custom.example:8444?sni=naive.custom.example"
        ));
        assert!(plain.contains("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa@192.168.1.1:8445"));

        // Verify direct JSON subscription format preserves naive TLS server_name without URI roundtrip
        let json_sub = build_router_subscription_payload(&store, Some("192.168.1.1"), "json");
        let json_val: Value = serde_json::from_str(&json_sub).expect("valid router json sub");
        let naive_ob = json_val["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["type"] == "naive")
            .expect("naive outbound in router json sub");
        assert_eq!(naive_ob["tls"]["server_name"], "naive.custom.example");

        // Multi-client managed server must not leak fallback password or another client secret in shared router sub
        store.servers[0].clients.push(InboundClient {
            id: "c2".to_string(),
            name: "bob".to_string(),
            enabled: true,
            password: "bob-secret".to_string(),
            sub_id: "bob-sub".to_string(),
            ..Default::default()
        });
        let plain_multi = build_router_subscription_payload(&store, Some("192.168.1.1"), "plain");
        assert!(!plain_multi.contains("hy2.custom.example:8443"));
        assert!(!plain_multi.contains("alice-real-password"));
        assert!(!plain_multi.contains("bob-secret"));
    }

    #[test]
    fn test_effective_node_copy_uri_synthesizes_share_links_instead_of_json_standalone() {
        let json_xhttp_node = ParsedProxyNode {
            tag: "EE Tallinn".to_string(),
            protocol: "vless".to_string(),
            server: "198.51.100.20".to_string(),
            server_port: 443,
            country: "EE".to_string(),
            raw_uri: "json:standalone".to_string(),
            outbound_json: json!({
                "type": "vless",
                "tag": "EE Tallinn",
                "server": "198.51.100.20",
                "server_port": 443,
                "uuid": "11111111-2222-3333-4444-555555555555",
                "transport": {
                    "type": "xhttp",
                    "mode": "auto",
                    "path": "/xhttp",
                    "host": "cdn.example.com"
                },
                "tls": {
                    "enabled": true,
                    "server_name": "cdn.example.com",
                    "utls": { "enabled": true, "fingerprint": "chrome" },
                    "reality": { "enabled": true, "public_key": "PUBKEY123", "short_id": "abcd" }
                }
            }),
        };
        let uri = effective_node_copy_uri(&json_xhttp_node).expect("synthesized vless xhttp uri");
        assert!(!uri.contains("json:standalone"));
        assert!(uri.starts_with("vless://11111111-2222-3333-4444-555555555555@198.51.100.20:443?"));
        assert!(uri.contains("security=reality"));
        assert!(uri.contains("pbk=PUBKEY123"));
        assert!(uri.contains("sid=abcd"));
        assert!(uri.contains("type=xhttp"));
        assert!(uri.contains("path=%2Fxhttp"));

        let hidden_node = ParsedProxyNode {
            tag: "detour-dep".to_string(),
            protocol: "vless".to_string(),
            server: "198.51.100.21".to_string(),
            server_port: 443,
            country: String::new(),
            raw_uri: "json:hidden|Group".to_string(),
            outbound_json: json_xhttp_node.outbound_json.clone(),
        };
        assert!(effective_node_copy_uri(&hidden_node).is_none());
    }

    #[test]
    fn test_tproxy_fullcone_emitted_only_for_tachyon_core() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.proxy_mode = "tproxy".into();
        store.settings.tun_endpoint_independent_nat = true;
        store.settings.engine_variant = "tachyon-core".into();
        let cfg = compile_core_config(&store).expect("compile tachyon-core tproxy config");
        let tproxy_in = cfg["inbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["tag"] == "tproxy-in")
            .expect("tproxy-in");
        assert_eq!(tproxy_in["fullcone"], true);
        assert_eq!(cfg["route"]["fullcone"], true);

        store.settings.engine_variant = "sing-box".into();
        let sb_cfg = compile_core_config(&store).expect("compile sing-box config");
        let sb_tproxy_in = sb_cfg["inbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["tag"] == "tproxy-in")
            .expect("sing-box tproxy-in");
        assert!(sb_tproxy_in.get("fullcone").is_none());
        assert!(sb_cfg["route"].get("fullcone").is_none());
    }

    #[test]
    fn test_ebpf_proxy_mode_emits_ebpf_inbound_and_policy() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.proxy_mode = "ebpf".into();
        store.settings.selective_tproxy = true;
        store.settings.fakeip_enabled = true;
        store.settings.ebpf_interfaces = vec!["br-lan".into()];
        store.settings.ebpf_dscp_enabled = true;
        store.settings.ebpf_default_dscp = "CS0".into();
        store.settings.ebpf_dscp_rules = vec![crate::store::EbpfDscpRule {
            protocol: "udp".into(),
            port: Some(53),
            port_range: None,
            cidr: None,
            action: None,
            dscp: Some("EF".into()),
        }];
        store.settings.excluded_ips = vec!["192.168.1.50".into()];

        let cfg = compile_core_config(&store).expect("compile ebpf core config");
        let ebpf_in = cfg["inbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["tag"] == "ebpf-in")
            .expect("ebpf-in inbound must be emitted");
        assert_eq!(ebpf_in["type"], "ebpf");
        assert_eq!(ebpf_in["listen_port"], 1602);
        assert_eq!(ebpf_in["interfaces"], json!(["br-lan"]));
        assert_eq!(ebpf_in["tproxy_mark"], 0x2000_0000u32);
        assert_eq!(ebpf_in["bypass_mark"], 0x4000_0000u32);
        assert_eq!(ebpf_in["auto_route"], false);
        assert_eq!(ebpf_in["fallback_tproxy"], true);
        assert_eq!(ebpf_in["dscp_enabled"], true);
        assert_eq!(ebpf_in["default_dscp"], "CS0");
        assert_eq!(ebpf_in["dscp_rules"][0]["dscp"], "EF");
        assert!(
            ebpf_in["proxy_cidrs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c == "198.18.0.0/15")
        );
        assert!(
            ebpf_in["clients"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["cidr"] == "192.168.1.50/32" && c["action"] == "direct")
        );
        assert_eq!(cfg["route"]["default_mark"], 1073741824);
    }

    #[test]
    fn test_urltest_failover_and_priority_emit_multi_url_and_strategy() {
        let mut store = RouterStoreData::factory_defaults();
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_multi".into(),
            name: "MultiSrc".into(),
            enabled: true,
            source_type: "urls".into(),
            proxy_links: vec![
                "vless://11111111-2222-3333-4444-555555555555@198.51.100.10:443?type=tcp#NodeA"
                    .into(),
                "vless://22222222-2222-3333-4444-555555555555@198.51.100.11:443?type=tcp#NodeB"
                    .into(),
            ],
            cached_nodes: vec![
                make_test_vless_node(
                    "NodeA",
                    "198.51.100.10",
                    443,
                    "11111111-2222-3333-4444-555555555555",
                ),
                make_test_vless_node(
                    "NodeB",
                    "198.51.100.11",
                    443,
                    "22222222-2222-3333-4444-555555555555",
                ),
            ],
            ..Default::default()
        });
        let bal = crate::store::BalancerConfig {
            id: "failover_multi".into(),
            enabled: true,
            name: "FailoverMulti".into(),
            balancer_type: "urltest".into(),
            mode: "failover".into(),
            testing_url: "https://www.gstatic.com/generate_204".into(),
            testing_urls: vec![
                "https://cp.cloudflare.com/generate_204".into(),
                "https://www.gstatic.com/generate_204".into(),
            ],
            expected_status_by_url: std::collections::BTreeMap::from([(
                "https://cp.cloudflare.com/generate_204".to_string(),
                vec![200, 204],
            )]),
            multi_url_strategy: "best_case".into(),
            check_interval: 60,
            ..Default::default()
        };
        store.balancers.push(bal);

        let sec = crate::store::RoutingSection {
            id: "sec_multi".into(),
            label: "SecMulti".into(),
            enabled: true,
            action: "proxy".into(),
            connection_type: "vless".into(),
            outbound_source_refs: vec!["src_multi".into()],
            balancer_refs: vec!["failover_multi".into()],
            user_domains: vec!["example.org".into()],
            ..Default::default()
        };
        store.sections.push(sec);

        let cfg = compile_core_config(&store).expect("compile multi-url failover");
        let bal_out = cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["type"] == "urltest" && o["mode"] == "failover")
            .expect("compiled failover urltest outbound");
        assert_eq!(bal_out["url"], "https://www.gstatic.com/generate_204");
        assert_eq!(
            bal_out["urls"],
            json!(["https://cp.cloudflare.com/generate_204"]),
            "compiled failover urltest must emit additional testing_urls: {bal_out}"
        );
        assert_eq!(bal_out["multi_url_strategy"], "best_case");
        assert_eq!(
            bal_out["expected_status_by_url"],
            json!({"https://cp.cloudflare.com/generate_204": [200, 204]})
        );

        let v1 = crate::yaml_codec::migrate_legacy_json_to_tachyon_v1(&cfg);
        let v1_bal = v1["upstreams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["type"] == "fallback")
            .expect("v1 fallback upstream");
        assert_eq!(
            v1_bal["expected_status_by_url"],
            json!({"https://cp.cloudflare.com/generate_204": [200, 204]})
        );
        assert_eq!(
            v1_bal["urls"],
            json!(["https://cp.cloudflare.com/generate_204"])
        );
        assert_eq!(v1_bal["multi_url_strategy"], "best_case");
    }

    #[cfg(feature = "fuzzer")]
    #[test]
    fn test_inspect_custom_profile_omits_preset_custom_in_compiled_outbound() {
        let profile = json!({
            "desync_preset": "custom",
            "desync_mode": "multi_disorder",
            "desync_fooling": "badseq_badack_badsum",
            "desync_split_pos": "1,sniext+1,host+1",
            "desync_fake_sni": "ozon.ru",
            "desync_tlsrec_first": true,
            "desync_wsize": 1,
            "desync_wscale": 6
        });
        let args = crate::fuzzer::tachyon_desync_json_to_apply_args(&profile).expect("apply args");
        let mut sec_map = serde_json::Map::new();
        crate::fuzzer::apply_desync_args_to_section_map(&mut sec_map, &args);
        let opts_str = sec_map
            .get("desync_opts")
            .and_then(Value::as_str)
            .expect("desync_opts");

        let compiled = parse_desync_args_to_outbound(opts_str, "desync-test", false);
        assert_eq!(compiled["mode"], "multi_disorder");
        assert!(
            compiled.get("preset").is_none(),
            "preset=custom must never be emitted to tachyon-core outbound JSON: {compiled}"
        );
    }

    #[test]
    fn test_parse_desync_args_ignores_preset_custom() {
        let legacy =
            parse_desync_args_to_outbound("preset=custom mode=fake_split", "desync-legacy", false);
        assert_eq!(legacy["mode"], "fake_split");
        assert!(
            legacy.get("preset").is_none(),
            "legacy preset=custom in desync_opts must be ignored: {legacy}"
        );
    }

    #[test]
    fn test_excluded_ips_emits_excluded_dns_in_bypassing_fakeip() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.fakeip_enabled = true;
        store.settings.excluded_ips = vec!["192.168.1.50".into()];

        let cfg = compile_core_config(&store).expect("compile excluded_ips DNS config");
        let excluded_in = cfg["inbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["tag"] == "excluded-dns-in")
            .expect("excluded-dns-in inbound must be emitted");
        assert_eq!(excluded_in["type"], "direct");
        assert_eq!(excluded_in["listen_port"], EXCLUDED_DNS_INBOUND_PORT);

        let hijack = cfg["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["action"] == "hijack-dns")
            .expect("hijack-dns rule");
        assert!(
            hijack["inbound"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "excluded-dns-in"),
            "excluded-dns-in must participate in hijack-dns: {hijack}"
        );

        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        let excl_pos = dns_rules
            .iter()
            .position(|r| r["inbound"] == json!(["excluded-dns-in"]) && r["server"] == "dns-remote")
            .expect("excluded-dns-in must route to dns-remote");
        let fakeip_pos = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-fakeip")
            .expect("dns-fakeip rule");
        assert!(
            excl_pos < fakeip_pos,
            "excluded-dns-in rule must precede dns-fakeip rule: {dns_rules:?}"
        );
    }

    #[test]
    fn test_routing_section_source_macs_scopes_exclude_direct_dns_and_aaaa_rules() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.fakeip_enabled = false;
        store.settings.enable_ipv6 = true;
        store.settings.ipv6_mode = "dual_stack".to_string();
        store.outbound_sources = vec![OutboundSource {
            id: "src_vpn".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#VPN1"
                    .to_string(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "VPN1",
                "vpn.example.org",
                443,
                "11111111-1111-4111-8111-111111111111",
            )],
            ..Default::default()
        }];
        store.sections.clear();
        store.sections.push(RoutingSection {
            id: "sec_mac_only".to_string(),
            enabled: true,
            label: "MAC Only".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_vpn".to_string()],
            ipv6_support: "0".to_string(),
            geoip_codes: vec!["ru".to_string()],
            geoip_mode: "exclude_direct".to_string(),
            user_domains: vec!["mac-scoped.example".to_string()],
            source_macs: vec!["AA-BB-CC-DD-EE-01".to_string()],
            ..Default::default()
        });

        let cfg =
            compile_core_config_with_wan6(&store, true).expect("compile MAC-scoped section config");
        let route_rules = cfg["route"]["rules"].as_array().unwrap();
        let geo_direct_rule = route_rules
            .iter()
            .find(|r| {
                r.get("outbound").and_then(Value::as_str) == Some("direct")
                    && r.get("rule_set")
                        .and_then(Value::as_array)
                        .is_some_and(|arr| arr.iter().any(|v| v == "geoip-ru"))
            })
            .expect("exclude_direct geoip rule must be emitted");
        assert_eq!(
            geo_direct_rule.get("source_mac_address"),
            Some(&json!(["aa:bb:cc:dd:ee:01"])),
            "exclude_direct geoip rule must keep MAC device scope: {geo_direct_rule}"
        );

        let aaaa_rules = cfg["dns"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r.get("query_type") == Some(&json!(["AAAA"])))
            .collect::<Vec<_>>();
        assert!(
            aaaa_rules
                .iter()
                .any(|r| { r.get("source_mac_address") == Some(&json!(["aa:bb:cc:dd:ee:01"])) }),
            "AAAA rule must carry source_mac_address when section scopes only by MAC: {aaaa_rules:?}"
        );
    }

    #[test]
    fn test_p1_hyphenated_mac_lookup_and_fakeip_mac_scoped_pre_resolve() {
        let arp = "IP address       HW type     Flags       HW address            Mask     Device\n192.168.1.50     0x1         0x2         aa:bb:cc:11:22:33     *        br-lan\n";
        let resolved =
            resolve_device_targets_with_tables(&["AA-BB-CC-11-22-33".to_string()], arp, "");
        assert_eq!(resolved, vec!["192.168.1.50/32".to_string()]);

        let mut store = RouterStoreData::factory_defaults();
        store.settings.fakeip_enabled = true;
        store.outbound_sources = vec![OutboundSource {
            id: "src_vpn".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#VPN1"
                    .to_string(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "VPN1",
                "vpn.example.org",
                443,
                "11111111-1111-4111-8111-111111111111",
            )],
            ..Default::default()
        }];
        store.sections.clear();
        store.sections.push(RoutingSection {
            id: "sec_mac_fakeip".to_string(),
            enabled: true,
            label: "MAC FakeIP".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_vpn".to_string()],
            geoip_codes: vec!["ru".to_string()],
            geoip_mode: "exclude_direct".to_string(),
            user_subnets: vec!["203.0.113.0/24".to_string()],
            resolve_real_ip_for_routing: true,
            source_macs: vec!["AA-BB-CC-DD-EE-01".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config_with_wan6(&store, false)
            .expect("compile fakeip + MAC-scoped section");
        let resolve_rules = cfg["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r.get("action").and_then(Value::as_str) == Some("resolve"))
            .collect::<Vec<_>>();
        assert!(
            !resolve_rules.is_empty(),
            "expected at least one resolve rule"
        );
        for rr in &resolve_rules {
            assert_eq!(
                rr.get("source_mac_address"),
                Some(&json!(["aa:bb:cc:dd:ee:01"])),
                "MAC-scoped section must never emit unscoped global resolve rule under FakeIP: {rr}"
            );
        }
    }

    #[test]
    fn test_issue_804_condition_operator_or_and_not_and_expression_compilation() {
        let mut store = RouterStoreData::factory_defaults();
        store.outbound_sources = vec![OutboundSource {
            id: "src_vpn".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#VPN1"
                    .to_string(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "VPN1",
                "vpn.example.org",
                443,
                "11111111-1111-4111-8111-111111111111",
            )],
            ..Default::default()
        }];
        let sections_map = json!({
            "cond_alpha": {
                ".type": "condition",
                ".name": "cond_alpha",
                ".index": 0,
                "enabled": "1",
                "name": "Alpha",
                "user_domains": ["alpha.example"]
            },
            "cond_beta": {
                ".type": "condition",
                ".name": "cond_beta",
                ".index": 1,
                "enabled": "1",
                "name": "Beta",
                "user_domains": ["beta.example"]
            },
            "cond_dev": {
                ".type": "condition",
                ".name": "cond_dev",
                ".index": 2,
                "enabled": "1",
                "name": "Dev",
                "source_ip_cidr": ["192.168.1.50/32"]
            },
            "sec_or": {
                ".type": "section",
                ".name": "sec_or",
                ".index": 3,
                "enabled": "1",
                "label": "Default OR",
                "action": "proxy",
                "outbound_source_refs": ["src_vpn"],
                "condition_refs": ["cond_alpha", "cond_beta"]
            }
        });
        store.import_from_json_sections(sections_map.as_object().unwrap());
        // Restore proxy link node since import_from_json_sections replaces outbound_sources without cache
        store.outbound_sources = vec![OutboundSource {
            id: "src_vpn".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#VPN1"
                    .to_string(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "VPN1",
                "vpn.example.org",
                443,
                "11111111-1111-4111-8111-111111111111",
            )],
            ..Default::default()
        }];

        // 1. Imported 2-condition section defaults to "or" and emits standalone rules for BOTH sets
        assert_eq!(store.sections[0].condition_operator, "or");
        let cfg_or = compile_core_config_with_wan6(&store, false).expect("compile OR section");
        let or_rules: Vec<&Value> = cfg_or["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| {
                r.get("outbound")
                    .and_then(Value::as_str)
                    .is_some_and(|o| o.contains("sec_or") || o.contains("VPN1"))
            })
            .collect();
        let or_dump = serde_json::to_string(&or_rules).unwrap();
        assert!(
            or_dump.contains("alpha.example"),
            "missing alpha: {or_dump}"
        );
        assert!(or_dump.contains("beta.example"), "missing beta: {or_dump}");
        assert!(
            !or_rules
                .iter()
                .any(|r| r["type"] == "logical" && r["mode"] == "and"),
            "default OR must not compile into logical AND: {or_dump}"
        );

        // 2. Explicit "and" compiles logical mode="and"
        store.sections[0].condition_refs = vec!["cond_dev".to_string(), "cond_alpha".to_string()];
        store.sections[0].condition_operator = "and".to_string();
        let cfg_and = compile_core_config_with_wan6(&store, false).expect("compile AND section");
        let has_logical_and = cfg_and["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| {
                let s = serde_json::to_string(r).unwrap();
                r["type"] == "logical"
                    && r["mode"] == "and"
                    && s.contains("192.168.1.50/32")
                    && s.contains("alpha.example")
            });
        assert!(has_logical_and, "expected logical AND rule in route.rules");

        // 3. Explicit "not" compiles logical mode="or", invert=true, and does NOT suppress inline domains via covered_*
        store.sections[0].condition_refs = vec!["cond_alpha".to_string()];
        store.sections[0].condition_operator = "not".to_string();
        store.sections[0].user_domains = vec!["alpha.example".to_string()];
        let cfg_not = compile_core_config_with_wan6(&store, false).expect("compile NOT section");
        let sec_rules: Vec<&Value> = cfg_not["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| {
                r.get("outbound")
                    .and_then(Value::as_str)
                    .is_some_and(|o| o.contains("sec_or") || o.contains("VPN1"))
            })
            .collect();
        assert!(
            sec_rules.iter().any(|r| {
                r["type"] == "logical" && r["mode"] == "or" && r["invert"] == json!(true)
            }),
            "expected logical OR invert=true for NOT operator: {sec_rules:?}"
        );
        assert!(
            sec_rules.iter().any(|r| {
                r["invert"] != json!(true)
                    && serde_json::to_string(r).unwrap().contains("alpha.example")
            }),
            "NOT condition must not mark alpha.example as covered_* for inline user_domains: {sec_rules:?}"
        );

        // 4. Non-empty condition_expression compiles boolean OR instead of forcing logical AND
        store.sections[0].user_domains.clear();
        store.sections[0].condition_operator = "and".to_string();
        store.sections[0].condition_refs = vec!["cond_alpha".to_string(), "cond_beta".to_string()];
        store.sections[0].condition_expression = "cond_alpha OR cond_beta".to_string();
        let cfg_expr =
            compile_core_config_with_wan6(&store, false).expect("compile boolean OR expression");
        let has_expr_or = cfg_expr["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| {
                let s = serde_json::to_string(r).unwrap();
                r["type"] == "logical"
                    && r["mode"] == "or"
                    && r["invert"] != json!(true)
                    && s.contains("alpha.example")
                    && s.contains("beta.example")
            });
        assert!(
            has_expr_or,
            "boolean OR expression must compile as logical OR, not logical AND"
        );
    }

    #[test]
    fn test_hash_comment_lines_in_domains_and_subnets_are_ignored_issue_761() {
        let store = RouterStoreData {
            conditions: vec![TrafficCondition {
                id: "cond_761".to_string(),
                enabled: true,
                name: "Issue 761".to_string(),
                condition_type: "atomic".to_string(),
                domains: vec![
                    "#### 4pda ####".to_string(),
                    "# comment".to_string(),
                    "4pda.ws # inline".to_string(),
                    "// slash comment".to_string(),
                ],
                user_subnets: vec![
                    "#### subnets ####".to_string(),
                    "1.1.1.0/24 # cloudflare".to_string(),
                ],
                ..Default::default()
            }],
            sections: vec![RoutingSection {
                id: "sec_761".to_string(),
                enabled: true,
                label: "DNS 761".to_string(),
                action: "dns".to_string(),
                connection_type: "dns".to_string(),
                dns_servers: vec!["1.1.1.1".to_string()],
                domains: vec![
                    "#### heading ####".to_string(),
                    "example.org # inline".to_string(),
                ],
                condition_refs: vec!["cond_761".to_string()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile issue 761");
        let rules_json = serde_json::to_string(&cfg["route"]["rules"]).unwrap();
        assert!(
            !rules_json.contains("4pda ####"),
            "heading leaked: {rules_json}"
        );
        assert!(
            !rules_json.contains("# comment"),
            "comment leaked: {rules_json}"
        );
        assert!(
            !rules_json.contains("slash comment"),
            "slash comment leaked: {rules_json}"
        );
        assert!(
            !rules_json.contains("heading ####"),
            "dns heading leaked: {rules_json}"
        );
        assert!(
            !rules_json.contains("#### subnets"),
            "subnet heading leaked: {rules_json}"
        );
        assert!(
            rules_json.contains("4pda.ws"),
            "4pda.ws missing: {rules_json}"
        );
        assert!(
            rules_json.contains("example.org"),
            "example.org missing: {rules_json}"
        );
    }

    #[test]
    fn test_disabled_subscription_server_domain_pin_is_skipped() {
        let store = RouterStoreData {
            sections: vec![RoutingSection {
                id: "sec_pin".to_string(),
                enabled: true,
                label: "Pin Test".to_string(),
                action: "connection".to_string(),
                connection_type: "proxy".to_string(),
                server_domain_rules: vec![
                    "DeadSubNode=stale.example".to_string(),
                    "direct=keep-direct.example".to_string(),
                ],
                domains: vec!["ok.example".to_string()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile pin test");
        let rules_json = serde_json::to_string(&cfg["route"]["rules"]).unwrap();
        assert!(
            !rules_json.contains("DeadSubNode"),
            "stale node pin leaked: {rules_json}"
        );
        assert!(
            !rules_json.contains("stale.example"),
            "stale domain leaked: {rules_json}"
        );
        assert!(
            rules_json.contains("keep-direct.example"),
            "built-in direct pin missing: {rules_json}"
        );
    }

    #[test]
    fn test_priority_with_direct_and_nested_urltest_section_override() {
        let store = RouterStoreData {
            outbound_sources: vec![OutboundSource {
                id: "src_eu".to_string(),
                name: "EU Sub".to_string(),
                enabled: true,
                source_type: "subscription".to_string(),
                cached_nodes: vec![crate::store::ParsedProxyNode {
                    tag: "NL-1".to_string(),
                    protocol: "vless".to_string(),
                    outbound_json: json!({
                        "type": "vless",
                        "tag": "NL-1",
                        "server": "198.51.100.10",
                        "server_port": 443,
                        "uuid": "00000000-0000-0000-0000-000000000001"
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            balancers: vec![
                BalancerConfig {
                    id: "bal_url".to_string(),
                    name: "Fast".to_string(),
                    enabled: true,
                    balancer_type: "urltest".to_string(),
                    ..Default::default()
                },
                BalancerConfig {
                    id: "bal_prio".to_string(),
                    name: "Cascade".to_string(),
                    enabled: true,
                    balancer_type: "priority".to_string(),
                    ..Default::default()
                },
            ],
            sections: vec![RoutingSection {
                id: "sec_p".to_string(),
                enabled: true,
                label: "Prio".to_string(),
                action: "connection".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_eu".to_string()],
                balancer_refs: vec!["bal_prio".to_string()],
                balancer_settings: r#"{"bal_prio":{"outbound_group_levels":["direct","bal_url"]}}"#
                    .to_string(),
                domains: vec!["example.com".to_string()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile priority nested");
        let obs = cfg["outbounds"].as_array().expect("outbounds array");
        assert!(
            obs.iter().any(|o| o["tag"] == "bal-sec_p-bal_url"),
            "nested urltest outbound missing: {obs:?}"
        );
        let prio = obs
            .iter()
            .find(|o| o["tag"] == "bal-sec_p-bal_prio")
            .expect("priority outbound");
        let prio_json = serde_json::to_string(prio).unwrap();
        assert!(
            prio_json.contains("direct") && prio_json.contains("bal-sec_p-bal_url"),
            "priority must contain direct and nested urltest: {prio_json}"
        );
    }

    #[test]
    fn test_fakeip_v6_config_gen_default_and_legacy_preservation() {
        let mut store = RouterStoreData::default();
        store.settings.ipv6_mode = "full".to_string();
        store.settings.fakeip_enabled = true;

        let cfg_default =
            compile_core_config_with_wan6(&store, true).expect("compile default fakeip v6");
        let fakeip_default = cfg_default["dns"]["servers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["tag"] == "dns-fakeip")
            .expect("dns-fakeip server");
        assert_eq!(
            fakeip_default["inet6_range"].as_str(),
            Some(crate::store::DEFAULT_FAKEIP_V6)
        );

        let mut legacy = store.clone();
        legacy.settings.fakeip_inet6_range = crate::store::LEGACY_FAKEIP_V6.to_string();
        let cfg_legacy =
            compile_core_config_with_wan6(&legacy, true).expect("compile legacy fakeip v6");
        let fakeip_legacy = cfg_legacy["dns"]["servers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["tag"] == "dns-fakeip")
            .expect("dns-fakeip server");
        assert_eq!(
            fakeip_legacy["inet6_range"].as_str(),
            Some(crate::store::LEGACY_FAKEIP_V6)
        );
    }

    #[test]
    fn test_proxy_section_and_source_can_detour_through_desync_section() {
        let mut store = RouterStoreData::factory_defaults();
        store.outbound_sources = vec![
            OutboundSource {
                id: "src_desync".into(),
                enabled: true,
                name: "MyDesync".into(),
                source_type: "desync".into(),
                desync_preset: "adaptive".into(),
                ..Default::default()
            },
            OutboundSource {
                id: "src_vless_sec".into(),
                enabled: true,
                name: "VlessSec".into(),
                source_type: "vless".into(),
                server: "198.51.100.10".into(),
                server_port: 443,
                uuid: "11111111-1111-1111-1111-111111111111".into(),
                ..Default::default()
            },
            OutboundSource {
                id: "src_vless_detour".into(),
                enabled: true,
                name: "VlessDetour".into(),
                source_type: "vless".into(),
                server: "198.51.100.20".into(),
                server_port: 443,
                uuid: "22222222-2222-2222-2222-222222222222".into(),
                outbound_detour_enabled: true,
                outbound_detour_section: "sec_ds".into(),
                ..Default::default()
            },
        ];
        store.sections = vec![
            RoutingSection {
                id: "sec_ds".into(),
                enabled: true,
                label: "DesyncPipe".into(),
                connection_type: "desync".into(),
                action: "desync".into(),
                outbound_source_refs: vec!["src_desync".into()],
                user_domains: vec!["ds.example".into()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_vpn".into(),
                enabled: true,
                label: "VpnViaDs".into(),
                connection_type: "proxy".into(),
                action: "connection".into(),
                outbound_source_refs: vec!["src_vless_sec".into()],
                outbound_detour_enabled: true,
                outbound_detour_section: "sec_ds".into(),
                user_domains: vec!["vpn.example".into()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_vpn2".into(),
                enabled: true,
                label: "VpnSrcViaDs".into(),
                connection_type: "proxy".into(),
                action: "connection".into(),
                outbound_source_refs: vec!["src_vless_detour".into()],
                user_domains: vec!["vpn2.example".into()],
                ..Default::default()
            },
        ];

        let cfg = compile_core_config(&store).expect("compile detour via desync");
        let obs = cfg["outbounds"].as_array().expect("outbounds");
        let ds_tag = obs
            .iter()
            .find(|o| o["type"] == "desync")
            .and_then(|o| o["tag"].as_str())
            .expect("desync outbound present");
        let vless_sec = obs
            .iter()
            .find(|o| o["type"] == "vless" && o["server"] == "198.51.100.10")
            .expect("section vless outbound");
        let vless_src = obs
            .iter()
            .find(|o| o["type"] == "vless" && o["server"] == "198.51.100.20")
            .expect("source vless outbound");
        assert_eq!(
            vless_sec["detour"].as_str(),
            Some(ds_tag),
            "section detour should resolve sec_ds to {ds_tag}: {vless_sec}"
        );
        assert_eq!(
            vless_src["detour"].as_str(),
            Some(ds_tag),
            "source detour should resolve sec_ds to {ds_tag}: {vless_src}"
        );
    }

    #[test]
    fn test_audit_35694_group_prefix_balancer_pool_and_wildcard_group() {
        use crate::store::{BalancerConfig, OutboundGroup, PriorityLevelConfig};
        let mut store = RouterStoreData::factory_defaults();
        store.outbound_sources = vec![
            OutboundSource {
                id: "src_a".into(),
                enabled: true,
                name: "A".into(),
                source_type: "vless".into(),
                server: "198.51.100.1".into(),
                server_port: 443,
                uuid: "11111111-1111-1111-1111-111111111111".into(),
                ..Default::default()
            },
            OutboundSource {
                id: "src_b".into(),
                enabled: true,
                name: "B".into(),
                source_type: "vless".into(),
                server: "198.51.100.2".into(),
                server_port: 443,
                uuid: "22222222-2222-2222-2222-222222222222".into(),
                ..Default::default()
            },
        ];
        store.outbound_groups = vec![
            OutboundGroup {
                id: "grp_a".into(),
                enabled: true,
                name: "GrpA".into(),
                source_refs: vec!["src_a".into()],
                ..Default::default()
            },
            OutboundGroup {
                id: "grp_wild".into(),
                enabled: true,
                name: "Wild".into(),
                source_refs: vec!["*".into()],
                ..Default::default()
            },
        ];
        store.balancers = vec![BalancerConfig {
            id: "bal_prio".into(),
            enabled: true,
            name: "Prio".into(),
            balancer_type: "priority".into(),
            balancer_pool: vec!["group:grp_a".into()],
            outbound_group_levels: vec!["group:grp_a".into()],
            priority_levels: vec![PriorityLevelConfig {
                name: "group:grp_a".into(),
                ..Default::default()
            }],
            ..Default::default()
        }];
        store.sections = vec![
            RoutingSection {
                id: "sec_wild".into(),
                enabled: true,
                label: "Wild".into(),
                connection_type: "proxy".into(),
                action: "connection".into(),
                outbound_group_refs: vec!["grp_wild".into()],
                user_domains: vec!["wild.example".into()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_prio".into(),
                enabled: true,
                label: "Prio".into(),
                connection_type: "proxy".into(),
                action: "connection".into(),
                outbound_source_refs: vec!["src_a".into(), "src_b".into()],
                balancer_refs: vec!["bal_prio".into()],
                user_domains: vec!["prio.example".into()],
                ..Default::default()
            },
        ];

        let cfg = compile_core_config(&store).expect("compile audit 35694");
        let obs = cfg["outbounds"].as_array().expect("outbounds");
        let wild_sel = obs
            .iter()
            .find(|o| o["tag"] == "sel-sec_wild")
            .expect("sel-sec_wild");
        let wild_members = wild_sel["outbounds"].as_array().expect("wild members");
        assert_eq!(
            wild_members.len(),
            2,
            "wildcard group must expand to both sources: {wild_sel}"
        );

        let prio_bal = obs
            .iter()
            .find(|o| {
                o["tag"]
                    .as_str()
                    .is_some_and(|t| t.starts_with("bal-sec_prio-bal_prio"))
            })
            .expect("bal-sec_prio-bal_prio");
        let prio_str = serde_json::to_string(prio_bal).unwrap();
        assert!(
            prio_str.contains("vless-src_a"),
            "must contain src_a: {prio_str}"
        );
        assert!(
            !prio_str.contains("vless-src_b"),
            "pool group:grp_a must exclude src_b: {prio_str}"
        );
    }

    #[test]
    fn break_outbound_detour_cycles_strips_self_loop_and_group_cycle_and_keeps_acyclic_chain() {
        // 1. Direct OpenVPN self-detour via section ID (#832) + OpenVPN .ovpn profile with
        //    udp:4545, auth SHA512, tls-crypt, no explicit cipher.
        let mut store = RouterStoreData::factory_defaults();
        store.outbound_sources = vec![OutboundSource {
            id: "open_kvn".into(),
            enabled: true,
            name: "open_kvn".into(),
            source_type: "openvpn".into(),
            server: "198.51.100.45".into(),
            server_port: 4545,
            openvpn_proto: "udp".into(),
            openvpn_auth: "SHA512".into(),
            openvpn_ca: "CA_PEM".into(),
            openvpn_cert: "CERT_PEM".into(),
            openvpn_key: "KEY_PEM".into(),
            openvpn_tls_crypt:
                "-----BEGIN OpenVPN Static key V1-----\nAAAA\n-----END OpenVPN Static key V1-----"
                    .into(),
            outbound_detour_enabled: true,
            outbound_detour_section: "sec_open_kvn".into(),
            ..Default::default()
        }];
        store.sections = vec![RoutingSection {
            id: "sec_open_kvn".into(),
            enabled: true,
            label: "OpenVPN".into(),
            connection_type: "openvpn".into(),
            action: "proxy".into(),
            outbound_source_refs: vec!["open_kvn".into()],
            user_domains: vec!["example.org".into()],
            ..Default::default()
        }];

        let cfg = compile_core_config(&store).expect("compile openvpn self-detour");
        let eps = cfg["endpoints"].as_array().expect("endpoints");
        let ovpn = eps
            .iter()
            .find(|e| e["type"] == "openvpn-client")
            .expect("openvpn-client endpoint");
        assert_eq!(ovpn["server"], "198.51.100.45");
        assert_eq!(ovpn["server_port"], 4545);
        assert_eq!(ovpn["auth"], "SHA512");
        assert_eq!(ovpn["tls"]["control_wrap"]["type"], "tls_crypt");
        assert!(
            ovpn.get("detour").is_none(),
            "self-referential detour must be stripped to prevent detour cycle: {ovpn}"
        );

        // 2. Unit check on multi-hop cycle, selector-group cycle, and valid acyclic chain.
        let mut outbounds = vec![
            json!({ "type": "vless", "tag": "a", "detour": "b" }),
            json!({ "type": "vless", "tag": "b", "detour": "a" }),
            json!({ "type": "selector", "tag": "grp", "outbounds": ["ep-1"] }),
            json!({ "type": "vless", "tag": "leaf", "detour": "hop" }),
            json!({ "type": "vless", "tag": "hop" }),
        ];
        let mut endpoints =
            vec![json!({ "type": "openvpn-client", "tag": "ep-1", "detour": "grp" })];
        break_outbound_detour_cycles(&mut outbounds, &mut endpoints);
        assert!(
            outbounds[0].get("detour").is_none() || outbounds[1].get("detour").is_none(),
            "2-hop detour cycle a <-> b must be broken"
        );
        assert!(
            endpoints[0].get("detour").is_none(),
            "detour cycle through selector group must be broken"
        );
        assert_eq!(
            outbounds[3]["detour"], "hop",
            "valid acyclic detour chain must be preserved"
        );
    }

    #[test]
    fn section_source_ip_cidr_augments_condition_refs_and_match_all_in_tun_mode() {
        let mut store = RouterStoreData::factory_defaults();
        store.settings.proxy_mode = "tun".into();
        store.settings.ipv6_mode = "disabled".into();
        store.settings.enable_ipv6 = false;
        store.conditions = vec![TrafficCondition {
            id: "cond_ru".into(),
            enabled: true,
            name: "RU domains".into(),
            condition_type: "atomic".into(),
            user_domains: vec!["gosuslugi.ru".into()],
            ..Default::default()
        }];
        store.sections = vec![
            RoutingSection {
                id: "sec_wg_ru".into(),
                enabled: true,
                label: "РФ для клиентов WireGuard".into(),
                connection_type: "direct".into(),
                action: "direct".into(),
                condition_refs: vec!["cond_ru".into()],
                source_ip_cidr: vec!["10.8.20.101".into()],
                ..Default::default()
            },
            RoutingSection {
                id: "sec_wg_all".into(),
                enabled: true,
                label: "Все для клиента".into(),
                connection_type: "direct".into(),
                action: "direct".into(),
                match_all: true,
                source_ip_cidr: vec!["10.8.20.102".into()],
                fully_routed_ips: vec!["10.8.20.200".into()],
                ..Default::default()
            },
        ];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile tun store");
        let rules = cfg["route"]["rules"].as_array().expect("route rules");

        let ru_rule = rules
            .iter()
            .find(|r| {
                r.get("domain_suffix")
                    .and_then(Value::as_array)
                    .is_some_and(|a| a.iter().any(|v| v == "gosuslugi.ru"))
            })
            .expect("condition_ref rule emitted");
        assert_eq!(
            ru_rule["source_ip_cidr"],
            json!(["10.8.20.101/32"]),
            "condition_ref rule must inherit section source_ip_cidr filter: {ru_rule}"
        );

        assert!(
            rules.iter().any(|r| {
                r.get("outbound") == Some(&json!("direct"))
                    && r.get("source_ip_cidr") == Some(&json!(["10.8.20.102/32"]))
                    && r.get("domain_suffix").is_none()
            }),
            "match_all rule must inherit section source_ip_cidr filter"
        );
        assert!(
            rules.iter().any(|r| {
                r.get("outbound") == Some(&json!("direct"))
                    && r.get("source_ip_cidr") == Some(&json!(["10.8.20.200/32"]))
            }),
            "fully_routed_ips rule must retain its own source_ip_cidr"
        );
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_vless_xhttp_inbound_host_string_and_share_uri_issue_846() {
        let mut srv_full = InboundServer {
            id: "srv_xhttp_full".into(),
            enabled: true,
            label: "XHTTP-Full".into(),
            protocol: "vless".into(),
            listen_port: 8452,
            public_host: "edge.example.com".into(),
            security: "tls".into(),
            tls_server_name: "edge.example.com".into(),
            tls_alpn: vec!["h2".into(), "http/1.1".into()],
            server_uuid: "11111111-2222-4333-8444-555555555555".into(),
            transport: "xhttp".into(),
            transport_path: "/api/xhttp path".into(),
            transport_host: "cdn.example.com".into(),
            transport_xhttp_mode: "auto".into(),
            ..Default::default()
        };

        // 1. Core inbound must emit `transport.host` as string (never array) for XHTTP.
        let inbounds = build_inbound_servers(&srv_full);
        assert_eq!(inbounds.len(), 1);
        let tr = &inbounds[0]["transport"];
        assert_eq!(tr["type"], json!("xhttp"));
        assert_eq!(tr["host"], json!("cdn.example.com"));
        assert!(
            tr["host"].is_string(),
            "xhttp transport.host must be string: {tr}"
        );
        assert_eq!(tr["path"], json!("/api/xhttp path"));
        assert_eq!(tr["mode"], json!("auto"));
        assert_eq!(inbounds[0]["tls"]["alpn"], json!(["h2", "http/1.1"]));

        // 2. Share URI must contain encoded path, mode, host, and alpn.
        let uri_full = build_server_share_uri(&srv_full, None);
        assert!(
            uri_full.contains("type=xhttp"),
            "expected type=xhttp in share URI"
        );
        assert!(
            uri_full.contains("path=%2Fapi%2Fxhttp%20path"),
            "expected encoded path in share URI"
        );
        assert!(
            uri_full.contains("mode=auto"),
            "expected mode=auto in share URI"
        );
        assert!(
            uri_full.contains("host=cdn.example.com"),
            "expected host=cdn.example.com in share URI"
        );
        assert!(
            uri_full.contains("alpn=h2%2Chttp%2F1.1"),
            "expected encoded alpn in share URI"
        );

        // 3. Empty host & empty path -> omit host, emit default path=%2F and mode=auto.
        let srv_empty = InboundServer {
            id: "srv_xhttp_empty".into(),
            enabled: true,
            label: "XHTTP-Empty".into(),
            protocol: "vless".into(),
            listen_port: 8453,
            public_host: "edge.example.com".into(),
            security: "tls".into(),
            tls_server_name: "edge.example.com".into(),
            server_uuid: "22222222-2222-4333-8444-555555555555".into(),
            transport: "xhttp".into(),
            transport_path: String::new(),
            transport_host: String::new(),
            transport_hosts: Vec::new(),
            transport_xhttp_mode: String::new(),
            ..Default::default()
        };
        let inbounds_empty = build_inbound_servers(&srv_empty);
        assert_eq!(inbounds_empty[0]["transport"]["path"], json!("/"));
        assert!(inbounds_empty[0]["transport"].get("host").is_none());
        let uri_empty = build_server_share_uri(&srv_empty, None);
        assert!(
            uri_empty.contains("type=xhttp"),
            "expected type=xhttp in empty-host share URI"
        );
        assert!(
            uri_empty.contains("path=%2F"),
            "expected default path=%2F in share URI"
        );
        assert!(
            uri_empty.contains("mode=auto"),
            "expected mode=auto in empty-host share URI"
        );
        assert!(
            !uri_empty.contains("&host="),
            "empty host must be omitted from share URI"
        );

        // 4. VLESS REALITY + XHTTP also includes path, mode, host.
        srv_full.security = "reality".into();
        srv_full.reality_public_key = "PUBKEY_TEST".into();
        srv_full.reality_short_id = "abcd".into();
        srv_full.transport_xhttp_mode = "packet-up".into();
        let uri_reality = build_server_share_uri(&srv_full, None);
        assert!(
            uri_reality.contains("security=reality"),
            "expected security=reality in share URI"
        );
        assert!(
            uri_reality.contains("type=xhttp"),
            "expected type=xhttp in reality share URI"
        );
        assert!(
            uri_reality.contains("path=%2Fapi%2Fxhttp%20path"),
            "expected encoded path in reality share URI"
        );
        assert!(
            uri_reality.contains("mode=packet-up"),
            "expected mode=packet-up in reality share URI"
        );
        assert!(
            uri_reality.contains("host=cdn.example.com"),
            "expected host=cdn.example.com in reality share URI"
        );

        // 5. Router subscription payload carries the same XHTTP URI parameters.
        let mut store = RouterStoreData::empty_base();
        store.servers = vec![srv_empty];
        let sub_b64 = build_router_subscription_payload(&store, Some("edge.example.com"), "base64");
        let decoded = String::from_utf8(B64_STD.decode(sub_b64.trim()).expect("b64")).unwrap();
        assert!(
            decoded.contains("type=xhttp"),
            "expected type=xhttp in decoded subscription"
        );
        assert!(
            decoded.contains("path=%2F"),
            "expected path=%2F in decoded subscription"
        );
        assert!(
            decoded.contains("mode=auto"),
            "expected mode=auto in decoded subscription"
        );
    }

    #[test]
    fn test_issues_857_858_sni_overrides_stale_tls_sni_and_urltest_zero_interval_defaults_to_3m() {
        let mut store = RouterStoreData::empty_base();
        store.outbound_sources.push(OutboundSource {
            id: "src_naive".to_string(),
            enabled: true,
            source_type: "naive".to_string(),
            server: "new.example.com".to_string(),
            server_port: 443,
            username: "u".to_string(),
            password: "p".to_string(),
            sni: "new.example.com".to_string(),
            tls_sni: "old.example.com".to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "src_links".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@1.1.1.1:443#N1".to_string(),
                "vless://22222222-2222-2222-2222-222222222222@2.2.2.2:443#N2".to_string(),
            ],
            cached_nodes: vec![
                make_test_vless_node("N1", "1.1.1.1", 443, "11111111-1111-1111-1111-111111111111"),
                make_test_vless_node("N2", "2.2.2.2", 443, "22222222-2222-2222-2222-222222222222"),
            ],
            ..Default::default()
        });
        store.balancers.push(BalancerConfig {
            id: "bal_ut".to_string(),
            enabled: true,
            name: "Fast".to_string(),
            balancer_type: "urltest".to_string(),
            check_interval: 0,
            active_check_interval: "15s".to_string(),
            urltest_active_check_interval: String::new(),
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            match_all: true,
            outbound_source_refs: vec!["src_naive".to_string(), "src_links".to_string()],
            balancer_refs: vec!["bal_ut".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile_core_config");
        let outs = cfg["outbounds"].as_array().expect("outbounds array");
        let naive = outs
            .iter()
            .find(|o| o["tag"] == "naive-src_naive")
            .expect("naive outbound");
        assert_eq!(naive["tls"]["server_name"], "new.example.com");

        let ut = outs
            .iter()
            .find(|o| o["tag"] == "bal-Main-bal_ut")
            .expect("urltest outbound");
        assert_eq!(ut["interval"], "180s");

        let (ut_cache, _) = build_section_balancer_cache(&store, "Main");
        assert_eq!(ut_cache["bal-Main-bal_ut"]["interval"], "3m");
        assert_eq!(ut_cache["bal-Main-bal_ut"]["active_check_interval"], "");
    }

    #[test]
    fn test_openvpn_legacy_cipher_preserves_default_aead_and_mtproto_tg_ws_bridge() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(OutboundSource {
            id: "ovpn_legacy".to_string(),
            name: "Legacy OVPN".to_string(),
            source_type: "openvpn".to_string(),
            enabled: true,
            openvpn_config: concat!(
                "client\n",
                "dev tun\n",
                "proto udp\n",
                "remote ovpn.example.com 1194\n",
                "cipher AES-128-CBC\n",
                "<ca>\n-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n</ca>\n"
            )
            .to_string(),
            openvpn_cipher: "AES-128-CBC".to_string(),
            cached_nodes: vec![ParsedProxyNode {
                tag: "openvpn-ovpn_legacy".to_string(),
                protocol: "openvpn-client".to_string(),
                server: "ovpn.example.com".to_string(),
                server_port: 1194,
                outbound_json: json!({
                    "type": "openvpn-client",
                    "tag": "openvpn-ovpn_legacy",
                    "server": "ovpn.example.com",
                    "server_port": 1194,
                    "network": "udp",
                    "data_ciphers": [
                        "AES-256-GCM",
                        "AES-128-GCM",
                        "CHACHA20-POLY1305",
                        "AES-128-CBC"
                    ],
                    "data_ciphers_fallback": "AES-128-CBC",
                    "tls": {
                        "certificate": "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----"
                    }
                }),
                ..Default::default()
            }],
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "tgws1".to_string(),
            name: "TG WS".to_string(),
            source_type: "mtproto".to_string(),
            enabled: true,
            mtproto_telegram_ws: true,
            mtproto_ws_path: "/apiws".to_string(),
            mtproto_ws_fallback: "reject".to_string(),
            mtproto_ws_dc_ips: "2=149.154.167.220, dc4:149.154.167.91".to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(OutboundSource {
            id: "mtp_ext".to_string(),
            name: "External MTProto".to_string(),
            source_type: "mtproto".to_string(),
            enabled: true,
            mtproto_telegram_ws: false,
            server: "mt.example.com".to_string(),
            server_port: 443,
            password: "dd00112233445566778899aabbccddeeff".to_string(),
            ..Default::default()
        });
        #[cfg(feature = "server-inbounds")]
        store.servers.push(InboundServer {
            id: "tg_srv".to_string(),
            label: "TG WS Server".to_string(),
            enabled: true,
            protocol: "mtproto".to_string(),
            listen: "0.0.0.0".to_string(),
            listen_port: 8443,
            mtproto_secret: "00112233445566778899aabbccddeeff".to_string(),
            mtproto_faketls: "google.com".to_string(),
            mtproto_telegram_ws: true,
            ..Default::default()
        });

        store.sections.push(RoutingSection {
            id: "sec_ovpn_legacy_test".to_string(),
            enabled: true,
            action: "connection".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec![
                "ovpn_legacy".to_string(),
                "tgws1".to_string(),
                "mtp_ext".to_string(),
            ],
            user_domains: vec!["ovpn.example".to_string()],
            ..Default::default()
        });
        let cfg = compile_core_config(&store).expect("compile_core_config");
        let eps = cfg["endpoints"].as_array().expect("endpoints");
        let ovpn = eps
            .iter()
            .find(|e| e["tag"] == "openvpn-ovpn_legacy")
            .expect("openvpn endpoint");
        assert_eq!(
            ovpn["data_ciphers"],
            json!([
                "AES-256-GCM",
                "AES-128-GCM",
                "CHACHA20-POLY1305",
                "AES-128-CBC"
            ])
        );
        assert_eq!(ovpn["data_ciphers_fallback"], "AES-128-CBC");

        let outs = cfg["outbounds"].as_array().expect("outbounds");
        let tgws = outs
            .iter()
            .find(|o| o["tag"] == "mtproto-tgws1")
            .expect("mtproto-tgws1");
        assert_eq!(tgws["mode"], "telegram-ws");
        assert_eq!(tgws["ws_path"], "/apiws");
        assert_eq!(tgws["ws_fallback"], "reject");
        assert_eq!(tgws["dc_ips"]["2"], "149.154.167.220");
        assert_eq!(tgws["dc_ips"]["4"], "149.154.167.91");

        let ext = outs
            .iter()
            .find(|o| o["tag"] == "mtproto-mtp_ext")
            .expect("mtproto-mtp_ext");
        assert_eq!(ext["mode"], "mtproto");
        assert_eq!(ext["server"], "mt.example.com");
        assert_eq!(ext["server_port"], 443);
        assert_eq!(ext["secret"], "00112233445566778899aabbccddeeff");
        assert_eq!(ext["transport"], "padded_intermediate");

        #[cfg(feature = "server-inbounds")]
        {
            let bridge = outs
                .iter()
                .find(|o| o["tag"] == "telegram-ws-bridge")
                .expect("telegram-ws-bridge");
            assert_eq!(bridge["mode"], "telegram-ws");

            let rules = cfg["route"]["rules"].as_array().expect("rules");
            assert!(
                rules.iter().any(|r| {
                    r["outbound"] == "telegram-ws-bridge"
                        && r["inbound"]
                            .as_array()
                            .is_some_and(|arr| arr.iter().any(|v| v == "srv-tg_srv"))
                }),
                "mtproto server with mtproto_telegram_ws=true must route via telegram-ws-bridge"
            );
        }
    }

    #[test]
    fn test_balancer_urltest_active_check_interval_emission() {
        let make_bal = |check_interval: u32, active: &str| BalancerConfig {
            id: "bal_active".to_string(),
            enabled: true,
            name: "ActiveProbe".to_string(),
            balancer_type: "urltest".to_string(),
            check_interval,
            urltest_active_check_interval: active.to_string(),
            ..Default::default()
        };

        // 10m (600s) interval + 3m active_check_interval emits both and cache matches 10m/3m.
        let store = RouterStoreData {
            outbound_sources: vec![OutboundSource {
                id: "src_nodes".to_string(),
                enabled: true,
                source_type: "proxy_links".to_string(),
                proxy_links: vec![
                    "vless://11111111-1111-1111-1111-111111111111@198.51.100.1:443#N1".to_string(),
                    "vless://22222222-2222-2222-2222-222222222222@198.51.100.2:443#N2".to_string(),
                ],
                cached_nodes: vec![
                    make_test_vless_node(
                        "N1",
                        "198.51.100.1",
                        443,
                        "11111111-1111-1111-1111-111111111111",
                    ),
                    make_test_vless_node(
                        "N2",
                        "198.51.100.2",
                        443,
                        "22222222-2222-2222-2222-222222222222",
                    ),
                ],
                ..Default::default()
            }],
            balancers: vec![make_bal(600, "3m")],
            sections: vec![RoutingSection {
                id: "Main".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                match_all: true,
                outbound_source_refs: vec!["src_nodes".to_string()],
                balancer_refs: vec!["bal_active".to_string()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let cfg = compile_core_config(&store).expect("compile_core_config");
        let ut = cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "bal-Main-bal_active")
            .expect("urltest outbound");
        assert_eq!(ut["interval"], "600s");
        assert_eq!(ut["active_check_interval"], "3m");
        let (ut_cache, _) = build_section_balancer_cache(&store, "Main");
        assert_eq!(ut_cache["bal-Main-bal_active"]["interval"], "10m");
        assert_eq!(
            ut_cache["bal-Main-bal_active"]["active_check_interval"],
            "3m"
        );

        // Bare digits format as seconds.
        let bal_bare = build_balancer_outbound(
            "bal-bare",
            &make_bal(600, "90"),
            vec!["N1".to_string(), "N2".to_string()],
            &[],
            None,
        );
        assert_eq!(bal_bare["interval"], "600s");
        assert_eq!(bal_bare["active_check_interval"], "90s");

        // Omitted when empty, zero, invalid, equal to interval, or greater than interval.
        for bad in [
            "", "   ", "0", "0s", "bogus", "-5s", "10m", "600s", "15m", "900",
        ] {
            let ob = build_balancer_outbound(
                "bal-omit",
                &make_bal(600, bad),
                vec!["N1".to_string(), "N2".to_string()],
                &[],
                None,
            );
            assert_eq!(ob["interval"], "600s");
            assert!(
                ob.get("active_check_interval").is_none(),
                "expected active_check_interval omitted for {bad:?}, got {ob:?}"
            );
        }

        // Default check_interval=0 resolves to 180s; 3m (180s) >= 180s is omitted, 1m is kept.
        let ob_eq_default = build_balancer_outbound(
            "bal-eq-def",
            &make_bal(0, "3m"),
            vec!["N1".to_string(), "N2".to_string()],
            &[],
            None,
        );
        assert_eq!(ob_eq_default["interval"], "180s");
        assert!(ob_eq_default.get("active_check_interval").is_none());

        let ob_lt_default = build_balancer_outbound(
            "bal-lt-def",
            &make_bal(0, "1m"),
            vec!["N1".to_string(), "N2".to_string()],
            &[],
            None,
        );
        assert_eq!(ob_lt_default["interval"], "180s");
        assert_eq!(ob_lt_default["active_check_interval"], "1m");
    }

    #[test]
    fn test_priority_balancer_emits_active_check_and_early_abort_overrides_to_v1_yaml() {
        for pick_fastest in [false, true] {
            let bal = BalancerConfig {
                id: "bal_prio_opts".to_string(),
                name: "PrioOpts".to_string(),
                enabled: true,
                balancer_type: "priority".to_string(),
                mode: "priority".to_string(),
                pick_fastest,
                passive_check: true,
                active_check_interval: "25".to_string(),
                early_abort: Some(true),
                early_abort_threshold: 4,
                early_abort_quarantine: "45s".to_string(),
                ..Default::default()
            };
            let ob = build_balancer_outbound(
                "bal-Main-bal_prio_opts",
                &bal,
                vec!["n1".to_string(), "n2".to_string()],
                &[vec!["n1".to_string()], vec!["n2".to_string()]],
                None,
            );
            assert_eq!(
                ob["active_check_interval"],
                json!("25s"),
                "pick_fastest={pick_fastest}"
            );
            let cfg = json!({ "outbounds": [ob] });
            let v1 = crate::yaml_codec::migrate_legacy_json_to_tachyon_v1(&cfg);
            let up = &v1["upstreams"][0];
            assert_eq!(up["active_check_interval"], json!("25s"));
            if pick_fastest {
                assert_eq!(up["early_abort"], json!(true));
                assert_eq!(up["early_abort_threshold"], json!(4));
                assert_eq!(up["early_abort_quarantine"], json!("45s"));
            } else {
                assert_eq!(up["balancer"]["early_abort"], json!(true));
                assert_eq!(up["balancer"]["early_abort_threshold"], json!(4));
                assert_eq!(up["balancer"]["early_abort_quarantine"], json!("45s"));
            }
        }
    }

    #[test]
    fn test_amnezia_premium_source_compiles_multi_location_nodes() {
        let store = RouterStoreData {
            outbound_sources: vec![OutboundSource {
                id: "amz_prem".to_string(),
                enabled: true,
                name: "Amnezia Premium".to_string(),
                source_type: "amnezia_premium".to_string(),
                amnezia_premium_key: "vpn://dummy".to_string(),
                cached_nodes: vec![
                    ParsedProxyNode {
                        tag: "Germany (DE) [AWG]".to_string(),
                        protocol: "wireguard".to_string(),
                        server: "198.51.100.10".to_string(),
                        server_port: 51820,
                        country: "DE".to_string(),
                        raw_uri: String::new(),
                        outbound_json: json!({
                            "type": "wireguard",
                            "tag": "Germany (DE) [AWG]",
                            "server": "198.51.100.10",
                            "server_port": 51820,
                            "private_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
                            "peer_public_key": "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=",
                            "local_address": ["10.8.0.2/32"],
                            "jc": 4,
                            "jmin": 40,
                            "jmax": 70
                        }),
                    },
                    ParsedProxyNode {
                        tag: "Netherlands (NL) [VLESS]".to_string(),
                        protocol: "vless".to_string(),
                        server: "198.51.100.20".to_string(),
                        server_port: 443,
                        country: "NL".to_string(),
                        raw_uri: String::new(),
                        outbound_json: json!({
                            "type": "vless",
                            "tag": "Netherlands (NL) [VLESS]",
                            "server": "198.51.100.20",
                            "server_port": 443,
                            "uuid": "11111111-1111-4111-8111-111111111111"
                        }),
                    },
                ],
                ..Default::default()
            }],
            sections: vec![RoutingSection {
                id: "Main".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                match_all: true,
                outbound_source_refs: vec!["amz_prem".to_string()],
                ..Default::default()
            }],
            ..Default::default()
        };

        let cfg = compile_core_config(&store).expect("compile amnezia_premium source");
        let eps = cfg["endpoints"].as_array().expect("endpoints");
        assert!(
            eps.iter()
                .any(|e| e["tag"] == "Germany (DE) [AWG]" && e["type"] == "wireguard"),
            "expected AWG wireguard endpoint in compiled config"
        );
        let outs = cfg["outbounds"].as_array().expect("outbounds");
        assert!(
            outs.iter()
                .any(|o| o["tag"] == "Netherlands (NL) [VLESS]" && o["type"] == "vless"),
            "expected VLESS outbound in compiled config"
        );
        let sel = outs
            .iter()
            .find(|o| o["tag"] == "sel-Main")
            .expect("sel-Main selector");
        let sel_members = sel["outbounds"].as_array().expect("selector outbounds");
        assert!(sel_members.iter().any(|m| m == "Germany (DE) [AWG]"));
        assert!(sel_members.iter().any(|m| m == "Netherlands (NL) [VLESS]"));
    }

    #[test]
    fn test_protocol_filters_and_server_filter_spec_auto_enable() {
        let inc_src = OutboundSource {
            include_protocols: vec!["hy2".to_string()],
            ..Default::default()
        };
        assert!(passes_source_filters(&inc_src, "Node 1", "DE", "hysteria2"));
        assert!(!passes_source_filters(&inc_src, "Node 2", "DE", "vless"));

        let exc_src = OutboundSource {
            exclude_protocols: vec!["ss".to_string()],
            ..Default::default()
        };
        assert!(!passes_source_filters(
            &exc_src,
            "Node 3",
            "NL",
            "shadowsocks"
        ));
        assert!(passes_source_filters(&exc_src, "Node 4", "NL", "trojan"));

        let map = serde_json::json!({
            "filter_mode": "include",
            "include_protocols": ["hy2"]
        })
        .as_object()
        .unwrap()
        .clone();
        let spec = ServerFilterSpec::from_json_map(&map);
        assert!(spec.include_proxy_parameters);
        let tags = vec!["n-hy2".to_string(), "n-vless".to_string()];
        let outs = vec![
            json!({"tag": "n-hy2", "type": "hysteria2", "server_port": 443}),
            json!({"tag": "n-vless", "type": "vless", "server_port": 443}),
        ];
        let filtered = apply_server_filter_spec(&tags, &spec, &[], &HashMap::new(), &outs);
        assert_eq!(filtered, vec!["n-hy2".to_string()]);
    }

    #[test]
    fn test_amnezia_premium_protocol_filter_in_config_gen() {
        let store = RouterStoreData {
            outbound_sources: vec![OutboundSource {
                id: "amz_prem".to_string(),
                enabled: true,
                name: "Amnezia Premium".to_string(),
                source_type: "amnezia_premium".to_string(),
                amnezia_premium_key: "vpn://dummy".to_string(),
                amnezia_premium_protocol: "awg".to_string(),
                cached_nodes: vec![
                    ParsedProxyNode {
                        tag: "Germany (DE) [AWG]".to_string(),
                        protocol: "wireguard".to_string(),
                        server: "198.51.100.10".to_string(),
                        server_port: 51820,
                        country: "DE".to_string(),
                        raw_uri: String::new(),
                        outbound_json: json!({
                            "type": "wireguard",
                            "tag": "Germany (DE) [AWG]",
                            "server": "198.51.100.10",
                            "server_port": 51820
                        }),
                    },
                    ParsedProxyNode {
                        tag: "Netherlands (NL) [VLESS]".to_string(),
                        protocol: "vless".to_string(),
                        server: "198.51.100.20".to_string(),
                        server_port: 443,
                        country: "NL".to_string(),
                        raw_uri: String::new(),
                        outbound_json: json!({
                            "type": "vless",
                            "tag": "Netherlands (NL) [VLESS]",
                            "server": "198.51.100.20",
                            "server_port": 443,
                            "uuid": "11111111-1111-4111-8111-111111111111"
                        }),
                    },
                ],
                ..Default::default()
            }],
            sections: vec![RoutingSection {
                id: "Main".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                match_all: true,
                outbound_source_refs: vec!["amz_prem".to_string()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let cfg = compile_core_config(&store).expect("compile");
        let eps = cfg["endpoints"].as_array().expect("endpoints");
        assert!(eps.iter().any(|e| e["tag"] == "Germany (DE) [AWG]"));
        let outs = cfg["outbounds"].as_array().expect("outbounds");
        assert!(!outs.iter().any(|o| o["tag"] == "Netherlands (NL) [VLESS]"));
    }

    #[test]
    fn test_priority_compiles_nested_urltest_omitted_from_section_refs() {
        let store = RouterStoreData {
            outbound_sources: vec![OutboundSource {
                id: "src_pool".to_string(),
                enabled: true,
                source_type: "links".to_string(),
                proxy_links: vec![
                    "vless://11111111-1111-1111-1111-111111111111@1.1.1.1:443#Alpha".to_string(),
                    "vless://22222222-2222-2222-2222-222222222222@2.2.2.2:443#Beta".to_string(),
                ],
                cached_nodes: vec![
                    make_test_vless_node(
                        "Alpha",
                        "1.1.1.1",
                        443,
                        "11111111-1111-1111-1111-111111111111",
                    ),
                    make_test_vless_node(
                        "Beta",
                        "2.2.2.2",
                        443,
                        "22222222-2222-2222-2222-222222222222",
                    ),
                ],
                ..Default::default()
            }],
            balancers: vec![
                BalancerConfig {
                    id: "bal_ut".to_string(),
                    enabled: true,
                    name: "Fast".to_string(),
                    balancer_type: "urltest".to_string(),
                    mode: "least_test".to_string(),
                    ..Default::default()
                },
                BalancerConfig {
                    id: "bal_prio".to_string(),
                    enabled: true,
                    name: "Prio".to_string(),
                    balancer_type: "priority".to_string(),
                    mode: "priority".to_string(),
                    outbound_group_levels: vec!["direct".to_string(), "bal_ut".to_string()],
                    ..Default::default()
                },
            ],
            sections: vec![RoutingSection {
                id: "Sec".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                outbound_source_refs: vec!["src_pool".to_string()],
                balancer_refs: vec!["bal_prio".to_string()],
                user_domains: vec!["example.com".to_string()],
                ..Default::default()
            }],
            ..Default::default()
        };

        let cfg = compile_core_config(&store).expect("compile");
        let outs = cfg["outbounds"].as_array().unwrap();
        assert!(
            outs.iter().any(|o| o["tag"] == "bal-Sec-bal_ut"),
            "nested urltest must be compiled"
        );
        let prio = outs
            .iter()
            .find(|o| o["tag"] == "bal-Sec-bal_prio")
            .expect("priority balancer");
        assert_eq!(
            prio["balancer"]["tiers"],
            json!([["direct"], ["bal-Sec-bal_ut"]])
        );
        let sel = outs
            .iter()
            .find(|o| o["tag"] == "sel-Sec")
            .expect("sel-Sec");
        assert!(
            !sel["outbounds"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m == "bal-Sec-bal_ut"),
            "nested urltest should not be added as top-level selector entry"
        );
    }

    #[test]
    fn test_desync_preresolve_omits_forced_dns_remote_with_custom_hosts_and_default_mode_rule() {
        let mut store = RouterStoreData::default();
        store.settings.fakeip_enabled = true;
        store.sections.push(RoutingSection {
            id: "ds_ig".to_string(),
            enabled: true,
            action: "desync".to_string(),
            connection_type: "desync".to_string(),
            user_domains: vec!["instagram.com".to_string()],
            ..Default::default()
        });

        let cfg_no_hosts = compile_core_config_with_wan6(&store, false).expect("compile no hosts");
        assert_eq!(
            cfg_no_hosts["experimental"]["clash_api"]["default_mode"],
            json!("rule")
        );
        let r_no_hosts = cfg_no_hosts["route"]["rules"].as_array().unwrap();
        assert!(
            r_no_hosts.iter().any(|r| {
                r["action"] == "resolve"
                    && r["server"] == "dns-remote"
                    && r["domain_suffix"] == json!(["instagram.com"])
            }),
            "without custom hosts, desync pre-resolve should use dns-remote"
        );

        store.settings.hosts_enabled = true;
        store.settings.static_hosts = vec!["157.240.205.174 instagram.com".to_string()];
        let cfg_hosts = compile_core_config_with_wan6(&store, false).expect("compile hosts");
        let r_hosts = cfg_hosts["route"]["rules"].as_array().unwrap();
        let res_rule = r_hosts
            .iter()
            .find(|r| r["action"] == "resolve" && r["domain_suffix"] == json!(["instagram.com"]))
            .expect("expected resolve rule for instagram.com");
        assert!(
            res_rule.get("server").is_none(),
            "with custom static hosts, resolve must omit forced dns-remote: {res_rule}"
        );
    }

    #[test]
    fn wrap_rule_with_inverted_subrules_deduplicates_repeated_exclusions() {
        let excl = json!({
            "domain_suffix": ["deepseek.com"],
            "invert": true
        });
        let logical_rule = json!({
            "type": "logical",
            "mode": "and",
            "rules": [
                { "rule_set": ["trs-ai_all"] },
                excl.clone()
            ],
            "action": "route",
            "outbound": "proxy"
        });
        let wrapped_logical =
            wrap_rule_with_inverted_subrules(logical_rule, &[excl.clone(), excl.clone()], &[]);
        let rules_arr = wrapped_logical["rules"].as_array().expect("rules array");
        assert_eq!(rules_arr.iter().filter(|r| **r == excl).count(), 1);

        let plain_rule = json!({
            "rule_set": ["trs-ai_all"],
            "action": "route",
            "outbound": "proxy"
        });
        let wrapped_plain =
            wrap_rule_with_inverted_subrules(plain_rule, &[excl.clone(), excl.clone()], &[]);
        let plain_arr = wrapped_plain["rules"].as_array().expect("rules array");
        assert_eq!(plain_arr.iter().filter(|r| **r == excl).count(), 1);
    }

    #[test]
    fn reachability_pruning_drops_unreferenced_sources_and_filtered_out_nodes() {
        let mut store = RouterStoreData::default();
        store.outbound_sources = vec![
            crate::store::OutboundSource {
                id: "active_sub".to_string(),
                enabled: true,
                source_type: "proxy_links".to_string(),
                proxy_links: vec![
                    "vless://11111111-1111-4111-8111-111111111111@198.51.100.1:443#DE-Keep"
                        .to_string(),
                    "vless://22222222-2222-4222-8222-222222222222@198.51.100.2:443#US-Drop"
                        .to_string(),
                ],
                cached_nodes: vec![
                    make_test_vless_node(
                        "DE-Keep",
                        "198.51.100.1",
                        443,
                        "11111111-1111-4111-8111-111111111111",
                    ),
                    make_test_vless_node(
                        "US-Drop",
                        "198.51.100.2",
                        443,
                        "22222222-2222-4222-8222-222222222222",
                    ),
                ],
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "orphan_sub".to_string(),
                enabled: true,
                source_type: "proxy_links".to_string(),
                proxy_links: vec![
                    "vless://33333333-3333-4333-8333-333333333333@198.51.100.3:443#Orphan-Node"
                        .to_string(),
                ],
                cached_nodes: vec![make_test_vless_node(
                    "Orphan-Node",
                    "198.51.100.3",
                    443,
                    "33333333-3333-4333-8333-333333333333",
                )],
                ..Default::default()
            },
        ];
        store.sections = vec![crate::store::RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            action: "connection".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["active_sub".to_string()],
            section_filter_mode: "include".to_string(),
            section_include_regex: vec!["^DE-".to_string()],
            user_domains: vec!["example.com".to_string()],
            ..Default::default()
        }];

        let cfg = compile_core_config(&store).expect("compile core config with pruning");
        let tags: Vec<&str> = cfg["outbounds"]
            .as_array()
            .expect("outbounds array")
            .iter()
            .filter_map(|o| o.get("tag").and_then(Value::as_str))
            .collect();
        let ep_tags: Vec<&str> = cfg["endpoints"]
            .as_array()
            .expect("endpoints array")
            .iter()
            .filter_map(|e| e.get("tag").and_then(Value::as_str))
            .collect();

        assert!(
            tags.contains(&"DE-Keep"),
            "active referenced node must remain: {tags:?}"
        );
        assert!(
            !tags.contains(&"US-Drop"),
            "filtered-out node must be pruned: {tags:?}"
        );
        assert!(
            !tags.contains(&"Orphan-Node") && !ep_tags.contains(&"Orphan-Node"),
            "unreferenced source outbound must be pruned: {tags:?} / {ep_tags:?}"
        );
    }

    #[test]
    fn test_normalize_singbox_json_outbounds_sanitizes_unsafe_fp_and_bad_ech() {
        let items = vec![
            json!({
                "type": "vless",
                "tag": "node-bad-tls",
                "server": "203.0.113.10",
                "server_port": 443,
                "uuid": "11111111-1111-1111-1111-111111111111",
                "tls": {
                    "enabled": true,
                    "server_name": "example.com",
                    "utls": { "enabled": true, "fingerprint": "unsafe" },
                    "ech": {
                        "enabled": true,
                        "config": "cloudflare-ech.com+https://8.8.4.4/dns-query"
                    }
                }
            }),
            json!({
                "type": "vless",
                "tag": "node-good-ech",
                "server": "203.0.113.11",
                "server_port": 443,
                "uuid": "11111111-1111-1111-1111-111111111111",
                "tls": {
                    "enabled": true,
                    "server_name": "example.com",
                    "utls": { "enabled": true, "fingerprint": "firefox" },
                    "ech": {
                        "enabled": true,
                        "config": "domain+https://8.8.4.4/dns-query"
                    }
                }
            }),
            json!({
                "type": "vless",
                "tag": "node-auto-ech",
                "server": "203.0.113.12",
                "server_port": 443,
                "uuid": "11111111-1111-1111-1111-111111111111",
                "tls": {
                    "enabled": true,
                    "server_name": "example.com",
                    "ech": { "enabled": true }
                }
            }),
        ];

        let parsed = normalize_singbox_json_outbounds(&items);
        assert_eq!(parsed.len(), 3);

        let bad = &parsed[0].outbound_json;
        assert_eq!(bad["tls"]["utls"]["fingerprint"], "chrome");
        assert!(
            bad["tls"].get("ech").is_none(),
            "invalid ECH URI scheme must be stripped: {bad}"
        );

        let good = &parsed[1].outbound_json;
        assert_eq!(good["tls"]["utls"]["fingerprint"], "firefox");
        assert_eq!(
            good["tls"]["ech"]["config"],
            "domain+https://8.8.4.4/dns-query"
        );

        let auto_ech = &parsed[2].outbound_json;
        assert_eq!(auto_ech["tls"]["ech"]["enabled"], true);
    }

    #[test]
    fn test_balancer_empty_country_filter_does_not_fallback_to_all_countries() {
        let mut store = RouterStoreData::empty_base();
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_de_us".to_string(),
            enabled: true,
            source_type: "urls".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@203.0.113.50:443#%F0%9F%87%A9%F0%9F%87%AA%20DE-1".to_string(),
                "vless://11111111-1111-1111-1111-111111111111@203.0.113.51:443#%F0%9F%87%BA%F0%9F%87%B8%20US-1".to_string(),
            ],
            cached_nodes: vec![
                make_test_vless_node("🇩🇪 DE-1", "203.0.113.50", 443, "11111111-1111-1111-1111-111111111111"),
                make_test_vless_node("🇺🇸 US-1", "203.0.113.51", 443, "11111111-1111-1111-1111-111111111111"),
            ],
            ..Default::default()
        });
        store.balancers.push(crate::store::BalancerConfig {
            id: "bal_jp".to_string(),
            enabled: true,
            name: "JP Only".to_string(),
            balancer_type: "priority".to_string(),
            filter_mode: "mixed".to_string(),
            include_country_flags: vec!["JP".to_string()],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_jp".to_string(),
            enabled: true,
            label: "JP Section".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_de_us".to_string()],
            balancer_refs: vec!["bal_jp".to_string()],
            user_domains: vec!["example.jp".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile core config");
        let bal = cfg["outbounds"]
            .as_array()
            .expect("outbounds")
            .iter()
            .find(|o| o.get("tag").and_then(Value::as_str) == Some("bal-sec_jp-bal_jp"))
            .expect("balancer outbound");
        let outs: Vec<&str> = bal["outbounds"]
            .as_array()
            .expect("balancer outbounds")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(
            !outs
                .iter()
                .any(|t| t.contains("DE-1") || t.contains("US-1")),
            "empty JP filter must not leak DE/US nodes: {outs:?}"
        );
        assert_eq!(outs, vec!["block"]);
    }

    #[test]
    fn test_issue_907_selective_fakeip_block_and_bypass_client_rules_emit_source_dns_in() {
        let mut store = RouterStoreData::empty_base();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.selective_tproxy = true;
        store.settings.fakeip_enabled = true;
        store.settings.dns_intercept_all = false;
        store.settings.dns_intercept_all_mode = "auto".to_string();
        store.conditions.push(crate::store::TrafficCondition {
            id: "cond_ps5".to_string(),
            enabled: true,
            client_ips: vec!["192.168.1.200/32".to_string()],
            user_domains: vec!["ps5.update.playstation.net".to_string()],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_block_ps5".to_string(),
            enabled: true,
            action: "block".to_string(),
            connection_type: "block".to_string(),
            condition_refs: vec!["cond_ps5".to_string()],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile core config for block client");
        let inbounds = cfg["inbounds"].as_array().expect("inbounds");
        assert!(
            inbounds
                .iter()
                .any(|i| i["tag"] == "source-dns-in" && i["listen_port"] == 1603),
            "selective FakeIP block section with client_ips must emit source-dns-in: {inbounds:?}"
        );
        let route_rules = cfg["route"]["rules"].as_array().expect("route rules");
        assert!(
            route_rules.iter().any(|r| {
                r["action"] == "hijack-dns"
                    && r["inbound"]
                        .as_array()
                        .is_some_and(|arr| arr.iter().any(|v| v == "source-dns-in"))
            }),
            "hijack-dns must include source-dns-in: {route_rules:?}"
        );
        let dns_rules = cfg["dns"]["rules"].as_array().expect("dns rules");
        assert!(
            dns_rules.iter().any(|r| {
                r["server"] == "dns-fakeip"
                    && r["source_ip_cidr"]
                        .as_array()
                        .is_some_and(|arr| arr.iter().any(|v| v == "192.168.1.200/32"))
            }),
            "selective FakeIP DNS rule must preserve client source_ip_cidr: {dns_rules:?}"
        );

        // Client-scoped bypass section under FakeIP must also emit source-dns-in so BypassRealIp matches.
        let mut bypass_store = RouterStoreData::empty_base();
        bypass_store.settings.proxy_mode = "tproxy".to_string();
        bypass_store.settings.selective_tproxy = false;
        bypass_store.settings.fakeip_enabled = true;
        bypass_store.sections.push(RoutingSection {
            id: "sec_bypass_client".to_string(),
            enabled: true,
            action: "bypass".to_string(),
            connection_type: "direct".to_string(),
            source_ip_cidr: vec!["192.168.1.88/32".to_string()],
            ..Default::default()
        });
        let bypass_cfg =
            compile_core_config(&bypass_store).expect("compile core config for bypass");
        assert!(
            bypass_cfg["inbounds"]
                .as_array()
                .expect("inbounds")
                .iter()
                .any(|i| i["tag"] == "source-dns-in"),
            "client-scoped bypass section under FakeIP must emit source-dns-in"
        );

        // Domain-only block section without client scope must not emit source-dns-in.
        let mut adblock_store = RouterStoreData::empty_base();
        adblock_store.settings.proxy_mode = "tproxy".to_string();
        adblock_store.settings.selective_tproxy = true;
        adblock_store.settings.fakeip_enabled = true;
        adblock_store.sections.push(RoutingSection {
            id: "sec_adblock".to_string(),
            enabled: true,
            action: "block".to_string(),
            connection_type: "block".to_string(),
            user_domains: vec!["ads.example.com".to_string()],
            ..Default::default()
        });
        let adblock_cfg =
            compile_core_config(&adblock_store).expect("compile core config for adblock");
        assert!(
            !adblock_cfg["inbounds"]
                .as_array()
                .expect("inbounds")
                .iter()
                .any(|i| i["tag"] == "source-dns-in"),
            "domain-only block section must not emit source-dns-in"
        );
    }

    #[test]
    fn test_xray_vless_encryption_and_prefixed_urltest_balancer_tiers() {
        let raw_outbounds = vec![
            serde_json::json!({
                "type": "urltest",
                "tag": "🇪🇺 Евро / резерв",
                "remark": "🇪🇺 Евро / резерв",
                "outbounds": ["sub-primary", "sub-res-1", "sub-res-2"],
                "balancer": {
                    "strategy": "priority",
                    "tiers": [["sub-primary"], ["sub-res-1", "sub-res-2"]]
                }
            }),
            serde_json::json!({
                "type": "vless",
                "tag": "sub-primary",
                "__tachyon_hidden": true,
                "server": "eu1.example.com",
                "server_port": 443,
                "uuid": "8d7cf9f4-434e-00d9-942a-ac4f381920ec"
            }),
            serde_json::json!({
                "type": "vless",
                "tag": "sub-res-1",
                "__tachyon_hidden": true,
                "server": "eu2.example.com",
                "server_port": 443,
                "uuid": "8d7cf9f4-434e-00d9-942a-ac4f381920ec"
            }),
            serde_json::json!({
                "type": "vless",
                "tag": "sub-res-2",
                "__tachyon_hidden": true,
                "server": "eu3.example.com",
                "server_port": 443,
                "uuid": "8d7cf9f4-434e-00d9-942a-ac4f381920ec"
            }),
        ];
        let src = OutboundSource {
            id: "src_tn".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            include_urltest_groups: true,
            hide_urltest_group_outbounds: true,
            prefix_nodes: true,
            node_prefix: "TN".to_string(),
            cached_nodes: normalize_singbox_json_outbounds(&raw_outbounds),
            ..Default::default()
        };
        let built = build_filtered_source_nodes(&src);
        let visible_tags: Vec<&str> = built
            .iter()
            .filter(|(_, _, vis)| *vis)
            .map(|(t, _, _)| t.as_str())
            .collect();
        assert_eq!(visible_tags, vec!["TN 🇪🇺 Евро / резерв"]);

        let (_, group_val, _) = built
            .iter()
            .find(|(t, _, _)| t == "TN 🇪🇺 Евро / резерв")
            .expect("prefixed urltest group");
        assert_eq!(
            group_val["outbounds"],
            serde_json::json!(["TN sub-primary", "TN sub-res-1", "TN sub-res-2"])
        );
        assert_eq!(
            group_val["balancer"]["tiers"],
            serde_json::json!([["TN sub-primary"], ["TN sub-res-1", "TN sub-res-2"]])
        );
    }

    #[test]
    fn test_hosts_enabled_false_suppresses_global_hosts_only() {
        let mut store = RouterStoreData::default();
        store.settings.hosts_enabled = false;
        store.settings.fakeip_enabled = true;
        store.settings.static_hosts = vec!["192.168.1.99 disabled-global.lan".into()];
        store.settings.hosts_list_urls = vec!["https://global.invalid/ads.txt".into()];
        store.sections.push(RoutingSection {
            id: "sec_hosts".into(),
            enabled: true,
            action: "hosts".into(),
            connection_type: "hosts".into(),
            dns_hosts: "192.168.1.50 enabled-sec.lan".into(),
            ..Default::default()
        });

        #[cfg(feature = "adguard-hosts")]
        {
            assert!(crate::adguard_hosts::collect_active_hosts_list_urls(&store).is_empty());
            let inline = crate::adguard_hosts::collect_inline_rules(&store);
            assert!(!inline.static_hosts.contains_key("disabled-global.lan"));
            assert!(inline.static_hosts.contains_key("enabled-sec.lan"));
        }
        #[cfg(not(feature = "adguard-hosts"))]
        {
            let map = collect_inline_static_hosts_map(&store);
            assert!(!map.contains_key("disabled-global.lan"));
            assert!(map.contains_key("enabled-sec.lan"));
        }
    }

    #[test]
    fn test_and_with_disabled_condition_and_all_disabled_scoped_section_emit_no_rules() {
        let mut store = RouterStoreData::default();
        store.sections.clear();
        store.conditions = vec![
            TrafficCondition {
                id: "c_on".into(),
                enabled: true,
                domains: vec!["one.example".into()],
                ..Default::default()
            },
            TrafficCondition {
                id: "c_off".into(),
                enabled: false,
                domains: vec!["two.example".into()],
                ..Default::default()
            },
            TrafficCondition {
                id: "c_all".into(),
                enabled: true,
                condition_type: "all".into(),
                children: vec!["c_on".into(), "c_off".into()],
                ..Default::default()
            },
        ];
        store.sections.push(RoutingSection {
            id: "sec_and".into(),
            enabled: true,
            action: "block".into(),
            connection_type: "block".into(),
            condition_operator: "and".into(),
            condition_refs: vec!["c_on".into(), "c_off".into()],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_scoped_disabled".into(),
            enabled: true,
            action: "block".into(),
            connection_type: "block".into(),
            source_ip_cidr: vec!["192.168.1.50/32".into()],
            condition_refs: vec!["c_off".into()],
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "sec_composite".into(),
            enabled: true,
            action: "block".into(),
            connection_type: "block".into(),
            condition_refs: vec!["c_all".into()],
            ..Default::default()
        });

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let rules = cfg["route"]["rules"].as_array().unwrap();
        assert!(
            !rules.iter().any(|r| {
                r["outbound"] == "block"
                    && (r.to_string().contains("one.example")
                        || r.to_string().contains("192.168.1.50"))
            }),
            "disabled AND branch or all-disabled scoped section must not emit rules: {rules:?}"
        );
    }

    #[test]
    fn test_bool_expr_not_or_with_disabled_and_branch_keeps_other_branch() {
        let mut store = RouterStoreData::default();
        store.sections.clear();
        store.conditions = vec![
            TrafficCondition {
                id: "A".into(),
                enabled: false,
                domains: vec!["a.example".into()],
                ..Default::default()
            },
            TrafficCondition {
                id: "B".into(),
                enabled: true,
                domains: vec!["b.example".into()],
                ..Default::default()
            },
            TrafficCondition {
                id: "C".into(),
                enabled: true,
                domains: vec!["c.example".into()],
                ..Default::default()
            },
        ];
        store.sections.push(RoutingSection {
            id: "sec_expr".into(),
            enabled: true,
            action: "block".into(),
            connection_type: "block".into(),
            condition_refs: vec!["A".into(), "B".into(), "C".into()],
            condition_expression: "NOT ((A AND B) OR C)".into(),
            ..Default::default()
        });
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let rules = cfg["route"]["rules"].as_array().unwrap();
        let expr_rule = rules
            .iter()
            .find(|r| r["outbound"] == "block" && r["invert"] == true)
            .expect("expected inverted rule for NOT (C)");
        let s = expr_rule.to_string();
        assert!(s.contains("c.example"), "must keep C: {s}");
        assert!(
            !s.contains("a.example") && !s.contains("b.example"),
            "must drop disabled (A AND B): {s}"
        );
    }

    #[test]
    fn test_disabled_dns_detour_section_omits_invalid_detour() {
        let mut store = RouterStoreData::default();
        store.sections.clear();
        store.sections.push(RoutingSection {
            id: "off_vpn".into(),
            enabled: false,
            action: "proxy".into(),
            connection_type: "proxy".into(),
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "dns_sec".into(),
            enabled: true,
            action: "dns".into(),
            connection_type: "dns".into(),
            dns_servers: vec!["https://1.1.1.1/dns-query".into()],
            dns_detour_enabled: true,
            dns_detour_section: "off_vpn".into(),
            domains: vec!["dns-test.example".into()],
            ..Default::default()
        });
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let srv = cfg["dns"]["servers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["tag"] == "dns-sec-dns_sec")
            .expect("custom dns server emitted");
        assert!(
            srv.get("detour").is_none(),
            "disabled dns_detour_section must not emit broken detour: {srv}"
        );
    }

    #[cfg(feature = "parental")]
    #[test]
    fn test_schedule_ignores_disabled_parental_profile() {
        let mut store = RouterStoreData::default();
        store.sections.clear();
        store.profiles.push(crate::store::ParentalProfile {
            id: "p_off".into(),
            enabled: false,
            device_ips: vec!["192.168.1.77".into()],
            ..Default::default()
        });
        store.schedules.push(crate::store::ScheduleRule {
            id: "sch1".into(),
            enabled: true,
            days: vec!["mon".into()],
            start_time: "08:00".into(),
            end_time: "22:00".into(),
            profile_refs: vec!["p_off".into()],
            blocked_domains: vec!["game.example".into()],
            action: "block".into(),
            ..Default::default()
        });
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let rules = cfg["route"]["rules"].as_array().unwrap();
        assert!(
            !rules.iter().any(|r| r.to_string().contains("192.168.1.77")),
            "schedule must ignore disabled parental profile: {rules:?}"
        );
    }

    #[test]
    fn test_disabled_child_source_excluded_from_merged_subscription() {
        let mut store = RouterStoreData::default();
        store.outbound_sources = vec![
            OutboundSource {
                id: "parent".into(),
                enabled: true,
                source_type: "subscription".into(),
                merged_subscription_ids: vec!["child_on".into(), "child_off".into()],
                ..Default::default()
            },
            OutboundSource {
                id: "child_on".into(),
                enabled: true,
                source_type: "subscription".into(),
                cached_nodes: vec![crate::store::ParsedProxyNode {
                    tag: "node-on".into(),
                    protocol: "vless".into(),
                    server: "1.1.1.1".into(),
                    server_port: 443,
                    raw_uri: "vless://11111111-1111-1111-1111-111111111111@1.1.1.1:443#node-on"
                        .into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
            OutboundSource {
                id: "child_off".into(),
                enabled: false,
                source_type: "subscription".into(),
                cached_nodes: vec![crate::store::ParsedProxyNode {
                    tag: "node-off".into(),
                    protocol: "vless".into(),
                    server: "2.2.2.2".into(),
                    server_port: 443,
                    raw_uri: "vless://22222222-2222-2222-2222-222222222222@2.2.2.2:443#node-off"
                        .into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
        ];
        let built = build_all_source_outbounds(&store);
        let tags: Vec<&str> = built["parent"].iter().map(|(t, _, _)| t.as_str()).collect();
        assert!(tags.iter().any(|t| t.contains("node-on")), "{tags:?}");
        assert!(!tags.iter().any(|t| t.contains("node-off")), "{tags:?}");
    }

    #[test]
    fn test_ruleset_update_interval_respects_settings() {
        let mut store = RouterStoreData::default();
        store.settings.update_interval = "12h".into();
        store.settings.list_update_enabled = true;
        store.conditions.push(TrafficCondition {
            id: "c_rs".into(),
            enabled: true,
            rule_set: vec!["https://example.invalid/custom.trs".into()],
            ..Default::default()
        });
        store.sections = vec![RoutingSection {
            id: "s_rs".into(),
            enabled: true,
            action: "proxy".into(),
            connection_type: "proxy".into(),
            condition_refs: vec!["c_rs".into()],
            ..Default::default()
        }];
        let cfg_on = compile_core_config_with_wan6(&store, false).expect("compile on");
        let rs_on = cfg_on["route"]["rule_set"]
            .as_array()
            .unwrap()
            .iter()
            .find(|rs| rs["type"] == "remote")
            .expect("remote ruleset");
        assert_eq!(rs_on["update_interval"], "12h");

        store.settings.list_update_enabled = false;
        let cfg_off = compile_core_config_with_wan6(&store, false).expect("compile off");
        let rs_off = cfg_off["route"]["rule_set"]
            .as_array()
            .unwrap()
            .iter()
            .find(|rs| rs["type"] == "remote")
            .expect("remote ruleset");
        assert!(rs_off.get("update_interval").is_none());
    }

    #[test]
    fn test_scoped_ip_resolve_rule_sets_route_only_true() {
        let mut store = RouterStoreData::default();
        store.conditions.push(TrafficCondition {
            id: "c_ip".into(),
            enabled: true,
            user_subnets: vec!["162.159.128.0/20".into()],
            ..Default::default()
        });
        store.sections = vec![RoutingSection {
            id: "Discord".into(),
            enabled: true,
            action: "desync".into(),
            connection_type: "desync".into(),
            condition_refs: vec!["c_ip".into()],
            ..Default::default()
        }];
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let resolve_rules: Vec<&serde_json::Value> = cfg["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r.get("action").and_then(|v| v.as_str()) == Some("resolve"))
            .collect();
        assert!(
            !resolve_rules.is_empty(),
            "expected resolve pre-rule for CIDR section"
        );
        for rule in resolve_rules {
            assert_eq!(
                rule.get("route_only").and_then(|v| v.as_bool()),
                Some(true),
                "resolve pre-rule must preserve Target::Domain via route_only: {rule}"
            );
        }
    }

    #[test]
    fn test_manual_selector_interrupts_existing_connections() {
        let mut store = RouterStoreData::default();
        store.outbound_sources = vec![OutboundSource {
            id: "sub1".into(),
            enabled: true,
            source_type: "subscription".into(),
            cached_nodes: vec![
                crate::store::ParsedProxyNode {
                    tag: "de-1".into(),
                    protocol: "vless".into(),
                    server: "1.1.1.1".into(),
                    server_port: 443,
                    raw_uri: "vless://11111111-1111-1111-1111-111111111111@1.1.1.1:443#de-1".into(),
                    ..Default::default()
                },
                crate::store::ParsedProxyNode {
                    tag: "nl-1".into(),
                    protocol: "vless".into(),
                    server: "2.2.2.2".into(),
                    server_port: 443,
                    raw_uri: "vless://22222222-2222-2222-2222-222222222222@2.2.2.2:443#nl-1".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }];
        store.sections = vec![RoutingSection {
            id: "Main".into(),
            enabled: true,
            action: "proxy".into(),
            connection_type: "proxy".into(),
            outbound_source_refs: vec!["sub1".into()],
            domains: vec!["twitch.tv".into()],
            ..Default::default()
        }];
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let sel = cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o.get("tag").and_then(|v| v.as_str()) == Some("sel-Main"))
            .expect("sel-Main selector");
        assert_eq!(sel["type"], "selector");
        assert_eq!(sel["interrupt_exist_connections"], true);
    }

    #[test]
    fn test_dns_rules_dedup_mirrored_condition_refs() {
        let mut store = RouterStoreData::default();
        store.conditions.push(TrafficCondition {
            id: "c_tw".into(),
            enabled: true,
            domains: vec!["twitch.tv".into()],
            ..Default::default()
        });
        store.sections = vec![RoutingSection {
            id: "Main".into(),
            enabled: true,
            action: "proxy".into(),
            connection_type: "proxy".into(),
            condition_refs: vec!["c_tw".into()],
            domains: vec!["twitch.tv".into()],
            routed_dns_servers: vec!["https://1.1.1.1/dns-query".into()],
            ..Default::default()
        }];
        let cfg = compile_core_config_with_wan6(&store, false).expect("compile");
        let matching: Vec<&serde_json::Value> = cfg["dns"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| {
                r.get("domain_suffix")
                    .and_then(|v| v.as_array())
                    .map(|arr| arr.iter().any(|d| d.as_str() == Some("twitch.tv")))
                    .unwrap_or(false)
            })
            .collect();
        assert_eq!(
            matching.len(),
            1,
            "expected deduplicated DNS rule for mirrored condition_refs, got: {matching:?}"
        );
    }

    #[cfg(feature = "adguard-hosts")]
    #[test]
    fn test_doh_anti_bypass_domain_helper() {
        assert!(is_doh_anti_bypass_domain("dns.google.com"));
        assert!(is_doh_anti_bypass_domain("DNS.GOOGLE"));
        assert!(is_doh_anti_bypass_domain("doh.dns.google.com."));
        assert!(!is_doh_anti_bypass_domain("youtube.com"));
    }

    #[test]
    fn test_cdn_ip_ranges_update_subnets_and_telegram_defaults() {
        assert!(community_service_has_subnet_list("bunny"));
        assert!(community_service_has_subnet_list("cdn77"));
        assert!(community_service_has_subnet_list("cdn_all"));
        assert!(community_subnet_url("bunny").is_some());
        assert!(community_subnet_url("cdn77").is_some());
        assert!(community_subnet_url("cdn_all").is_some());
        assert!(DEFAULT_TELEGRAM_SUBNETS.contains(&"109.239.140.0/24"));
        assert!(!DEFAULT_TELEGRAM_SUBNETS.contains(&"5.28.192.0/18"));
        assert!(is_known_ip_only_community_ruleset_tag("trs-bunny"));
        assert!(is_known_ip_only_community_ruleset_tag("trs-cdn77"));
        assert!(!is_known_ip_only_community_ruleset_tag("trs-cdn_all"));
    }

    #[test]
    fn test_balancer_exclude_nested_balancers_filters_groups_and_unwraps_hidden_leaves() {
        let sub_json = json!([
            {
                "type": "vless",
                "tag": "leaf_de",
                "server": "1.2.3.4",
                "server_port": 443,
                "uuid": "00000000-0000-0000-0000-000000000001"
            },
            {
                "type": "vless",
                "tag": "leaf_nl",
                "server": "5.6.7.8",
                "server_port": 443,
                "uuid": "00000000-0000-0000-0000-000000000002"
            },
            {
                "type": "urltest",
                "tag": "sub_auto",
                "outbounds": ["leaf_de", "leaf_nl"]
            }
        ]);
        let nodes = vec![
            crate::store::ParsedProxyNode {
                tag: "leaf_de".to_string(),
                protocol: "vless".to_string(),
                raw_uri: format!("json:{}", sub_json[0]),
                outbound_json: sub_json[0].clone(),
                ..Default::default()
            },
            crate::store::ParsedProxyNode {
                tag: "leaf_nl".to_string(),
                protocol: "vless".to_string(),
                raw_uri: format!("json:{}", sub_json[1]),
                outbound_json: sub_json[1].clone(),
                ..Default::default()
            },
            crate::store::ParsedProxyNode {
                tag: "sub_auto".to_string(),
                protocol: "urltest".to_string(),
                raw_uri: format!("json:{}", sub_json[2]),
                outbound_json: sub_json[2].clone(),
                ..Default::default()
            },
        ];

        let build_store = |exclude_nested: bool| {
            let mut store = RouterStoreData::default();
            store.outbound_sources.push(crate::store::OutboundSource {
                id: "src_sub".to_string(),
                enabled: true,
                source_type: "subscription".to_string(),
                include_urltest_groups: true,
                hide_urltest_group_outbounds: false,
                cached_nodes: nodes.clone(),
                ..Default::default()
            });
            store.balancers.push(crate::store::BalancerConfig {
                id: "bal_main".to_string(),
                enabled: true,
                name: "Main".to_string(),
                balancer_type: "urltest".to_string(),
                mode: "stability".to_string(),
                exclude_nested_balancers: exclude_nested,
                ..Default::default()
            });
            store.sections.push(RoutingSection {
                id: "Main".to_string(),
                enabled: true,
                label: "Main".to_string(),
                action: "proxy".to_string(),
                connection_type: "vless".to_string(),
                outbound_source_refs: vec!["src_sub".to_string()],
                balancer_refs: vec!["bal_main".to_string()],
                user_domains: vec!["example.com".to_string()],
                ..Default::default()
            });
            store
        };

        let cfg_with = compile_core_config(&build_store(false)).expect("compile with nested");
        let bal_with = cfg_with["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "bal-Main-bal_main")
            .unwrap()["outbounds"]
            .as_array()
            .unwrap();
        assert!(bal_with.iter().any(|t| t == "sub_auto"), "{bal_with:?}");

        let cfg_without = compile_core_config(&build_store(true)).expect("compile without nested");
        let bal_without = cfg_without["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "bal-Main-bal_main")
            .unwrap()["outbounds"]
            .as_array()
            .unwrap();
        assert!(
            !bal_without.iter().any(|t| t == "sub_auto"),
            "{bal_without:?}"
        );
        assert!(
            bal_without.iter().any(|t| t == "leaf_de"),
            "{bal_without:?}"
        );
        assert!(
            bal_without.iter().any(|t| t == "leaf_nl"),
            "{bal_without:?}"
        );

        let synthetic = vec![
            json!({ "tag": "grp_a", "type": "urltest", "outbounds": ["grp_b", "leaf_de"] }),
            json!({ "tag": "grp_b", "type": "selector", "outbounds": ["grp_a", "leaf_nl"] }),
            json!({ "tag": "leaf_de", "type": "vless" }),
            json!({ "tag": "leaf_nl", "type": "vless" }),
        ];
        assert_eq!(
            filter_out_nested_balancer_candidates(&["grp_a".to_string()], &synthetic),
            vec!["leaf_nl".to_string(), "leaf_de".to_string()]
        );
    }

    #[test]
    fn test_issue_921_selective_tproxy_block_precedes_lower_bypass_and_dns_section() {
        let make_block = |id: &str, domain: &str| RoutingSection {
            id: id.to_string(),
            enabled: true,
            label: "Block Ads".to_string(),
            action: "block".to_string(),
            connection_type: "block".to_string(),
            user_domains: vec![domain.to_string()],
            ..Default::default()
        };
        let make_bypass = |id: &str, domain: &str| RoutingSection {
            id: id.to_string(),
            enabled: true,
            label: "Bypass RU".to_string(),
            action: "bypass".to_string(),
            connection_type: "bypass".to_string(),
            user_domains: vec![domain.to_string()],
            ..Default::default()
        };
        let make_dns = |id: &str, domain: &str, servers: Vec<&str>| RoutingSection {
            id: id.to_string(),
            enabled: true,
            label: "Custom DNS".to_string(),
            action: "dns".to_string(),
            connection_type: "dns".to_string(),
            dns_type: "udp".to_string(),
            dns_servers: servers.into_iter().map(str::to_string).collect(),
            user_domains: vec![domain.to_string()],
            ..Default::default()
        };

        // 1. Exact #921 scenario: Selective TProxy + FakeIP, IPv4-only, dns_response_guard = true,
        //    order: Block -> Bypass -> DNS.
        let mut store = RouterStoreData::empty_base();
        store.settings.proxy_mode = "tproxy".to_string();
        store.settings.selective_tproxy = true;
        store.settings.fakeip_enabled = true;
        store.settings.ipv6_mode = "off".to_string();
        store.settings.dns_response_guard = true;
        store.sections = vec![
            make_block("sec_block", "an.yandex.ru"),
            make_bypass("sec_bypass", "yandex.ru"),
            make_dns("sec_dns", "yandex.ru", vec!["77.88.8.8"]),
        ];

        let cfg = compile_core_config_with_wan6(&store, false).expect("compile #921 exact");
        let dns_rules = cfg["dns"]["rules"].as_array().unwrap();
        let idx_global_aaaa = dns_rules
            .iter()
            .position(|r| {
                r["query_type"] == json!(["AAAA"])
                    && r["action"] == "predefined"
                    && r["rcode"] == "NOERROR"
            })
            .expect("global AAAA NOERROR guard");
        let idx_block_fakeip = dns_rules
            .iter()
            .position(|r| {
                r["server"] == "dns-fakeip" && r["domain_suffix"] == json!(["an.yandex.ru"])
            })
            .expect("Block rule must emit dns-fakeip");
        let idx_dns_custom = dns_rules
            .iter()
            .position(|r| {
                r["server"] == "dns-sec-sec_dns"
                    && matches!(r["action"].as_str(), Some("route" | "evaluate"))
                    && r["domain_suffix"] == json!(["yandex.ru"])
            })
            .expect("Custom DNS rule for yandex.ru");
        let idx_dns_respond = dns_rules
            .iter()
            .position(|r| {
                r["action"] == "respond"
                    && r["match_response"] == json!(true)
                    && r["domain_suffix"] == json!(["yandex.ru"])
            })
            .expect("match_response respond rule for guarded plain DNS");
        let idx_bypass_remote = dns_rules
            .iter()
            .position(|r| r["server"] == "dns-remote" && r["domain_suffix"] == json!(["yandex.ru"]))
            .expect("Bypass rule must emit dns-remote");

        assert!(
            idx_global_aaaa < idx_block_fakeip,
            "plain IPv4 custom DNS must not pull rules ahead of global AAAA guard"
        );
        assert!(
            idx_block_fakeip < idx_dns_custom,
            "Block ({idx_block_fakeip}) must precede lower Custom DNS ({idx_dns_custom})"
        );
        assert!(
            idx_block_fakeip < idx_dns_respond,
            "Block ({idx_block_fakeip}) must precede lower Custom DNS respond ({idx_dns_respond})"
        );
        assert!(
            idx_dns_custom < idx_bypass_remote,
            "Custom DNS ({idx_dns_custom}) must precede BypassRealIp ({idx_bypass_remote}) for non-blocked domains"
        );
        assert!(
            idx_block_fakeip < idx_bypass_remote,
            "Block ({idx_block_fakeip}) must precede BypassRealIp ({idx_bypass_remote})"
        );

        // 2a. Block -> DNS (without Bypass) under Selective TProxy.
        store.sections = vec![
            make_block("sec_block", "an.yandex.ru"),
            make_dns("sec_dns", "yandex.ru", vec!["77.88.8.8"]),
        ];
        let cfg_bd = compile_core_config_with_wan6(&store, false).expect("compile Block -> DNS");
        let rules_bd = cfg_bd["dns"]["rules"].as_array().unwrap();
        let idx_bd_block = rules_bd
            .iter()
            .position(|r| {
                r["server"] == "dns-fakeip" && r["domain_suffix"] == json!(["an.yandex.ru"])
            })
            .expect("Block dns-fakeip in Block -> DNS");
        let idx_bd_dns = rules_bd
            .iter()
            .position(|r| r["server"] == "dns-sec-sec_dns")
            .expect("Custom DNS in Block -> DNS");
        assert!(idx_bd_block < idx_bd_dns);

        // 2b. Block -> Bypass (without DNS) under Selective TProxy.
        store.sections = vec![
            make_block("sec_block", "an.yandex.ru"),
            make_bypass("sec_bypass", "yandex.ru"),
        ];
        let cfg_bb = compile_core_config_with_wan6(&store, false).expect("compile Block -> Bypass");
        let rules_bb = cfg_bb["dns"]["rules"].as_array().unwrap();
        let idx_bb_block = rules_bb
            .iter()
            .position(|r| {
                r["server"] == "dns-fakeip" && r["domain_suffix"] == json!(["an.yandex.ru"])
            })
            .expect("Block dns-fakeip in Block -> Bypass");
        let idx_bb_bypass = rules_bb
            .iter()
            .position(|r| r["server"] == "dns-remote" && r["domain_suffix"] == json!(["yandex.ru"]))
            .expect("Bypass dns-remote in Block -> Bypass");
        assert!(idx_bb_block < idx_bb_bypass);

        // 3. Non-selective TProxy + FakeIP with Block -> Bypass -> DNS.
        let mut store_full = store.clone();
        store_full.settings.selective_tproxy = false;
        store_full.sections = vec![
            make_block("sec_block", "an.yandex.ru"),
            make_bypass("sec_bypass", "yandex.ru"),
            make_dns("sec_dns", "yandex.ru", vec!["77.88.8.8"]),
        ];
        let cfg_full = compile_core_config_with_wan6(&store_full, false)
            .expect("compile non-selective Block -> Bypass -> DNS");
        let rules_full = cfg_full["dns"]["rules"].as_array().unwrap();
        let idx_f_block = rules_full
            .iter()
            .position(|r| {
                r["server"] == "dns-fakeip" && r["domain_suffix"] == json!(["an.yandex.ru"])
            })
            .expect("Block dns-fakeip in non-selective mode");
        let idx_f_dns = rules_full
            .iter()
            .position(|r| r["server"] == "dns-sec-sec_dns")
            .expect("Custom DNS in non-selective mode");
        let idx_f_bypass = rules_full
            .iter()
            .position(|r| r["server"] == "dns-remote" && r["domain_suffix"] == json!(["yandex.ru"]))
            .expect("Bypass dns-remote in non-selective mode");
        let idx_f_catchall = rules_full
            .iter()
            .position(|r| r["server"] == "dns-fakeip" && r.get("domain_suffix").is_none())
            .expect("final catch-all dns-fakeip");
        assert!(idx_f_block < idx_f_dns);
        assert!(idx_f_dns < idx_f_bypass);
        assert!(idx_f_bypass < idx_f_catchall);

        // 4. Reverse order Bypass -> DNS -> Proxy(match_all) under Selective TProxy.
        let mut store_rev = store.clone();
        store_rev.outbound_sources = vec![OutboundSource {
            id: "src_p".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-4111-8111-111111111111@vpn.example.org:443?security=tls#VPN"
                    .to_string(),
            ],
            cached_nodes: vec![make_test_vless_node(
                "VPN",
                "vpn.example.org",
                443,
                "11111111-1111-4111-8111-111111111111",
            )],
            ..Default::default()
        }];
        store_rev.sections = vec![
            make_bypass("sec_bypass", "yandex.ru"),
            make_dns("sec_dns", "yandex.ru", vec!["77.88.8.8"]),
            RoutingSection {
                id: "sec_proxy_all".to_string(),
                enabled: true,
                label: "Proxy All".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_p".to_string()],
                match_all: true,
                ..Default::default()
            },
        ];
        let cfg_rev =
            compile_core_config_with_wan6(&store_rev, false).expect("compile reverse order");
        let rules_rev = cfg_rev["dns"]["rules"].as_array().unwrap();
        let idx_r_dns = rules_rev
            .iter()
            .position(|r| r["server"] == "dns-sec-sec_dns")
            .expect("Custom DNS in reverse order");
        let idx_r_bypass = rules_rev
            .iter()
            .position(|r| r["server"] == "dns-remote" && r["domain_suffix"] == json!(["yandex.ru"]))
            .expect("Bypass dns-remote in reverse order");
        let idx_r_proxy = rules_rev
            .iter()
            .position(|r| r["server"] == "dns-fakeip" && r.get("domain_suffix").is_none())
            .expect("Proxy match_all dns-fakeip in reverse order");
        assert!(idx_r_dns < idx_r_bypass);
        assert!(idx_r_bypass < idx_r_proxy);
        assert_eq!(rules_rev[idx_r_proxy]["query_type"], json!(["A"]));

        // 5. IPv6 overlay: Block (ads.ygg) -> DNS (alfis_dns: .ygg) with ipv6_mode = "disabled".
        let mut store_v6 = RouterStoreData::empty_base();
        store_v6.settings.proxy_mode = "tproxy".to_string();
        store_v6.settings.selective_tproxy = true;
        store_v6.settings.fakeip_enabled = true;
        store_v6.settings.ipv6_mode = "disabled".to_string();
        store_v6.settings.dns_response_guard = true;
        store_v6.sections = vec![
            make_block("sec_block_ygg", "ads.ygg"),
            RoutingSection {
                id: "alfis_dns".to_string(),
                enabled: true,
                label: "AlfisDNS".to_string(),
                action: "dns".to_string(),
                connection_type: "dns".to_string(),
                dns_type: "udp".to_string(),
                dns_servers: vec!["udp://[308:84:68:55::]:53".to_string()],
                domains: vec![".ygg".to_string()],
                ..Default::default()
            },
        ];
        let cfg_v6 = compile_core_config_with_wan6(&store_v6, false).expect("compile ipv6 overlay");
        let dns_servers_v6 = cfg_v6["dns"]["servers"].as_array().unwrap();
        let alfis_server_count = dns_servers_v6
            .iter()
            .filter(|s| s["tag"] == "dns-sec-alfis_dns")
            .count();
        assert_eq!(
            alfis_server_count, 1,
            "dns-sec-alfis_dns must be registered exactly once: {dns_servers_v6:?}"
        );
        let rules_v6 = cfg_v6["dns"]["rules"].as_array().unwrap();
        let idx_v6_block_aaaa = rules_v6
            .iter()
            .position(|r| {
                r["action"] == "predefined"
                    && r["rcode"] == "NOERROR"
                    && r["query_type"] == json!(["AAAA"])
                    && r["domain_suffix"] == json!(["ads.ygg"])
            })
            .expect("Block AAAA guard before IPv6 overlay DNS");
        let idx_v6_alfis_aaaa = rules_v6
            .iter()
            .position(|r| {
                r["server"] == "dns-sec-alfis_dns"
                    && r["query_type"] == json!(["AAAA"])
                    && r["domain_suffix"] == json!([".ygg"])
            })
            .expect("AlfisDNS AAAA overlay rule");
        let idx_v6_global_aaaa = rules_v6
            .iter()
            .position(|r| {
                r["action"] == "predefined"
                    && r["rcode"] == "NOERROR"
                    && r["query_type"] == json!(["AAAA"])
                    && r.get("domain_suffix").is_none()
            })
            .expect("global AAAA NOERROR guard");
        let idx_v6_block_a = rules_v6
            .iter()
            .position(|r| r["server"] == "dns-fakeip" && r["domain_suffix"] == json!(["ads.ygg"]))
            .expect("Block dns-fakeip rule for A queries");
        let idx_v6_alfis_full = rules_v6
            .iter()
            .position(|r| {
                r["server"] == "dns-sec-alfis_dns"
                    && r.get("query_type").is_none()
                    && r["domain_suffix"] == json!([".ygg"])
            })
            .expect("AlfisDNS full rule for A queries");
        assert!(idx_v6_block_aaaa < idx_v6_alfis_aaaa);
        assert!(idx_v6_alfis_aaaa < idx_v6_global_aaaa);
        assert!(idx_v6_global_aaaa < idx_v6_block_a);
        assert!(idx_v6_block_a < idx_v6_alfis_full);
    }
}

mod large_remote_list_tests {
    use std::time::Instant;

    fn compile_to_json(raw: &str, tag: &str, dir: &str) -> serde_json::Value {
        std::fs::create_dir_all(dir).expect("temp rulesets dir");
        let path = super::rulesets::compile_plain_ruleset_text(raw, tag, dir, false)
            .expect("plain ruleset should compile");
        let written = std::fs::read_to_string(&path).expect("compiled ruleset file should exist");
        serde_json::from_str(&written).expect("compiled ruleset file must be valid JSON")
    }

    fn bucket(doc: &serde_json::Value, key: &str) -> Vec<String> {
        let rule = doc["rules"]
            .as_array()
            .expect("rules array")
            .first()
            .and_then(|r| r.as_object())
            .expect("first rule object");
        rule.get(key)
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn test_dedupe_keeps_first_occurrence_and_order() {
        let raw = "example.com\nduplicate.test\nexample.com\nwww.example.com\n\
                   duplicate.test\nfull:exact.test\nfull:exact.test\n";
        let dir =
            std::env::temp_dir().join(format!("tachyon-dedupe-order-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let doc = compile_to_json(raw, "test_dedupe_order", dir.to_str().unwrap());

        assert_eq!(
            bucket(&doc, "domain_suffix"),
            vec!["example.com", "duplicate.test", "www.example.com"]
        );
        assert_eq!(bucket(&doc, "domain"), vec!["exact.test"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_large_unique_list_compiles_quickly() {
        const N: usize = 200_000;
        let mut raw = String::with_capacity(N * 28);
        for i in 0..N {
            raw.push_str("host");
            raw.push_str(&i.to_string());
            raw.push_str(".large-list.test\n");
        }
        for i in 0..(N / 4) {
            raw.push_str("host");
            raw.push_str(&i.to_string());
            raw.push_str(".large-list.test\n");
        }

        let dir = std::env::temp_dir().join(format!(
            "tachyon-large-list-perf-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let started = Instant::now();
        let doc = compile_to_json(&raw, "test_large_list", dir.to_str().unwrap());
        let elapsed = started.elapsed();

        assert_eq!(bucket(&doc, "domain_suffix").len(), N);
        // Quadratic dedupe costs tens of seconds on this input; the linear one costs milliseconds.
        assert!(
            elapsed.as_millis() < 5_000,
            "plain ruleset compile went quadratic again: {elapsed:?} for {N} entries"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
