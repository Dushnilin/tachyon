use super::*;

pub fn parse_proxy_uri(uri: &str, idx: usize) -> Option<ParsedProxyNode> {
    let uri = uri.trim();
    if uri.is_empty() || uri.starts_with('#') {
        return None;
    }
    let lower_uri = uri.to_ascii_lowercase();
    if (lower_uri.starts_with("fptn:") || lower_uri.starts_with("fptnb:"))
        && !lower_uri.starts_with("fptn://")
        && !lower_uri.starts_with("fptnb://")
        && let Some(first) = parse_fptn_token_nodes(uri).into_iter().next()
    {
        return Some(first);
    }

    let (scheme, rest) = uri.split_once("://")?;
    let scheme_lower = scheme.to_ascii_lowercase();

    if matches!(scheme_lower.as_str(), "csqtt" | "wdtt" | "qwdtt") {
        return parse_wdtt_uri(uri, &scheme_lower, rest, idx);
    }
    if scheme_lower == "vmess" {
        return parse_vmess_uri(uri, rest, idx);
    }
    if matches!(scheme_lower.as_str(), "mieru" | "mierus") {
        return parse_mieru_uri(uri, &scheme_lower, rest);
    }
    if scheme_lower == "vpn" {
        return parse_vpn_uri(uri, rest, idx);
    }
    if scheme_lower == "phobos" {
        return parse_phobos_uri(uri, rest, idx);
    }
    if (scheme_lower == "fptn" || scheme_lower == "fptnb")
        && let Some(first) = parse_fptn_token_nodes(uri).into_iter().next()
    {
        return Some(first);
    }

    let (before_hash, raw_tag) = match rest.split_once('#') {
        Some((b, t)) => (b, url_decode_percent(t)),
        None => (rest, String::new()),
    };
    let (authority_and_path, query_str) = match before_hash.split_once('?') {
        Some((a, q)) => (a, q),
        None => (before_hash, ""),
    };
    let params = parse_query_params(query_str);

    let (userinfo, host_port_path) = match authority_and_path.rsplit_once('@') {
        Some((u, hp)) => (url_decode_percent(u), hp.to_string()),
        None if scheme_lower == "ss" || scheme_lower == "shadowsocks" => {
            if let Some(decoded) = decode_b64_flex(authority_and_path.trim_end_matches('/'))
                .and_then(|b| String::from_utf8(b).ok())
                && let Some((u, hp)) = decoded.rsplit_once('@')
            {
                (u.to_string(), hp.to_string())
            } else {
                (String::new(), authority_and_path.to_string())
            }
        }
        None => (String::new(), authority_and_path.to_string()),
    };
    let default_port = match scheme_lower.as_str() {
        "ss" | "shadowsocks" => 8388,
        "socks" | "socks5" | "socks5h" | "socks4" | "socks4a" => 1080,
        "http" => 80,
        "wg" | "wireguard" | "awg" | "amneziawg" => 51820,
        "openvpn" | "ovpn" => 1194,
        _ => 443,
    };
    let host_port = host_port_path.split('/').next().unwrap_or(&host_port_path);
    let (host, port) = split_host_port(host_port, default_port)?;

    let tag = if !raw_tag.trim().is_empty() {
        raw_tag.trim().to_string()
    } else {
        format!("{scheme_lower}-{host}:{port}-{idx}")
    };
    let country = detect_country_code(&tag);

    let outbound_json = match scheme_lower.as_str() {
        "vless" => {
            let mut obj = Map::new();
            obj.insert("type".into(), json!("vless"));
            obj.insert("tag".into(), json!(tag));
            obj.insert("server".into(), json!(host));
            obj.insert("server_port".into(), json!(port));
            obj.insert("uuid".into(), json!(userinfo));
            if let Some(flow) = params
                .get("flow")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                let norm_flow = if flow.eq_ignore_ascii_case("xtls-rprx-vision-udp443") {
                    "xtls-rprx-vision"
                } else {
                    flow
                };
                obj.insert("flow".into(), json!(norm_flow));
            }
            if let Some(enc) = params
                .get("encryption")
                .filter(|s| !s.is_empty() && *s != "none")
            {
                obj.insert("encryption".into(), json!(enc));
            }
            if let Some(tls) = build_tls_object(&params, &host) {
                obj.insert("tls".into(), tls);
            }
            if let Some(tr) = build_transport_object(&params) {
                obj.insert("transport".into(), tr);
            }
            if let Some(fm) = extract_preserved_finalmask_from_params(&params) {
                obj.insert("finalmask".into(), fm);
            }
            Value::Object(obj)
        }
        "trojan" | "trojan-go" => {
            let mut obj = Map::new();
            obj.insert("type".into(), json!("trojan"));
            obj.insert("tag".into(), json!(tag));
            obj.insert("server".into(), json!(host));
            obj.insert("server_port".into(), json!(port));
            obj.insert("password".into(), json!(userinfo));
            if let Some(tls) = build_tls_object_with_default(&params, &host, true) {
                obj.insert("tls".into(), tls);
            }
            if let Some(tr) = build_transport_object(&params) {
                obj.insert("transport".into(), tr);
            }
            if let Some(fm) = extract_preserved_finalmask_from_params(&params) {
                obj.insert("finalmask".into(), fm);
            }
            Value::Object(obj)
        }
        "ss" | "shadowsocks" => {
            let (method, password) = decode_ss_userinfo(&userinfo)?;
            let mut obj = Map::new();
            obj.insert("type".into(), json!("shadowsocks"));
            obj.insert("tag".into(), json!(tag));
            obj.insert("server".into(), json!(host));
            obj.insert("server_port".into(), json!(port));
            obj.insert("method".into(), json!(method));
            obj.insert("password".into(), json!(password));
            if let Some(plugin_raw) = params
                .get("plugin")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                let (plugin, plugin_opts) = plugin_raw
                    .split_once(';')
                    .map(|(p, o)| (p.trim(), o.trim()))
                    .unwrap_or((plugin_raw, ""));
                if !plugin.is_empty() {
                    obj.insert("plugin".into(), json!(plugin));
                }
                if !plugin_opts.is_empty() {
                    obj.insert("plugin_opts".into(), json!(plugin_opts));
                }
            } else if let Some(tr) = build_transport_object(&params) {
                obj.insert("transport".into(), tr);
            }
            Value::Object(obj)
        }
        "hysteria2" | "hy2" => {
            let sni = params
                .get("sni")
                .or_else(|| params.get("peer"))
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&host)
                .to_string();
            let insecure = params
                .get("insecure")
                .or_else(|| params.get("allowinsecure"))
                .or_else(|| params.get("allow_insecure"))
                .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
            let alpn: Vec<String> = params
                .get("alpn")
                .map(|s| {
                    s.split(',')
                        .map(str::trim)
                        .filter(|v| !v.is_empty())
                        .map(String::from)
                        .collect()
                })
                .filter(|v: &Vec<String>| !v.is_empty())
                .unwrap_or_else(|| vec!["h3".to_string()]);
            let mut obj = Map::new();
            obj.insert("type".into(), json!("hysteria2"));
            obj.insert("tag".into(), json!(tag));
            obj.insert("server".into(), json!(host));
            obj.insert("server_port".into(), json!(port));
            if let Some(mport) = params
                .get("mport")
                .or_else(|| params.get("ports"))
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                let ports: Vec<String> = mport
                    .split(',')
                    .map(|p| p.trim().replace('-', ":"))
                    .filter(|p| !p.is_empty())
                    .collect();
                if !ports.is_empty() {
                    obj.insert("server_ports".into(), json!(ports));
                }
            }
            obj.insert("password".into(), json!(userinfo));
            let mut tls = Map::new();
            tls.insert("enabled".into(), json!(true));
            tls.insert("server_name".into(), json!(sni));
            tls.insert("insecure".into(), json!(insecure));
            tls.insert("alpn".into(), json!(alpn));
            if let Some(pin) = params
                .get("pinsha256")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                tls.insert("certificate_public_key_sha256".into(), json!([pin]));
            }
            obj.insert("tls".into(), Value::Object(tls));
            if let Some(obfs) = params.get("obfs").filter(|s| !s.is_empty() && *s != "none") {
                let obfs_pw = params
                    .get("obfs-password")
                    .or_else(|| params.get("obfs_password"))
                    .cloned()
                    .unwrap_or_default();
                obj.insert(
                    "obfs".into(),
                    json!({
                        "type": obfs,
                        "password": obfs_pw
                    }),
                );
            }
            if let Some(up) = params
                .get("upmbps")
                .or_else(|| params.get("up_mbps"))
                .or_else(|| params.get("up"))
                .and_then(|s| parse_hy2_mbps_str(s))
            {
                obj.insert("up_mbps".into(), json!(up));
            }
            if let Some(down) = params
                .get("downmbps")
                .or_else(|| params.get("down_mbps"))
                .or_else(|| params.get("down"))
                .and_then(|s| parse_hy2_mbps_str(s))
            {
                obj.insert("down_mbps".into(), json!(down));
            }
            Value::Object(obj)
        }
        "tuic" | "tuic5" => {
            let (uuid, password) = userinfo.split_once(':').unwrap_or((userinfo.as_str(), ""));
            let sni = params
                .get("sni")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(&host);
            let insecure = params
                .get("allowinsecure")
                .or_else(|| params.get("allow_insecure"))
                .or_else(|| params.get("insecure"))
                .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
            let alpn: Vec<String> = params
                .get("alpn")
                .map(|s| {
                    s.split(',')
                        .map(str::trim)
                        .filter(|v| !v.is_empty())
                        .map(String::from)
                        .collect()
                })
                .filter(|v: &Vec<String>| !v.is_empty())
                .unwrap_or_else(|| vec!["h3".to_string()]);
            let mut obj = Map::new();
            obj.insert("type".into(), json!("tuic"));
            obj.insert("tag".into(), json!(tag));
            obj.insert("server".into(), json!(host));
            obj.insert("server_port".into(), json!(port));
            obj.insert("uuid".into(), json!(uuid));
            obj.insert("password".into(), json!(password));
            obj.insert(
                "congestion_control".into(),
                json!(
                    params
                        .get("congestion_control")
                        .cloned()
                        .unwrap_or_else(|| "bbr".to_string())
                ),
            );
            if let Some(udp_mode) = params
                .get("udp_relay_mode")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
            {
                obj.insert("udp_relay_mode".into(), json!(udp_mode));
            }
            let mut tls = Map::new();
            tls.insert("enabled".into(), json!(true));
            tls.insert("server_name".into(), json!(sni));
            tls.insert("alpn".into(), json!(alpn));
            if insecure {
                tls.insert("insecure".into(), json!(true));
            }
            obj.insert("tls".into(), Value::Object(tls));
            Value::Object(obj)
        }
        "anytls" => {
            let sni = params
                .get("sni")
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&host)
                .to_string();
            let insecure = params
                .get("insecure")
                .or_else(|| params.get("allowinsecure"))
                .or_else(|| params.get("allow_insecure"))
                .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
            let mut tls = Map::new();
            tls.insert("enabled".into(), json!(true));
            tls.insert("server_name".into(), json!(sni));
            if insecure {
                tls.insert("insecure".into(), json!(true));
            }
            if let Some(alpn_raw) = params.get("alpn").filter(|s| !s.trim().is_empty()) {
                let alpn: Vec<&str> = alpn_raw
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect();
                if !alpn.is_empty() {
                    tls.insert("alpn".into(), json!(alpn));
                }
            }
            if let Some(fp_raw) = params
                .get("fp")
                .or_else(|| params.get("fingerprint"))
                .filter(|s| !s.trim().is_empty())
            {
                let fp = normalize_utls_fingerprint(fp_raw);
                if !fp.is_empty() {
                    tls.insert("utls".into(), json!({ "enabled": true, "fingerprint": fp }));
                }
            }
            json!({
                "type": "anytls",
                "tag": tag,
                "server": host,
                "server_port": port,
                "password": userinfo,
                "tls": Value::Object(tls)
            })
        }
        "wg" | "wireguard" | "awg" | "amneziawg" => {
            let mut obj = Map::new();
            obj.insert("type".into(), json!("wireguard"));
            obj.insert("tag".into(), json!(tag));
            obj.insert("server".into(), json!(host));
            obj.insert("server_port".into(), json!(port));
            obj.insert("private_key".into(), json!(userinfo));
            if let Some(pk) = params.get("publickey").or_else(|| params.get("public_key")) {
                obj.insert("peer_public_key".into(), json!(pk));
            }
            if let Some(psk) = params
                .get("presharedkey")
                .or_else(|| params.get("preshared_key"))
                .or_else(|| params.get("psk"))
                .filter(|s| !s.trim().is_empty())
            {
                obj.insert("pre_shared_key".into(), json!(psk.trim()));
            }
            let addrs = params
                .get("address")
                .or_else(|| params.get("local_address"))
                .or_else(|| params.get("ip"))
                .map(|raw| normalize_wg_local_addresses(std::slice::from_ref(raw), "10.0.0.2/32"))
                .unwrap_or_else(|| vec!["10.0.0.2/32".to_string()]);
            obj.insert("local_address".into(), json!(addrs));
            if let Some(mtu) = params
                .get("mtu")
                .and_then(|s| s.trim().parse::<u16>().ok())
                .filter(|&m| m >= 576)
            {
                obj.insert("mtu".into(), json!(mtu));
            }
            if let Some(res_raw) = params.get("reserved").filter(|s| !s.trim().is_empty())
                && let Some(bytes) = parse_wg_reserved(res_raw)
            {
                obj.insert("reserved".into(), json!(bytes));
            }
            if let Some(ka) = params
                .get("keepalive")
                .or_else(|| params.get("persistent_keepalive"))
                .or_else(|| params.get("persistent_keepalive_interval"))
                .filter(|s| s.trim() != "0")
                .and_then(|s| parse_awg_int_or_range(s))
            {
                obj.insert("persistent_keepalive_interval".into(), ka);
            }
            if let Some(ports) = params.get("server_ports").filter(|s| !s.is_empty()) {
                let list: Vec<&str> = ports.split(',').collect();
                obj.insert("server_ports".into(), json!(list));
            }
            if let Some(hop) = params.get("hop_interval").filter(|s| !s.is_empty()) {
                obj.insert("hop_interval".into(), json!(hop));
            }
            for awg_key in ["jc", "jmin", "jmax", "s1", "s2", "s3", "s4"] {
                if let Some(v) = params
                    .get(awg_key)
                    .and_then(|s| s.trim().parse::<i64>().ok())
                    && v > 0
                {
                    obj.insert(awg_key.into(), json!(v));
                }
            }
            for h_key in ["h1", "h2", "h3", "h4"] {
                if let Some(raw_h) = params
                    .get(h_key)
                    .filter(|s| !s.trim().is_empty() && s.trim() != "0")
                    && let Some(v) = parse_awg_h_value(raw_h)
                {
                    obj.insert(h_key.into(), v);
                }
            }
            for cps_key in ["i1", "i2", "i3", "i4", "i5", "j1", "j2", "j3"] {
                if let Some(raw_v) = params.get(cps_key)
                    && let Some(norm) = normalize_awg_tag_chain(raw_v)
                {
                    obj.insert(cps_key.into(), json!(norm));
                }
            }
            if let Some(it) = params
                .get("itime")
                .and_then(|s| s.trim().parse::<u32>().ok())
                .filter(|&v| v > 0)
            {
                obj.insert("itime".into(), json!(it));
            }
            if let Some(hpk) = params
                .get("header_protection_key")
                .or_else(|| params.get("hpk"))
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                obj.insert("header_protection_key".into(), json!(hpk));
                for sk in ["s1", "s2", "s3", "s4"] {
                    let cur = obj.get(sk).and_then(Value::as_i64).unwrap_or(0);
                    if cur < 12 {
                        obj.insert(sk.into(), json!(20));
                    }
                }
            }
            if let Some(cpa) = params
                .get("content_padding_addition")
                .or_else(|| params.get("cpa"))
                .map(|s| s.trim())
                .filter(|s| !s.is_empty() && *s != "0")
                && let Some(v) = parse_awg_int_or_range(cpa)
            {
                obj.insert("content_padding_addition".into(), v);
            }
            for bool_key in ["random_trailers", "disable_cookies"] {
                if let Some(raw_b) = params.get(bool_key)
                    && parse_awg_bool(raw_b) == Some(true)
                {
                    obj.insert(bool_key.into(), json!(true));
                }
            }
            for range_key in [
                "rekey_after_time",
                "rekey_timeout",
                "reject_after_time",
                "keepalive_timeout",
                "max_handshake_attempts",
            ] {
                if let Some(raw_r) = params
                    .get(range_key)
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty() && *s != "0")
                    && let Some(v) = parse_awg_int_or_range(raw_r)
                {
                    obj.insert(range_key.into(), v);
                }
            }
            Value::Object(obj)
        }
        "fptn" | "fptnb" => {
            json!({
                "type": "fptn",
                "tag": tag,
                "server": host,
                "server_port": port,
                "token": userinfo,
                "sni": params.get("sni").cloned().unwrap_or_else(|| host.clone()),
            })
        }
        "socks" | "socks5" | "socks5h" | "socks4" | "socks4a" | "http" | "https" => {
            let decoded_userinfo = if !userinfo.is_empty()
                && !userinfo.contains(':')
                && matches!(scheme_lower.as_str(), "socks" | "socks5" | "socks5h")
            {
                decode_b64_flex(&userinfo)
                    .and_then(|b| String::from_utf8(b).ok())
                    .filter(|s| s.contains(':'))
                    .unwrap_or_else(|| userinfo.clone())
            } else {
                userinfo.clone()
            };
            let (u, p) = decoded_userinfo
                .split_once(':')
                .unwrap_or((decoded_userinfo.as_str(), ""));
            let mut obj = Map::new();
            obj.insert(
                "type".into(),
                json!(if scheme_lower == "http" || scheme_lower == "https" {
                    "http"
                } else {
                    "socks"
                }),
            );
            if matches!(scheme_lower.as_str(), "socks4" | "socks4a") {
                obj.insert("version".into(), json!("4a"));
            }
            obj.insert("tag".into(), json!(tag));
            obj.insert("server".into(), json!(host));
            obj.insert("server_port".into(), json!(port));
            if !u.is_empty() {
                obj.insert("username".into(), json!(u));
                obj.insert("password".into(), json!(p));
            }
            if scheme_lower == "https" {
                let sni = params
                    .get("sni")
                    .map(String::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&host);
                let insecure = params
                    .get("allowinsecure")
                    .or_else(|| params.get("allow_insecure"))
                    .or_else(|| params.get("insecure"))
                    .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
                let mut tls = Map::new();
                tls.insert("enabled".into(), json!(true));
                tls.insert("server_name".into(), json!(sni));
                if insecure {
                    tls.insert("insecure".into(), json!(true));
                }
                obj.insert("tls".into(), Value::Object(tls));
            }
            Value::Object(obj)
        }
        "naive" | "naive+https" | "naive+quic" | "naive+h2" | "naive+http2" | "naive+h3" => {
            let (u, p) = userinfo.split_once(':').unwrap_or((userinfo.as_str(), ""));
            let mut obj = Map::new();
            obj.insert("type".into(), json!("naive"));
            obj.insert("tag".into(), json!(tag));
            obj.insert("server".into(), json!(host));
            obj.insert("server_port".into(), json!(port));
            if !u.is_empty() {
                obj.insert("username".into(), json!(u));
            }
            if !p.is_empty() {
                obj.insert("password".into(), json!(p));
            }
            if matches!(scheme_lower.as_str(), "naive+quic" | "naive+h3")
                || params
                    .get("quic")
                    .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            {
                obj.insert("quic".into(), json!(true));
            }
            if let Some(tls) = build_tls_object_with_default(&params, &host, true) {
                obj.insert("tls".into(), tls);
            }
            Value::Object(obj)
        }
        "snell" => {
            if userinfo.is_empty() {
                return None;
            }
            let raw_version = params
                .get("version")
                .or_else(|| params.get("v"))
                .map(|s| s.trim())
                .filter(|s| !s.is_empty());
            let version = match raw_version {
                Some(raw) => raw.parse::<u64>().ok().filter(|v| (4..=6).contains(v))?,
                None => 5,
            };
            let mut obj = Map::new();
            obj.insert("type".into(), json!("snell"));
            obj.insert("tag".into(), json!(tag));
            obj.insert("server".into(), json!(host));
            obj.insert("server_port".into(), json!(port));
            obj.insert("psk".into(), json!(userinfo));
            obj.insert("version".into(), json!(version));
            if version != 6
                && let Some(obfs) = params
                    .get("obfs")
                    .or_else(|| params.get("plugin"))
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| matches!(s.as_str(), "http" | "tls"))
            {
                let mut om = Map::new();
                om.insert("mode".into(), json!(obfs));
                if let Some(h) = params
                    .get("obfs-host")
                    .or_else(|| params.get("obfs_host"))
                    .or_else(|| params.get("host"))
                    .filter(|s| !s.trim().is_empty())
                {
                    om.insert("host".into(), json!(h.trim()));
                }
                obj.insert("obfs".into(), Value::Object(om));
            }
            Value::Object(obj)
        }
        "shadowtls" | "stls" => {
            let pw = if !userinfo.is_empty() {
                userinfo.clone()
            } else {
                params
                    .get("password")
                    .or_else(|| params.get("pass"))
                    .cloned()
                    .unwrap_or_default()
            };
            let version = params
                .get("version")
                .or_else(|| params.get("v"))
                .and_then(|v| v.trim().parse::<u64>().ok())
                .unwrap_or(3);
            let mut obj = Map::new();
            obj.insert("type".into(), json!("shadowtls"));
            obj.insert("tag".into(), json!(tag));
            obj.insert("server".into(), json!(host));
            obj.insert("server_port".into(), json!(port));
            obj.insert("version".into(), json!(version));
            if !pw.is_empty() {
                obj.insert("password".into(), json!(pw));
            }
            if let Some(tls) = build_tls_object_with_default(&params, &host, true) {
                obj.insert("tls".into(), tls);
            }
            Value::Object(obj)
        }
        "tailscale" => {
            let mut obj = Map::new();
            obj.insert("type".into(), json!("tailscale"));
            obj.insert("tag".into(), json!(tag));
            if !userinfo.trim().is_empty() {
                obj.insert("auth_key".into(), json!(userinfo.trim()));
            }
            if !host.trim().is_empty() {
                obj.insert("hostname".into(), json!(host.trim()));
            }
            if let Some(cu) = params.get("control_url").filter(|s| !s.trim().is_empty()) {
                obj.insert("control_url".into(), json!(cu.trim()));
            }
            if let Some(en) = params
                .get("exit_node")
                .or_else(|| params.get("use_exit_node"))
                .filter(|s| !s.trim().is_empty())
            {
                obj.insert("exit_node".into(), json!(en.trim()));
            }
            if params
                .get("accept_routes")
                .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            {
                obj.insert("accept_routes".into(), json!(true));
            }
            if params
                .get("ephemeral")
                .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            {
                obj.insert("ephemeral".into(), json!(true));
            }
            Value::Object(obj)
        }
        "masque" => {
            let mut obj = Map::new();
            obj.insert("type".into(), json!("masque"));
            obj.insert("tag".into(), json!(tag));
            obj.insert("server".into(), json!(host));
            obj.insert("server_port".into(), json!(port));

            let profile = params
                .get("profile")
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| matches!(s.as_str(), "cloudflare" | "standard"))
                .unwrap_or_else(|| "cloudflare".to_string());
            obj.insert("profile".into(), json!(profile));

            if let Some(priv_key) = params
                .get("private_key")
                .or_else(|| params.get("priv_key"))
                .or_else(|| params.get("privatekey"))
                .map(|s| normalize_masque_key_b64(s))
                .filter(|s| !s.is_empty())
            {
                obj.insert("private_key".into(), json!(priv_key));
            }
            if let Some(pub_key) = params
                .get("public_key")
                .or_else(|| params.get("pub_key"))
                .or_else(|| params.get("publickey"))
                .or_else(|| params.get("pbk"))
                .or_else(|| params.get("endpoint_pub_key"))
                .map(|s| normalize_masque_key_b64(s))
                .filter(|s| !s.is_empty())
            {
                obj.insert("public_key".into(), json!(pub_key));
            }
            if let Some(ipv4) = params
                .get("ip")
                .or_else(|| params.get("ipv4"))
                .or_else(|| params.get("local_address"))
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                obj.insert("ip".into(), json!(ipv4));
            }
            if let Some(ipv6) = params
                .get("ipv6")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                obj.insert("ipv6".into(), json!(ipv6));
            }
            if let Some(u) = params
                .get("uri")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                obj.insert("uri".into(), json!(u));
            }
            if let Some(mtu) = params
                .get("mtu")
                .and_then(|s| s.trim().parse::<u16>().ok())
                .filter(|&m| m > 0)
            {
                obj.insert("mtu".into(), json!(mtu));
            }
            if let Some(vhttp) = params
                .get("vhttp")
                .and_then(|s| normalize_masque_vhttp(s, false))
            {
                obj.insert("vhttp".into(), json!(vhttp));
            }
            let auth_token = params
                .get("auth_token")
                .or_else(|| params.get("token"))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    let u = userinfo.trim();
                    (!u.is_empty()).then(|| u.to_string())
                });
            if let Some(token) = auth_token {
                obj.insert("auth_token".into(), json!(token));
            }
            let sni = params
                .get("sni")
                .or_else(|| params.get("server_name"))
                .map(|s| s.trim())
                .filter(|s| !s.is_empty());
            let insecure = params
                .get("insecure")
                .or_else(|| params.get("allowInsecure"))
                .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
            if sni.is_some() || insecure {
                let mut tls = json!({ "enabled": true });
                if let Some(s) = sni {
                    tls["server_name"] = json!(s);
                }
                if insecure {
                    tls["insecure"] = json!(true);
                }
                obj.insert("tls".into(), tls);
            }
            Value::Object(obj)
        }
        "mtproto" | "tg" => {
            let secret = if !userinfo.is_empty() {
                userinfo.as_str()
            } else {
                params
                    .get("secret")
                    .map(String::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())?
            };
            let mut obj = Map::new();
            obj.insert("type".into(), json!("mtproto"));
            obj.insert("tag".into(), json!(tag));
            obj.insert("server".into(), json!(host));
            obj.insert("server_port".into(), json!(port));
            obj.insert("secret".into(), json!(secret));
            Value::Object(obj)
        }
        "trusttunnel" => {
            let (u, p) = userinfo.split_once(':').unwrap_or((userinfo.as_str(), ""));
            let mut obj = Map::new();
            obj.insert("type".into(), json!("trusttunnel"));
            obj.insert("tag".into(), json!(tag));
            obj.insert("server".into(), json!(host));
            obj.insert("server_port".into(), json!(port));
            if !u.is_empty() {
                obj.insert("username".into(), json!(u));
            }
            if !p.is_empty() {
                obj.insert("password".into(), json!(p));
            } else if let Some(pw) = params
                .get("password")
                .or_else(|| params.get("pass"))
                .filter(|s| !s.is_empty())
            {
                obj.insert("password".into(), json!(pw));
            }
            if params
                .get("quic")
                .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            {
                obj.insert("quic".into(), json!(true));
            }
            if let Some(cc) = params
                .get("quic_congestion_control")
                .or_else(|| params.get("quic-congestion-control"))
                .or_else(|| params.get("cc"))
                .filter(|s| !s.trim().is_empty())
            {
                obj.insert("quic_congestion_control".into(), json!(cc.trim()));
            }
            if let Some(tls) = build_tls_object_with_default(&params, &host, true) {
                obj.insert("tls".into(), tls);
            }
            Value::Object(obj)
        }
        "tewfai" => {
            let (uuid, password) = userinfo.split_once(':').unwrap_or((
                userinfo.as_str(),
                params
                    .get("password")
                    .or_else(|| params.get("pass"))
                    .map(String::as_str)
                    .unwrap_or(""),
            ));
            let mut obj = Map::new();
            obj.insert("type".into(), json!("tewfai"));
            obj.insert("tag".into(), json!(tag));
            obj.insert("server".into(), json!(host));
            obj.insert("server_port".into(), json!(port));
            if !uuid.is_empty() {
                obj.insert("uuid".into(), json!(uuid));
            }
            if !password.is_empty() {
                obj.insert("password".into(), json!(password));
            }
            if let Some(tls) = build_tls_object_with_default(&params, &host, true) {
                obj.insert("tls".into(), tls);
            }
            Value::Object(obj)
        }
        "openconnect" | "anyconnect" | "globalprotect" | "gp" => {
            let mut obj = Map::new();
            obj.insert("type".into(), json!("openconnect"));
            obj.insert("tag".into(), json!(tag));
            obj.insert("server".into(), json!(host));
            obj.insert("server_port".into(), json!(port));
            let default_flavor = if matches!(scheme_lower.as_str(), "globalprotect" | "gp") {
                "globalprotect"
            } else {
                "anyconnect"
            };
            let flavor = normalize_openconnect_flavor(
                params
                    .get("flavor")
                    .map(String::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(default_flavor),
            );
            obj.insert("flavor".into(), json!(flavor));
            if let Some(ua) = params.get("user_agent").filter(|s| !s.trim().is_empty()) {
                obj.insert("user_agent".into(), json!(ua.trim()));
            }
            if let Some(up) = params.get("urlpath").filter(|s| !s.trim().is_empty()) {
                obj.insert("urlpath".into(), json!(up.trim()));
            }
            if params.get("hip_report").is_some_and(|v| {
                matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes")
            }) {
                obj.insert("hip_report".into(), json!(true));
            }
            if !userinfo.is_empty() {
                if let Some((u, p)) = userinfo.split_once(':') {
                    if !u.is_empty() {
                        obj.insert("username".into(), json!(u));
                    }
                    if !p.is_empty() {
                        obj.insert("password".into(), json!(p));
                    }
                } else {
                    obj.insert("cookie".into(), json!(userinfo));
                }
            }
            if let Some(c) = params.get("cookie").filter(|s| !s.trim().is_empty()) {
                obj.insert("cookie".into(), json!(c.trim()));
            }
            if let Some(tls) = build_tls_object_with_default(&params, &host, true) {
                obj.insert("tls".into(), tls);
            }
            Value::Object(obj)
        }
        "openvpn" | "ovpn" => {
            let raw_proto = params
                .get("proto")
                .or_else(|| params.get("network"))
                .or_else(|| params.get("net"))
                .map(String::as_str)
                .unwrap_or("udp");
            let proto = normalize_ovpn_proto(raw_proto).unwrap_or("udp");
            let mut obj = Map::new();
            obj.insert("type".into(), json!("openvpn-client"));
            obj.insert("tag".into(), json!(tag));
            obj.insert("server".into(), json!(host));
            obj.insert("server_port".into(), json!(port));
            obj.insert("network".into(), json!(proto));
            if !userinfo.is_empty() {
                let (u, p) = userinfo.split_once(':').unwrap_or((userinfo.as_str(), ""));
                if !u.is_empty() {
                    obj.insert("username".into(), json!(u));
                }
                if !p.is_empty() {
                    obj.insert("password".into(), json!(p));
                }
            }
            if let Some(dc) = params
                .get("data_ciphers")
                .or_else(|| params.get("data-ciphers"))
                .or_else(|| params.get("ciphers"))
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                let ciphers: Vec<Value> = dc
                    .split([':', ','])
                    .map(normalize_ovpn_cipher)
                    .filter(|s| !s.is_empty())
                    .map(Value::String)
                    .collect();
                if !ciphers.is_empty() {
                    obj.insert("data_ciphers".into(), Value::Array(ciphers));
                }
            } else if let Some(c) = params
                .get("cipher")
                .map(String::as_str)
                .map(normalize_ovpn_cipher)
                .filter(|s| !s.is_empty())
            {
                let mut ciphers: Vec<Value> = ["AES-256-GCM", "AES-128-GCM", "CHACHA20-POLY1305"]
                    .into_iter()
                    .map(|d| Value::String(d.to_string()))
                    .collect();
                if !ciphers
                    .iter()
                    .any(|v| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case(&c)))
                {
                    ciphers.push(Value::String(c.clone()));
                }
                obj.insert("data_ciphers".into(), Value::Array(ciphers));
                obj.insert("data_ciphers_fallback".into(), json!(c));
            }
            if let Some(a) = params
                .get("auth")
                .map(String::as_str)
                .map(normalize_ovpn_auth)
                .filter(|s| !s.is_empty())
            {
                obj.insert("auth".into(), json!(a));
            }
            if let Some(mtu) = params
                .get("mtu")
                .or_else(|| params.get("tun_mtu"))
                .and_then(|s| s.trim().parse::<u64>().ok())
                .filter(|&n| n > 0)
            {
                obj.insert("mtu".into(), json!(mtu));
            }
            let mut tls = Map::new();
            if let Some(sni) = params
                .get("sni")
                .or_else(|| params.get("server_name"))
                .or_else(|| params.get("verify_x509_name"))
                .map(String::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                tls.insert("server_name".into(), json!(sni));
            }
            if let Some(ca) = params
                .get("ca")
                .or_else(|| params.get("certificate"))
                .map(String::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                tls.insert("certificate".into(), json!(ca));
            }
            if !tls.is_empty() {
                obj.insert("tls".into(), Value::Object(tls));
            }
            let mut val = Value::Object(obj);
            normalize_openvpn_client_endpoint(&mut val);
            val
        }
        _ => return None,
    };

    Some(ParsedProxyNode {
        tag,
        protocol: scheme_lower,
        server: host,
        server_port: port,
        country,
        raw_uri: uri.to_string(),
        outbound_json,
    })
}

pub(crate) fn url_decode_percent(s: &str) -> String {
    let mut bytes = Vec::with_capacity(s.len());
    let raw = s.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%'
            && i + 2 < raw.len()
            && let (Some(hi), Some(lo)) = (
                (raw[i + 1] as char).to_digit(16),
                (raw[i + 2] as char).to_digit(16),
            )
        {
            bytes.push(((hi << 4) | lo) as u8);
            i += 3;
            continue;
        }
        bytes.push(raw[i]);
        i += 1;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

pub(crate) fn decode_b64_flex(s: &str) -> Option<Vec<u8>> {
    let clean: String = s
        .trim()
        .trim_end_matches('/')
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if clean.is_empty() {
        return None;
    }
    let mut padded = clean.replace('-', "+").replace('_', "/");
    while !padded.len().is_multiple_of(4) {
        padded.push('=');
    }
    B64_STD
        .decode(&padded)
        .or_else(|_| B64_URL.decode(clean.trim_end_matches('=')))
        .ok()
}

pub(super) fn parse_wdtt_port_val(raw: &str) -> Option<u16> {
    let p: u16 = raw.trim().parse().ok()?;
    (p >= 1).then_some(p)
}

pub(super) fn parse_json_u16(val: &Value) -> Option<u16> {
    val.as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .filter(|&p| p >= 1)
        .or_else(|| val.as_str().and_then(parse_wdtt_port_val))
}

pub(super) fn strip_ipv6_brackets(host: &str) -> String {
    let t = host.trim();
    if t.starts_with('[') && t.ends_with(']') && t.len() >= 2 {
        t[1..t.len() - 1].trim().to_string()
    } else {
        t.to_string()
    }
}

pub(super) fn parse_csqtt_v2_peer(raw: &str) -> (String, Option<u16>) {
    let s = raw.trim();
    if s.is_empty() {
        return (String::new(), None);
    }
    if s.bytes().all(|b| b.is_ascii_digit())
        && let Some(p) = parse_wdtt_port_val(s)
    {
        return (String::new(), Some(p));
    }
    if let Some(stripped) = s.strip_prefix('[') {
        if let Some((h, port_str)) = stripped.split_once("]:") {
            return (h.trim().to_string(), parse_wdtt_port_val(port_str));
        }
        if s.ends_with(']') {
            return (strip_ipv6_brackets(s), None);
        }
    }
    if let Some((h, p_str)) = s.rsplit_once(':')
        && !h.contains(':')
        && let Some(port) = parse_wdtt_port_val(p_str)
    {
        return (h.trim().to_string(), Some(port));
    }
    (strip_ipv6_brackets(s), None)
}

pub(super) fn parse_csqtt_v2_pairs(query: &str) -> Vec<(String, String)> {
    if query.contains('&') {
        return query
            .split('&')
            .filter(|part| !part.is_empty())
            .filter_map(|part| {
                let (k, v) = part.split_once('=')?;
                (!k.is_empty()).then(|| (k.to_string(), v.to_string()))
            })
            .collect();
    }

    const KNOWN_KEYS: &[&str] = &[
        "turn_transport=",
        "turn_username=",
        "turn_password=",
        "turn_server=",
        "device_id=",
        "srtp_mode=",
        "vk_token=",
        "password=",
        "streams=",
        "workers=",
        "server=",
        "hashes=",
        "chunk1=",
        "token=",
        "hash=",
        "host=",
        "peer=",
        "port=",
        "pass=",
        "obfs=",
        "srtp=",
        "mode=",
        "name=",
        "did=",
        "mtu=",
        "ip=",
        "v=",
    ];

    let bytes = query.as_bytes();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if !query.is_char_boundary(i) {
            i += 1;
            continue;
        }
        let rest_lc = query[i..].to_ascii_lowercase();
        let matched = KNOWN_KEYS.iter().copied().find(|k| {
            if *k == "v=" && i > 0 {
                return false;
            }
            rest_lc.starts_with(k)
        });
        if let Some(k) = matched {
            spans.push((i, i + k.len()));
            i += k.len();
        } else {
            i += 1;
        }
    }

    if spans.is_empty() {
        return query
            .split_once('=')
            .filter(|(k, _)| !k.is_empty())
            .map(|(k, v)| vec![(k.to_string(), v.to_string())])
            .unwrap_or_default();
    }

    spans
        .iter()
        .enumerate()
        .map(|(idx, &(k_start, val_start))| {
            let val_end = spans.get(idx + 1).map_or(query.len(), |&(next, _)| next);
            let k_name = &query[k_start..val_start - 1];
            let val = &query[val_start..val_end];
            (k_name.to_string(), val.to_string())
        })
        .collect()
}

pub(super) struct WdttParams<'a> {
    pub(super) server: &'a str,
    pub(super) server_port: u16,
    pub(super) password: &'a str,
    pub(super) mode: &'a str,
    pub(super) obfs: &'a str,
    pub(super) raw_port: u16,
    pub(super) wg_port: u16,
    pub(super) local_port: u16,
    pub(super) hashes: &'a [String],
    pub(super) vk_auth_mode: &'a str,
    pub(super) vk_cookie: &'a str,
    pub(super) vk_client_ids: &'a [String],
    pub(super) turn_server: &'a str,
    pub(super) turn_urls: &'a [String],
    pub(super) turn_username: &'a str,
    pub(super) turn_password: &'a str,
    pub(super) turn_transport: &'a str,
    pub(super) workers: u16,
    pub(super) device_id: &'a str,
    pub(super) mtu: u16,
    pub(super) chunk1: bool,
    pub(super) wg_private_key: &'a str,
    pub(super) wg_peer_public_key: &'a str,
    pub(super) wg_address: &'a str,
}

pub(super) struct WdttUriOverrides<'a> {
    pub(super) workers: u16,
    pub(super) mtu: u16,
    pub(super) device_id: &'a str,
    pub(super) obfs: &'a str,
    pub(super) hashes: &'a [String],
    pub(super) vk_auth_mode: &'a str,
    pub(super) vk_cookie: &'a str,
    pub(super) vk_client_ids: &'a [String],
    pub(super) turn_server: &'a str,
    pub(super) turn_urls: &'a [String],
    pub(super) turn_username: &'a str,
    pub(super) turn_password: &'a str,
    pub(super) turn_transport: &'a str,
}

pub(super) fn is_valid_wdtt_vk_auth_mode(mode: &str) -> bool {
    matches!(
        mode,
        "vkcalls"
            | "legacy"
            | "cookie"
            | "oneme"
            | "max"
            | "yandex"
            | "telemost"
            | "auto"
            | "anonymous"
            | "token"
    )
}

pub(super) fn apply_wdtt_uri_overrides(obj: &mut Map<String, Value>, ov: &WdttUriOverrides<'_>) {
    if (1..=126).contains(&ov.workers) {
        obj.insert("workers".into(), json!(ov.workers));
    }
    if (576..=1500).contains(&ov.mtu) {
        obj.insert("mtu".into(), json!(ov.mtu));
    }
    let did = ov.device_id.trim();
    if !did.is_empty() && !obj.contains_key("device_id") {
        obj.insert("device_id".into(), json!(did));
    }
    let obfs = ov.obfs.trim().to_ascii_lowercase();
    if matches!(obfs.as_str(), "audio" | "video" | "unified") {
        obj.insert("obfs".into(), json!(obfs));
    }
    if !ov.hashes.is_empty() {
        let mut merged_hashes: Vec<String> = obj
            .get("hashes")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        for h in parse_csqtt_hashes_tokens(ov.hashes.iter().map(String::as_str)) {
            if !merged_hashes.iter().any(|existing| existing == &h) {
                merged_hashes.push(h);
            }
        }
        if !merged_hashes.is_empty() {
            obj.insert("hashes".into(), json!(merged_hashes));
        }
    }
    let vk_auth = ov.vk_auth_mode.trim().to_ascii_lowercase();
    if is_valid_wdtt_vk_auth_mode(&vk_auth) {
        obj.insert("vk_auth_mode".into(), json!(vk_auth));
    }
    if !ov.vk_cookie.is_empty() {
        obj.insert("vk_cookie".into(), json!(ov.vk_cookie));
    }
    if !ov.vk_client_ids.is_empty() {
        obj.insert("vk_client_ids".into(), json!(ov.vk_client_ids));
    }
    if !ov.turn_server.trim().is_empty() {
        obj.insert("turn_server".into(), json!(ov.turn_server.trim()));
    }
    if !ov.turn_urls.is_empty() {
        obj.insert("turn_urls".into(), json!(ov.turn_urls));
    }
    if !ov.turn_username.is_empty() {
        obj.insert("turn_username".into(), json!(ov.turn_username));
    }
    if !ov.turn_password.is_empty() {
        obj.insert("turn_password".into(), json!(ov.turn_password));
    }
    let turn_tr = ov.turn_transport.trim().to_ascii_lowercase();
    if matches!(turn_tr.as_str(), "auto" | "tcp" | "udp" | "tcp_tls" | "tls") {
        obj.insert("turn_transport".into(), json!(turn_tr));
    }
}

pub(super) fn build_wdtt_outbound_value(tag: &str, p: &WdttParams<'_>) -> Option<Value> {
    let server = p.server.trim();
    if server.is_empty() || p.password.is_empty() {
        return None;
    }
    let mode_lc = p.mode.trim().to_ascii_lowercase();
    let mode = match mode_lc.as_str() {
        "wg" | "raw" | "csqtt" | "csqtt_v1" => mode_lc.as_str(),
        _ => "csqtt",
    };
    let default_port = if mode == "wg" || mode == "raw" {
        56000
    } else {
        46000
    };
    let port = if p.server_port > 0 {
        p.server_port
    } else {
        default_port
    };

    let mut obj = Map::new();
    obj.insert("type".into(), json!("wdtt"));
    obj.insert("tag".into(), json!(tag));
    obj.insert("server".into(), json!(server));
    obj.insert("server_port".into(), json!(port));
    obj.insert("password".into(), json!(p.password));
    obj.insert("mode".into(), json!(mode));
    if p.raw_port > 0 {
        obj.insert("raw_port".into(), json!(p.raw_port));
    }
    if p.wg_port > 0 {
        obj.insert("wg_port".into(), json!(p.wg_port));
    }
    if p.local_port > 0 {
        obj.insert("local_port".into(), json!(p.local_port));
    }
    let obfs = p.obfs.trim().to_ascii_lowercase();
    if matches!(obfs.as_str(), "audio" | "video" | "unified") {
        obj.insert("obfs".into(), json!(obfs));
    }
    if !p.hashes.is_empty() {
        obj.insert("hashes".into(), json!(p.hashes));
    }
    let vk_auth = p.vk_auth_mode.trim().to_ascii_lowercase();
    if is_valid_wdtt_vk_auth_mode(&vk_auth) {
        obj.insert("vk_auth_mode".into(), json!(vk_auth));
    }
    if !p.vk_cookie.is_empty() {
        obj.insert("vk_cookie".into(), json!(p.vk_cookie));
    }
    if !p.vk_client_ids.is_empty() {
        obj.insert("vk_client_ids".into(), json!(p.vk_client_ids));
    }
    if !p.turn_server.trim().is_empty() {
        obj.insert("turn_server".into(), json!(p.turn_server.trim()));
    }
    if !p.turn_urls.is_empty() {
        obj.insert("turn_urls".into(), json!(p.turn_urls));
    }
    if !p.turn_username.is_empty() {
        obj.insert("turn_username".into(), json!(p.turn_username));
    }
    if !p.turn_password.is_empty() {
        obj.insert("turn_password".into(), json!(p.turn_password));
    }
    let turn_tr = p.turn_transport.trim().to_ascii_lowercase();
    if matches!(turn_tr.as_str(), "auto" | "tcp" | "udp" | "tcp_tls" | "tls") {
        obj.insert("turn_transport".into(), json!(turn_tr));
    }
    if (1..=126).contains(&p.workers) {
        obj.insert("workers".into(), json!(p.workers));
    }
    if !p.device_id.trim().is_empty() {
        obj.insert("device_id".into(), json!(p.device_id.trim()));
    }
    if (576..=1500).contains(&p.mtu) {
        obj.insert("mtu".into(), json!(p.mtu));
    }
    if p.chunk1 {
        obj.insert("chunk1".into(), json!(true));
    }
    if !p.wg_private_key.trim().is_empty() {
        obj.insert("wg_private_key".into(), json!(p.wg_private_key.trim()));
    }
    if !p.wg_peer_public_key.trim().is_empty() {
        obj.insert(
            "wg_peer_public_key".into(),
            json!(p.wg_peer_public_key.trim()),
        );
    }
    if !p.wg_address.trim().is_empty() {
        obj.insert("wg_address".into(), json!(p.wg_address.trim()));
    }
    Some(Value::Object(obj))
}

pub(super) fn make_wdtt_node(
    full_uri: &str,
    frag_tag: &str,
    name_fallback: &str,
    default_prefix: &str,
    p: &WdttParams<'_>,
) -> Option<ParsedProxyNode> {
    let server = strip_ipv6_brackets(p.server);
    if server.is_empty() || p.password.is_empty() {
        return None;
    }
    let port = if p.server_port > 0 {
        p.server_port
    } else if p.mode == "wg" || p.mode == "raw" {
        56000
    } else {
        46000
    };
    let tag = if !frag_tag.is_empty() {
        frag_tag.to_string()
    } else if !name_fallback.trim().is_empty() {
        name_fallback.trim().to_string()
    } else {
        format!("{default_prefix}-{server}:{port}")
    };
    let mut normalized = WdttParams {
        server: &server,
        server_port: port,
        password: p.password,
        mode: p.mode,
        obfs: p.obfs,
        raw_port: p.raw_port,
        wg_port: p.wg_port,
        local_port: p.local_port,
        hashes: p.hashes,
        vk_auth_mode: p.vk_auth_mode,
        vk_cookie: p.vk_cookie,
        vk_client_ids: p.vk_client_ids,
        turn_server: p.turn_server,
        turn_urls: p.turn_urls,
        turn_username: p.turn_username,
        turn_password: p.turn_password,
        turn_transport: p.turn_transport,
        workers: p.workers,
        device_id: p.device_id,
        mtu: p.mtu,
        chunk1: p.chunk1,
        wg_private_key: p.wg_private_key,
        wg_peer_public_key: p.wg_peer_public_key,
        wg_address: p.wg_address,
    };
    if normalized.mode.is_empty() {
        normalized.mode = "wg";
    }
    let outbound_json = build_wdtt_outbound_value(&tag, &normalized)?;
    let country = detect_country_code(&tag);
    Some(ParsedProxyNode {
        tag,
        protocol: "wdtt".to_string(),
        server,
        server_port: port,
        country,
        raw_uri: full_uri.to_string(),
        outbound_json,
    })
}

pub(super) fn parse_wdtt_uri(
    full_uri: &str,
    scheme_lower: &str,
    rest: &str,
    _idx: usize,
) -> Option<ParsedProxyNode> {
    let (body, frag_tag) = match rest.split_once('#') {
        Some((b, f)) => (b.trim(), url_decode_percent(f).trim().to_string()),
        None => (rest.trim(), String::new()),
    };
    if body.is_empty() {
        return None;
    }

    let body_lc = body.to_ascii_lowercase();

    // 0. csqtt://connect?v=2&host=...&peer=...&password=...
    if scheme_lower == "csqtt" && (body_lc.starts_with("connect?") || body_lc == "connect") {
        let query = body.split_once('?').map_or("", |(_, q)| q);
        let mut params: HashMap<String, String> = HashMap::new();
        for (k_raw, v_raw) in parse_csqtt_v2_pairs(query) {
            let k = k_raw.trim().to_ascii_lowercase();
            if k.is_empty() {
                continue;
            }
            let v = if k == "hashes" || k == "hash" {
                url_decode_percent(&v_raw)
            } else {
                url_decode(&v_raw)
            };
            params.insert(k, v);
        }
        let (peer_host, peer_port) = params
            .get("peer")
            .map(|s| parse_csqtt_v2_peer(s))
            .unwrap_or_default();
        let server = params
            .get("host")
            .or_else(|| params.get("server"))
            .or_else(|| params.get("ip"))
            .map(|s| strip_ipv6_brackets(s))
            .filter(|s| !s.is_empty())
            .unwrap_or(peer_host);
        let password = params
            .get("password")
            .or_else(|| params.get("pass"))
            .cloned()
            .unwrap_or_default();
        if server.is_empty() || password.is_empty() {
            return None;
        }
        let server_port = peer_port
            .or_else(|| params.get("port").and_then(|s| parse_wdtt_port_val(s)))
            .unwrap_or(46000);
        let mode_lc = params
            .get("mode")
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let mode = if matches!(mode_lc.as_str(), "csqtt_v1" | "wg" | "raw") {
            mode_lc
        } else if params.get("v").is_some_and(|v| v.trim() == "1") {
            "csqtt_v1".to_string()
        } else {
            "csqtt".to_string()
        };
        let hashes = params
            .get("hashes")
            .or_else(|| params.get("hash"))
            .map(|raw| parse_csqtt_hashes_tokens([raw.as_str()]))
            .unwrap_or_default();
        let workers = params
            .get("workers")
            .or_else(|| params.get("streams"))
            .and_then(|s| s.trim().parse::<u16>().ok())
            .filter(|&w| (1..=126).contains(&w))
            .unwrap_or(0);
        let mtu = params
            .get("mtu")
            .and_then(|s| s.trim().parse::<u16>().ok())
            .filter(|&m| (576..=1500).contains(&m))
            .unwrap_or(0);
        let raw_port = params
            .get("raw_port")
            .or_else(|| params.get("raw"))
            .and_then(|s| parse_wdtt_port_val(s))
            .unwrap_or(0);
        let chunk1 = params.get("chunk1").is_some_and(|v| {
            matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes")
        });
        return make_wdtt_node(
            full_uri,
            &frag_tag,
            params.get("name").map_or("", String::as_str),
            "csqtt",
            &WdttParams {
                server: &server,
                server_port,
                password: &password,
                mode: &mode,
                obfs: params.get("obfs").map_or("", String::as_str),
                raw_port,
                wg_port: 0,
                local_port: 0,
                hashes: &hashes,
                vk_auth_mode: "",
                vk_cookie: "",
                vk_client_ids: &[],
                turn_server: params.get("turn_server").map_or("", String::as_str),
                turn_urls: &[],
                turn_username: params.get("turn_username").map_or("", String::as_str),
                turn_password: params.get("turn_password").map_or("", String::as_str),
                turn_transport: params.get("turn_transport").map_or("", String::as_str),
                workers,
                device_id: params
                    .get("did")
                    .or_else(|| params.get("device_id"))
                    .map_or("", String::as_str),
                mtu,
                chunk1,
                wg_private_key: "",
                wg_peer_public_key: "",
                wg_address: "",
            },
        );
    }

    // 1. qwdtt://config?ip=...&dtls=...&hashes=...&pass=<unencoded_password>
    if scheme_lower == "qwdtt" {
        let query_raw = body.split_once('?').map_or(body, |(_, q)| q);
        let has_known_qwdtt_keys_after = |tail: &str| {
            let tail_lc = tail.to_ascii_lowercase();
            [
                "&ip=",
                "&server=",
                "&host=",
                "&dtls=",
                "&port=",
                "&raw=",
                "&hashes=",
                "&hash=",
                "&mode=",
                "&vpn=",
                "&obfs=",
                "&streams=",
                "&workers=",
                "&name=",
            ]
            .iter()
            .any(|k| tail_lc.contains(k))
        };
        let params = if let Some((head, tail)) = query_raw.split_once("&pass=")
            && !has_known_qwdtt_keys_after(tail)
        {
            let mut p = parse_query_params(head);
            p.insert("pass".to_string(), url_decode_percent(tail));
            p
        } else if let Some(tail) = query_raw.strip_prefix("pass=")
            && !has_known_qwdtt_keys_after(tail)
        {
            let mut p = HashMap::new();
            p.insert("pass".to_string(), url_decode_percent(tail));
            p
        } else {
            parse_query_params(query_raw)
        };
        let server = params
            .get("ip")
            .or_else(|| params.get("server"))
            .or_else(|| params.get("host"))
            .map(|s| strip_ipv6_brackets(s))
            .unwrap_or_default();
        let password = params
            .get("pass")
            .or_else(|| params.get("password"))
            .cloned()
            .unwrap_or_default();
        if server.is_empty() || password.is_empty() {
            return None;
        }
        let mode_lc = params
            .get("mode")
            .or_else(|| params.get("vpn"))
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let mode = match mode_lc.as_str() {
            "raw" | "csqtt" | "csqtt_v1" => mode_lc,
            _ => "wg".to_string(),
        };
        let dtls_port = params
            .get("dtls")
            .or_else(|| params.get("port"))
            .and_then(|s| parse_wdtt_port_val(s))
            .unwrap_or(if mode == "csqtt" || mode == "csqtt_v1" {
                46000
            } else {
                56000
            });
        let raw_port = params
            .get("raw")
            .and_then(|s| parse_wdtt_port_val(s))
            .unwrap_or(0);
        let server_port = if mode == "raw" && raw_port > 0 {
            raw_port
        } else {
            dtls_port
        };
        let hashes = params
            .get("hashes")
            .or_else(|| params.get("hash"))
            .map(|raw| parse_csqtt_hashes_tokens([raw.as_str()]))
            .unwrap_or_default();
        let workers = params
            .get("streams")
            .or_else(|| params.get("workers"))
            .and_then(|s| s.trim().parse::<u16>().ok())
            .filter(|&w| (1..=126).contains(&w))
            .unwrap_or(0);
        return make_wdtt_node(
            full_uri,
            &frag_tag,
            params.get("name").map_or("", String::as_str),
            "wdtt",
            &WdttParams {
                server: &server,
                server_port,
                password: &password,
                mode: &mode,
                obfs: params.get("obfs").map_or("", String::as_str),
                raw_port,
                wg_port: 0,
                local_port: 0,
                hashes: &hashes,
                vk_auth_mode: "",
                vk_cookie: "",
                vk_client_ids: &[],
                turn_server: "",
                turn_urls: &[],
                turn_username: "",
                turn_password: "",
                turn_transport: "",
                workers,
                device_id: "",
                mtu: 0,
                chunk1: false,
                wg_private_key: "",
                wg_peer_public_key: "",
                wg_address: "",
            },
        );
    }

    // 2. Base64 / URL-safe Base64 JSON: wdtt://eyJ... or csqtt://eyJ...
    let b64_candidate = body.trim_end_matches('/');
    if !b64_candidate.contains(':')
        && !b64_candidate.contains('?')
        && !b64_candidate.contains('@')
        && let Some(decoded) = decode_b64_flex(b64_candidate)
        && let Ok(Value::Object(jmap)) = serde_json::from_slice::<Value>(&decoded)
    {
        let server = jmap
            .get("ip")
            .or_else(|| jmap.get("add"))
            .or_else(|| jmap.get("server"))
            .or_else(|| jmap.get("host"))
            .and_then(Value::as_str)
            .map(strip_ipv6_brackets)
            .unwrap_or_default();
        let password = jmap
            .get("pass")
            .or_else(|| jmap.get("id"))
            .or_else(|| jmap.get("password"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if server.is_empty() || password.is_empty() {
            return None;
        }
        let raw_mode = jmap
            .get("vpn")
            .or_else(|| jmap.get("mode"))
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let mode = if scheme_lower == "csqtt" {
            if raw_mode == "csqtt_v1" {
                "csqtt_v1".to_string()
            } else {
                "csqtt".to_string()
            }
        } else if matches!(raw_mode.as_str(), "raw" | "csqtt" | "csqtt_v1") {
            raw_mode
        } else {
            "wg".to_string()
        };
        let dtls_port = jmap
            .get("dtls")
            .or_else(|| jmap.get("port"))
            .and_then(parse_json_u16)
            .unwrap_or(if mode == "csqtt" || mode == "csqtt_v1" {
                46000
            } else {
                56000
            });
        let raw_port = jmap.get("raw").and_then(parse_json_u16).unwrap_or(0);
        let server_port = if mode == "raw" {
            if raw_port > 0 {
                raw_port
            } else if dtls_port <= 65532 {
                dtls_port + 3
            } else {
                dtls_port
            }
        } else {
            dtls_port
        };
        let hashes = match jmap.get("hash").or_else(|| jmap.get("hashes")) {
            Some(Value::String(s)) => parse_csqtt_hashes_tokens([s.as_str()]),
            Some(Value::Array(arr)) => {
                let items: Vec<&str> = arr.iter().filter_map(Value::as_str).collect();
                parse_csqtt_hashes_tokens(items)
            }
            _ => Vec::new(),
        };
        let workers = jmap
            .get("workers")
            .or_else(|| jmap.get("streams"))
            .and_then(parse_json_u16)
            .filter(|&w| (1..=126).contains(&w))
            .unwrap_or(0);
        let mtu = jmap
            .get("mtu")
            .and_then(parse_json_u16)
            .filter(|&m| (576..=1500).contains(&m))
            .unwrap_or(0);
        let turn_urls: Vec<String> = jmap
            .get("turn_urls")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        return make_wdtt_node(
            full_uri,
            &frag_tag,
            jmap.get("name")
                .or_else(|| jmap.get("ps"))
                .and_then(Value::as_str)
                .unwrap_or(""),
            "wdtt",
            &WdttParams {
                server: &server,
                server_port,
                password: &password,
                mode: &mode,
                obfs: jmap.get("obfs").and_then(Value::as_str).unwrap_or(""),
                raw_port,
                wg_port: 0,
                local_port: 0,
                hashes: &hashes,
                vk_auth_mode: "",
                vk_cookie: "",
                vk_client_ids: &[],
                turn_server: jmap
                    .get("turn_server")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                turn_urls: &turn_urls,
                turn_username: jmap
                    .get("turn_username")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                turn_password: jmap
                    .get("turn_password")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                turn_transport: jmap
                    .get("turn_transport")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                workers,
                device_id: jmap
                    .get("did")
                    .or_else(|| jmap.get("device_id"))
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                mtu,
                chunk1: jmap.get("chunk1").and_then(Value::as_bool).unwrap_or(false),
                wg_private_key: "",
                wg_peer_public_key: "",
                wg_address: "",
            },
        );
    }

    // 3. Colon format: wdtt://host:dtls_port:wg_port:local_port:pass:hash1,hash2#remark
    if !body.contains('?') && !body.contains('@') {
        let split_host = if let Some(rest_br) = body.strip_prefix('[') {
            rest_br
                .split_once("]:")
                .map(|(h, t)| (h.trim().to_string(), t))
        } else {
            body.split_once(':').map(|(h, t)| (h.trim().to_string(), t))
        };
        if let Some((host_part, tail)) = split_host
            && !host_part.is_empty()
            && !tail.is_empty()
        {
            let parts: Vec<&str> = tail.splitn(5, ':').collect();
            if parts.len() == 5
                && let Some(dtls_port) = parse_wdtt_port_val(parts[0])
            {
                let pass = url_decode_percent(parts[3].trim());
                if !pass.is_empty() {
                    let wg_port = parse_wdtt_port_val(parts[1]).unwrap_or(0);
                    let local_port = parse_wdtt_port_val(parts[2]).unwrap_or(0);
                    let hashes_raw = url_decode_percent(parts[4].trim());
                    let hashes = parse_csqtt_hashes_tokens([hashes_raw.as_str()]);
                    let mode = if scheme_lower == "csqtt" {
                        "csqtt"
                    } else {
                        "wg"
                    };
                    return make_wdtt_node(
                        full_uri,
                        &frag_tag,
                        "",
                        "wdtt",
                        &WdttParams {
                            server: &host_part,
                            server_port: dtls_port,
                            password: &pass,
                            mode,
                            obfs: "",
                            raw_port: 0,
                            wg_port,
                            local_port,
                            hashes: &hashes,
                            vk_auth_mode: "",
                            vk_cookie: "",
                            vk_client_ids: &[],
                            turn_server: "",
                            turn_urls: &[],
                            turn_username: "",
                            turn_password: "",
                            turn_transport: "",
                            workers: 0,
                            device_id: "",
                            mtu: 0,
                            chunk1: false,
                            wg_private_key: "",
                            wg_peer_public_key: "",
                            wg_address: "",
                        },
                    );
                }
            }
        }
    }

    // 4. Standard query URI: wdtt://[pass@]host[:port]?pass=...&hashes=...&mode=...#remark
    let (before_q, q_str) = body.split_once('?').unwrap_or((body, ""));
    let (userinfo, hp) = match before_q.split_once('@') {
        Some((u, h)) => (url_decode_percent(u), h),
        None => (String::new(), before_q),
    };
    let default_port = if scheme_lower == "csqtt" {
        46000
    } else {
        56000
    };
    let (server, port) = split_host_port(hp.trim_end_matches('/'), default_port)?;
    if server.is_empty() || port == 0 {
        return None;
    }
    let mut query: HashMap<String, String> = HashMap::new();
    for pair in q_str.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k_raw, v_raw) = pair.split_once('=').unwrap_or((pair, ""));
        let k = k_raw.trim().to_ascii_lowercase();
        if k.is_empty() {
            continue;
        }
        let v = if k == "hashes" || k == "hash" {
            url_decode_percent(v_raw)
        } else {
            url_decode(v_raw)
        };
        query.insert(k, v);
    }
    let password = if !userinfo.is_empty() {
        userinfo
    } else {
        query
            .get("pass")
            .or_else(|| query.get("password"))
            .or_else(|| query.get("id"))
            .cloned()
            .unwrap_or_default()
    };
    if password.is_empty() {
        return None;
    }
    let raw_mode = query
        .get("mode")
        .or_else(|| query.get("vpn"))
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let mode = if scheme_lower == "csqtt" {
        if raw_mode == "csqtt_v1" {
            "csqtt_v1".to_string()
        } else {
            "csqtt".to_string()
        }
    } else if matches!(raw_mode.as_str(), "raw" | "csqtt" | "csqtt_v1") {
        raw_mode
    } else {
        "wg".to_string()
    };
    let hashes = query
        .get("hashes")
        .or_else(|| query.get("hash"))
        .map(|raw| parse_csqtt_hashes_tokens([raw.as_str()]))
        .unwrap_or_default();
    let workers = query
        .get("workers")
        .or_else(|| query.get("streams"))
        .and_then(|s| s.trim().parse::<u16>().ok())
        .filter(|&w| (1..=126).contains(&w))
        .unwrap_or(0);
    let mtu = query
        .get("mtu")
        .and_then(|s| s.trim().parse::<u16>().ok())
        .filter(|&m| (576..=1500).contains(&m))
        .unwrap_or(0);
    let raw_port = query
        .get("raw_port")
        .or_else(|| query.get("raw"))
        .and_then(|s| parse_wdtt_port_val(s))
        .unwrap_or(0);
    let chunk1 = query
        .get("chunk1")
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"));
    make_wdtt_node(
        full_uri,
        &frag_tag,
        query
            .get("name")
            .or_else(|| query.get("ps"))
            .map_or("", String::as_str),
        "wdtt",
        &WdttParams {
            server: &server,
            server_port: port,
            password: &password,
            mode: &mode,
            obfs: query.get("obfs").map_or("", String::as_str),
            raw_port,
            wg_port: 0,
            local_port: 0,
            hashes: &hashes,
            vk_auth_mode: "",
            vk_cookie: "",
            vk_client_ids: &[],
            turn_server: query.get("turn_server").map_or("", String::as_str),
            turn_urls: &[],
            turn_username: query.get("turn_username").map_or("", String::as_str),
            turn_password: query.get("turn_password").map_or("", String::as_str),
            turn_transport: query.get("turn_transport").map_or("", String::as_str),
            workers,
            device_id: query
                .get("did")
                .or_else(|| query.get("device_id"))
                .map_or("", String::as_str),
            mtu,
            chunk1,
            wg_private_key: "",
            wg_peer_public_key: "",
            wg_address: "",
        },
    )
}

pub(super) fn parse_vmess_uri(
    full_uri: &str,
    b64_part: &str,
    idx: usize,
) -> Option<ParsedProxyNode> {
    let (body, raw_frag) = match b64_part.split_once('#') {
        Some((b, f)) => (b.trim(), url_decode_percent(f)),
        None => (b64_part.trim(), String::new()),
    };
    if body.contains('@') {
        let (before_query, query_raw) = body.split_once('?').unwrap_or((body, ""));
        let (uuid_raw, host_port_path) = before_query.rsplit_once('@')?;
        let uuid = url_decode_percent(uuid_raw).trim().to_string();
        if uuid.is_empty() {
            return None;
        }
        let host_port = host_port_path.split('/').next().unwrap_or(host_port_path);
        let (host, port) = split_host_port(host_port, 443)?;
        let params = parse_query_params(query_raw);
        let tag = if !raw_frag.trim().is_empty() {
            raw_frag.trim().to_string()
        } else {
            format!("vmess-{host}:{port}-{idx}")
        };
        let country = detect_country_code(&tag);
        let mut obj = Map::new();
        obj.insert("type".into(), json!("vmess"));
        obj.insert("tag".into(), json!(tag));
        obj.insert("server".into(), json!(host));
        obj.insert("server_port".into(), json!(port));
        obj.insert("uuid".into(), json!(uuid));
        let scy = params
            .get("encryption")
            .or_else(|| params.get("security"))
            .filter(|s| !s.trim().is_empty() && *s != "tls" && *s != "none")
            .cloned()
            .unwrap_or_else(|| "auto".to_string());
        obj.insert("security".into(), json!(scy));
        if let Some(tls) = build_tls_object(&params, &host) {
            obj.insert("tls".into(), tls);
        }
        if let Some(tr) = build_transport_object(&params) {
            obj.insert("transport".into(), tr);
        }
        return Some(ParsedProxyNode {
            tag,
            protocol: "vmess".to_string(),
            server: host,
            server_port: port,
            country,
            raw_uri: full_uri.to_string(),
            outbound_json: Value::Object(obj),
        });
    }

    let decoded = decode_b64_flex(body)?;
    let v: Value = serde_json::from_slice(&decoded).ok()?;
    let host = v.get("add")?.as_str()?.to_string();
    let port_u64 = v.get("port").and_then(|p| {
        p.as_u64()
            .or_else(|| p.as_str().and_then(|s| s.parse::<u64>().ok()))
    })?;
    let port = u16::try_from(port_u64).ok().filter(|&p| p >= 1)?;
    let uuid = v.get("id")?.as_str()?.to_string();
    let ps = v.get("ps").and_then(Value::as_str).unwrap_or("");
    let tag = if !ps.trim().is_empty() {
        ps.trim().to_string()
    } else if !raw_frag.trim().is_empty() {
        raw_frag.trim().to_string()
    } else {
        format!("vmess-{host}:{port}-{idx}")
    };
    let country = detect_country_code(&tag);
    let net = v
        .get("net")
        .and_then(Value::as_str)
        .unwrap_or("tcp")
        .trim()
        .to_ascii_lowercase();
    let tls_on = v.get("tls").is_some_and(|tv| {
        tv.as_bool() == Some(true)
            || tv.as_u64() == Some(1)
            || tv.as_str().is_some_and(|s| {
                let lc = s.trim().to_ascii_lowercase();
                lc == "tls" || lc == "1" || lc == "true"
            })
    });
    let sni = v
        .get("sni")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            v.get("host")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or(&host);
    let security = v
        .get("scy")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("auto");
    let alter_id = v.get("aid").and_then(|a| {
        a.as_u64()
            .or_else(|| a.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
    });

    let mut obj = Map::new();
    obj.insert("type".into(), json!("vmess"));
    obj.insert("tag".into(), json!(tag));
    obj.insert("server".into(), json!(host));
    obj.insert("server_port".into(), json!(port));
    obj.insert("uuid".into(), json!(uuid));
    obj.insert("security".into(), json!(security));
    if let Some(aid) = alter_id
        && aid > 0
    {
        obj.insert("alter_id".into(), json!(aid));
    }
    if tls_on {
        let mut tls = Map::new();
        tls.insert("enabled".into(), json!(true));
        tls.insert("server_name".into(), json!(sni));
        if let Some(fp) = v
            .get("fp")
            .and_then(Value::as_str)
            .map(normalize_utls_fingerprint)
            .filter(|s| !s.is_empty())
        {
            tls.insert("utls".into(), json!({ "enabled": true, "fingerprint": fp }));
        }
        if let Some(alpn_raw) = v
            .get("alpn")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let alpn: Vec<&str> = alpn_raw
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            if !alpn.is_empty() {
                tls.insert("alpn".into(), json!(alpn));
            }
        }
        let insecure = v
            .get("allowInsecure")
            .or_else(|| v.get("insecure"))
            .is_some_and(|iv| {
                iv.as_bool() == Some(true)
                    || iv.as_u64() == Some(1)
                    || iv
                        .as_str()
                        .is_some_and(|s| s == "1" || s.eq_ignore_ascii_case("true"))
            });
        if insecure {
            tls.insert("insecure".into(), json!(true));
        }
        obj.insert("tls".into(), Value::Object(tls));
    }
    let tr_host = v
        .get("host")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let tr_path = v
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    match net.as_str() {
        "ws" => {
            let mut tr = Map::new();
            tr.insert("type".into(), json!("ws"));
            tr.insert(
                "path".into(),
                json!(if tr_path.is_empty() { "/" } else { tr_path }),
            );
            if !tr_host.is_empty() {
                tr.insert("headers".into(), json!({ "Host": tr_host }));
            }
            obj.insert("transport".into(), Value::Object(tr));
        }
        "grpc" => {
            obj.insert(
                "transport".into(),
                json!({
                    "type": "grpc",
                    "service_name": tr_path
                }),
            );
        }
        "http" | "h2" => {
            let mut tr = Map::new();
            tr.insert("type".into(), json!("http"));
            tr.insert(
                "path".into(),
                json!(if tr_path.is_empty() { "/" } else { tr_path }),
            );
            if !tr_host.is_empty() {
                let hosts: Vec<&str> = tr_host
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect();
                if !hosts.is_empty() {
                    tr.insert("host".into(), json!(hosts));
                }
            }
            obj.insert("transport".into(), Value::Object(tr));
        }
        "httpupgrade" => {
            let mut tr = Map::new();
            tr.insert("type".into(), json!("httpupgrade"));
            tr.insert(
                "path".into(),
                json!(if tr_path.is_empty() { "/" } else { tr_path }),
            );
            if !tr_host.is_empty() {
                tr.insert("host".into(), json!(tr_host));
            }
            obj.insert("transport".into(), Value::Object(tr));
        }
        "xhttp" | "splithttp" => {
            let mut primary = v.as_object().cloned().unwrap_or_default();
            primary.insert(
                "path".into(),
                json!(if tr_path.is_empty() { "/" } else { tr_path }),
            );
            if !tr_host.is_empty() {
                primary.insert("host".into(), json!(tr_host));
            }
            let extra_raw = primary.get("extra").cloned();
            obj.insert(
                "transport".into(),
                build_xhttp_transport(&primary, extra_raw.as_ref(), None),
            );
        }
        "kcp" | "mkcp" => {
            let mut tr = Map::new();
            tr.insert("type".into(), json!("kcp"));
            let ht = v
                .get("type")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("none"));
            if let Some(ht) = ht {
                tr.insert("header_type".into(), json!(ht));
            }
            let seed = v
                .get("seed")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(tr_path);
            if !seed.is_empty() {
                tr.insert("seed".into(), json!(seed));
            }
            if !tr_host.is_empty() {
                tr.insert("domain".into(), json!(tr_host));
            }
            obj.insert("transport".into(), Value::Object(tr));
        }
        "quic" => {
            obj.insert("transport".into(), json!({ "type": "quic" }));
        }
        _ => {}
    }

    Some(ParsedProxyNode {
        tag,
        protocol: "vmess".to_string(),
        server: host,
        server_port: port,
        country,
        raw_uri: full_uri.to_string(),
        outbound_json: Value::Object(obj),
    })
}

pub(super) fn parse_fptn_prefix(trimmed: &str) -> Option<(bool, &str)> {
    let lower = trimmed.to_ascii_lowercase();
    for (prefix, is_brotli) in [
        ("fptnb://", true),
        ("fptnb//", true),
        ("fptnb:", true),
        ("fptn://", false),
        ("fptn//", false),
        ("fptn:", false),
    ] {
        if lower.starts_with(prefix) {
            let rest = trimmed[prefix.len()..].trim_start_matches('/');
            return Some((is_brotli, rest));
        }
    }
    None
}

pub(super) fn is_valid_fptn_payload_object(val: &Value) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    let has_creds = obj
        .get("username")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
        && obj
            .get("password")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty());
    let has_srv_arr = [
        "servers",
        "censorship_zone_servers",
        "censored_zone_servers",
    ]
    .into_iter()
    .any(|k| obj.get(k).is_some_and(Value::is_array));
    has_creds && (has_srv_arr || count_fptn_token_servers(val) > 0)
}
