use super::*;

#[cfg(feature = "server-inbounds")]
pub(crate) fn active_inbound_clients(srv: &InboundServer) -> Vec<&InboundClient> {
    let now_secs = unix_now_secs();
    let now_ms = now_secs.saturating_mul(1000);
    srv.clients
        .iter()
        .filter(|c| {
            if !c.enabled {
                return false;
            }
            if c.expiry_time > 0 {
                let expired = if c.expiry_time > 100_000_000_000 {
                    now_ms >= c.expiry_time
                } else {
                    now_secs >= c.expiry_time
                };
                if expired {
                    return false;
                }
            }
            !(c.total_limit_bytes > 0 && c.up.saturating_add(c.down) >= c.total_limit_bytes)
        })
        .collect()
}

#[cfg(feature = "server-inbounds")]
pub(super) fn build_inbound_transport(srv: &InboundServer) -> Option<Value> {
    let net = srv.transport.trim();
    if net.is_empty() || net.eq_ignore_ascii_case("tcp") || net.eq_ignore_ascii_case("raw") {
        return None;
    }
    let mut t = Map::new();
    let net_lc = net.to_ascii_lowercase();
    if matches!(net_lc.as_str(), "kcp" | "mkcp") {
        t.set_str("type", "kcp");
        apply_kcp_transport_fields(
            &mut t,
            KcpSourceFields {
                header_type: &srv.kcp_header_type,
                seed: &srv.kcp_seed,
                domain: &srv.transport_host,
                mtu: srv.kcp_mtu,
                tti: srv.kcp_tti,
                uplink_capacity: srv.kcp_uplink_capacity,
                downlink_capacity: srv.kcp_downlink_capacity,
                congestion: srv.kcp_congestion,
                read_buffer_size: srv.kcp_read_buffer_size,
                write_buffer_size: srv.kcp_write_buffer_size,
                raw: srv.kcp_raw,
            },
        );
        return Some(Value::Object(t));
    }
    if net_lc == "quic" {
        t.set_str("type", "quic");
        return Some(Value::Object(t));
    }
    t.set_val("type", json!(net_lc));
    if !srv.transport_path.is_empty() {
        t.set_val("path", json!(srv.transport_path));
    } else if net_lc == "xhttp" {
        t.set_str("path", "/");
    }
    if !srv.transport_service_name.is_empty() {
        t.set_val("service_name", json!(srv.transport_service_name));
    }
    if !srv.transport_host.is_empty() {
        if net_lc == "ws" {
            t.set_val("headers", json!({ "Host": srv.transport_host }));
        } else if matches!(net_lc.as_str(), "httpupgrade" | "xhttp") {
            t.set_val("host", json!(srv.transport_host));
        } else {
            t.set_val("host", json!([srv.transport_host]));
        }
    } else if !srv.transport_hosts.is_empty() {
        if matches!(net_lc.as_str(), "httpupgrade" | "xhttp") {
            if let Some(first) = srv.transport_hosts.first() {
                t.set_val("host", json!(first));
            }
        } else {
            t.set_val("host", json!(srv.transport_hosts));
        }
    }
    if net_lc == "xhttp" {
        let mode = srv.transport_xhttp_mode.trim();
        t.insert(
            "mode".into(),
            json!(if mode.is_empty() { "auto" } else { mode }),
        );
    }
    Some(Value::Object(t))
}

#[cfg(feature = "server-inbounds")]
pub(super) fn build_endpoint_server(srv: &InboundServer) -> Option<Value> {
    let tag = format!("srv-{}", srv.id);
    match srv.protocol.as_str() {
        "awg" | "wireguard" => {
            if srv.awg_private_key.is_empty() {
                return None;
            }
            let active_clients = active_inbound_clients(srv);
            let mut peers = Vec::new();
            let psk = srv.awg_preshared_key.trim();
            for c in &active_clients {
                if !c.wg_public_key.trim().is_empty() {
                    let client_allowed = normalize_wg_local_addresses(
                        std::slice::from_ref(&c.wg_client_ip),
                        "10.8.0.2/32",
                    );
                    let mut peer = json!({
                        "public_key": c.wg_public_key.trim(),
                        "allowed_ips": client_allowed,
                        "persistent_keepalive_interval": srv.awg_keepalive.max(25)
                    });
                    if !psk.is_empty() {
                        peer.set_val("pre_shared_key", json!(psk));
                    }
                    peers.push(peer);
                }
            }
            if peers.is_empty() {
                if srv.clients_managed || srv.awg_peer_public_key.trim().is_empty() {
                    return None;
                }
                let fallback_allowed = normalize_wg_local_addresses(
                    std::slice::from_ref(&srv.awg_client_address),
                    "10.8.0.2/32",
                );
                let mut peer = json!({
                    "public_key": srv.awg_peer_public_key,
                    "allowed_ips": fallback_allowed,
                    "persistent_keepalive_interval": srv.awg_keepalive.max(25)
                });
                if !psk.is_empty() {
                    peer.set_val("pre_shared_key", json!(psk));
                }
                peers.push(peer);
            }
            let ver = srv.awg_version.trim();
            let allow_v3 = ver == "3.0" || ver == "3.1" || ver.is_empty();
            let allow_v31 = ver == "3.1" || ver.is_empty();
            let hpk = srv.awg_header_protection_key.trim();
            let has_hpk = allow_v3 && is_valid_non_zero_awg_hpk(hpk);
            let (eff_jmin, eff_jmax) = normalize_awg_jmin_jmax(srv.awg_jmin, srv.awg_jmax);
            let bump_s = |val: u16| if has_hpk && val < 12 { 20 } else { val };
            let awg_h_val = |raw: &str, fallback: u32| {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    json!(fallback)
                } else {
                    parse_awg_int_or_range(trimmed).unwrap_or_else(|| json!(fallback))
                }
            };

            let mut ep = json!({
                "type": "wireguard",
                "tag": tag,
                "listen_port": if srv.listen_port == 0 { 51820 } else { srv.listen_port },
                "address": normalize_wg_local_addresses(std::slice::from_ref(&srv.awg_local_address), "10.8.0.1/24"),
                "private_key": srv.awg_private_key,
                "mtu": srv.awg_mtu.max(1280),
                "peers": peers,
                "jc": srv.awg_jc,
                "jmin": eff_jmin,
                "jmax": eff_jmax,
                "s1": bump_s(srv.awg_s1),
                "s2": bump_s(srv.awg_s2),
                "s3": bump_s(srv.awg_s3),
                "s4": bump_s(srv.awg_s4),
                "h1": awg_h_val(&srv.awg_h1, 1),
                "h2": awg_h_val(&srv.awg_h2, 2),
                "h3": awg_h_val(&srv.awg_h3, 3),
                "h4": awg_h_val(&srv.awg_h4, 4)
            });
            for (k, v) in [
                ("i1", &srv.awg_i1),
                ("i2", &srv.awg_i2),
                ("i3", &srv.awg_i3),
                ("i4", &srv.awg_i4),
                ("i5", &srv.awg_i5),
                ("j1", &srv.awg_j1),
                ("j2", &srv.awg_j2),
                ("j3", &srv.awg_j3),
            ] {
                if !v.trim().is_empty() {
                    ep[k] = json!(v.trim());
                }
            }
            if srv.awg_itime > 0 {
                ep.set_val("itime", json!(srv.awg_itime));
            }
            if allow_v3 {
                if has_hpk {
                    ep.set_val("header_protection_key", json!(hpk));
                }
                let cpa = srv.awg_content_padding_addition.trim();
                if !cpa.is_empty()
                    && cpa != "0"
                    && let Some(val) = parse_awg_int_or_range(cpa)
                {
                    ep["content_padding_addition"] = val;
                }
            }
            if allow_v31 {
                if srv.awg_random_trailers {
                    ep.set_bool("random_trailers", true);
                }
                if srv.awg_disable_cookies {
                    ep.set_bool("disable_cookies", true);
                }
                for (r_key, r_raw) in [
                    ("rekey_after_time", &srv.awg_rekey_after_time),
                    ("rekey_timeout", &srv.awg_rekey_timeout),
                    ("reject_after_time", &srv.awg_reject_after_time),
                    ("keepalive_timeout", &srv.awg_keepalive_timeout),
                    ("max_handshake_attempts", &srv.awg_max_handshake_attempts),
                ] {
                    let trimmed = r_raw.trim();
                    if !trimmed.is_empty()
                        && trimmed != "0"
                        && let Some(val) = parse_awg_int_or_range(trimmed)
                    {
                        ep[r_key] = val;
                    }
                }
            }
            Some(ep)
        }
        "tailscale" => {
            if srv.is_native_tailscale() {
                return None;
            }
            Some(build_tailscale_endpoint_json(
                &tag,
                &srv.id,
                true,
                &TailscaleEndpointParams::from_server(srv),
            ))
        }
        _ => None,
    }
}

#[cfg(feature = "server-inbounds")]
pub(super) fn server_protocol_requires_cert_tls(protocol: &str) -> bool {
    matches!(
        protocol,
        "tewfai"
            | "naive"
            | "hysteria2"
            | "tuic"
            | "anytls"
            | "fptn"
            | "trusttunnel"
            | "masque"
            | "openconnect"
    )
}

#[cfg(feature = "server-inbounds")]
pub(super) fn server_protocol_supports_reality(protocol: &str) -> bool {
    matches!(protocol, "vless" | "trojan")
}

#[cfg(feature = "server-inbounds")]
pub fn server_requires_tls(srv: &InboundServer) -> bool {
    if matches!(
        srv.protocol.as_str(),
        "json_inbound" | "awg" | "wireguard" | "tailscale"
    ) {
        return false;
    }
    if server_protocol_requires_cert_tls(&srv.protocol) {
        return true;
    }
    if srv.security == "reality" && server_protocol_supports_reality(&srv.protocol) {
        return false;
    }
    srv.security == "tls"
        || srv.protocol == "trojan"
        || srv.transport.trim().eq_ignore_ascii_case("quic")
}

#[cfg(feature = "server-inbounds")]
pub fn server_tls_cert_key_paths(srv: &InboundServer) -> (String, String) {
    let safe_id = server_safe_cert_name(&srv.id);
    let cert_base = if crate::platform::is_entware() {
        format!(
            "{}/server-certs",
            crate::platform::paths()
                .data_dir
                .to_string_lossy()
                .replace('\\', "/")
                .trim_end_matches('/')
        )
    } else {
        "/etc/tachyon/server-certs".to_string()
    };
    let default_cert = format!("{cert_base}/{safe_id}.crt");
    let default_key = format!("{cert_base}/{safe_id}.key");
    let cert_path = if srv.tls_certificate_path.trim().is_empty() {
        default_cert
    } else {
        srv.tls_certificate_path.trim().to_string()
    };
    let key_path = if srv.tls_key_path.trim().is_empty() {
        default_key
    } else {
        srv.tls_key_path.trim().to_string()
    };
    (cert_path, key_path)
}

#[cfg(feature = "server-inbounds")]
pub(super) fn build_password_inbound_users(
    srv: &InboundServer,
    active_clients: &[&crate::store::InboundClient],
    user_field: &str,
) -> Vec<Value> {
    let default_name = [
        srv.server_username.as_str(),
        srv.label.as_str(),
        srv.id.as_str(),
    ]
    .into_iter()
    .map(str::trim)
    .find(|s| !s.is_empty())
    .unwrap_or("user");

    if srv.clients_managed && !active_clients.is_empty() {
        return active_clients
            .iter()
            .filter_map(|c| {
                let pass = if c.password.trim().is_empty() {
                    srv.password.trim()
                } else {
                    c.password.trim()
                };
                if pass.is_empty() {
                    return None;
                }
                let name = [c.name.as_str(), c.id.as_str()]
                    .into_iter()
                    .map(str::trim)
                    .find(|s| !s.is_empty())
                    .unwrap_or(default_name);
                Some(json!({
                    user_field: name,
                    "password": pass,
                }))
            })
            .collect();
    }

    let pass = srv.password.trim();
    if pass.is_empty() {
        if !active_clients.is_empty() {
            return active_clients
                .iter()
                .filter_map(|c| {
                    let cpass = c.password.trim();
                    if cpass.is_empty() {
                        return None;
                    }
                    let name = [c.name.as_str(), c.id.as_str()]
                        .into_iter()
                        .map(str::trim)
                        .find(|s| !s.is_empty())
                        .unwrap_or(default_name);
                    Some(json!({
                        user_field: name,
                        "password": cpass,
                    }))
                })
                .collect();
        }
        return Vec::new();
    }
    vec![json!({
        user_field: default_name,
        "password": pass,
    })]
}

#[cfg(feature = "server-inbounds")]
pub(super) fn build_inbound_servers(srv: &InboundServer) -> Vec<Value> {
    let active_clients = active_inbound_clients(srv);
    if srv.clients_managed && active_clients.is_empty() {
        return Vec::new();
    }
    let tag = format!("srv-{}", srv.id);
    if srv.protocol == "json_inbound" && !srv.inbound_json.trim().is_empty() {
        let ensure_tag = |mut obj: Value, idx: usize| -> Value {
            if let Some(map) = obj.as_object_mut() {
                let has_tag = map
                    .get("tag")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty());
                if !has_tag {
                    let fallback = if idx == 0 {
                        tag.clone()
                    } else {
                        format!("{tag}-{idx}")
                    };
                    map.insert("tag".to_string(), Value::String(fallback));
                }
            }
            obj
        };
        return match serde_json::from_str::<Value>(&srv.inbound_json) {
            Ok(Value::Array(arr)) => arr
                .into_iter()
                .filter(|v| v.is_object())
                .enumerate()
                .map(|(i, v)| ensure_tag(v, i))
                .collect(),
            Ok(obj) if obj.is_object() => vec![ensure_tag(obj, 0)],
            _ => Vec::new(),
        };
    }
    let (cert_path, key_path) = server_tls_cert_key_paths(srv);
    let tls_obj = if srv.security == "reality" && server_protocol_supports_reality(&srv.protocol) {
        let short_ids: Vec<String> = srv
            .reality_short_id
            .split([',', ' ', '\t', '\n', '\r'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        let short_id_val = if short_ids.is_empty() {
            json!([""])
        } else {
            json!(short_ids)
        };
        let max_td = srv.reality_max_time_difference.trim();
        Some(json!({
            "enabled": true,
            "server_name": if srv.tls_server_name.is_empty() { "www.microsoft.com" } else { &srv.tls_server_name },
            "reality": {
                "enabled": true,
                "handshake": {
                    "server": if srv.reality_handshake_server.is_empty() { "www.microsoft.com" } else { &srv.reality_handshake_server },
                    "server_port": if srv.reality_handshake_server_port == 0 { 443 } else { srv.reality_handshake_server_port }
                },
                "private_key": srv.reality_private_key,
                "short_id": short_id_val,
                "max_time_difference": if max_td.is_empty() { "1m" } else { max_td }
            }
        }))
    } else if server_requires_tls(srv) {
        let mut t = json!({
            "enabled": true,
            "server_name": if !srv.tls_server_name.is_empty() {
                &srv.tls_server_name
            } else if !srv.public_host.is_empty() {
                &srv.public_host
            } else {
                "localhost"
            },
            "certificate_path": cert_path,
            "key_path": key_path,
        });
        if !srv.tls_alpn.is_empty() {
            t.set_val("alpn", json!(srv.tls_alpn));
        } else if srv.protocol == "tuic" {
            t.set_val("alpn", json!(["h3"]));
        }
        Some(t)
    } else {
        None
    };

    let transport_obj = build_inbound_transport(srv);

    match srv.protocol.as_str() {
        "vless" => {
            let users: Vec<Value> = if active_clients.is_empty() {
                let mut u = json!({
                    "name": srv.label,
                    "uuid": srv.server_uuid
                });
                if !srv.vless_flow.is_empty() && srv.vless_flow != "none" {
                    u.set_val("flow", json!(srv.vless_flow));
                }
                vec![u]
            } else {
                active_clients
                    .iter()
                    .map(|c| {
                        let flow = if !c.flow.is_empty() {
                            &c.flow
                        } else {
                            &srv.vless_flow
                        };
                        let mut u = json!({
                            "name": if c.name.is_empty() { &c.id } else { &c.name },
                            "uuid": if c.uuid.is_empty() { &srv.server_uuid } else { &c.uuid }
                        });
                        if !flow.is_empty() && flow != "none" {
                            u.set_val("flow", json!(flow));
                        }
                        u
                    })
                    .collect()
            };
            let mut obj = json!({
                "type": "vless",
                "tag": tag,
                "listen": srv.listen,
                "listen_port": srv.listen_port,
                "users": users,
            });
            if let Some(tls) = tls_obj {
                obj["tls"] = tls;
            }
            if let Some(tr) = transport_obj {
                obj["transport"] = tr;
            }
            vec![obj]
        }
        "vmess" => {
            let users: Vec<Value> = if active_clients.is_empty() {
                vec![json!({
                    "name": srv.label,
                    "uuid": srv.server_uuid,
                    "alterId": srv.vmess_alter_id
                })]
            } else {
                active_clients
                    .iter()
                    .map(|c| {
                        json!({
                            "name": if c.name.is_empty() { &c.id } else { &c.name },
                            "uuid": if c.uuid.is_empty() { &srv.server_uuid } else { &c.uuid },
                            "alterId": srv.vmess_alter_id
                        })
                    })
                    .collect()
            };
            let mut obj = json!({
                "type": "vmess",
                "tag": tag,
                "listen": srv.listen,
                "listen_port": srv.listen_port,
                "users": users,
            });
            if let Some(tls) = tls_obj {
                obj["tls"] = tls;
            }
            if let Some(tr) = transport_obj {
                obj["transport"] = tr;
            }
            vec![obj]
        }
        "trojan" => {
            let users: Vec<Value> = if active_clients.is_empty() {
                vec![json!({
                    "name": srv.label,
                    "password": srv.password
                })]
            } else {
                active_clients
                    .iter()
                    .map(|c| {
                        json!({
                            "name": if c.name.is_empty() { &c.id } else { &c.name },
                            "password": if c.password.is_empty() { &srv.password } else { &c.password }
                        })
                    })
                    .collect()
            };
            let mut obj = json!({
                "type": "trojan",
                "tag": tag,
                "listen": srv.listen,
                "listen_port": srv.listen_port,
                "users": users,
            });
            if let Some(tls) = tls_obj {
                obj["tls"] = tls;
            }
            if let Some(tr) = transport_obj {
                obj["transport"] = tr;
            }
            vec![obj]
        }
        "shadowsocks" | "ss" => {
            let mut obj = json!({
                "type": "shadowsocks",
                "tag": tag,
                "listen": srv.listen,
                "listen_port": srv.listen_port,
                "method": if srv.method.is_empty() { "aes-128-gcm" } else { &srv.method },
                "password": srv.password
            });
            if !active_clients.is_empty() {
                obj["users"] = json!(
                    active_clients
                        .iter()
                        .map(|c| json!({
                            "name": if c.name.is_empty() { &c.id } else { &c.name },
                            "password": if c.password.is_empty() { &srv.password } else { &c.password }
                        }))
                        .collect::<Vec<Value>>()
                );
            }
            if !srv.plugin.trim().is_empty() {
                obj.set_val("plugin", json!(srv.plugin.trim()));
                if !srv.plugin_opts.trim().is_empty() {
                    obj.set_val("plugin_opts", json!(srv.plugin_opts.trim()));
                }
            } else if let Some(tr) = transport_obj {
                obj["transport"] = tr;
            }
            if let Some(tls) = tls_obj {
                obj["tls"] = tls;
            }
            vec![obj]
        }
        "hysteria2" => {
            let users: Vec<Value> = if active_clients.is_empty() {
                vec![json!({
                    "name": srv.label,
                    "password": srv.password
                })]
            } else {
                active_clients
                    .iter()
                    .map(|c| {
                        json!({
                            "name": if c.name.is_empty() { &c.id } else { &c.name },
                            "password": if c.password.is_empty() { &srv.password } else { &c.password }
                        })
                    })
                    .collect()
            };
            let mut obj = json!({
                "type": "hysteria2",
                "tag": tag,
                "listen": srv.listen,
                "listen_port": srv.listen_port,
                "users": users,
            });
            if srv.hysteria2_up_mbps > 0 {
                obj.set_val("up_mbps", json!(srv.hysteria2_up_mbps));
            }
            if srv.hysteria2_down_mbps > 0 {
                obj.set_val("down_mbps", json!(srv.hysteria2_down_mbps));
            }
            if !srv.hysteria2_obfs_type.is_empty() && !srv.hysteria2_obfs_password.is_empty() {
                obj["obfs"] = json!({
                    "type": srv.hysteria2_obfs_type,
                    "password": srv.hysteria2_obfs_password
                });
            }
            if let Some(tls) = tls_obj {
                obj["tls"] = tls;
            }
            vec![obj]
        }
        "tuic" => {
            let users: Vec<Value> = if active_clients.is_empty() {
                vec![json!({
                    "name": srv.label,
                    "uuid": srv.server_uuid,
                    "password": srv.password
                })]
            } else {
                active_clients
                    .iter()
                    .map(|c| {
                        json!({
                            "name": if c.name.is_empty() { &c.id } else { &c.name },
                            "uuid": if c.uuid.is_empty() { &srv.server_uuid } else { &c.uuid },
                            "password": if c.password.is_empty() { &srv.password } else { &c.password }
                        })
                    })
                    .collect()
            };
            let mut obj = json!({
                "type": "tuic",
                "tag": tag,
                "listen": srv.listen,
                "listen_port": srv.listen_port,
                "congestion_control": if srv.tuic_congestion_control.is_empty() { "bbr" } else { &srv.tuic_congestion_control },
                "users": users,
            });
            if let Some(tls) = tls_obj {
                obj["tls"] = tls;
            }
            vec![obj]
        }
        "anytls" => {
            let mut obj = json!({
                "type": "anytls",
                "tag": tag,
                "listen": srv.listen,
                "listen_port": srv.listen_port,
                "password": srv.password,
            });
            if !srv.anytls_padding_scheme.trim().is_empty() {
                obj.set_val(
                    "padding_scheme",
                    json!(
                        srv.anytls_padding_scheme
                            .lines()
                            .map(str::trim)
                            .filter(|l| !l.is_empty())
                            .collect::<Vec<&str>>()
                    ),
                );
            }
            if !active_clients.is_empty() {
                obj["users"] = json!(
                    active_clients
                        .iter()
                        .map(|c| json!({
                            "name": if c.name.is_empty() { &c.id } else { &c.name },
                            "password": if c.password.is_empty() { &srv.password } else { &c.password }
                        }))
                        .collect::<Vec<Value>>()
                );
            }
            if let Some(tls) = tls_obj {
                obj["tls"] = tls;
            }
            vec![obj]
        }
        "shadowtls" => {
            let ext_detour = srv.shadowtls_detour.trim();
            let stls_ver = if srv.shadowtls_version == 0 {
                3
            } else {
                srv.shadowtls_version
            };
            let handshake_port = if srv.shadowtls_handshake_server_port == 0 {
                443
            } else {
                srv.shadowtls_handshake_server_port
            };
            let mut out = Vec::new();
            let detour_tag = if ext_detour.is_empty() {
                let inner_tag = format!("{tag}-inner");
                let inner_port = if (1..50000).contains(&srv.listen_port) {
                    srv.listen_port + 15000
                } else {
                    38388
                };
                let ss_method = if srv.method.trim().is_empty() {
                    "aes-128-gcm"
                } else {
                    srv.method.trim()
                };
                out.push(json!({
                    "type": "shadowsocks",
                    "tag": inner_tag,
                    "listen": "127.0.0.1",
                    "listen_port": inner_port,
                    "method": ss_method,
                    "password": srv.password
                }));
                inner_tag
            } else {
                ext_detour.to_string()
            };
            let mut stls_obj = json!({
                "type": "shadowtls",
                "tag": tag,
                "listen": srv.listen,
                "listen_port": srv.listen_port,
                "password": srv.password,
                "version": stls_ver,
                "handshake": {
                    "server": if srv.shadowtls_handshake_server.is_empty() { "www.microsoft.com" } else { &srv.shadowtls_handshake_server },
                    "server_port": handshake_port
                },
                "detour": detour_tag
            });
            if stls_ver >= 3 {
                stls_obj["users"] = json!([{
                    "name": srv.label,
                    "password": srv.password
                }]);
            }
            out.push(stls_obj);
            out
        }
        "naive" => {
            let users: Vec<Value> = if srv.clients_managed && !active_clients.is_empty() {
                active_clients
                    .iter()
                    .map(|c| {
                        json!({
                            "username": if c.name.is_empty() { &c.id } else { &c.name },
                            "password": if c.password.is_empty() { &srv.password } else { &c.password },
                        })
                    })
                    .collect()
            } else if !srv.server_username.trim().is_empty() || !srv.password.trim().is_empty() {
                vec![json!({
                    "username": if srv.server_username.is_empty() { &srv.label } else { &srv.server_username },
                    "password": srv.password
                })]
            } else if !active_clients.is_empty() {
                active_clients
                    .iter()
                    .map(|c| {
                        json!({
                            "username": if c.name.is_empty() { &c.id } else { &c.name },
                            "password": &c.password,
                        })
                    })
                    .collect()
            } else {
                vec![json!({
                    "username": if srv.server_username.is_empty() { &srv.label } else { &srv.server_username },
                    "password": srv.password
                })]
            };
            let mut obj = json!({
                "type": "naive",
                "tag": tag,
                "listen": srv.listen,
                "listen_port": srv.listen_port,
                "users": users,
            });
            if let Some(tls) = tls_obj {
                obj["tls"] = tls;
            }
            vec![obj]
        }
        "tewfai" => {
            let mut obj = json!({
                "type": "tewfai",
                "tag": tag,
                "listen": srv.listen,
                "listen_port": srv.listen_port,
                "uuid": if srv.tewfai_uuid.is_empty() { &srv.server_uuid } else { &srv.tewfai_uuid },
                "password": if srv.tewfai_password.is_empty() { &srv.password } else { &srv.tewfai_password },
                "inner_cipher": if srv.tewfai_inner_cipher.is_empty() { "aes-256-gcm" } else { &srv.tewfai_inner_cipher },
            });
            if srv
                .tewfai_inbound_transport
                .trim()
                .eq_ignore_ascii_case("quic")
            {
                obj.set_val("quic", json!({ "enabled": true }));
            }
            if srv.tewfai_max_streams > 0 {
                obj.set_val("max_streams", json!(srv.tewfai_max_streams));
            }
            if srv.tewfai_pqc_enabled {
                obj.set_bool("pqc", true);
            }
            if srv.tewfai_handover_enabled {
                obj.set_val("handover", json!({ "enabled": true }));
            }
            if srv.tewfai_fec_enabled {
                obj.set_bool("fec", true);
            }
            if srv.tewfai_shaper_enabled {
                let sp = srv.tewfai_shaper_profile.trim().to_ascii_lowercase();
                let mode = if matches!(sp.as_str(), "fixed" | "off") {
                    sp.as_str()
                } else {
                    "adaptive"
                };
                obj.set_val("shaper", json!({ "mode": mode }));
            }
            if srv.tewfai_mtu > 0 {
                obj.set_val("mtu", json!(srv.tewfai_mtu));
            }
            if let Some(tls) = tls_obj {
                obj["tls"] = tls;
            }
            vec![obj]
        }
        "wdtt" => {
            let mode_lc = srv.wdtt_mode.trim().to_ascii_lowercase();
            let mode = match mode_lc.as_str() {
                "all" | "wg" | "raw" | "csqtt" | "csqtt_v1" => mode_lc.as_str(),
                _ => "csqtt",
            };
            let mut obj = json!({
                "type": "wdtt",
                "tag": tag,
                "listen": srv.listen,
                "listen_port": srv.listen_port,
                "mode": mode,
            });
            let obfs = srv.wdtt_obfs.trim().to_ascii_lowercase();
            if matches!(obfs.as_str(), "audio" | "video" | "unified") {
                obj.set_val("obfs", json!(obfs));
            } else if srv.wdtt_obfs.trim().is_empty() {
                obj.set_str("obfs", "audio");
            }
            if !srv.password.is_empty() {
                obj.set_val("password", json!(srv.password));
            }
            let default_user_name = if srv.server_username.is_empty() {
                &srv.label
            } else {
                &srv.server_username
            };
            let wdtt_users: Vec<Value> = if !active_clients.is_empty() {
                active_clients
                    .iter()
                    .filter(|c| !c.password.is_empty())
                    .map(|c| {
                        json!({
                            "name": if c.name.is_empty() { &c.id } else { &c.name },
                            "password": c.password,
                        })
                    })
                    .collect()
            } else if !srv.password.is_empty() {
                vec![json!({
                    "name": default_user_name,
                    "password": srv.password,
                })]
            } else {
                Vec::new()
            };
            if !wdtt_users.is_empty() {
                obj["users"] = Value::Array(wdtt_users);
            } else if srv.password.is_empty() {
                return Vec::new();
            }
            if srv.wdtt_raw_port > 0 {
                obj.set_val("raw_port", json!(srv.wdtt_raw_port));
            }
            let network = if srv.wdtt_network.trim().is_empty() {
                "10.66.0.1/16"
            } else {
                srv.wdtt_network.trim()
            };
            obj.set_val("network", json!(network));
            if !srv.wdtt_ipv4_pool.trim().is_empty() {
                obj.set_val("ipv4_pool", json!(srv.wdtt_ipv4_pool.trim()));
            }
            if !srv.wdtt_raw_ipv4_pool.trim().is_empty() {
                obj.set_val("raw_ipv4_pool", json!(srv.wdtt_raw_ipv4_pool.trim()));
            }
            if !srv.wdtt_client_dns.trim().is_empty() {
                obj.set_val("client_dns", json!(srv.wdtt_client_dns.trim()));
            }
            if (576..=1500).contains(&srv.wdtt_mtu) {
                obj.set_val("mtu", json!(srv.wdtt_mtu));
            }
            vec![obj]
        }
        "mieru" => {
            let users = build_password_inbound_users(srv, &active_clients, "name");
            if users.is_empty() {
                return Vec::new();
            }
            let mut obj = json!({
                "type": "mieru",
                "tag": tag,
                "listen": srv.listen,
                "listen_port": srv.listen_port,
                "users": users,
                "transport": if srv.mieru_transport.is_empty() { "TCP" } else { &srv.mieru_transport },
            });
            let range_clean = srv.listen_port_range.trim();
            if !range_clean.is_empty() && range_clean != srv.listen_port.to_string() {
                obj.set_val("listen_ports", json!([range_clean]));
            }
            vec![obj]
        }
        "fptn" | "trusttunnel" | "snell" => {
            let users = build_password_inbound_users(srv, &active_clients, "username");
            if users.is_empty() {
                return Vec::new();
            }
            let mut obj = json!({
                "type": srv.protocol,
                "tag": tag,
                "listen": srv.listen,
                "listen_port": srv.listen_port,
                "users": users,
            });
            if srv.protocol == "trusttunnel" && srv.trusttunnel_quic {
                obj.set_bool("quic", true);
            }
            if let Some(tls) = tls_obj {
                obj["tls"] = tls;
            }
            vec![obj]
        }
        "masque" => {
            let users = build_password_inbound_users(srv, &active_clients, "username");
            if users.is_empty() {
                return Vec::new();
            }
            let mut obj = json!({
                "type": "masque",
                "tag": tag,
                "listen": srv.listen,
                "listen_port": srv.listen_port,
                "users": users,
                "ipv4_pool": [if srv.masque_ipv4_pool.is_empty() { "172.16.0.0/24" } else { &srv.masque_ipv4_pool }],
                "mtu": srv.masque_mtu.max(1400),
            });
            if !srv.masque_ipv6_pool.is_empty() {
                obj.set_val("ipv6_pool", json!([srv.masque_ipv6_pool]));
            }
            if let Some(tls) = tls_obj {
                obj["tls"] = tls;
            }
            vec![obj]
        }
        "openconnect" => {
            let flavor = normalize_openconnect_flavor(&srv.openconnect_flavor);
            let mut obj = json!({
                "type": "openconnect",
                "tag": tag,
                "listen": srv.listen,
                "listen_port": srv.listen_port,
                "flavor": flavor,
                "cookie": if srv.openconnect_cookie.is_empty() { &srv.password } else { &srv.openconnect_cookie },
                "address": if srv.openconnect_address.is_empty() { "172.16.1.2/24" } else { &srv.openconnect_address },
                "mtu": srv.openconnect_mtu.max(1400),
            });
            if let Some(tls) = tls_obj {
                obj["tls"] = tls;
            }
            vec![obj]
        }
        "mtproto" => {
            let raw_secret = srv.mtproto_secret.trim().to_ascii_lowercase();
            let secret = if raw_secret.is_empty() {
                "daa0dc1ef3940ec586aa54e73b045fd1".to_string()
            } else {
                raw_secret
            };
            let mut obj = json!({
                "type": "mtproto",
                "tag": tag,
                "listen": srv.listen,
                "listen_port": srv.listen_port,
                "mode": "tgproxy",
                "tolerate_time_skewness": srv.mtproto_tolerate_time_skewness,
                "allow_fallback_on_unknown_dc": srv.mtproto_allow_fallback_on_unknown_dc,
                "users": [{
                    "name": srv.label,
                    "secret": secret
                }]
            });
            let domain = srv.mtproto_faketls.trim();
            if !domain.is_empty() {
                obj.set_val("domain", json!(domain));
            }
            let prefer_ip = srv.mtproto_prefer_ip.trim();
            if !prefer_ip.is_empty() {
                obj.set_val("prefer_ip", json!(prefer_ip));
            }
            vec![obj]
        }
        "mixed" | "socks" | "http" => {
            let mut obj = json!({
                "type": srv.protocol,
                "tag": tag,
                "listen": srv.listen,
                "listen_port": srv.listen_port
            });
            let allow_users =
                srv.protocol != "socks" || srv.socks_auth_enabled || srv.clients_managed;
            if allow_users {
                let has_explicit_creds = srv.clients_managed
                    || active_clients.len() > 1
                    || !srv.server_username.trim().is_empty()
                    || !srv.password.trim().is_empty()
                    || active_clients.iter().any(|c| !c.password.is_empty());
                if srv.clients_managed && !active_clients.is_empty() {
                    let users: Vec<Value> = active_clients
                        .iter()
                        .filter(|c| !c.name.is_empty() || !c.password.is_empty())
                        .map(|c| {
                            json!({
                                "username": if c.name.is_empty() { &c.id } else { &c.name },
                                "password": if c.password.is_empty() { &srv.password } else { &c.password },
                            })
                        })
                        .collect();
                    if !users.is_empty() {
                        obj["users"] = Value::Array(users);
                    }
                } else if has_explicit_creds {
                    if !srv.server_username.is_empty() || !srv.password.is_empty() {
                        obj["users"] = json!([{
                            "username": if srv.server_username.is_empty() { &srv.label } else { &srv.server_username },
                            "password": srv.password
                        }]);
                    } else if !active_clients.is_empty() {
                        let users: Vec<Value> = active_clients
                            .iter()
                            .filter(|c| !c.name.is_empty() || !c.password.is_empty())
                            .map(|c| {
                                json!({
                                    "username": if c.name.is_empty() { &c.id } else { &c.name },
                                    "password": &c.password,
                                })
                            })
                            .collect();
                        if !users.is_empty() {
                            obj["users"] = Value::Array(users);
                        }
                    }
                }
            }
            if srv.protocol != "socks"
                && let Some(tls) = tls_obj
            {
                obj["tls"] = tls;
            }
            vec![obj]
        }
        _ => Vec::new(),
    }
}

/// Build a shareable client URI for a router-hosted `InboundServer`.
#[cfg(feature = "server-inbounds")]
pub fn build_server_share_uri(srv: &InboundServer, host_override: Option<&str>) -> String {
    let raw_host = host_override
        .filter(|h| !h.trim().is_empty())
        .map(str::trim)
        .unwrap_or_else(|| {
            if srv.public_host.is_empty() {
                "localhost"
            } else {
                srv.public_host.trim()
            }
        });
    let bare_host_owned = extract_host_only(raw_host);
    let bare_host = if bare_host_owned.is_empty() {
        "localhost"
    } else {
        bare_host_owned.as_str()
    };
    let uri_host_owned = format_uri_host_only(bare_host);
    let host = uri_host_owned.as_str();
    let port = srv.effective_public_port();
    let label = &srv.label;
    let sni = if srv.tls_server_name.is_empty() {
        bare_host
    } else {
        &srv.tls_server_name
    };
    let user_or_label = if srv.server_username.is_empty() {
        label.as_str()
    } else {
        &srv.server_username
    };

    match srv.protocol.as_str() {
        "vless" => {
            let tr_type = if srv.transport.is_empty() {
                "tcp"
            } else {
                srv.transport.as_str()
            };
            let tr_lc = tr_type.to_ascii_lowercase();
            let effective_host = {
                let direct = srv.transport_host.trim();
                if !direct.is_empty() {
                    Some(direct)
                } else {
                    srv.transport_hosts
                        .iter()
                        .map(|h| h.trim())
                        .find(|h| !h.is_empty())
                }
            };
            let mut transport_q = String::new();
            match tr_lc.as_str() {
                "xhttp" | "splithttp" => {
                    let path = if srv.transport_path.trim().is_empty() {
                        "/"
                    } else {
                        srv.transport_path.trim()
                    };
                    let mode = if srv.transport_xhttp_mode.trim().is_empty() {
                        "auto"
                    } else {
                        srv.transport_xhttp_mode.trim()
                    };
                    transport_q.push_str(&format!(
                        "&path={}&mode={}",
                        url_encode_component(path),
                        url_encode_component(mode)
                    ));
                    if let Some(h) = effective_host {
                        transport_q.push_str(&format!("&host={}", url_encode_component(h)));
                    }
                }
                "ws" | "httpupgrade" | "http" | "h2" => {
                    if !srv.transport_path.trim().is_empty() {
                        transport_q.push_str(&format!(
                            "&path={}",
                            url_encode_component(srv.transport_path.trim())
                        ));
                    }
                    if let Some(h) = effective_host {
                        transport_q.push_str(&format!("&host={}", url_encode_component(h)));
                    }
                }
                "grpc" => {
                    if !srv.transport_service_name.trim().is_empty() {
                        transport_q.push_str(&format!(
                            "&serviceName={}",
                            url_encode_component(srv.transport_service_name.trim())
                        ));
                    }
                }
                "kcp" | "mkcp" => {
                    if !srv.kcp_header_type.trim().is_empty()
                        && !srv.kcp_header_type.eq_ignore_ascii_case("none")
                    {
                        transport_q.push_str(&format!(
                            "&headerType={}",
                            url_encode_component(srv.kcp_header_type.trim())
                        ));
                    }
                    if !srv.kcp_seed.trim().is_empty() {
                        transport_q.push_str(&format!(
                            "&seed={}",
                            url_encode_component(srv.kcp_seed.trim())
                        ));
                    }
                }
                _ => {}
            }
            if srv.security == "reality" {
                let flow_q = if srv.vless_flow.is_empty() || srv.vless_flow == "none" {
                    String::new()
                } else {
                    format!("&flow={}", srv.vless_flow)
                };
                format!(
                    "vless://{}@{host}:{port}?encryption=none&security=reality&sni={sni}&fp={}&pbk={}&sid={}{flow_q}&type={tr_type}{transport_q}#{label}",
                    srv.server_uuid,
                    if srv.client_fingerprint.is_empty() {
                        "chrome"
                    } else {
                        &srv.client_fingerprint
                    },
                    srv.reality_public_key,
                    srv.reality_short_id
                        .split([',', ' ', '\t', '\n', '\r'])
                        .map(str::trim)
                        .find(|s| !s.is_empty())
                        .unwrap_or(""),
                )
            } else {
                let sec = if matches!(tr_lc.as_str(), "kcp" | "mkcp") && !server_requires_tls(srv) {
                    "none"
                } else {
                    "tls"
                };
                let alpn_q = if sec == "tls" && !srv.tls_alpn.is_empty() {
                    let clean_alpn: Vec<&str> = srv
                        .tls_alpn
                        .iter()
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .collect();
                    if clean_alpn.is_empty() {
                        String::new()
                    } else {
                        format!("&alpn={}", url_encode_component(&clean_alpn.join(",")))
                    }
                } else {
                    String::new()
                };
                if sec == "none" {
                    format!(
                        "vless://{}@{host}:{port}?encryption=none&security=none&type={tr_type}{transport_q}#{label}",
                        srv.server_uuid
                    )
                } else {
                    format!(
                        "vless://{}@{host}:{port}?encryption=none&security=tls&sni={sni}&insecure=1{alpn_q}&type={tr_type}{transport_q}#{label}",
                        srv.server_uuid
                    )
                }
            }
        }
        "vmess" => {
            let v = json!({
                "v": "2",
                "ps": label,
                "add": bare_host,
                "port": port.to_string(),
                "id": srv.server_uuid,
                "aid": srv.vmess_alter_id.to_string(),
                "scy": "auto",
                "net": if srv.transport.is_empty() { "tcp" } else { &srv.transport },
                "type": "none",
                "host": sni,
                "tls": if srv.security == "tls" { "tls" } else { "" },
                "sni": sni
            });
            format!("vmess://{}", B64_STD.encode(v.to_string().as_bytes()))
        }
        "trojan" => {
            format!(
                "trojan://{}@{host}:{port}?security=tls&sni={sni}&insecure=1#{label}",
                srv.password
            )
        }
        "shadowsocks" | "ss" => {
            let method = if srv.method.is_empty() {
                "aes-128-gcm"
            } else {
                &srv.method
            };
            let user_b64 = B64_URL.encode(format!("{method}:{}", srv.password));
            if !srv.plugin.trim().is_empty() {
                let plugin_val = if srv.plugin_opts.trim().is_empty() {
                    srv.plugin.trim().to_string()
                } else {
                    format!("{};{}", srv.plugin.trim(), srv.plugin_opts.trim())
                };
                format!(
                    "ss://{user_b64}@{host}:{port}?plugin={}#{label}",
                    url_encode_component(&plugin_val)
                )
            } else {
                format!("ss://{user_b64}@{host}:{port}#{label}")
            }
        }
        "hysteria2" => {
            let obfs_q =
                if !srv.hysteria2_obfs_type.is_empty() && !srv.hysteria2_obfs_password.is_empty() {
                    format!(
                        "&obfs={}&obfs-password={}",
                        srv.hysteria2_obfs_type, srv.hysteria2_obfs_password
                    )
                } else {
                    String::new()
                };
            format!(
                "hysteria2://{}@{host}:{port}?sni={sni}&insecure=1{obfs_q}#{label}",
                srv.password
            )
        }
        "tuic" => {
            format!(
                "tuic://{}:{}@{host}:{port}?congestion_control={}&alpn=h3&sni={sni}&allow_insecure=1#{label}",
                srv.server_uuid,
                srv.password,
                if srv.tuic_congestion_control.is_empty() {
                    "bbr"
                } else {
                    &srv.tuic_congestion_control
                }
            )
        }
        "anytls" => {
            format!(
                "anytls://{}@{host}:{port}?sni={sni}&insecure=1#{label}",
                srv.password
            )
        }
        "shadowtls" => {
            let handshake_sni = if srv.shadowtls_handshake_server.is_empty() {
                sni
            } else {
                &srv.shadowtls_handshake_server
            };
            format!(
                "shadowtls://{}@{host}:{port}?version={}&sni={handshake_sni}#{label}",
                srv.password,
                srv.shadowtls_version.max(3)
            )
        }
        "naive" => {
            let sni_q = if sni.is_empty() {
                String::new()
            } else {
                format!("?sni={}", url_encode_component(sni))
            };
            format!(
                "naive+https://{}:{}@{host}:{port}{sni_q}#{}",
                url_encode_component(user_or_label),
                url_encode_component(&srv.password),
                url_encode_component(label),
            )
        }
        "mieru" => {
            let tr_raw = srv.mieru_transport.trim();
            let transport = if tr_raw.eq_ignore_ascii_case("UDP") {
                "UDP"
            } else {
                "TCP"
            };
            let mut port_specs: Vec<String> = Vec::new();
            if srv.public_port == 0 && !srv.listen_port_range.trim().is_empty() {
                for tok in srv
                    .listen_port_range
                    .split(|c: char| c == ',' || c.is_whitespace())
                {
                    let norm = tok.trim().replace(':', "-");
                    if !norm.is_empty() {
                        port_specs.push(norm);
                    }
                }
            }
            let mut ob = json_obj_typed("mieru", label);
            ob.set_val("server", json!(bare_host));
            ob.set_val("username", json!(user_or_label));
            ob.set_val("password", json!(srv.password));
            ob.set_val("transport", json!(transport));
            if !port_specs.is_empty() {
                ob.set_val("server_ports", json!(port_specs));
            } else if port > 0 {
                ob.set_val("server_port", json!(port));
            }
            serialize_mieru_outbound(&Value::Object(ob)).unwrap_or_else(|| {
                let uri_host = format_uri_host_only(bare_host);
                format!(
                    "mierus://{}:{}@{uri_host}?protocol={transport}#{label}",
                    url_encode_component(user_or_label),
                    url_encode_component(&srv.password),
                )
            })
        }
        "fptn" => {
            format!(
                "fptn://{user_or_label}:{}@{host}:{port}?sni={sni}#{label}",
                srv.password
            )
        }
        "trusttunnel" => {
            let quic_q = if srv.trusttunnel_quic { "&quic=1" } else { "" };
            format!(
                "trusttunnel://{user_or_label}:{}@{host}:{port}?sni={sni}{quic_q}#{label}",
                srv.password
            )
        }
        "snell" => {
            format!("snell://{}@{host}:{port}?version=4#{label}", srv.password)
        }
        "masque" => {
            format!(
                "masque://{user_or_label}:{}@{host}:{port}?sni={sni}&mtu={}#{label}",
                srv.password,
                srv.masque_mtu.max(1400)
            )
        }
        "openconnect" => {
            let flavor = normalize_openconnect_flavor(&srv.openconnect_flavor);
            let cookie = if srv.openconnect_cookie.is_empty() {
                &srv.password
            } else {
                &srv.openconnect_cookie
            };
            format!("openconnect://{cookie}@{host}:{port}?flavor={flavor}&sni={sni}#{label}")
        }
        "tailscale" => {
            let ctrl = if srv.tailscale_control_url.is_empty() {
                "https://controlplane.tailscale.com"
            } else {
                &srv.tailscale_control_url
            };
            format!(
                "tailscale://{}@{}:{}?control_url={ctrl}#{label}",
                srv.tailscale_auth_key,
                if srv.tailscale_hostname.is_empty() {
                    host
                } else {
                    &srv.tailscale_hostname
                },
                port.max(41641)
            )
        }
        "tewfai" => {
            let uuid = if srv.tewfai_uuid.is_empty() {
                &srv.server_uuid
            } else {
                &srv.tewfai_uuid
            };
            let pw = if srv.tewfai_password.is_empty() {
                &srv.password
            } else {
                &srv.tewfai_password
            };
            format!(
                "tewfai://{uuid}:{pw}@{host}:{port}?transport={}&cipher={}&morph={}&sni={sni}#{label}",
                if srv.tewfai_inbound_transport.is_empty() {
                    "quic"
                } else {
                    &srv.tewfai_inbound_transport
                },
                if srv.tewfai_inner_cipher.is_empty() {
                    "aes-256-gcm"
                } else {
                    &srv.tewfai_inner_cipher
                },
                if srv.tewfai_morph_profile.is_empty() {
                    "auto"
                } else {
                    &srv.tewfai_morph_profile
                }
            )
        }
        "wdtt" => {
            let pw = if !srv.password.is_empty() {
                srv.password.as_str()
            } else {
                srv.clients
                    .iter()
                    .find(|c| c.enabled && !c.password.is_empty())
                    .map(|c| c.password.as_str())
                    .unwrap_or("")
            };
            if pw.is_empty() {
                return String::new();
            }
            let mode = match srv.wdtt_mode.trim().to_ascii_lowercase().as_str() {
                "wg" | "raw" | "csqtt" | "csqtt_v1" => srv.wdtt_mode.trim().to_ascii_lowercase(),
                _ => "csqtt".to_string(),
            };
            let obfs = match srv.wdtt_obfs.trim().to_ascii_lowercase().as_str() {
                "audio" | "video" | "unified" => srv.wdtt_obfs.trim().to_ascii_lowercase(),
                _ if srv.wdtt_obfs.trim().is_empty() => "audio".to_string(),
                _ => String::new(),
            };
            let encoded_label = url_encode_component(label);
            if mode == "wg" || mode == "raw" {
                let mut payload = json!({
                    "v": 1,
                    "ip": bare_host,
                    "dtls": port,
                    "pass": pw,
                    "vpn": mode,
                });
                if srv.wdtt_raw_port > 0 {
                    payload.set_val("raw", json!(srv.wdtt_raw_port));
                }
                if !obfs.is_empty() && obfs != "audio" {
                    payload.set_val("obfs", json!(obfs));
                }
                format!(
                    "wdtt://{}#{encoded_label}",
                    B64_URL.encode(payload.to_string().as_bytes())
                )
            } else {
                let is_v1 = mode == "csqtt_v1";
                let mut uri = format!(
                    "csqtt://connect?v={}&host={}&peer={port}&password={}",
                    if is_v1 { "1" } else { "2" },
                    url_encode_component(bare_host),
                    url_encode_component(pw)
                );
                if is_v1 {
                    uri.push_str("&mode=csqtt_v1");
                }
                if !obfs.is_empty() {
                    uri.push_str("&obfs=");
                    uri.push_str(&obfs);
                }
                uri.push('#');
                uri.push_str(&encoded_label);
                uri
            }
        }
        "awg" | "wireguard" => {
            let ver = srv.awg_version.trim();
            let allow_v3 = ver == "3.0" || ver == "3.1" || ver.is_empty();
            let allow_v31 = ver == "3.1" || ver.is_empty();
            let hpk = srv.awg_header_protection_key.trim();
            let has_hpk = allow_v3 && !hpk.is_empty();
            let bump_s = |val: u16| if has_hpk && val < 12 { 20 } else { val };

            let mut extra = String::new();
            let s3_eff = bump_s(srv.awg_s3);
            let s4_eff = bump_s(srv.awg_s4);
            if s3_eff > 0 {
                extra.push_str(&format!("&s3={s3_eff}"));
            }
            if s4_eff > 0 {
                extra.push_str(&format!("&s4={s4_eff}"));
            }
            for (k, v) in [
                ("i1", &srv.awg_i1),
                ("i2", &srv.awg_i2),
                ("i3", &srv.awg_i3),
                ("i4", &srv.awg_i4),
                ("i5", &srv.awg_i5),
                ("j1", &srv.awg_j1),
                ("j2", &srv.awg_j2),
                ("j3", &srv.awg_j3),
            ] {
                if !v.trim().is_empty() {
                    extra.push_str(&format!("&{k}={}", v.trim()));
                }
            }
            if srv.awg_itime > 0 {
                extra.push_str(&format!("&itime={}", srv.awg_itime));
            }
            if allow_v3 {
                if has_hpk {
                    extra.push_str(&format!("&header_protection_key={hpk}"));
                }
                let cpa = srv.awg_content_padding_addition.trim();
                if !cpa.is_empty() && cpa != "0" {
                    extra.push_str(&format!("&content_padding_addition={cpa}"));
                }
                if srv.awg_random_trailers {
                    extra.push_str("&random_trailers=1");
                }
                if srv.awg_disable_cookies {
                    extra.push_str("&disable_cookies=1");
                }
            }
            if allow_v31 {
                for (k, v) in [
                    ("rekey_after_time", &srv.awg_rekey_after_time),
                    ("rekey_timeout", &srv.awg_rekey_timeout),
                    ("reject_after_time", &srv.awg_reject_after_time),
                    ("keepalive_timeout", &srv.awg_keepalive_timeout),
                    ("max_handshake_attempts", &srv.awg_max_handshake_attempts),
                ] {
                    let t = v.trim();
                    if !t.is_empty() && t != "0" {
                        extra.push_str(&format!("&{k}={t}"));
                    }
                }
            }
            fn awg_header_or<'a>(raw: &'a str, def: &'a str) -> &'a str {
                let t = raw.trim();
                if t.is_empty() { def } else { t }
            }
            format!(
                "awg://{}@{host}:{port}?publickey={}&address={}&jc={}&jmin={}&jmax={}&s1={}&s2={}&h1={}&h2={}&h3={}&h4={}{extra}#{label}",
                srv.awg_client_private_key,
                srv.awg_server_public_key,
                if srv.awg_client_address.is_empty() {
                    "10.8.0.2/32"
                } else {
                    &srv.awg_client_address
                },
                srv.awg_jc,
                srv.awg_jmin,
                srv.awg_jmax,
                bump_s(srv.awg_s1),
                bump_s(srv.awg_s2),
                awg_header_or(&srv.awg_h1, "1"),
                awg_header_or(&srv.awg_h2, "2"),
                awg_header_or(&srv.awg_h3, "3"),
                awg_header_or(&srv.awg_h4, "4")
            )
        }
        "mtproto" => {
            format!(
                "tg://proxy?server={bare_host}&port={port}&secret={}",
                srv.mtproto_secret
            )
        }
        "socks" => {
            if srv.server_username.is_empty() {
                format!("socks5://{host}:{port}#{label}")
            } else {
                format!(
                    "socks5://{}:{}@{host}:{port}#{label}",
                    srv.server_username, srv.password
                )
            }
        }
        "http" | "mixed" => {
            let scheme = if srv.security == "tls" {
                "https"
            } else {
                "http"
            };
            if srv.server_username.is_empty() {
                format!("{scheme}://{host}:{port}#{label}")
            } else {
                format!(
                    "{scheme}://{}:{}@{host}:{port}#{label}",
                    srv.server_username, srv.password
                )
            }
        }
        _ => format!(
            "{}://{user_or_label}:{}@{host}:{port}#{label}",
            srv.protocol, srv.password
        ),
    }
}

/// Build an AmneziaWG / WireGuard `.conf` file for a router-hosted `InboundServer`.
#[cfg(feature = "server-inbounds")]
pub fn build_server_wg_conf(srv: &InboundServer, host_override: Option<&str>) -> String {
    let raw_host = host_override
        .filter(|h| !h.trim().is_empty())
        .map(str::trim)
        .unwrap_or_else(|| {
            if srv.public_host.is_empty() {
                "localhost"
            } else {
                srv.public_host.trim()
            }
        });
    let bare_host = extract_host_only(raw_host);
    let host_clean = if bare_host.is_empty() {
        "localhost"
    } else {
        bare_host.as_str()
    };
    let endpoint_host = format_uri_host_only(host_clean);
    let mut lines = vec![
        "[Interface]".to_string(),
        format!("PrivateKey = {}", srv.awg_client_private_key),
        format!(
            "Address = {}",
            if srv.awg_client_address.is_empty() {
                "10.8.0.2/32"
            } else {
                &srv.awg_client_address
            }
        ),
        format!(
            "DNS = {}",
            if srv.awg_dns.is_empty() {
                "1.1.1.1"
            } else {
                &srv.awg_dns
            }
        ),
        format!("MTU = {}", srv.awg_mtu.max(1280)),
    ];
    let ver = srv.awg_version.trim();
    let allow_v3 = ver == "3.0" || ver == "3.1" || ver.is_empty();
    let allow_v31 = ver == "3.1" || ver.is_empty();
    let hpk = srv.awg_header_protection_key.trim();
    let has_hpk = allow_v3 && is_valid_non_zero_awg_hpk(hpk);
    let cpa = srv.awg_content_padding_addition.trim();
    let has_cpa = allow_v3 && !cpa.is_empty() && cpa != "0";
    let has_v31_timers = allow_v31
        && [
            &srv.awg_rekey_after_time,
            &srv.awg_rekey_timeout,
            &srv.awg_reject_after_time,
            &srv.awg_keepalive_timeout,
            &srv.awg_max_handshake_attempts,
        ]
        .iter()
        .any(|s| !s.trim().is_empty() && s.trim() != "0");
    let has_tags = [
        &srv.awg_i1,
        &srv.awg_i2,
        &srv.awg_i3,
        &srv.awg_i4,
        &srv.awg_i5,
        &srv.awg_j1,
        &srv.awg_j2,
        &srv.awg_j3,
    ]
    .iter()
    .any(|s| !s.trim().is_empty());
    let has_awg_block = srv.awg_jc > 0
        || srv.awg_jmin > 0
        || srv.awg_jmax > 0
        || srv.awg_s1 > 0
        || srv.awg_s2 > 0
        || srv.awg_s3 > 0
        || srv.awg_s4 > 0
        || srv.awg_itime > 0
        || has_tags
        || has_hpk
        || has_cpa
        || (allow_v31 && (srv.awg_random_trailers || srv.awg_disable_cookies))
        || has_v31_timers;
    if srv.protocol == "awg" && has_awg_block {
        let bump_s = |val: u16| if has_hpk && val < 12 { 20 } else { val };

        if srv.awg_jc > 0 || srv.awg_jmin > 0 || srv.awg_jmax > 0 {
            lines.push(format!("Jc = {}", srv.awg_jc));
            lines.push(format!("Jmin = {}", srv.awg_jmin));
            lines.push(format!("Jmax = {}", srv.awg_jmax));
        }
        let s1_eff = bump_s(srv.awg_s1);
        let s2_eff = bump_s(srv.awg_s2);
        let s3_eff = bump_s(srv.awg_s3);
        let s4_eff = bump_s(srv.awg_s4);
        if s1_eff > 0 || srv.awg_jc > 0 {
            lines.push(format!("S1 = {s1_eff}"));
        }
        if s2_eff > 0 || srv.awg_jc > 0 {
            lines.push(format!("S2 = {s2_eff}"));
        }
        if s3_eff > 0 {
            lines.push(format!("S3 = {s3_eff}"));
        }
        if s4_eff > 0 {
            lines.push(format!("S4 = {s4_eff}"));
        }
        for (h_key, h_raw, h_def) in [
            ("H1", &srv.awg_h1, "1"),
            ("H2", &srv.awg_h2, "2"),
            ("H3", &srv.awg_h3, "3"),
            ("H4", &srv.awg_h4, "4"),
        ] {
            let trimmed = h_raw.trim();
            if !trimmed.is_empty() && trimmed != "0" {
                lines.push(format!("{h_key} = {trimmed}"));
            } else if srv.awg_jc > 0 {
                lines.push(format!("{h_key} = {h_def}"));
            }
        }
        for (k, v) in [
            ("I1", &srv.awg_i1),
            ("I2", &srv.awg_i2),
            ("I3", &srv.awg_i3),
            ("I4", &srv.awg_i4),
            ("I5", &srv.awg_i5),
        ] {
            if !v.trim().is_empty() {
                lines.push(format!("{k} = {}", v.trim()));
            }
        }
        if allow_v3 {
            if has_hpk {
                lines.push(format!("HeaderProtectionKey = {hpk}"));
            }
            if has_cpa {
                lines.push(format!("ContentPaddingAddition = {cpa}"));
            }
        }
        if allow_v31 {
            if srv.awg_random_trailers {
                lines.push("RandomTrailers = on".to_string());
            }
            if srv.awg_disable_cookies {
                lines.push("DisableCookies = on".to_string());
            }
            for (conf_key, raw) in [
                ("RekeyAfterTime", &srv.awg_rekey_after_time),
                ("RekeyTimeout", &srv.awg_rekey_timeout),
                ("RejectAfterTime", &srv.awg_reject_after_time),
                ("KeepaliveTimeout", &srv.awg_keepalive_timeout),
                ("MaxHandshakeAttempts", &srv.awg_max_handshake_attempts),
            ] {
                let t = raw.trim();
                if !t.is_empty() && t != "0" {
                    lines.push(format!("{conf_key} = {t}"));
                }
            }
        }
    }
    lines.push(String::new());
    lines.push("[Peer]".to_string());
    lines.push(format!("PublicKey = {}", srv.awg_server_public_key));
    if !srv.awg_preshared_key.is_empty() {
        lines.push(format!("PresharedKey = {}", srv.awg_preshared_key));
    }
    lines.push(format!(
        "Endpoint = {endpoint_host}:{}",
        srv.effective_public_port()
    ));
    lines.push("AllowedIPs = 0.0.0.0/0, ::/0".to_string());
    lines.push(format!(
        "PersistentKeepalive = {}",
        srv.awg_keepalive.max(25)
    ));
    lines.join("\n")
}

/// Build an AmneziaWG / WireGuard `.conf` file scoped to a specific managed `InboundClient` peer.
/// Returns an empty string when the peer only supplied a public key without a stored private key.
#[cfg(feature = "server-inbounds")]
pub fn build_client_wg_conf(
    srv: &InboundServer,
    client: &InboundClient,
    host_override: Option<&str>,
) -> String {
    let priv_key = client.wg_private_key.trim();
    if priv_key.is_empty() {
        return String::new();
    }
    let mut scoped = srv.clone();
    scoped.awg_client_private_key = priv_key.to_string();
    if !client.wg_client_ip.trim().is_empty() {
        scoped.awg_client_address = client.wg_client_ip.trim().to_string();
    }
    build_server_wg_conf(&scoped, host_override)
}

#[cfg(feature = "server-inbounds")]
fn scope_server_for_client(srv: &InboundServer, client: &InboundClient) -> InboundServer {
    let mut scoped = srv.clone();
    let cname = if client.name.trim().is_empty() {
        client.id.trim()
    } else {
        client.name.trim()
    };
    if !cname.is_empty() {
        scoped.label = format!("{} ({cname})", srv.label);
        scoped.server_username = cname.to_string();
    }
    if !client.uuid.trim().is_empty() {
        scoped.server_uuid = client.uuid.trim().to_string();
        scoped.tewfai_uuid = client.uuid.trim().to_string();
    }
    if !client.password.is_empty() {
        scoped.password = client.password.clone();
        scoped.tewfai_password = client.password.clone();
    }
    if !client.flow.trim().is_empty() {
        scoped.vless_flow = client.flow.trim().to_string();
    }
    if !client.wg_private_key.trim().is_empty() {
        scoped.awg_client_private_key = client.wg_private_key.trim().to_string();
    }
    if !client.wg_client_ip.trim().is_empty() {
        scoped.awg_client_address = client.wg_client_ip.trim().to_string();
    }
    scoped
}

#[cfg(feature = "server-inbounds")]
fn router_sub_server_for_server(
    srv: &InboundServer,
    fallback_host: Option<&str>,
) -> Option<(InboundServer, Option<String>)> {
    let host_for_srv = if srv.public_host.trim().is_empty() {
        fallback_host.map(String::from)
    } else {
        None
    };
    let active = active_inbound_clients(srv);
    if srv.clients_managed && !active.is_empty() {
        return match active.as_slice() {
            [single] => Some((scope_server_for_client(srv, single), host_for_srv)),
            _ => None,
        };
    }
    if active.len() == 1 && srv.password.trim().is_empty() && srv.server_uuid.trim().is_empty() {
        return Some((scope_server_for_client(srv, active[0]), host_for_srv));
    }
    Some((srv.clone(), host_for_srv))
}

#[cfg(feature = "server-inbounds")]
fn inbound_server_to_client_outbound_json(
    srv: &InboundServer,
    host_override: Option<&str>,
) -> Option<(String, String, String, u16, Value)> {
    let raw_host = host_override
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| {
            if srv.public_host.trim().is_empty() {
                "localhost"
            } else {
                srv.public_host.trim()
            }
        });
    let bare_host_owned = extract_host_only(raw_host);
    let bare_host = if bare_host_owned.is_empty() {
        "localhost"
    } else {
        bare_host_owned.as_str()
    };
    let port = srv.effective_public_port();
    let tag = srv.label.clone();
    let sni = if srv.tls_server_name.is_empty() {
        bare_host
    } else {
        &srv.tls_server_name
    };
    let user_or_label = if srv.server_username.is_empty() {
        srv.label.as_str()
    } else {
        &srv.server_username
    };

    let (proto, mut obj) = match srv.protocol.as_str() {
        "vless" => {
            let mut m = json_obj_typed("vless", &tag);
            m.set_val("server", json!(bare_host));
            m.set_val("server_port", json!(port));
            m.set_val("uuid", json!(srv.server_uuid));
            let tr_lc = if srv.transport.is_empty() {
                "tcp".to_string()
            } else {
                srv.transport.to_ascii_lowercase()
            };
            let effective_host = {
                let direct = srv.transport_host.trim();
                if !direct.is_empty() {
                    Some(direct)
                } else {
                    srv.transport_hosts
                        .iter()
                        .map(|h| h.trim())
                        .find(|h| !h.is_empty())
                }
            };
            if srv.security == "reality" {
                if !srv.vless_flow.is_empty() && srv.vless_flow != "none" {
                    m.set_val("flow", json!(srv.vless_flow));
                }
                let sid = srv
                    .reality_short_id
                    .split([',', ' ', '\t', '\n', '\r'])
                    .map(str::trim)
                    .find(|s| !s.is_empty())
                    .unwrap_or("");
                let fp = if srv.client_fingerprint.is_empty() {
                    "chrome"
                } else {
                    &srv.client_fingerprint
                };
                m.set_val(
                    "tls",
                    json!({
                        "enabled": true,
                        "server_name": sni,
                        "utls": { "enabled": true, "fingerprint": fp },
                        "reality": {
                            "enabled": true,
                            "public_key": srv.reality_public_key,
                            "short_id": sid
                        }
                    }),
                );
            } else if !matches!(tr_lc.as_str(), "kcp" | "mkcp") || server_requires_tls(srv) {
                let mut tls = json!({
                    "enabled": true,
                    "server_name": sni,
                    "insecure": true
                });
                let clean_alpn: Vec<&str> = srv
                    .tls_alpn
                    .iter()
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .collect();
                if !clean_alpn.is_empty()
                    && let Some(tm) = tls.as_object_mut()
                {
                    tm.set_val("alpn", json!(clean_alpn));
                }
                m.set_val("tls", tls);
            }
            match tr_lc.as_str() {
                "xhttp" | "splithttp" => {
                    let path = if srv.transport_path.trim().is_empty() {
                        "/"
                    } else {
                        srv.transport_path.trim()
                    };
                    let mode = if srv.transport_xhttp_mode.trim().is_empty() {
                        "auto"
                    } else {
                        srv.transport_xhttp_mode.trim()
                    };
                    let mut tr = json!({ "type": "xhttp", "path": path, "mode": mode });
                    if let Some(h) = effective_host
                        && let Some(tm) = tr.as_object_mut()
                    {
                        tm.set_val("host", json!(h));
                    }
                    m.set_val("transport", tr);
                }
                "ws" | "httpupgrade" | "http" | "h2" => {
                    let mut tr = Map::new();
                    tr.set_str("type", if tr_lc == "h2" { "http" } else { &tr_lc });
                    if !srv.transport_path.trim().is_empty() {
                        tr.set_val("path", json!(srv.transport_path.trim()));
                    }
                    if let Some(h) = effective_host {
                        if tr_lc == "ws" {
                            tr.set_val("headers", json!({ "Host": h }));
                        } else {
                            tr.set_val("host", json!(h));
                        }
                    }
                    m.set_val("transport", Value::Object(tr));
                }
                "grpc" => {
                    let mut tr = Map::new();
                    tr.set_str("type", "grpc");
                    if !srv.transport_service_name.trim().is_empty() {
                        tr.set_val("service_name", json!(srv.transport_service_name.trim()));
                    }
                    m.set_val("transport", Value::Object(tr));
                }
                "kcp" | "mkcp" => {
                    let mut tr = Map::new();
                    tr.set_str("type", "kcp");
                    if !srv.kcp_header_type.trim().is_empty()
                        && !srv.kcp_header_type.eq_ignore_ascii_case("none")
                    {
                        tr.set_val("header_type", json!(srv.kcp_header_type.trim()));
                    }
                    if !srv.kcp_seed.trim().is_empty() {
                        tr.set_val("seed", json!(srv.kcp_seed.trim()));
                    }
                    m.set_val("transport", Value::Object(tr));
                }
                _ => {}
            }
            ("vless".to_string(), m)
        }
        "vmess" => {
            let mut m = json_obj_typed("vmess", &tag);
            m.set_val("server", json!(bare_host));
            m.set_val("server_port", json!(port));
            m.set_val("uuid", json!(srv.server_uuid));
            m.set_val("security", json!("auto"));
            m.set_val("alter_id", json!(srv.vmess_alter_id));
            if srv.security == "tls" {
                m.set_val("tls", json!({ "enabled": true, "server_name": sni }));
            }
            ("vmess".to_string(), m)
        }
        "trojan" => {
            let mut m = json_obj_typed("trojan", &tag);
            m.set_val("server", json!(bare_host));
            m.set_val("server_port", json!(port));
            m.set_val("password", json!(srv.password));
            m.set_val(
                "tls",
                json!({ "enabled": true, "server_name": sni, "insecure": true }),
            );
            ("trojan".to_string(), m)
        }
        "shadowsocks" | "ss" => {
            let mut m = json_obj_typed("shadowsocks", &tag);
            m.set_val("server", json!(bare_host));
            m.set_val("server_port", json!(port));
            m.set_val(
                "method",
                json!(if srv.method.is_empty() {
                    "aes-128-gcm"
                } else {
                    &srv.method
                }),
            );
            m.set_val("password", json!(srv.password));
            if !srv.plugin.trim().is_empty() {
                m.set_val("plugin", json!(srv.plugin.trim()));
                if !srv.plugin_opts.trim().is_empty() {
                    m.set_val("plugin_opts", json!(srv.plugin_opts.trim()));
                }
            }
            ("shadowsocks".to_string(), m)
        }
        "hysteria2" => {
            let mut m = json_obj_typed("hysteria2", &tag);
            m.set_val("server", json!(bare_host));
            m.set_val("server_port", json!(port));
            m.set_val("password", json!(srv.password));
            m.set_val(
                "tls",
                json!({ "enabled": true, "server_name": sni, "insecure": true }),
            );
            if !srv.hysteria2_obfs_type.is_empty() && !srv.hysteria2_obfs_password.is_empty() {
                m.set_val(
                    "obfs",
                    json!({
                        "type": srv.hysteria2_obfs_type,
                        "password": srv.hysteria2_obfs_password
                    }),
                );
            }
            ("hysteria2".to_string(), m)
        }
        "tuic" => {
            let mut m = json_obj_typed("tuic", &tag);
            m.set_val("server", json!(bare_host));
            m.set_val("server_port", json!(port));
            m.set_val("uuid", json!(srv.server_uuid));
            m.set_val("password", json!(srv.password));
            m.set_val(
                "congestion_control",
                json!(if srv.tuic_congestion_control.is_empty() {
                    "bbr"
                } else {
                    &srv.tuic_congestion_control
                }),
            );
            m.set_val(
                "tls",
                json!({
                    "enabled": true,
                    "server_name": sni,
                    "alpn": ["h3"],
                    "insecure": true
                }),
            );
            ("tuic".to_string(), m)
        }
        "anytls" => {
            let mut m = json_obj_typed("anytls", &tag);
            m.set_val("server", json!(bare_host));
            m.set_val("server_port", json!(port));
            m.set_val("password", json!(srv.password));
            m.set_val(
                "tls",
                json!({ "enabled": true, "server_name": sni, "insecure": true }),
            );
            ("anytls".to_string(), m)
        }
        "shadowtls" => {
            let handshake_sni = if srv.shadowtls_handshake_server.is_empty() {
                sni
            } else {
                &srv.shadowtls_handshake_server
            };
            let mut m = json_obj_typed("shadowtls", &tag);
            m.set_val("server", json!(bare_host));
            m.set_val("server_port", json!(port));
            m.set_val("version", json!(srv.shadowtls_version.max(3)));
            m.set_val("password", json!(srv.password));
            m.set_val(
                "tls",
                json!({ "enabled": true, "server_name": handshake_sni }),
            );
            ("shadowtls".to_string(), m)
        }
        "naive" => {
            let mut m = json_obj_typed("naive", &tag);
            m.set_val("server", json!(bare_host));
            m.set_val("server_port", json!(port));
            m.set_val("username", json!(user_or_label));
            m.set_val("password", json!(srv.password));
            if !sni.is_empty() {
                m.set_val("tls", json!({ "enabled": true, "server_name": sni }));
            }
            ("naive".to_string(), m)
        }
        "mieru" => {
            let transport = if srv.mieru_transport.trim().eq_ignore_ascii_case("UDP") {
                "UDP"
            } else {
                "TCP"
            };
            let mut m = json_obj_typed("mieru", &tag);
            m.set_val("server", json!(bare_host));
            m.set_val("username", json!(user_or_label));
            m.set_val("password", json!(srv.password));
            m.set_val("transport", json!(transport));
            let mut port_specs: Vec<String> = Vec::new();
            if srv.public_port == 0 && !srv.listen_port_range.trim().is_empty() {
                for tok in srv
                    .listen_port_range
                    .split(|c: char| c == ',' || c.is_whitespace())
                {
                    let norm = tok.trim().replace(':', "-");
                    if !norm.is_empty() {
                        port_specs.push(norm);
                    }
                }
            }
            if !port_specs.is_empty() {
                m.set_val("server_ports", json!(port_specs));
            } else if port > 0 {
                m.set_val("server_port", json!(port));
            }
            ("mieru".to_string(), m)
        }
        "fptn" => {
            let mut m = json_obj_typed("fptn", &tag);
            m.set_val("server", json!(bare_host));
            m.set_val("server_port", json!(port));
            m.set_val("username", json!(user_or_label));
            m.set_val("password", json!(srv.password));
            if !sni.is_empty() {
                m.set_val("sni", json!(sni));
            }
            ("fptn".to_string(), m)
        }
        "trusttunnel" => {
            let mut m = json_obj_typed("trusttunnel", &tag);
            m.set_val("server", json!(bare_host));
            m.set_val("server_port", json!(port));
            m.set_val("username", json!(user_or_label));
            m.set_val("password", json!(srv.password));
            if srv.trusttunnel_quic {
                m.set_bool("quic", true);
            }
            if !sni.is_empty() {
                m.set_val("tls", json!({ "enabled": true, "server_name": sni }));
            }
            ("trusttunnel".to_string(), m)
        }
        "snell" => {
            let mut m = json_obj_typed("snell", &tag);
            m.set_val("server", json!(bare_host));
            m.set_val("server_port", json!(port));
            m.set_val("psk", json!(srv.password));
            m.set_val("version", json!(4));
            ("snell".to_string(), m)
        }
        "masque" => {
            let mut m = json_obj_typed("masque", &tag);
            m.set_val("server", json!(bare_host));
            m.set_val("server_port", json!(port));
            m.set_val("mtu", json!(srv.masque_mtu.max(1400)));
            m.set_val("tls", json!({ "enabled": true, "server_name": sni }));
            ("masque".to_string(), m)
        }
        "awg" | "wireguard" => {
            let mut m = json_obj_typed("wireguard", &tag);
            m.set_val("server", json!(bare_host));
            m.set_val("server_port", json!(port));
            m.set_val("private_key", json!(srv.awg_client_private_key));
            m.set_val("peer_public_key", json!(srv.awg_server_public_key));
            let addr = if srv.awg_client_address.is_empty() {
                "10.8.0.2/32"
            } else {
                &srv.awg_client_address
            };
            m.set_val(
                "local_address",
                json!(normalize_wg_local_addresses(
                    &[addr.to_string()],
                    "10.8.0.2/32"
                )),
            );
            if srv.protocol == "awg" {
                let ver = srv.awg_version.trim();
                let allow_v3 = ver == "3.0" || ver == "3.1" || ver.is_empty();
                let hpk = srv.awg_header_protection_key.trim();
                let has_hpk = allow_v3 && !hpk.is_empty();
                let bump_s = |val: u16| if has_hpk && val < 12 { 20 } else { val };
                if srv.awg_jc > 0 {
                    m.set_val("jc", json!(srv.awg_jc));
                }
                if srv.awg_jmin > 0 {
                    m.set_val("jmin", json!(srv.awg_jmin));
                }
                if srv.awg_jmax > 0 {
                    m.set_val("jmax", json!(srv.awg_jmax));
                }
                for (k, v) in [
                    ("s1", bump_s(srv.awg_s1)),
                    ("s2", bump_s(srv.awg_s2)),
                    ("s3", bump_s(srv.awg_s3)),
                    ("s4", bump_s(srv.awg_s4)),
                ] {
                    if v > 0 {
                        m.set_val(k, json!(v));
                    }
                }
                for (k, raw, def) in [
                    ("h1", &srv.awg_h1, "1"),
                    ("h2", &srv.awg_h2, "2"),
                    ("h3", &srv.awg_h3, "3"),
                    ("h4", &srv.awg_h4, "4"),
                ] {
                    let t = if raw.trim().is_empty() {
                        def
                    } else {
                        raw.trim()
                    };
                    if let Some(hv) = parse_awg_h_value(t) {
                        m.set_val(k, hv);
                    }
                }
                if has_hpk {
                    m.set_val("header_protection_key", json!(hpk));
                }
            }
            ("wireguard".to_string(), m)
        }
        "socks" => {
            let mut m = json_obj_typed("socks", &tag);
            m.set_val("server", json!(bare_host));
            m.set_val("server_port", json!(port));
            if !srv.server_username.is_empty() {
                m.set_val("username", json!(srv.server_username));
                m.set_val("password", json!(srv.password));
            }
            ("socks".to_string(), m)
        }
        "http" | "mixed" => {
            let mut m = json_obj_typed("http", &tag);
            m.set_val("server", json!(bare_host));
            m.set_val("server_port", json!(port));
            if !srv.server_username.is_empty() {
                m.set_val("username", json!(srv.server_username));
                m.set_val("password", json!(srv.password));
            }
            if srv.security == "tls" {
                m.set_val("tls", json!({ "enabled": true, "server_name": sni }));
            }
            ("http".to_string(), m)
        }
        "mtproto" => return None,
        other => {
            let mut m = json_obj_typed(other, &tag);
            m.set_val("server", json!(bare_host));
            m.set_val("server_port", json!(port));
            if !srv.password.is_empty() {
                m.set_val("password", json!(srv.password));
            }
            (other.to_string(), m)
        }
    };
    obj.set_str("tag", &tag);
    Some((tag, proto, bare_host.to_string(), port, Value::Object(obj)))
}

/// Build the router's universal subscription payload (`/sub/:token`) across all enabled `InboundServer`s.
/// Supports formats/apps: `raw`/`plain`, `base64`, `happ`, `v2rayng`, `streisand`, `hiddify`, `clash`, `tachyon`, `json`, `amnezia`, `wireguard`.
#[cfg(feature = "server-inbounds")]
pub fn build_router_subscription_payload(
    store: &RouterStoreData,
    host_override: Option<&str>,
    format: &str,
) -> String {
    let effective_host = host_override
        .map(str::trim)
        .filter(|h| is_usable_external_sub_host(h))
        .or_else(|| {
            let sub_host = store.settings.server_subscription_host.trim();
            is_usable_external_sub_host(sub_host).then_some(sub_host)
        })
        .or_else(|| host_override.map(str::trim).filter(|h| !h.is_empty()));

    let fmt = format.trim().to_ascii_lowercase();
    let selected_only = store
        .settings
        .server_subscription_mode
        .trim()
        .eq_ignore_ascii_case("selected");
    let enabled_servers: Vec<&InboundServer> = store
        .servers
        .iter()
        .filter(|s| {
            s.enabled
                && (!selected_only
                    || store
                        .settings
                        .server_subscription_servers
                        .iter()
                        .any(|id| id == &s.id))
        })
        .collect();

    if matches!(fmt.as_str(), "wireguard" | "amnezia" | "conf" | "wg")
        && let Some(wg_srv) = enabled_servers
            .iter()
            .find(|s| s.protocol == "awg" || s.protocol == "wireguard")
            .or_else(|| enabled_servers.first())
    {
        let host_for_wg = if wg_srv.public_host.trim().is_empty() {
            effective_host
        } else {
            None
        };
        let active = active_inbound_clients(wg_srv);
        if wg_srv.clients_managed && active.len() == 1 {
            return build_client_wg_conf(wg_srv, active[0], host_for_wg);
        }
        return build_server_wg_conf(wg_srv, host_for_wg);
    }

    let sub_servers: Vec<(InboundServer, Option<String>)> = enabled_servers
        .iter()
        .filter_map(|s| router_sub_server_for_server(s, effective_host))
        .collect();

    if fmt == "clash" || fmt == "yaml" {
        let mut yaml = String::from(
            "mixed-port: 7890\nallow-lan: true\nmode: rule\nlog-level: info\nproxies:\n",
        );
        let mut names = Vec::new();
        for (srv, host_opt) in &sub_servers {
            if let Some((tag, proto, server, port, _)) =
                inbound_server_to_client_outbound_json(srv, host_opt.as_deref())
            {
                let safe_tag = tag.replace('"', "");
                names.push(format!("  - \"{safe_tag}\""));
                yaml.push_str(&format!(
                    "  - name: \"{safe_tag}\"\n    type: {proto}\n    server: {server}\n    port: {port}\n    udp: true\n"
                ));
            }
        }
        yaml.push_str(
            "proxy-groups:\n  - name: \"Tachyon Router\"\n    type: select\n    proxies:\n",
        );
        for n in names {
            yaml.push_str(&format!("    {n}\n"));
        }
        yaml.push_str("rules:\n  - MATCH,Tachyon Router\n");
        return yaml;
    }

    if fmt == "json" || fmt == "tachyon" || fmt == "hiddify" {
        let mut outs = Vec::new();
        let mut tags = Vec::new();
        for (srv, host_opt) in &sub_servers {
            if let Some((tag, _, _, _, out_json)) =
                inbound_server_to_client_outbound_json(srv, host_opt.as_deref())
            {
                tags.push(tag);
                outs.push(out_json);
            }
        }
        outs.insert(
            0,
            json!({
                "type": "selector",
                "tag": "proxy",
                "outbounds": tags
            }),
        );
        outs.push(json!({"type": "direct", "tag": "direct"}));
        return serde_json::to_string_pretty(&json!({
            "outbounds": outs,
            "route": { "final": "proxy" }
        }))
        .unwrap_or_default();
    }

    let uris: Vec<String> = sub_servers
        .iter()
        .map(|(s, h)| build_server_share_uri(s, h.as_deref()))
        .collect();
    let plain = uris.join("\n");
    if fmt == "plain" || fmt == "raw" {
        plain
    } else {
        B64_STD.encode(plain.as_bytes())
    }
}

#[cfg(feature = "server-inbounds")]
pub fn build_client_share_uri(
    srv: &InboundServer,
    client: &InboundClient,
    host_override: Option<&str>,
) -> String {
    let scoped = scope_server_for_client(srv, client);
    build_server_share_uri(&scoped, host_override)
}

#[cfg(feature = "server-inbounds")]
pub fn build_client_subscription_payload(
    store: &RouterStoreData,
    client_sub_id: &str,
    host_override: Option<&str>,
    format: &str,
) -> Option<String> {
    let sub_target = client_sub_id.trim();
    if sub_target.is_empty() {
        return None;
    }
    let effective_host = host_override
        .map(str::trim)
        .filter(|h| is_usable_external_sub_host(h))
        .or_else(|| {
            let sub_host = store.settings.server_subscription_host.trim();
            is_usable_external_sub_host(sub_host).then_some(sub_host)
        })
        .or_else(|| host_override.map(str::trim).filter(|h| !h.is_empty()));

    let mut matches: Vec<(&InboundServer, &InboundClient)> = Vec::new();
    for srv in store.servers.iter().filter(|s| s.enabled) {
        for client in active_inbound_clients(srv) {
            if !client.sub_id.trim().is_empty()
                && constant_time_eq_ascii(client.sub_id.trim(), sub_target)
            {
                matches.push((srv, client));
            }
        }
    }
    if matches.is_empty() {
        return None;
    }

    let fmt = format.trim().to_ascii_lowercase();
    if matches!(fmt.as_str(), "wireguard" | "amnezia" | "conf" | "wg")
        && let Some((wg_srv, wg_cli)) = matches
            .iter()
            .find(|(s, _)| s.protocol == "awg" || s.protocol == "wireguard")
    {
        let mut scoped = (*wg_srv).clone();
        if !wg_cli.wg_private_key.trim().is_empty() {
            scoped.awg_client_private_key = wg_cli.wg_private_key.trim().to_string();
        }
        if !wg_cli.wg_client_ip.trim().is_empty() {
            scoped.awg_client_address = wg_cli.wg_client_ip.trim().to_string();
        }
        let host_for_wg = if wg_srv.public_host.trim().is_empty() {
            effective_host
        } else {
            None
        };
        return Some(build_server_wg_conf(&scoped, host_for_wg));
    }

    let uris: Vec<String> = matches
        .iter()
        .map(|(srv, cli)| {
            let host_for_srv = if srv.public_host.trim().is_empty() {
                effective_host
            } else {
                None
            };
            build_client_share_uri(srv, cli, host_for_srv)
        })
        .collect();
    let plain = uris.join("\n");
    if fmt == "plain" || fmt == "raw" {
        Some(plain)
    } else if fmt == "json" || fmt == "tachyon" || fmt == "hiddify" {
        let mut outs = Vec::new();
        let mut tags = Vec::new();
        for (srv, cli) in &matches {
            let host_for_srv = if srv.public_host.trim().is_empty() {
                effective_host
            } else {
                None
            };
            let scoped = scope_server_for_client(srv, cli);
            if let Some((tag, _, _, _, out_json)) =
                inbound_server_to_client_outbound_json(&scoped, host_for_srv)
            {
                tags.push(tag);
                outs.push(out_json);
            }
        }
        outs.insert(
            0,
            json!({
                "type": "selector",
                "tag": "proxy",
                "outbounds": tags
            }),
        );
        outs.push(json!({"type": "direct", "tag": "direct"}));
        Some(
            serde_json::to_string_pretty(&json!({
                "outbounds": outs,
                "route": { "final": "proxy" }
            }))
            .unwrap_or_default(),
        )
    } else {
        Some(B64_STD.encode(plain.as_bytes()))
    }
}

#[cfg(feature = "server-inbounds")]
pub(super) fn constant_time_eq_ascii(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.as_bytes().iter().zip(b.as_bytes().iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(feature = "parental")]
pub(super) fn format_schedule_time_window(days: &[String], start: &str, end: &str) -> String {
    let range = format!("{start}-{end}");
    if days.is_empty() {
        return range;
    }
    let short_days: Vec<&str> = days
        .iter()
        .map(|d| match d.to_ascii_lowercase().as_str() {
            "monday" | "mon" => "mon",
            "tuesday" | "tue" => "tue",
            "wednesday" | "wed" => "wed",
            "thursday" | "thu" => "thu",
            "friday" | "fri" => "fri",
            "saturday" | "sat" => "sat",
            "sunday" | "sun" => "sun",
            _ => "mon",
        })
        .collect();
    format!("{} {}", short_days.join(","), range)
}

#[cfg(all(test, feature = "server-inbounds"))]
mod bug002_config_gen_tests {
    use super::*;

    #[test]
    fn test_mtproto_inbound_multibyte_secret_no_panic() {
        let mut store = RouterStoreData::factory_defaults();
        let bad_secret = format!("ee{}ю", "a".repeat(31));
        store.servers.push(crate::store::InboundServer {
            id: "srv_mtp_utf8".to_string(),
            enabled: true,
            label: "MTP UTF8".to_string(),
            protocol: "mtproto".to_string(),
            listen: "0.0.0.0".to_string(),
            listen_port: 8443,
            mtproto_secret: bad_secret.clone(),
            ..Default::default()
        });
        let cfg = compile_core_config(&store).expect("compile mtproto with multibyte secret");
        let inbounds = cfg["inbounds"].as_array().expect("inbounds array");
        let mtp = inbounds
            .iter()
            .find(|i| i["type"] == "mtproto")
            .expect("mtproto inbound");
        assert_eq!(mtp["users"][0]["secret"], bad_secret);
    }

    #[test]
    fn legacy_190_inbounds_import_compile_and_ui_roundtrip() {
        let legacy_uci = r#"
config settings 'settings'
	option proxy_mode 'tproxy'

config server 'vless_rel_19'
	option enabled '1'
	option label 'Legacy VLESS Reality'
	option protocol 'vless'
	option listen_port '443'
	option server_uuid '11111111-2222-4333-8444-555555555555'
	option vless_flow 'xtls-rprx-vision'
	option tls_server_name 'www.microsoft.com'
	option reality_handshake_server 'www.microsoft.com'
	option reality_handshake_server_port '8443'
	option reality_private_key '4G0bB8r1sX2pQ9mW3nL5kJ7hV6cT1xZ8yF4aD0eR2kE'
	option reality_public_key 'PUBKEY123'
	list reality_short_id '5a'
	list reality_short_id '6b'
	option reality_max_time_difference '2m'
	option transport 'raw'

config server 'vless_xhttp_19'
	option enabled '1'
	option label 'Legacy XHTTP'
	option protocol 'vless'
	option listen_port '8444'
	option security 'tls'
	option server_uuid '11111111-2222-4333-8444-555555555556'
	option transport 'xhttp'
	option transport_host 'cdn.example.com'
	option transport_path '/xh'

config server 'trojan_19'
	option enabled '1'
	option label 'Legacy Trojan'
	option protocol 'trojan'
	option listen_port '8445'
	option server_password 'trojan-pass'
	option server_country 'DE'
	option transport 'httpupgrade'
	option transport_host 'hu.example.com'
	option transport_path '/hu'

config server 'tuic_19'
	option enabled '1'
	option label 'Legacy TUIC'
	option protocol 'tuic'
	option listen_port '8446'
	option server_uuid '11111111-2222-4333-8444-555555555557'
	option server_password 'tuic-pass'

config server 'socks_19'
	option enabled '1'
	option label 'Legacy SOCKS'
	option protocol 'socks'
	option listen_port '1081'
	option server_username 'alice'
	option server_password 'socks-pass'

config server 'awg_19'
	option enabled '1'
	option label 'Legacy AWG'
	option protocol 'awg'
	option awg_server_port '51821'
	option awg_private_key '4G0bB8r1sX2pQ9mW3nL5kJ7hV6cT1xZ8yF4aD0eR2kE='
	option awg_peer_public_key '4G0bB8r1sX2pQ9mW3nL5kJ7hV6cT1xZ8yF4aD0eR2kE='
	list awg_local_address '10.8.0.1/24'
	list awg_peer_allowed_ips '10.8.0.9/32'
	option awg_h1 '1000-2000'

config server 'tewfai_tcp_19'
	option enabled '1'
	option label 'Legacy Tewfai TCP'
	option protocol 'tewfai'
	option listen_port '8447'
	option tewfai_uuid '11111111-2222-4333-8444-555555555558'
	option tewfai_password 'tf-pass'
	option tewfai_max_streams '16'
	option tewfai_pqc_enabled '1'
	option tewfai_fec_enabled '1'
	option tewfai_mtu '1360'

config server 'shadowtls_19'
	option enabled '1'
	option label 'Legacy ShadowTLS'
	option protocol 'shadowtls'
	option listen_port '55000'
	option server_password 'stls-pass'
	option shadowsocks_method 'chacha20-ietf-poly1305'
	option shadowtls_version '3'

config server 'json_in_19'
	option enabled '1'
	option label 'Legacy JSON'
	option protocol 'json_inbound'
	option routing_mode 'direct'
	option inbound_json '{"type":"mixed","listen":"127.0.0.1","listen_port":1082}'

config section 'sec_from_legacy_in'
	option enabled '1'
	option action 'direct'
	list source_inbounds 'server-vless_rel_19-in'
	list source_inbounds 'server-shadowtls_19-in-inner'
"#;
        let dir =
            std::env::temp_dir().join(format!("tachyon_legacy_190_inb_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let uci_path = dir.join("tachyon.uci");
        std::fs::write(&uci_path, legacy_uci).expect("write uci");

        let mut store = RouterStoreData::empty_base();
        store.import_legacy_router_files_from(&uci_path, &dir.join("missing.uci"));
        let _ = std::fs::remove_dir_all(&dir);

        let cfg = compile_core_config(&store).expect("compile legacy 1.9.0 inbounds");
        let inbounds = cfg["inbounds"].as_array().expect("inbounds");
        let endpoints = cfg["endpoints"].as_array().expect("endpoints");

        // 1. VLESS Reality default security, multi short_id, max_time_difference, raw -> no transport
        let vless = inbounds
            .iter()
            .find(|i| i["tag"] == "srv-vless_rel_19")
            .expect("vless_rel_19");
        assert_eq!(vless["tls"]["enabled"], json!(true));
        assert_eq!(vless["tls"]["reality"]["enabled"], json!(true));
        assert_eq!(vless["tls"]["reality"]["short_id"], json!(["5a", "6b"]));
        assert_eq!(vless["tls"]["reality"]["max_time_difference"], json!("2m"));
        assert_eq!(
            vless["tls"]["reality"]["handshake"]["server_port"],
            json!(8443)
        );
        assert!(
            vless.get("transport").is_none(),
            "transport=raw must omit transport block"
        );

        // 2. XHTTP host must be a string (not array) and TCP TLS must NOT force alpn=h3
        let xhttp = inbounds
            .iter()
            .find(|i| i["tag"] == "srv-vless_xhttp_19")
            .expect("vless_xhttp_19");
        assert_eq!(xhttp["transport"]["type"], json!("xhttp"));
        assert_eq!(xhttp["transport"]["host"], json!("cdn.example.com"));
        assert!(
            xhttp["tls"].get("alpn").is_none(),
            "TCP VLESS+TLS must not force alpn=h3"
        );

        // 3. Trojan TLS default security, no forced alpn=h3, httpupgrade host string
        let trojan = inbounds
            .iter()
            .find(|i| i["tag"] == "srv-trojan_19")
            .expect("trojan_19");
        assert_eq!(trojan["tls"]["enabled"], json!(true));
        assert!(
            trojan["tls"].get("alpn").is_none(),
            "Trojan TLS must not force alpn=h3"
        );
        assert_eq!(trojan["transport"]["type"], json!("httpupgrade"));
        assert_eq!(trojan["transport"]["host"], json!("hu.example.com"));

        // 4. TUIC still gets default alpn=["h3"]
        let tuic = inbounds
            .iter()
            .find(|i| i["tag"] == "srv-tuic_19")
            .expect("tuic_19");
        assert_eq!(tuic["tls"]["alpn"], json!(["h3"]));

        // 5. SOCKS defaults to auth enabled when option omitted in 1.9.0
        let socks = inbounds
            .iter()
            .find(|i| i["tag"] == "srv-socks_19")
            .expect("socks_19");
        assert_eq!(socks["users"][0]["username"], json!("alice"));
        assert_eq!(socks["users"][0]["password"], json!("socks-pass"));

        // 6. AWG inherits awg_server_port, 1.9.0 defaults (jc=4, s1=0, s2=0, h2=2), range h1, peer allowed_ips, no empty PSK
        let awg = endpoints
            .iter()
            .find(|e| e["tag"] == "srv-awg_19")
            .expect("awg_19");
        assert_eq!(awg["listen_port"], json!(51821));
        assert_eq!(awg["jc"], json!(4));
        assert_eq!(awg["s1"], json!(0));
        assert_eq!(awg["s2"], json!(0));
        assert_eq!(awg["h1"], json!("1000-2000"));
        assert_eq!(awg["h2"], json!(2));
        assert_eq!(awg["peers"][0]["allowed_ips"], json!(["10.8.0.9/32"]));
        assert!(awg["peers"][0].get("pre_shared_key").is_none());

        // 7. Tewfai TCP does not force quic and forwards max_streams/pqc/fec/mtu
        let tewfai = inbounds
            .iter()
            .find(|i| i["tag"] == "srv-tewfai_tcp_19")
            .expect("tewfai_tcp_19");
        assert!(tewfai.get("quic").is_none());
        assert_eq!(tewfai["max_streams"], json!(16));
        assert_eq!(tewfai["pqc"], json!(true));
        assert_eq!(tewfai["fec"], json!(true));
        assert_eq!(tewfai["mtu"], json!(1360));

        // 8. ShadowTLS respects shadowsocks_method and high port fallback (38388)
        let stls_inner = inbounds
            .iter()
            .find(|i| i["tag"] == "srv-shadowtls_19-inner")
            .expect("shadowtls_19-inner");
        assert_eq!(stls_inner["method"], json!("chacha20-ietf-poly1305"));
        assert_eq!(stls_inner["listen_port"], json!(38388));

        // 9. json_inbound without explicit tag gets srv-<id> and participates in routing_mode=direct
        let json_in = inbounds
            .iter()
            .find(|i| i["tag"] == "srv-json_in_19")
            .expect("json_in_19");
        assert_eq!(json_in["type"], json!("mixed"));
        let rules = cfg["route"]["rules"].as_array().expect("route rules");
        assert!(
            rules
                .iter()
                .any(|r| r["inbound"] == json!(["srv-json_in_19"])
                    && r["outbound"] == json!("direct")),
            "json_inbound without explicit tag must be matched by routing_mode=direct"
        );

        // 10. Legacy 1.9.0 source_inbounds (`server-<id>-in`) normalize to `srv-<id>`
        assert!(
            rules
                .iter()
                .any(|r| { r["inbound"] == json!(["srv-vless_rel_19", "srv-shadowtls_19-inner"]) }),
            "legacy server-<id>-in source_inbounds tags must normalize to srv-<id>"
        );

        // 11. UI JSON sections expose server_password / shadowsocks_method / server_country
        let sections = crate::store::sync_store_to_json_sections(&store, None);
        assert_eq!(
            sections["trojan_19"]["server_password"],
            json!("trojan-pass")
        );
        assert_eq!(sections["trojan_19"]["server_country"], json!("DE"));
        assert_eq!(
            sections["shadowtls_19"]["shadowsocks_method"],
            json!("chacha20-ietf-poly1305")
        );
    }

    #[test]
    fn test_http_and_mixed_tls_forward_proxy_and_lan_isolation_hardening() {
        let mut store = RouterStoreData::factory_defaults();
        store.servers.push(crate::store::InboundServer {
            id: "srv_https_proxy".to_string(),
            enabled: true,
            label: "HTTPS Proxy".to_string(),
            protocol: "http".to_string(),
            listen: "0.0.0.0".to_string(),
            listen_port: 8443,
            security: "tls".to_string(),
            tls_server_name: "proxy.example.com".to_string(),
            socks_auth_enabled: true,
            server_username: "alice".to_string(),
            password: "secret".to_string(),
            isolate_lan_for_users: true,
            ..Default::default()
        });
        store.servers.push(crate::store::InboundServer {
            id: "srv_json_inb".to_string(),
            enabled: true,
            label: "Custom JSON".to_string(),
            protocol: "json_inbound".to_string(),
            isolate_lan_for_users: true,
            inbound_json:
                r#"{"type":"mixed","tag":"custom-mixed-in","listen":"0.0.0.0","listen_port":1080}"#
                    .to_string(),
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile https proxy + json_inbound");
        let inbounds = cfg["inbounds"].as_array().expect("inbounds");
        let https_in = inbounds
            .iter()
            .find(|i| i["tag"] == "srv-srv_https_proxy")
            .expect("http tls inbound");
        assert_eq!(https_in["tls"]["enabled"], json!(true));
        assert_eq!(https_in["tls"]["server_name"], json!("proxy.example.com"));
        assert!(https_in["tls"].get("alpn").is_none());
        assert_eq!(https_in["users"][0]["username"], json!("alice"));

        let rules = cfg["route"]["rules"].as_array().expect("route rules");
        for expected_tag in ["srv-srv_https_proxy", "custom-mixed-in"] {
            let resolve_pos = rules
                .iter()
                .position(|r| {
                    r["inbound"] == json!([expected_tag])
                        && r["action"] == "resolve"
                        && r["server"] == "dns-remote"
                        && r["reject_unresolved_direct"] == json!(true)
                })
                .expect("resolve rule before LAN reject");
            let domain_pos = rules
                .iter()
                .position(|r| {
                    r["inbound"] == json!([expected_tag])
                        && r["action"] == "reject"
                        && r["domain"]
                            .as_array()
                            .is_some_and(|a| a.contains(&json!("localhost")))
                })
                .expect("localhost/lan domain reject");
            let local_pos = rules
                .iter()
                .position(|r| {
                    r["inbound"] == json!([expected_tag])
                        && r["action"] == "reject"
                        && r["ip_is_local"] == json!(true)
                })
                .expect("host-local reject");
            let priv_pos = rules
                .iter()
                .position(|r| {
                    r["inbound"] == json!([expected_tag])
                        && r["action"] == "reject"
                        && r["ip_is_private"] == json!(true)
                })
                .expect("private flag reject");
            let cidr_pos = rules
                .iter()
                .position(|r| {
                    r["inbound"] == json!([expected_tag])
                        && r["action"] == "reject"
                        && r["ip_cidr"].is_array()
                })
                .expect("private CIDR reject");
            assert!(
                resolve_pos < domain_pos
                    && domain_pos < local_pos
                    && local_pos < priv_pos
                    && priv_pos < cidr_pos
            );
            let cidrs = rules[cidr_pos]["ip_cidr"].as_array().expect("ip_cidr");
            assert!(cidrs.contains(&json!("100.64.0.0/10")));
            assert!(cidrs.contains(&json!("169.254.0.0/16")));
            assert!(cidrs.contains(&json!("::1/128")));
            assert!(!cidrs.contains(&json!("::ffff:0:0/96")));
            assert!(cidrs.contains(&json!("::ffff:127.0.0.0/104")));
        }

        let uri = build_server_share_uri(&store.servers[0], None);
        assert!(uri.starts_with("https://alice:secret@"));
    }

    #[test]
    fn test_legacy_http_inbound_prefers_server_username_when_not_clients_managed() {
        let mut store = RouterStoreData::factory_defaults();
        store.servers.push(crate::store::InboundServer {
            id: "srv_http_legacy".to_string(),
            enabled: true,
            label: "HTTP Legacy".to_string(),
            protocol: "http".to_string(),
            listen: "192.168.1.1".to_string(),
            listen_port: 8443,
            security: "tls".to_string(),
            tls_server_name: "proxy.example.com".to_string(),
            socks_auth_enabled: true,
            server_username: "new_user".to_string(),
            password: "secret".to_string(),
            clients_managed: false,
            clients: vec![crate::store::InboundClient {
                id: "cli-old".to_string(),
                name: "old_user".to_string(),
                enabled: true,
                password: "secret".to_string(),
                ..Default::default()
            }],
            isolate_lan_for_users: true,
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile legacy http proxy");
        let inbounds = cfg["inbounds"].as_array().expect("inbounds");
        let http_in = inbounds
            .iter()
            .find(|i| i["tag"] == "srv-srv_http_legacy")
            .expect("http inbound present");
        assert_eq!(http_in["users"][0]["username"], json!("new_user"));
        let uri = build_server_share_uri(&store.servers[0], None);
        assert!(uri.starts_with("https://new_user:secret@"));
    }

    #[test]
    fn test_clients_managed_empty_locks_inbound_and_personal_sub_isolates_user() {
        let mut store = RouterStoreData::factory_defaults();
        let now = unix_now_secs();
        store.servers.push(crate::store::InboundServer {
            id: "srv_locked".to_string(),
            enabled: true,
            label: "Locked".to_string(),
            protocol: "vless".to_string(),
            listen: "0.0.0.0".to_string(),
            listen_port: 8443,
            security: "reality".to_string(),
            server_uuid: "00000000-0000-0000-0000-000000000000".to_string(),
            clients_managed: true,
            clients: Vec::new(),
            ..Default::default()
        });
        store.servers.push(crate::store::InboundServer {
            id: "srv_multi".to_string(),
            enabled: true,
            label: "Multi".to_string(),
            protocol: "vless".to_string(),
            listen: "0.0.0.0".to_string(),
            listen_port: 9443,
            security: "reality".to_string(),
            public_host: "example.com".to_string(),
            server_uuid: "fallback-uuid-never-used".to_string(),
            clients_managed: true,
            clients: vec![
                crate::store::InboundClient {
                    id: "c1".to_string(),
                    name: "Alice".to_string(),
                    enabled: true,
                    uuid: "11111111-1111-1111-1111-111111111111".to_string(),
                    sub_id: "sub_alice".to_string(),
                    total_limit_bytes: 1000,
                    up: 100,
                    down: 200,
                    expiry_time: now + 3600,
                    ..Default::default()
                },
                crate::store::InboundClient {
                    id: "c2".to_string(),
                    name: "BobExpired".to_string(),
                    enabled: true,
                    uuid: "22222222-2222-2222-2222-222222222222".to_string(),
                    sub_id: "sub_bob".to_string(),
                    expiry_time: now - 10,
                    ..Default::default()
                },
                crate::store::InboundClient {
                    id: "c3".to_string(),
                    name: "CarolQuota".to_string(),
                    enabled: true,
                    uuid: "33333333-3333-3333-3333-333333333333".to_string(),
                    sub_id: "sub_carol".to_string(),
                    total_limit_bytes: 500,
                    up: 300,
                    down: 250,
                    ..Default::default()
                },
            ],
            ..Default::default()
        });

        let cfg = compile_core_config(&store).expect("compile managed clients");
        let inbounds = cfg["inbounds"].as_array().expect("inbounds");
        assert!(
            !inbounds.iter().any(|i| i["tag"] == "srv-srv_locked"),
            "clients_managed with 0 active clients must lock inbound rather than fall back to server_uuid"
        );
        let multi = inbounds
            .iter()
            .find(|i| i["tag"] == "srv-srv_multi")
            .expect("srv_multi emitted");
        let users = multi["users"].as_array().expect("users");
        assert_eq!(users.len(), 1);
        assert_eq!(
            users[0]["uuid"],
            json!("11111111-1111-1111-1111-111111111111")
        );

        let sub_alice =
            build_client_subscription_payload(&store, "sub_alice", Some("example.com"), "plain")
                .expect("alice sub");
        assert!(sub_alice.contains("11111111-1111-1111-1111-111111111111"));
        assert!(!sub_alice.contains("22222222"));
        assert!(
            build_client_subscription_payload(&store, "sub_bob", Some("example.com"), "plain")
                .is_none()
        );
        assert!(
            build_client_subscription_payload(&store, "sub_carol", Some("example.com"), "plain")
                .is_none()
        );
    }
}
