use super::*;

pub(crate) fn extract_host_only(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        return String::new();
    }
    let without_scheme = if let Some((_, rest)) = s.split_once("://") {
        rest
    } else {
        s
    };
    let after_userinfo = without_scheme
        .rsplit_once('@')
        .map_or(without_scheme, |(_, hostpart)| hostpart);
    let authority = after_userinfo
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(after_userinfo)
        .trim();
    if let Some(after_open) = authority.strip_prefix('[') {
        if let Some((inner, _)) = after_open.split_once(']') {
            return inner.trim().to_string();
        }
        return after_open.trim().to_string();
    }
    if authority.matches(':').count() >= 2 {
        return authority.to_string();
    }
    authority
        .split(':')
        .next()
        .unwrap_or(authority)
        .trim()
        .to_string()
}

pub(crate) fn extract_host_port(raw: &str, default_port: u16) -> u16 {
    let s = raw.trim();
    if let Some(after_open) = s.strip_prefix('[') {
        if let Some((_, rest)) = after_open.split_once("]:")
            && let Ok(p) = rest.trim().parse::<u16>()
            && p > 0
        {
            return p;
        }
        return default_port;
    }
    if s.matches(':').count() == 1
        && let Some((_, port_str)) = s.split_once(':')
        && let Ok(p) = port_str.trim().parse::<u16>()
        && p > 0
    {
        return p;
    }
    default_port
}

pub(crate) fn format_uri_host_only(server: &str) -> String {
    let s = server.trim();
    if s.contains(':') && !s.starts_with('[') {
        format!("[{s}]")
    } else {
        s.to_string()
    }
}

/// Serialize a normalized `mieru` outbound JSON object into a canonical `mierus://` share link.
pub fn serialize_mieru_outbound(outbound: &Value) -> Option<String> {
    let server = outbound
        .get("server")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let username = outbound
        .get("username")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())?;
    let password = outbound
        .get("password")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())?;

    let mut port_specs: Vec<String> = Vec::new();
    if let Some(arr) = outbound.get("server_ports").and_then(Value::as_array) {
        for item in arr {
            let spec = item
                .as_str()
                .map(|s| s.trim().replace(':', "-"))
                .unwrap_or_default();
            if !spec.is_empty() {
                port_specs.push(spec);
            }
        }
    }
    if port_specs.is_empty()
        && let Some(sp) = outbound.get("server_port").and_then(Value::as_u64)
        && (1..=65535).contains(&sp)
    {
        port_specs.push(sp.to_string());
    }
    if port_specs.is_empty() {
        return None;
    }

    let mut query_parts: Vec<String> = Vec::new();
    let tag = outbound
        .get("tag")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if !tag.is_empty() {
        query_parts.push(format!("profile={}", url_encode_component(tag)));
    }
    for spec in &port_specs {
        query_parts.push(format!("port={}", url_encode_component(spec)));
    }
    let transport = outbound
        .get("transport")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "TCP".to_string());
    query_parts.push(format!("protocol={}", url_encode_component(&transport)));

    if let Some(mux) = outbound
        .get("multiplexing")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        query_parts.push(format!("multiplexing={}", url_encode_component(mux)));
    }
    if let Some(hm) = outbound
        .get("handshake_mode")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        query_parts.push(format!("handshake-mode={}", url_encode_component(hm)));
    }
    if let Some(tp) = outbound
        .get("traffic_pattern")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        query_parts.push(format!("traffic-pattern={}", url_encode_component(tp)));
    }

    let userinfo = format!(
        "{}:{}",
        url_encode_component(username),
        url_encode_component(password)
    );
    let uri_host = format_uri_host_only(server);
    let query = if query_parts.is_empty() {
        String::new()
    } else {
        format!("?{}", query_parts.join("&"))
    };
    let frag = if tag.is_empty() {
        String::new()
    } else {
        format!("#{}", url_encode_component(tag))
    };
    Some(format!("mierus://{userinfo}@{uri_host}{query}{frag}"))
}

/// Returns `true` if `raw` is a real copyable proxy URI (never internal `json:*` markers).
pub fn is_copyable_share_uri(raw: &str) -> bool {
    let s = raw.trim();
    if s.is_empty() || s.to_ascii_lowercase().starts_with("json:") {
        return false;
    }
    let Some((scheme, rest)) = s.split_once("://") else {
        return false;
    };
    !rest.trim().is_empty()
        && matches!(
            scheme.to_ascii_lowercase().as_str(),
            "vless"
                | "vmess"
                | "trojan"
                | "ss"
                | "shadowsocks"
                | "hy2"
                | "hysteria2"
                | "tuic"
                | "anytls"
                | "shadowtls"
                | "mieru"
                | "mierus"
                | "naive"
                | "naive+https"
                | "naive+quic"
                | "naive+h2"
                | "naive+http2"
                | "naive+h3"
                | "socks"
                | "socks5"
                | "http"
                | "https"
                | "wg"
                | "wireguard"
                | "awg"
        )
}

pub(super) fn push_tls_and_transport_query(outbound: &Value, q: &mut Vec<String>) {
    let tls = outbound.get("tls");
    let tls_enabled = tls
        .and_then(|v| v.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let reality = tls.and_then(|v| v.get("reality"));
    let reality_enabled = reality
        .and_then(|v| v.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(false);

    if reality_enabled {
        q.push("security=reality".to_string());
        if let Some(pbk) = reality
            .and_then(|r| r.get("public_key"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            q.push(format!("pbk={}", url_encode_component(pbk)));
        }
        if let Some(sid) = reality
            .and_then(|r| r.get("short_id"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            q.push(format!("sid={}", url_encode_component(sid)));
        }
    } else if tls_enabled {
        q.push("security=tls".to_string());
        if tls.and_then(|t| t.get("insecure")).and_then(Value::as_bool) == Some(true) {
            q.push("allowInsecure=1".to_string());
        }
    } else {
        q.push("security=none".to_string());
    }

    if let Some(sni) = tls
        .and_then(|t| t.get("server_name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        q.push(format!("sni={}", url_encode_component(sni)));
    }
    if let Some(fp) = tls
        .and_then(|t| t.get("utls"))
        .and_then(|u| u.get("fingerprint"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        q.push(format!("fp={}", url_encode_component(fp)));
    }
    if let Some(alpn_arr) = tls.and_then(|t| t.get("alpn")).and_then(Value::as_array) {
        let joined: Vec<&str> = alpn_arr
            .iter()
            .filter_map(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .collect();
        if !joined.is_empty() {
            q.push(format!("alpn={}", url_encode_component(&joined.join(","))));
        }
    }

    let tr = outbound.get("transport");
    let tr_type_raw = tr
        .and_then(|t| t.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("tcp");
    let tr_type_lower = tr_type_raw.to_ascii_lowercase();
    let tr_type = match tr_type_lower.as_str() {
        "splithttp" => "xhttp",
        other => {
            if other.is_empty() {
                "tcp"
            } else {
                other
            }
        }
    };
    q.push(format!("type={}", url_encode_component(tr_type)));
    if let Some(tr_obj) = tr.and_then(Value::as_object) {
        if let Some(mode) = tr_obj
            .get("mode")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            q.push(format!("mode={}", url_encode_component(mode)));
        }
        if let Some(path) = tr_obj
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            q.push(format!("path={}", url_encode_component(path)));
        } else if let Some(sname) = tr_obj
            .get("service_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            q.push(format!("serviceName={}", url_encode_component(sname)));
        }
        if let Some(host) = tr_obj
            .get("host")
            .and_then(|v| {
                v.as_str().map(|s| vec![s]).or_else(|| {
                    v.as_array()
                        .map(|a| a.iter().filter_map(Value::as_str).collect())
                })
            })
            .map(|v| {
                v.into_iter()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .filter(|s| !s.is_empty())
        {
            q.push(format!("host={}", url_encode_component(&host)));
        } else if let Some(host) = tr_obj
            .get("headers")
            .and_then(Value::as_object)
            .and_then(|h| h.get("Host").or_else(|| h.get("host")))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            q.push(format!("host={}", url_encode_component(host)));
        }
        if tr_type == "xhttp"
            && let Some(extra) = tr_obj.get("extra").filter(|v| v.is_object())
        {
            q.push(format!(
                "extra={}",
                url_encode_component(&extra.to_string())
            ));
        }
    }
}

/// Synthesize a standard share URI from a normalized sing-box / tachyon-core outbound JSON object.
pub fn synthesize_share_uri_from_outbound_json(tag: &str, outbound: &Value) -> Option<String> {
    for key in ["share_link", "link", "__tachyon_link"] {
        if let Some(candidate) = outbound.get(key).and_then(Value::as_str)
            && is_copyable_share_uri(candidate)
        {
            return Some(candidate.trim().to_string());
        }
    }
    let otype = outbound
        .get("type")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())?;
    if otype == "mieru" {
        if outbound
            .get("tag")
            .and_then(Value::as_str)
            .is_some_and(|t| !t.trim().is_empty())
        {
            return serialize_mieru_outbound(outbound);
        }
        let mut cloned = outbound.clone();
        if let Some(obj) = cloned.as_object_mut()
            && !tag.trim().is_empty()
        {
            obj.insert("tag".into(), json!(tag.trim()));
        }
        return serialize_mieru_outbound(&cloned);
    }

    let server = outbound
        .get("server")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let port =
        parse_json_u16(outbound.get("server_port").unwrap_or(&Value::Null)).filter(|&p| p > 0)?;
    let uri_host = format_uri_host_only(server);
    let label = {
        let t = tag.trim();
        if !t.is_empty() {
            t
        } else {
            outbound
                .get("tag")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("")
        }
    };
    let frag = if label.is_empty() {
        String::new()
    } else {
        format!("#{}", url_encode_component(label))
    };

    match otype.as_str() {
        "vless" => {
            let uuid = outbound
                .get("uuid")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            let enc = outbound
                .get("encryption")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("none");
            let mut q = vec![format!("encryption={}", url_encode_component(enc))];
            if let Some(flow) = outbound
                .get("flow")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                q.push(format!("flow={}", url_encode_component(flow)));
            }
            push_tls_and_transport_query(outbound, &mut q);
            Some(format!(
                "vless://{}@{uri_host}:{port}?{}{frag}",
                url_encode_component(uuid),
                q.join("&")
            ))
        }
        "trojan" => {
            let pw = outbound
                .get("password")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())?;
            let mut q = Vec::new();
            push_tls_and_transport_query(outbound, &mut q);
            Some(format!(
                "trojan://{}@{uri_host}:{port}?{}{frag}",
                url_encode_component(pw),
                q.join("&")
            ))
        }
        "vmess" => {
            let uuid = outbound
                .get("uuid")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            let tr = outbound.get("transport");
            let net = tr
                .and_then(|t| t.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("tcp");
            let path = tr
                .and_then(|t| t.get("path").or_else(|| t.get("service_name")))
                .and_then(Value::as_str)
                .unwrap_or("");
            let host_hdr = tr
                .and_then(|t| {
                    t.get("host")
                        .and_then(Value::as_str)
                        .or_else(|| t.pointer("/headers/Host").and_then(Value::as_str))
                })
                .unwrap_or("");
            let tls_on = outbound.pointer("/tls/enabled").and_then(Value::as_bool) == Some(true);
            let sni = outbound
                .pointer("/tls/server_name")
                .and_then(Value::as_str)
                .unwrap_or("");
            let scy = outbound
                .get("security")
                .and_then(Value::as_str)
                .unwrap_or("auto");
            let aid = outbound
                .get("alter_id")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let v = json!({
                "v": "2",
                "ps": label,
                "add": server,
                "port": port.to_string(),
                "id": uuid,
                "aid": aid.to_string(),
                "scy": scy,
                "net": net,
                "type": "none",
                "host": host_hdr,
                "path": path,
                "tls": if tls_on { "tls" } else { "" },
                "sni": sni,
            });
            Some(format!(
                "vmess://{}",
                B64_STD.encode(v.to_string().as_bytes())
            ))
        }
        "shadowsocks" | "ss" => {
            let method = outbound
                .get("method")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            let pw = outbound
                .get("password")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())?;
            let user_b64 = B64_URL.encode(format!("{method}:{pw}"));
            let plugin = outbound
                .get("plugin")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let plugin_opts = outbound
                .get("plugin_opts")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let plugin_q = if plugin.is_empty() {
                String::new()
            } else if plugin_opts.is_empty() {
                format!("?plugin={}", url_encode_component(plugin))
            } else {
                format!(
                    "?plugin={}",
                    url_encode_component(&format!("{plugin};{plugin_opts}"))
                )
            };
            Some(format!("ss://{user_b64}@{uri_host}:{port}{plugin_q}{frag}"))
        }
        "hysteria2" => {
            let pw = outbound
                .get("password")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())?;
            let mut q = Vec::new();
            if let Some(sni) = outbound
                .pointer("/tls/server_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                q.push(format!("sni={}", url_encode_component(sni)));
            }
            if outbound.pointer("/tls/insecure").and_then(Value::as_bool) == Some(true) {
                q.push("insecure=1".to_string());
            }
            if let Some(obfs_ty) = outbound
                .pointer("/obfs/type")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                q.push(format!("obfs={}", url_encode_component(obfs_ty)));
                if let Some(opw) = outbound
                    .pointer("/obfs/password")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    q.push(format!("obfs-password={}", url_encode_component(opw)));
                }
            }
            let qs = if q.is_empty() {
                String::new()
            } else {
                format!("?{}", q.join("&"))
            };
            Some(format!(
                "hysteria2://{}@{uri_host}:{port}{qs}{frag}",
                url_encode_component(pw)
            ))
        }
        "tuic" => {
            let uuid = outbound
                .get("uuid")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            let pw = outbound
                .get("password")
                .and_then(Value::as_str)
                .unwrap_or("");
            let mut q = Vec::new();
            if let Some(cc) = outbound
                .get("congestion_control")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                q.push(format!("congestion_control={}", url_encode_component(cc)));
            }
            if let Some(sni) = outbound
                .pointer("/tls/server_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                q.push(format!("sni={}", url_encode_component(sni)));
            }
            if outbound.pointer("/tls/insecure").and_then(Value::as_bool) == Some(true) {
                q.push("allow_insecure=1".to_string());
            }
            let qs = if q.is_empty() {
                String::new()
            } else {
                format!("?{}", q.join("&"))
            };
            Some(format!(
                "tuic://{}:{}@{uri_host}:{port}{qs}{frag}",
                url_encode_component(uuid),
                url_encode_component(pw)
            ))
        }
        "anytls" => {
            let pw = outbound
                .get("password")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())?;
            let mut q = Vec::new();
            if let Some(sni) = outbound
                .pointer("/tls/server_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                q.push(format!("sni={}", url_encode_component(sni)));
            }
            if outbound.pointer("/tls/insecure").and_then(Value::as_bool) == Some(true) {
                q.push("insecure=1".to_string());
            }
            let qs = if q.is_empty() {
                String::new()
            } else {
                format!("?{}", q.join("&"))
            };
            Some(format!(
                "anytls://{}@{uri_host}:{port}{qs}{frag}",
                url_encode_component(pw)
            ))
        }
        "shadowtls" => {
            let pw = outbound
                .get("password")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())?;
            let ver = outbound.get("version").and_then(Value::as_u64).unwrap_or(3);
            let mut q = vec![format!("version={ver}")];
            if let Some(sni) = outbound
                .pointer("/tls/server_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                q.push(format!("sni={}", url_encode_component(sni)));
            }
            Some(format!(
                "shadowtls://{}@{uri_host}:{port}?{}{frag}",
                url_encode_component(pw),
                q.join("&")
            ))
        }
        "naive" => {
            let u = outbound
                .get("username")
                .and_then(Value::as_str)
                .unwrap_or("");
            let p = outbound
                .get("password")
                .and_then(Value::as_str)
                .unwrap_or("");
            let scheme = if outbound.get("quic").and_then(Value::as_bool) == Some(true) {
                "naive+quic"
            } else {
                "naive+https"
            };
            let sni_q = outbound
                .pointer("/tls/server_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| format!("?sni={}", url_encode_component(s)))
                .unwrap_or_default();
            let auth = if u.is_empty() && p.is_empty() {
                String::new()
            } else {
                format!("{}:{}@", url_encode_component(u), url_encode_component(p))
            };
            Some(format!("{scheme}://{auth}{uri_host}:{port}{sni_q}{frag}"))
        }
        "socks" | "http" => {
            let scheme = if otype == "socks" {
                "socks5"
            } else if outbound.pointer("/tls/enabled").and_then(Value::as_bool) == Some(true) {
                "https"
            } else {
                "http"
            };
            let u = outbound
                .get("username")
                .and_then(Value::as_str)
                .unwrap_or("");
            let p = outbound
                .get("password")
                .and_then(Value::as_str)
                .unwrap_or("");
            let auth = if u.is_empty() && p.is_empty() {
                String::new()
            } else {
                format!("{}:{}@", url_encode_component(u), url_encode_component(p))
            };
            Some(format!("{scheme}://{auth}{uri_host}:{port}{frag}"))
        }
        _ => None,
    }
}

/// Resolve a safe user-copyable proxy link for a parsed node without exposing `json:*` sentinels.
pub fn effective_node_copy_uri(node: &ParsedProxyNode) -> Option<String> {
    let raw = node.raw_uri.trim();
    if raw.to_ascii_lowercase().starts_with("json:hidden") {
        return None;
    }
    if is_copyable_share_uri(raw) {
        return Some(raw.to_string());
    }
    synthesize_share_uri_from_outbound_json(&node.tag, &node.outbound_json)
}

pub(super) fn decode_ss_userinfo(userinfo: &str) -> Option<(String, String)> {
    if let Some((m, p)) = userinfo.split_once(':') {
        return Some((m.to_string(), p.to_string()));
    }
    let decoded = decode_b64_flex(userinfo)?;
    let s = String::from_utf8(decoded).ok()?;
    let (m, p) = s.split_once(':')?;
    Some((m.to_string(), p.to_string()))
}

/// Map upstream uTLS fingerprint aliases/unsupported values (e.g. `qq`, `random`) onto supported fingerprints.
pub(super) fn normalize_utls_fingerprint(raw: &str) -> String {
    let v = raw.trim().to_ascii_lowercase();
    if v.is_empty() {
        return String::new();
    }
    if matches!(
        v.as_str(),
        "chrome"
            | "firefox"
            | "edge"
            | "safari"
            | "360"
            | "ios"
            | "android"
            | "randomized"
            | "randomizedalpn"
            | "randomizednoalpn"
    ) {
        return v;
    }
    if v == "random" || v.starts_with("hellorandomized") || v.starts_with("randomized") {
        return "randomized".to_string();
    }
    if v.starts_with("hellochrome") || v.starts_with("chrome") {
        return "chrome".to_string();
    }
    if v.starts_with("hellofirefox") || v.starts_with("firefox") {
        return "firefox".to_string();
    }
    if v.starts_with("hellosafari") || v.starts_with("safari") {
        return "safari".to_string();
    }
    if v.starts_with("helloios") || v.starts_with("ios") {
        return "ios".to_string();
    }
    if v.starts_with("helloandroid") || v.starts_with("android") {
        return "android".to_string();
    }
    if v.starts_with("helloedge") || v.starts_with("edge") {
        return "edge".to_string();
    }
    if v.starts_with("hello360") || v.starts_with("360") {
        return "360".to_string();
    }
    "chrome".to_string()
}

pub(super) fn is_fragment_finalmask_entry(item: &Map<String, Value>) -> bool {
    item.get("type").and_then(Value::as_str).is_some_and(|t| {
        t.eq_ignore_ascii_case("fragment") || t.eq_ignore_ascii_case("tcp_fragment")
    })
}

pub(super) fn extract_preserved_finalmask_val(fm_val: &Value) -> Option<Value> {
    let tcp_items: Vec<Map<String, Value>> = match fm_val.get("tcp") {
        Some(Value::Array(arr)) => arr.iter().filter_map(Value::as_object).cloned().collect(),
        Some(Value::Object(m)) => vec![m.clone()],
        _ => Vec::new(),
    };
    let udp_items: Vec<Map<String, Value>> = match fm_val.get("udp") {
        Some(Value::Array(arr)) => arr.iter().filter_map(Value::as_object).cloned().collect(),
        Some(Value::Object(m)) => vec![m.clone()],
        _ => Vec::new(),
    };
    let keep_tcp = !tcp_items.is_empty() && !tcp_items.iter().all(is_fragment_finalmask_entry);
    if !keep_tcp && udp_items.is_empty() {
        return None;
    }
    let mut out = Map::new();
    if keep_tcp {
        out.insert(
            "tcp".into(),
            Value::Array(tcp_items.into_iter().map(Value::Object).collect()),
        );
    }
    if !udp_items.is_empty() {
        out.insert(
            "udp".into(),
            Value::Array(udp_items.into_iter().map(Value::Object).collect()),
        );
    }
    Some(Value::Object(out))
}

pub(super) fn extract_preserved_finalmask_from_params(
    params: &HashMap<String, String>,
) -> Option<Value> {
    let raw = params.get("fm").or_else(|| params.get("finalmask"))?;
    let val = serde_json::from_str::<Value>(raw.trim()).ok()?;
    extract_preserved_finalmask_val(&val)
}

pub(super) fn build_tls_object(
    params: &HashMap<String, String>,
    default_host: &str,
) -> Option<Value> {
    build_tls_object_with_default(params, default_host, false)
}

pub(super) fn build_tls_object_with_default(
    params: &HashMap<String, String>,
    default_host: &str,
    default_tls: bool,
) -> Option<Value> {
    let has_pbk = params.get("pbk").is_some_and(|s| !s.trim().is_empty());
    let default_sec = if has_pbk {
        "reality"
    } else if default_tls {
        "tls"
    } else {
        "none"
    };
    let sec_lc = params
        .get("security")
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default_sec.to_string());
    let sec = if sec_lc == "xtls" {
        "tls"
    } else if sec_lc == "none" && has_pbk {
        "reality"
    } else {
        sec_lc.as_str()
    };
    if sec != "tls" && sec != "reality" {
        return None;
    }
    let explicit_sni = params
        .get("sni")
        .or_else(|| params.get("servername"))
        .or_else(|| params.get("serverName"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let sni = if sec == "reality" {
        explicit_sni
    } else {
        explicit_sni.or_else(|| {
            let h = default_host.trim();
            (!h.is_empty()).then(|| h.to_string())
        })
    };
    let fp = params
        .get("fp")
        .or_else(|| params.get("fingerprint"))
        .map(|s| normalize_utls_fingerprint(s))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "chrome".to_string());
    let mut tls = Map::new();
    tls.insert("enabled".into(), json!(true));
    if let Some(sni_val) = sni {
        tls.insert("server_name".into(), json!(sni_val));
    }
    tls.insert(
        "utls".into(),
        json!({
            "enabled": true,
            "fingerprint": fp
        }),
    );
    if let Some(alpn_raw) = params.get("alpn").filter(|s| !s.trim().is_empty()) {
        let alpn: Vec<&str> = alpn_raw
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if !alpn.is_empty() {
            tls.insert("alpn".into(), json!(alpn));
        }
    } else if matches!(
        params
            .get("type")
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref(),
        Some("xhttp" | "splithttp")
    ) {
        tls.insert("alpn".into(), json!(["h2", "http/1.1"]));
    }
    if params
        .get("allowinsecure")
        .or_else(|| params.get("allowInsecure"))
        .or_else(|| params.get("allow_insecure"))
        .or_else(|| params.get("insecure"))
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    {
        tls.insert("insecure".into(), json!(true));
    }
    let has_fm_fragment = params.get("fm").is_some_and(|raw| {
        serde_json::from_str::<Value>(raw)
            .ok()
            .and_then(|v| v.get("fragment").cloned())
            .is_some_and(|f| match f {
                Value::Bool(b) => b,
                Value::String(s) => !s.trim().is_empty() && !s.eq_ignore_ascii_case("false"),
                Value::Object(_) => true,
                _ => false,
            })
    });
    let has_param_fragment = params.get("fragment").is_some_and(|s| {
        let t = s.trim();
        !t.is_empty() && t != "0" && !t.eq_ignore_ascii_case("false")
    });
    if has_fm_fragment || has_param_fragment {
        tls.insert("fragment".into(), json!(true));
    }
    if sec == "reality" {
        let mut r_obj = Map::new();
        r_obj.insert("enabled".into(), json!(true));
        r_obj.insert(
            "public_key".into(),
            json!(params.get("pbk").cloned().unwrap_or_default()),
        );
        r_obj.insert(
            "short_id".into(),
            json!(params.get("sid").cloned().unwrap_or_default()),
        );
        let opt_bool = |keys: &[&str]| -> Option<bool> {
            for k in keys {
                if let Some(raw) = params.get(*k) {
                    let lc = raw.trim().to_ascii_lowercase();
                    if matches!(lc.as_str(), "1" | "true" | "yes" | "on") {
                        return Some(true);
                    }
                    if matches!(lc.as_str(), "0" | "false" | "no" | "off") {
                        return Some(false);
                    }
                }
            }
            None
        };
        if let Some(mlkem) = opt_bool(&[
            "support_x25519mlkem768",
            "support-x25519mlkem768",
            "supportx25519mlkem768",
            "supportX25519MLKEM768",
        ]) {
            r_obj.insert("support_x25519mlkem768".into(), json!(mlkem));
        } else if params
            .get("pqv")
            .or_else(|| params.get("mldsa65verify"))
            .or_else(|| params.get("mldsa65Verify"))
            .is_some_and(|s| !s.trim().is_empty())
        {
            r_obj.insert("support_x25519mlkem768".into(), json!(true));
        }
        tls.insert("reality".into(), Value::Object(r_obj));
    }
    Some(Value::Object(tls))
}

pub(super) fn xhttp_value_present(val: &Value) -> bool {
    match val {
        Value::Null => false,
        Value::String(s) => !s.trim().is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
        Value::Bool(_) | Value::Number(_) => true,
    }
}

pub(super) fn xhttp_parse_object(val: &Value) -> Option<Map<String, Value>> {
    match val {
        Value::Object(m) => Some(m.clone()),
        Value::String(s) => serde_json::from_str::<Value>(s.trim())
            .ok()
            .and_then(|v| v.as_object().cloned()),
        _ => None,
    }
}

pub(super) fn xhttp_copy_present_fields(dst: &mut Map<String, Value>, src: &Map<String, Value>) {
    for (k, v) in src {
        if !matches!(k.as_str(), "extra" | "xhttpSettings" | "downloadSettings")
            && xhttp_value_present(v)
        {
            dst.insert(k.clone(), v.clone());
        }
    }
}

pub(super) fn xhttp_merge_extra_layers(extra_val: &Value) -> Map<String, Value> {
    let mut merged = Map::new();
    let Some(extra) = xhttp_parse_object(extra_val) else {
        return merged;
    };
    xhttp_copy_present_fields(&mut merged, &extra);

    if let Some(xhttp_v) = extra.get("xhttpSettings")
        && let Some(xs) = xhttp_parse_object(xhttp_v)
    {
        xhttp_copy_present_fields(&mut merged, &xs);
        if let Some(inner_v) = xs.get("extra")
            && let Some(inner) = xhttp_parse_object(inner_v)
        {
            xhttp_copy_present_fields(&mut merged, &inner);
        }
    }

    if let Some(dl_v) = extra.get("downloadSettings")
        && let Some(dl) = xhttp_parse_object(dl_v)
        && let Some(dxs_v) = dl.get("xhttpSettings")
        && let Some(dxs) = xhttp_parse_object(dxs_v)
    {
        xhttp_copy_present_fields(&mut merged, &dxs);
        if let Some(inner_v) = dxs.get("extra")
            && let Some(inner) = xhttp_parse_object(inner_v)
        {
            xhttp_copy_present_fields(&mut merged, &inner);
        }
    }

    merged
}

pub(super) fn xhttp_lookup<'a>(
    primary: &'a Map<String, Value>,
    extra: &'a Map<String, Value>,
    keys: &[&str],
) -> Option<&'a Value> {
    for &key in keys {
        for source in [primary, extra] {
            if let Some(v) = source.get(key)
                && xhttp_value_present(v)
            {
                return Some(v);
            }
        }
    }
    None
}

pub(super) fn xhttp_parse_int_bound_val(val: &Value, min_val: i64) -> Option<i64> {
    let allow_neg_one = min_val < 0;
    let parsed = match val {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(i)
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u).ok()
            } else if let Some(f) = n.as_f64()
                && f.is_finite()
                && f >= (min_val as f64) - 0.5
                && f <= (i64::MAX / 2) as f64
            {
                Some(f.round() as i64)
            } else {
                None
            }
        }
        Value::String(s) => parse_xhttp_int_bound(s, allow_neg_one),
        _ => None,
    }?;
    (parsed >= min_val).then_some(parsed)
}

pub(super) fn xhttp_format_range(val: &Value, min_val: i64) -> Option<String> {
    if !xhttp_value_present(val) {
        return None;
    }
    if let Some(obj) = val.as_object() {
        let from_v = obj
            .get("from")
            .and_then(|v| xhttp_parse_int_bound_val(v, min_val))?;
        let to_v = obj
            .get("to")
            .and_then(|v| xhttp_parse_int_bound_val(v, min_val))?;
        let (lo, hi) = if from_v <= to_v {
            (from_v, to_v)
        } else {
            (to_v, from_v)
        };
        return Some(if lo == hi {
            lo.to_string()
        } else {
            format!("{lo}-{hi}")
        });
    }
    if let Some(arr) = val.as_array()
        && arr.len() == 2
    {
        let from_v = xhttp_parse_int_bound_val(&arr[0], min_val)?;
        let to_v = xhttp_parse_int_bound_val(&arr[1], min_val)?;
        let (lo, hi) = if from_v <= to_v {
            (from_v, to_v)
        } else {
            (to_v, from_v)
        };
        return Some(if lo == hi {
            lo.to_string()
        } else {
            format!("{lo}-{hi}")
        });
    }
    if let Some(single) = xhttp_parse_int_bound_val(val, min_val) {
        return Some(single.to_string());
    }
    let trimmed = val.as_str()?.trim();
    let rel_idx = trimmed.get(1..)?.find('-')?;
    let split_at = 1 + rel_idx;
    let allow_neg_one = min_val < 0;
    let from_v =
        parse_xhttp_int_bound(&trimmed[..split_at], allow_neg_one).filter(|&v| v >= min_val)?;
    let to_v =
        parse_xhttp_int_bound(&trimmed[split_at + 1..], allow_neg_one).filter(|&v| v >= min_val)?;
    let (lo, hi) = if from_v <= to_v {
        (from_v, to_v)
    } else {
        (to_v, from_v)
    };
    Some(if lo == hi {
        lo.to_string()
    } else {
        format!("{lo}-{hi}")
    })
}

pub(super) fn xhttp_parse_bool(val: &Value) -> Option<bool> {
    match val {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_i64().map(|i| i != 0),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Some(true),
            "0" | "false" | "no" | "off" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn xhttp_value_str(val: &Value) -> Option<String> {
    match val {
        Value::String(s) => {
            let t = s.trim();
            (!t.is_empty()).then(|| t.to_string())
        }
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

pub(super) fn xhttp_match_enum<'a>(val: &Value, allowed: &[&'a str]) -> Option<&'a str> {
    let raw = xhttp_value_str(val)?;
    let lc = raw.to_ascii_lowercase();
    allowed
        .iter()
        .copied()
        .find(|cand| cand.eq_ignore_ascii_case(&lc))
}

pub(super) fn xhttp_normalize_xmux(val: &Value) -> Option<Value> {
    let src = xhttp_parse_object(val)?;
    let empty = Map::new();
    let mut out = Map::new();

    for (out_key, aliases) in [
        (
            "max_concurrency",
            &["maxConcurrency", "max_concurrency"][..],
        ),
        (
            "max_connections",
            &["maxConnections", "max_connections"][..],
        ),
        (
            "c_max_reuse_times",
            &["cMaxReuseTimes", "c_max_reuse_times"][..],
        ),
        (
            "h_max_request_times",
            &["hMaxRequestTimes", "h_max_request_times"][..],
        ),
    ] {
        if let Some(v) = xhttp_lookup(&src, &empty, aliases)
            && let Some(r) = xhttp_format_range(v, 0)
        {
            out.insert(out_key.into(), json!(r));
        }
    }
    if let Some(v) = xhttp_lookup(
        &src,
        &empty,
        &["hMaxReusableSecs", "h_max_reusable_secs", "maxReusableSecs"],
    ) && let Some(r) = xhttp_format_range(v, 0)
    {
        out.insert("h_max_reusable_secs".into(), json!(r));
    }
    if let Some(v) = xhttp_lookup(&src, &empty, &["hKeepAlivePeriod", "h_keep_alive_period"])
        && let Some(i) = xhttp_parse_int_bound_val(v, 0)
    {
        out.insert("h_keep_alive_period".into(), json!(i));
    }

    for k in ["max_connections", "max_concurrency"] {
        if matches!(out.get(k).and_then(Value::as_str), Some("0" | "0-0")) {
            out.remove(k);
        }
    }
    if out.contains_key("max_connections") && out.contains_key("max_concurrency") {
        out.remove("max_concurrency");
    }

    (!out.is_empty()).then_some(Value::Object(out))
}

pub(super) fn xhttp_normalize_headers(val: &Value) -> Option<Value> {
    let src = xhttp_parse_object(val)?;
    let mut out = Map::new();
    for (k, v) in src {
        let key = k.trim();
        if key.is_empty() {
            continue;
        }
        if let Some(arr) = v.as_array() {
            if let Some(first) = arr.iter().find_map(xhttp_value_str) {
                out.insert(key.to_string(), json!(first));
            }
        } else if let Some(s) = xhttp_value_str(&v) {
            out.insert(key.to_string(), json!(s));
        }
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

/// Build canonical snake_case XHTTP v1/v2 transport object from primary and nested `extra` layers.
pub(super) fn build_xhttp_transport(
    primary: &Map<String, Value>,
    extra_raw: Option<&Value>,
    default_host: Option<&str>,
) -> Value {
    let extra = extra_raw.map(xhttp_merge_extra_layers).unwrap_or_default();
    let mode = xhttp_lookup(primary, &extra, &["mode"])
        .and_then(|v| xhttp_match_enum(v, &["auto", "packet-up", "stream-up", "stream-one"]))
        .unwrap_or("auto");
    let path = xhttp_lookup(primary, &extra, &["path"])
        .and_then(xhttp_value_str)
        .unwrap_or_else(|| "/".to_string());
    let host = xhttp_lookup(primary, &extra, &["host"])
        .and_then(xhttp_value_str)
        .or_else(|| {
            default_host
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
        });

    let mut tr = Map::new();
    tr.insert("type".into(), json!("xhttp"));
    tr.insert("mode".into(), json!(mode));
    tr.insert("path".into(), json!(path));
    if let Some(h) = host {
        tr.insert("host".into(), json!(h));
    }

    if let Some(v) = xhttp_lookup(
        primary,
        &extra,
        &["xPaddingBytes", "x_padding_bytes", "xpaddingbytes"],
    ) && let Some(r) = xhttp_format_range(v, 1)
    {
        tr.insert("x_padding_bytes".into(), json!(r));
    }
    if let Some(v) = xhttp_lookup(
        primary,
        &extra,
        &[
            "noGRPCHeader",
            "noGrpcHeader",
            "no_grpc_header",
            "nogrpcheader",
        ],
    ) && let Some(b) = xhttp_parse_bool(v)
    {
        tr.insert("no_grpc_header".into(), json!(b));
    }
    if let Some(v) = xhttp_lookup(
        primary,
        &extra,
        &["noSSEHeader", "noSseHeader", "no_sse_header", "nosseheader"],
    ) && let Some(b) = xhttp_parse_bool(v)
    {
        tr.insert("no_sse_header".into(), json!(b));
    }
    if let Some(v) = xhttp_lookup(
        primary,
        &extra,
        &["scMaxEachPostBytes", "sc_max_each_post_bytes"],
    ) && let Some(r) = xhttp_format_range(v, 1)
    {
        tr.insert("sc_max_each_post_bytes".into(), json!(r));
    }
    if let Some(v) = xhttp_lookup(
        primary,
        &extra,
        &["scMinPostsIntervalMs", "sc_min_posts_interval_ms"],
    ) && let Some(r) = xhttp_format_range(v, 0)
    {
        tr.insert("sc_min_posts_interval_ms".into(), json!(r));
    }
    if let Some(v) = xhttp_lookup(
        primary,
        &extra,
        &["scStreamUpServerSecs", "sc_stream_up_server_secs"],
    ) && let Some(r) = xhttp_format_range(v, -1)
    {
        tr.insert("sc_stream_up_server_secs".into(), json!(r));
    }
    if let Some(v) = xhttp_lookup(
        primary,
        &extra,
        &["scMaxBufferedPosts", "sc_max_buffered_posts"],
    ) && let Some(i) = xhttp_parse_int_bound_val(v, 1)
    {
        tr.insert("sc_max_buffered_posts".into(), json!(i));
    }
    if let Some(v) = xhttp_lookup(
        primary,
        &extra,
        &["scMaxConcurrentPosts", "sc_max_concurrent_posts"],
    ) && let Some(i) = xhttp_parse_int_bound_val(v, 1)
    {
        tr.insert("sc_max_concurrent_posts".into(), json!(i));
    }
    if let Some(v) = xhttp_lookup(
        primary,
        &extra,
        &["serverMaxHeaderBytes", "server_max_header_bytes"],
    ) && let Some(i) = xhttp_parse_int_bound_val(v, 1)
    {
        tr.insert("server_max_header_bytes".into(), json!(i));
    }

    if let Some(v) = xhttp_lookup(
        primary,
        &extra,
        &[
            "sessionPlacement",
            "SessionIDPlacement",
            "sessionIDPlacement",
            "sessionIdPlacement",
            "session_placement",
            "session_id_placement",
        ],
    ) && let Some(m) = xhttp_match_enum(v, &["path", "query", "header", "cookie"])
    {
        tr.insert("session_placement".into(), json!(m));
    }
    if let Some(v) = xhttp_lookup(
        primary,
        &extra,
        &[
            "sessionKey",
            "SessionIDKey",
            "sessionIDKey",
            "sessionIdKey",
            "session_key",
            "session_id_key",
        ],
    ) && let Some(s) = xhttp_value_str(v)
    {
        tr.insert("session_key".into(), json!(s));
    }
    if let Some(v) = xhttp_lookup(
        primary,
        &extra,
        &[
            "sessionTable",
            "SessionIDTable",
            "sessionIDTable",
            "sessionIdTable",
            "session_table",
            "session_id_table",
        ],
    ) && let Some(s) = xhttp_value_str(v)
    {
        tr.insert("session_table".into(), json!(s));
    }
    if let Some(v) = xhttp_lookup(
        primary,
        &extra,
        &[
            "sessionLength",
            "SessionIDLength",
            "sessionIDLength",
            "sessionIdLength",
            "session_length",
            "session_id_length",
        ],
    ) && let Some(r) = xhttp_format_range(v, 1)
    {
        tr.insert("session_length".into(), json!(r));
    }
    if tr.contains_key("session_table")
        && tr
            .get("session_length")
            .and_then(Value::as_str)
            .is_none_or(|s| s.trim().is_empty())
    {
        tr.remove("session_table");
    }
    if let Some(v) = xhttp_lookup(primary, &extra, &["seqPlacement", "seq_placement"])
        && let Some(m) = xhttp_match_enum(v, &["path", "query", "header", "cookie"])
    {
        tr.insert("seq_placement".into(), json!(m));
    }
    if let Some(v) = xhttp_lookup(primary, &extra, &["seqKey", "seq_key"])
        && let Some(s) = xhttp_value_str(v)
    {
        tr.insert("seq_key".into(), json!(s));
    }
    if let Some(v) = xhttp_lookup(
        primary,
        &extra,
        &["uplinkDataPlacement", "uplink_data_placement"],
    ) && let Some(m) = xhttp_match_enum(v, &["body", "auto", "header", "cookie"])
        && (mode == "packet-up" || !matches!(m, "header" | "cookie"))
    {
        tr.insert("uplink_data_placement".into(), json!(m));
    }
    if let Some(v) = xhttp_lookup(primary, &extra, &["uplinkDataKey", "uplink_data_key"])
        && let Some(s) = xhttp_value_str(v)
    {
        tr.insert("uplink_data_key".into(), json!(s));
    }
    if let Some(v) = xhttp_lookup(primary, &extra, &["uplinkChunkSize", "uplink_chunk_size"])
        && let Some(r) = xhttp_format_range(v, 1)
    {
        tr.insert("uplink_chunk_size".into(), json!(r));
    }
    if let Some(v) = xhttp_lookup(
        primary,
        &extra,
        &["uplinkHttpMethod", "uplinkHTTPMethod", "uplink_http_method"],
    ) && let Some(m) = xhttp_match_enum(v, &["POST", "GET"])
    {
        tr.insert("uplink_http_method".into(), json!(m));
    }
    if let Some(v) = xhttp_lookup(
        primary,
        &extra,
        &["xPaddingObfsMode", "x_padding_obfs_mode"],
    ) && let Some(b) = xhttp_parse_bool(v)
    {
        tr.insert("x_padding_obfs_mode".into(), json!(b));
    }
    if let Some(v) = xhttp_lookup(
        primary,
        &extra,
        &["xPaddingPlacement", "x_padding_placement"],
    ) && let Some(m) = xhttp_match_enum(v, &["cookie", "header", "query", "queryInHeader"])
    {
        tr.insert("x_padding_placement".into(), json!(m));
    }
    if let Some(v) = xhttp_lookup(primary, &extra, &["xPaddingKey", "x_padding_key"])
        && let Some(s) = xhttp_value_str(v)
    {
        tr.insert("x_padding_key".into(), json!(s));
    }
    if let Some(v) = xhttp_lookup(primary, &extra, &["xPaddingHeader", "x_padding_header"])
        && let Some(s) = xhttp_value_str(v)
    {
        tr.insert("x_padding_header".into(), json!(s));
    }
    if let Some(v) = xhttp_lookup(primary, &extra, &["xPaddingMethod", "x_padding_method"])
        && let Some(m) = xhttp_match_enum(v, &["repeat-x", "tokenish"])
    {
        tr.insert("x_padding_method".into(), json!(m));
    }
    if let Some(v) = xhttp_lookup(primary, &extra, &["headers"])
        && let Some(hdrs) = xhttp_normalize_headers(v)
    {
        tr.insert("headers".into(), hdrs);
    }
    if let Some(v) = xhttp_lookup(primary, &extra, &["xmux"])
        && let Some(xmux) = xhttp_normalize_xmux(v)
    {
        tr.insert("xmux".into(), xmux);
    }

    Value::Object(tr)
}

pub(super) fn build_transport_object(params: &HashMap<String, String>) -> Option<Value> {
    let t = params
        .get("type")
        .map(String::as_str)
        .unwrap_or("tcp")
        .trim()
        .to_ascii_lowercase();
    let path = params
        .get("path")
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| "/".to_string());
    let host = params
        .get("host")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    match t.as_str() {
        "ws" => {
            let mut obj = Map::new();
            obj.insert("type".into(), json!("ws"));
            obj.insert("path".into(), json!(path));
            if let Some(h) = host {
                obj.insert("headers".into(), json!({ "Host": h }));
            }
            Some(Value::Object(obj))
        }
        "httpupgrade" => {
            let mut obj = Map::new();
            obj.insert("type".into(), json!("httpupgrade"));
            obj.insert("path".into(), json!(path));
            if let Some(h) = host {
                obj.insert("host".into(), json!(h));
            }
            Some(Value::Object(obj))
        }
        "grpc" => Some(json!({
            "type": "grpc",
            "service_name": params
                .get("servicename")
                .or_else(|| params.get("serviceName"))
                .or_else(|| params.get("service_name"))
                .or_else(|| params.get("path"))
                .cloned()
                .unwrap_or_default(),
        })),
        "xhttp" | "splithttp" => {
            let mut primary = Map::new();
            for (k, v) in params {
                if !v.trim().is_empty() {
                    primary.insert(k.clone(), json!(v));
                }
            }
            primary.insert("path".into(), json!(path));
            if let Some(h) = host {
                primary.insert("host".into(), json!(h));
            }
            let extra_raw = primary.get("extra").cloned();
            Some(build_xhttp_transport(&primary, extra_raw.as_ref(), None))
        }
        "http" | "h2" => {
            let mut obj = Map::new();
            obj.insert("type".into(), json!("http"));
            obj.insert("path".into(), json!(path));
            if let Some(h) = host {
                let hosts: Vec<&str> = h
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect();
                if !hosts.is_empty() {
                    obj.insert("host".into(), json!(hosts));
                }
            }
            Some(Value::Object(obj))
        }
        "kcp" | "mkcp" => Some(build_kcp_transport_from_params(params)),
        "quic" => Some(json!({ "type": "quic" })),
        _ => None,
    }
}

pub(super) fn parse_hy2_mbps_str(raw: &str) -> Option<u64> {
    let digits: String = raw
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse::<u64>().ok().filter(|&v| v > 0)
}

pub(super) fn build_kcp_transport_from_params(params: &HashMap<String, String>) -> Value {
    let mut obj = Map::new();
    obj.insert("type".into(), json!("kcp"));
    if let Some(ht) = params
        .get("headertype")
        .or_else(|| params.get("header_type"))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("none"))
    {
        obj.insert("header_type".into(), json!(ht));
    }
    if let Some(seed) = params
        .get("seed")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        obj.insert("seed".into(), json!(seed));
    }
    if let Some(dom) = params
        .get("domain")
        .or_else(|| params.get("host"))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        obj.insert("domain".into(), json!(dom));
    }
    for (dst, keys) in [
        ("mtu", ["mtu", "kcp_mtu"].as_slice()),
        ("tti", ["tti", "kcp_tti"].as_slice()),
        (
            "uplink_capacity",
            ["uplinkcapacity", "uplink_capacity", "kcp_uplink_capacity"].as_slice(),
        ),
        (
            "downlink_capacity",
            [
                "downlinkcapacity",
                "downlink_capacity",
                "kcp_downlink_capacity",
            ]
            .as_slice(),
        ),
        (
            "read_buffer_size",
            ["readbuffersize", "read_buffer_size", "kcp_read_buffer_size"].as_slice(),
        ),
        (
            "write_buffer_size",
            [
                "writebuffersize",
                "write_buffer_size",
                "kcp_write_buffer_size",
            ]
            .as_slice(),
        ),
    ] {
        if let Some(v) = keys
            .iter()
            .find_map(|k| params.get(*k))
            .and_then(|s| s.trim().parse::<u64>().ok())
            .filter(|&v| v > 0)
        {
            obj.insert(dst.into(), json!(v));
        }
    }
    if params
        .get("congestion")
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    {
        obj.insert("congestion".into(), json!(true));
    }
    if params
        .get("raw")
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    {
        obj.insert("raw".into(), json!(true));
    }
    Value::Object(obj)
}

#[derive(Clone, Copy)]
pub(super) struct KcpSourceFields<'a> {
    pub(super) header_type: &'a str,
    pub(super) seed: &'a str,
    pub(super) domain: &'a str,
    pub(super) mtu: u16,
    pub(super) tti: u16,
    pub(super) uplink_capacity: u32,
    pub(super) downlink_capacity: u32,
    pub(super) congestion: bool,
    pub(super) read_buffer_size: u16,
    pub(super) write_buffer_size: u16,
    pub(super) raw: bool,
}

pub(super) fn apply_kcp_transport_fields(tr: &mut Map<String, Value>, kcp: KcpSourceFields<'_>) {
    let ht = kcp.header_type.trim();
    if !ht.is_empty() && !ht.eq_ignore_ascii_case("none") {
        tr.insert("header_type".into(), json!(ht));
    }
    let seed = kcp.seed.trim();
    if !seed.is_empty() {
        tr.insert("seed".into(), json!(seed));
    }
    let dom = kcp.domain.trim();
    if !dom.is_empty() {
        tr.insert("domain".into(), json!(dom));
    }
    if kcp.mtu > 0 {
        tr.insert("mtu".into(), json!(kcp.mtu));
    }
    if kcp.tti > 0 {
        tr.insert("tti".into(), json!(kcp.tti));
    }
    if kcp.uplink_capacity > 0 {
        tr.insert("uplink_capacity".into(), json!(kcp.uplink_capacity));
    }
    if kcp.downlink_capacity > 0 {
        tr.insert("downlink_capacity".into(), json!(kcp.downlink_capacity));
    }
    if kcp.congestion {
        tr.insert("congestion".into(), json!(true));
    }
    if kcp.read_buffer_size > 0 {
        tr.insert("read_buffer_size".into(), json!(kcp.read_buffer_size));
    }
    if kcp.write_buffer_size > 0 {
        tr.insert("write_buffer_size".into(), json!(kcp.write_buffer_size));
    }
    if kcp.raw {
        tr.insert("raw".into(), json!(true));
    }
}

pub(super) fn parse_first_port_str(raw: &str) -> Option<u16> {
    raw.split([',', '-'])
        .next()
        .map(str::trim)
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|&p| p >= 1)
}

pub(super) fn split_host_port(hp: &str, default_port: u16) -> Option<(String, u16)> {
    if let Some(rest) = hp.strip_prefix('[') {
        let (ipv6, after) = rest.split_once(']')?;
        if ipv6.is_empty() {
            return None;
        }
        let port = if after.is_empty() {
            default_port
        } else {
            let p = after.strip_prefix(':')?;
            parse_first_port_str(p)?
        };
        return Some((ipv6.to_string(), port));
    }
    if let Some((h, p)) = hp.rsplit_once(':')
        && !h.contains(':')
    {
        if h.is_empty() {
            return None;
        }
        return Some((h.to_string(), parse_first_port_str(p)?));
    }
    if hp.is_empty() {
        return None;
    }
    Some((hp.to_string(), default_port))
}

pub(super) fn parse_query_params(q: &str) -> HashMap<String, String> {
    let normalized = if q.contains("&amp;") {
        std::borrow::Cow::Owned(q.replace("&amp;", "&"))
    } else {
        std::borrow::Cow::Borrowed(q)
    };
    let mut map = HashMap::new();
    for pair in normalized.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let key_orig = url_decode_percent(k);
        let val = url_decode_percent(v);
        let key_lc = key_orig.to_ascii_lowercase();
        if !key_orig.is_empty() && key_orig != key_lc {
            map.insert(key_orig, val.clone());
        }
        map.insert(key_lc, val);
    }
    map
}

pub(super) fn url_decode(s: &str) -> String {
    let mut bytes = Vec::with_capacity(s.len());
    let raw = s.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' && i + 2 < raw.len() {
            if let Ok(hex_str) = std::str::from_utf8(&raw[i + 1..i + 3])
                && let Ok(b) = u8::from_str_radix(hex_str, 16)
            {
                bytes.push(b);
                i += 3;
                continue;
            }
        } else if raw[i] == b'+' {
            bytes.push(b' ');
            i += 1;
            continue;
        }
        bytes.push(raw[i]);
        i += 1;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

pub(crate) use crate::geo::extract_flag_emoji_country_code;

pub(super) struct DesyncParams<'a> {
    pub(super) opts: &'a str,
    pub(super) preset: &'a str,
    pub(super) mode: &'a str,
    pub(super) auto_tune: bool,
    pub(super) fooling: &'a str,
    pub(super) split_pos: &'a str,
    pub(super) fake_ttl: u8,
    pub(super) fake_sni: &'a str,
    pub(super) sni_pool: &'a [String],
    pub(super) repeats: u8,
    pub(super) split_delay_ms: u32,
    pub(super) tlsrec_first: bool,
    pub(super) seqovl: u16,
    pub(super) syndata: bool,
    pub(super) wsize: u32,
    pub(super) wscale: Option<u8>,
    pub(super) host_fake: bool,
    pub(super) fake_payload: &'a str,
    pub(super) fake_tls: &'a str,
    pub(super) ipfrag: bool,
    pub(super) udp_fake: bool,
    pub(super) udp_repeats: u8,
    pub(super) udp_fake_ttl: u8,
    pub(super) udp_fake_payload: &'a str,
    pub(super) udp_out_range: &'a str,
    pub(super) udp_keep_socket: &'a str,
    pub(super) udplen: u16,
}

pub(super) const CS2_STUN_UDP_FAKE_PAYLOAD: &str = "0x000100502112a4425a4b4b7568477865706e64300006000951427a503a746e576b000000c0570004000003e7802a0008b6bcef7bb3f7289800250000002400046e001eff00080014aa4f94f91ff5cebedfec9e66add3dd9bb795ed6e802800042b1fb635";

pub(super) fn gt_udp_desync_profile(preset: &str) -> Option<(u8, &'static str)> {
    match preset.trim().to_ascii_lowercase().as_str() {
        "gt1" => Some((1, "1-2")),
        "gt2" => Some((5, "1-2")),
        "gt3" => Some((5, "1-3")),
        "gt4" => Some((10, "1-4")),
        _ => None,
    }
}

pub(super) fn normalize_desync_fooling(raw: &str) -> &str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "tcbteardown" | "tcb-teardown" => "tcb_teardown",
        "ip6routing" | "ip6-routing" => "ip6_routing",
        "ip6destopt" | "ip6-destopt" => "ip6_destopt",
        _ => raw.trim(),
    }
}

pub(super) fn normalize_split_pos_token(token: &str) -> String {
    let trimmed = token.trim();
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower
        .strip_prefix("sniext+")
        .or_else(|| lower.strip_prefix("sni+"))
        && let Ok(n) = rest.parse::<usize>()
        && n >= 1
    {
        return "sniext+1".to_string();
    }
    trimmed.to_string()
}

pub(super) fn parse_split_pos_value(raw: &str) -> Option<Value> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains(',') {
        let parts: Vec<Value> = trimmed
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .filter_map(|p| {
                let norm = normalize_split_pos_token(p);
                if let Ok(n) = norm.parse::<i64>() {
                    (n > 0).then(|| json!(n))
                } else {
                    Some(json!(norm))
                }
            })
            .collect();
        (!parts.is_empty()).then_some(Value::Array(parts))
    } else {
        let norm = normalize_split_pos_token(trimmed);
        if let Ok(n) = norm.parse::<i64>() {
            (n > 0).then(|| json!(n))
        } else {
            Some(json!(norm))
        }
    }
}
