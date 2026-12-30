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
            obj.set_val("tag", json!(tag.trim()));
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
        out.set_val("h_max_reusable_secs", json!(r));
    }
    if let Some(v) = xhttp_lookup(&src, &empty, &["hKeepAlivePeriod", "h_keep_alive_period"])
        && let Some(i) = xhttp_parse_int_bound_val(v, 0)
    {
        out.set_val("h_keep_alive_period", json!(i));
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
        tr.set_val("header_type", json!(ht));
    }
    let seed = kcp.seed.trim();
    if !seed.is_empty() {
        tr.set_val("seed", json!(seed));
    }
    let dom = kcp.domain.trim();
    if !dom.is_empty() {
        tr.set_val("domain", json!(dom));
    }
    if kcp.mtu > 0 {
        tr.set_val("mtu", json!(kcp.mtu));
    }
    if kcp.tti > 0 {
        tr.set_val("tti", json!(kcp.tti));
    }
    if kcp.uplink_capacity > 0 {
        tr.set_val("uplink_capacity", json!(kcp.uplink_capacity));
    }
    if kcp.downlink_capacity > 0 {
        tr.set_val("downlink_capacity", json!(kcp.downlink_capacity));
    }
    if kcp.congestion {
        tr.set_bool("congestion", true);
    }
    if kcp.read_buffer_size > 0 {
        tr.set_val("read_buffer_size", json!(kcp.read_buffer_size));
    }
    if kcp.write_buffer_size > 0 {
        tr.set_val("write_buffer_size", json!(kcp.write_buffer_size));
    }
    if kcp.raw {
        tr.set_bool("raw", true);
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
