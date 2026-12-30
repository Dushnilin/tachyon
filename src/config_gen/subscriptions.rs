use super::*;

fn is_valid_ech_config_entry(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.starts_with("-----BEGIN ") {
        return true;
    }
    if let Some((scheme, rest)) = trimmed.split_once("://") {
        let lower = scheme.to_ascii_lowercase();
        let valid_scheme = matches!(
            lower.as_str(),
            "https"
                | "http"
                | "udp"
                | "tcp"
                | "tls"
                | "quic"
                | "h3"
                | "h2"
                | "dns"
                | "doh"
                | "dot"
                | "doq"
                | "domain+https"
                | "domain+http"
                | "domain+h3"
                | "domain+tls"
                | "domain+quic"
                | "domain+udp"
                | "domain+tcp"
        );
        if !valid_scheme {
            return false;
        }
        let authority = rest.split(['/', '?']).next().unwrap_or("").trim();
        return !authority.is_empty();
    }
    trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'-' | b'_'))
}

pub(crate) fn sanitize_outbound_tls_fields(item: &mut Value) {
    let Some(tls) = item.get_mut("tls").and_then(Value::as_object_mut) else {
        return;
    };
    if let Some(utls) = tls.get_mut("utls").and_then(Value::as_object_mut)
        && let Some(raw_fp) = utls.get("fingerprint").and_then(Value::as_str)
    {
        let norm = normalize_utls_fingerprint(raw_fp);
        if !norm.is_empty() && norm != raw_fp {
            utls.insert("fingerprint".to_string(), Value::String(norm));
        }
    }
    let drop_ech = if let Some(ech) = tls.get_mut("ech").and_then(Value::as_object_mut) {
        let has_config_path = ech
            .get("config_path")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty());
        match ech.get("config") {
            None => false,
            Some(Value::String(s)) => {
                if is_valid_ech_config_entry(s) {
                    false
                } else {
                    ech.remove("config");
                    !has_config_path
                }
            }
            Some(Value::Array(arr)) => {
                let valid: Vec<Value> = arr
                    .iter()
                    .filter(|v| v.as_str().is_some_and(is_valid_ech_config_entry))
                    .cloned()
                    .collect();
                if valid.is_empty() {
                    ech.remove("config");
                    !has_config_path
                } else {
                    if valid.len() != arr.len() {
                        ech.insert("config".to_string(), Value::Array(valid));
                    }
                    false
                }
            }
            Some(Value::Null) => {
                ech.remove("config");
                false
            }
            Some(_) => {
                ech.remove("config");
                !has_config_path
            }
        }
    } else {
        false
    };
    if drop_ech {
        tls.remove("ech");
    }
}

pub(crate) fn normalize_singbox_json_outbounds(items: &[Value]) -> Vec<ParsedProxyNode> {
    let mut urltest_labels: HashMap<String, String> = HashMap::new();
    for item in items {
        if item.get("type").and_then(Value::as_str) == Some("urltest") {
            let lbl = json_str_at(item, &["remark", "tag"]).unwrap_or("");
            if let Some(arr) = item.get("outbounds").and_then(Value::as_array) {
                for m in arr.iter().filter_map(Value::as_str) {
                    urltest_labels.insert(m.to_string(), lbl.to_string());
                }
            }
        }
    }

    let mut nodes = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        let Some(otype) = json_str_at(item, &["type"]).map(|s| s.to_ascii_lowercase()) else {
            continue;
        };
        if matches!(otype.as_str(), "direct" | "block" | "dns" | "selector") {
            continue;
        }
        let raw_tag = json_str_at(item, &["tag"]).unwrap_or("");
        let remark = json_str_at(item, &["remark"]).unwrap_or("");
        let tag = if !raw_tag.is_empty() {
            raw_tag.to_string()
        } else if !remark.is_empty() {
            remark.to_string()
        } else {
            format!("{otype}-{}", idx + 1)
        };
        let mut clean_val = item.clone();
        if let Some(m) = clean_val.as_object_mut() {
            m.remove("remark");
            m.remove("__tachyon_hidden");
            m.remove("__tachyon_allow_group");
            m.set_val("tag", json!(tag));
        }
        sanitize_outbound_dialer_fragments(&mut clean_val);
        sanitize_outbound_tls_fields(&mut clean_val);
        if otype == "snell" {
            let Some(m) = clean_val.as_object_mut() else {
                continue;
            };
            let Some(ver) = snell_outbound_valid_version(m) else {
                continue;
            };
            if ver == 6 {
                strip_snell_v6_incompatible_fields(m);
            }
        } else if otype == "mtproto" {
            let Some(m) = clean_val.as_object_mut() else {
                continue;
            };
            if !sanitize_mtproto_outbound_obj(m) {
                continue;
            }
        }
        let is_hidden = item
            .get("__tachyon_hidden")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let group_lbl = urltest_labels.get(&tag).map(String::as_str).unwrap_or("");
        let mut cc = detect_country_code(if remark.is_empty() { &tag } else { remark });
        if cc.is_empty() && !group_lbl.is_empty() {
            cc = detect_country_code(group_lbl);
        }
        if otype == "urltest" {
            let raw_uri = if remark.is_empty() {
                format!("json:urltest|{tag}")
            } else {
                format!("json:urltest|{remark}")
            };
            nodes.push(ParsedProxyNode {
                tag,
                protocol: "urltest".to_string(),
                server: String::new(),
                server_port: 0,
                country: cc,
                raw_uri,
                outbound_json: clean_val,
            });
        } else {
            let server = item
                .get("server")
                .and_then(Value::as_str)
                .or_else(|| {
                    item.get("peers")
                        .and_then(Value::as_array)
                        .and_then(|a| a.first())
                        .and_then(|p| p.get("address").or_else(|| p.get("server")))
                        .and_then(Value::as_str)
                })
                .unwrap_or("")
                .to_string();
            let mut server_port = item
                .get("server_port")
                .and_then(Value::as_u64)
                .or_else(|| {
                    item.get("peers")
                        .and_then(Value::as_array)
                        .and_then(|a| a.first())
                        .and_then(|p| p.get("port"))
                        .and_then(Value::as_u64)
                })
                .unwrap_or(0) as u16;
            if server_port == 0
                && let Some(arr) = item.get("server_ports").and_then(Value::as_array)
            {
                let specs: Vec<String> = arr
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect();
                server_port = first_port_from_specs(&specs).unwrap_or(0);
            }
            nodes.push(ParsedProxyNode {
                tag,
                protocol: otype,
                server,
                server_port,
                country: cc,
                raw_uri: if is_hidden {
                    format!("json:hidden|{group_lbl}")
                } else {
                    "json:standalone".to_string()
                },
                outbound_json: clean_val,
            });
        }
    }
    nodes
}

pub(super) fn compact_dedup_json(val: Option<&Value>) -> String {
    match val {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(v) => v.to_string(),
    }
}

pub(super) fn canonical_dedup_headers(val: Option<&Value>) -> String {
    let Some(Value::Object(map)) = val else {
        return compact_dedup_json(val);
    };
    if map.is_empty() {
        return String::new();
    }
    let mut pairs: Vec<(String, String)> = map
        .iter()
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), compact_dedup_json(Some(v))))
        .collect();
    pairs.sort();
    serde_json::to_string(&pairs).unwrap_or_default()
}

pub(super) fn canonical_wireguard_outbound_dedup_key(node: &ParsedProxyNode) -> String {
    let mut normalized = node.outbound_json.clone();
    if let Some(map) = normalized.as_object_mut() {
        if !map.contains_key("server") && !node.server.trim().is_empty() {
            map.set_val("server", json!(node.server.trim()));
        }
        if !map.contains_key("server_port") && node.server_port > 0 {
            map.set_val("server_port", json!(node.server_port));
        }
        normalize_wireguard_endpoint_map(map);
    }
    format!("wg:{}", canonical_wireguard_json(&normalized, true))
}

pub(super) fn outbound_dedup_key(node: &ParsedProxyNode) -> String {
    let proto_lc = node.protocol.trim().to_ascii_lowercase();
    let ob_type_lc = node
        .outbound_json
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if matches!(proto_lc.as_str(), "wireguard" | "awg")
        || matches!(ob_type_lc.as_str(), "wireguard" | "awg")
    {
        return canonical_wireguard_outbound_dedup_key(node);
    }

    let host = node.server.trim().to_ascii_lowercase();
    if host.is_empty() {
        return String::new();
    }
    let ob = &node.outbound_json;
    let tls = ob.get("tls");
    let tls_enabled = tls
        .and_then(|t| t.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let sni = tls
        .and_then(|t| t.get("server_name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let pbk = tls
        .and_then(|t| t.get("reality"))
        .and_then(|r| r.get("public_key"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let sid = tls
        .and_then(|t| t.get("reality"))
        .and_then(|r| r.get("short_id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let pq_reality = tls
        .and_then(|t| t.get("reality"))
        .and_then(|r| r.get("support_x25519mlkem768"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let spider_x = tls
        .and_then(|t| t.get("reality"))
        .and_then(|r| r.get("spider_x"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let ech = tls.and_then(|t| t.get("ech"));
    let ech_enabled = ech
        .and_then(|e| e.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let ech_config = compact_dedup_json(ech.and_then(|e| e.get("config")));
    let ech_config_path = ech
        .and_then(|e| e.get("config_path"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let alpn = compact_dedup_json(tls.and_then(|t| t.get("alpn")));
    let utls_fp = tls
        .and_then(|t| t.get("utls"))
        .and_then(|u| u.get("fingerprint"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let tls_insecure = tls
        .and_then(|t| t.get("insecure"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let cert_sha = compact_dedup_json(tls.and_then(|t| t.get("certificate_sha256")));
    let tls_frag = compact_dedup_json(tls.and_then(|t| t.get("fragment")));

    let tr = ob.get("transport");
    let tr_type = tr
        .and_then(|t| t.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let tr_path = tr
        .and_then(|t| t.get("path"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let tr_host = tr
        .and_then(|t| {
            t.get("host").and_then(|h| {
                h.as_str().or_else(|| {
                    h.as_array()
                        .and_then(|arr| arr.iter().find_map(Value::as_str))
                })
            })
        })
        .or_else(|| {
            tr.and_then(|t| t.get("headers"))
                .and_then(|h| h.get("Host").or_else(|| h.get("host")))
                .and_then(Value::as_str)
        })
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let tr_mode = tr
        .and_then(|t| t.get("mode"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let tr_svc = tr
        .and_then(|t| t.get("service_name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let tr_xpad = compact_dedup_json(tr.and_then(|t| t.get("x_padding_bytes")));
    let tr_spl = compact_dedup_json(tr.and_then(|t| t.get("session_placement")));
    let tr_uhm = compact_dedup_json(tr.and_then(|t| t.get("uplink_http_method")));
    let tr_post = compact_dedup_json(tr.and_then(|t| t.get("sc_max_each_post_bytes")));
    let tr_extra = compact_dedup_json(tr.and_then(|t| t.get("extra")));
    let tr_headers = canonical_dedup_headers(tr.and_then(|t| t.get("headers")));

    let mux = ob.get("multiplex");
    let mux_enabled = mux
        .and_then(|m| m.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mux_proto = mux
        .and_then(|m| m.get("protocol"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let mux_max_conn = compact_dedup_json(mux.and_then(|m| m.get("max_connections")));
    let mux_min_streams = compact_dedup_json(mux.and_then(|m| m.get("min_streams")));
    let mux_max_streams = compact_dedup_json(mux.and_then(|m| m.get("max_streams")));
    let mux_padding = mux
        .and_then(|m| m.get("padding"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let packet_encoding = ob
        .get("packet_encoding")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    let flow = ob
        .get("flow")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let enc = ob
        .get("encryption")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let detour = ob
        .get("detour")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let cred = ob
        .get("uuid")
        .or_else(|| ob.get("password"))
        .or_else(|| ob.get("secret"))
        .or_else(|| ob.get("psk"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let user = ob
        .get("username")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let method = ob
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let plugin = ob
        .get("plugin")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let plugin_opts = compact_dedup_json(ob.get("plugin_opts"));
    let sec = ob
        .get("security")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let aid = compact_dedup_json(ob.get("alter_id"));
    let cc = ob
        .get("congestion_control")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let urm = ob
        .get("udp_relay_mode")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let ver = compact_dedup_json(ob.get("version"));
    let srv_ports = compact_dedup_json(ob.get("server_ports"));
    let obfs = compact_dedup_json(ob.get("obfs"));
    let finalmask = compact_dedup_json(ob.get("finalmask"));
    let frag = compact_dedup_json(ob.get("fragment"));

    let wg_priv = ob
        .get("private_key")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let wg_pub = ob
        .get("peer_public_key")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let wg_psk = ob
        .get("pre_shared_key")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let wg_addr = compact_dedup_json(ob.get("local_address").or_else(|| ob.get("address")));
    let wg_peers = compact_dedup_json(ob.get("peers"));
    let awg_params = [
        "jc", "jmin", "jmax", "s1", "s2", "s3", "s4", "h1", "h2", "h3", "h4",
    ]
    .iter()
    .map(|k| compact_dedup_json(ob.get(*k)))
    .collect::<Vec<_>>()
    .join(",");

    format!(
        "{}|{}|{}|{detour}|{enc}|{tls_enabled}|{sni}|{pbk}|{sid}|{pq_reality}|{spider_x}|{ech_enabled}|{ech_config}|{ech_config_path}|{alpn}|{utls_fp}|{tls_insecure}|{cert_sha}|{tls_frag}|{tr_type}|{tr_path}|{tr_host}|{tr_mode}|{tr_svc}|{tr_xpad}|{tr_spl}|{tr_uhm}|{tr_post}|{tr_extra}|{tr_headers}|{mux_enabled}|{mux_proto}|{mux_max_conn}|{mux_min_streams}|{mux_max_streams}|{mux_padding}|{packet_encoding}|{flow}|{user}|{cred}|{method}|{plugin}|{plugin_opts}|{sec}|{aid}|{cc}|{urm}|{ver}|{srv_ports}|{obfs}|{finalmask}|{frag}|{wg_priv}|{wg_pub}|{wg_psk}|{wg_addr}|{wg_peers}|{awg_params}",
        node.protocol.to_ascii_lowercase(),
        host,
        node.server_port
    )
}

pub(crate) fn outbound_dedup_key_pub(node: &ParsedProxyNode) -> String {
    outbound_dedup_key(node)
}

pub(crate) fn is_usable_sub_node(node: &ParsedProxyNode) -> bool {
    let srv = node.server.trim();
    if srv.is_empty() || matches!(node.protocol.as_str(), "urltest" | "selector" | "tailscale") {
        return true;
    }
    let bare = extract_host_only(srv).to_ascii_lowercase();
    let is_loopback = matches!(bare.as_str(), "127.0.0.1" | "::1" | "localhost")
        || bare.ends_with(".localhost")
        || bare
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if !is_loopback {
        return is_usable_external_sub_host(srv);
    }
    if node.server_port == 0 || node.server_port == 1 {
        return false;
    }
    let uuid = node
        .outbound_json
        .get("uuid")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if uuid == "00000000-0000-0000-0000-000000000000" {
        return false;
    }
    let tag_lc = node.tag.to_lowercase();
    let is_info_banner = [
        "⚠️",
        "❗",
        "❌",
        "📊",
        "📈",
        "📉",
        "📅",
        "⏳",
        "⏰",
        "traffic",
        "трафик",
        "expire",
        "истекает",
        "осталось",
        "warning",
        "error",
        "внимание",
        "ошибка",
        "days",
        "дней",
        "gb",
        "гб",
        "tb",
        "тб",
    ]
    .iter()
    .any(|m| tag_lc.contains(m));
    !is_info_banner
}

pub(super) fn is_specific_country_group(label: &str) -> bool {
    if label.trim().is_empty() || detect_country_code(label).is_empty() {
        return false;
    }
    let lc = label.to_ascii_lowercase();
    !lc.contains("auto") && !label.to_lowercase().contains("автовыбор")
}

pub(super) fn build_filtered_source_nodes(src: &OutboundSource) -> Vec<(String, Value, bool)> {
    let mut nodes: Vec<ParsedProxyNode> = src.cached_nodes.clone();
    nodes.retain(|n| {
        n.server.trim().is_empty()
            || matches!(n.protocol.as_str(), "urltest" | "selector")
            || is_usable_sub_node(n)
    });
    let mut taken_tags: HashSet<String> = HashSet::new();
    for node in &mut nodes {
        assign_unique_node_tag(node, &mut taken_tags);
    }
    if nodes.is_empty() {
        return Vec::new();
    }

    let mut nodes_by_tag: HashMap<String, &ParsedProxyNode> = HashMap::new();
    for n in &nodes {
        nodes_by_tag.insert(n.tag.clone(), n);
    }

    let mut urltest_member_tags: HashSet<String> = HashSet::new();
    let mut survivor_keys: HashSet<String> = HashSet::new();
    for n in &nodes {
        let is_ut = n.protocol == "urltest"
            || n.outbound_json.get("type").and_then(Value::as_str) == Some("urltest");
        if is_ut {
            if let Some(arr) = n.outbound_json.get("outbounds").and_then(Value::as_array) {
                for m in arr.iter().filter_map(Value::as_str) {
                    urltest_member_tags.insert(m.to_string());
                }
            }
        } else if !n.raw_uri.starts_with("json:hidden") {
            let dkey = outbound_dedup_key(n);
            if !dkey.is_empty() {
                survivor_keys.insert(dkey);
            }
        }
    }

    let mut aux_balancer_members: HashSet<String> = HashSet::new();
    let mut always_hidden_aux: HashSet<String> = HashSet::new();
    let mut fallback_group_remarks: HashMap<String, String> = HashMap::new();
    let mut member_best_group: HashMap<String, (bool, usize, String)> = HashMap::new();

    for cand in &nodes {
        let is_ut = cand.protocol == "urltest"
            || cand.outbound_json.get("type").and_then(Value::as_str) == Some("urltest");
        if !is_ut {
            continue;
        }
        let group_label = cand
            .raw_uri
            .strip_prefix("json:urltest|")
            .unwrap_or(&cand.tag)
            .trim()
            .to_string();
        let mut candidate_aux_tags: Vec<String> = Vec::new();
        let mut non_aux_members: Vec<String> = Vec::new();

        if let Some(arr) = cand
            .outbound_json
            .get("outbounds")
            .and_then(Value::as_array)
        {
            for m_tag in arr.iter().filter_map(Value::as_str) {
                let Some(m_obj) = nodes_by_tag.get(m_tag) else {
                    continue;
                };
                let m_hidden = m_obj.raw_uri.starts_with("json:hidden");
                let dkey = outbound_dedup_key(m_obj);
                let is_dup_standalone = !dkey.is_empty() && survivor_keys.contains(&dkey);
                let m_tag_lc = m_tag.to_ascii_lowercase();
                let is_reserve = is_reserve_like_tag(&m_tag_lc);
                if m_hidden && (is_dup_standalone || is_reserve) {
                    always_hidden_aux.insert(m_tag.to_string());
                }
                let is_aux = m_hidden
                    && (is_dup_standalone
                        || is_reserve
                        || (is_bal_internal_tag(&m_tag_lc) && !survivor_keys.is_empty()));
                if is_aux {
                    candidate_aux_tags.push(m_tag.to_string());
                } else {
                    non_aux_members.push(m_tag.to_string());
                }
            }
        }
        aux_balancer_members.extend(candidate_aux_tags);
        if !group_label.is_empty() {
            let group_len = non_aux_members.len();
            let specific = is_specific_country_group(&group_label);
            for m_tag in &non_aux_members {
                let replace = match member_best_group.get(m_tag) {
                    None => true,
                    Some((old_spec, old_len, _)) => {
                        (specific, std::cmp::Reverse(group_len))
                            > (*old_spec, std::cmp::Reverse(*old_len))
                    }
                };
                if replace {
                    member_best_group
                        .insert(m_tag.clone(), (specific, group_len, group_label.clone()));
                }
            }
            if group_len == 1 {
                fallback_group_remarks
                    .entry(non_aux_members[0].clone())
                    .or_insert(group_label);
            }
        }
    }

    let mut dedup_dropped_hidden: HashSet<String> = HashSet::new();
    if !src.include_urltest_groups {
        let mut buckets: HashMap<String, Vec<(usize, String)>> = HashMap::new();
        for (idx, n) in nodes.iter().enumerate() {
            if n.raw_uri.starts_with("json:hidden")
                && urltest_member_tags.contains(&n.tag)
                && !aux_balancer_members.contains(&n.tag)
            {
                let dkey = outbound_dedup_key(n);
                if !dkey.is_empty() {
                    buckets.entry(dkey).or_default().push((idx, n.tag.clone()));
                }
            }
        }
        for (_, mut group) in buckets {
            if group.len() <= 1 {
                continue;
            }
            group.sort_by_key(|(idx, tag)| {
                let (spec, glen) = member_best_group
                    .get(tag)
                    .map(|(s, l, _)| (*s, *l))
                    .unwrap_or((false, usize::MAX));
                std::cmp::Reverse((spec, std::cmp::Reverse(glen), std::cmp::Reverse(*idx)))
            });
            for (_, tag) in group.into_iter().skip(1) {
                dedup_dropped_hidden.insert(tag);
            }
        }
    }

    let mut detour_targets: HashSet<String> = HashSet::new();
    if src.hide_detour_outbounds {
        for n in &nodes {
            if let Some(d) = n.outbound_json.get("detour").and_then(Value::as_str)
                && !d.is_empty()
            {
                detour_targets.insert(d.to_string());
            }
        }
    }

    let mut used_tags: HashSet<String> = HashSet::new();
    let mut renamed_tags: HashMap<String, String> = HashMap::new();
    let mut hidden_sub_tags: HashSet<String> = HashSet::new();
    let mut staged: Vec<(String, Value, bool, bool)> = Vec::new();

    for n in &nodes {
        let is_ut = n.protocol == "urltest"
            || n.outbound_json.get("type").and_then(Value::as_str) == Some("urltest");
        if is_ut {
            if !src.include_urltest_groups {
                continue;
            }
            if !src.filter_deny_regex.is_empty()
                && tag_matches_keyword_or_telemetry(&n.tag, &src.filter_deny_regex, &[])
            {
                continue;
            }
            let ut_label = n.raw_uri.strip_prefix("json:urltest|").unwrap_or("").trim();
            if !src.subscription_filter_exclude_keywords.is_empty()
                && (!subscription_keyword_passes(
                    &n.tag,
                    &[],
                    &src.subscription_filter_exclude_keywords,
                ) || (!ut_label.is_empty()
                    && !subscription_keyword_passes(
                        ut_label,
                        &[],
                        &src.subscription_filter_exclude_keywords,
                    )))
            {
                continue;
            }
            let base = if src.prefix_nodes && !src.node_prefix.trim().is_empty() {
                format!("{} {}", src.node_prefix.trim(), n.tag)
            } else {
                n.tag.clone()
            };
            let final_tag = make_unique_tag(&base, &mut used_tags);
            let mut val = n.outbound_json.clone();
            if let Some(m) = val.as_object_mut() {
                m.remove("remark");
                m.remove("__tachyon_hidden");
                m.remove("__tachyon_allow_group");
                m.set_val("tag", json!(final_tag));
                if !src.urltest_idle_timeout.trim().is_empty() {
                    m.insert(
                        "idle_timeout".into(),
                        json!(src.urltest_idle_timeout.trim()),
                    );
                } else if !m.contains_key("idle_timeout") {
                    m.set_str("idle_timeout", "5m");
                }
            }
            staged.push((final_tag, val, true, true));
            continue;
        }

        if !src.include_urltest_groups
            && urltest_member_tags.contains(&n.tag)
            && (aux_balancer_members.contains(&n.tag) || dedup_dropped_hidden.contains(&n.tag))
        {
            continue;
        }

        let mut base_name = n.tag.clone();
        if !src.include_urltest_groups {
            if let Some(group_lbl) = fallback_group_remarks.get(&n.tag)
                && (is_generic_proxy_tag(&n.tag.to_ascii_lowercase())
                    || (n.raw_uri.starts_with("json:hidden")
                        && extract_flag_emoji_country_code(&n.tag).is_empty()
                        && is_specific_country_group(group_lbl)))
            {
                base_name = group_lbl.clone();
            } else if let Some((_, _, group_lbl)) = member_best_group.get(&n.tag)
                && !group_lbl.is_empty()
            {
                if is_generic_proxy_tag(&n.tag.to_ascii_lowercase()) {
                    base_name = group_lbl.clone();
                } else if extract_flag_emoji_country_code(&n.tag).is_empty()
                    && !detect_country_code(group_lbl).is_empty()
                    && (detect_country_code(&n.tag).is_empty()
                        || is_specific_country_group(group_lbl))
                {
                    base_name = format!("{group_lbl} · {}", n.tag);
                }
            }
        }
        let eff_cc = if n.country.is_empty() {
            detect_country_code(&base_name)
        } else {
            n.country.clone()
        };
        if !passes_source_filters(src, &base_name, &eff_cc, &n.protocol) {
            continue;
        }
        if src.prefix_nodes && !src.node_prefix.trim().is_empty() {
            base_name = format!("{} {}", src.node_prefix.trim(), base_name);
        }
        let final_tag = make_unique_tag(&base_name, &mut used_tags);
        renamed_tags.insert(n.tag.clone(), final_tag.clone());

        let mut val = n.outbound_json.clone();
        if let Some(m) = val.as_object_mut() {
            m.remove("remark");
            m.remove("__tachyon_hidden");
            m.remove("__tachyon_allow_group");
            m.set_val("tag", json!(final_tag));
        }
        apply_outbound_common_opts(src, &mut val);

        let is_hidden_detour = n.raw_uri == "json:hidden|detour";
        let is_hidden_sub =
            src.include_urltest_groups && n.raw_uri.starts_with("json:hidden") && !is_hidden_detour;
        if is_hidden_sub {
            hidden_sub_tags.insert(final_tag.clone());
        }
        let hide_aux_member = always_hidden_aux.contains(&n.tag)
            || (aux_balancer_members.contains(&n.tag)
                && (!src.include_urltest_groups || src.hide_urltest_group_outbounds));
        let visible_in_selector = !(hide_aux_member
            || (src.include_urltest_groups
                && src.hide_urltest_group_outbounds
                && ((urltest_member_tags.contains(&n.tag) && n.raw_uri != "json:exposed")
                    || is_hidden_sub))
            || (src.hide_detour_outbounds
                && (is_hidden_detour || detour_targets.contains(&n.tag))));
        staged.push((final_tag, val, visible_in_selector, false));
    }

    let surviving_leaf_tags: HashSet<String> = staged
        .iter()
        .filter(|(_, _, _, is_ut)| !*is_ut)
        .map(|(t, _, _, _)| t.clone())
        .collect();

    let mut resolved: Vec<(String, Value, bool, bool)> = Vec::with_capacity(staged.len());
    let mut surviving_ut_members: HashSet<String> = HashSet::new();
    let mut visible_detours: Vec<String> = Vec::new();
    let mut hidden_detours: HashMap<String, String> = HashMap::new();

    for (tag, mut val, visible, is_ut) in staged {
        if is_ut {
            let mut kept_members = Vec::new();
            if let Some(arr) = val.get("outbounds").and_then(Value::as_array) {
                for m in arr.iter().filter_map(Value::as_str) {
                    let mapped = renamed_tags.get(m).map(String::as_str).unwrap_or(m);
                    if surviving_leaf_tags.contains(mapped)
                        && !kept_members
                            .iter()
                            .any(|existing: &String| existing == mapped)
                    {
                        kept_members.push(mapped.to_string());
                    }
                }
            }
            if kept_members.is_empty() {
                continue;
            }
            for m in &kept_members {
                surviving_ut_members.insert(m.clone());
            }
            if let Some(m) = val.as_object_mut() {
                m.set_val("outbounds", json!(kept_members));
                if let Some(bal) = m.get_mut("balancer").and_then(Value::as_object_mut)
                    && let Some(raw_tiers) = bal.get("tiers").and_then(Value::as_array)
                {
                    let mut mapped_tiers: Vec<Vec<String>> = Vec::new();
                    for tier in raw_tiers {
                        let Some(items) = tier.as_array() else {
                            continue;
                        };
                        let mut kept_tier: Vec<String> = Vec::new();
                        for item in items.iter().filter_map(Value::as_str) {
                            let mapped = renamed_tags.get(item).map(String::as_str).unwrap_or(item);
                            if surviving_leaf_tags.contains(mapped)
                                && !kept_tier.iter().any(|existing| existing == mapped)
                            {
                                kept_tier.push(mapped.to_string());
                            }
                        }
                        if !kept_tier.is_empty() {
                            mapped_tiers.push(kept_tier);
                        }
                    }
                    if mapped_tiers.is_empty() {
                        bal.remove("tiers");
                    } else {
                        bal.set_val("tiers", json!(mapped_tiers));
                    }
                }
            }
        } else if let Some(d_old) = val.get("detour").and_then(Value::as_str).map(String::from) {
            let d_resolved = renamed_tags.get(&d_old).cloned().unwrap_or(d_old);
            if let Some(m) = val.as_object_mut() {
                m.set_val("detour", json!(&d_resolved));
            }
            if visible {
                visible_detours.push(d_resolved);
            } else {
                hidden_detours.insert(tag.clone(), d_resolved);
            }
        }
        resolved.push((tag, val, visible, is_ut));
    }

    let mut needed_hidden: HashSet<String> = surviving_ut_members;
    let mut detour_queue: Vec<String> = visible_detours;
    let seed_members: Vec<String> = needed_hidden.iter().cloned().collect();
    for m in seed_members {
        if let Some(d) = hidden_detours.get(&m) {
            detour_queue.push(d.clone());
        }
    }
    while let Some(cur) = detour_queue.pop() {
        if needed_hidden.insert(cur.clone())
            && let Some(next_d) = hidden_detours.get(&cur)
        {
            detour_queue.push(next_d.clone());
        }
    }

    let mut out = Vec::with_capacity(resolved.len());
    for (tag, val, visible, is_ut) in resolved {
        if !is_ut && (!visible || hidden_sub_tags.contains(&tag)) && !needed_hidden.contains(&tag) {
            continue;
        }
        out.push((tag, val, visible));
    }
    out
}

pub(super) fn apply_outbound_common_opts(src: &OutboundSource, v: &mut Value) {
    let Some(obj) = v.as_object_mut() else {
        return;
    };
    let otype_early = obj.get("type").and_then(Value::as_str).unwrap_or("");
    if otype_early == "urltest" {
        return;
    }
    if otype_early == "tailscale" {
        if src.outbound_detour_enabled
            && !src.outbound_detour_section.trim().is_empty()
            && !obj.contains_key("detour")
        {
            obj.set_val("detour", json!(src.outbound_detour_section.trim()));
        } else if !src.bind_interface.trim().is_empty()
            && !obj.contains_key("bind_interface")
            && !obj.contains_key("detour")
        {
            obj.set_val("bind_interface", json!(src.bind_interface.trim()));
        }
        return;
    }
    if src.tcp_fast_open {
        obj.set_bool("tcp_fast_open", true);
    }
    if !src.bind_interface.trim().is_empty() && !obj.contains_key("bind_interface") {
        obj.set_val("bind_interface", json!(src.bind_interface.trim()));
    }
    if src.outbound_detour_enabled
        && !src.outbound_detour_section.trim().is_empty()
        && !obj.contains_key("detour")
    {
        obj.set_val("detour", json!(src.outbound_detour_section.trim()));
    }
    let frag_mode = src.tls_fragment_mode.trim().to_ascii_lowercase();
    let ob_type = obj.get("type").and_then(Value::as_str).unwrap_or("");
    let skip_frag = matches!(
        ob_type,
        "urltest"
            | "selector"
            | "direct"
            | "block"
            | "hysteria2"
            | "tuic"
            | "masque"
            | "wireguard"
            | "tailscale"
            | "desync"
            | "wdtt"
            | "csqtt"
    );
    let quic_no_utls = matches!(ob_type, "hysteria2" | "tuic" | "masque");
    if let Some(tls_obj) = obj.get_mut("tls").and_then(Value::as_object_mut)
        && tls_obj.get("enabled").and_then(Value::as_bool) == Some(true)
    {
        let pin_without_sni = !tls_obj.contains_key("insecure")
            && (tls_obj.get("certificate_sha256").is_some_and(|v| match v {
                Value::String(s) => !s.trim().is_empty(),
                Value::Array(arr) => arr
                    .iter()
                    .any(|item| item.as_str().is_some_and(|s| !s.trim().is_empty())),
                _ => false,
            }) || tls_obj
                .get("certificate_public_key_sha256")
                .is_some_and(|v| match v {
                    Value::String(s) => !s.trim().is_empty(),
                    Value::Array(arr) => arr
                        .iter()
                        .any(|item| item.as_str().is_some_and(|s| !s.trim().is_empty())),
                    _ => false,
                }))
            && tls_obj
                .get("server_name")
                .and_then(Value::as_str)
                .is_none_or(|s| s.trim().is_empty());
        if src.tls_insecure || src.insecure || pin_without_sni {
            tls_obj.set_bool("insecure", true);
        }
        if quic_no_utls {
            tls_obj.remove("utls");
        } else if !skip_frag && !src.tls_fingerprint.trim().is_empty() {
            let fp = normalize_utls_fingerprint(src.tls_fingerprint.trim());
            if !fp.is_empty() {
                tls_obj.insert(
                    "utls".into(),
                    json!({
                        "enabled": true,
                        "fingerprint": fp
                    }),
                );
            }
        }
        if !skip_frag {
            match frag_mode.as_str() {
                "tls_record" => {
                    tls_obj.set_bool("record_fragment", true);
                }
                "tls_fragment" => {
                    tls_obj.set_bool("fragment", true);
                }
                _ => {}
            }
        }
    }
    if !skip_frag && frag_mode == "tcp_fragment" {
        let eff_len = if src.tcp_fragment_length.trim().is_empty() {
            "20-60".to_string()
        } else {
            src.tcp_fragment_length.trim().to_string()
        };
        let raw_delay = src.tcp_fragment_delay.trim();
        let eff_delay = if raw_delay.is_empty() {
            "0-2ms".to_string()
        } else if raw_delay.ends_with("ms") || raw_delay.ends_with('s') {
            raw_delay.to_string()
        } else {
            format!("{raw_delay}ms")
        };
        obj.insert(
            "tcp_fragment".into(),
            json!({
                "enabled": true,
                "packets": "tlshello",
                "length": eff_len,
                "delay": eff_delay
            }),
        );
    }
    if src.multiplex_enabled && !obj.contains_key("multiplex") {
        let otype = obj.get("type").and_then(Value::as_str).unwrap_or("");
        if matches!(
            otype,
            "vless" | "vmess" | "trojan" | "shadowsocks" | "anytls"
        ) {
            let proto = match src.multiplex_protocol.trim() {
                "smux" | "yamux" | "h2mux" => src.multiplex_protocol.trim(),
                _ => "h2mux",
            };
            obj.insert(
                "multiplex".into(),
                json!({
                    "enabled": true,
                    "protocol": proto,
                    "max_connections": src.multiplex_max_connections.max(4),
                    "padding": src.multiplex_padding
                }),
            );
        }
    }
}
