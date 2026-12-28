use super::schema::*;
use super::*;

pub(super) struct LegacyUciBlock {
    pub(super) kind: String,
    pub(super) name: String,
    pub(super) options: HashMap<String, String>,
    pub(super) lists: HashMap<String, Vec<String>>,
}

pub(crate) fn url_encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

pub fn parse_csqtt_hashes_tokens<'a, I>(items: I) -> Vec<String>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut out = Vec::new();
    for raw in items {
        for part in raw.split([',', '|', ';', '+', '\r', '\n', '\t', ' ']) {
            let mut item = part.trim();
            if item.is_empty() {
                continue;
            }
            if let Some(join_idx) = item.rfind("/call/join/") {
                let tail = &item[join_idx + "/call/join/".len()..];
                item = tail
                    .split(['?', '#', '/'])
                    .next()
                    .map(str::trim)
                    .unwrap_or("");
            }
            if !item.is_empty() && !out.iter().any(|existing: &String| existing == item) {
                out.push(item.to_string());
            }
        }
    }
    out
}

pub(super) fn valid_lladdr_separator(t: &str) -> Option<char> {
    if t.len() != 17 {
        return None;
    }
    let sep = match t.as_bytes()[2] {
        b':' => ':',
        b'-' => '-',
        _ => return None,
    };
    let mut count = 0usize;
    for part in t.split(sep) {
        if part.len() != 2 || !part.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        count += 1;
    }
    (count == 6).then_some(sep)
}

pub fn normalize_lladdr(s: &str) -> Option<String> {
    let t = s.trim();
    let sep = valid_lladdr_separator(t)?;
    let mut lower = t.to_ascii_lowercase();
    if sep == '-' {
        lower = lower.replace('-', ":");
    }
    Some(lower)
}

pub(crate) fn collect_normalized_lladdrs<'a, I>(tokens: I) -> Vec<String>
where
    I: IntoIterator<Item = &'a String>,
{
    let mut addrs = Vec::new();
    for t in tokens {
        if let Some(m) = normalize_lladdr(t)
            && !addrs.contains(&m)
        {
            addrs.push(m);
        }
    }
    addrs
}

pub fn is_mac_address(s: &str) -> bool {
    valid_lladdr_separator(s.trim()).is_some()
}

pub(super) fn strip_uci_inline_comment(line: &str) -> &str {
    let mut s = line.trim();
    if let Some(idx) = s.find('#') {
        s = s[..idx].trim();
    }
    if s.starts_with("//") {
        return "";
    }
    if let Some(idx) = s.find("//")
        && s[..idx].ends_with(char::is_whitespace)
    {
        s = s[..idx].trim();
    }
    s
}

pub(super) fn norm_domain_compare_key(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    lower
        .strip_prefix("domain:")
        .or_else(|| lower.strip_prefix("domain_suffix:"))
        .unwrap_or(&lower)
        .trim()
        .to_string()
}

pub(super) fn push_clean_tokens_from_str(raw: &str, out: &mut Vec<String>) {
    let push_uniq = |tok: &str, out: &mut Vec<String>| {
        let trimmed = tok.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    };
    for line in raw.lines() {
        let cleaned = strip_uci_inline_comment(line);
        if cleaned.is_empty() {
            continue;
        }
        let lower = cleaned.to_ascii_lowercase();
        if lower.starts_with("regex:") || lower.starts_with("domain_regex:") {
            // Preserve commas/spaces inside regex quantifiers/groups (e.g. `{1,3}`, `(a|b)`),
            // while still splitting separate tokens delimited by `,` / whitespace at depth 0.
            let mut paren = 0usize;
            let mut brace = 0usize;
            let mut bracket = 0usize;
            let mut escaped = false;
            let mut start = 0usize;
            for (idx, ch) in cleaned.char_indices() {
                if escaped {
                    escaped = false;
                    continue;
                }
                if ch == '\\' {
                    escaped = true;
                    continue;
                }
                match ch {
                    '(' if bracket == 0 => paren += 1,
                    ')' if bracket == 0 => paren = paren.saturating_sub(1),
                    '{' if bracket == 0 => brace += 1,
                    '}' if bracket == 0 => brace = brace.saturating_sub(1),
                    '[' => bracket += 1,
                    ']' => bracket = bracket.saturating_sub(1),
                    ',' | ' ' | '\t' if paren == 0 && brace == 0 && bracket == 0 => {
                        push_uniq(&cleaned[start..idx], out);
                        start = idx + ch.len_utf8();
                    }
                    _ => {}
                }
            }
            push_uniq(&cleaned[start..], out);
            continue;
        }
        for part in cleaned.split([',', ' ', '\t']) {
            push_uniq(part, out);
        }
    }
}

pub(super) fn clean_domain_tokens_from_json_value(val: &Value) -> Vec<String> {
    let mut out = Vec::new();
    match val {
        Value::String(s) => push_clean_tokens_from_str(s, &mut out),
        Value::Array(arr) => {
            for item in arr {
                if let Some(s) = item.as_str() {
                    push_clean_tokens_from_str(s, &mut out);
                }
            }
        }
        _ => {}
    }
    out
}

pub(super) fn extract_explicit_domain_tokens_with<F>(mut fetch_tokens: F) -> Vec<String>
where
    F: FnMut(&str) -> Vec<String>,
{
    let mut out = Vec::new();
    let mut push_unique = |tok: String| {
        if !tok.is_empty() && !out.iter().any(|existing: &String| existing == &tok) {
            out.push(tok);
        }
    };
    for key in [
        "domain",
        "domains",
        "domain_suffix",
        "domain_suffix_text",
        "domain_text",
    ] {
        for tok in fetch_tokens(key) {
            push_unique(tok);
        }
    }
    for tok in fetch_tokens("domain_keyword") {
        let low = tok.to_ascii_lowercase();
        let formatted = if low.starts_with("keyword:") || low.starts_with("domain_keyword:") {
            tok
        } else {
            format!("keyword:{tok}")
        };
        push_unique(formatted);
    }
    for tok in fetch_tokens("domain_regex") {
        let low = tok.to_ascii_lowercase();
        let formatted = if low.starts_with("regex:") || low.starts_with("domain_regex:") {
            tok
        } else {
            format!("regex:{tok}")
        };
        push_unique(formatted);
    }
    out
}

pub(super) fn extract_explicit_domain_tokens_from_json_obj(
    obj: &serde_json::Map<String, Value>,
) -> Vec<String> {
    extract_explicit_domain_tokens_with(|key| {
        obj.get(key)
            .map(clean_domain_tokens_from_json_value)
            .unwrap_or_default()
    })
}

pub(super) fn raw_lines_have_comments(raw: &str) -> bool {
    raw.lines().any(|line| {
        let t = line.trim();
        t.contains('#') || t.contains("//")
    })
}

pub(super) fn resolve_json_domain_field(
    existing_obj: Option<&serde_json::Map<String, Value>>,
    stored_raw: Option<&str>,
    domains: &[String],
) -> Option<Value> {
    if domains.is_empty() {
        return None;
    }
    if let Some(ex_val) = existing_obj.and_then(|o| o.get("domain"))
        && clean_domain_tokens_from_json_value(ex_val) == domains
    {
        return Some(ex_val.clone());
    }
    if let Some(raw) = stored_raw {
        let mut parsed = Vec::new();
        push_clean_tokens_from_str(raw, &mut parsed);
        if parsed == domains {
            return Some(Value::String(raw.to_string()));
        }
    }
    Some(Value::String(domains.join("\n")))
}

pub(super) fn resolve_json_subnet_field(
    existing_obj: Option<&serde_json::Map<String, Value>>,
    stored_raw: Option<&str>,
    subnets: &[String],
) -> Option<Value> {
    if subnets.is_empty() {
        return None;
    }
    if let Some(ex_val) =
        existing_obj.and_then(|o| o.get("ip_cidr").or_else(|| o.get("user_subnets")))
        && clean_domain_tokens_from_json_value(ex_val) == subnets
        && matches!(ex_val, Value::String(s) if raw_lines_have_comments(s))
    {
        return Some(ex_val.clone());
    }
    if let Some(raw) = stored_raw {
        let mut parsed = Vec::new();
        push_clean_tokens_from_str(raw, &mut parsed);
        if parsed == subnets {
            return Some(Value::String(raw.to_string()));
        }
    }
    Some(Value::String(subnets.join("\n")))
}

pub(super) fn source_type_server_key(stype: &str) -> Option<&'static str> {
    match stype {
        "anytls" => Some("anytls_server"),
        "naive" => Some("naive_server"),
        "mieru" => Some("mieru_server"),
        "trusttunnel" => Some("trusttunnel_server"),
        "tewfai" => Some("tewfai_server"),
        "masque" => Some("masque_server"),
        "openconnect" => Some("openconnect_server"),
        "shadowtls" => Some("shadowtls_server"),
        "snell" => Some("snell_server"),
        "openvpn" => Some("openvpn_server"),
        "mtproto" => Some("mtproto_server"),
        _ => None,
    }
}

pub(super) fn source_type_port_keys(stype: &str) -> &'static [&'static str] {
    match stype {
        "anytls" => &["anytls_server_port", "anytls_port"],
        "naive" => &["naive_server_port", "naive_port"],
        "mieru" => &["mieru_server_port", "mieru_port"],
        "trusttunnel" => &["trusttunnel_server_port", "trusttunnel_port"],
        "tewfai" => &["tewfai_server_port", "tewfai_port"],
        "masque" => &["masque_server_port", "masque_port"],
        "openconnect" => &["openconnect_server_port", "openconnect_port"],
        "shadowtls" => &["shadowtls_server_port", "shadowtls_port"],
        "snell" => &["snell_server_port", "snell_port"],
        "openvpn" => &["openvpn_server_port", "openvpn_port"],
        "mtproto" => &["mtproto_port"],
        _ => &[],
    }
}

pub(super) fn extract_uci_source_port_specs(
    b: &LegacyUciBlock,
    stype: &str,
    from_section: bool,
    allow_generic: bool,
) -> (u16, Vec<String>) {
    let mut ports: Vec<String> = Vec::new();
    let list_keys: &[&str] = if !from_section || stype == "mieru" {
        if allow_generic || !from_section {
            &["server_ports", "mieru_server_ports", "mieru_port_bindings"]
        } else {
            &["mieru_server_ports", "mieru_port_bindings"]
        }
    } else if allow_generic {
        &["server_ports"]
    } else {
        &[]
    };
    for key in list_keys {
        for item in b.list(key) {
            let norm = item.trim().replace(':', "-");
            if !norm.is_empty() && !ports.contains(&norm) {
                ports.push(norm);
            }
        }
    }
    let mut scalar_keys: Vec<&'static str> = Vec::new();
    if !from_section || allow_generic {
        scalar_keys.extend_from_slice(&["server_port", "port"]);
    }
    if from_section {
        scalar_keys.extend_from_slice(source_type_port_keys(stype));
    } else {
        scalar_keys.extend_from_slice(&[
            "anytls_server_port",
            "anytls_port",
            "naive_server_port",
            "naive_port",
            "mieru_server_port",
            "mieru_port",
            "trusttunnel_server_port",
            "trusttunnel_port",
            "tewfai_server_port",
            "tewfai_port",
            "masque_server_port",
            "masque_port",
            "openconnect_server_port",
            "openconnect_port",
            "shadowtls_server_port",
            "shadowtls_port",
            "snell_server_port",
            "snell_port",
            "openvpn_server_port",
            "openvpn_port",
            "mtproto_port",
        ]);
    }
    let mut single_port: u16 = 0;
    for key in scalar_keys {
        if let Some(raw) = b.opt(key) {
            let t = raw.trim();
            if t.is_empty() {
                continue;
            }
            if let Ok(p) = t.parse::<u16>()
                && p > 0
            {
                if single_port == 0 {
                    single_port = p;
                }
            } else if stype == "mieru" {
                for tok in t.split(|c: char| c == ',' || c.is_whitespace()) {
                    let norm = tok.trim().replace(':', "-");
                    if !norm.is_empty() && !ports.contains(&norm) {
                        ports.push(norm);
                    }
                }
            }
        }
    }
    (single_port, ports)
}

pub(super) fn split_wg_endpoint_host_port(endpoint: &str) -> (String, Option<String>) {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return (String::new(), None);
    }
    if let Some(after_open) = trimmed.strip_prefix('[')
        && let Some((host, tail)) = after_open.split_once(']')
    {
        let port = tail
            .strip_prefix(':')
            .map(str::trim)
            .filter(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
            .map(str::to_string);
        return (host.trim().to_string(), port);
    }
    if trimmed.matches(':').count() == 1
        && let Some((host, port)) = trimmed.rsplit_once(':')
    {
        let h = host.trim();
        let p = port.trim();
        if !h.is_empty() && !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) {
            return (h.to_string(), Some(p.to_string()));
        }
    }
    (trimmed.to_string(), None)
}

pub(super) fn extract_uci_wg_endpoint(b: &LegacyUciBlock, prefer_awg: bool) -> String {
    if prefer_awg && b.options.contains_key("awg_endpoint") {
        return b
            .opt("awg_endpoint")
            .map(str::trim)
            .unwrap_or("")
            .to_string();
    }
    if prefer_awg
        && (b.options.contains_key("awg_server_address")
            || b.options.contains_key("awg_server_port"))
    {
        let host = b.opt("awg_server_address").map(str::trim).unwrap_or("");
        if host.is_empty() {
            return String::new();
        }
        let port = b.opt_nonzero_u16(&["awg_server_port", "wg_server_port", "server_port", "port"]);
        return if port > 0 {
            if host.contains(':') && !host.starts_with('[') {
                format!("[{host}]:{port}")
            } else {
                format!("{host}:{port}")
            }
        } else {
            host.to_string()
        };
    }
    if let Some(ep) = b.opt_any(if prefer_awg {
        &["awg_endpoint", "wg_endpoint"]
    } else {
        &["wg_endpoint", "awg_endpoint"]
    }) {
        return ep.to_string();
    }
    let Some(host) = b.opt_any(if prefer_awg {
        &["awg_server_address", "wg_server", "wg_server_address"]
    } else {
        &["wg_server", "wg_server_address", "awg_server_address"]
    }) else {
        return String::new();
    };
    let port = b.opt_nonzero_u16(if prefer_awg {
        &["awg_server_port", "wg_server_port", "server_port", "port"]
    } else {
        &["wg_server_port", "awg_server_port", "server_port", "port"]
    });
    if port > 0 {
        if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        }
    } else {
        host.to_string()
    }
}

pub(super) fn fill_outbound_source_from_uci_block(
    src: &mut OutboundSource,
    b: &LegacyUciBlock,
    from_section: bool,
    allow_generic: bool,
) {
    let st = src.source_type.as_str();
    if src.server.trim().is_empty() {
        let mut keys: Vec<&'static str> = Vec::new();
        if !from_section || allow_generic {
            keys.extend_from_slice(&["server", "server_address"]);
        }
        if let Some(k) = source_type_server_key(st) {
            keys.push(k);
        }
        if !from_section {
            keys.extend_from_slice(&[
                "anytls_server",
                "naive_server",
                "mieru_server",
                "trusttunnel_server",
                "tewfai_server",
                "masque_server",
                "openconnect_server",
                "shadowtls_server",
                "snell_server",
                "openvpn_server",
                "mtproto_server",
            ]);
        }
        if let Some(v) = b.opt_any(&keys) {
            src.server = v.to_string();
        }
    }
    if src.server_port == 0 && src.server_ports.is_empty() {
        let (p, ps) = extract_uci_source_port_specs(b, st, from_section, allow_generic);
        src.server_port = p;
        src.server_ports = ps;
    } else if src.server_ports.is_empty() {
        let (_, ps) = extract_uci_source_port_specs(b, st, from_section, allow_generic);
        src.server_ports = ps;
    }
    if src.username.is_empty() && st != "tewfai" {
        let mut keys: Vec<&'static str> = Vec::new();
        if !from_section || allow_generic {
            keys.extend_from_slice(&["username", "user"]);
        }
        match st {
            "naive" => keys.push("naive_username"),
            "mieru" => keys.push("mieru_username"),
            "trusttunnel" => keys.push("trusttunnel_username"),
            "openconnect" => keys.extend_from_slice(&["openconnect_username", "openconnect_user"]),
            "openvpn" => keys.extend_from_slice(&["openvpn_username", "openvpn_user"]),
            _ if !from_section => keys.extend_from_slice(&[
                "naive_username",
                "mieru_username",
                "trusttunnel_username",
                "openconnect_username",
                "openconnect_user",
                "openvpn_username",
                "openvpn_user",
            ]),
            _ => {}
        }
        if let Some(v) = b.opt_any(&keys) {
            src.username = v.to_string();
        }
    }
    if src.password.is_empty() {
        let mut keys: Vec<&'static str> = Vec::new();
        if !from_section || allow_generic {
            keys.push("password");
        }
        match st {
            "anytls" => keys.push("anytls_password"),
            "naive" => keys.push("naive_password"),
            "mieru" => keys.push("mieru_password"),
            "trusttunnel" => keys.push("trusttunnel_password"),
            "tewfai" => keys.push("tewfai_password"),
            "openconnect" => keys.push("openconnect_password"),
            "openvpn" => keys.push("openvpn_password"),
            "shadowtls" => keys.push("shadowtls_password"),
            "masque" => keys.push("masque_access_token"),
            _ if !from_section => keys.extend_from_slice(&[
                "anytls_password",
                "naive_password",
                "mieru_password",
                "trusttunnel_password",
                "tewfai_password",
                "openconnect_password",
                "openvpn_password",
                "shadowtls_password",
                "masque_access_token",
            ]),
            _ => {}
        }
        if let Some(v) = b.opt_any(&keys) {
            src.password = v.to_string();
        }
    }
    if src.psk.is_empty() {
        let mut keys: Vec<&'static str> = Vec::new();
        if !from_section || allow_generic {
            keys.push("psk");
        }
        if !from_section || st == "snell" {
            keys.push("snell_psk");
        }
        if let Some(v) = b.opt_any(&keys) {
            src.psk = v.to_string();
        }
    }
    if src.uuid.is_empty() {
        let mut keys: Vec<&'static str> = Vec::new();
        if !from_section || allow_generic {
            keys.push("uuid");
        }
        if !from_section || st == "tewfai" {
            keys.push("tewfai_uuid");
        }
        if st == "tewfai" {
            // Legacy 1.x connection wizard saved TewFai UUID under `tewfai_username` / `username`.
            keys.push("tewfai_username");
            if !from_section || allow_generic {
                keys.extend_from_slice(&["username", "user"]);
            }
        }
        if let Some(v) = b.opt_any(&keys) {
            src.uuid = v.to_string();
        }
    }
    if st == "tewfai" && !src.username.is_empty() {
        if src.uuid.is_empty() {
            src.uuid = std::mem::take(&mut src.username);
        } else {
            src.username.clear();
        }
    }
    if !src.sni.trim().is_empty() {
        src.tls_sni = src.sni.trim().to_string();
    } else if src.tls_sni.is_empty() {
        let mut keys: Vec<&'static str> = Vec::new();
        if !from_section || allow_generic {
            keys.extend_from_slice(&["sni", "tls_sni", "tls_server_name"]);
        }
        match st {
            "anytls" => keys.push("anytls_sni"),
            "naive" => keys.push("naive_sni"),
            "trusttunnel" => keys.push("trusttunnel_sni"),
            "tewfai" => keys.push("tewfai_sni"),
            "masque" => keys.push("masque_sni"),
            "openconnect" => keys.push("openconnect_sni"),
            "shadowtls" => keys.push("shadowtls_sni"),
            _ if !from_section => keys.extend_from_slice(&[
                "anytls_sni",
                "naive_sni",
                "trusttunnel_sni",
                "tewfai_sni",
                "masque_sni",
                "openconnect_sni",
                "shadowtls_sni",
            ]),
            _ => {}
        }
        if let Some(v) = b.opt_any(&keys) {
            src.tls_sni = v.to_string();
            if src.sni.is_empty() {
                src.sni = v.to_string();
            }
        }
    } else if src.sni.is_empty() {
        src.sni = src.tls_sni.trim().to_string();
    }
    if !src.tls_insecure {
        let mut keys: Vec<&'static str> = Vec::new();
        if !from_section || allow_generic {
            keys.push("tls_insecure");
        }
        match st {
            "anytls" => keys.push("anytls_insecure"),
            "trusttunnel" => keys.push("trusttunnel_insecure"),
            "tewfai" => keys.push("tewfai_insecure"),
            "masque" => keys.push("masque_insecure"),
            "openconnect" => keys.push("openconnect_insecure"),
            "shadowtls" => keys.push("shadowtls_insecure"),
            _ if !from_section => keys.extend_from_slice(&[
                "anytls_insecure",
                "trusttunnel_insecure",
                "tewfai_insecure",
                "masque_insecure",
                "openconnect_insecure",
                "shadowtls_insecure",
            ]),
            _ => {}
        }
        if b.bool_any(&keys) {
            src.tls_insecure = true;
        }
    }
    if !from_section || matches!(st, "wireguard" | "awg" | "warp") {
        let prefer_awg = st == "awg";
        if src.wg_endpoint.trim().is_empty() {
            let ep = extract_uci_wg_endpoint(b, prefer_awg);
            if !ep.is_empty() {
                src.wg_endpoint = ep;
            }
        }
        if src.wg_private_key.is_empty() {
            if prefer_awg && b.options.contains_key("awg_private_key") {
                src.wg_private_key = b
                    .opt("awg_private_key")
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
            } else if let Some(v) = b.opt_any(if prefer_awg {
                &["awg_private_key", "wg_private_key", "private_key"]
            } else {
                &["wg_private_key", "awg_private_key", "private_key"]
            }) {
                src.wg_private_key = v.to_string();
            }
        }
        if src.wg_peer_public_key.is_empty() {
            if prefer_awg && b.options.contains_key("awg_peer_public_key") {
                src.wg_peer_public_key = b
                    .opt("awg_peer_public_key")
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
            } else if let Some(v) = b.opt_any(if prefer_awg {
                &[
                    "awg_peer_public_key",
                    "awg_public_key",
                    "wg_peer_public_key",
                    "peer_public_key",
                ]
            } else {
                &[
                    "wg_peer_public_key",
                    "awg_peer_public_key",
                    "awg_public_key",
                    "peer_public_key",
                ]
            }) {
                src.wg_peer_public_key = v.to_string();
            }
        }
        if src.wg_preshared_key.is_empty() {
            if prefer_awg && b.options.contains_key("awg_preshared_key") {
                src.wg_preshared_key = b
                    .opt("awg_preshared_key")
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
            } else if let Some(v) = b.opt_any(if prefer_awg {
                &["awg_preshared_key", "wg_preshared_key", "preshared_key"]
            } else {
                &["wg_preshared_key", "awg_preshared_key", "preshared_key"]
            }) {
                src.wg_preshared_key = v.to_string();
            }
        }
        if src.wg_local_address.is_empty() {
            let raw_addrs = if st == "awg"
                && (b.lists.contains_key("awg_local_address")
                    || b.options.contains_key("awg_local_address"))
            {
                b.csv_list("awg_local_address")
            } else {
                let keys: &[&str] = if st == "awg" {
                    &[
                        "awg_local_address",
                        "wg_local_address",
                        "awg_address",
                        "local_address",
                    ]
                } else if st == "warp" {
                    &[
                        "warp_local_address",
                        "wg_local_address",
                        "awg_local_address",
                        "awg_address",
                        "local_address",
                    ]
                } else {
                    &[
                        "wg_local_address",
                        "awg_local_address",
                        "awg_address",
                        "local_address",
                    ]
                };
                b.csv_list_any(keys)
            };
            if !raw_addrs.is_empty() {
                src.wg_local_address =
                    crate::config_gen::normalize_wg_local_addresses(&raw_addrs, "").join(", ");
            }
        }
        if src.wg_reserved.is_empty() {
            if st == "awg"
                && (b.lists.contains_key("awg_reserved") || b.options.contains_key("awg_reserved"))
            {
                src.wg_reserved = b.csv_list("awg_reserved").join(", ");
            } else {
                let keys: &[&str] = if st == "awg" {
                    &["awg_reserved", "wg_reserved", "reserved"]
                } else {
                    &["wg_reserved", "awg_reserved", "reserved"]
                };
                if let Some(v) = b.csv_any(keys) {
                    src.wg_reserved = v;
                }
            }
        }
        if src.wg_mtu == 0 {
            if prefer_awg && b.options.contains_key("awg_mtu") {
                src.wg_mtu = b
                    .opt("awg_mtu")
                    .and_then(|v| v.trim().parse::<u16>().ok())
                    .unwrap_or(0);
            } else {
                src.wg_mtu = b.opt_nonzero_u16(if prefer_awg {
                    &["awg_mtu", "wg_mtu", "mtu"]
                } else {
                    &["wg_mtu", "awg_mtu", "mtu"]
                });
            }
        }
        if src.awg_version.is_empty()
            && let Some(v) = b.opt_any(&["awg_version"])
        {
            src.awg_version = v.to_string();
        }
        if src.awg_keepalive.is_empty()
            && let Some(v) = b.opt_any(&[
                "awg_keepalive",
                "keepalive",
                "persistent_keepalive",
                "persistent_keepalive_interval",
            ])
        {
            src.awg_keepalive = v.to_string();
        }
        if src.awg_jc == 0 {
            src.awg_jc = b.opt_u16(&["awg_jc", "jc"]);
        }
        if src.awg_jmin == 0 {
            src.awg_jmin = b.opt_u16(&["awg_jmin", "jmin"]);
        }
        if src.awg_jmax == 0 {
            src.awg_jmax = b.opt_u16(&["awg_jmax", "jmax"]);
        }
        if src.awg_s1 == 0 {
            src.awg_s1 = b.opt_u16(&["awg_s1", "s1"]);
        }
        if src.awg_s2 == 0 {
            src.awg_s2 = b.opt_u16(&["awg_s2", "s2"]);
        }
        if src.awg_s3 == 0 {
            src.awg_s3 = b.opt_u16(&["awg_s3", "s3"]);
        }
        if src.awg_s4 == 0 {
            src.awg_s4 = b.opt_u16(&["awg_s4", "s4"]);
        }
        if src.awg_h1.is_empty()
            && let Some(v) = b.opt_any(&["awg_h1", "h1"])
        {
            src.awg_h1 = v.to_string();
        }
        if src.awg_h2.is_empty()
            && let Some(v) = b.opt_any(&["awg_h2", "h2"])
        {
            src.awg_h2 = v.to_string();
        }
        if src.awg_h3.is_empty()
            && let Some(v) = b.opt_any(&["awg_h3", "h3"])
        {
            src.awg_h3 = v.to_string();
        }
        if src.awg_h4.is_empty()
            && let Some(v) = b.opt_any(&["awg_h4", "h4"])
        {
            src.awg_h4 = v.to_string();
        }
        if src.awg_i1.is_empty()
            && let Some(v) = b.opt_any(&["awg_i1", "i1"])
        {
            src.awg_i1 = v.to_string();
        }
        if src.awg_i2.is_empty()
            && let Some(v) = b.opt_any(&["awg_i2", "i2"])
        {
            src.awg_i2 = v.to_string();
        }
        if src.awg_i3.is_empty()
            && let Some(v) = b.opt_any(&["awg_i3", "i3"])
        {
            src.awg_i3 = v.to_string();
        }
        if src.awg_i4.is_empty()
            && let Some(v) = b.opt_any(&["awg_i4", "i4"])
        {
            src.awg_i4 = v.to_string();
        }
        if src.awg_i5.is_empty()
            && let Some(v) = b.opt_any(&["awg_i5", "i5"])
        {
            src.awg_i5 = v.to_string();
        }
        if src.awg_j1.is_empty()
            && let Some(v) = b.opt_any(&["awg_j1", "j1"])
        {
            src.awg_j1 = v.to_string();
        }
        if src.awg_j2.is_empty()
            && let Some(v) = b.opt_any(&["awg_j2", "j2"])
        {
            src.awg_j2 = v.to_string();
        }
        if src.awg_j3.is_empty()
            && let Some(v) = b.opt_any(&["awg_j3", "j3"])
        {
            src.awg_j3 = v.to_string();
        }
        if src.awg_itime == 0
            && let Some(v) = b.opt_any(&["awg_itime", "itime"])
            && let Ok(n) = v.trim().parse::<u32>()
        {
            src.awg_itime = n;
        }
        if src.awg_header_protection_key.is_empty()
            && let Some(v) = b.opt_any(&["awg_header_protection_key", "header_protection_key"])
        {
            src.awg_header_protection_key = v.to_string();
        }
        if src.awg_content_padding_addition.is_empty()
            && let Some(v) =
                b.opt_any(&["awg_content_padding_addition", "content_padding_addition"])
        {
            src.awg_content_padding_addition = v.to_string();
        }
        if !src.awg_random_trailers && b.bool_any(&["awg_random_trailers", "random_trailers"]) {
            src.awg_random_trailers = true;
        }
        if !src.awg_disable_cookies && b.bool_any(&["awg_disable_cookies", "disable_cookies"]) {
            src.awg_disable_cookies = true;
        }
        if src.awg_rekey_after_time.is_empty()
            && let Some(v) = b.opt_any(&["awg_rekey_after_time", "rekey_after_time"])
        {
            src.awg_rekey_after_time = v.to_string();
        }
        if src.awg_rekey_timeout.is_empty()
            && let Some(v) = b.opt_any(&["awg_rekey_timeout", "rekey_timeout"])
        {
            src.awg_rekey_timeout = v.to_string();
        }
        if src.awg_reject_after_time.is_empty()
            && let Some(v) = b.opt_any(&["awg_reject_after_time", "reject_after_time"])
        {
            src.awg_reject_after_time = v.to_string();
        }
        if src.awg_keepalive_timeout.is_empty()
            && let Some(v) = b.opt_any(&["awg_keepalive_timeout", "keepalive_timeout"])
        {
            src.awg_keepalive_timeout = v.to_string();
        }
        if src.awg_max_handshake_attempts.is_empty()
            && let Some(v) = b.opt_any(&["awg_max_handshake_attempts", "max_handshake_attempts"])
        {
            src.awg_max_handshake_attempts = v.to_string();
        }
    }
    if matches!(st, "warp" | "masque") {
        if src.warp_private_key.is_empty()
            && let Some(v) = b.opt_any(&["warp_private_key", "awg_private_key"])
        {
            src.warp_private_key = v.to_string();
        }
        if src.warp_server.is_empty()
            && let Some(v) = b.opt_any(&["warp_server", "warp_endpoint_host"])
        {
            src.warp_server = v.to_string();
        }
        if src.warp_server_port == 0 {
            src.warp_server_port = b.opt_u16(&["warp_server_port"]);
        }
    }
    if st == "warp" {
        if b.lists.contains_key("warp_local_address")
            || b.options.contains_key("warp_local_address")
        {
            let mut addrs = b.csv_list("warp_local_address");
            if !b.lists.contains_key("warp_local_address")
                && !b.options.contains_key("warp_ipv4")
                && !addrs.is_empty()
                && !src.warp_ipv6.trim().is_empty()
                && !addrs.iter().any(|a| a.contains(':'))
            {
                addrs.push(src.warp_ipv6.clone());
            }
            let normalized = crate::config_gen::normalize_wg_local_addresses(&addrs, "");
            src.warp_local_address = normalized.join(", ");
            src.warp_ipv4 = normalized
                .iter()
                .filter(|a| !a.contains(':'))
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            src.warp_ipv6 = normalized
                .iter()
                .filter(|a| a.contains(':'))
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            src.wg_local_address = src.warp_local_address.clone();
        } else if src.warp_ipv4.trim().is_empty()
            && src.warp_ipv6.trim().is_empty()
            && !src.wg_local_address.trim().is_empty()
        {
            let normalized = crate::config_gen::normalize_wg_local_addresses(
                std::slice::from_ref(&src.wg_local_address),
                "",
            );
            src.warp_local_address = normalized.join(", ");
            src.warp_ipv4 = normalized
                .iter()
                .filter(|a| !a.contains(':'))
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            src.warp_ipv6 = normalized
                .iter()
                .filter(|a| a.contains(':'))
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
        } else if !src.warp_ipv4.trim().is_empty() || !src.warp_ipv6.trim().is_empty() {
            let normalized = crate::config_gen::normalize_wg_local_addresses(
                &[src.warp_ipv4.clone(), src.warp_ipv6.clone()],
                "",
            );
            if !normalized.is_empty() {
                src.warp_local_address = normalized.join(", ");
                if src.wg_local_address.trim().is_empty() {
                    src.wg_local_address = src.warp_local_address.clone();
                }
            }
        }
    }
    if (!from_section || st == "mieru")
        && src.mieru_transport.is_empty()
        && let Some(v) = b.opt_any(&["mieru_transport"])
    {
        src.mieru_transport = v.to_string();
    }
    if (!from_section || st == "naive")
        && !src.naive_udp_over_tcp
        && b.bool_any(&["naive_udp_over_tcp", "naive_uot"])
    {
        src.naive_udp_over_tcp = true;
    }
    if (!from_section || st == "masque")
        && src.masque_local_address.is_empty()
        && let Some(v) = b.opt_any(&["masque_local_address", "masque_ip"])
    {
        src.masque_local_address = v.to_string();
    }
    if !from_section || st == "openconnect" {
        if src.openconnect_protocol.is_empty()
            && let Some(v) = b.opt_any(&["openconnect_protocol", "openconnect_flavor"])
        {
            src.openconnect_protocol = v.to_string();
        }
        if src.openconnect_servercert.is_empty()
            && let Some(v) = b.opt_any(&["openconnect_servercert", "openconnect_server_cert_pin"])
        {
            src.openconnect_servercert = v.to_string();
        }
        if !src.openconnect_no_dtls
            && b.opt("openconnect_no_dtls")
                .map(parse_uci_bool)
                .unwrap_or_else(|| {
                    b.opt("openconnect_dtls")
                        .is_some_and(|v| !parse_uci_bool(v))
                })
        {
            src.openconnect_no_dtls = true;
        }
        if !src.openconnect_hip_report
            && b.opt("openconnect_hip_report").is_some_and(parse_uci_bool)
        {
            src.openconnect_hip_report = true;
        }
    }
    if !from_section || st == "openvpn" {
        if src.openvpn_proto.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_proto"])
        {
            src.openvpn_proto = v.to_string();
        }
        if src.openvpn_cipher.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_cipher"])
        {
            src.openvpn_cipher = v.to_string();
        }
        if src.openvpn_auth.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_auth"])
        {
            src.openvpn_auth = v.to_string();
        }
        if src.openvpn_mtu == 0 {
            let mtu = b.opt_u16(&["openvpn_mtu"]);
            if mtu > 0 {
                src.openvpn_mtu = mtu;
            }
        }
        if src.openvpn_ca.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_ca"])
        {
            src.openvpn_ca = v.to_string();
        }
        if src.openvpn_cert.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_cert"])
        {
            src.openvpn_cert = v.to_string();
        }
        if src.openvpn_key.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_key"])
        {
            src.openvpn_key = v.to_string();
        }
        if src.openvpn_tls_auth.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_tls_auth"])
        {
            src.openvpn_tls_auth = v.to_string();
        }
        if src.openvpn_tls_crypt.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_tls_crypt"])
        {
            src.openvpn_tls_crypt = v.to_string();
        }
        if src.openvpn_key_direction.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_key_direction"])
        {
            src.openvpn_key_direction = v.to_string();
        }
        if src.openvpn_config.is_empty()
            && let Some(v) = b.opt_any(&["openvpn_config"])
        {
            src.openvpn_config = v.to_string();
        }
    }
    if (!from_section || st == "openvpn" || st == "openconnect") && src.vpn_dns_domains.is_empty() {
        let doms = b.clean_tokens(&["vpn_dns_domains", "dns_domains"]);
        if !doms.is_empty() {
            src.vpn_dns_domains = doms;
        }
    }
    if (!from_section || st == "openvpn" || st == "openconnect")
        && !src.vpn_disable_default_resolvers
        && b.opt("vpn_accept_default_resolvers")
            .is_some_and(|v| !parse_uci_bool(v))
    {
        src.vpn_disable_default_resolvers = true;
    }
    if !from_section || st == "tewfai" {
        if src.tewfai_transport.is_empty() {
            let list = b.list("tewfai_transport");
            if !list.is_empty() {
                src.tewfai_transport = list.join(",");
            }
        }
        if src.tewfai_inner_cipher.is_empty()
            && let Some(v) = b.opt_any(&["tewfai_inner_cipher"])
        {
            src.tewfai_inner_cipher = v.to_string();
        }
        if src.tewfai_morph_profile.is_empty()
            && let Some(v) = b.opt_any(&["tewfai_morph_profile"])
        {
            src.tewfai_morph_profile = v.to_string();
        }
        if !src.tewfai_desync_enabled && b.opt("tewfai_desync_enabled").is_some_and(parse_uci_bool)
        {
            src.tewfai_desync_enabled = true;
        }
    }
}

pub(super) fn parse_uci_bool(v: &str) -> bool {
    let t = v.trim();
    t == "1" || t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("yes")
}

impl LegacyUciBlock {
    pub(super) fn opt(&self, key: &str) -> Option<&str> {
        self.options.get(key).map(String::as_str).or_else(|| {
            self.lists
                .get(key)
                .and_then(|v| v.first())
                .map(String::as_str)
        })
    }
    pub(super) fn opt_any(&self, keys: &[&str]) -> Option<&str> {
        keys.iter()
            .find_map(|k| self.opt(k).map(str::trim).filter(|v| !v.is_empty()))
    }
    pub(super) fn csv_any(&self, keys: &[&str]) -> Option<String> {
        for &k in keys {
            let items = self.csv_list(k);
            if !items.is_empty() {
                return Some(items.join(", "));
            }
        }
        None
    }
    pub(super) fn bool_any(&self, keys: &[&str]) -> bool {
        keys.iter().any(|k| self.opt(k).is_some_and(parse_uci_bool))
    }
    pub(super) fn opt_u16(&self, keys: &[&str]) -> u16 {
        keys.iter()
            .find_map(|k| self.opt(k).and_then(|v| v.trim().parse::<u16>().ok()))
            .unwrap_or(0)
    }
    pub(super) fn opt_nonzero_u16(&self, keys: &[&str]) -> u16 {
        keys.iter()
            .find_map(|k| {
                self.opt(k)
                    .and_then(|v| v.trim().parse::<u16>().ok())
                    .filter(|&n| n > 0)
            })
            .unwrap_or(0)
    }
    pub(super) fn csv_list_any(&self, keys: &[&str]) -> Vec<String> {
        keys.iter()
            .map(|k| self.csv_list(k))
            .find(|v| !v.is_empty())
            .unwrap_or_default()
    }
    pub(super) fn opt_str(&self, key: &str) -> String {
        self.opt(key).unwrap_or("").to_string()
    }
    pub(super) fn excluded_domain_tokens(&self) -> Vec<String> {
        let is_truthy = |s: &str| {
            matches!(
                s.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        };
        let text_mode = self
            .opt("excluded_domains_text_mode")
            .or_else(|| self.opt("conditions_text_mode"))
            .is_some_and(is_truthy);
        let text_vals = self.clean_tokens(&["excluded_domains_text", "exclude_domains_text"]);
        if text_mode && !text_vals.is_empty() {
            return text_vals;
        }
        let list_vals = self.clean_tokens(&["exclude_domains", "excluded_domains"]);
        if !list_vals.is_empty() {
            list_vals
        } else {
            text_vals
        }
    }
    pub(super) fn community_subnets_and_lists(&self) -> (bool, Vec<String>) {
        let mut enabled = true;
        let mut extra_lists = Vec::new();
        for tok in self.clean_tokens(&["community_subnets"]) {
            let lc = tok.to_ascii_lowercase();
            if matches!(
                lc.as_str(),
                "0" | "1" | "true" | "false" | "yes" | "no" | "on" | "off"
            ) {
                enabled = matches!(lc.as_str(), "1" | "true" | "yes" | "on");
            } else if !extra_lists.iter().any(|x| x == &tok) {
                extra_lists.push(tok);
            }
        }
        (enabled, extra_lists)
    }
    pub(super) fn desync_keep_socket_str(&self) -> String {
        let raw = self.opt_str("desync_udp_keep_socket");
        let trimmed = raw.trim();
        match trimmed.to_ascii_lowercase().as_str() {
            "" => String::new(),
            "1" | "true" | "yes" | "on" => "1".to_string(),
            "0" | "false" | "no" | "off" => "0".to_string(),
            _ => trimmed.to_string(),
        }
    }
    pub(super) fn list(&self, key: &str) -> Vec<String> {
        if let Some(l) = self.lists.get(key) {
            return l.clone();
        }
        if let Some(s) = self.options.get(key) {
            return s
                .split_whitespace()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(String::from)
                .collect();
        }
        Vec::new()
    }
    pub(super) fn merge_lists(&self, primary: &str, legacy: &str) -> Vec<String> {
        let mut out = self.list(primary);
        for item in self.list(legacy) {
            if !out.contains(&item) {
                out.push(item);
            }
        }
        out
    }
    pub(super) fn merge_raw_lists(&self, primary: &str, legacy: &str) -> Vec<String> {
        let mut out = self.raw_list(primary);
        for item in self.raw_list(legacy) {
            if !out.contains(&item) {
                out.push(item);
            }
        }
        out
    }
    pub(super) fn raw_list(&self, key: &str) -> Vec<String> {
        if let Some(l) = self.lists.get(key) {
            return l.clone();
        }
        if let Some(s) = self.options.get(key) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return vec![trimmed.to_string()];
            }
        }
        Vec::new()
    }
    pub(super) fn csv_list(&self, key: &str) -> Vec<String> {
        let mut out = Vec::new();
        let sources: Vec<String> = if let Some(l) = self.lists.get(key) {
            l.clone()
        } else if let Some(s) = self.options.get(key) {
            vec![s.clone()]
        } else {
            return out;
        };
        for raw in sources {
            for part in raw.split([',', ' ', '\t', '\r', '\n']) {
                let item = part.trim();
                if !item.is_empty() && !out.iter().any(|existing: &String| existing == item) {
                    out.push(item.to_string());
                }
            }
        }
        out
    }
    pub(super) fn clean_tokens(&self, keys: &[&str]) -> Vec<String> {
        let mut out = Vec::new();
        for &key in keys {
            for raw in self
                .lists
                .get(key)
                .into_iter()
                .flatten()
                .chain(self.options.get(key))
            {
                push_clean_tokens_from_str(raw, &mut out);
            }
        }
        out
    }
    pub(super) fn explicit_domain_tokens(&self) -> Vec<String> {
        extract_explicit_domain_tokens_with(|key| self.clean_tokens(&[key]))
    }
    pub(super) fn explicit_subnet_tokens(&self) -> Vec<String> {
        if self.lists.contains_key("ip_cidr")
            || self.options.contains_key("ip_cidr")
            || self.lists.contains_key("ip_cidr_text")
            || self.options.contains_key("ip_cidr_text")
        {
            self.clean_tokens(&["ip_cidr", "ip_cidr_text"])
        } else {
            self.clean_tokens(&["user_subnets", "ip_cidrs", "subnets"])
        }
    }
    pub(super) fn raw_text_with_comments(
        &self,
        keys: &[&str],
        expected_tokens: &[String],
    ) -> Option<String> {
        if expected_tokens.is_empty() {
            return None;
        }
        for &key in keys {
            let candidate = if let Some(arr) = self.lists.get(key)
                && !arr.is_empty()
            {
                Some(arr.join("\n"))
            } else {
                self.options.get(key).cloned()
            };
            if let Some(raw) = candidate
                && raw_lines_have_comments(&raw)
            {
                let mut parsed = Vec::new();
                push_clean_tokens_from_str(&raw, &mut parsed);
                if parsed == expected_tokens {
                    return Some(raw);
                }
            }
        }
        None
    }
}

/// Parse legacy UCI configuration text into a JSON sections map (`Map<String, Value>`)
/// preserving multiline option values (`domain`, `ip_cidr`, `nfqws2_opt`, etc.).
pub fn parse_uci_text_to_json_sections(raw: &str) -> serde_json::Map<String, Value> {
    let blocks = parse_legacy_uci_blocks(raw);
    let mut out = serde_json::Map::new();
    for (idx, b) in blocks.into_iter().enumerate() {
        let anonymous = b.name == b.kind;
        let sname = if anonymous && out.contains_key(&b.name) {
            format!("cfg{:02x}{}", idx + 1, b.kind)
        } else {
            b.name.clone()
        };
        let mut sec_obj = serde_json::Map::new();
        sec_obj.insert(".anonymous".to_string(), json!(anonymous));
        sec_obj.insert(".type".to_string(), json!(b.kind));
        sec_obj.insert(".name".to_string(), json!(sname.clone()));
        sec_obj.insert(".index".to_string(), json!(idx));
        for (k, v) in b.options {
            sec_obj.insert(k, Value::String(v));
        }
        for (k, arr) in b.lists {
            sec_obj.insert(
                k,
                Value::Array(arr.into_iter().map(Value::String).collect()),
            );
        }
        out.insert(sname, Value::Object(sec_obj));
    }
    out
}

pub(super) fn parse_uci_single_quoted(after_open: &str) -> Option<String> {
    let mut acc = String::new();
    let mut rest = after_open;
    loop {
        let pos = rest.find('\'')?;
        acc.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        if let Some(escaped_tail) = after.strip_prefix("\\''") {
            acc.push('\'');
            rest = escaped_tail;
            continue;
        }
        let trailing = after.trim();
        if trailing.is_empty() || trailing.starts_with('#') {
            return Some(acc);
        }
        // Embedded unescaped single quote followed by literal text: keep going until closing quote.
        acc.push('\'');
        rest = after;
    }
}

pub(super) fn strip_unquoted_uci_comment(raw: &str) -> &str {
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            return raw[..i].trim_end();
        }
        i += 1;
    }
    raw.trim_end()
}

pub(super) fn parse_legacy_uci_blocks(raw: &str) -> Vec<LegacyUciBlock> {
    let mut blocks: Vec<LegacyUciBlock> = Vec::new();
    let mut current: Option<LegacyUciBlock> = None;
    let mut multiline_key: Option<(bool, String, String)> = None;

    for raw_line in raw.lines() {
        let line = raw_line.trim_end_matches('\r');
        if let Some((is_list, ref key, ref mut acc)) = multiline_key {
            if let Some(closing) = parse_uci_single_quoted(line) {
                acc.push('\n');
                acc.push_str(&closing);
                let val = acc.clone();
                let k = key.clone();
                multiline_key = None;
                if let Some(ref mut cur) = current {
                    if is_list {
                        cur.lists.entry(k).or_default().push(val);
                    } else {
                        cur.options.insert(k, val);
                    }
                }
            } else {
                acc.push('\n');
                acc.push_str(line);
            }
            continue;
        }

        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("config ") {
            if let Some(prev) = current.take() {
                blocks.push(prev);
            }
            let mut parts = rest.split_whitespace();
            let kind = parts.next().unwrap_or("").trim().to_string();
            let name = parts
                .next()
                .unwrap_or(&kind)
                .trim_matches(['\'', '"'])
                .to_string();
            current = Some(LegacyUciBlock {
                kind,
                name,
                options: HashMap::new(),
                lists: HashMap::new(),
            });
            continue;
        }

        let (is_list, rest) = if let Some(r) = trimmed.strip_prefix("option ") {
            (false, r)
        } else if let Some(r) = trimmed.strip_prefix("list ") {
            (true, r)
        } else {
            continue;
        };

        let mut parts = rest.splitn(2, char::is_whitespace);
        let key = parts.next().unwrap_or("").trim().to_string();
        let raw_val = parts.next().unwrap_or("").trim();

        if let Some(after_open) = raw_val.strip_prefix('\'') {
            if let Some(val) = parse_uci_single_quoted(after_open) {
                if let Some(ref mut cur) = current {
                    if is_list {
                        cur.lists.entry(key).or_default().push(val);
                    } else {
                        cur.options.insert(key, val);
                    }
                }
            } else {
                multiline_key = Some((is_list, key, after_open.to_string()));
            }
        } else {
            let stripped = strip_unquoted_uci_comment(raw_val);
            let val = stripped.trim_matches('"').to_string();
            if let Some(ref mut cur) = current {
                if is_list {
                    cur.lists.entry(key).or_default().push(val);
                } else {
                    cur.options.insert(key, val);
                }
            }
        }
    }
    if let Some(prev) = current.take() {
        blocks.push(prev);
    }
    blocks
}

pub(super) fn parse_duration_secs(s: &str) -> u32 {
    let t = s.trim();
    if let Some(m) = t.strip_suffix('m').and_then(|v| v.parse::<u32>().ok()) {
        return m * 60;
    }
    if let Some(h) = t.strip_suffix('h').and_then(|v| v.parse::<u32>().ok()) {
        return h * 3600;
    }
    if let Some(sec) = t.strip_suffix('s').and_then(|v| v.parse::<u32>().ok()) {
        return sec;
    }
    t.parse::<u32>().unwrap_or(180)
}

pub(super) fn normalize_sub_cache_url(raw: &str) -> &str {
    raw.trim().trim_end_matches('/')
}

pub(super) fn cache_stem_matches_source(
    cache_dir: &Path,
    stem: &str,
    src: &OutboundSource,
    norm_urls: &[&str],
) -> bool {
    let url_path = cache_dir.join(format!("{stem}.url"));
    if let Ok(raw_url) = std::fs::read_to_string(&url_path) {
        let u = normalize_sub_cache_url(&raw_url);
        if !u.is_empty() {
            return norm_urls.contains(&u);
        }
    }
    stem == src.id
        || (!src.name.is_empty() && stem == src.name)
        || stem.starts_with(&format!("{}-", src.id))
        || (!src.name.is_empty() && stem.starts_with(&format!("{}-", src.name)))
}

pub fn load_cached_subscription_nodes_from(src: &mut OutboundSource, cache_dir: &Path) {
    if src.source_type != "subscription" {
        return;
    }
    let Ok(rd) = std::fs::read_dir(cache_dir) else {
        return;
    };
    let mut paths: Vec<std::path::PathBuf> = rd.flatten().map(|e| e.path()).collect();
    paths.sort();

    let norm_urls: Vec<&str> = src
        .subscription_urls
        .iter()
        .map(|u| normalize_sub_cache_url(u))
        .filter(|u| !u.is_empty())
        .collect();
    let mut seen_tags: std::collections::HashSet<String> =
        src.cached_nodes.iter().map(|n| n.tag.clone()).collect();

    for path in paths {
        let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if let Some(stem) = fname.strip_suffix(".metadata.json") {
            if cache_stem_matches_source(cache_dir, stem, src, &norm_urls)
                && let Ok(raw) = std::fs::read_to_string(&path)
                && let Ok(v) = serde_json::from_str::<Value>(&raw)
            {
                if let Some(t) = v.get("title").and_then(Value::as_str) {
                    src.sub_title = decode_sub_header_value(t);
                }
                if let Some(u) = v.get("supportUrl").and_then(Value::as_str) {
                    src.sub_support_url = u.to_string();
                }
                if let Some(u) = v.get("webPageUrl").and_then(Value::as_str) {
                    src.sub_web_page_url = u.to_string();
                }
                if let Some(a) = v.get("announce").and_then(Value::as_str) {
                    src.sub_announce = decode_sub_header_value(a);
                }
            }
            continue;
        }
        if fname.ends_with(".meta.json") {
            continue;
        }
        let Some(stem) = fname.strip_suffix(".json") else {
            continue;
        };
        if !cache_stem_matches_source(cache_dir, stem, src, &norm_urls) {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let Some(arr) = v.get("outbounds").and_then(Value::as_array) else {
            continue;
        };
        let mut urltest_labels: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        for item in arr {
            let is_ut = item
                .get("type")
                .and_then(Value::as_str)
                .is_some_and(|t| t.eq_ignore_ascii_case("urltest"));
            if !is_ut {
                continue;
            }
            let lbl = item
                .get("remark")
                .or_else(|| item.get("tag"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if let Some(members) = item.get("outbounds").and_then(Value::as_array) {
                for m in members.iter().filter_map(Value::as_str) {
                    urltest_labels.insert(m.to_string(), lbl.to_string());
                }
            }
        }
        for item in arr {
            let tag = item
                .get("tag")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let proto = item
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("vless")
                .to_string();
            let is_urltest = proto.eq_ignore_ascii_case("urltest");
            let has_outbounds = item
                .get("outbounds")
                .and_then(Value::as_array)
                .is_some_and(|members| !members.is_empty());
            let server = item
                .get("server")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut server_port =
                item.get("server_port").and_then(Value::as_u64).unwrap_or(0) as u16;
            if server_port == 0 && !is_urltest {
                server_port = item
                    .get("server_ports")
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.first())
                    .and_then(Value::as_str)
                    .and_then(|s| s.split(['-', ':']).next())
                    .and_then(|p| p.trim().parse::<u16>().ok())
                    .unwrap_or(443);
            }
            if tag.is_empty()
                || (server.is_empty() && !(is_urltest && has_outbounds))
                || !seen_tags.insert(tag.clone())
            {
                continue;
            }
            let remark = item
                .get("remark")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let group_lbl = urltest_labels.get(&tag).map(String::as_str).unwrap_or("");
            let is_hidden = item
                .get("__tachyon_hidden")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                || !group_lbl.is_empty();
            let share_link = item.get("share_link").and_then(Value::as_str).unwrap_or("");
            let raw_uri = if !share_link.is_empty() {
                share_link.to_string()
            } else if is_urltest {
                if remark.is_empty() {
                    format!("json:urltest|{tag}")
                } else {
                    format!("json:urltest|{remark}")
                }
            } else if is_hidden {
                format!("json:hidden|{group_lbl}")
            } else {
                String::new()
            };
            let mut outbound_json = item.clone();
            if let Some(obj) = outbound_json.as_object_mut() {
                obj.remove("share_link");
            }
            let mut country =
                crate::geo::detect_country_code(if remark.is_empty() { &tag } else { remark });
            if country.is_empty() && !group_lbl.is_empty() {
                country = crate::geo::detect_country_code(group_lbl);
            }
            src.cached_nodes.push(ParsedProxyNode {
                tag,
                protocol: if is_urltest {
                    "urltest".to_string()
                } else {
                    proto
                },
                server,
                server_port,
                country,
                raw_uri,
                outbound_json,
            });
        }
    }
}
