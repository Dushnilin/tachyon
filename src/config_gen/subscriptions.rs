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

pub(super) fn parse_sip008_server_object(
    obj: &Map<String, Value>,
    idx: usize,
) -> Option<ParsedProxyNode> {
    let server = obj
        .get("server")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let port = parse_json_u16(obj.get("server_port").unwrap_or(&Value::Null))
        .or_else(|| parse_json_u16(obj.get("port").unwrap_or(&Value::Null)))
        .unwrap_or(0);
    let method = obj
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let password = obj
        .get("password")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if server.is_empty() || port == 0 || method.is_empty() {
        return None;
    }
    let raw_tag = obj
        .get("remarks")
        .or_else(|| obj.get("tag"))
        .or_else(|| obj.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let tag = if raw_tag.is_empty() {
        format!("ss-{server}:{port}-{idx}")
    } else {
        raw_tag.to_string()
    };
    let mut out = json_obj_typed("shadowsocks", &tag);
    out.set_val("server", json!(server));
    out.set_val("server_port", json!(port));
    out.set_val("method", json!(method));
    out.set_val("password", json!(password));
    if let Some(plugin) = obj
        .get("plugin")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        out.set_val("plugin", json!(plugin));
    }
    if let Some(plugin_opts) = obj
        .get("plugin_opts")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        out.set_val("plugin_opts", json!(plugin_opts));
    }
    Some(ParsedProxyNode {
        country: detect_country_code(&tag),
        tag,
        protocol: "ss".to_string(),
        server,
        server_port: port,
        raw_uri: String::new(),
        outbound_json: Value::Object(out),
    })
}

pub(super) fn parse_json_subscription_value(
    val: &Value,
    depth: usize,
) -> Option<Vec<ParsedProxyNode>> {
    if depth > 4 {
        return None;
    }
    let is_xray = |v: &Value| {
        v.get("outbounds")
            .and_then(Value::as_array)
            .is_some_and(|arr| {
                arr.iter()
                    .any(|o| o.get("protocol").and_then(Value::as_str).is_some())
            })
    };
    let nodes = match val {
        Value::Array(arr) if arr.iter().any(is_xray) => normalize_xray_json_configs(arr),
        Value::Object(_) if is_xray(val) => normalize_xray_json_configs(std::slice::from_ref(val)),
        Value::Array(arr) if arr.iter().all(Value::is_string) => {
            let mut str_nodes = Vec::new();
            for (idx, item) in arr.iter().enumerate() {
                if let Some(s) = item.as_str() {
                    let fptn_nodes = parse_fptn_token_nodes(s);
                    if !fptn_nodes.is_empty() {
                        str_nodes.extend(fptn_nodes);
                    } else if let Some(n) = parse_proxy_uri(s, idx) {
                        str_nodes.push(n);
                    }
                }
            }
            str_nodes
        }
        Value::Object(m) => {
            let obs = m.get("outbounds").and_then(Value::as_array);
            let eps = m.get("endpoints").and_then(Value::as_array);
            if obs.is_some() || eps.is_some() {
                let mut combined = Vec::new();
                if let Some(arr) = obs {
                    combined.extend(arr.iter().cloned());
                }
                if let Some(arr) = eps {
                    combined.extend(arr.iter().cloned());
                }
                let sb_nodes = normalize_singbox_json_outbounds(&combined);
                if !sb_nodes.is_empty() {
                    return Some(sb_nodes);
                }
            }
            if let Some(servers) = m.get("servers").and_then(Value::as_array) {
                let mut sip_nodes = Vec::new();
                let mut taken_tags = HashSet::new();
                for (idx, srv) in servers.iter().enumerate() {
                    if let Some(obj) = srv.as_object()
                        && let Some(mut node) = parse_sip008_server_object(obj, idx)
                    {
                        assign_unique_node_tag(&mut node, &mut taken_tags);
                        sip_nodes.push(node);
                    }
                }
                if !sip_nodes.is_empty() {
                    return Some(sip_nodes);
                }
            }
            // Single Outline / Shadowsocks server JSON object
            if !m.contains_key("type")
                && !m.contains_key("protocol")
                && m.contains_key("server")
                && m.contains_key("method")
                && let Some(node) = parse_sip008_server_object(m, 0)
            {
                return Some(vec![node]);
            }
            if (m.contains_key("containers")
                || m.contains_key("awg_config")
                || m.contains_key("wg_config"))
                && let Ok(raw_json) = serde_json::to_string(val)
                && let Ok(amz_nodes) = extract_amnezia_vpn_nodes_inner(&raw_json, 0, "amnezia", 0)
                && !amz_nodes.is_empty()
            {
                return Some(amz_nodes);
            }
            // Single sing-box outbound or Xray outbound object
            if let Some(proto) = m.get("protocol").and_then(Value::as_str)
                && !proto.trim().is_empty()
            {
                let wrapped = json!({ "outbounds": [val] });
                let xray_nodes = normalize_xray_json_configs(std::slice::from_ref(&wrapped));
                if !xray_nodes.is_empty() {
                    return Some(xray_nodes);
                }
            }
            if let Some(ty) = m.get("type").and_then(Value::as_str)
                && !matches!(
                    ty.to_ascii_lowercase().as_str(),
                    "" | "direct" | "block" | "dns" | "selector"
                )
            {
                let sb_nodes = normalize_singbox_json_outbounds(std::slice::from_ref(val));
                if !sb_nodes.is_empty() {
                    return Some(sb_nodes);
                }
            }
            // Panel JSON envelope wrappers (`data`, `result`, `response`, `payload`, `subscription`, `proxies`, `links`, `nodes`, `configs`)
            for env_key in [
                "data",
                "result",
                "response",
                "payload",
                "configs",
                "nodes",
                "proxies",
                "items",
                "subscription",
                "links",
            ] {
                if let Some(inner_val) = m.get(env_key) {
                    match inner_val {
                        Value::Array(_) | Value::Object(_) => {
                            if let Some(sub_nodes) =
                                parse_json_subscription_value(inner_val, depth + 1)
                                && !sub_nodes.is_empty()
                            {
                                return Some(sub_nodes);
                            }
                        }
                        Value::String(s) => {
                            let decoded_nodes =
                                crate::core_mgr::CoreManager::parse_subscription_payload(s);
                            if !decoded_nodes.is_empty() {
                                return Some(decoded_nodes);
                            }
                        }
                        _ => {}
                    }
                }
            }
            return None;
        }
        Value::Array(arr) => normalize_singbox_json_outbounds(arr),
        _ => return None,
    };
    if nodes.is_empty() { None } else { Some(nodes) }
}

/// Parse an Xray JSON or sing-box/tachyon-core JSON subscription payload into `ParsedProxyNode` items.
pub fn parse_json_subscription_payload(decoded: &str) -> Option<Vec<ParsedProxyNode>> {
    let trimmed = decoded.trim_start_matches('\u{feff}').trim();
    if !trimmed.starts_with('{') && !trimmed.starts_with('[') {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    parse_json_subscription_value(&val, 0)
}

pub(super) fn strip_yaml_trailing_comment(raw: &str) -> &str {
    let trimmed = raw.trim();
    let mut in_single = false;
    let mut in_double = false;
    let mut escape = false;
    let mut prev_ws = false;
    for (idx, ch) in trimmed.char_indices() {
        if escape {
            escape = false;
            prev_ws = false;
            continue;
        }
        if in_double && ch == '\\' {
            escape = true;
            prev_ws = false;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            prev_ws = false;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
            prev_ws = false;
            continue;
        }
        if !in_single && !in_double && ch == '#' && prev_ws {
            return trimmed[..idx].trim();
        }
        prev_ws = ch.is_whitespace();
    }
    trimmed
}

pub(super) fn strip_yaml_scalar(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let inner = &s[1..s.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        return out;
    }
    if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        return s[1..s.len() - 1].replace("''", "'");
    }
    let mut prev_ws = false;
    for (idx, ch) in s.char_indices() {
        if ch == '#' && prev_ws {
            return s[..idx].trim().to_string();
        }
        prev_ws = ch.is_whitespace();
    }
    s.to_string()
}

pub(super) fn split_yaml_top_level(input: &str, sep: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escape = false;
    let mut depth_bracket = 0usize;
    let mut depth_brace = 0usize;

    for ch in input.chars() {
        if escape {
            cur.push(ch);
            escape = false;
            continue;
        }
        if in_double && ch == '\\' {
            cur.push(ch);
            escape = true;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            cur.push(ch);
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
            cur.push(ch);
            continue;
        }
        if !in_single && !in_double {
            match ch {
                '[' => depth_bracket += 1,
                ']' => depth_bracket = depth_bracket.saturating_sub(1),
                '{' => depth_brace += 1,
                '}' => depth_brace = depth_brace.saturating_sub(1),
                c if c == sep && depth_bracket == 0 && depth_brace == 0 => {
                    parts.push(std::mem::take(&mut cur));
                    continue;
                }
                _ => {}
            }
        }
        cur.push(ch);
    }
    if !cur.trim().is_empty() {
        parts.push(cur);
    }
    parts
}

pub(super) fn parse_yaml_value_items(raw: &str) -> Vec<String> {
    let s = strip_yaml_scalar(raw);
    let trimmed = s.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('[') && trimmed.ends_with(']') {
        let inner = &trimmed[1..trimmed.len() - 1];
        return split_yaml_top_level(inner, ',')
            .into_iter()
            .map(|item| strip_yaml_scalar(&item))
            .filter(|item| !item.is_empty())
            .collect();
    }
    if trimmed.is_empty() {
        Vec::new()
    } else {
        vec![trimmed.to_string()]
    }
}

pub(super) fn clash_first_scalar(fields: &HashMap<String, Vec<String>>, keys: &[&str]) -> String {
    for k in keys {
        if let Some(vals) = fields.get(*k)
            && let Some(first) = vals.iter().find(|v| !v.trim().is_empty())
        {
            return first.trim().to_string();
        }
    }
    String::new()
}

pub(super) fn normalize_clash_mieru_proxy(
    fields: &HashMap<String, Vec<String>>,
) -> Option<ParsedProxyNode> {
    let ptype = clash_first_scalar(fields, &["type"]).to_ascii_lowercase();
    if ptype != "mieru" {
        return None;
    }
    let host = clash_first_scalar(fields, &["server", "host"]);
    let username = clash_first_scalar(fields, &["username", "user"]);
    let password = clash_first_scalar(fields, &["password", "pass"]);
    if host.is_empty() || username.is_empty() || password.is_empty() {
        return None;
    }

    let auth_port = clash_first_scalar(fields, &["port", "server_port"])
        .parse::<u16>()
        .ok()
        .filter(|&p| p >= 1);

    let mut query_specs: Vec<String> = Vec::new();
    let mut seen_specs: HashSet<String> = HashSet::new();
    let mut has_explicit_range = false;
    for key in ["port-range", "ports", "server_ports", "server-ports"] {
        if let Some(vals) = fields.get(key) {
            for raw_val in vals {
                if !append_mieru_port_specs(
                    raw_val,
                    &mut query_specs,
                    &mut seen_specs,
                    &mut has_explicit_range,
                    true,
                ) {
                    return None;
                }
            }
        }
    }
    if query_specs.is_empty() && auth_port.is_none() {
        return None;
    }

    let transport = clash_first_scalar(fields, &["protocol", "transport", "network"]);
    let multiplexing = clash_first_scalar(fields, &["multiplexing", "mux"]);
    let traffic_pattern = clash_first_scalar(fields, &["traffic-pattern", "traffic_pattern"]);
    let handshake_mode = clash_first_scalar(fields, &["handshake-mode", "handshake_mode"]);
    let tag_override = clash_first_scalar(fields, &["name", "tag"]);

    build_mieru_parsed_node(
        "",
        "mierus",
        host,
        auth_port,
        query_specs,
        has_explicit_range,
        username,
        password,
        (!transport.is_empty()).then_some(transport.as_str()),
        (!multiplexing.is_empty()).then_some(multiplexing.as_str()),
        (!traffic_pattern.is_empty()).then_some(traffic_pattern.as_str()),
        (!handshake_mode.is_empty()).then_some(handshake_mode.as_str()),
        &tag_override,
        None,
    )
}

pub(super) fn split_yaml_kv(line: &str) -> Option<(String, String)> {
    let (raw_k, raw_v) = line.split_once(':')?;
    let key = strip_yaml_scalar(raw_k).trim().to_ascii_lowercase();
    if key.is_empty() {
        return None;
    }
    Some((key, raw_v.trim().to_string()))
}

pub(super) fn clash_bool(fields: &HashMap<String, Vec<String>>, keys: &[&str]) -> Option<bool> {
    let val = clash_first_scalar(fields, keys);
    if val.is_empty() {
        return None;
    }
    match val.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

pub(super) fn build_clash_tls(
    fields: &HashMap<String, Vec<String>>,
    default_host: &str,
    default_tls: bool,
) -> Option<Value> {
    let tls_on = clash_bool(fields, &["tls"]).unwrap_or(default_tls);
    let pbk = clash_first_scalar(
        fields,
        &["reality-opts.public-key", "reality-opts.pbk", "public-key"],
    );
    let sid = clash_first_scalar(
        fields,
        &["reality-opts.short-id", "reality-opts.sid", "short-id"],
    );
    if !tls_on && pbk.is_empty() {
        return None;
    }
    let explicit_sni = clash_first_scalar(fields, &["servername", "sni", "peer"]);
    let sni = if !explicit_sni.is_empty() {
        Some(explicit_sni)
    } else if pbk.is_empty() && !default_host.trim().is_empty() {
        Some(default_host.trim().to_string())
    } else {
        None
    };
    let fp = {
        let v = normalize_utls_fingerprint(&clash_first_scalar(
            fields,
            &["client-fingerprint", "fingerprint", "fp"],
        ));
        if v.is_empty() {
            "chrome".to_string()
        } else {
            v
        }
    };
    let mut tls = Map::new();
    tls.set_bool("enabled", true);
    if let Some(sni_val) = sni {
        tls.set_val("server_name", json!(sni_val));
    }
    tls.set_val("utls", json!({ "enabled": true, "fingerprint": fp }));
    if clash_bool(fields, &["skip-cert-verify", "insecure"]).unwrap_or(false) {
        tls.set_bool("insecure", true);
    }
    if let Some(alpn) = fields.get("alpn").filter(|v| !v.is_empty()) {
        tls.set_val("alpn", json!(alpn));
    }
    if !pbk.is_empty() {
        let mut r_obj = Map::new();
        r_obj.set_bool("enabled", true);
        r_obj.set_val("public_key", json!(pbk));
        r_obj.set_val("short_id", json!(sid));
        if let Some(mlkem) = clash_bool(
            fields,
            &[
                "reality-opts.support-x25519mlkem768",
                "reality-opts.support_x25519mlkem768",
                "reality-opts.supportx25519mlkem768",
                "support-x25519mlkem768",
                "support_x25519mlkem768",
            ],
        ) {
            r_obj.set_val("support_x25519mlkem768", json!(mlkem));
        } else if !clash_first_scalar(
            fields,
            &[
                "reality-opts.mldsa65verify",
                "reality-opts.mldsa65-verify",
                "reality-opts.pqv",
                "pqv",
            ],
        )
        .is_empty()
        {
            r_obj.set_bool("support_x25519mlkem768", true);
        }
        tls.insert("reality".into(), Value::Object(r_obj));
    }
    Some(Value::Object(tls))
}

pub(super) fn build_clash_transport(fields: &HashMap<String, Vec<String>>) -> Option<Value> {
    let net = clash_first_scalar(fields, &["network", "transport"]).to_ascii_lowercase();
    match net.as_str() {
        "ws" => {
            let path = {
                let p = clash_first_scalar(fields, &["ws-opts.path", "path"]);
                if p.is_empty() { "/".to_string() } else { p }
            };
            let host =
                clash_first_scalar(fields, &["ws-opts.headers.host", "ws-opts.host", "host"]);
            let mut tr = Map::new();
            tr.set_str("type", "ws");
            tr.set_val("path", json!(path));
            if !host.is_empty() {
                tr.set_val("headers", json!({ "Host": host }));
            }
            Some(Value::Object(tr))
        }
        "grpc" => {
            let svc = clash_first_scalar(
                fields,
                &[
                    "grpc-opts.grpc-service-name",
                    "grpc-opts.service-name",
                    "grpc-service-name",
                    "servicename",
                ],
            );
            Some(json!({
                "type": "grpc",
                "service_name": svc
            }))
        }
        "h2" | "http" => {
            let path = {
                let p = clash_first_scalar(fields, &["h2-opts.path", "http-opts.path", "path"]);
                if p.is_empty() { "/".to_string() } else { p }
            };
            let mut tr = Map::new();
            tr.set_str("type", "http");
            tr.set_val("path", json!(path));
            if let Some(hosts) = fields
                .get("h2-opts.host")
                .or_else(|| fields.get("http-opts.headers.host"))
                .filter(|v| !v.is_empty())
            {
                tr.set_val("host", json!(hosts));
            }
            Some(Value::Object(tr))
        }
        "httpupgrade" => {
            let path = {
                let p =
                    clash_first_scalar(fields, &["httpupgrade-opts.path", "ws-opts.path", "path"]);
                if p.is_empty() { "/".to_string() } else { p }
            };
            let host = clash_first_scalar(
                fields,
                &[
                    "httpupgrade-opts.host",
                    "httpupgrade-opts.headers.host",
                    "ws-opts.headers.host",
                    "host",
                ],
            );
            let mut tr = Map::new();
            tr.set_str("type", "httpupgrade");
            tr.set_val("path", json!(path));
            if !host.is_empty() {
                tr.set_val("host", json!(host));
            }
            Some(Value::Object(tr))
        }
        "xhttp" | "splithttp" => {
            let mut primary = Map::new();
            let path = clash_first_scalar(fields, &["xhttp-opts.path", "path"]);
            primary.insert(
                "path".into(),
                json!(if path.is_empty() { "/" } else { path.as_str() }),
            );
            let mode = clash_first_scalar(fields, &["xhttp-opts.mode", "mode"]);
            if !mode.is_empty() {
                primary.set_val("mode", json!(mode));
            }
            let host = clash_first_scalar(fields, &["xhttp-opts.host", "host"]);
            if !host.is_empty() {
                primary.set_val("host", json!(host));
            }
            let pad = clash_first_scalar(
                fields,
                &[
                    "xhttp-opts.x-padding-bytes",
                    "xhttp-opts.xpaddingbytes",
                    "x-padding-bytes",
                    "xpaddingbytes",
                    "x_padding_bytes",
                ],
            );
            if !pad.is_empty() {
                primary.set_val("xPaddingBytes", json!(pad));
            }
            let no_grpc = clash_first_scalar(
                fields,
                &[
                    "xhttp-opts.no-grpc-header",
                    "xhttp-opts.nogrpcheader",
                    "nogrpcheader",
                    "no_grpc_header",
                ],
            );
            if !no_grpc.is_empty() {
                primary.set_val("noGRPCHeader", json!(no_grpc));
            }
            let extra_str = clash_first_scalar(fields, &["xhttp-opts.extra", "extra"]);
            let extra_raw = (!extra_str.is_empty()).then_some(Value::String(extra_str));
            Some(build_xhttp_transport(&primary, extra_raw.as_ref(), None))
        }
        "kcp" | "mkcp" => {
            let mut tr = Map::new();
            tr.set_str("type", "kcp");
            let ht = clash_first_scalar(
                fields,
                &[
                    "kcp-opts.header-type",
                    "kcp-opts.header.type",
                    "header-type",
                ],
            );
            if !ht.is_empty() && !ht.eq_ignore_ascii_case("none") {
                tr.set_val("header_type", json!(ht));
            }
            let seed = clash_first_scalar(fields, &["kcp-opts.seed", "seed"]);
            if !seed.is_empty() {
                tr.set_val("seed", json!(seed));
            }
            let dom = clash_first_scalar(
                fields,
                &["kcp-opts.domain", "kcp-opts.header.domain", "domain"],
            );
            if !dom.is_empty() {
                tr.set_val("domain", json!(dom));
            }
            for (dst, keys) in [
                ("mtu", &["kcp-opts.mtu", "mtu"][..]),
                ("tti", &["kcp-opts.tti", "tti"][..]),
                (
                    "uplink_capacity",
                    &["kcp-opts.uplink-capacity", "uplink-capacity"][..],
                ),
                (
                    "downlink_capacity",
                    &["kcp-opts.downlink-capacity", "downlink-capacity"][..],
                ),
                (
                    "read_buffer_size",
                    &["kcp-opts.read-buffer-size", "read-buffer-size"][..],
                ),
                (
                    "write_buffer_size",
                    &["kcp-opts.write-buffer-size", "write-buffer-size"][..],
                ),
            ] {
                if let Ok(v) = clash_first_scalar(fields, keys).parse::<u64>()
                    && v > 0
                {
                    tr.insert(dst.into(), json!(v));
                }
            }
            if clash_bool(fields, &["kcp-opts.congestion", "congestion"]) == Some(true) {
                tr.set_bool("congestion", true);
            }
            if clash_bool(fields, &["kcp-opts.raw", "raw"]) == Some(true) {
                tr.set_bool("raw", true);
            }
            Some(Value::Object(tr))
        }
        "quic" => Some(json!({ "type": "quic" })),
        _ => None,
    }
}

pub(super) fn build_clash_ss_plugin_opts(
    plugin: &str,
    fields: &HashMap<String, Vec<String>>,
) -> String {
    let direct = clash_first_scalar(fields, &["plugin-opts", "plugin_opts"]);
    let mut parts: Vec<String> = Vec::new();
    if !direct.is_empty() {
        parts.push(direct);
    }
    let is_obfs = matches!(
        plugin.trim().to_ascii_lowercase().as_str(),
        "obfs" | "obfs-local" | "simple-obfs"
    );
    let mode = clash_first_scalar(fields, &["plugin-opts.mode", "plugin-opts.obfs"]);
    if !mode.is_empty() {
        if is_obfs {
            parts.push(format!("obfs={mode}"));
        } else {
            parts.push(format!("mode={mode}"));
        }
    }
    let host = clash_first_scalar(fields, &["plugin-opts.host", "plugin-opts.obfs-host"]);
    if !host.is_empty() {
        if is_obfs {
            parts.push(format!("obfs-host={host}"));
        } else {
            parts.push(format!("host={host}"));
        }
    }
    let path = clash_first_scalar(fields, &["plugin-opts.path"]);
    if !path.is_empty() {
        parts.push(format!("path={path}"));
    }
    if clash_bool(fields, &["plugin-opts.tls"]) == Some(true) {
        parts.push("tls".to_string());
    }
    if clash_bool(
        fields,
        &["plugin-opts.skip-cert-verify", "plugin-opts.insecure"],
    ) == Some(true)
    {
        parts.push("skip-cert-verify=true".to_string());
    }
    if let Some(mux) = clash_bool(fields, &["plugin-opts.mux"]) {
        parts.push(format!("mux={mux}"));
    }
    parts.join(";")
}

pub(super) fn normalize_clash_proxy(
    fields: &HashMap<String, Vec<String>>,
    idx: usize,
) -> Option<ParsedProxyNode> {
    let ptype = clash_first_scalar(fields, &["type"]).to_ascii_lowercase();
    if ptype == "mieru" {
        return normalize_clash_mieru_proxy(fields);
    }
    let host = clash_first_scalar(fields, &["server", "host"]);
    let port = clash_first_scalar(fields, &["port", "server_port"])
        .parse::<u16>()
        .ok()
        .filter(|&p| p >= 1)?;
    if host.is_empty() {
        return None;
    }
    let raw_tag = clash_first_scalar(fields, &["name", "tag"]);
    let tag = if raw_tag.is_empty() {
        format!("{ptype}-{host}:{port}-{idx}")
    } else {
        raw_tag
    };
    let country = detect_country_code(&tag);

    let (protocol, outbound_json) = match ptype.as_str() {
        "vless" => {
            let uuid = clash_first_scalar(fields, &["uuid"]);
            if uuid.is_empty() {
                return None;
            }
            let mut obj = json_obj_typed("vless", &tag);
            obj.set_val("server", json!(host));
            obj.set_val("server_port", json!(port));
            obj.set_val("uuid", json!(uuid));
            let flow = clash_first_scalar(fields, &["flow"]);
            if !flow.is_empty() {
                obj.set_val("flow", json!(flow));
            }
            let enc = clash_first_scalar(fields, &["encryption"]);
            if !enc.is_empty() && enc != "none" {
                obj.set_val("encryption", json!(enc));
            }
            if let Some(tls) = build_clash_tls(fields, &host, false) {
                obj.insert("tls".into(), tls);
            }
            if let Some(tr) = build_clash_transport(fields) {
                obj.insert("transport".into(), tr);
            }
            ("vless".to_string(), Value::Object(obj))
        }
        "vmess" => {
            let uuid = clash_first_scalar(fields, &["uuid"]);
            if uuid.is_empty() {
                return None;
            }
            let mut obj = json_obj_typed("vmess", &tag);
            obj.set_val("server", json!(host));
            obj.set_val("server_port", json!(port));
            obj.set_val("uuid", json!(uuid));
            let cipher = clash_first_scalar(fields, &["cipher", "security"]);
            obj.insert(
                "security".into(),
                json!(if cipher.is_empty() { "auto" } else { &cipher }),
            );
            if let Some(aid) = clash_first_scalar(fields, &["alterid", "alter_id"])
                .parse::<u64>()
                .ok()
                .filter(|&a| a > 0)
            {
                obj.set_val("alter_id", json!(aid));
            }
            if let Some(tls) = build_clash_tls(fields, &host, false) {
                obj.insert("tls".into(), tls);
            }
            if let Some(tr) = build_clash_transport(fields) {
                obj.insert("transport".into(), tr);
            }
            ("vmess".to_string(), Value::Object(obj))
        }
        "trojan" => {
            let password = clash_first_scalar(fields, &["password"]);
            if password.is_empty() {
                return None;
            }
            let mut obj = json_obj_typed("trojan", &tag);
            obj.set_val("server", json!(host));
            obj.set_val("server_port", json!(port));
            obj.set_val("password", json!(password));
            if let Some(tls) = build_clash_tls(fields, &host, true) {
                obj.insert("tls".into(), tls);
            }
            if let Some(tr) = build_clash_transport(fields) {
                obj.insert("transport".into(), tr);
            }
            ("trojan".to_string(), Value::Object(obj))
        }
        "ss" | "shadowsocks" => {
            let method = clash_first_scalar(fields, &["cipher", "method"]);
            let password = clash_first_scalar(fields, &["password"]);
            if method.is_empty() {
                return None;
            }
            let mut obj = json_obj_typed("shadowsocks", &tag);
            obj.set_val("server", json!(host));
            obj.set_val("server_port", json!(port));
            obj.set_val("method", json!(method));
            obj.set_val("password", json!(password));
            let plugin_raw = clash_first_scalar(fields, &["plugin"]);
            let plugin_opts_raw = build_clash_ss_plugin_opts(&plugin_raw, fields);
            if !plugin_raw.is_empty() {
                let norm_plugin = if plugin_raw.eq_ignore_ascii_case("obfs") {
                    "obfs-local".to_string()
                } else {
                    plugin_raw
                };
                obj.set_val("plugin", json!(norm_plugin));
                if !plugin_opts_raw.is_empty() {
                    obj.set_val("plugin_opts", json!(plugin_opts_raw));
                }
            } else if let Some(tr) = build_clash_transport(fields) {
                obj.insert("transport".into(), tr);
            }
            ("ss".to_string(), Value::Object(obj))
        }
        "hysteria2" | "hy2" => {
            let password = clash_first_scalar(fields, &["password", "auth"]);
            let mut obj = json_obj_typed("hysteria2", &tag);
            obj.set_val("server", json!(host));
            obj.set_val("server_port", json!(port));
            obj.set_val("password", json!(password));
            let mut tls = build_clash_tls(fields, &host, true)
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();
            tls.remove("utls");
            if !tls.contains_key("alpn") {
                tls.set_val("alpn", json!(["h3"]));
            }
            obj.insert("tls".into(), Value::Object(tls));
            let obfs = clash_first_scalar(fields, &["obfs"]);
            if !obfs.is_empty() && obfs != "none" {
                obj.insert(
                    "obfs".into(),
                    json!({
                        "type": obfs,
                        "password": clash_first_scalar(fields, &["obfs-password"])
                    }),
                );
            }
            ("hysteria2".to_string(), Value::Object(obj))
        }
        "tuic" => {
            let uuid = clash_first_scalar(fields, &["uuid"]);
            let password = clash_first_scalar(fields, &["password"]);
            let mut obj = json_obj_typed("tuic", &tag);
            obj.set_val("server", json!(host));
            obj.set_val("server_port", json!(port));
            obj.set_val("uuid", json!(uuid));
            obj.set_val("password", json!(password));
            let cc = clash_first_scalar(fields, &["congestion-controller", "congestion_control"]);
            obj.insert(
                "congestion_control".into(),
                json!(if cc.is_empty() { "bbr" } else { &cc }),
            );
            let udp_mode = clash_first_scalar(fields, &["udp-relay-mode", "udp_relay_mode"]);
            if !udp_mode.is_empty() {
                obj.set_val("udp_relay_mode", json!(udp_mode));
            }
            let mut tls = build_clash_tls(fields, &host, true)
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();
            tls.remove("utls");
            if !tls.contains_key("alpn") {
                tls.set_val("alpn", json!(["h3"]));
            }
            obj.insert("tls".into(), Value::Object(tls));
            ("tuic".to_string(), Value::Object(obj))
        }
        "wireguard" | "wg" | "awg" | "amneziawg" => {
            let priv_key = clash_first_scalar(fields, &["private-key", "private_key"]);
            let pub_key = clash_first_scalar(fields, &["public-key", "public_key"]);
            if priv_key.is_empty() || pub_key.is_empty() {
                return None;
            }
            let mut obj = json_obj_typed("wireguard", &tag);
            obj.set_val("server", json!(host));
            obj.set_val("server_port", json!(port));
            obj.set_val("private_key", json!(priv_key));
            obj.set_val("peer_public_key", json!(pub_key));
            let psk = clash_first_scalar(fields, &["pre-shared-key", "preshared-key", "psk"]);
            if !psk.is_empty() {
                obj.set_val("pre_shared_key", json!(psk));
            }
            let mut addrs = Vec::new();
            let ip4 = clash_first_scalar(fields, &["ip"]);
            if !ip4.is_empty() {
                addrs.push(if ip4.contains('/') {
                    ip4
                } else {
                    format!("{ip4}/32")
                });
            }
            let ip6 = clash_first_scalar(fields, &["ipv6"]);
            if !ip6.is_empty() {
                addrs.push(if ip6.contains('/') {
                    ip6
                } else {
                    format!("{ip6}/128")
                });
            }
            if addrs.is_empty() {
                addrs.push("10.0.0.2/32".to_string());
            }
            obj.set_val("local_address", json!(addrs));
            if let Some(mtu) = clash_first_scalar(fields, &["mtu"])
                .parse::<u16>()
                .ok()
                .filter(|&m| m >= 576)
            {
                obj.set_val("mtu", json!(mtu));
            }
            if let Some(res_vals) = fields.get("reserved") {
                let bytes: Vec<u8> = res_vals
                    .iter()
                    .filter_map(|v| v.trim().parse::<u8>().ok())
                    .collect();
                if !bytes.is_empty() {
                    obj.set_val("reserved", json!(bytes));
                }
            }
            for awg_num_key in ["jc", "jmin", "jmax", "s1", "s2", "s3", "s4"] {
                let raw = clash_first_scalar(
                    fields,
                    &[awg_num_key, &format!("amnezia-wg-option.{awg_num_key}")],
                );
                if let Ok(v) = raw.parse::<i64>()
                    && v > 0
                {
                    obj.insert(awg_num_key.into(), json!(v));
                }
            }
            for h_key in ["h1", "h2", "h3", "h4"] {
                let raw =
                    clash_first_scalar(fields, &[h_key, &format!("amnezia-wg-option.{h_key}")]);
                if !raw.is_empty()
                    && raw != "0"
                    && let Some(v) = parse_awg_h_value(&raw)
                {
                    obj.insert(h_key.into(), v);
                }
            }
            for cps_key in ["i1", "i2", "i3", "i4", "i5", "j1", "j2", "j3"] {
                let raw =
                    clash_first_scalar(fields, &[cps_key, &format!("amnezia-wg-option.{cps_key}")]);
                if let Some(norm) = normalize_awg_tag_chain(&raw) {
                    obj.insert(cps_key.into(), json!(norm));
                }
            }
            ("wireguard".to_string(), Value::Object(obj))
        }
        "anytls" => {
            let password = clash_first_scalar(fields, &["password"]);
            let mut obj = json_obj_typed("anytls", &tag);
            obj.set_val("server", json!(host));
            obj.set_val("server_port", json!(port));
            obj.set_val("password", json!(password));
            if let Some(tls) = build_clash_tls(fields, &host, true) {
                obj.insert("tls".into(), tls);
            }
            ("anytls".to_string(), Value::Object(obj))
        }
        "snell" => {
            let psk = clash_first_scalar(fields, &["psk", "password"]);
            if psk.is_empty() {
                return None;
            }
            let raw_version = clash_first_scalar(fields, &["version"]);
            let version = if raw_version.is_empty() {
                5
            } else {
                raw_version
                    .parse::<u64>()
                    .ok()
                    .filter(|v| (4..=6).contains(v))?
            };
            let mut obj = json_obj_typed("snell", &tag);
            obj.set_val("server", json!(host));
            obj.set_val("server_port", json!(port));
            obj.set_val("psk", json!(psk));
            obj.set_val("version", json!(version));
            let obfs_mode = clash_first_scalar(fields, &["obfs-opts.mode", "obfs"]);
            if version != 6 && matches!(obfs_mode.to_ascii_lowercase().as_str(), "http" | "tls") {
                let mut om = Map::new();
                om.set_val("mode", json!(obfs_mode.to_ascii_lowercase()));
                let oh = clash_first_scalar(fields, &["obfs-opts.host", "host"]);
                if !oh.is_empty() {
                    om.set_val("host", json!(oh));
                }
                obj.insert("obfs".into(), Value::Object(om));
            }
            ("snell".to_string(), Value::Object(obj))
        }
        "naive" => {
            let mut obj = json_obj_typed("naive", &tag);
            obj.set_val("server", json!(host));
            obj.set_val("server_port", json!(port));
            let u = clash_first_scalar(fields, &["username", "user"]);
            let p = clash_first_scalar(fields, &["password", "pass"]);
            if !u.is_empty() {
                obj.set_val("username", json!(u));
            }
            if !p.is_empty() {
                obj.set_val("password", json!(p));
            }
            if let Some(tls) = build_clash_tls(fields, &host, true) {
                obj.insert("tls".into(), tls);
            }
            ("naive".to_string(), Value::Object(obj))
        }
        "socks5" | "socks" | "http" | "https" | "trusttunnel" | "openconnect" | "anyconnect"
        | "globalprotect" | "gp" => {
            let mut obj = Map::new();
            let mapped = match ptype.as_str() {
                "http" | "https" => "http",
                "trusttunnel" => "trusttunnel",
                "openconnect" | "anyconnect" | "globalprotect" | "gp" => "openconnect",
                _ => "socks",
            };
            obj.set_val("type", json!(mapped));
            obj.set_val("tag", json!(tag));
            obj.set_val("server", json!(host));
            obj.set_val("server_port", json!(port));
            let u = clash_first_scalar(fields, &["username", "user"]);
            let p = clash_first_scalar(fields, &["password", "pass"]);
            if !u.is_empty() {
                obj.set_val("username", json!(u));
                if !p.is_empty() {
                    obj.set_val("password", json!(p));
                }
            } else if !p.is_empty() {
                obj.set_val("password", json!(p));
            }
            if mapped == "openconnect" {
                let raw_flavor = clash_first_scalar(fields, &["flavor"]);
                let default_fl = if matches!(ptype.as_str(), "globalprotect" | "gp") {
                    "globalprotect"
                } else {
                    "anyconnect"
                };
                let flavor = normalize_openconnect_flavor(if raw_flavor.is_empty() {
                    default_fl
                } else {
                    raw_flavor.as_str()
                });
                obj.set_val("flavor", json!(flavor));
                let cookie = clash_first_scalar(fields, &["cookie"]);
                if !cookie.is_empty() {
                    obj.set_val("cookie", json!(cookie));
                }
                let hip = clash_first_scalar(fields, &["hip_report", "hip-report"]);
                if matches!(
                    hip.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes"
                ) {
                    obj.set_bool("hip_report", true);
                }
            }
            let force_tls = matches!(
                ptype.as_str(),
                "https" | "trusttunnel" | "openconnect" | "anyconnect" | "globalprotect" | "gp"
            );
            if let Some(tls) = build_clash_tls(fields, &host, force_tls) {
                obj.insert("tls".into(), tls);
            }
            (mapped.to_string(), Value::Object(obj))
        }
        "shadow-tls" | "shadowtls" => {
            let pw = clash_first_scalar(fields, &["password"]);
            if pw.is_empty() {
                return None;
            }
            let ver = clash_first_scalar(fields, &["version"])
                .parse::<u64>()
                .ok()
                .unwrap_or(3);
            let mut obj = json_obj_typed("shadowtls", &tag);
            obj.set_val("server", json!(host));
            obj.set_val("server_port", json!(port));
            obj.set_val("version", json!(ver));
            obj.set_val("password", json!(pw));
            if let Some(tls) = build_clash_tls(fields, &host, true) {
                obj.insert("tls".into(), tls);
            }
            ("shadowtls".to_string(), Value::Object(obj))
        }
        "mieru" => {
            let username = clash_first_scalar(fields, &["username", "user"]);
            let password = clash_first_scalar(fields, &["password", "pass"]);
            if username.is_empty() || password.is_empty() {
                return None;
            }
            let tr = clash_first_scalar(fields, &["transport"]);
            let mut obj = json_obj_typed("mieru", &tag);
            obj.set_val("server", json!(host));
            obj.set_val("server_port", json!(port));
            obj.set_val("username", json!(username));
            obj.set_val("password", json!(password));
            obj.insert(
                "transport".into(),
                json!(if tr.is_empty() { "TCP" } else { tr.as_str() }),
            );
            let mux = clash_first_scalar(fields, &["multiplexing"]);
            if !mux.is_empty() {
                obj.set_val("multiplexing", json!(mux));
            }
            ("mieru".to_string(), Value::Object(obj))
        }
        "tg" | "mtproto" | "telegram" => {
            let secret = clash_first_scalar(fields, &["secret"]);
            if secret.is_empty() {
                return None;
            }
            let mut obj = json_obj_typed("mtproto", &tag);
            obj.set_val("server", json!(host));
            obj.set_val("server_port", json!(port));
            obj.set_val("secret", json!(secret));
            ("mtproto".to_string(), Value::Object(obj))
        }
        "tewfai" => {
            let uuid = clash_first_scalar(fields, &["uuid"]);
            if uuid.is_empty() {
                return None;
            }
            let mut obj = json_obj_typed("tewfai", &tag);
            obj.set_val("server", json!(host));
            obj.set_val("server_port", json!(port));
            obj.set_val("uuid", json!(uuid));
            let pw = clash_first_scalar(fields, &["password", "pass"]);
            if !pw.is_empty() {
                obj.set_val("password", json!(pw));
            }
            if let Some(tls) = build_clash_tls(fields, &host, true) {
                obj.insert("tls".into(), tls);
            }
            ("tewfai".to_string(), Value::Object(obj))
        }
        "masque" => {
            let mut obj = json_obj_typed("masque", &tag);
            obj.set_val("server", json!(host));
            obj.set_val("server_port", json!(port));
            for (k_src, k_dst) in [
                ("profile", "profile"),
                ("vhttp", "vhttp"),
                ("private-key", "private_key"),
                ("private_key", "private_key"),
                ("public-key", "public_key"),
                ("public_key", "public_key"),
                ("ip", "ip"),
                ("ipv6", "ipv6"),
            ] {
                let v = clash_first_scalar(fields, &[k_src]);
                if !v.is_empty() {
                    obj.insert(k_dst.into(), json!(v));
                }
            }
            if let Some(tls) = build_clash_tls(fields, &host, true) {
                obj.insert("tls".into(), tls);
            }
            ("masque".to_string(), Value::Object(obj))
        }
        _ => return None,
    };

    Some(ParsedProxyNode {
        tag,
        protocol,
        server: host,
        server_port: port,
        country,
        raw_uri: String::new(),
        outbound_json,
    })
}

pub(super) fn insert_clash_yaml_kv(
    fields: &mut HashMap<String, Vec<String>>,
    prefix: &str,
    key: &str,
    raw_val: &str,
) -> Option<String> {
    let full_key = if prefix.is_empty() {
        key.to_string()
    } else {
        format!("{prefix}.{key}")
    };
    let val_trim = raw_val.trim();
    if val_trim.starts_with('{') && val_trim.ends_with('}') {
        let inner = &val_trim[1..val_trim.len() - 1];
        for pair in split_yaml_top_level(inner, ',') {
            if let Some((ik, iv)) = split_yaml_kv(&pair) {
                insert_clash_yaml_kv(fields, &full_key, &ik, &iv);
            }
        }
        return None;
    }
    let items = parse_yaml_value_items(raw_val);
    if items.is_empty() {
        Some(full_key)
    } else {
        fields.insert(full_key, items);
        None
    }
}

pub(crate) fn parse_clash_yaml_subscription_payload(decoded: &str) -> Option<Vec<ParsedProxyNode>> {
    let text = decoded.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut in_proxies = false;
    let mut item_indent: Option<usize> = None;
    let mut base_key_indent: Option<usize> = None;
    let mut sub_map_stack: Vec<(usize, String)> = Vec::new();
    let mut pending_parent: Option<(usize, String)> = None;
    let mut current: Option<HashMap<String, Vec<String>>> = None;
    let mut current_list_key: Option<String> = None;
    let mut nodes: Vec<ParsedProxyNode> = Vec::new();
    let mut taken_tags: HashSet<String> = HashSet::new();

    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "---" {
            continue;
        }
        let indent = raw_line
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .count();

        if !in_proxies {
            let trimmed_lc = trimmed.to_ascii_lowercase();
            if indent == 0
                && (trimmed_lc == "proxies:"
                    || trimmed_lc.starts_with("proxies: ")
                    || trimmed_lc.starts_with("proxies:#")
                    || trimmed_lc == "proxy:"
                    || trimmed_lc.starts_with("proxy: ")
                    || trimmed_lc.starts_with("proxy:#"))
            {
                in_proxies = true;
            }
            continue;
        }

        if indent == 0 && !trimmed.starts_with('-') {
            break;
        }

        let is_dash = trimmed == "-" || trimmed.starts_with("- ");
        if is_dash && item_indent.is_none_or(|expected| indent == expected) {
            if let Some(fields) = current.take()
                && let Some(mut node) = normalize_clash_proxy(&fields, nodes.len())
            {
                assign_unique_node_tag(&mut node, &mut taken_tags);
                nodes.push(node);
            }
            item_indent = Some(indent);
            base_key_indent = None;
            sub_map_stack.clear();
            pending_parent = None;
            current_list_key = None;
            let mut fields: HashMap<String, Vec<String>> = HashMap::new();
            let dash_rest = trimmed.strip_prefix('-').unwrap_or("");
            let dash_ws = dash_rest.len() - dash_rest.trim_start().len();
            let key_indent = indent + 1 + dash_ws;
            let after_dash = strip_yaml_trailing_comment(dash_rest);
            if after_dash.starts_with('{') && after_dash.ends_with('}') {
                let inner = &after_dash[1..after_dash.len() - 1];
                for pair in split_yaml_top_level(inner, ',') {
                    if let Some((k, v)) = split_yaml_kv(&pair) {
                        insert_clash_yaml_kv(&mut fields, "", &k, &v);
                    }
                }
            } else if !after_dash.is_empty()
                && let Some((k, v)) = split_yaml_kv(after_dash)
                && let Some(list_k) = insert_clash_yaml_kv(&mut fields, "", &k, &v)
            {
                current_list_key = Some(list_k.clone());
                pending_parent = Some((key_indent, list_k));
            }
            current = Some(fields);
            continue;
        }

        let Some(fields) = current.as_mut() else {
            continue;
        };

        if is_dash {
            if let Some(list_key) = current_list_key.as_ref() {
                let val_str = trimmed.strip_prefix('-').unwrap_or("").trim();
                let item = strip_yaml_scalar(val_str);
                if !item.is_empty() {
                    fields.entry(list_key.clone()).or_default().push(item);
                }
            }
            continue;
        }

        let base_k = *base_key_indent.get_or_insert(indent);
        while sub_map_stack
            .last()
            .is_some_and(|(parent_ind, _)| indent <= *parent_ind)
        {
            sub_map_stack.pop();
        }
        if let Some((pend_ind, pend_name)) = pending_parent.take()
            && indent > pend_ind
        {
            sub_map_stack.push((pend_ind, pend_name));
        }
        if sub_map_stack.is_empty() && indent > base_k {
            continue;
        }

        let prefix = sub_map_stack.last().map(|(_, p)| p.as_str()).unwrap_or("");
        current_list_key = None;
        if let Some((k, v)) = split_yaml_kv(trimmed)
            && let Some(sub_k) = insert_clash_yaml_kv(fields, prefix, &k, &v)
        {
            current_list_key = Some(sub_k.clone());
            pending_parent = Some((indent, sub_k));
        }
    }

    if let Some(fields) = current.take()
        && let Some(mut node) = normalize_clash_proxy(&fields, nodes.len())
    {
        assign_unique_node_tag(&mut node, &mut taken_tags);
        nodes.push(node);
    }

    if nodes.is_empty() { None } else { Some(nodes) }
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
    let mut seen_raw_uris: HashSet<String> = HashSet::new();
    for node in &mut nodes {
        assign_unique_node_tag(node, &mut taken_tags);
        if !node.raw_uri.trim().is_empty() {
            seen_raw_uris.insert(node.raw_uri.trim().to_string());
        }
    }
    for (idx, link) in src.proxy_links.iter().enumerate() {
        let trimmed = link.trim();
        if !trimmed.is_empty() && seen_raw_uris.contains(trimmed) {
            continue;
        }
        if let Some(mut node) = parse_proxy_uri(link, idx) {
            assign_unique_node_tag(&mut node, &mut taken_tags);
            if !node.raw_uri.trim().is_empty() {
                seen_raw_uris.insert(node.raw_uri.trim().to_string());
            }
            nodes.push(node);
        }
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

pub(super) fn strip_ini_comment(raw: &str, preserve_semicolons: bool) -> &str {
    let mut in_angle = false;
    let mut prev_space = true;
    let bytes = raw.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'<' {
            in_angle = true;
        } else if b == b'>' {
            in_angle = false;
        } else if !in_angle
            && (b == b'#' || (!preserve_semicolons && b == b';'))
            && (i == 0 || prev_space)
        {
            return raw[..i].trim_end();
        }
        prev_space = b == b' ' || b == b'\t';
    }
    raw.trim_end()
}
