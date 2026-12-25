use super::*;

pub(crate) fn normalize_awg_tag_chain(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "0" {
        return None;
    }
    if trimmed.starts_with('<') {
        return Some(trimmed.to_string());
    }
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if !hex.is_empty() && hex.len().is_multiple_of(2) && hex.chars().all(|c| c.is_ascii_hexdigit())
    {
        return Some(format!("<b 0x{}>", hex.to_ascii_lowercase()));
    }
    Some(trimmed.to_string())
}

pub(crate) fn parse_awg_h_value(raw: &str) -> Option<Value> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(v) = t.parse::<i64>() {
        if (0..=i64::from(u32::MAX)).contains(&v) {
            return Some(json!(v));
        }
        if (i64::from(i32::MIN)..0).contains(&v) {
            let as_u32 = (v as i32) as u32;
            return Some(json!(as_u32));
        }
        return None;
    }
    if let Some((left, right)) = t.split_once('-')
        && !left.trim().is_empty()
        && let (Ok(lo), Ok(hi)) = (left.trim().parse::<i64>(), right.trim().parse::<i64>())
        && lo <= hi
    {
        let map_u32 = |v: i64| -> Option<u32> {
            if (0..=i64::from(u32::MAX)).contains(&v) {
                Some(v as u32)
            } else if (i64::from(i32::MIN)..0).contains(&v) {
                Some((v as i32) as u32)
            } else {
                None
            }
        };
        if let (Some(u_lo), Some(u_hi)) = (map_u32(lo), map_u32(hi))
            && u_lo <= u_hi
        {
            if u_lo == u_hi {
                return Some(json!(u_lo));
            }
            return Some(json!(format!("{u_lo}-{u_hi}")));
        }
    }
    None
}

pub(super) fn is_valid_non_zero_awg_hpk(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let no_pad = trimmed.trim_end_matches('=');
    if let Ok(decoded) = B64_STD.decode(trimmed).or_else(|_| B64_URL.decode(no_pad)) {
        return decoded.iter().any(|&b| b != 0);
    }
    trimmed.bytes().any(|b| b != b'A' && b != b'=')
}

pub(super) fn normalize_awg_jmin_jmax(jmin: u16, jmax: u16) -> (u16, u16) {
    if jmin > 0 && jmax == 0 {
        (jmin, jmin)
    } else if jmin > jmax {
        (jmax, jmin)
    } else {
        (jmin, jmax)
    }
}

pub(super) fn parse_awg_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

pub(super) fn parse_awg_int_or_range(raw: &str) -> Option<Value> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(v) = t.parse::<u32>() {
        return Some(json!(v));
    }
    if let Some((left, right)) = t.split_once('-')
        && !left.trim().is_empty()
        && let (Ok(lo), Ok(hi)) = (left.trim().parse::<u32>(), right.trim().parse::<u32>())
        && lo <= hi
    {
        if lo == hi {
            return Some(json!(lo));
        }
        return Some(json!(format!("{lo}-{hi}")));
    }
    None
}

pub(super) fn normalize_single_wg_cidr(token: &str) -> Option<String> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((ip_part, prefix_part)) = trimmed.split_once('/') {
        let ip = ip_part.trim().parse::<std::net::IpAddr>().ok()?;
        let prefix = prefix_part.trim().parse::<u8>().ok()?;
        let max_prefix = if ip.is_ipv4() { 32 } else { 128 };
        if prefix > max_prefix {
            return None;
        }
        return Some(format!("{ip}/{prefix}"));
    }
    let ip = trimmed.parse::<std::net::IpAddr>().ok()?;
    let prefix = if ip.is_ipv4() { 32 } else { 128 };
    Some(format!("{ip}/{prefix}"))
}

pub(super) fn wg_cidr_is_ipv4(cidr: &str) -> Option<bool> {
    let ip_str = cidr.split_once('/').map_or(cidr, |(ip, _)| ip).trim();
    ip_str
        .parse::<std::net::IpAddr>()
        .ok()
        .map(|ip| ip.is_ipv4())
}

/// Split, validate, deduplicate, and order WireGuard/AmneziaWG/WARP local tunnel CIDRs.
///
/// Ensures `endpoints[].address[0..2]` holds mixed IP families (`[v4, v6, ...]` or `[v6, v4, ...]`)
/// whenever both families are present in a 3+ entry list (working around a `tachyon-core`
/// runtime drop when `[0]` and `[1]` share an IP family).
pub(crate) fn normalize_wg_local_addresses(raw: &[String], fallback: &str) -> Vec<String> {
    let mut out = Vec::new();
    for entry in raw {
        for part in entry.split([',', ' ', '\t', '\r', '\n']) {
            if let Some(norm) = normalize_single_wg_cidr(part)
                && !out.iter().any(|existing: &String| existing == &norm)
            {
                out.push(norm);
            }
        }
    }
    if out.is_empty() && !fallback.trim().is_empty() {
        if let Some(norm) = normalize_single_wg_cidr(fallback) {
            out.push(norm);
        } else {
            out.push(fallback.trim().to_string());
        }
    }
    if out.len() >= 3
        && let (Some(f0), Some(f1)) = (wg_cidr_is_ipv4(&out[0]), wg_cidr_is_ipv4(&out[1]))
        && f0 == f1
        && let Some(opp_idx) = (2..out.len()).find(|&idx| wg_cidr_is_ipv4(&out[idx]) == Some(!f0))
    {
        let opp = out.remove(opp_idx);
        out.insert(1, opp);
    }
    out
}

/// Parse WireGuard/WARP `reserved` (3 bytes in decimal CSV/space/bracket or 3-byte Base64).
pub(crate) fn parse_wg_reserved(raw: &str) -> Option<[u8; 3]> {
    let trimmed = raw
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains(',') || trimmed.contains(' ') {
        let mut bytes = Vec::with_capacity(3);
        for part in trimmed.split([',', ' ']).filter(|p| !p.trim().is_empty()) {
            bytes.push(part.trim().parse::<u8>().ok()?);
        }
        return bytes.try_into().ok();
    }
    let decoded = decode_b64_flex(trimmed)?;
    decoded.try_into().ok()
}

/// Reserved bytes only work when header protection is disabled and H1 stays default/1.
pub(crate) fn wg_h1_allows_reserved(h1: Option<&Value>) -> bool {
    match h1 {
        None => true,
        Some(Value::Number(n)) => matches!(n.as_u64(), Some(0 | 1)),
        Some(Value::String(s)) => matches!(s.trim(), "" | "0" | "1"),
        _ => false,
    }
}

#[derive(Default)]
pub(super) struct WgPeerDraft {
    pub_key: String,
    psk: String,
    endpoint: String,
    keepalive: Option<Value>,
}

#[derive(Default)]
pub(super) struct PhobosConfMeta {
    target: Option<String>,
    key: Option<String>,
    masking: Option<String>,
    max_dummy: Option<u64>,
    obfuscate_bytes: Option<u64>,
    media_pt: Option<u64>,
    media_ssrc: Option<String>,
    media_clock: Option<u64>,
    version: Option<u64>,
}

pub(super) fn is_phobos_loopback_endpoint(ep: &str) -> bool {
    let trimmed = ep.trim();
    if trimmed.is_empty() {
        return true;
    }
    let host = if let Some(rest) = trimmed.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else if let Some((h, _)) = trimmed.rsplit_once(':') {
        h
    } else {
        trimmed
    };
    let h = host.trim();
    h.eq_ignore_ascii_case("localhost") || h == "127.0.0.1" || h == "::1" || h == "0.0.0.0"
}

pub(super) fn parse_phobos_opt_u64(val: &str) -> Option<u64> {
    let t = val.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("none") {
        None
    } else {
        t.parse::<u64>().ok()
    }
}

pub(crate) fn parse_amnezia_conf_outbounds_with_prefix(
    base_prefix: &str,
    conf: &str,
) -> Vec<(String, Value)> {
    let mut priv_key = String::new();
    let mut raw_addresses: Vec<String> = Vec::new();
    let mut mtu: u16 = 0;
    let mut reserved: Option<[u8; 3]> = None;
    let mut iface_keepalive: Option<Value> = None;
    let mut jc: Option<i64> = None;
    let mut jmin: Option<i64> = None;
    let mut jmax: Option<i64> = None;
    let mut s1: Option<i64> = None;
    let mut s2: Option<i64> = None;
    let mut s3: Option<i64> = None;
    let mut s4: Option<i64> = None;
    let mut h1: Option<Value> = None;
    let mut h2: Option<Value> = None;
    let mut h3: Option<Value> = None;
    let mut h4: Option<Value> = None;
    let mut i_params: [Option<String>; 5] = Default::default();
    let mut j_params: [Option<String>; 3] = Default::default();
    let mut itime: Option<u64> = None;
    let mut header_protection_key: Option<String> = None;
    let mut content_padding_addition: Option<String> = None;
    let mut random_trailers: Option<bool> = None;
    let mut disable_cookies: Option<bool> = None;
    let mut rekey_after_time: Option<Value> = None;
    let mut rekey_timeout: Option<Value> = None;
    let mut reject_after_time: Option<Value> = None;
    let mut keepalive_timeout: Option<Value> = None;
    let mut max_handshake_attempts: Option<Value> = None;
    let mut phobos = PhobosConfMeta::default();
    let mut has_instance_or_client = false;
    let mut has_socks5_section = false;
    let mut has_wg_section = false;

    let mut peers: Vec<WgPeerDraft> = Vec::new();
    let mut section = "";

    for raw_line in conf.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let sec_name = trimmed[1..trimmed.len() - 1].trim().to_ascii_lowercase();
            section = match sec_name.as_str() {
                "interface" => {
                    has_wg_section = true;
                    "interface"
                }
                "peer" => {
                    has_wg_section = true;
                    peers.push(WgPeerDraft::default());
                    "peer"
                }
                "instance" | "client" => {
                    has_instance_or_client = true;
                    "instance"
                }
                "socks5" => {
                    has_socks5_section = true;
                    "socks5"
                }
                _ => "other",
            };
            continue;
        }
        let Some((k_raw, v_raw)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k_raw.trim().to_ascii_lowercase();
        let preserve_semi = matches!(
            key.as_str(),
            "i1" | "i2" | "i3" | "i4" | "i5" | "j1" | "j2" | "j3"
        );
        let val = strip_ini_comment(v_raw, preserve_semi).trim();
        if val.is_empty() || val.starts_with('$') {
            continue;
        }
        if matches!(section, "instance" | "socks5" | "")
            && key == "mode"
            && val.eq_ignore_ascii_case("socks5")
        {
            return Vec::new();
        }
        match section {
            "instance" => match key.as_str() {
                "target" => {
                    if !val.eq_ignore_ascii_case("none") {
                        phobos.target = Some(val.to_string());
                    }
                }
                "key" | "obfuscator_key" => {
                    if !val.eq_ignore_ascii_case("none") {
                        phobos.key = Some(val.to_string());
                    }
                }
                "masking" | "obfuscator_masking" => {
                    phobos.masking = Some(val.to_ascii_lowercase());
                }
                "max-dummy" | "max_dummy" | "obfuscator_max_dummy" => {
                    phobos.max_dummy = parse_phobos_opt_u64(val);
                }
                "obfuscate-bytes" | "obfuscate_bytes" | "obfuscator_bytes" => {
                    phobos.obfuscate_bytes = parse_phobos_opt_u64(val);
                }
                "media-pt" | "media_pt" | "obfuscator_media_pt" => {
                    phobos.media_pt = parse_phobos_opt_u64(val);
                }
                "media-ssrc" | "media_ssrc" | "obfuscator_media_ssrc" => {
                    if !val.eq_ignore_ascii_case("none") {
                        phobos.media_ssrc = Some(val.to_string());
                    }
                }
                "media-clock" | "media_clock" | "obfuscator_media_clock" => {
                    phobos.media_clock = parse_phobos_opt_u64(val);
                }
                "version" => {
                    phobos.version = parse_phobos_opt_u64(val);
                }
                _ => {}
            },
            "socks5" | "other" => {}
            "peer" => {
                if val.eq_ignore_ascii_case("none")
                    && matches!(
                        key.as_str(),
                        "presharedkey"
                            | "preshared_key"
                            | "pre_shared_key"
                            | "psk"
                            | "persistentkeepalive"
                            | "persistent_keepalive"
                            | "persistent_keepalive_interval"
                            | "endpoint"
                    )
                {
                    continue;
                }
                if let Some(peer) = peers.last_mut() {
                    match key.as_str() {
                        "publickey" | "public_key" | "peer_public_key" => {
                            peer.pub_key = val.to_string();
                        }
                        "presharedkey" | "preshared_key" | "pre_shared_key" | "psk" => {
                            peer.psk = val.to_string();
                        }
                        "endpoint" => {
                            peer.endpoint = val.to_string();
                        }
                        "persistentkeepalive"
                        | "persistent_keepalive"
                        | "persistent_keepalive_interval" => {
                            peer.keepalive =
                                parse_awg_int_or_range(val).filter(|v| v.as_u64() != Some(0));
                        }
                        "reserved" => {
                            reserved = parse_wg_reserved(val);
                        }
                        _ => {}
                    }
                }
            }
            _ => {
                if val.eq_ignore_ascii_case("none")
                    && matches!(
                        key.as_str(),
                        "mtu"
                            | "dns"
                            | "presharedkey"
                            | "preshared_key"
                            | "pre_shared_key"
                            | "psk"
                            | "persistentkeepalive"
                            | "persistent_keepalive"
                            | "persistent_keepalive_interval"
                            | "reserved"
                            | "listenport"
                            | "listen_port"
                            | "table"
                            | "address"
                    )
                {
                    continue;
                }
                match key.as_str() {
                    "privatekey" | "private_key" | "client_priv_key" => {
                        priv_key = val.to_string();
                    }
                    "publickey" | "public_key" | "peer_public_key" => {
                        if peers.is_empty() {
                            peers.push(WgPeerDraft::default());
                        }
                        if let Some(p) = peers.last_mut()
                            && p.pub_key.is_empty()
                        {
                            p.pub_key = val.to_string();
                        }
                    }
                    "presharedkey" | "preshared_key" | "pre_shared_key" | "psk" => {
                        if peers.is_empty() {
                            peers.push(WgPeerDraft::default());
                        }
                        if let Some(p) = peers.last_mut()
                            && p.psk.is_empty()
                        {
                            p.psk = val.to_string();
                        }
                    }
                    "endpoint" => {
                        if peers.is_empty() {
                            peers.push(WgPeerDraft::default());
                        }
                        if let Some(p) = peers.last_mut()
                            && p.endpoint.is_empty()
                        {
                            p.endpoint = val.to_string();
                        }
                    }
                    "persistentkeepalive"
                    | "persistent_keepalive"
                    | "persistent_keepalive_interval" => {
                        iface_keepalive =
                            parse_awg_int_or_range(val).filter(|v| v.as_u64() != Some(0));
                    }
                    "address" | "local_address" | "ip" | "client_ip" => {
                        raw_addresses.push(val.to_string());
                    }
                    "mtu" => mtu = val.parse().unwrap_or(0),
                    "jc" => jc = val.parse().ok(),
                    "jmin" => jmin = val.parse().ok(),
                    "jmax" => jmax = val.parse().ok(),
                    "s1" => s1 = val.parse().ok(),
                    "s2" => s2 = val.parse().ok(),
                    "s3" => s3 = val.parse().ok(),
                    "s4" => s4 = val.parse().ok(),
                    "h1" => h1 = parse_awg_h_value(val),
                    "h2" => h2 = parse_awg_h_value(val),
                    "h3" => h3 = parse_awg_h_value(val),
                    "h4" => h4 = parse_awg_h_value(val),
                    "i1" => i_params[0] = Some(val.to_string()),
                    "i2" => i_params[1] = Some(val.to_string()),
                    "i3" => i_params[2] = Some(val.to_string()),
                    "i4" => i_params[3] = Some(val.to_string()),
                    "i5" => i_params[4] = Some(val.to_string()),
                    "j1" => j_params[0] = Some(val.to_string()),
                    "j2" => j_params[1] = Some(val.to_string()),
                    "j3" => j_params[2] = Some(val.to_string()),
                    "itime" => itime = val.parse().ok(),
                    "contentpaddingaddition" | "content_padding_addition" => {
                        content_padding_addition = Some(val.to_string());
                    }
                    "randomtrailers" | "random_trailers" => {
                        random_trailers = parse_awg_bool(val);
                    }
                    "disablecookies" | "disable_cookies" => {
                        disable_cookies = parse_awg_bool(val);
                    }
                    "rekeyaftertime" | "rekey_after_time" => {
                        rekey_after_time = parse_awg_int_or_range(val);
                    }
                    "rekeytimeout" | "rekey_timeout" => {
                        rekey_timeout = parse_awg_int_or_range(val);
                    }
                    "rejectaftertime" | "reject_after_time" => {
                        reject_after_time = parse_awg_int_or_range(val);
                    }
                    "keepalivetimeout" | "keepalive_timeout" => {
                        keepalive_timeout = parse_awg_int_or_range(val);
                    }
                    "maxhandshakeattempts" | "max_handshake_attempts" => {
                        max_handshake_attempts = parse_awg_int_or_range(val);
                    }
                    "reserved" => {
                        reserved = parse_wg_reserved(val);
                    }
                    "headerprotectionkey" | "header_protection_key" => {
                        if decode_b64_flex(val).is_some_and(|b| b.len() == 32) {
                            if is_valid_non_zero_awg_hpk(val) {
                                header_protection_key = Some(val.to_string());
                            }
                        } else {
                            return Vec::new();
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    if (has_socks5_section && !has_wg_section) || priv_key.is_empty() {
        return Vec::new();
    }
    let addresses = normalize_wg_local_addresses(&raw_addresses, "10.8.0.2/32");
    if header_protection_key.is_some() {
        for slot in [&mut s1, &mut s2, &mut s3, &mut s4] {
            if slot.is_none_or(|v| v < 12) {
                *slot = Some(20);
            }
        }
    }

    let mut obf_map = Map::new();
    if has_instance_or_client {
        if let Some(ref k) = phobos.key {
            obf_map.insert("key".into(), json!(k));
        }
        if let Some(ref m) = phobos.masking {
            obf_map.insert("masking".into(), json!(m));
        }
        if let Some(v) = phobos.max_dummy {
            obf_map.insert("max_dummy".into(), json!(v));
        }
        if let Some(v) = phobos.obfuscate_bytes {
            obf_map.insert("obfuscate_bytes".into(), json!(v));
        }
        if let Some(v) = phobos.media_pt {
            obf_map.insert("media_pt".into(), json!(v));
        }
        if let Some(ref v) = phobos.media_ssrc {
            obf_map.insert("media_ssrc".into(), json!(v));
        }
        if let Some(v) = phobos.media_clock {
            obf_map.insert("media_clock".into(), json!(v));
        }
        if let Some(v) = phobos.version {
            obf_map.insert("version".into(), json!(v));
        }
    }

    let valid_peers: Vec<(String, String, u16, String, Option<Value>)> = peers
        .into_iter()
        .filter_map(|p| {
            let eff_endpoint = if (p.endpoint.is_empty()
                || is_phobos_loopback_endpoint(&p.endpoint))
                && phobos.target.is_some()
            {
                phobos.target.as_deref().unwrap_or("")
            } else {
                p.endpoint.as_str()
            };
            if p.pub_key.is_empty() || eff_endpoint.is_empty() {
                return None;
            }
            let (host, port) = split_host_port(eff_endpoint, 51820)?;
            let ka = p.keepalive.or_else(|| iface_keepalive.clone());
            Some((host, p.pub_key, port, p.psk, ka))
        })
        .collect();
    if valid_peers.is_empty() {
        return Vec::new();
    }

    let has_awg = jc.is_some_and(|v| v > 0)
        || jmin.is_some_and(|v| v > 0)
        || jmax.is_some_and(|v| v > 0)
        || s1.is_some_and(|v| v > 0)
        || s2.is_some_and(|v| v > 0)
        || s3.is_some_and(|v| v > 0)
        || s4.is_some_and(|v| v > 0)
        || h1.is_some()
        || h2.is_some()
        || h3.is_some()
        || h4.is_some()
        || i_params.iter().any(Option::is_some)
        || j_params.iter().any(Option::is_some)
        || itime.is_some_and(|v| v > 0)
        || header_protection_key.is_some()
        || content_padding_addition.is_some()
        || random_trailers.is_some()
        || disable_cookies.is_some()
        || rekey_after_time.is_some()
        || rekey_timeout.is_some()
        || reject_after_time.is_some()
        || keepalive_timeout.is_some()
        || max_handshake_attempts.is_some();

    const CLOUDFLARE_WARP_PUBKEY: &str = "bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo=";
    let multi_peer = valid_peers.len() > 1;
    let mut out = Vec::with_capacity(valid_peers.len());
    for (pidx, (host, pub_key, port, psk, keepalive)) in valid_peers.into_iter().enumerate() {
        let is_awg31_or_warp = has_awg
            && (content_padding_addition.is_some()
                || random_trailers == Some(true)
                || pub_key == CLOUDFLARE_WARP_PUBKEY);
        let tag = if multi_peer {
            format!("{base_prefix} ({})", pidx + 1)
        } else {
            base_prefix.to_string()
        };
        let mut obj = Map::new();
        obj.insert("type".into(), json!("wireguard"));
        obj.insert("tag".into(), json!(tag));
        obj.insert("server".into(), json!(host));
        obj.insert("server_port".into(), json!(port));
        obj.insert("private_key".into(), json!(priv_key));
        obj.insert("peer_public_key".into(), json!(pub_key));
        obj.insert("local_address".into(), json!(addresses));
        if !psk.is_empty() {
            obj.insert("pre_shared_key".into(), json!(psk));
        }
        if mtu > 0 {
            obj.insert("mtu".into(), json!(mtu));
        } else if is_awg31_or_warp {
            obj.insert("mtu".into(), json!(1280));
        }
        if let Some(ka) = keepalive {
            obj.insert("persistent_keepalive_interval".into(), ka);
        }
        if let Some(res) = reserved
            && header_protection_key.is_none()
            && wg_h1_allows_reserved(h1.as_ref())
        {
            obj.insert("reserved".into(), json!(res));
        }
        if has_awg {
            if let Some(v) = jc {
                obj.insert("jc".into(), json!(v));
            }
            if let Some(v) = jmin {
                obj.insert("jmin".into(), json!(v));
            }
            if let Some(v) = jmax {
                obj.insert("jmax".into(), json!(v));
            }
            if let Some(v) = s1 {
                obj.insert("s1".into(), json!(v));
            } else if is_awg31_or_warp {
                obj.insert("s1".into(), json!(0));
            }
            if let Some(v) = s2 {
                obj.insert("s2".into(), json!(v));
            } else if is_awg31_or_warp {
                obj.insert("s2".into(), json!(0));
            }
            if let Some(v) = s3
                && v > 0
            {
                obj.insert("s3".into(), json!(v));
            }
            if let Some(v) = s4
                && v > 0
            {
                obj.insert("s4".into(), json!(v));
            }
            if let Some(ref v) = h1 {
                obj.insert("h1".into(), v.clone());
            } else if is_awg31_or_warp {
                obj.insert("h1".into(), json!(1));
            }
            if let Some(ref v) = h2 {
                obj.insert("h2".into(), v.clone());
            } else if is_awg31_or_warp {
                obj.insert("h2".into(), json!(2));
            }
            if let Some(ref v) = h3 {
                obj.insert("h3".into(), v.clone());
            } else if is_awg31_or_warp {
                obj.insert("h3".into(), json!(3));
            }
            if let Some(ref v) = h4 {
                obj.insert("h4".into(), v.clone());
            } else if is_awg31_or_warp {
                obj.insert("h4".into(), json!(4));
            }
            for (name, val_opt) in [
                ("i1", &i_params[0]),
                ("i2", &i_params[1]),
                ("i3", &i_params[2]),
                ("i4", &i_params[3]),
                ("i5", &i_params[4]),
                ("j1", &j_params[0]),
                ("j2", &j_params[1]),
                ("j3", &j_params[2]),
            ] {
                if let Some(val) = val_opt
                    && let Some(norm) = normalize_awg_tag_chain(val)
                {
                    obj.insert(name.into(), json!(norm));
                }
            }
            if let Some(it) = itime
                && it > 0
            {
                obj.insert("itime".into(), json!(it));
            }
            if let Some(ref hpk) = header_protection_key {
                obj.insert("header_protection_key".into(), json!(hpk));
            }
            if let Some(ref cpa) = content_padding_addition {
                obj.insert("content_padding_addition".into(), json!(cpa));
            }
            if let Some(rt) = random_trailers {
                obj.insert("random_trailers".into(), json!(rt));
            }
            if let Some(dc) = disable_cookies {
                obj.insert("disable_cookies".into(), json!(dc));
            }
            if let Some(ref rat) = rekey_after_time {
                obj.insert("rekey_after_time".into(), rat.clone());
            }
            if let Some(ref rkt) = rekey_timeout {
                obj.insert("rekey_timeout".into(), rkt.clone());
            }
            if let Some(ref rjt) = reject_after_time {
                obj.insert("reject_after_time".into(), rjt.clone());
            }
            if let Some(ref kat) = keepalive_timeout {
                obj.insert("keepalive_timeout".into(), kat.clone());
            }
            if let Some(ref mha) = max_handshake_attempts {
                obj.insert("max_handshake_attempts".into(), mha.clone());
            }
        }
        if !obf_map.is_empty() {
            obj.insert("obfuscator".into(), Value::Object(obf_map.clone()));
        }
        out.push((tag, Value::Object(obj)));
    }
    out
}

pub(super) fn parse_amnezia_conf_outbounds(
    src_id: &str,
    idx: usize,
    conf: &str,
) -> Vec<(String, Value)> {
    let base_tag = if idx == 0 {
        format!("awgconf-{src_id}")
    } else {
        format!("awgconf-{src_id}-{idx}")
    };
    parse_amnezia_conf_outbounds_with_prefix(&base_tag, conf)
}

pub(super) fn normalize_telemetry_text(value: &str) -> String {
    let bytes = value.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    for (idx, ch) in value.char_indices() {
        if ch.is_ascii_uppercase() {
            out.push(ch.to_ascii_lowercase());
        } else if ch == ',' {
            let prev_digit = idx > 0 && bytes[idx - 1].is_ascii_digit();
            let next_digit = idx + 1 < len && bytes[idx + 1].is_ascii_digit();
            out.push(if prev_digit && next_digit { '.' } else { ',' });
        } else if ('\x20'..='\x7e').contains(&ch) {
            out.push(ch);
        } else if ('\u{0410}'..='\u{042f}').contains(&ch)
            || ('\u{0430}'..='\u{044f}').contains(&ch)
            || ch == '\u{0401}'
            || ch == '\u{0451}'
        {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        } else {
            out.push(' ');
        }
    }
    out
}

pub(super) fn split_leading_telemetry_number(tok: &str) -> Option<(&str, &str)> {
    let bytes = tok.as_bytes();
    if bytes.is_empty() || !bytes[0].is_ascii_digit() {
        return None;
    }
    let mut idx = 0usize;
    let mut seen_dot = false;
    while idx < bytes.len() {
        let b = bytes[idx];
        if b.is_ascii_digit() {
            idx += 1;
        } else if b == b'.' && !seen_dot && idx + 1 < bytes.len() && bytes[idx + 1].is_ascii_digit()
        {
            seen_dot = true;
            idx += 1;
        } else {
            break;
        }
    }
    if idx == 0 || idx >= bytes.len() {
        None
    } else {
        Some((&tok[..idx], &tok[idx..]))
    }
}

pub(super) fn is_telemetry_number_or_pct_token(tok: &str) -> Option<bool> {
    let (num_part, has_pct) = if let Some(stripped) = tok.strip_suffix('%') {
        (stripped, true)
    } else {
        (tok, false)
    };
    if num_part.is_empty() {
        return None;
    }
    if let Some((left, right)) = num_part.split_once('.') {
        if left.is_empty()
            || right.is_empty()
            || !left.bytes().all(|b| b.is_ascii_digit())
            || !right.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
    } else if !num_part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(has_pct)
}

pub(super) fn is_ascii_digits(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_digit())
}

pub(super) fn matches_iso_or_eu_telemetry_date(s: &str, had_date_prefix: bool) -> bool {
    let (date_part, time_part) = match s.find(' ') {
        Some(pos) => {
            let t = s[pos + 1..].trim_start();
            if t.is_empty() {
                (s[..pos].trim_end(), None)
            } else {
                (&s[..pos], Some(t))
            }
        }
        None => (s, None),
    };
    if let Some(t) = time_part {
        let tb = t.as_bytes();
        if tb.len() != 5
            || tb[2] != b':'
            || !tb[0].is_ascii_digit()
            || !tb[1].is_ascii_digit()
            || !tb[3].is_ascii_digit()
            || !tb[4].is_ascii_digit()
            || tb[0] > b'2'
            || tb[3] > b'5'
        {
            return false;
        }
    }
    let db = date_part.as_bytes();
    if !date_part.is_ascii() {
        return false;
    }
    if db.len() == 10 && db[4] == b'-' && db[7] == b'-' {
        return &date_part[0..2] == "20"
            && is_ascii_digits(&date_part[2..4], 2)
            && is_ascii_digits(&date_part[5..7], 2)
            && (b'0'..=b'1').contains(&db[5])
            && is_ascii_digits(&date_part[8..10], 2)
            && (b'0'..=b'3').contains(&db[8]);
    }
    if db.len() == 10 && db[2] == b'.' && db[5] == b'.' && &date_part[6..8] == "20" {
        return is_ascii_digits(&date_part[0..2], 2)
            && (b'0'..=b'3').contains(&db[0])
            && is_ascii_digits(&date_part[3..5], 2)
            && (b'0'..=b'1').contains(&db[3])
            && is_ascii_digits(&date_part[8..10], 2);
    }
    if had_date_prefix && db.len() == 5 && matches!(db[2], b'.' | b'/' | b'-') {
        let p1 = &date_part[0..2];
        let p2 = &date_part[3..5];
        if is_ascii_digits(p1, 2) && is_ascii_digits(p2, 2) {
            let dd_mm = (b'0'..=b'3').contains(&db[0]) && (b'0'..=b'1').contains(&db[3]);
            let mm_dd = (b'0'..=b'1').contains(&db[0]) && (b'0'..=b'3').contains(&db[3]);
            return dd_mm || mm_dd;
        }
    }
    false
}
