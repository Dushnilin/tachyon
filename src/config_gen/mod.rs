//! Master `tachyon-core` JSON configuration compiler (`/etc/tachyon-core/config.json`),
//! universal proxy URI parser (`vless://`, `vmess://`, `ss://`, `trojan://`,
//! `hysteria2://`, `tuic://`, `wg://`, `awg://`, `fptn://`), and router inbound share-link generator.
//!
//! Strictly pure `tachyon-core` target — no legacy compatibility hacks and no
//! external desync or tunnel helper processes.

use std::collections::{HashMap, HashSet};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as B64_STD, URL_SAFE_NO_PAD as B64_URL};
use serde_json::{Map, Value, json};

#[cfg(any(feature = "parental", feature = "server-inbounds"))]
use crate::store::unix_now_secs;
use crate::store::{
    BalancerConfig, GlobalSettings, OutboundGroup, OutboundSource, ParsedProxyNode,
    RouterStoreData, RoutingSection, TrafficCondition, parse_csqtt_hashes_tokens,
    url_encode_component,
};
#[cfg(feature = "server-inbounds")]
use crate::store::{InboundClient, InboundServer};

mod amnezia_wg;
mod desync_outbounds;
mod fptn_vpn;
mod proxy_uri;
mod rulesets;
#[cfg(feature = "server-inbounds")]
mod server_inbounds;
mod share_uri;
mod subscriptions;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub use crate::geo::detect_country_code;
#[allow(unused_imports)]
use amnezia_wg::*;
#[allow(unused_imports)]
pub(crate) use amnezia_wg::{
    normalize_awg_tag_chain, normalize_wg_local_addresses,
    parse_amnezia_conf_outbounds_with_prefix, parse_awg_h_value, parse_wg_reserved,
    wg_h1_allows_reserved,
};
#[allow(unused_imports)]
pub use desync_outbounds::parse_desync_args_to_outbound;
#[allow(unused_imports)]
use desync_outbounds::*;
#[allow(unused_imports)]
pub(crate) use desync_outbounds::{
    build_all_source_outbounds, build_source_outbounds, insert_desync_udp_fake_payload,
    insert_desync_udp_keep_socket, insert_desync_udp_out_range,
};
#[allow(unused_imports)]
use fptn_vpn::*;
#[allow(unused_imports)]
pub use fptn_vpn::{
    collect_fptn_token_servers, compact_vpn_uri, count_fptn_token_servers, decode_fptn_token_json,
    decode_fptn_token_json_with_core_bin, diagnose_amnezia_vpn_uri, expand_fptn_token_outbounds,
    extract_fptn_server_ips, inflate_zlib_bounded, normalize_fptn_token_input,
};
#[allow(unused_imports)]
pub(crate) use fptn_vpn::{decode_vpn_uri_payload, extract_amnezia_vpn_nodes_inner};
#[allow(unused_imports)]
pub use proxy_uri::parse_proxy_uri;
#[allow(unused_imports)]
use proxy_uri::*;
#[allow(unused_imports)]
pub(crate) use proxy_uri::{decode_b64_flex, url_decode_percent};
#[allow(unused_imports)]
use rulesets::*;
#[allow(unused_imports)]
pub use rulesets::{
    compile_plain_ruleset_text, find_remote_plain_cached_file, find_remote_ruleset_cached_file,
    infer_ruleset_format, plain_ruleset_text_has_entries, remote_plain_ruleset_cache_path,
    remote_plain_ruleset_tmp_path, remote_ruleset_cache_path, remote_ruleset_tmp_path,
};
#[allow(unused_imports)]
pub(crate) use rulesets::{
    custom_ruleset_tag, find_local_initial_ruleset_path, parse_inline_ruleset_spec, ruleset_url_ext,
};
#[cfg(feature = "server-inbounds")]
#[allow(unused_imports)]
pub(crate) use server_inbounds::active_inbound_clients;
#[cfg(feature = "server-inbounds")]
#[allow(unused_imports)]
use server_inbounds::*;
#[cfg(feature = "server-inbounds")]
#[allow(unused_imports)]
pub use server_inbounds::{
    build_client_share_uri, build_client_subscription_payload, build_client_wg_conf,
    build_router_subscription_payload, build_server_share_uri, build_server_wg_conf,
    server_requires_tls, server_tls_cert_key_paths,
};

pub(super) use crate::store::JsonMapExt;

#[inline(never)]
pub(super) fn json_obj_typed(ty: &str, tag: &str) -> Map<String, Value> {
    let mut m = Map::new();
    m.set_str("type", ty);
    m.set_str("tag", tag);
    m
}

pub fn server_safe_cert_name(raw: &str) -> String {
    let sanitized: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() {
        "server".to_string()
    } else {
        sanitized
    }
}
#[allow(unused_imports)]
use share_uri::*;
#[allow(unused_imports)]
pub use share_uri::{
    effective_node_copy_uri, is_copyable_share_uri, serialize_mieru_outbound,
    synthesize_share_uri_from_outbound_json,
};
#[allow(unused_imports)]
pub(crate) use share_uri::{extract_host_only, extract_host_port, format_uri_host_only};
#[allow(unused_imports)]
pub use subscriptions::parse_json_subscription_payload;
#[allow(unused_imports)]
use subscriptions::*;
#[allow(unused_imports)]
pub(crate) use subscriptions::{
    is_usable_sub_node, normalize_singbox_json_outbounds, outbound_dedup_key_pub,
    parse_clash_yaml_subscription_payload,
};

const DIRECT_DOWNLOAD_HTTP_CLIENT_TAG: &str = "tachyon-download-direct";
pub(crate) const SOURCE_DNS_INBOUND_PORT: u16 = 1603;
pub(crate) const EXCLUDED_DNS_INBOUND_PORT: u16 = 1604;

// Keep the core and Entware's direct (FORWARD) path on the same resolver list.
pub(crate) const DOH_IPS_V4: &[&str] = &[
    "1.1.1.1",
    "1.0.0.1",
    "104.16.248.249",
    "104.16.249.249",
    "8.8.8.8",
    "8.8.4.4",
    "9.9.9.9",
    "149.112.112.112",
    "77.88.8.8",
    "77.88.8.1",
    "94.140.14.14",
    "94.140.15.15",
];
pub(crate) const DOH_IPS_V6: &[&str] = &[
    "2606:4700:4700::1111",
    "2606:4700:4700::1001",
    "2606:4700::6810:f8f9",
    "2606:4700::6810:f9f9",
    "2001:4860:4860::8888",
    "2001:4860:4860::8844",
    "2620:fe::fe",
    "2620:fe::9",
    "2a02:6b8::feed:0ff",
    "2a02:6b8:0:1::feed:0ff",
    "2a10:50c0::ad1:ff",
    "2a10:50c0::ad2:ff",
];

pub(crate) fn has_excluded_dns_bypass(store: &RouterStoreData) -> bool {
    store.settings.fakeip_enabled
        && store
            .settings
            .excluded_ips
            .iter()
            .any(|s| !s.trim().is_empty())
}

/// Universal URI parser converting a proxy link into a `ParsedProxyNode` with native `tachyon-core` JSON.
/// Decode all servers from an FPTN token (`fptn:`, `fptn://`, `fptnb:`, `fptnb://`, or raw JSON)
/// into individual `ParsedProxyNode` entries.
pub(crate) fn parse_fptn_token_nodes(uri: &str) -> Vec<ParsedProxyNode> {
    let uri_trimmed = uri.trim();
    let lower_uri = uri_trimmed.to_ascii_lowercase();
    let is_fptn = lower_uri.starts_with("fptn:")
        || lower_uri.starts_with("fptnb:")
        || lower_uri.starts_with("fptn//")
        || lower_uri.starts_with("fptnb//");
    if !is_fptn {
        return Vec::new();
    }
    let Some(decoded) = decode_fptn_token_json(uri_trimmed) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen_hosts = HashSet::new();
    for key in [
        "servers",
        "censorship_zone_servers",
        "censored_zone_servers",
    ] {
        let Some(arr) = decoded.get(key).and_then(Value::as_array) else {
            continue;
        };
        for srv in arr {
            let Some(host) = srv
                .get("host")
                .or_else(|| srv.get("ip"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let port = srv.get("port").and_then(Value::as_u64).unwrap_or(443) as u16;
            if port == 0 {
                continue;
            }
            if !seen_hosts.insert((host.to_string(), port)) {
                continue;
            }
            let srv_name = srv
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(host);
            let tag = format!("fptn-{srv_name}");
            let country = detect_country_code(&tag);
            let mut obj = json_obj_typed("fptn", &tag);
            obj.set_val("server", json!(host));
            obj.set_val("server_port", json!(port));
            if let Some(u) = decoded.get("username").and_then(Value::as_str) {
                obj.set_val("username", json!(u));
            }
            if let Some(p) = decoded.get("password").and_then(Value::as_str) {
                obj.set_val("password", json!(p));
            }
            if let Some(fp) = srv
                .get("md5_fingerprint")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                obj.set_val("md5_fingerprint", json!(fp));
            }
            out.push(ParsedProxyNode {
                tag,
                protocol: "fptn".to_string(),
                server: host.to_string(),
                server_port: port,
                country,
                raw_uri: uri_trimmed.to_string(),
                outbound_json: Value::Object(obj),
            });
        }
    }
    out
}

fn normalize_masque_key_b64(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.contains("-----BEGIN") {
        trimmed
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with("-----"))
            .collect::<Vec<_>>()
            .concat()
    } else {
        trimmed.split_whitespace().collect::<Vec<_>>().concat()
    }
}

fn read_der_tlv(data: &[u8], pos: usize) -> Option<(u8, &[u8], usize)> {
    let &tag = data.get(pos)?;
    let &len_byte = data.get(pos + 1)?;
    let (len, val_start) = if len_byte < 0x80 {
        (len_byte as usize, pos + 2)
    } else {
        let num_octets = (len_byte & 0x7f) as usize;
        if num_octets == 0 || num_octets > 3 {
            return None;
        }
        let len_bytes = data.get(pos + 2..pos + 2 + num_octets)?;
        if len_bytes[0] == 0 {
            return None;
        }
        let mut len = 0usize;
        for &b in len_bytes {
            len = (len << 8) | (b as usize);
        }
        if len < 128 {
            return None;
        }
        (len, pos + 2 + num_octets)
    };
    let val_end = val_start.checked_add(len)?;
    let val = data.get(val_start..val_end)?;
    Some((tag, val, val_end))
}

// Parameters for y² = x³ - 3x + b (mod p) and the private scalar range 1..n.
struct MasqueEcCurve {
    bytes: usize,
    p: &'static str,
    b: &'static str,
    n: &'static str,
}

fn masque_ec_curve(oid: &[u8]) -> Option<MasqueEcCurve> {
    let (bytes, p, b, n) = match oid {
        [0x2b, 0x81, 0x04, 0x00, 0x21] => (
            28,
            "ffffffffffffffffffffffffffffffff000000000000000000000001",
            "b4050a850c04b3abf54132565044b0b7d7bfd8ba270b39432355ffb4",
            "ffffffffffffffffffffffffffff16a2e0b8f03e13dd29455c5c2a3d",
        ),
        [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07] => (
            32,
            "ffffffff00000001000000000000000000000000ffffffffffffffffffffffff",
            "5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604b",
            "ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551",
        ),
        [0x2b, 0x81, 0x04, 0x00, 0x22] => (
            48,
            "fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffeffffffff0000000000000000ffffffff",
            "b3312fa7e23ee7e4988e056be3f82d19181d9c6efe8141120314088f5013875ac656398d8a2ed19d2a85c8edd3ec2aef",
            "ffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf581a0db248b0a77aecec196accc52973",
        ),
        [0x2b, 0x81, 0x04, 0x00, 0x23] => (
            66,
            "01ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
            "51953eb9618e1c9a1f929a21a0b68540eea2da725b99b315f3b8b489918ef109e156193951ec7e937b1652c0bd3bb1bf073573df883d2c34f1ef451fd46b503f00",
            "01fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffa51868783bf2f966b7fcc0148f709a5d03bb5c9b8899c47aebb6fb71e91386409",
        ),
        _ => return None,
    };
    Some(MasqueEcCurve { bytes, p, b, n })
}

/// Validates Base64 SEC1 ECPrivateKey DER matching Go `x509.ParseECPrivateKey` used by Core 0.7.0.
fn is_valid_masque_private_key_b64(raw: &str) -> bool {
    let Ok(bytes) = B64_STD.decode(raw.trim()) else {
        return false;
    };
    let Some((0x30, seq, next)) = read_der_tlv(&bytes, 0) else {
        return false;
    };
    if next != bytes.len() {
        return false;
    }
    let Some((0x02, ver, pos1)) = read_der_tlv(seq, 0) else {
        return false;
    };
    if ver != [0x01] {
        return false;
    }
    let Some((0x04, scalar, mut pos)) = read_der_tlv(seq, pos1) else {
        return false;
    };
    if scalar.is_empty() || !scalar.iter().any(|&b| b != 0) {
        return false;
    }
    let mut curve = None;
    while pos < seq.len() {
        let Some((tag, elem, next_elem)) = read_der_tlv(seq, pos) else {
            return false;
        };
        match tag {
            0xa0 => {
                let Some((0x06, oid, oid_next)) = read_der_tlv(elem, 0) else {
                    return false;
                };
                if oid_next != elem.len() {
                    return false;
                }
                curve = masque_ec_curve(oid);
                if curve.is_none() {
                    return false;
                }
            }
            0xa1 => {
                let Some((0x03, bits, bits_next)) = read_der_tlv(elem, 0) else {
                    return false;
                };
                if bits_next != elem.len() || bits.len() < 2 || bits[0] != 0 {
                    return false;
                }
            }
            _ => return false,
        }
        pos = next_elem;
    }
    curve.is_some_and(|curve| {
        scalar.len() <= curve.bytes
            && num_bigint::BigUint::from_bytes_be(scalar)
                < num_bigint::BigUint::parse_bytes(curve.n.as_bytes(), 16).expect("curve order")
    })
}

/// Validates Base64 X.509 SPKI EC public key DER matching Go `x509.ParsePKIXPublicKey` used by Core 0.7.0.
fn is_valid_masque_public_key_b64(raw: &str) -> bool {
    let Ok(bytes) = B64_STD.decode(raw.trim()) else {
        return false;
    };
    let Some((0x30, seq, next)) = read_der_tlv(&bytes, 0) else {
        return false;
    };
    if next != bytes.len() {
        return false;
    }
    let Some((0x30, alg, pos1)) = read_der_tlv(seq, 0) else {
        return false;
    };
    let Some((0x06, alg_oid, alg_pos1)) = read_der_tlv(alg, 0) else {
        return false;
    };
    if alg_oid != [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01] {
        return false;
    }
    let Some((0x06, curve_oid, alg_next)) = read_der_tlv(alg, alg_pos1) else {
        return false;
    };
    if alg_next != alg.len() {
        return false;
    }
    let Some(curve) = masque_ec_curve(curve_oid) else {
        return false;
    };
    let Some((0x03, bits, end_pos)) = read_der_tlv(seq, pos1) else {
        return false;
    };
    if end_pos != seq.len() || bits.len() < 3 || bits[0] != 0 {
        return false;
    }
    let point = &bits[1..];
    if point[0] != 0x04 || point.len() != 1 + 2 * curve.bytes {
        return false;
    }
    use num_bigint::BigUint;
    let p = BigUint::parse_bytes(curve.p.as_bytes(), 16).expect("curve prime");
    let b = BigUint::parse_bytes(curve.b.as_bytes(), 16).expect("curve coefficient");
    let x = BigUint::from_bytes_be(&point[1..1 + curve.bytes]);
    let y = BigUint::from_bytes_be(&point[1 + curve.bytes..]);
    x < p && y < p && (&y * &y + 3u32 * &x) % &p == (&x * &x * &x + b) % &p
}

fn is_valid_masque_cidr(raw: &str, ipv6: bool) -> bool {
    let Some((ip_str, prefix_str)) = raw.trim().split_once('/') else {
        return false;
    };
    let Ok(prefix) = prefix_str.parse::<u8>() else {
        return false;
    };
    if ipv6 {
        prefix <= 128 && ip_str.parse::<std::net::Ipv6Addr>().is_ok()
    } else {
        prefix <= 32 && ip_str.parse::<std::net::Ipv4Addr>().is_ok()
    }
}

fn validate_masque_config_entry_outbound(val: &Value) -> Result<(), &'static str> {
    let obj = val.as_object().ok_or("not_an_object")?;
    let server = obj
        .get("server")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if server.is_empty() || server.chars().any(char::is_whitespace) {
        return Err("invalid_server");
    }
    let port = obj.get("server_port").and_then(Value::as_u64).unwrap_or(0);
    if !(1..=65535).contains(&port) {
        return Err("invalid_server_port");
    }
    let profile = obj
        .get("profile")
        .and_then(Value::as_str)
        .unwrap_or("cloudflare");
    let priv_key = obj
        .get("private_key")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let pub_key = obj
        .get("public_key")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();

    if profile == "cloudflare" {
        if priv_key.is_empty() {
            return Err("missing_private_key");
        }
        if !is_valid_masque_private_key_b64(priv_key) {
            return Err("invalid_private_key");
        }
        if pub_key.is_empty() {
            return Err("missing_public_key");
        }
        if !is_valid_masque_public_key_b64(pub_key) {
            return Err("invalid_public_key");
        }
    } else {
        if !priv_key.is_empty() && !is_valid_masque_private_key_b64(priv_key) {
            return Err("invalid_private_key");
        }
        if !pub_key.is_empty() && !is_valid_masque_public_key_b64(pub_key) {
            return Err("invalid_public_key");
        }
    }

    let ip4 = obj.get("ip").and_then(Value::as_str).unwrap_or("").trim();
    let ip6 = obj.get("ipv6").and_then(Value::as_str).unwrap_or("").trim();
    if ip4.is_empty() && ip6.is_empty() {
        return Err("missing_local_ip");
    }
    if !ip4.is_empty() && !is_valid_masque_cidr(ip4, false) {
        return Err("invalid_ip");
    }
    if !ip6.is_empty() && !is_valid_masque_cidr(ip6, true) {
        return Err("invalid_ipv6");
    }
    Ok(())
}

fn normalize_masque_vhttp(mode: &str, legacy_bool: bool) -> Option<&'static str> {
    match mode.trim().to_ascii_lowercase().as_str() {
        "auto" | "1" | "true" => Some("auto"),
        "h3" => Some("h3"),
        "h2" => Some("h2"),
        "" if legacy_bool => Some("auto"),
        _ => None,
    }
}

fn parse_masque_json_port(obj: &Map<String, Value>) -> Option<u16> {
    let raw = obj
        .get("server_port")
        .or_else(|| obj.get("port"))
        .or_else(|| obj.get("endpoint_port"))?;
    match raw {
        Value::Number(n) => n
            .as_u64()
            .and_then(|v| u16::try_from(v).ok())
            .filter(|&p| p >= 1),
        Value::String(s) => s.trim().parse::<u16>().ok().filter(|&p| p >= 1),
        _ => None,
    }
}

fn build_masque_outbound_from_json_map(
    obj: &Map<String, Value>,
    fallback_tag: &str,
    default_insecure: bool,
    require_private_key: bool,
    allow_server_field: bool,
) -> Option<Value> {
    let priv_key = obj
        .get("private_key")
        .and_then(Value::as_str)
        .map(normalize_masque_key_b64)
        .unwrap_or_default();
    if require_private_key && priv_key.is_empty() {
        return None;
    }
    let pub_key = obj
        .get("endpoint_pub_key")
        .or_else(|| obj.get("public_key"))
        .and_then(Value::as_str)
        .map(normalize_masque_key_b64)
        .unwrap_or_default();
    let ep_v4 = obj
        .get("endpoint_v4")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let ep_v6 = obj
        .get("endpoint_v6")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let srv = if allow_server_field {
        obj.get("server")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
    } else {
        ""
    };
    let raw_ep = if !ep_v4.is_empty() {
        ep_v4
    } else if !ep_v6.is_empty() {
        ep_v6
    } else {
        srv
    };
    if raw_ep.is_empty() {
        return None;
    }
    let fallback_port = parse_masque_json_port(obj).unwrap_or(443);
    let (server, port) =
        split_host_port(raw_ep, fallback_port).unwrap_or((raw_ep.to_string(), fallback_port));
    if server.trim().is_empty() || port == 0 {
        return None;
    }
    let tag = obj
        .get("tag")
        .or_else(|| obj.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_tag);

    let mut out = json_obj_typed("masque", tag);
    out.set_val("server", json!(server.trim()));
    out.set_val("server_port", json!(port));
    out.insert(
        "profile".into(),
        json!(
            obj.get("profile")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| matches!(*s, "cloudflare" | "standard"))
                .unwrap_or("cloudflare")
        ),
    );
    if !priv_key.is_empty() {
        out.set_val("private_key", json!(priv_key));
    }
    if !pub_key.is_empty() {
        out.set_val("public_key", json!(pub_key));
    }
    if let Some(ipv4) = obj
        .get("ipv4")
        .or_else(|| obj.get("ip"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let cidr = if ipv4.contains('/') {
            ipv4.to_string()
        } else {
            format!("{ipv4}/32")
        };
        out.set_val("ip", json!(cidr));
    }
    if let Some(ipv6) = obj
        .get("ipv6")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let cidr = if ipv6.contains('/') {
            ipv6.to_string()
        } else {
            format!("{ipv6}/128")
        };
        out.set_val("ipv6", json!(cidr));
    }
    if let Some(uri) = obj
        .get("uri")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        out.set_val("uri", json!(uri));
    }
    let mtu = obj
        .get("mtu")
        .and_then(|v| match v {
            Value::Number(n) => n.as_u64(),
            Value::String(s) => s.trim().parse::<u64>().ok(),
            _ => None,
        })
        .filter(|&n| n > 0)
        .unwrap_or(1280);
    out.set_val("mtu", json!(mtu));
    if let Some(vhttp) = obj
        .get("vhttp")
        .and_then(Value::as_str)
        .and_then(|s| normalize_masque_vhttp(s, false))
    {
        out.set_val("vhttp", json!(vhttp));
    }
    if let Some(auth_token) = obj
        .get("auth_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        out.set_val("auth_token", json!(auth_token));
    }
    let sni = obj
        .get("sni")
        .or_else(|| obj.get("server_name"))
        .or_else(|| obj.get("tls").and_then(|t| t.get("server_name")))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let insecure = obj
        .get("tls_insecure")
        .or_else(|| obj.get("insecure"))
        .or_else(|| obj.get("tls").and_then(|t| t.get("insecure")))
        .and_then(Value::as_bool)
        .unwrap_or(default_insecure);
    if sni.is_some() || insecure {
        let mut tls = json!({ "enabled": true });
        if let Some(s) = sni {
            tls.set_val("server_name", json!(s));
        }
        if insecure {
            tls.set_bool("insecure", true);
        }
        out.insert("tls".into(), tls);
    }
    Some(Value::Object(out))
}

fn convert_usque_config_to_masque_outbound(val: &Value, fallback_tag: &str) -> Option<Value> {
    let obj = val.as_object()?;
    if obj
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|t| !t.trim().is_empty())
    {
        return None;
    }
    build_masque_outbound_from_json_map(obj, fallback_tag, false, true, false)
}

fn build_masque_config_entry_outbound(
    src: &OutboundSource,
    raw: &str,
    idx: usize,
) -> Option<(String, Value)> {
    let parsed: Value = serde_json::from_str(raw).ok()?;
    let obj = parsed.as_object()?;
    let fallback_tag = if idx == 0 {
        format!("masque-{}", src.id)
    } else {
        format!("masque-{}-{idx}", src.id)
    };
    let mut built =
        build_masque_outbound_from_json_map(obj, &fallback_tag, src.tls_insecure, false, true)?;
    let mut base_tag = built
        .get("tag")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&fallback_tag)
        .to_string();
    let pfx = src.node_prefix.trim();
    if src.prefix_nodes && !pfx.is_empty() && !base_tag.starts_with(pfx) {
        base_tag = format!("{pfx} {base_tag}");
        if let Some(m) = built.as_object_mut() {
            m.set_val("tag", json!(base_tag));
        }
    }
    if let Err(reason) = validate_masque_config_entry_outbound(&built) {
        eprintln!(
            "[tachyon] skipping invalid masque_configs entry source='{}' index={} tag='{}' reason={}",
            src.id, idx, base_tag, reason
        );
        return None;
    }
    Some((base_tag, built))
}

fn normalize_openconnect_flavor(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "anyconnect" | "cisco" => "anyconnect".to_string(),
        "gp" | "globalprotect" | "global-protect" | "pan-gp" => "globalprotect".to_string(),
        "nc" | "networkconnect" | "juniper" => "nc".to_string(),
        "f5" => "f5".to_string(),
        "fortinet" | "forti" => "fortinet".to_string(),
        "pulse" | "ivanti" => "pulse".to_string(),
        "array" => "array".to_string(),
        other => other.to_string(),
    }
}

pub(crate) fn make_unique_tag(base: &str, taken: &mut HashSet<String>) -> String {
    let base = if base.trim().is_empty() {
        "server"
    } else {
        base.trim()
    };
    if taken.insert(base.to_string()) {
        return base.to_string();
    }
    for n in 1..100_000usize {
        let cand = format!("{base}-{n}");
        if taken.insert(cand.clone()) {
            return cand;
        }
    }
    format!("{base}-overflow")
}

pub(crate) fn assign_unique_node_tag(node: &mut ParsedProxyNode, taken: &mut HashSet<String>) {
    let unique = make_unique_tag(&node.tag, taken);
    if unique != node.tag {
        node.tag = unique.clone();
        if let Some(obj) = node.outbound_json.as_object_mut() {
            obj.set_val("tag", json!(unique));
        }
    }
}

fn has_ascii_digits_with_optional_sep(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    let trimmed = s.strip_prefix(['-', '_', ' ']).unwrap_or(s);
    !trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_digit())
}

fn is_bal_internal_tag(tag_lc: &str) -> bool {
    let Some(rest) = tag_lc.strip_prefix("bal-") else {
        return false;
    };
    let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    digits > 0 && rest[digits..].starts_with('-')
}

fn is_reserve_like_tag(tag_lc: &str) -> bool {
    let prefixes = ["reserve", "backup", "fallback"];
    for p in prefixes {
        if let Some(rest) = tag_lc.strip_prefix(p) {
            if rest.is_empty() || has_ascii_digits_with_optional_sep(rest) {
                return true;
            }
            if let Some((first, second)) = rest.split_once('-')
                && has_ascii_digits_with_optional_sep(first)
                && !second.is_empty()
                && second.chars().all(|c| c.is_ascii_digit())
            {
                return true;
            }
        }
    }
    false
}

fn is_generic_proxy_tag(tag_lc: &str) -> bool {
    for p in [
        "proxy",
        "main",
        "out",
        "vless",
        "vmess",
        "trojan",
        "shadowsocks",
        "ss",
        "hysteria2",
        "tuic",
        "server",
    ] {
        if let Some(rest) = tag_lc.strip_prefix(p)
            && has_ascii_digits_with_optional_sep(rest)
        {
            return true;
        }
    }
    false
}

fn parse_packet_size_range(val: &Value) -> Option<(u64, u64)> {
    let raw = val.as_str()?.trim();
    let (a, b) = raw.split_once('-')?;
    let lo = a.trim().parse::<u64>().ok()?;
    let hi = b.trim().parse::<u64>().ok()?;
    if lo > 0 && hi >= lo {
        Some((lo, hi))
    } else {
        None
    }
}

fn xray_tls_from_stream(stream: &Value, network: &str) -> Option<Value> {
    let security = json_str_at(stream, &["security"])
        .unwrap_or("")
        .to_ascii_lowercase();
    let reality = stream.get("realitySettings").unwrap_or(&Value::Null);
    let tls_settings = stream.get("tlsSettings").unwrap_or(&Value::Null);
    let settings = if security == "reality" {
        reality
    } else {
        tls_settings
    };
    let has_settings = settings.as_object().is_some_and(|m| !m.is_empty());
    if !matches!(security.as_str(), "tls" | "xtls" | "reality") && !has_settings {
        return None;
    }

    let mut tls = Map::new();
    tls.set_bool("enabled", true);
    if let Some(sni) = json_str_at(settings, &["serverName", "server_name", "sni"]) {
        tls.set_val("server_name", json!(sni));
    }
    if json_bool_at(settings, &["allowInsecure", "insecure"]) {
        tls.set_bool("insecure", true);
    }
    let mut alpn: Vec<String> = match settings.get("alpn") {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect(),
        Some(Value::String(s)) => s
            .split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(String::from)
            .collect(),
        _ => Vec::new(),
    };
    if alpn.is_empty() {
        match network {
            "xhttp" | "splithttp" => {
                alpn.push("h2".to_string());
                alpn.push("http/1.1".to_string());
            }
            "ws" | "httpupgrade" => alpn.push("http/1.1".to_string()),
            "http" | "h2" | "grpc" => alpn.push("h2".to_string()),
            _ => {}
        }
    }
    if !alpn.is_empty() {
        tls.set_val("alpn", json!(alpn));
    }
    if let Some(raw_fp) = json_str_at(settings, &["fingerprint", "fp"]) {
        let fp = normalize_utls_fingerprint(raw_fp);
        if !fp.is_empty() {
            tls.set_val("utls", json!({ "enabled": true, "fingerprint": fp }));
        }
    }
    if let Some(pin) = json_str_at(
        settings,
        &["pinnedPeerCertSha256", "pinned_peer_cert_sha256"],
    ) {
        tls.set_val("certificate_sha256", json!([pin]));
    }
    let has_reality = reality.as_object().is_some_and(|m| !m.is_empty());
    if security == "reality" || has_reality {
        let mut r_obj = Map::new();
        r_obj.set_bool("enabled", true);
        if let Some(pk) = json_str_at(reality, &["publicKey", "public_key"])
            .or_else(|| json_str_at(settings, &["publicKey", "public_key"]))
        {
            r_obj.set_val("public_key", json!(pk));
        }
        if let Some(sid) = json_str_at(reality, &["shortId", "short_id"])
            .or_else(|| json_str_at(settings, &["shortId", "short_id"]))
        {
            r_obj.set_val("short_id", json!(sid));
        }
        if let Some(mlkem) = json_opt_bool_at(
            reality,
            &[
                "support_x25519mlkem768",
                "supportX25519MLKEM768",
                "support-x25519mlkem768",
            ],
        )
        .or_else(|| {
            json_opt_bool_at(
                settings,
                &[
                    "support_x25519mlkem768",
                    "supportX25519MLKEM768",
                    "support-x25519mlkem768",
                ],
            )
        }) {
            r_obj.set_val("support_x25519mlkem768", json!(mlkem));
        } else if json_str_at(reality, &["mldsa65Verify", "pqv"])
            .or_else(|| json_str_at(settings, &["mldsa65Verify", "pqv"]))
            .is_some()
        {
            r_obj.set_bool("support_x25519mlkem768", true);
        }
        tls.insert("reality".into(), Value::Object(r_obj));
        if !tls.contains_key("utls") {
            tls.insert(
                "utls".into(),
                json!({ "enabled": true, "fingerprint": "chrome" }),
            );
        }
    }
    let has_tcp_frag = stream
        .get("finalmask")
        .and_then(|fm| fm.get("tcp"))
        .and_then(Value::as_array)
        .is_some_and(|arr| {
            arr.iter().any(|e| {
                json_str_at(e, &["type"]).is_some_and(|t| t.eq_ignore_ascii_case("fragment"))
            })
        });
    if json_bool_at(settings, &["fragment", "tls_fragment"]) || has_tcp_frag {
        tls.set_bool("fragment", true);
    }
    Some(Value::Object(tls))
}

fn xray_transport_from_stream(stream: &Value) -> Option<Value> {
    let network = json_str_at(stream, &["network"])
        .unwrap_or("")
        .to_ascii_lowercase();
    match network.as_str() {
        "" | "tcp" => None,
        "ws" => {
            let s = stream.get("wsSettings").unwrap_or(&Value::Null);
            let mut tr = Map::new();
            tr.set_str("type", "ws");
            tr.insert(
                "path".into(),
                json!(json_str_at(s, &["path"]).unwrap_or("/")),
            );
            if let Some(host) = s
                .get("headers")
                .and_then(|h| json_str_at(h, &["Host", "host"]))
                .or_else(|| json_str_at(s, &["host"]))
            {
                tr.set_val("headers", json!({ "Host": host }));
            }
            Some(Value::Object(tr))
        }
        "grpc" => {
            let s = stream.get("grpcSettings").unwrap_or(&Value::Null);
            let mut tr = Map::new();
            tr.set_str("type", "grpc");
            if let Some(sn) = json_str_at(s, &["serviceName", "service_name"]) {
                tr.set_val("service_name", json!(sn));
            }
            Some(Value::Object(tr))
        }
        "http" | "h2" => {
            let s = stream.get("httpSettings").unwrap_or(&Value::Null);
            let mut tr = Map::new();
            tr.set_str("type", "http");
            if let Some(path) = s.get("path").and_then(|p| {
                p.as_array()
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
                    .or_else(|| p.as_str())
            }) {
                tr.set_val("path", json!(path));
            }
            if let Some(host) = s.get("host") {
                if let Some(arr) = host.as_array() {
                    tr.insert("host".into(), Value::Array(arr.clone()));
                } else if let Some(h) = host.as_str()
                    && !h.trim().is_empty()
                {
                    let hosts: Vec<&str> = h
                        .split(',')
                        .map(str::trim)
                        .filter(|v| !v.is_empty())
                        .collect();
                    tr.set_val("host", json!(hosts));
                }
            }
            Some(Value::Object(tr))
        }
        "httpupgrade" => {
            let s = stream.get("httpupgradeSettings").unwrap_or(&Value::Null);
            let mut tr = Map::new();
            tr.set_str("type", "httpupgrade");
            if let Some(path) = json_str_at(s, &["path"]) {
                tr.set_val("path", json!(path));
            }
            if let Some(host) = json_str_at(s, &["host"]) {
                tr.set_val("host", json!(host));
            }
            Some(Value::Object(tr))
        }
        "xhttp" | "splithttp" => {
            let s = stream
                .get("xhttpSettings")
                .or_else(|| stream.get("splithttpSettings"))
                .unwrap_or(&Value::Null);
            let primary = s.as_object().cloned().unwrap_or_default();
            let extra_raw = primary.get("extra").cloned();
            Some(build_xhttp_transport(&primary, extra_raw.as_ref(), None))
        }
        "kcp" | "mkcp" => {
            let s = stream.get("kcpSettings").unwrap_or(&Value::Null);
            let mut tr = Map::new();
            tr.set_str("type", "kcp");
            if let Some(mtu) = s.get("mtu").and_then(Value::as_u64).filter(|&v| v > 0) {
                tr.set_val("mtu", json!(mtu));
            }
            if let Some(tti) = s.get("tti").and_then(Value::as_u64).filter(|&v| v > 0) {
                tr.set_val("tti", json!(tti));
            }
            if let Some(up) = s
                .get("uplinkCapacity")
                .or_else(|| s.get("uplink_capacity"))
                .and_then(Value::as_u64)
                .filter(|&v| v > 0)
            {
                tr.set_val("uplink_capacity", json!(up));
            }
            if let Some(down) = s
                .get("downlinkCapacity")
                .or_else(|| s.get("downlink_capacity"))
                .and_then(Value::as_u64)
                .filter(|&v| v > 0)
            {
                tr.set_val("downlink_capacity", json!(down));
            }
            if s.get("congestion").and_then(Value::as_bool) == Some(true) {
                tr.set_bool("congestion", true);
            }
            if let Some(rb) = s
                .get("readBufferSize")
                .or_else(|| s.get("read_buffer_size"))
                .and_then(Value::as_u64)
                .filter(|&v| v > 0)
            {
                tr.set_val("read_buffer_size", json!(rb));
            }
            if let Some(wb) = s
                .get("writeBufferSize")
                .or_else(|| s.get("write_buffer_size"))
                .and_then(Value::as_u64)
                .filter(|&v| v > 0)
            {
                tr.set_val("write_buffer_size", json!(wb));
            }
            if let Some(seed) = json_str_at(s, &["seed"])
                && !seed.trim().is_empty()
            {
                tr.set_val("seed", json!(seed.trim()));
            }
            if let Some(ht) = s
                .get("header")
                .and_then(|h| json_str_at(h, &["type"]))
                .filter(|v| !v.trim().is_empty() && !v.eq_ignore_ascii_case("none"))
            {
                tr.set_val("header_type", json!(ht.trim()));
            }
            if let Some(dom) = s
                .get("header")
                .and_then(|h| json_str_at(h, &["domain"]))
                .filter(|v| !v.trim().is_empty())
            {
                tr.set_val("domain", json!(dom.trim()));
            }
            // Xray v26+ finalmask.udp mkcp-legacy settings
            if let Some(masks) = stream
                .get("finalmask")
                .and_then(|fm| fm.get("udp"))
                .and_then(Value::as_array)
            {
                for m in masks {
                    let mtype = json_str_at(m, &["type"])
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase();
                    let st = m.get("settings").unwrap_or(&Value::Null);
                    if mtype == "mkcp-legacy" {
                        if let Some(val) = json_str_at(st, &["value"])
                            && !val.trim().is_empty()
                            && !tr.contains_key("seed")
                        {
                            tr.set_val("seed", json!(val.trim()));
                        }
                        if let Some(hdr) = json_str_at(st, &["header"])
                            && !hdr.trim().is_empty()
                            && !hdr.eq_ignore_ascii_case("none")
                            && !tr.contains_key("header_type")
                        {
                            let mapped = if hdr.eq_ignore_ascii_case("wechat") {
                                "wechat-video"
                            } else {
                                hdr.trim()
                            };
                            tr.set_val("header_type", json!(mapped));
                        }
                        if let Some(dom) = json_str_at(st, &["domain"])
                            && !dom.trim().is_empty()
                            && !tr.contains_key("domain")
                        {
                            tr.set_val("domain", json!(dom.trim()));
                        }
                    }
                }
            }
            Some(Value::Object(tr))
        }
        "quic" => Some(json!({ "type": "quic" })),
        _ => None,
    }
}

fn convert_xray_outbound_to_singbox(outbound: &Value, tag: &str) -> Option<Value> {
    let proto = json_str_at(outbound, &["protocol"])?.to_ascii_lowercase();
    let settings = outbound.get("settings").unwrap_or(&Value::Null);
    let stream = outbound.get("streamSettings").unwrap_or(&Value::Null);
    let network = json_str_at(stream, &["network"])
        .unwrap_or("")
        .to_ascii_lowercase();

    let mut obj = Map::new();
    obj.set_val("tag", json!(tag));

    match proto.as_str() {
        "vless" => {
            let vnext = settings
                .get("vnext")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .unwrap_or(&Value::Null);
            let user = vnext
                .get("users")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .unwrap_or(&Value::Null);
            let server = json_str_at(vnext, &["address"])
                .or_else(|| json_str_at(outbound, &["server", "address"]))
                .or_else(|| json_str_at(settings, &["address"]))?;
            let port = json_port_at(&[
                vnext.get("port"),
                outbound.get("server_port"),
                outbound.get("port"),
                settings.get("port"),
            ])?;
            let uuid = json_str_at(user, &["id"])
                .or_else(|| json_str_at(outbound, &["uuid", "id"]))
                .or_else(|| json_str_at(settings, &["id"]))?;
            obj.set_str("type", "vless");
            obj.set_val("server", json!(server));
            obj.set_val("server_port", json!(port));
            obj.set_val("uuid", json!(uuid));
            if let Some(flow) = json_str_at(user, &["flow"])
                .or_else(|| json_str_at(outbound, &["flow"]))
                .or_else(|| json_str_at(settings, &["flow"]))
            {
                obj.set_val("flow", json!(flow));
            }
            if let Some(enc) = json_str_at(user, &["encryption"])
                .or_else(|| json_str_at(vnext, &["encryption"]))
                .or_else(|| json_str_at(settings, &["encryption"]))
                .or_else(|| json_str_at(outbound, &["encryption"]))
                && !enc.eq_ignore_ascii_case("none")
            {
                obj.set_val("encryption", json!(enc));
            }
            if let Some(tls) = xray_tls_from_stream(stream, &network) {
                obj.insert("tls".into(), tls);
            }
            if let Some(tr) = xray_transport_from_stream(stream) {
                obj.insert("transport".into(), tr);
            }
            if let Some(fm) = stream
                .get("finalmask")
                .and_then(extract_preserved_finalmask_val)
            {
                obj.insert("finalmask".into(), fm);
            }
        }
        "vmess" => {
            let vnext = settings
                .get("vnext")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .unwrap_or(&Value::Null);
            let user = vnext
                .get("users")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .unwrap_or(&Value::Null);
            let server = json_str_at(vnext, &["address"])
                .or_else(|| json_str_at(outbound, &["server", "address"]))
                .or_else(|| json_str_at(settings, &["address"]))?;
            let port = json_port_at(&[
                vnext.get("port"),
                outbound.get("server_port"),
                outbound.get("port"),
                settings.get("port"),
            ])?;
            let uuid = json_str_at(user, &["id"])
                .or_else(|| json_str_at(outbound, &["uuid", "id"]))
                .or_else(|| json_str_at(settings, &["id"]))?;
            let sec = json_str_at(user, &["security"])
                .or_else(|| json_str_at(outbound, &["security"]))
                .unwrap_or("auto");
            obj.set_str("type", "vmess");
            obj.set_val("server", json!(server));
            obj.set_val("server_port", json!(port));
            obj.set_val("uuid", json!(uuid));
            obj.set_val("security", json!(sec));
            if let Some(aid) = user.get("alterId").and_then(Value::as_u64) {
                obj.set_val("alter_id", json!(aid));
            }
            if let Some(tls) = xray_tls_from_stream(stream, &network) {
                obj.insert("tls".into(), tls);
            }
            if let Some(tr) = xray_transport_from_stream(stream) {
                obj.insert("transport".into(), tr);
            }
            if let Some(fm) = stream
                .get("finalmask")
                .and_then(extract_preserved_finalmask_val)
            {
                obj.insert("finalmask".into(), fm);
            }
        }
        "trojan" => {
            let srv = settings
                .get("servers")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .unwrap_or(&Value::Null);
            let server = json_str_at(srv, &["address"])
                .or_else(|| json_str_at(outbound, &["server", "address"]))
                .or_else(|| json_str_at(settings, &["address"]))?;
            let port = json_port_at(&[
                srv.get("port"),
                outbound.get("server_port"),
                outbound.get("port"),
                settings.get("port"),
            ])?;
            let password = json_str_at(srv, &["password"])
                .or_else(|| json_str_at(outbound, &["password"]))
                .or_else(|| json_str_at(settings, &["password"]))?;
            obj.set_str("type", "trojan");
            obj.set_val("server", json!(server));
            obj.set_val("server_port", json!(port));
            obj.set_val("password", json!(password));
            if let Some(tls) = xray_tls_from_stream(stream, &network) {
                obj.insert("tls".into(), tls);
            }
            if let Some(tr) = xray_transport_from_stream(stream) {
                obj.insert("transport".into(), tr);
            }
            if let Some(fm) = stream
                .get("finalmask")
                .and_then(extract_preserved_finalmask_val)
            {
                obj.insert("finalmask".into(), fm);
            }
        }
        "shadowsocks" | "ss" => {
            let srv = settings
                .get("servers")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .unwrap_or(&Value::Null);
            let server = json_str_at(srv, &["address"])
                .or_else(|| json_str_at(outbound, &["server", "address"]))
                .or_else(|| json_str_at(settings, &["address"]))?;
            let port = json_port_at(&[
                srv.get("port"),
                outbound.get("server_port"),
                outbound.get("port"),
                settings.get("port"),
            ])?;
            let method = json_str_at(srv, &["method", "cipher"])
                .or_else(|| json_str_at(outbound, &["method", "cipher"]))
                .or_else(|| json_str_at(settings, &["method", "cipher"]))?;
            let password = json_str_at(srv, &["password"])
                .or_else(|| json_str_at(outbound, &["password"]))
                .or_else(|| json_str_at(settings, &["password"]))?;
            obj.set_str("type", "shadowsocks");
            obj.set_val("server", json!(server));
            obj.set_val("server_port", json!(port));
            obj.set_val("method", json!(method));
            obj.set_val("password", json!(password));
            if let Some(plugin) = json_str_at(srv, &["plugin"])
                .or_else(|| json_str_at(outbound, &["plugin"]))
                .or_else(|| json_str_at(settings, &["plugin"]))
                .filter(|s| !s.trim().is_empty())
            {
                obj.set_val("plugin", json!(plugin.trim()));
            }
            if let Some(plugin_opts) = json_str_at(srv, &["plugin_opts", "pluginOpts"])
                .or_else(|| json_str_at(outbound, &["plugin_opts", "pluginOpts"]))
                .or_else(|| json_str_at(settings, &["plugin_opts", "pluginOpts"]))
                .filter(|s| !s.trim().is_empty())
            {
                obj.set_val("plugin_opts", json!(plugin_opts.trim()));
            }
            if !obj.contains_key("plugin")
                && let Some(tr) = xray_transport_from_stream(stream)
            {
                obj.insert("transport".into(), tr);
            }
            if let Some(fm) = stream
                .get("finalmask")
                .and_then(extract_preserved_finalmask_val)
            {
                obj.insert("finalmask".into(), fm);
            }
        }
        "socks" | "socks5" | "http" => {
            let srv = settings
                .get("servers")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .unwrap_or(&Value::Null);
            let user = srv
                .get("users")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .unwrap_or(&Value::Null);
            let server = json_str_at(srv, &["address"])
                .or_else(|| json_str_at(outbound, &["server", "address"]))?;
            let port = json_port_at(&[
                srv.get("port"),
                outbound.get("server_port"),
                outbound.get("port"),
            ])?;
            let mapped_proto = if proto == "socks5" {
                "socks"
            } else {
                proto.as_str()
            };
            obj.set_val("type", json!(mapped_proto));
            obj.set_val("server", json!(server));
            obj.set_val("server_port", json!(port));
            if let Some(u) = json_str_at(user, &["user", "username"]) {
                obj.set_val("username", json!(u));
            }
            if let Some(pw) = json_str_at(user, &["pass", "password"]) {
                obj.set_val("password", json!(pw));
            }
            if proto == "http"
                && let Some(tls) = xray_tls_from_stream(stream, &network)
            {
                obj.insert("tls".into(), tls);
            }
        }
        "hysteria" | "hysteria2" | "hy2" => {
            let hy_set = stream.get("hysteriaSettings").unwrap_or(&Value::Null);
            let version = settings
                .get("version")
                .and_then(Value::as_u64)
                .or_else(|| hy_set.get("version").and_then(Value::as_u64))
                .unwrap_or(if matches!(proto.as_str(), "hysteria2" | "hy2") {
                    2
                } else {
                    0
                });
            if version != 2 {
                return None;
            }
            let server = json_str_at(settings, &["address", "server"])
                .or_else(|| json_str_at(outbound, &["server", "address"]))?;
            let port = json_port_at(&[
                settings.get("port"),
                outbound.get("server_port"),
                outbound.get("port"),
            ])?;
            let password = json_str_at(hy_set, &["auth"])
                .or_else(|| json_str_at(settings, &["auth", "password"]))
                .or_else(|| json_str_at(outbound, &["password"]))?;
            obj.set_str("type", "hysteria2");
            obj.set_val("server", json!(server));
            obj.set_val("server_port", json!(port));
            obj.set_val("password", json!(password));

            let tls_s = stream.get("tlsSettings").unwrap_or(&Value::Null);
            let mut tls = Map::new();
            tls.set_bool("enabled", true);
            if let Some(sni) = json_str_at(tls_s, &["serverName", "server_name", "sni"]) {
                tls.set_val("server_name", json!(sni));
            }
            if json_bool_at(tls_s, &["allowInsecure", "insecure"]) {
                tls.set_bool("insecure", true);
            }
            if let Some(Value::Array(arr)) = tls_s.get("alpn")
                && !arr.is_empty()
            {
                tls.insert("alpn".into(), Value::Array(arr.clone()));
            }
            obj.insert("tls".into(), Value::Object(tls));

            let finalmask = stream.get("finalmask").unwrap_or(&Value::Null);
            let mask_entries: Vec<&Value> = match finalmask.get("udp") {
                Some(Value::Array(arr)) => arr.iter().collect(),
                Some(v @ Value::Object(_)) => vec![v],
                _ => Vec::new(),
            };
            let mut obfs_pw = String::new();
            let mut is_gecko = false;
            let mut min_ps = 0u64;
            let mut max_ps = 0u64;
            for entry in mask_entries {
                let utype = json_str_at(entry, &["type"])
                    .unwrap_or("salamander")
                    .to_ascii_lowercase();
                let u_set = entry.get("settings").unwrap_or(&Value::Null);
                if matches!(utype.as_str(), "salamander" | "gecko") {
                    if utype == "gecko"
                        || json_str_at(u_set, &["mode"])
                            .or_else(|| json_str_at(entry, &["mode"]))
                            .is_some_and(|m| m.eq_ignore_ascii_case("gecko"))
                    {
                        is_gecko = true;
                    }
                    if let Some(pw) = json_str_at(u_set, &["password"])
                        .or_else(|| json_str_at(entry, &["password"]))
                    {
                        obfs_pw = pw.to_string();
                    }
                    if let Some((lo, hi)) = u_set
                        .get("packetSize")
                        .or_else(|| u_set.get("packet_size"))
                        .or_else(|| entry.get("packetSize"))
                        .and_then(parse_packet_size_range)
                    {
                        min_ps = lo;
                        max_ps = hi;
                    }
                    if let Some(lo) = u_set
                        .get("minPacketSize")
                        .or_else(|| u_set.get("min_packet_size"))
                        .and_then(Value::as_u64)
                    {
                        min_ps = lo;
                    }
                    if let Some(hi) = u_set
                        .get("maxPacketSize")
                        .or_else(|| u_set.get("max_packet_size"))
                        .and_then(Value::as_u64)
                    {
                        max_ps = hi;
                    }
                }
            }
            if !obfs_pw.is_empty() {
                let mut obfs = Map::new();
                obfs.insert(
                    "type".into(),
                    json!(if is_gecko { "gecko" } else { "salamander" }),
                );
                obfs.set_val("password", json!(obfs_pw));
                if is_gecko && min_ps > 0 {
                    obfs.set_val("min_packet_size", json!(min_ps));
                }
                if is_gecko && max_ps > 0 {
                    obfs.set_val("max_packet_size", json!(max_ps));
                }
                obj.insert("obfs".into(), Value::Object(obfs));
            }
        }
        "wireguard" => {
            let peer = settings
                .get("peers")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .unwrap_or(&Value::Null);
            let ep = json_str_at(peer, &["endpoint"]).unwrap_or("");
            let (server, port) = split_host_port(ep, 51820)?;
            let priv_key = json_str_at(settings, &["secretKey", "privateKey", "private_key"])?;
            let pub_key = json_str_at(peer, &["publicKey", "public_key"])?;
            let addrs: Vec<String> = settings
                .get("address")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .collect()
                })
                .filter(|v: &Vec<String>| !v.is_empty())
                .unwrap_or_else(|| vec!["10.0.0.2/32".to_string()]);
            obj.set_str("type", "wireguard");
            obj.set_val("server", json!(server));
            obj.set_val("server_port", json!(port));
            obj.set_val("private_key", json!(priv_key));
            obj.set_val("peer_public_key", json!(pub_key));
            obj.set_val("local_address", json!(addrs));
            if let Some(mtu) = settings
                .get("mtu")
                .and_then(Value::as_u64)
                .filter(|&m| m >= 576)
            {
                obj.set_val("mtu", json!(mtu));
            }
            if let Some(psk) = json_str_at(peer, &["preSharedKey", "pre_shared_key"]) {
                obj.set_val("pre_shared_key", json!(psk));
            }
            if let Some(res) = settings.get("reserved") {
                obj.insert("reserved".into(), res.clone());
            }
        }
        _ => return None,
    }
    Some(Value::Object(obj))
}

fn normalize_xray_json_configs(configs: &[Value]) -> Vec<ParsedProxyNode> {
    struct PlannedXray {
        outbound: Value,
        orig_tag: String,
        unique_tag: String,
        detour_orig: Option<String>,
    }

    let mut taken: HashSet<String> = HashSet::new();
    let mut nodes: Vec<ParsedProxyNode> = Vec::new();

    for cfg in configs {
        let Some(raw_obs) = cfg.get("outbounds").and_then(Value::as_array) else {
            continue;
        };
        let display_name = json_str_at(cfg, &["remarks", "remark", "name", "ps"])
            .unwrap_or("")
            .to_string();

        let mut planned: Vec<PlannedXray> = Vec::new();
        let mut tag_map: HashMap<String, String> = HashMap::new();
        for (i, ob) in raw_obs.iter().enumerate() {
            let Some(proto) = json_str_at(ob, &["protocol"]) else {
                continue;
            };
            let proto_lc = proto.to_ascii_lowercase();
            if !matches!(
                proto_lc.as_str(),
                "vless"
                    | "vmess"
                    | "trojan"
                    | "shadowsocks"
                    | "ss"
                    | "socks"
                    | "socks5"
                    | "http"
                    | "hysteria"
                    | "hysteria2"
                    | "hy2"
                    | "wireguard"
            ) {
                continue;
            }
            let orig_tag = json_str_at(ob, &["tag"])
                .map(String::from)
                .unwrap_or_else(|| format!("{proto_lc}-{}", i + 1));
            let unique_tag = make_unique_tag(&orig_tag, &mut taken);
            tag_map.insert(orig_tag.clone(), unique_tag.clone());
            let detour_orig = ob
                .get("proxySettings")
                .and_then(|p| json_str_at(p, &["tag"]))
                .or_else(|| {
                    ob.get("streamSettings")
                        .and_then(|s| s.get("sockopt"))
                        .and_then(|so| json_str_at(so, &["dialerProxy"]))
                })
                .map(String::from);
            planned.push(PlannedXray {
                outbound: ob.clone(),
                orig_tag,
                unique_tag,
                detour_orig,
            });
        }
        if planned.is_empty() {
            continue;
        }

        let balancers = cfg
            .get("routing")
            .and_then(|r| r.get("balancers"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        struct BalPlan {
            tag: String,
            member_orig_tags: Vec<String>,
        }
        let mut bal_plans: Vec<BalPlan> = Vec::new();
        let mut in_balancer_orig: HashSet<String> = HashSet::new();
        for bal in &balancers {
            let sels: Vec<String> = bal
                .get("selector")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .collect()
                })
                .unwrap_or_default();
            let mut matched = Vec::new();
            for item in &planned {
                if sels
                    .iter()
                    .any(|sel| item.orig_tag.starts_with(sel.as_str()))
                    && !matched.contains(&item.orig_tag)
                {
                    in_balancer_orig.insert(item.orig_tag.clone());
                    matched.push(item.orig_tag.clone());
                }
            }
            if !matched.is_empty() {
                bal_plans.push(BalPlan {
                    tag: json_str_at(bal, &["tag"]).unwrap_or("").to_string(),
                    member_orig_tags: matched,
                });
            }
        }

        let mut detour_deps: HashSet<String> = HashSet::new();
        for item in &planned {
            if let Some(d) = &item.detour_orig
                && tag_map.contains_key(d)
            {
                detour_deps.insert(d.clone());
            }
        }

        if !bal_plans.is_empty() {
            let obs = cfg.get("observatory");
            let burst = cfg
                .get("burstObservatory")
                .or_else(|| cfg.get("burst_observatory"));
            let ping_cfg = burst.and_then(|b| b.get("pingConfig").or_else(|| b.get("ping_config")));
            let xray_ut_url = [
                ping_cfg.and_then(|p| json_str_at(p, &["destination"])),
                burst.and_then(|b| json_str_at(b, &["probeUrl", "probe_url"])),
                obs.and_then(|o| json_str_at(o, &["probeUrl", "probe_url"])),
            ]
            .into_iter()
            .flatten()
            .find(|s| !s.is_empty())
            .map(String::from);
            let xray_ut_interval = [
                ping_cfg.and_then(|p| json_str_at(p, &["interval"])),
                burst.and_then(|b| json_str_at(b, &["probeInterval", "probe_interval"])),
                obs.and_then(|o| json_str_at(o, &["probeInterval", "probe_interval"])),
            ]
            .into_iter()
            .flatten()
            .find(|s| !s.is_empty())
            .map(xray_clamp_probe_interval)
            .filter(|s| !s.is_empty());

            let mut member_group_label: HashMap<String, String> = HashMap::new();
            for (plan_idx, plan) in bal_plans.iter().enumerate() {
                let group_base = if !display_name.is_empty() {
                    if bal_plans.len() == 1 || plan_idx == 0 {
                        display_name.clone()
                    } else if !plan.tag.is_empty() {
                        format!("{display_name} ({})", plan.tag)
                    } else {
                        format!("{display_name}-{}", plan_idx + 1)
                    }
                } else if !plan.tag.is_empty() {
                    plan.tag.clone()
                } else {
                    "urltest".to_string()
                };
                let group_tag = make_unique_tag(&group_base, &mut taken);
                let mut ut_members = Vec::new();
                for orig in &plan.member_orig_tags {
                    if let Some(utag) = tag_map.get(orig) {
                        member_group_label.insert(orig.clone(), group_base.clone());
                        ut_members.push(utag.clone());
                    }
                }
                if !ut_members.is_empty() {
                    let mut ut_obj = json!({
                        "type": "urltest",
                        "tag": group_tag,
                        "outbounds": ut_members,
                    });
                    if let Some(m) = ut_obj.as_object_mut() {
                        if let Some(ref url) = xray_ut_url {
                            m.set_val("url", json!(url));
                        }
                        if let Some(ref interval) = xray_ut_interval {
                            m.set_val("interval", json!(interval));
                        }
                    }
                    nodes.push(ParsedProxyNode {
                        tag: group_tag.clone(),
                        protocol: "urltest".to_string(),
                        server: String::new(),
                        server_port: 0,
                        country: detect_country_code(&group_base),
                        raw_uri: format!("json:urltest|{group_base}"),
                        outbound_json: ut_obj,
                    });
                }
            }
            for item in &planned {
                if !in_balancer_orig.contains(&item.orig_tag)
                    && !detour_deps.contains(&item.orig_tag)
                {
                    continue;
                }
                if let Some(mut ob_val) =
                    convert_xray_outbound_to_singbox(&item.outbound, &item.unique_tag)
                {
                    if let Some(d) = item.detour_orig.as_deref().and_then(|k| tag_map.get(k))
                        && let Some(m) = ob_val.as_object_mut()
                    {
                        m.set_val("detour", json!(d));
                    }
                    let otype = ob_val
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let server = ob_val
                        .get("server")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let server_port = ob_val
                        .get("server_port")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as u16;
                    let group_lbl = member_group_label
                        .get(&item.orig_tag)
                        .map(String::as_str)
                        .unwrap_or(&display_name);
                    let mut cc = detect_country_code(&item.unique_tag);
                    if cc.is_empty() && !group_lbl.is_empty() {
                        cc = detect_country_code(group_lbl);
                    }
                    nodes.push(ParsedProxyNode {
                        tag: item.unique_tag.clone(),
                        protocol: otype,
                        server,
                        server_port,
                        country: cc,
                        raw_uri: format!("json:hidden|{group_lbl}"),
                        outbound_json: ob_val,
                    });
                }
            }
        } else {
            let primary_idx = planned
                .iter()
                .position(|p| p.orig_tag == "proxy")
                .unwrap_or(0);
            let non_detour_count = planned
                .iter()
                .enumerate()
                .filter(|(idx, p)| *idx == primary_idx || !detour_deps.contains(&p.orig_tag))
                .count();
            if !display_name.is_empty() && non_detour_count == 1 {
                let old_unique = planned[primary_idx].unique_tag.clone();
                taken.remove(&old_unique);
                let new_unique = make_unique_tag(&display_name, &mut taken);
                let orig = planned[primary_idx].orig_tag.clone();
                planned[primary_idx].unique_tag = new_unique.clone();
                tag_map.insert(orig, new_unique);
            }
            for (idx, item) in planned.iter().enumerate() {
                let is_detour_only = idx != primary_idx && detour_deps.contains(&item.orig_tag);
                if let Some(mut ob_val) =
                    convert_xray_outbound_to_singbox(&item.outbound, &item.unique_tag)
                {
                    if let Some(d) = item.detour_orig.as_deref().and_then(|k| tag_map.get(k))
                        && let Some(m) = ob_val.as_object_mut()
                    {
                        m.set_val("detour", json!(d));
                    }
                    let otype = ob_val
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let server = ob_val
                        .get("server")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let server_port = ob_val
                        .get("server_port")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as u16;
                    let cc = detect_country_code(&item.unique_tag);
                    nodes.push(ParsedProxyNode {
                        tag: item.unique_tag.clone(),
                        protocol: otype,
                        server,
                        server_port,
                        country: cc,
                        raw_uri: if is_detour_only {
                            "json:hidden|detour".to_string()
                        } else {
                            "json:standalone".to_string()
                        },
                        outbound_json: ob_val,
                    });
                }
            }
        }
    }
    nodes
}

/// Return true if a bracketed or delimiter-separated server tag segment represents
/// dynamic account/traffic/expiry telemetry rather than static server identity.
pub fn is_dynamic_telemetry_segment(seg: &str) -> bool {
    const BYTE_UNITS: &[&str] = &[
        "b",
        "kb",
        "kib",
        "mb",
        "mib",
        "gb",
        "gib",
        "tb",
        "tib",
        "pb",
        "pib",
        "byte",
        "bytes",
        "б",
        "кб",
        "киб",
        "мб",
        "миб",
        "гб",
        "гиб",
        "тб",
        "тиб",
        "байт",
        "кбайт",
        "мбайт",
        "гбайт",
        "тбайт",
    ];
    const DURATION_UNITS: &[&str] = &[
        "d",
        "day",
        "days",
        "h",
        "hr",
        "hrs",
        "hour",
        "hours",
        "m",
        "min",
        "mins",
        "д",
        "дн",
        "дн.",
        "день",
        "дня",
        "дней",
        "ч",
        "час",
        "часа",
        "часов",
        "мин",
    ];
    const TELEMETRY_WORDS: &[&str] = &[
        "left",
        "rem",
        "remain",
        "remaining",
        "used",
        "free",
        "total",
        "limit",
        "quota",
        "traffic",
        "data",
        "usage",
        "balance",
        "bw",
        "of",
        "unlim",
        "unlimited",
        "inf",
        "exp",
        "expire",
        "expires",
        "until",
        "valid",
        "reset",
        "renew",
        "due",
        "days",
        "осталось",
        "остаток",
        "трафик",
        "из",
        "срок",
        "лимит",
        "доступно",
        "исп",
        "использовано",
        "безлимит",
        "до",
        "истекает",
        "сброс",
        "годен",
    ];
    const PROTECTED_TOKENS: &[&str] = &[
        "ipv4",
        "ipv6",
        "http",
        "https",
        "vless",
        "vmess",
        "trojan",
        "hysteria",
        "hysteria2",
        "tuic",
        "wireguard",
        "amnezia",
        "amneziawg",
        "awg",
        "shadowsocks",
        "shadowtls",
        "reality",
        "xhttp",
        "grpc",
        "ws",
        "tcp",
        "udp",
        "quic",
        "tls",
        "lte",
    ];
    const PROTECTED_SUBSTRINGS: &[&str] = &[
        "ipv4",
        "ipv6",
        "http",
        "vless",
        "vmess",
        "trojan",
        "hysteria",
        "tuic",
        "wireguard",
        "amnezia",
        "shadowsocks",
        "reality",
        "xhttp",
        "grpc",
        "quic",
    ];
    const DATE_PREFIXES: &[&str] = &[
        "valid until",
        "expires",
        "expire",
        "exp",
        "until",
        "valid",
        "истекает",
        "годен до",
        "до",
    ];

    let norm_owned = normalize_telemetry_text(seg);
    let mut norm = norm_owned.trim();
    while let Some(inner) = norm
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .or_else(|| norm.strip_prefix('(').and_then(|s| s.strip_suffix(')')))
    {
        norm = inner.trim();
    }
    if norm.is_empty() || norm.contains('#') {
        return false;
    }
    if ["bps", "bit", "бит", "/s", "/c", "/с", "/сек", "/sec"]
        .iter()
        .any(|s| norm.contains(s))
    {
        return false;
    }
    if PROTECTED_SUBSTRINGS.iter().any(|kw| norm.contains(kw)) {
        return false;
    }

    let mut date_candidate = norm;
    let mut had_date_prefix = false;
    for &pfx in DATE_PREFIXES {
        if let Some(after) = date_candidate.strip_prefix(pfx)
            && let Some(first) = after.chars().next()
            && matches!(first, ':' | ' ' | '\t')
        {
            date_candidate = after.trim_start_matches([':', ' ', '\t']).trim();
            had_date_prefix = true;
            break;
        }
    }
    if matches_iso_or_eu_telemetry_date(date_candidate, had_date_prefix) {
        return true;
    }

    let spaced: String = norm
        .chars()
        .map(|c| {
            if matches!(
                c,
                '/' | '|' | ':' | ';' | '+' | '(' | ')' | '[' | ']' | ',' | '-'
            ) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    if tokens.is_empty() {
        return false;
    }

    let mut has_value_unit = false;
    let mut has_telemetry_word = false;
    let mut has_percent = false;
    let mut prev_was_number = false;
    for &tok in &tokens {
        if PROTECTED_TOKENS.contains(&tok) {
            return false;
        }
        if let Some(has_pct) = is_telemetry_number_or_pct_token(tok) {
            if has_pct {
                has_percent = true;
                prev_was_number = false;
            } else {
                prev_was_number = true;
            }
            continue;
        }
        if tok == "%" && prev_was_number {
            has_percent = true;
            prev_was_number = false;
            continue;
        }
        if let Some((_, unit)) = split_leading_telemetry_number(tok) {
            if !BYTE_UNITS.contains(&unit) && !DURATION_UNITS.contains(&unit) {
                return false;
            }
            if tokens.len() == 1 && (tok == "2d" || tok == "3d") {
                return false;
            }
            has_value_unit = true;
            prev_was_number = false;
            continue;
        }
        if BYTE_UNITS.contains(&tok) || DURATION_UNITS.contains(&tok) {
            if prev_was_number {
                has_value_unit = true;
            }
            prev_was_number = false;
            continue;
        }
        if TELEMETRY_WORDS.contains(&tok) {
            has_telemetry_word = true;
            prev_was_number = false;
            continue;
        }
        return false;
    }

    has_value_unit || (has_telemetry_word && has_percent)
}

fn collapse_ascii_spaces_trim(s: &str) -> String {
    s.split([' ', '\t'])
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

/// Strip dynamic telemetry segments (quota, expiry, remaining days) from a node tag while
/// preserving static identifiers like `(#N)`, `(1)`, `[2D]`, `[10 Gbps]`, `vless`, and `Europe 1.1`.
pub fn strip_dynamic_server_telemetry(name: &str) -> String {
    let orig = name.trim();
    if orig.is_empty() {
        return String::new();
    }
    let bytes = orig.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0usize;
    let mut removed_bracket = false;

    while i < len {
        let b = bytes[i];
        if b == b'[' || b == b'(' {
            let close_b = if b == b'[' { b']' } else { b')' };
            let mut depth = 0usize;
            let mut close_idx: Option<usize> = None;
            let mut j = i;
            while j < len {
                if bytes[j] == b {
                    depth += 1;
                } else if bytes[j] == close_b {
                    depth -= 1;
                    if depth == 0 {
                        close_idx = Some(j);
                        break;
                    }
                }
                j += 1;
            }
            if let Some(cidx) = close_idx {
                let inner = &orig[i + 1..cidx];
                if is_dynamic_telemetry_segment(inner) {
                    removed_bracket = true;
                    i = cidx + 1;
                    continue;
                }
                out.push_str(&orig[i..=cidx]);
                i = cidx + 1;
                continue;
            }
        }
        if let Some(ch) = orig[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    out = collapse_ascii_spaces_trim(&out);
    if removed_bracket {
        for d_tail in [" |", " \u{2022}", " \u{2014}", " \u{2013}", " -"] {
            if out.len() > d_tail.len()
                && let Some(stripped) = out.strip_suffix(d_tail)
            {
                out = stripped.trim().to_string();
                break;
            }
        }
    }

    const DELIMITERS: &[&str] = &[" | ", " \u{2022} ", " \u{2014} ", " \u{2013} ", " - "];
    loop {
        let mut best: Option<(usize, &str)> = None;
        for &sep in DELIMITERS {
            if let Some(idx) = out.rfind(sep)
                && idx > 0
                && best.is_none_or(|(prev_idx, _)| idx > prev_idx)
            {
                best = Some((idx, sep));
            }
        }
        let Some((best_idx, best_sep)) = best else {
            break;
        };
        let tail = &out[best_idx + best_sep.len()..];
        if !is_dynamic_telemetry_segment(tail) {
            break;
        }
        out = out[..best_idx].trim().to_string();
    }

    out = collapse_ascii_spaces_trim(&out);
    if out.is_empty() {
        orig.to_string()
    } else {
        out
    }
}

fn strip_server_filter_type_suffix(raw: &str) -> &str {
    let trimmed = raw.trim();
    for (open, close) in [('(', ')'), ('[', ']')] {
        if let Some(after) = trimmed.strip_suffix(close)
            && let Some(idx) = after.rfind(open)
        {
            let suffix = after[idx + 1..].trim();
            let looks_like_proto = matches!(
                suffix.to_ascii_lowercase().as_str(),
                "vless"
                    | "vmess"
                    | "trojan"
                    | "ss"
                    | "shadowsocks"
                    | "hy2"
                    | "hysteria2"
                    | "tuic"
                    | "wg"
                    | "wireguard"
                    | "awg"
                    | "warp"
                    | "anytls"
                    | "naive"
                    | "mieru"
                    | "snell"
                    | "masque"
                    | "trusttunnel"
                    | "tewfai"
                    | "shadowtls"
                    | "openconnect"
                    | "openvpn"
                    | "fptn"
                    | "tor"
                    | "tailscale"
                    | "socks"
                    | "http"
            );
            if looks_like_proto {
                return after[..idx].trim();
            }
        }
    }
    trimmed
}

/// Compare a live server `tag` against a saved `filter` string, tolerating source prefix
/// variations and dynamic telemetry segments without collapsing numbered or protocol labels.
pub fn server_filter_name_matches(tag: &str, filter: &str, known_prefixes: &[String]) -> bool {
    let tag_trim = tag.trim();
    let flt_trim = filter.trim();
    if flt_trim.is_empty() || tag_trim.is_empty() {
        return false;
    }
    if tag_trim == flt_trim {
        return true;
    }
    let tag_unp = strip_node_tag_prefix(tag_trim, known_prefixes).trim();
    let flt_unp = strip_node_tag_prefix(flt_trim, known_prefixes).trim();
    if !tag_unp.is_empty() && tag_unp == flt_unp {
        return true;
    }

    let tag_canon = strip_dynamic_server_telemetry(tag_trim);
    let flt_canon = strip_dynamic_server_telemetry(flt_trim);
    if !tag_canon.is_empty() && (tag_canon == flt_trim || tag_canon == flt_canon) {
        return true;
    }
    let tag_unp_canon = strip_dynamic_server_telemetry(tag_unp);
    let flt_unp_canon = strip_dynamic_server_telemetry(flt_unp);
    if !tag_unp_canon.is_empty() && (tag_unp_canon == flt_unp || tag_unp_canon == flt_unp_canon) {
        return true;
    }

    let tag_notype = strip_server_filter_type_suffix(tag_unp);
    let flt_notype = strip_server_filter_type_suffix(flt_unp);
    !tag_notype.is_empty() && !flt_notype.is_empty() && tag_notype == flt_notype
}

fn tag_matches_keyword_or_telemetry(tag: &str, pattern: &str, known_prefixes: &[String]) -> bool {
    let pat_trim = pattern.trim();
    if pat_trim.is_empty() {
        return false;
    }
    if crate::simple_regex::regex_is_match(pat_trim, tag) {
        return true;
    }
    let tl = tag.to_lowercase();
    let pl = pat_trim.to_lowercase();
    if tl.contains(&pl) {
        return true;
    }
    let canon_pat = strip_dynamic_server_telemetry(pat_trim);
    if !canon_pat.is_empty() && canon_pat != pat_trim {
        return server_filter_name_matches(tag, pat_trim, known_prefixes);
    }
    false
}

/// Case-insensitive Unicode substring check matching `subscription_keyword_name_passes` from 1.8.x:
/// `exclude` rules always reject first; when `include` has non-empty entries, at least one must match.
pub(crate) fn subscription_keyword_passes(
    name: &str,
    include: &[String],
    exclude: &[String],
) -> bool {
    // Share-link fragments keep node names percent-encoded until the link is
    // decoded; keywords must match the readable name in either form.
    let decoded;
    let name_lc = if name.contains('%') {
        decoded = url_decode_percent(name);
        decoded.to_lowercase()
    } else {
        name.to_lowercase()
    };
    for kw in exclude {
        let k = kw.trim();
        if !k.is_empty() && name_lc.contains(&k.to_lowercase()) {
            return false;
        }
    }
    let mut has_include = false;
    for kw in include {
        let k = kw.trim();
        if k.is_empty() {
            continue;
        }
        has_include = true;
        if name_lc.contains(&k.to_lowercase()) {
            return true;
        }
    }
    !has_include
}

fn normalize_proxy_protocol(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "hy2" | "hysteria2" => "hysteria2".to_string(),
        "ss" | "shadowsocks" => "shadowsocks".to_string(),
        "wg" | "wireguard" => "wireguard".to_string(),
        "awg" | "amneziawg" => "amneziawg".to_string(),
        other => other.to_string(),
    }
}

fn passes_source_filters(src: &OutboundSource, tag: &str, country: &str, protocol: &str) -> bool {
    if !src.include_protocols.is_empty() {
        let norm_node = normalize_proxy_protocol(protocol);
        if norm_node.is_empty()
            || !src
                .include_protocols
                .iter()
                .any(|p| normalize_proxy_protocol(p) == norm_node)
        {
            return false;
        }
    }
    if !src.exclude_protocols.is_empty() {
        let norm_node = normalize_proxy_protocol(protocol);
        if !norm_node.is_empty()
            && src
                .exclude_protocols
                .iter()
                .any(|p| normalize_proxy_protocol(p) == norm_node)
        {
            return false;
        }
    }
    if !src.include_countries.is_empty()
        && !country.is_empty()
        && !src
            .include_countries
            .iter()
            .any(|c| c.eq_ignore_ascii_case(country))
    {
        return false;
    }
    if !src.exclude_countries.is_empty()
        && !country.is_empty()
        && src
            .exclude_countries
            .iter()
            .any(|c| c.eq_ignore_ascii_case(country))
    {
        return false;
    }
    if (!src.subscription_filter_include_keywords.is_empty()
        || !src.subscription_filter_exclude_keywords.is_empty())
        && !subscription_keyword_passes(
            tag,
            &src.subscription_filter_include_keywords,
            &src.subscription_filter_exclude_keywords,
        )
    {
        return false;
    }
    let src_prefixes: Vec<String> = if src.prefix_nodes && !src.node_prefix.trim().is_empty() {
        vec![src.node_prefix.trim().to_string()]
    } else {
        Vec::new()
    };
    if !src.filter_allow_regex.is_empty()
        && !tag_matches_keyword_or_telemetry(tag, &src.filter_allow_regex, &src_prefixes)
    {
        return false;
    }
    if !src.filter_deny_regex.is_empty()
        && tag_matches_keyword_or_telemetry(tag, &src.filter_deny_regex, &src_prefixes)
    {
        return false;
    }
    true
}

pub(crate) const DISCORD_VOICE_PORT_RANGES: &[&str] =
    &["5000:5020", "3478:3478", "19294:19344", "50000:65535"];
pub(crate) const DEFAULT_DISCORD_VOICE_SUBNETS_V4: &[&str] = &[
    // Cloudflare edge voice/media pools
    "104.16.0.0/12",
    "162.158.0.0/15",
    "172.64.0.0/13",
    // Google Cloud 34.x/35.x voice pools (UDP voice ports only; excludes AWS 34.192.0.0/10)
    "34.0.0.0/9",
    "34.128.0.0/11",
    "34.160.0.0/12",
    "34.176.0.0/13",
    "34.184.0.0/14",
    "35.184.0.0/13",
    "35.192.0.0/12",
    "35.208.0.0/12",
    "35.224.0.0/12",
    "35.240.0.0/13",
    "35.252.0.0/14",
];
pub(crate) const DISCORD_VOICE_SUBNET_V6: &str = "2606:4700::/32";
pub(crate) const DISCORD_DEDICATED_SUBNETS: &[&str] = &["162.159.128.0/20"];
pub(crate) const DEFAULT_TELEGRAM_SUBNETS: &[&str] = &[
    "5.28.192.0/18",
    "91.105.192.0/23",
    "91.108.4.0/22",
    "91.108.8.0/21",
    "91.108.16.0/21",
    "91.108.56.0/22",
    "95.161.64.0/20",
    "149.154.160.0/20",
    "185.76.151.0/24",
    "194.221.0.0/16",
    "2001:67c:4e8::/48",
    "2001:b28:f23c::/48",
    "2001:b28:f23d::/48",
    "2001:b28:f23f::/48",
    "2a0a:f280::/32",
];

fn strip_node_tag_prefix<'a>(tag: &'a str, known_prefixes: &[String]) -> &'a str {
    let mut t = tag.trim();
    if let Some(rest) = t.strip_prefix('[')
        && let Some((_, tail)) = rest.split_once(']')
    {
        t = tail.trim();
    }
    for prefix in known_prefixes {
        let p = prefix.trim();
        if !p.is_empty()
            && let Some(after) = t.strip_prefix(p)
            && after.starts_with(char::is_whitespace)
        {
            t = after.trim();
            break;
        }
    }
    t
}

fn server_tag_matches(tag: &str, filter: &str, known_prefixes: &[String]) -> bool {
    server_filter_name_matches(tag, filter, known_prefixes)
}

pub(crate) fn is_low_ram_device() -> bool {
    #[cfg(target_os = "linux")]
    {
        if let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") {
            for line in meminfo.lines() {
                if let Some(rest) = line.strip_prefix("MemTotal:") {
                    let kb: u64 = rest
                        .split_whitespace()
                        .next()
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    return kb > 0 && kb < 256 * 1024;
                }
            }
        }
    }
    false
}

pub fn resolve_tachyon_list_canonical_name(raw: &str, low_ram: bool) -> String {
    let lc = raw.trim().to_ascii_lowercase();
    match lc.as_str() {
        "russia_inside" => "russia_inside".to_string(),
        "russia_outside" => "russia_outside".to_string(),
        "roscomvpn_ru" => "ru_domains".to_string(),
        "runetfreedom_blocked" => "ru_blocked".to_string(),
        "runetfreedom_blocked_all" => {
            if low_ram {
                "ru_blocked".to_string()
            } else {
                "ru_blocked_all".to_string()
            }
        }
        "ru_blocked_all" if low_ram => "ru_blocked".to_string(),
        "antifilter_community" => "antifilter".to_string(),
        "roscomvpn_whitelist" => "ru_whitelist".to_string(),
        _ => lc,
    }
}

pub fn canonical_community_subnet_service(service: &str) -> &str {
    let key = service.trim();
    if key.eq_ignore_ascii_case("antifilter_community") {
        "antifilter"
    } else if key.eq_ignore_ascii_case("russia_inside") {
        "russia_inside"
    } else if key.eq_ignore_ascii_case("russia_outside") {
        "russia_outside"
    } else if key.eq_ignore_ascii_case("runetfreedom_blocked") {
        "ru_blocked"
    } else if key.eq_ignore_ascii_case("runetfreedom_blocked_all") {
        "ru_blocked_all"
    } else if key.eq_ignore_ascii_case("roscomvpn_whitelist") {
        "ru_whitelist"
    } else if key.eq_ignore_ascii_case("roscomvpn_ru") {
        "ru_domains"
    } else {
        key
    }
}

pub fn community_service_has_subnet_list(service: &str) -> bool {
    let canonical = canonical_community_subnet_service(service).to_ascii_lowercase();
    matches!(
        canonical.as_str(),
        "twitter"
            | "meta"
            | "discord"
            | "roblox"
            | "telegram"
            | "cloudflare"
            | "hetzner"
            | "ovh"
            | "digitalocean"
            | "cloudfront"
            | "aws"
            | "gcp"
            | "akamai"
            | "google_meet"
            | "zoom_teams"
            | "discord_voice"
            | "callofduty"
            | "game_backends"
            | "cs2_dota2"
            | "playstation"
            | "doh_dot_dns"
            | "vps_clouds"
            | "et_spamhaus_block"
            | "hagezi_tif_ip_block"
            | "botnet_attackers_ip_block"
            | "antifilter"
            | "refilter"
            | "ru_blocked"
            | "ru_blocked_all"
            | "ru_domains"
            | "ru_whitelist"
            | "fastly"
            | "games_all"
            | "geoip_cn"
            | "geoip_ru"
            | "geoip_us"
            | "netflix"
            | "origin"
            | "pubg"
            | "tor"
    )
}

pub fn community_subnet_url(service: &str) -> Option<String> {
    if !community_service_has_subnet_list(service) {
        return None;
    }
    let canonical = canonical_community_subnet_service(service).to_ascii_lowercase();
    let base = std::env::var("TACHYON_LISTS_SUBNETS_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            "https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/subnets"
                .to_string()
        });
    Some(format!("{}/{canonical}.lst", base.trim_end_matches('/')))
}

pub fn is_remote_ruleset_url(token: &str) -> bool {
    let t = token.trim();
    let lc = t.to_ascii_lowercase();
    !t.chars().any(char::is_whitespace) && (lc.starts_with("http://") || lc.starts_with("https://"))
}

pub fn is_local_ruleset_path(token: &str) -> bool {
    let t = token.trim();
    if t.is_empty() || is_remote_ruleset_url(t) || t.contains("://") {
        return false;
    }
    let bytes = t.as_bytes();
    let has_win_drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'/' || bytes[2] == b'\\');
    if t.starts_with('/')
        || t.starts_with("./")
        || t.starts_with("../")
        || t.starts_with("~/")
        || t.starts_with('\\')
        || t.starts_with(".\\")
        || t.starts_with("..\\")
        || has_win_drive
        || t.contains('/')
        || t.contains('\\')
    {
        return true;
    }
    if t.contains(':') {
        return false;
    }
    let last_seg = t.rsplit(['/', '\\']).next().unwrap_or(t);
    if let Some((stem, ext)) = last_seg.rsplit_once('.')
        && !stem.is_empty()
        && !ext.is_empty()
        && ext.chars().all(|c| c.is_ascii_alphanumeric())
    {
        let ext_lc = ext.to_ascii_lowercase();
        return !t.chars().any(char::is_whitespace)
            || matches!(
                ext_lc.as_str(),
                "json" | "srs" | "trs" | "tsr" | "txt" | "lst" | "adblock" | "hosts"
            );
    }
    false
}

pub fn is_community_list_token(token: &str) -> bool {
    let t = token.trim();
    !t.is_empty()
        && !is_remote_ruleset_url(t)
        && !is_local_ruleset_path(t)
        && !t.chars().any(char::is_whitespace)
        && !t.contains(':')
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

pub fn parse_valid_cidr_list(raw: &str) -> Vec<String> {
    let mut cidrs = Vec::new();
    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(cidr) = parse_valid_cidr_token(line) {
            cidrs.push(cidr);
        }
    }
    cidrs
}

pub(crate) fn parse_valid_cidr_token(raw: &str) -> Option<String> {
    let tok = raw.trim();
    if tok.is_empty() {
        return None;
    }
    if let Some((ip_part, prefix_part)) = tok.split_once('/') {
        let p: u8 = prefix_part.trim().parse().ok()?;
        let ip_clean = ip_part.trim();
        if ip_clean.parse::<std::net::Ipv4Addr>().is_ok() && p <= 32 {
            return Some(format!("{ip_clean}/{p}"));
        }
        if ip_clean.parse::<std::net::Ipv6Addr>().is_ok() && p <= 128 {
            return Some(format!("{ip_clean}/{p}"));
        }
        return None;
    }
    if let Ok(v4) = tok.parse::<std::net::Ipv4Addr>() {
        return Some(format!("{v4}/32"));
    }
    if let Ok(v6) = tok.parse::<std::net::Ipv6Addr>() {
        return Some(format!("{v6}/128"));
    }
    None
}

pub(crate) fn resolve_device_targets_with_tables(
    items: &[String],
    arp_content: &str,
    leases_content: &str,
) -> Vec<String> {
    let has_mac = items.iter().any(|s| crate::store::is_mac_address(s));
    let mut mac_to_ips: HashMap<String, Vec<String>> = HashMap::new();
    if has_mac {
        for line in arp_content.lines().skip(1) {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() >= 4
                && cols[2] != "0x0"
                && let Some(mac) = crate::store::normalize_lladdr(cols[3])
                && mac != "00:00:00:00:00:00"
                && let Ok(v4) = cols[0].parse::<std::net::Ipv4Addr>()
            {
                let cidr = format!("{v4}/32");
                let entry = mac_to_ips.entry(mac).or_default();
                if !entry.contains(&cidr) {
                    entry.push(cidr);
                }
            }
        }
        for line in leases_content.lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() >= 3
                && let Some(mac) = crate::store::normalize_lladdr(cols[1])
                && let Ok(v4) = cols[2].parse::<std::net::Ipv4Addr>()
            {
                let cidr = format!("{v4}/32");
                let entry = mac_to_ips.entry(mac).or_default();
                if !entry.contains(&cidr) {
                    entry.push(cidr);
                }
            }
        }
    }

    let mut out = Vec::new();
    for raw in items {
        let tok = raw.trim();
        if let Some(mac) = crate::store::normalize_lladdr(tok) {
            if let Some(ips) = mac_to_ips.get(&mac) {
                for cidr in ips {
                    if !out.contains(cidr) {
                        out.push(cidr.clone());
                    }
                }
            }
        } else if let Some(cidr) = parse_valid_cidr_token(tok)
            && !out.contains(&cidr)
        {
            out.push(cidr);
        }
    }
    out.sort();
    out.dedup();
    out
}

pub(crate) fn resolve_device_targets_to_cidrs(items: &[String]) -> Vec<String> {
    let has_mac = items.iter().any(|s| crate::store::is_mac_address(s));
    if !has_mac {
        return resolve_device_targets_with_tables(items, "", "");
    }
    let arp = std::fs::read_to_string("/proc/net/arp").unwrap_or_default();
    let leases = std::fs::read_to_string("/tmp/dhcp.leases").unwrap_or_default();
    resolve_device_targets_with_tables(items, &arp, &leases)
}

/// Compile the complete `/etc/tachyon-core/config.json` document from `RouterStoreData`.
pub fn parse_system_ntp_domains(content: &str) -> Vec<String> {
    let mut domains = Vec::new();
    let mut in_timeserver = false;
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(kw) = parts.next() else {
            continue;
        };
        if kw == "config" {
            let sec_type = parts
                .next()
                .map(|s| s.trim_matches(['\'', '"']))
                .unwrap_or("");
            in_timeserver = sec_type == "timeserver";
            continue;
        }
        if !in_timeserver || (kw != "list" && kw != "option") {
            continue;
        }
        let Some(opt_name) = parts.next().map(|s| s.trim_matches(['\'', '"'])) else {
            continue;
        };
        if opt_name != "server" {
            continue;
        }
        let Some(raw_val) = parts.next() else {
            continue;
        };
        let host = raw_val
            .trim_matches(['\'', '"'])
            .split(':')
            .next()
            .unwrap_or("")
            .trim()
            .trim_end_matches('.');
        if host.is_empty() || !host.contains('.') || host.parse::<std::net::IpAddr>().is_ok() {
            continue;
        }
        let lower = host.to_ascii_lowercase();
        if !domains.iter().any(|existing| existing == &lower) {
            domains.push(lower);
        }
    }
    domains
}

fn collect_system_ntp_domains() -> Vec<String> {
    std::fs::read_to_string("/etc/config/system")
        .map(|content| parse_system_ntp_domains(&content))
        .unwrap_or_default()
}

fn allocate_loopback_port(preferred: u16, used_ports: &mut HashSet<u16>) -> u16 {
    for p in (preferred..=u16::MAX).chain(1024..preferred) {
        if used_ports.insert(p) {
            return p;
        }
    }
    preferred
}

fn sanitize_iface_token(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 32 {
        return None;
    }
    if trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn primary_lan_interface(store: &RouterStoreData) -> String {
    for raw in &store.settings.source_network_interfaces {
        let Some(clean) = sanitize_iface_token(raw) else {
            continue;
        };
        let lower = clean.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "lo" | "wan" | "wan6" | "tailscale0" | "fptn0"
        ) || lower.starts_with("tun-fptn")
        {
            continue;
        }
        return clean;
    }
    crate::platform::detect_default_lan_iface()
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_ip_addr_cidrs(raw: &str, ipv6_active: bool) -> Vec<String> {
    let mut cidrs = Vec::new();
    for line in raw.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        for (i, tok) in tokens.iter().enumerate() {
            let cidr_tok = match *tok {
                "inet" => tokens.get(i + 1).copied(),
                "inet6" if ipv6_active => tokens.get(i + 1).copied(),
                _ => None,
            };
            let Some(cand) = cidr_tok else {
                continue;
            };
            if cand.starts_with("fe80:") || cand == "::1/128" || cand.starts_with("127.") {
                continue;
            }
            if let Some(masked) = crate::store::mask_cidr(cand) {
                push_unique_str(&mut cidrs, &masked);
            }
        }
    }
    cidrs
}

fn is_private_lan_routable_v4(ip: std::net::Ipv4Addr) -> bool {
    let oct = ip.octets();
    // RFC 1918 private networks only; explicitly exclude loopback, link-local,
    // Tailscale CGNAT (100.64.0.0/10), FakeIP (198.18.0.0/15), and public space.
    oct[0] == 10
        || (oct[0] == 172 && (16..=31).contains(&oct[1]))
        || (oct[0] == 192 && oct[1] == 168)
}

fn is_private_lan_routable_v6(ip: std::net::Ipv6Addr) -> bool {
    let seg = ip.segments();
    // ULA fc00::/7 excluding Tailscale's fd7a:115c:a1e0::/48 range.
    (seg[0] & 0xfe00) == 0xfc00 && !(seg[0] == 0xfd7a && seg[1] == 0x115c && seg[2] == 0xa1e0)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_ip_route_lan_cidrs(raw: &str, ipv6_active: bool) -> Vec<String> {
    let mut cidrs = Vec::new();
    for line in raw.lines() {
        let mut tokens = line.split_whitespace();
        let Some(mut first) = tokens.next() else {
            continue;
        };
        if first == "unicast" {
            let Some(next) = tokens.next() else {
                continue;
            };
            first = next;
        }
        if matches!(
            first,
            "default"
                | "unreachable"
                | "blackhole"
                | "prohibit"
                | "throw"
                | "local"
                | "broadcast"
                | "multicast"
                | "anycast"
                | "nat"
        ) {
            continue;
        }
        let (addr_str, pfx_opt) = match first.split_once('/') {
            Some((a, p)) => match p.parse::<u8>() {
                Ok(n) => (a, Some(n)),
                Err(_) => continue,
            },
            None => (first, None),
        };
        let Ok(ip) = addr_str.parse::<std::net::IpAddr>() else {
            continue;
        };
        let cand = match ip {
            std::net::IpAddr::V4(v4) => {
                let pfx = pfx_opt.unwrap_or(32);
                if !(8..=32).contains(&pfx) || !is_private_lan_routable_v4(v4) {
                    continue;
                }
                format!("{v4}/{pfx}")
            }
            std::net::IpAddr::V6(v6) => {
                if !ipv6_active {
                    continue;
                }
                let pfx = pfx_opt.unwrap_or(128);
                if !(7..=128).contains(&pfx) || !is_private_lan_routable_v6(v6) {
                    continue;
                }
                format!("{v6}/{pfx}")
            }
        };
        if let Some(masked) = crate::store::mask_cidr(&cand) {
            push_unique_str(&mut cidrs, &masked);
        }
    }
    cidrs
}

fn detect_lan_interface_cidrs(lan_iface: &str, ipv6_active: bool) -> Vec<String> {
    if lan_iface.trim().is_empty() {
        return Vec::new();
    }
    #[cfg(target_os = "linux")]
    {
        let mut cidrs = match crate::net_stack::std_ip_command()
            .args(["-o", "addr", "show", "dev", lan_iface])
            .output()
        {
            Ok(res) if res.status.success() => {
                let raw = String::from_utf8_lossy(&res.stdout);
                parse_ip_addr_cidrs(&raw, ipv6_active)
            }
            _ => Vec::new(),
        };
        // Include static/gateway private subnets routed via `lan_iface` (e.g. a second
        // router subnet `192.168.1.0/24 via 192.168.10.186 dev br-lan`, issue #852).
        if let Ok(res) = crate::net_stack::std_ip_command()
            .args(["-4", "-o", "route", "show", "dev", lan_iface])
            .output()
            && res.status.success()
        {
            let raw = String::from_utf8_lossy(&res.stdout);
            for cidr in parse_ip_route_lan_cidrs(&raw, false) {
                push_unique_str(&mut cidrs, &cidr);
            }
        }
        if ipv6_active
            && let Ok(res) = crate::net_stack::std_ip_command()
                .args(["-6", "-o", "route", "show", "dev", lan_iface])
                .output()
            && res.status.success()
        {
            let raw = String::from_utf8_lossy(&res.stdout);
            for cidr in parse_ip_route_lan_cidrs(&raw, true) {
                push_unique_str(&mut cidrs, &cidr);
            }
        }
        cidrs
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = ipv6_active;
        Vec::new()
    }
}

fn normalize_source_inbound_tag(raw: &str) -> String {
    let id = raw.trim();
    if id.starts_with("srv-") {
        id.to_string()
    } else if let Some(rest) = id
        .strip_prefix("server-")
        .and_then(|s| s.strip_suffix("-in-inner"))
        .filter(|s| !s.is_empty())
    {
        format!("srv-{rest}-inner")
    } else if let Some(rest) = id
        .strip_prefix("server-")
        .and_then(|s| s.strip_suffix("-in"))
        .filter(|s| !s.is_empty())
    {
        format!("srv-{rest}")
    } else {
        format!("srv-{id}")
    }
}

#[cfg(feature = "server-inbounds")]
fn server_effective_inbound_tag(srv: &InboundServer) -> String {
    if srv.protocol == "shadowtls" && srv.shadowtls_detour.trim().is_empty() {
        format!("srv-{}-inner", srv.id)
    } else {
        format!("srv-{}", srv.id)
    }
}

#[cfg(feature = "server-inbounds")]
fn server_effective_inbound_tags(srv: &InboundServer) -> Vec<String> {
    if srv.protocol == "json_inbound" && !srv.inbound_json.trim().is_empty() {
        let mut tags = Vec::new();
        if let Ok(parsed) = serde_json::from_str::<Value>(&srv.inbound_json) {
            match parsed {
                Value::Object(obj) => {
                    if let Some(tag) = obj
                        .get("tag")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        tags.push(tag.to_string());
                    }
                }
                Value::Array(arr) => {
                    for item in arr {
                        if let Some(tag) = item
                            .get("tag")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            push_unique_str(&mut tags, tag);
                        }
                    }
                }
                _ => {}
            }
        }
        if !tags.is_empty() {
            return tags;
        }
    }
    vec![server_effective_inbound_tag(srv)]
}

fn normalize_anycast_domain_token(raw: &str) -> Option<String> {
    let clean = raw
        .trim()
        .trim_start_matches('.')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if clean.is_empty()
        || clean.len() > 253
        || !clean.contains('.')
        || clean.parse::<std::net::IpAddr>().is_ok()
    {
        return None;
    }
    if clean
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        Some(clean)
    } else {
        None
    }
}

pub(crate) fn parse_anycast_ip_override(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.split('#').next().unwrap_or("").trim();
    if trimmed.is_empty() {
        return None;
    }
    let (left, right) = if let Some((a, b)) = trimmed.split_once('=') {
        (a.trim(), b.trim())
    } else {
        let mut parts = trimmed.split_whitespace();
        let a = parts.next()?;
        let b = parts.next()?;
        if parts.next().is_some() {
            return None;
        }
        (a, b)
    };
    if let Ok(ip) = right.parse::<std::net::IpAddr>() {
        let dom = normalize_anycast_domain_token(left)?;
        return Some((dom, ip.to_string()));
    }
    if let Ok(ip) = left.parse::<std::net::IpAddr>() {
        let dom = normalize_anycast_domain_token(right)?;
        return Some((dom, ip.to_string()));
    }
    None
}

fn format_single_host_cidr(ip: &str) -> String {
    if ip.contains(':') {
        format!("{ip}/128")
    } else {
        format!("{ip}/32")
    }
}

fn build_excluded_protocol_subrules(excluded: &[String]) -> Vec<Value> {
    if excluded.is_empty() {
        return Vec::new();
    }
    let mut l4_nets: Vec<String> = Vec::new();
    let mut l7_protos: Vec<String> = Vec::new();
    for raw in excluded {
        let lp = raw.trim().to_ascii_lowercase();
        if matches!(lp.as_str(), "tcp" | "udp" | "icmp") {
            if !l4_nets.contains(&lp) {
                l4_nets.push(lp);
            }
        } else if !lp.is_empty() && !l7_protos.contains(&lp) {
            l7_protos.push(lp);
        }
    }
    let mut subs = Vec::new();
    if !l4_nets.is_empty() {
        subs.push(json!({ "invert": true, "network": l4_nets }));
    }
    if !l7_protos.is_empty() {
        subs.push(json!({ "invert": true, "protocol": l7_protos }));
    }
    subs
}

fn punycode_encode_label(label: &str) -> Option<String> {
    const BASE: u32 = 36;
    const TMIN: u32 = 1;
    const TMAX: u32 = 26;
    const SKEW: u32 = 38;
    const DAMP: u32 = 700;
    const INITIAL_BIAS: u32 = 72;
    const INITIAL_N: u32 = 128;

    fn encode_digit(d: u32) -> char {
        if d < 26 {
            (b'a' + d as u8) as char
        } else {
            (b'0' + (d - 26) as u8) as char
        }
    }

    fn adapt(mut delta: u32, numpoints: u32, firsttime: bool) -> u32 {
        delta = if firsttime { delta / DAMP } else { delta / 2 };
        delta += delta / numpoints;
        let mut k = 0;
        while delta > ((BASE - TMIN) * TMAX) / 2 {
            delta /= BASE - TMIN;
            k += BASE;
        }
        k + (((BASE - TMIN + 1) * delta) / (delta + SKEW))
    }

    let lowered: Vec<u32> = label.to_lowercase().chars().map(|c| c as u32).collect();
    if lowered.is_empty() || lowered.iter().all(|&cp| cp < 128) {
        return None;
    }

    let mut out = String::from("xn--");
    let mut basic_count: u32 = 0;
    for &cp in &lowered {
        if cp < 128 {
            out.push(char::from(cp as u8));
            basic_count += 1;
        }
    }
    if basic_count > 0 {
        out.push('-');
    }

    let total = lowered.len() as u32;
    let mut handled = basic_count;
    let mut n = INITIAL_N;
    let mut delta: u32 = 0;
    let mut bias = INITIAL_BIAS;

    while handled < total {
        let Some(m) = lowered.iter().copied().filter(|&cp| cp >= n).min() else {
            break;
        };
        delta = delta.checked_add((m - n).checked_mul(handled + 1)?)?;
        n = m;
        for &cp in &lowered {
            if cp < n {
                delta = delta.checked_add(1)?;
            } else if cp == n {
                let mut q = delta;
                let mut k = BASE;
                loop {
                    let t = if k <= bias {
                        TMIN
                    } else if k >= bias + TMAX {
                        TMAX
                    } else {
                        k - bias
                    };
                    if q < t {
                        break;
                    }
                    let digit = t + (q - t) % (BASE - t);
                    out.push(encode_digit(digit));
                    q = (q - t) / (BASE - t);
                    k += BASE;
                }
                out.push(encode_digit(q));
                bias = adapt(delta, handled + 1, handled == basic_count);
                delta = 0;
                handled += 1;
            }
        }
        delta = delta.checked_add(1)?;
        n = n.checked_add(1)?;
    }
    Some(out)
}

pub(crate) fn normalize_domain_ascii(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.parse::<std::net::IpAddr>().is_ok() {
        return trimmed.to_string();
    }
    let (prefix, host) = if let Some(rest) = trimmed.strip_prefix("*.") {
        ("*.", rest)
    } else if let Some(rest) = trimmed.strip_prefix('.') {
        (".", rest)
    } else {
        ("", trimmed)
    };
    if host.is_ascii() {
        return trimmed.to_ascii_lowercase();
    }
    let converted: Vec<String> = host
        .split('.')
        .map(|lbl| {
            if lbl.is_ascii() {
                lbl.to_ascii_lowercase()
            } else {
                punycode_encode_label(lbl).unwrap_or_else(|| lbl.to_lowercase())
            }
        })
        .collect();
    format!("{prefix}{}", converted.join("."))
}

fn build_excluded_domain_subrules(excluded: &[String]) -> Vec<Value> {
    if excluded.is_empty() {
        return Vec::new();
    }
    let mut exact: Vec<String> = Vec::new();
    let mut suffix: Vec<String> = Vec::new();
    let mut keyword: Vec<String> = Vec::new();
    let mut regex: Vec<String> = Vec::new();
    let push_uniq = |dst: &mut Vec<String>, raw: &str, lowercase: bool| {
        let mut s = raw.trim().to_string();
        if s.is_empty() {
            return;
        }
        if lowercase {
            s.make_ascii_lowercase();
        }
        if !dst.contains(&s) {
            dst.push(s);
        }
    };
    for raw in excluded {
        for line in raw.lines() {
            let trimmed = line.split('#').next().unwrap_or("").trim();
            if trimmed.is_empty() || trimmed.starts_with("//") {
                continue;
            }
            for tok in trimmed.split([',', ' ', '\t']) {
                let t = tok.trim();
                if t.is_empty() {
                    continue;
                }
                let lower = t.to_ascii_lowercase();
                if lower.starts_with("full:") {
                    let norm = normalize_domain_ascii(&t[5..]);
                    push_uniq(&mut exact, &norm, true);
                } else if lower.starts_with("domain:") {
                    let norm = normalize_domain_ascii(&t[7..]);
                    push_uniq(&mut suffix, &norm, true);
                } else if lower.starts_with("domain_suffix:") {
                    let norm = normalize_domain_ascii(&t[14..]);
                    push_uniq(&mut suffix, &norm, true);
                } else if lower.starts_with("keyword:") {
                    push_uniq(&mut keyword, &t[8..], true);
                } else if lower.starts_with("domain_keyword:") {
                    push_uniq(&mut keyword, &t[15..], true);
                } else if lower.starts_with("regex:") {
                    push_uniq(&mut regex, &t[6..], false);
                } else if lower.starts_with("domain_regex:") {
                    push_uniq(&mut regex, &t[13..], false);
                } else if let Some(rest) = t.strip_prefix("*.") {
                    let norm = normalize_domain_ascii(rest);
                    push_uniq(&mut suffix, &norm, true);
                } else if let Some(rest) = t.strip_prefix('.') {
                    let norm = normalize_domain_ascii(rest);
                    push_uniq(&mut suffix, &norm, true);
                } else {
                    let norm = normalize_domain_ascii(t);
                    push_uniq(&mut suffix, &norm, true);
                }
            }
        }
    }
    let mut sub = Map::new();
    sub.set_bool("invert", true);
    if !exact.is_empty() {
        sub.set_val("domain", json!(exact));
    }
    if !suffix.is_empty() {
        sub.set_val("domain_suffix", json!(suffix));
    }
    if !keyword.is_empty() {
        sub.set_val("domain_keyword", json!(keyword));
    }
    if !regex.is_empty() {
        sub.set_val("domain_regex", json!(regex));
    }
    if sub.len() > 1 {
        vec![Value::Object(sub)]
    } else {
        Vec::new()
    }
}

fn build_excluded_source_ip_subrules(excluded: &[String], enable_ipv6: bool) -> Vec<Value> {
    if excluded.is_empty() {
        return Vec::new();
    }
    let mut cidrs = resolve_device_targets_to_cidrs(excluded);
    if !enable_ipv6 {
        cidrs.retain(|s| !s.contains(':'));
    }
    if cidrs.is_empty() {
        Vec::new()
    } else {
        vec![json!({ "source_ip_cidr": cidrs, "invert": true })]
    }
}

fn build_excluded_subnet_subrules(excluded: &[String], enable_ipv6: bool) -> Vec<Value> {
    if excluded.is_empty() {
        return Vec::new();
    }
    let mut filtered = Vec::new();
    for raw in excluded {
        let Some(cidr) = parse_valid_cidr_token(raw) else {
            continue;
        };
        if !enable_ipv6 && cidr.contains(':') {
            continue;
        }
        push_unique_str(&mut filtered, &cidr);
    }
    if filtered.is_empty() {
        Vec::new()
    } else {
        vec![json!({ "ip_cidr": filtered, "invert": true })]
    }
}

fn build_excluded_port_subrules(excluded: &[String]) -> Vec<Value> {
    if excluded.is_empty() {
        return Vec::new();
    }
    let mut pr = Map::new();
    insert_port_matchers(&mut pr, excluded, "port", "port_range");
    if pr.is_empty() {
        Vec::new()
    } else {
        pr.set_bool("invert", true);
        vec![Value::Object(pr)]
    }
}

const RULE_ACTION_KEYS: &[&str] = &[
    "outbound",
    "action",
    "server",
    "rcode",
    "rewrite_ttl",
    "client_subnet",
    "disable_cache",
    "disable_optimistic_cache",
    "timeout",
    "method",
    "no_drop",
    "strategy",
    "answer",
    "ns",
];

fn extract_fail_closed_subrules_from_rule(rule: Value, out: &mut Vec<Value>) {
    let Some(mut obj) = rule.as_object().cloned() else {
        return;
    };
    if obj.get("action").and_then(Value::as_str) == Some("resolve") {
        return;
    }
    obj.remove("outbound");
    obj.remove("action");
    if obj.get("type").and_then(Value::as_str) == Some("logical") {
        obj.set_bool("invert", true);
        if obj.len() > 1 {
            out.push(Value::Object(obj));
        }
        return;
    }
    let mut qualifiers = Map::new();
    for qk in [
        "source_ip_cidr",
        "source_mac_address",
        "source_hostname",
        "port",
        "port_range",
        "source_port",
        "source_port_range",
        "protocol",
        "network",
        "ip_version",
        "time_window",
        "interface_address",
        "ipv4_interface_address",
        "ipv6_interface_address",
        "dscp",
    ] {
        if let Some(v) = obj.remove(qk) {
            qualifiers.insert(qk.to_string(), v);
        }
    }
    let push_class = |out: &mut Vec<Value>, extra: Map<String, Value>| {
        let mut sub = Map::new();
        sub.set_bool("invert", true);
        for (k, v) in &qualifiers {
            sub.insert(k.clone(), v.clone());
        }
        for (k, v) in extra {
            sub.insert(k, v);
        }
        if sub.len() > 1 {
            out.push(Value::Object(sub));
        }
    };
    let mut dom_extra = Map::new();
    for dk in ["domain", "domain_suffix", "domain_keyword", "domain_regex"] {
        if let Some(v) = obj.remove(dk) {
            dom_extra.insert(dk.to_string(), v);
        }
    }
    let had_dom = !dom_extra.is_empty();
    if had_dom {
        push_class(out, dom_extra);
    }
    let mut rs_extra = Map::new();
    if let Some(v) = obj.remove("rule_set") {
        rs_extra.insert("rule_set".into(), v);
    }
    let had_rs = !rs_extra.is_empty();
    if had_rs {
        push_class(out, rs_extra);
    }
    let mut ip_extra = Map::new();
    if let Some(v) = obj.remove("ip_cidr") {
        ip_extra.insert("ip_cidr".into(), v);
    }
    let had_ip = !ip_extra.is_empty();
    if had_ip {
        push_class(out, ip_extra);
    }
    if !had_dom && !had_rs && !had_ip && !qualifiers.is_empty() {
        push_class(out, Map::new());
    }
}

#[allow(clippy::too_many_arguments)]
fn build_fail_closed_dns_exclusion_subrules(
    store: &RouterStoreData,
    skip_section_id: &str,
    cond_map: &HashMap<&str, &TrafficCondition>,
    rule_sets: &mut Vec<Value>,
    seen_rule_sets: &mut HashMap<String, bool>,
    ipv6_active: bool,
    resolve_dns_server: Option<&str>,
    outbounds: &mut [Value],
) -> Vec<Value> {
    let mut subs = Vec::new();
    for other in store.sections.iter().filter(|s| s.enabled) {
        if other.id == skip_section_id
            || !crate::store::is_fail_closed_section(other)
            || is_section_bypass_or_direct(other)
            || matches!(
                other.action.trim().to_ascii_lowercase().as_str(),
                "dns" | "block" | "reject" | "hosts"
            )
            || matches!(
                other.connection_type.trim().to_ascii_lowercase().as_str(),
                "dns" | "block" | "reject" | "hosts"
            )
        {
            continue;
        }
        if !other.fully_routed_ips.is_empty() {
            let mut cidrs = resolve_device_targets_to_cidrs(&other.fully_routed_ips);
            if !ipv6_active {
                cidrs.retain(|s| !s.contains(':'));
            }
            if !cidrs.is_empty() {
                subs.push(json!({ "source_ip_cidr": cidrs, "invert": true }));
            }
        }
        for cref in &other.condition_refs {
            if let Some(cond) = cond_map.get(cref.as_str()).copied()
                && cond.enabled
            {
                for r in build_condition_rules(
                    cond,
                    cond_map,
                    "fc-tmp",
                    &store.settings.rulesets_dir,
                    &store.settings.github_mirror,
                    rule_sets,
                    seen_rule_sets,
                    ipv6_active,
                    false,
                    resolve_dns_server,
                    false,
                    outbounds,
                ) {
                    extract_fail_closed_subrules_from_rule(r, &mut subs);
                }
            }
        }
        let synthetic = TrafficCondition {
            id: format!("fc-inline-{}", other.id),
            enabled: true,
            name: other.label.clone(),
            condition_type: "atomic".to_string(),
            community_lists: other.community_lists.clone(),
            community_subnets: other.community_subnets,
            rule_set: other.rule_set_urls.clone(),
            rule_set_with_subnets: other.rule_set_with_subnets.clone(),
            domain_ip_lists: other.domain_ip_lists.clone(),
            domains: other.domains.clone(),
            user_domains: other.user_domains.clone(),
            user_subnets: other.user_subnets.clone(),
            geoip_codes: other.geoip_codes.clone(),
            geoip_mode: other.geoip_mode.clone(),
            geosite_codes: other.geosite_codes.clone(),
            client_ips: other.source_ip_cidr.clone(),
            source_macs: other.source_macs.clone(),
            ports: other.ports.clone(),
            source_ports: other.source_ports.clone(),
            protocol: other.protocol.clone(),
            dscp: other.dscp.clone(),
            ..Default::default()
        };
        for r in build_condition_rules(
            &synthetic,
            cond_map,
            "fc-tmp",
            &store.settings.rulesets_dir,
            &store.settings.github_mirror,
            rule_sets,
            seen_rule_sets,
            ipv6_active,
            false,
            resolve_dns_server,
            false,
            outbounds,
        ) {
            extract_fail_closed_subrules_from_rule(r, &mut subs);
        }
    }
    subs
}

fn wrap_rule_with_inverted_subrules(
    mut rule: Value,
    exc_dom_subs: &[Value],
    exc_proto_subs: &[Value],
) -> Value {
    let is_resolve = rule.get("action").and_then(Value::as_str) == Some("resolve");
    let effective_proto = if is_resolve { &[][..] } else { exc_proto_subs };
    if exc_dom_subs.is_empty() && effective_proto.is_empty() {
        return rule;
    }
    let Some(obj) = rule.as_object_mut() else {
        return rule;
    };
    let saved_actions: Vec<(&str, Value)> = RULE_ACTION_KEYS
        .iter()
        .filter_map(|&k| obj.remove(k).map(|v| (k, v)))
        .collect();
    let is_logical_and = obj.get("type").and_then(Value::as_str) == Some("logical")
        && obj.get("mode").and_then(Value::as_str) == Some("and")
        && !obj.get("invert").and_then(Value::as_bool).unwrap_or(false)
        && obj.get("rules").is_some_and(Value::is_array);
    if is_logical_and {
        if let Some(arr) = obj.get_mut("rules").and_then(Value::as_array_mut) {
            for sub in exc_dom_subs.iter().chain(effective_proto.iter()) {
                if !arr.contains(sub) {
                    arr.push(sub.clone());
                }
            }
        }
        for (k, v) in saved_actions {
            obj.insert(k.to_string(), v);
        }
        return rule;
    }

    let mut sub_rules: Vec<Value> = Vec::new();
    if !obj.is_empty() {
        sub_rules.push(Value::Object(std::mem::take(obj)));
    }
    for sub in exc_dom_subs.iter().chain(effective_proto.iter()) {
        if !sub_rules.contains(sub) {
            sub_rules.push(sub.clone());
        }
    }
    let mut wrapper = Map::new();
    wrapper.set_str("type", "logical");
    wrapper.set_str("mode", "and");
    wrapper.insert("rules".into(), Value::Array(sub_rules));
    for (k, v) in saved_actions {
        wrapper.insert(k.to_string(), v);
    }
    Value::Object(wrapper)
}

fn canonical_wireguard_json(val: &Value, strip_tag: bool) -> String {
    match val {
        Value::Array(arr) => {
            let items: Vec<String> = arr
                .iter()
                .map(|v| canonical_wireguard_json(v, false))
                .collect();
            format!("[{}]", items.join(","))
        }
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map
                .iter()
                .filter(|(k, _)| !(strip_tag && k.as_str() == "tag") && !k.starts_with("__"))
                .collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            let parts: Vec<String> = entries
                .into_iter()
                .map(|(k, v)| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(k).unwrap_or_default(),
                        canonical_wireguard_json(v, false)
                    )
                })
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        _ => serde_json::to_string(val).unwrap_or_default(),
    }
}

fn is_shareable_wireguard_client(obj: &Value) -> bool {
    obj.get("type").and_then(Value::as_str) == Some("wireguard")
        && obj.get("system").and_then(Value::as_bool) != Some(true)
        && obj.get("listen_port").is_none()
        && obj
            .get("tag")
            .and_then(Value::as_str)
            .is_some_and(|t| !t.is_empty() && !t.starts_with("srv-"))
}

fn apply_settings_tcp_profile(outbounds: &mut [Value], endpoints: &mut [Value], raw_profile: &str) {
    let prof = raw_profile.trim().to_ascii_lowercase();
    if !matches!(
        prof.as_str(),
        "auto" | "windows" | "macos" | "ios" | "android" | "linux"
    ) {
        return;
    }
    for ob in outbounds.iter_mut() {
        let Some(map) = ob.as_object_mut() else {
            continue;
        };
        if map.contains_key("tcp_profile") {
            continue;
        }
        let otype = map.get("type").and_then(Value::as_str).unwrap_or("");
        if matches!(
            otype,
            "direct" | "selector" | "urltest" | "chain" | "block" | "bridge"
        ) {
            continue;
        }
        map.set_val("tcp_profile", json!(prof));
    }
    for ep in endpoints.iter_mut() {
        if let Some(map) = ep.as_object_mut()
            && !map.contains_key("tcp_profile")
        {
            map.set_val("tcp_profile", json!(prof));
        }
    }
}

fn parse_xhttp_int_bound(raw: &str, allow_neg_one: bool) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let min_val = if allow_neg_one { -1 } else { 0 };
    if let Ok(n) = trimmed.parse::<i64>() {
        return (n >= min_val).then_some(n);
    }
    if let Ok(f) = trimmed.parse::<f64>()
        && f.is_finite()
        && f >= (min_val as f64) - 0.5
        && f <= (i64::MAX / 2) as f64
    {
        let n = f.round() as i64;
        return (n >= min_val).then_some(n);
    }
    None
}

fn normalize_xhttp_range_value(val: &mut Value, allow_neg_one: bool) {
    let min_val = if allow_neg_one { -1 } else { 0 };
    match val {
        Value::Number(n) => {
            if n.as_i64().is_none()
                && n.as_u64().is_none()
                && let Some(f) = n.as_f64()
                && f.is_finite()
                && f >= (min_val as f64) - 0.5
                && f <= (i64::MAX / 2) as f64
            {
                let i = f.round() as i64;
                if i >= min_val {
                    *val = json!(i);
                }
            }
        }
        Value::String(s) => {
            let trimmed = s.trim().to_string();
            if let Some(i) = parse_xhttp_int_bound(&trimmed, allow_neg_one) {
                *val = json!(i.to_string());
            } else if let Some(rel_idx) = trimmed.get(1..).and_then(|tail| tail.find('-')) {
                let split_at = 1 + rel_idx;
                let left = &trimmed[..split_at];
                let right = &trimmed[split_at + 1..];
                if let (Some(a), Some(b)) = (
                    parse_xhttp_int_bound(left, allow_neg_one),
                    parse_xhttp_int_bound(right, allow_neg_one),
                ) {
                    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                    *val = json!(format!("{lo}-{hi}"));
                }
            }
        }
        Value::Object(obj) => {
            let parse_bound_val = |v: &Value| -> Option<i64> {
                if let Some(i) = v.as_i64() {
                    return (i >= min_val).then_some(i);
                }
                if let Some(u) = v.as_u64() {
                    return i64::try_from(u).ok();
                }
                if let Some(f) = v.as_f64()
                    && f.is_finite()
                    && f >= (min_val as f64) - 0.5
                    && f <= (i64::MAX / 2) as f64
                {
                    let i = f.round() as i64;
                    return (i >= min_val).then_some(i);
                }
                v.as_str()
                    .and_then(|raw| parse_xhttp_int_bound(raw, allow_neg_one))
            };
            if let (Some(from_v), Some(to_v)) = (
                obj.get("from").and_then(parse_bound_val),
                obj.get("to").and_then(parse_bound_val),
            ) {
                let (lo, hi) = if from_v <= to_v {
                    (from_v, to_v)
                } else {
                    (to_v, from_v)
                };
                *val = if lo == hi {
                    json!(lo.to_string())
                } else {
                    json!(format!("{lo}-{hi}"))
                };
            }
        }
        _ => {}
    }
}

fn normalize_xhttp_int_value(val: &mut Value) {
    match val {
        Value::Number(n) => {
            if n.as_i64().is_none()
                && n.as_u64().is_none()
                && let Some(f) = n.as_f64()
                && f.is_finite()
                && f >= -0.5
                && f <= (i64::MAX / 2) as f64
            {
                let i = f.round() as i64;
                if i >= 0 {
                    *val = json!(i);
                }
            }
        }
        Value::String(s) => {
            if let Some(i) = parse_xhttp_int_bound(s, false) {
                *val = json!(i);
            }
        }
        _ => {}
    }
}

fn xhttp_range_bounds(val: &Value) -> Option<(u64, u64)> {
    match val {
        Value::Number(n) => {
            let v = n.as_u64()?;
            Some((v, v))
        }
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return None;
            }
            let mut parts = trimmed.split('-');
            let lo = parts.next()?.trim().parse::<u64>().ok()?;
            let hi = match parts.next() {
                Some(r) => {
                    if parts.next().is_some() {
                        return None;
                    }
                    r.trim().parse::<u64>().ok()?
                }
                None => lo,
            };
            if hi < lo {
                return None;
            }
            Some((lo, hi))
        }
        _ => None,
    }
}

fn xhttp_session_table_radix(table: &str) -> u64 {
    match table.trim().to_ascii_lowercase().as_str() {
        "" | "hex" => 16,
        "dec" | "decimal" => 10,
        "base32" => 32,
        "base64" | "base64url" => 64,
        "alnum" | "alphanumeric" => 62,
        other => other.chars().count().max(2) as u64,
    }
}

fn xhttp_session_id_space_valid(table: &str, length: &Value) -> bool {
    let Some((lo, hi)) = xhttp_range_bounds(length) else {
        return false;
    };
    if lo == 0 {
        return false;
    }
    let radix = xhttp_session_table_radix(table);
    let mut space = 0u64;
    for n in lo..=hi.min(lo.saturating_add(64)) {
        space = space.saturating_add(radix.saturating_pow(n.min(63) as u32));
        if space >= (1u64 << 24) {
            return true;
        }
    }
    false
}

fn sanitize_xhttp_object(obj: &mut Map<String, Value>) {
    obj.remove("c_max_lifetime_ms");
    obj.remove("cMaxLifetimeMs");
    for key in [
        "sc_max_each_post_bytes",
        "scMaxEachPostBytes",
        "sc_min_posts_interval_ms",
        "scMinPostsIntervalMs",
        "x_padding_bytes",
        "xPaddingBytes",
        "max_concurrency",
        "maxConcurrency",
        "max_connections",
        "maxConnections",
        "c_max_reuse_times",
        "cMaxReuseTimes",
        "h_max_request_times",
        "hMaxRequestTimes",
        "h_max_reusable_secs",
        "hMaxReusableSecs",
    ] {
        if let Some(v) = obj.get_mut(key) {
            normalize_xhttp_range_value(v, false);
        }
    }
    for key in [
        "session_length",
        "sessionLength",
        "sessionIDLength",
        "session_id_length",
        "uplink_chunk_size",
        "uplinkChunkSize",
    ] {
        let remove = if let Some(v) = obj.get_mut(key) {
            normalize_xhttp_range_value(v, false);
            !xhttp_range_bounds(v).is_some_and(|(lo, _)| lo >= 1)
        } else {
            false
        };
        if remove {
            obj.remove(key);
        }
    }
    for key in ["sc_stream_up_server_secs", "scStreamUpServerSecs"] {
        if let Some(v) = obj.get_mut(key) {
            normalize_xhttp_range_value(v, true);
        }
    }
    for key in [
        "sc_max_concurrent_posts",
        "scMaxConcurrentPosts",
        "sc_max_buffered_posts",
        "scMaxBufferedPosts",
        "server_max_header_bytes",
        "serverMaxHeaderBytes",
        "h_keep_alive_period",
        "hKeepAlivePeriod",
    ] {
        if let Some(v) = obj.get_mut(key) {
            normalize_xhttp_int_value(v);
        }
    }
    for nested_key in [
        "extra",
        "xmux",
        "download_settings",
        "downloadSettings",
        "xhttp_settings",
        "xhttpSettings",
        "transport",
    ] {
        if let Some(Value::Object(nested)) = obj.get_mut(nested_key) {
            sanitize_xhttp_object(nested);
        }
    }
}

pub(crate) fn is_valid_reality_public_key(raw: &str) -> bool {
    use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
    let s = raw.trim();
    if s.is_empty() {
        return false;
    }
    let decoded = URL_SAFE_NO_PAD
        .decode(s)
        .or_else(|_| URL_SAFE.decode(s))
        .or_else(|_| STANDARD_NO_PAD.decode(s))
        .or_else(|_| B64_STD.decode(s));
    decoded.is_ok_and(|bytes| bytes.len() == 32)
}

fn strip_removed_tags_from_groups_and_rules(
    outbounds: &mut Vec<Value>,
    rules: &mut Vec<Value>,
    initial_removed: HashSet<String>,
) {
    let mut removed_tags = HashSet::new();
    let mut pending: Vec<String> = initial_removed.into_iter().collect();

    while let Some(cur_tag) = pending.pop() {
        if matches!(cur_tag.as_str(), "direct" | "block") || !removed_tags.insert(cur_tag.clone()) {
            continue;
        }
        outbounds.retain(|o| o.get("tag").and_then(Value::as_str) != Some(cur_tag.as_str()));

        let mut emptied_groups = Vec::new();
        for ob in outbounds.iter_mut() {
            let Some(map) = ob.as_object_mut() else {
                continue;
            };
            let first_remaining = {
                let Some(arr) = map.get_mut("outbounds").and_then(Value::as_array_mut) else {
                    continue;
                };
                arr.retain(|v| v.as_str() != Some(cur_tag.as_str()));
                arr.first().and_then(Value::as_str).map(str::to_string)
            };
            if let Some(tiers) = map
                .get_mut("balancer")
                .and_then(Value::as_object_mut)
                .and_then(|b| b.get_mut("tiers"))
                .and_then(Value::as_array_mut)
            {
                for tier in tiers.iter_mut() {
                    if let Some(t_arr) = tier.as_array_mut() {
                        t_arr.retain(|v| v.as_str() != Some(cur_tag.as_str()));
                    }
                }
                tiers.retain(|t| t.as_array().is_some_and(|a| !a.is_empty()));
            }
            if map.get("default").and_then(Value::as_str) == Some(cur_tag.as_str()) {
                if let Some(first) = first_remaining.clone() {
                    map.set_val("default", json!(first));
                } else {
                    map.remove("default");
                }
            }
            if first_remaining.is_none()
                && let Some(gtag) = map.get("tag").and_then(Value::as_str)
            {
                emptied_groups.push(gtag.to_string());
            }
        }
        for empty_tag in emptied_groups {
            outbounds.retain(|o| o.get("tag").and_then(Value::as_str) != Some(empty_tag.as_str()));
            pending.push(empty_tag);
        }
    }

    if !removed_tags.is_empty() {
        rules.retain(|r| {
            r.get("outbound")
                .and_then(Value::as_str)
                .is_none_or(|o| !removed_tags.contains(o))
        });
    }
}

/// Skip individual leaf outbounds with malformed Reality `public_key` values before
/// `tachyon-core check`, keeping the parent section and all valid sibling nodes intact.
fn sanitize_invalid_reality_outbounds(outbounds: &mut Vec<Value>, rules: &mut Vec<Value>) {
    let mut bad_tags = HashSet::new();
    for ob in outbounds.iter() {
        let Some(reality) = ob.pointer("/tls/reality") else {
            continue;
        };
        if reality.get("enabled").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let pk = reality
            .get("public_key")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if !is_valid_reality_public_key(pk)
            && let Some(tag) = ob.get("tag").and_then(Value::as_str)
            && !matches!(tag, "direct" | "block")
        {
            eprintln!(
                "[tachyon] skipping outbound '{tag}': invalid Reality public_key (len={}, expected 32-byte base64url)",
                pk.len()
            );
            bad_tags.insert(tag.to_string());
        }
    }
    if !bad_tags.is_empty() {
        strip_removed_tags_from_groups_and_rules(outbounds, rules, bad_tags);
    }
}

fn snell_outbound_valid_version(obj: &Map<String, Value>) -> Option<i64> {
    let ver = match obj.get("version")? {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))?,
        _ => return None,
    };
    (4..=6).contains(&ver).then_some(ver)
}

fn strip_snell_v6_incompatible_fields(obj: &mut Map<String, Value>) {
    for key in ["obfs", "obfs_mode", "obfs_host", "udp_over_tcp"] {
        obj.remove(key);
    }
}

fn decode_hex_utf8_domain(hex_str: &str) -> Option<String> {
    if hex_str.is_empty() || !hex_str.len().is_multiple_of(2) {
        return None;
    }
    let bytes = hex_str.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len() / 2);
    for &pair in bytes.as_chunks::<2>().0 {
        let hi = (pair[0] as char).to_digit(16)? as u8;
        let lo = (pair[1] as char).to_digit(16)? as u8;
        decoded.push((hi << 4) | lo);
    }
    let text = String::from_utf8(decoded).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn sanitize_mtproto_outbound_obj(obj: &mut Map<String, Value>) -> bool {
    let mut padded_prefix = false;
    let mut faketls_sni: Option<String> = None;

    match obj.get("secret").cloned() {
        None | Some(Value::Null) => {}
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                let norm = trimmed.to_ascii_lowercase();
                if norm.len() >= 34
                    && (norm.starts_with("ee") || norm.starts_with("dd"))
                    && norm.as_bytes()[2..34].iter().all(|b| b.is_ascii_hexdigit())
                {
                    if norm.starts_with("dd") {
                        padded_prefix = true;
                    }
                    if norm.starts_with("ee")
                        && norm.len() > 34
                        && let Some(dom) = decode_hex_utf8_domain(&norm[34..])
                    {
                        faketls_sni = Some(dom);
                    }
                    obj.set_val("secret", json!(&norm[2..34]));
                } else {
                    if norm.len() != 32 || !norm.bytes().all(|b| b.is_ascii_hexdigit()) {
                        return false;
                    }
                    obj.set_val("secret", json!(norm));
                }
            } else {
                obj.set_str("secret", "");
            }
        }
        Some(_) => return false,
    }

    for aux_key in ["faketls_domain", "faketls", "sni"] {
        if let Some(val) = obj.remove(aux_key)
            && faketls_sni.is_none()
            && let Some(s) = val.as_str()
        {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                faketls_sni = Some(trimmed.to_string());
            }
        }
    }

    let mut wants_tls = false;
    if let Some(tr_val) = obj.remove("transport") {
        if let Some(raw_tr) = tr_val.as_str() {
            let tr = raw_tr.trim().to_ascii_lowercase();
            match tr.as_str() {
                "abridged"
                | "intermediate"
                | "padded_intermediate"
                | "padded-intermediate"
                | "full" => {
                    obj.set_val("transport", json!(tr));
                }
                "dd" | "padded" => {
                    obj.set_str("transport", "padded_intermediate");
                }
                "faketls" | "fake_tls" | "fake-tls" | "ee" | "tls" => {
                    wants_tls = true;
                    if padded_prefix {
                        obj.set_str("transport", "padded_intermediate");
                    }
                }
                _ => {
                    if padded_prefix {
                        obj.set_str("transport", "padded_intermediate");
                    }
                }
            }
        } else if padded_prefix {
            obj.set_str("transport", "padded_intermediate");
        }
    } else if padded_prefix {
        obj.set_str("transport", "padded_intermediate");
    }

    if wants_tls || faketls_sni.is_some() {
        match obj.get_mut("tls") {
            Some(Value::Object(tls_map)) => {
                tls_map.set_bool("enabled", true);
                let has_sni = tls_map
                    .get("server_name")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty());
                if !has_sni && let Some(ref dom) = faketls_sni {
                    tls_map.set_val("server_name", json!(dom));
                }
            }
            _ => {
                let mut tls_map = Map::new();
                tls_map.set_bool("enabled", true);
                if let Some(ref dom) = faketls_sni {
                    tls_map.set_val("server_name", json!(dom));
                }
                obj.insert("tls".into(), Value::Object(tls_map));
            }
        }
    }

    if let Some(mode_val) = obj.remove("mode")
        && let Some(raw_mode) = mode_val.as_str()
    {
        let mode = raw_mode.trim().to_ascii_lowercase();
        match mode.as_str() {
            "" | "mtproto" | "mtproxy" | "telegram-ws" | "kws" => {
                obj.set_val("mode", json!(mode));
            }
            "direct" | "standard" => {
                obj.set_str("mode", "mtproto");
            }
            "fast" => {
                obj.set_str("mode", "mtproxy");
            }
            _ => {}
        }
    }

    true
}

/// Drop or normalize `snell` and `mtproto` outbounds incompatible with `tachyon-core` schema
/// before config check so a single legacy subscription node does not fail its parent section.
fn sanitize_incompatible_snell_and_mtproto_outbounds(
    outbounds: &mut Vec<Value>,
    rules: &mut Vec<Value>,
) {
    let mut bad_tags = HashSet::new();
    for ob in outbounds.iter_mut() {
        let ty = ob.get("type").and_then(Value::as_str).unwrap_or("");
        if ty == "snell" {
            let tag = ob
                .get("tag")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let Some(map) = ob.as_object_mut() else {
                continue;
            };
            match snell_outbound_valid_version(map) {
                Some(6) => strip_snell_v6_incompatible_fields(map),
                Some(_) => {}
                None => {
                    if !tag.is_empty() && !matches!(tag.as_str(), "direct" | "block") {
                        eprintln!("[tachyon] skipping outbound '{tag}': unsupported snell version");
                        bad_tags.insert(tag);
                    }
                }
            }
        } else if ty == "mtproto" {
            let tag = ob
                .get("tag")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let Some(map) = ob.as_object_mut() else {
                continue;
            };
            if !sanitize_mtproto_outbound_obj(map)
                && !tag.is_empty()
                && !matches!(tag.as_str(), "direct" | "block")
            {
                eprintln!("[tachyon] skipping outbound '{tag}': invalid mtproto outbound");
                bad_tags.insert(tag);
            }
        }
    }
    if !bad_tags.is_empty() {
        strip_removed_tags_from_groups_and_rules(outbounds, rules, bad_tags);
    }
}

fn sanitize_xhttp_transports(outbounds: &mut [Value]) {
    for ob in outbounds {
        if let Some(tr) = ob.get_mut("transport").and_then(Value::as_object_mut)
            && tr.get("type").and_then(Value::as_str).is_some_and(|t| {
                t.eq_ignore_ascii_case("xhttp") || t.eq_ignore_ascii_case("splithttp")
            })
        {
            sanitize_xhttp_object(tr);
            if let Some(xmux_val) = tr.get("xmux").cloned() {
                if let Some(cleaned) = xhttp_normalize_xmux(&xmux_val) {
                    tr.insert("xmux".into(), cleaned);
                } else {
                    tr.remove("xmux");
                }
            }
            for int_field in [
                "sc_max_concurrent_posts",
                "server_max_header_bytes",
                "sc_max_buffered_posts",
            ] {
                if tr.get(int_field).is_some_and(|v| !v.is_number()) {
                    tr.remove(int_field);
                }
            }
            let mode = tr.get("mode").and_then(Value::as_str).unwrap_or("");
            if mode != "packet-up"
                && matches!(
                    tr.get("uplink_data_placement").and_then(Value::as_str),
                    Some("header" | "cookie")
                )
            {
                tr.remove("uplink_data_placement");
            }
            let session_table_str = tr
                .get("session_table")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let valid_session_len = tr
                .get("session_length")
                .is_some_and(|v| xhttp_session_id_space_valid(&session_table_str, v));
            if !valid_session_len {
                tr.remove("session_length");
                tr.remove("session_table");
            }
        }
    }
}

fn sanitize_outbound_packet_encoding(outbounds: &mut [Value]) {
    for ob in outbounds {
        let Some(obj) = ob.as_object_mut() else {
            continue;
        };
        let Some(raw) = obj.get("packet_encoding") else {
            continue;
        };
        let normalized = raw.as_str().map(|s| s.trim().to_ascii_lowercase());
        match normalized.as_deref() {
            Some("xudp") => {
                obj.set_str("packet_encoding", "xudp");
            }
            Some("packetaddr") => {
                obj.set_str("packet_encoding", "packetaddr");
            }
            _ => {
                obj.remove("packet_encoding");
            }
        }
    }
}

fn parse_fragment_non_negative_u64(val: &Value) -> Option<u64> {
    if let Some(n) = val.as_u64() {
        return Some(n);
    }
    if let Some(f) = val.as_f64()
        && f.is_finite()
        && f >= 0.0
        && f.fract() == 0.0
        && f <= (u64::MAX as f64)
    {
        return Some(f as u64);
    }
    val.as_str().and_then(|s| s.trim().parse::<u64>().ok())
}

fn format_fragment_u64_pair(mut lo: u64, mut hi: u64, min_lo: u64) -> Option<Value> {
    if lo > hi {
        std::mem::swap(&mut lo, &mut hi);
    }
    if hi < min_lo {
        return None;
    }
    if lo < min_lo {
        lo = min_lo;
    }
    if lo == hi {
        Some(json!(lo.to_string()))
    } else {
        Some(json!(format!("{lo}-{hi}")))
    }
}

fn sanitize_fragment_u64_range(val: &Value, min_lo: u64) -> Option<Value> {
    match val {
        Value::Null => None,
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                (u >= min_lo).then(|| json!(u))
            } else if let Some(f) = n.as_f64()
                && f.is_finite()
                && f >= (min_lo as f64)
                && f.fract() == 0.0
                && f <= (u64::MAX as f64)
            {
                Some(json!(f as u64))
            } else {
                None
            }
        }
        Value::Object(obj) => {
            let lo = obj.get("from").and_then(parse_fragment_non_negative_u64)?;
            let hi = obj.get("to").and_then(parse_fragment_non_negative_u64)?;
            format_fragment_u64_pair(lo, hi, min_lo)
        }
        Value::Array(arr) if arr.len() == 2 => {
            let lo = parse_fragment_non_negative_u64(&arr[0])?;
            let hi = parse_fragment_non_negative_u64(&arr[1])?;
            format_fragment_u64_pair(lo, hi, min_lo)
        }
        Value::String(raw) => {
            let s = raw.trim();
            if s.is_empty() {
                return None;
            }
            if let Ok(n) = s.parse::<u64>() {
                return (n >= min_lo).then(|| json!(n.to_string()));
            }
            let (left, right) = s.split_once('-')?;
            let lo = left.trim().parse::<u64>().ok()?;
            let hi = right.trim().parse::<u64>().ok()?;
            format_fragment_u64_pair(lo, hi, min_lo)
        }
        _ => None,
    }
}

fn parse_fragment_delay_token_ms(tok: &str) -> Option<(String, u64)> {
    let trimmed = tok.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(num) = lower.strip_suffix("ms") {
        let digits = num.trim();
        let ms = digits.parse::<u64>().ok()?;
        return Some((format!("{digits}ms"), ms));
    }
    if let Some(num) = lower.strip_suffix('s') {
        let raw_num = num.trim();
        let secs: f64 = raw_num.parse().ok()?;
        if !secs.is_finite() || secs < 0.0 {
            return None;
        }
        let ms = (secs * 1000.0).round() as u64;
        return Some((format!("{raw_num}s"), ms));
    }
    let ms = trimmed.parse::<u64>().ok()?;
    Some((trimmed.to_string(), ms))
}

fn sanitize_fragment_delay_range(val: &Value) -> Option<Value> {
    match val {
        Value::Null => None,
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                Some(json!(u))
            } else if let Some(f) = n.as_f64()
                && f.is_finite()
                && f >= 0.0
                && f.fract() == 0.0
                && f <= (u64::MAX as f64)
            {
                Some(json!(f as u64))
            } else {
                None
            }
        }
        Value::String(raw) => {
            let s = raw.trim();
            if s.is_empty() {
                return None;
            }
            if let Some((left, right)) = s.split_once('-') {
                if right.contains('-') {
                    return None;
                }
                let (lo_raw, lo_ms) = parse_fragment_delay_token_ms(left)?;
                let (hi_raw, hi_ms) = parse_fragment_delay_token_ms(right)?;
                if lo_ms > hi_ms {
                    Some(json!(format!("{hi_raw}-{lo_raw}")))
                } else {
                    Some(json!(format!("{lo_raw}-{hi_raw}")))
                }
            } else {
                let (canon, _) = parse_fragment_delay_token_ms(s)?;
                Some(json!(canon))
            }
        }
        _ => None,
    }
}

fn sanitize_dialer_fragment_map(frag: &mut Map<String, Value>) {
    if frag.contains_key("max_split") || frag.contains_key("maxSplit") {
        let raw_ms = frag
            .get("max_split")
            .filter(|v| !v.is_null())
            .cloned()
            .or_else(|| frag.get("maxSplit").cloned())
            .unwrap_or(Value::Null);
        frag.remove("maxSplit");
        if let Some(norm) = sanitize_fragment_u64_range(&raw_ms, 1) {
            frag.insert("max_split".into(), norm);
        } else {
            frag.remove("max_split");
        }
    }

    for k in ["lengths", "length"] {
        if let Some(v) = frag.get(k).cloned() {
            if let Some(norm) = sanitize_fragment_u64_range(&v, 1) {
                frag.insert(k.into(), norm);
            } else {
                frag.remove(k);
            }
        }
    }

    for k in ["delays", "delay", "interval"] {
        if let Some(v) = frag.get(k).cloned() {
            if let Some(norm) = sanitize_fragment_delay_range(&v) {
                frag.insert(k.into(), norm);
            } else {
                frag.remove(k);
            }
        }
    }

    if let Some(pv) = frag.get("packets").cloned() {
        match pv {
            Value::Null => {
                frag.remove("packets");
            }
            Value::Number(n) => {
                if n.as_u64() == Some(0) {
                    frag.remove("packets");
                    frag.set_bool("enabled", false);
                } else if n.as_u64().is_none() {
                    frag.remove("packets");
                }
            }
            Value::String(raw) => {
                let s = raw.trim();
                let lc = s.to_ascii_lowercase();
                if s.is_empty() {
                    frag.remove("packets");
                } else if lc == "tlshello" || lc == "tls_hello" {
                    frag.set_str("packets", "tlshello");
                } else if s == "0" || s == "0-0" {
                    frag.remove("packets");
                    frag.set_bool("enabled", false);
                } else if let Some(norm) =
                    sanitize_fragment_u64_range(&Value::String(s.to_string()), 1)
                {
                    frag.insert("packets".into(), norm);
                } else {
                    frag.remove("packets");
                }
            }
            _ => {
                frag.remove("packets");
            }
        }
    }
}

fn sanitize_finalmask_tcp_entry(entry: &mut Value) {
    let Some(m) = entry.as_object_mut() else {
        return;
    };
    if m.get("type").and_then(Value::as_str).is_some_and(|t| {
        t.eq_ignore_ascii_case("fragment") || t.eq_ignore_ascii_case("tcp_fragment")
    }) {
        if let Some(Value::Object(settings)) = m.get_mut("settings") {
            sanitize_dialer_fragment_map(settings);
        } else {
            sanitize_dialer_fragment_map(m);
        }
    }
}

fn sanitize_outbound_dialer_fragments(item: &mut Value) {
    let Some(obj) = item.as_object_mut() else {
        return;
    };
    let is_openvpn = obj.get("type").and_then(Value::as_str).is_some_and(|t| {
        matches!(
            t.to_ascii_lowercase().as_str(),
            "openvpn" | "openvpn-client"
        )
    });

    if !is_openvpn && let Some(Value::Object(frag)) = obj.get_mut("fragment") {
        sanitize_dialer_fragment_map(frag);
    }
    if let Some(Value::Object(frag)) = obj.get_mut("tcp_fragment") {
        sanitize_dialer_fragment_map(frag);
    }
    if let Some(Value::Object(fm)) = obj.get_mut("finalmask")
        && let Some(tcp_val) = fm.get_mut("tcp")
    {
        match tcp_val {
            Value::Array(arr) => {
                for entry in arr {
                    sanitize_finalmask_tcp_entry(entry);
                }
            }
            Value::Object(_) => sanitize_finalmask_tcp_entry(tcp_val),
            _ => {}
        }
    }
}

fn sanitize_dialer_fragments(items: &mut [Value]) {
    for item in items {
        sanitize_outbound_dialer_fragments(item);
    }
}

fn sanitize_tewfai_outbounds(outbounds: &mut [Value]) {
    for ob in outbounds {
        let Some(obj) = ob.as_object_mut() else {
            continue;
        };
        if !obj
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|t| t.eq_ignore_ascii_case("tewfai"))
        {
            continue;
        }
        let Some(Value::Bool(enabled)) = obj.get("quic").cloned() else {
            continue;
        };
        obj.remove("quic");
        if !enabled {
            continue;
        }
        match obj.get_mut("transport") {
            None | Some(Value::Null) => {
                obj.set_val("transport", json!(["quic", "tcp"]));
            }
            Some(Value::String(s)) => {
                let cur = s.trim().to_string();
                if cur.is_empty() {
                    obj.set_val("transport", json!(["quic", "tcp"]));
                } else if !cur.eq_ignore_ascii_case("quic") {
                    obj.set_val("transport", json!([cur, "quic"]));
                }
            }
            Some(Value::Array(arr)) => {
                let has_quic = arr
                    .iter()
                    .any(|v| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("quic")));
                if !has_quic {
                    arr.push(json!("quic"));
                }
            }
            Some(_) => {}
        }
    }
}

fn normalize_wireguard_endpoint_map(endpoint: &mut Map<String, Value>) {
    if let Some(address) = endpoint.remove("local_address") {
        endpoint.entry("address").or_insert(address);
    }
    if let Some(addresses) = endpoint.get_mut("address").and_then(Value::as_array_mut) {
        let raw_strs: Vec<String> = addresses
            .iter()
            .filter_map(Value::as_str)
            .map(String::from)
            .collect();
        if raw_strs.len() == addresses.len() && !raw_strs.is_empty() {
            let normalized = normalize_wg_local_addresses(&raw_strs, "");
            if !normalized.is_empty() {
                *addresses = normalized.into_iter().map(Value::String).collect();
            }
        } else {
            for entry in addresses {
                if let Some(ip) = entry
                    .as_str()
                    .and_then(|raw| raw.parse::<std::net::IpAddr>().ok())
                {
                    let prefix = if ip.is_ipv4() { 32 } else { 128 };
                    *entry = json!(format!("{ip}/{prefix}"));
                }
            }
        }
    }

    let mut legacy_peer = Map::new();
    for (legacy, native) in [
        ("server", "address"),
        ("server_port", "port"),
        ("peer_public_key", "public_key"),
        ("pre_shared_key", "pre_shared_key"),
        ("persistent_keepalive", "persistent_keepalive_interval"),
        (
            "persistent_keepalive_interval",
            "persistent_keepalive_interval",
        ),
        ("reserved", "reserved"),
        ("allowed_ips", "allowed_ips"),
    ] {
        if let Some(value) = endpoint.remove(legacy) {
            legacy_peer.entry(native.to_string()).or_insert(value);
        }
    }
    let peers = endpoint.entry("peers").or_insert_with(|| {
        legacy_peer
            .entry("allowed_ips")
            .or_insert_with(|| json!(["0.0.0.0/0", "::/0"]));
        json!([legacy_peer])
    });
    if let Some(peers) = peers.as_array_mut() {
        for (idx, peer) in peers
            .iter_mut()
            .filter_map(Value::as_object_mut)
            .enumerate()
        {
            for (legacy, native) in [("server", "address"), ("server_port", "port")] {
                if let Some(value) = peer.remove(legacy) {
                    peer.entry(native).or_insert(value);
                }
            }
            if idx == 0 {
                for native in [
                    "pre_shared_key",
                    "persistent_keepalive_interval",
                    "reserved",
                ] {
                    if let Some(value) = legacy_peer.get(native) {
                        peer.entry(native).or_insert_with(|| value.clone());
                    }
                }
            }
        }
    }
}

/// Move client definitions into the native endpoint schema before deduplication.
fn move_wireguard_outbounds_to_endpoints(outbounds: &mut Vec<Value>, endpoints: &mut Vec<Value>) {
    for mut outbound in std::mem::take(outbounds) {
        if outbound["type"] != "wireguard" {
            outbounds.push(outbound);
            continue;
        }
        let Some(endpoint) = outbound.as_object_mut() else {
            continue;
        };
        normalize_wireguard_endpoint_map(endpoint);
        endpoints.push(outbound);
    }
}

fn share_wireguard_client_outbounds(outbounds: &mut Vec<Value>, endpoints: &mut Vec<Value>) {
    let mut first_by_options: HashMap<String, String> = HashMap::new();
    let mut retained_endpoints: Vec<Value> = Vec::with_capacity(endpoints.len());
    for ep in endpoints.drain(..) {
        if is_shareable_wireguard_client(&ep) {
            let tag = ep
                .get("tag")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let key = canonical_wireguard_json(&ep, true);
            if let Some(first_tag) = first_by_options.get(&key) {
                outbounds.push(json!({
                    "type": "selector",
                    "tag": tag,
                    "outbounds": [first_tag],
                    "default": first_tag
                }));
                continue;
            }
            first_by_options.insert(key, tag);
        }
        retained_endpoints.push(ep);
    }
    *endpoints = retained_endpoints;
}

#[inline(never)]
fn normalize_ovpn_proto(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "udp" | "udp-client" => Some("udp"),
        "udp4" | "udp4-client" => Some("udp4"),
        "udp6" | "udp6-client" => Some("udp6"),
        "tcp" | "tcp-client" => Some("tcp"),
        "tcp4" | "tcp4-client" => Some("tcp4"),
        "tcp6" | "tcp6-client" => Some("tcp6"),
        _ => None,
    }
}

#[inline(never)]
fn normalize_ovpn_key_direction(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "0" | "server" => Some("server"),
        "1" | "client" => Some("client"),
        _ => None,
    }
}

#[inline(never)]
fn normalize_ovpn_cipher(raw: &str) -> String {
    raw.trim().to_ascii_uppercase()
}

#[inline(never)]
fn normalize_ovpn_auth(raw: &str) -> String {
    raw.trim().to_ascii_uppercase()
}

#[inline(never)]
fn normalize_ovpn_fingerprint(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !matches!(c, ':' | '-' | ' '))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

#[inline(never)]
fn parse_ovpn_config_to_endpoint(raw: &str, tag: &str) -> Option<Map<String, Value>> {
    if raw.trim().is_empty() {
        return None;
    }
    let mut blocks: HashMap<String, String> = HashMap::new();
    let mut directives: Vec<String> = Vec::new();
    let mut cur_block: Option<(String, Vec<String>)> = None;

    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if let Some((ref tag_name, ref mut buf)) = cur_block {
            let close = format!("</{tag_name}>");
            if trimmed.eq_ignore_ascii_case(&close) {
                let name = tag_name.clone();
                let content = buf.join("\n").trim().to_string();
                cur_block = None;
                if !content.is_empty() {
                    blocks.insert(name, content);
                }
            } else {
                buf.push(raw_line.trim_end().to_string());
            }
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('<') && trimmed.ends_with('>') && !trimmed.starts_with("</") {
            let inner = trimmed[1..trimmed.len() - 1].trim().to_ascii_lowercase();
            if !inner.is_empty() {
                cur_block = Some((inner, Vec::new()));
                continue;
            }
        }
        let line = trimmed.split(['#', ';']).next().unwrap_or("").trim();
        if !line.is_empty() {
            directives.push(line.to_string());
        }
    }

    let mut remotes: Vec<(String, u16, Option<String>)> = Vec::new();
    let mut default_proto: Option<String> = None;
    let mut remote_random = false;
    let mut raw_cipher: Option<String> = None;
    let mut data_ciphers: Vec<Value> = Vec::new();
    let mut data_ciphers_fallback: Option<String> = None;
    let mut auth_digest: Option<String> = None;
    let mut key_direction: Option<String> = None;
    let mut mtu: Option<u64> = None;
    let mut mss_fix: Option<u64> = None;
    let mut fragment: Option<u64> = None;
    let mut compression: Option<String> = None;
    let mut compression_lzo: Option<String> = None;
    let mut remote_cert_tls: Option<String> = None;
    let mut server_name: Option<String> = None;
    let mut server_name_type: Option<String> = None;
    let mut peer_fingerprints: Vec<Value> = Vec::new();
    let mut ping_interval: Option<String> = None;
    let mut ping_restart: Option<String> = None;
    let mut reneg_interval: Option<String> = None;
    let mut reneg_disabled = false;
    let mut explicit_exit_notify: Option<u64> = None;
    let mut route_no_pull = false;
    let mut block_ipv6 = false;
    let mut tls_version_min: Option<String> = None;
    let mut tls_version_max: Option<String> = None;
    let mut addresses: Vec<Value> = Vec::new();
    let mut peer_address: Option<String> = None;
    let mut peer_address_ipv6: Option<String> = None;

    for line in directives {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }
        let cmd = tokens[0].to_ascii_lowercase();
        match cmd.as_str() {
            "remote" if tokens.len() >= 2 => {
                let host = tokens[1].trim_matches(['[', ']']).to_string();
                let port = tokens
                    .get(2)
                    .and_then(|s| s.parse::<u16>().ok())
                    .filter(|&p| p > 0)
                    .unwrap_or(1194);
                let rproto = tokens
                    .get(3)
                    .and_then(|p| normalize_ovpn_proto(p))
                    .map(str::to_string);
                remotes.push((host, port, rproto));
            }
            "proto" if tokens.len() >= 2 => {
                if let Some(p) = normalize_ovpn_proto(tokens[1]) {
                    default_proto = Some(p.to_string());
                }
            }
            "remote-random" => remote_random = true,
            "cipher" if tokens.len() >= 2 => {
                let c = normalize_ovpn_cipher(tokens[1]);
                if !c.is_empty() {
                    raw_cipher = Some(c);
                }
            }
            "data-ciphers" if tokens.len() >= 2 => {
                data_ciphers = tokens[1]
                    .split([':', ','])
                    .map(normalize_ovpn_cipher)
                    .filter(|s| !s.is_empty())
                    .map(Value::String)
                    .collect();
            }
            "data-ciphers-fallback" if tokens.len() >= 2 => {
                let c = normalize_ovpn_cipher(tokens[1]);
                if !c.is_empty() {
                    data_ciphers_fallback = Some(c);
                }
            }
            "auth" if tokens.len() >= 2 => {
                let a = normalize_ovpn_auth(tokens[1]);
                if !a.is_empty() {
                    auth_digest = Some(a);
                }
            }
            "key-direction" if tokens.len() >= 2 => {
                if let Some(norm_kd) = normalize_ovpn_key_direction(tokens[1]) {
                    key_direction = Some(norm_kd.to_string());
                }
            }
            "tun-mtu" if tokens.len() >= 2 => {
                if let Ok(n) = tokens[1].parse::<u64>()
                    && n > 0
                {
                    mtu = Some(n);
                }
            }
            "mssfix" if tokens.len() >= 2 => {
                if let Ok(n) = tokens[1].parse::<u64>()
                    && n > 0
                {
                    mss_fix = Some(n);
                }
            }
            "fragment" if tokens.len() >= 2 => {
                if let Ok(n) = tokens[1].parse::<u64>()
                    && n > 0
                {
                    fragment = Some(n);
                }
            }
            "compress" => {
                let alg = tokens.get(1).copied().unwrap_or("stub-v2");
                compression = Some(alg.to_string());
            }
            "comp-lzo" => {
                let val = tokens.get(1).copied().unwrap_or("yes");
                compression_lzo = Some(val.to_string());
            }
            "remote-cert-tls" if tokens.len() >= 2 => {
                let rc = tokens[1].to_ascii_lowercase();
                if matches!(rc.as_str(), "server" | "client") {
                    remote_cert_tls = Some(rc);
                }
            }
            "verify-x509-name" if tokens.len() >= 2 => {
                let raw_name = tokens[1].trim_matches('"');
                if !raw_name.is_empty() {
                    server_name = Some(raw_name.to_string());
                    if let Some(ty) = tokens.get(2).map(|s| s.to_ascii_lowercase())
                        && matches!(ty.as_str(), "name" | "name-prefix" | "subject")
                    {
                        server_name_type = Some(ty);
                    }
                }
            }
            "peer-fingerprint" if tokens.len() >= 2 => {
                if let Some(fp) = normalize_ovpn_fingerprint(tokens[1]) {
                    peer_fingerprints.push(Value::String(fp));
                }
            }
            "keepalive" if tokens.len() >= 3 => {
                if let Ok(p) = tokens[1].parse::<u64>()
                    && p > 0
                {
                    ping_interval = Some(format!("{p}s"));
                }
                if let Ok(r) = tokens[2].parse::<u64>()
                    && r > 0
                {
                    ping_restart = Some(format!("{r}s"));
                }
            }
            "ping" if tokens.len() >= 2 => {
                if let Ok(p) = tokens[1].parse::<u64>()
                    && p > 0
                {
                    ping_interval = Some(format!("{p}s"));
                }
            }
            "ping-restart" if tokens.len() >= 2 => {
                if let Ok(r) = tokens[1].parse::<u64>()
                    && r > 0
                {
                    ping_restart = Some(format!("{r}s"));
                }
            }
            "reneg-sec" if tokens.len() >= 2 => {
                if let Ok(n) = tokens[1].parse::<u64>() {
                    if n == 0 {
                        reneg_disabled = true;
                    } else {
                        reneg_interval = Some(format!("{n}s"));
                    }
                }
            }
            "explicit-exit-notify" => {
                let n = tokens
                    .get(1)
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(1);
                if n > 0 {
                    explicit_exit_notify = Some(n);
                }
            }
            "route-nopull" => route_no_pull = true,
            "block-ipv6" => block_ipv6 = true,
            "tls-version-min" if tokens.len() >= 2 => {
                tls_version_min = Some(tokens[1].to_string());
            }
            "tls-version-max" if tokens.len() >= 2 => {
                tls_version_max = Some(tokens[1].to_string());
            }
            "ifconfig" if tokens.len() >= 3 => {
                if let (Ok(loc), Ok(rem)) = (
                    tokens[1].parse::<std::net::Ipv4Addr>(),
                    tokens[2].parse::<std::net::Ipv4Addr>(),
                ) {
                    addresses.push(Value::String(format!("{loc}/32")));
                    peer_address = Some(rem.to_string());
                }
            }
            "ifconfig-ipv6" if tokens.len() >= 3 => {
                let raw_v6 = tokens[1];
                let (addr_part, prefix_part) = raw_v6
                    .split_once('/')
                    .map(|(a, p)| (a, p.parse::<u8>().ok().filter(|&n| n <= 128).unwrap_or(64)))
                    .unwrap_or((raw_v6, 128));
                if let Ok(ip6) = addr_part.parse::<std::net::Ipv6Addr>() {
                    addresses.push(Value::String(format!("{ip6}/{prefix_part}")));
                }
                if tokens[2].parse::<std::net::Ipv6Addr>().is_ok() {
                    peer_address_ipv6 = Some(tokens[2].to_string());
                }
            }
            _ => {}
        }
    }

    let mut out = Map::new();
    out.insert(
        "type".to_string(),
        Value::String("openvpn-client".to_string()),
    );
    out.insert("tag".to_string(), Value::String(tag.to_string()));

    let eff_network = if let Some((_, _, first_proto)) = remotes.first() {
        if remotes.len() > 1 {
            let srv_arr: Vec<Value> = remotes
                .iter()
                .map(|(h, pt, rp)| {
                    let mut m = Map::new();
                    m.insert("server".to_string(), Value::String(h.clone()));
                    m.insert("server_port".to_string(), Value::Number((*pt).into()));
                    if let Some(p) = rp.as_ref().or(default_proto.as_ref()) {
                        m.insert("network".to_string(), Value::String(p.clone()));
                    }
                    Value::Object(m)
                })
                .collect();
            out.insert("servers".to_string(), Value::Array(srv_arr));
            if let Some(ref dp) = default_proto {
                out.insert("network".to_string(), Value::String(dp.clone()));
            }
        } else {
            let (first_host, first_port, _) = &remotes[0];
            let net = first_proto
                .as_ref()
                .or(default_proto.as_ref())
                .cloned()
                .unwrap_or_else(|| "udp".to_string());
            out.insert("server".to_string(), Value::String(first_host.clone()));
            out.insert(
                "server_port".to_string(),
                Value::Number((*first_port).into()),
            );
            out.insert("network".to_string(), Value::String(net));
        }
        first_proto
            .as_deref()
            .or(default_proto.as_deref())
            .unwrap_or("udp")
            .to_string()
    } else {
        if let Some(ref dp) = default_proto {
            out.insert("network".to_string(), Value::String(dp.clone()));
        }
        default_proto.clone().unwrap_or_else(|| "udp".to_string())
    };

    if remote_random {
        out.insert("remote_random".to_string(), Value::Bool(true));
    }
    if let Some(m) = mtu {
        out.insert("mtu".to_string(), Value::Number(m.into()));
    }
    if let Some(mss) = mss_fix {
        out.insert("mss_fix".to_string(), Value::Number(mss.into()));
    }
    if let Some(frag) = fragment
        && eff_network.starts_with("udp")
    {
        out.insert("fragment".to_string(), Value::Number(frag.into()));
    }
    if let Some(c) = compression {
        out.insert("compression".to_string(), Value::String(c));
    }
    if let Some(cl) = compression_lzo {
        out.insert("compression_lzo".to_string(), Value::String(cl));
    }
    if let Some(pi) = ping_interval {
        out.insert("ping_interval".to_string(), Value::String(pi));
    }
    if let Some(pr) = ping_restart {
        out.insert("ping_restart".to_string(), Value::String(pr));
    }
    if let Some(een) = explicit_exit_notify
        && eff_network.starts_with("udp")
    {
        out.insert(
            "explicit_exit_notify".to_string(),
            Value::Number(een.into()),
        );
    }
    if let Some(a) = auth_digest {
        out.insert("auth".to_string(), Value::String(a));
    }
    if block_ipv6 {
        out.insert("block_ipv6".to_string(), Value::Bool(true));
    }
    if !addresses.is_empty() {
        out.insert("address".to_string(), Value::Array(addresses.clone()));
    }
    if let Some(ref pa) = peer_address {
        out.insert("peer_address".to_string(), Value::String(pa.clone()));
    }
    if let Some(ref pa6) = peer_address_ipv6 {
        out.insert("peer_address_ipv6".to_string(), Value::String(pa6.clone()));
    }

    let has_tls_material = blocks.contains_key("ca")
        || (blocks.contains_key("cert") && blocks.contains_key("key"))
        || !peer_fingerprints.is_empty()
        || blocks.contains_key("tls-auth")
        || blocks.contains_key("tls-crypt")
        || blocks.contains_key("tls-crypt-v2");
    let is_static_only = blocks.contains_key("secret") && !has_tls_material;

    if is_static_only {
        out.insert("mode".to_string(), Value::String("static_key".to_string()));
        if addresses.is_empty() {
            out.set_val("address", json!(["10.8.0.2/32"]));
            out.insert(
                "peer_address".to_string(),
                Value::String("10.8.0.1".to_string()),
            );
        }
        if let Some(secret) = blocks.get("secret") {
            out.insert("static_key".to_string(), Value::String(secret.clone()));
        }
        if let Some(kd) = key_direction {
            out.insert("key_direction".to_string(), Value::String(kd));
        }
        if let Some(c) = raw_cipher {
            out.insert("cipher".to_string(), Value::String(c));
        }
    } else {
        if let Some(creds) = blocks.get("auth-user-pass") {
            let mut lines = creds.lines().map(str::trim).filter(|s| !s.is_empty());
            if let Some(u) = lines.next() {
                out.insert("username".to_string(), Value::String(u.to_string()));
            }
            if let Some(p) = lines.next() {
                out.insert("password".to_string(), Value::String(p.to_string()));
            }
        }
        if route_no_pull {
            out.insert("route_no_pull".to_string(), Value::Bool(true));
        }
        if reneg_disabled {
            out.insert("renegotiate_disabled".to_string(), Value::Bool(true));
        } else if let Some(ri) = reneg_interval {
            out.insert("renegotiate_interval".to_string(), Value::String(ri));
        }
        if let Some(c) = raw_cipher.as_ref() {
            if data_ciphers.is_empty() {
                for default_cipher in ["AES-256-GCM", "AES-128-GCM", "CHACHA20-POLY1305"] {
                    data_ciphers.push(Value::String(default_cipher.to_string()));
                }
                if !data_ciphers
                    .iter()
                    .any(|v| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case(c)))
                {
                    data_ciphers.push(Value::String(c.clone()));
                }
            }
            if data_ciphers_fallback.is_none() {
                data_ciphers_fallback = Some(c.clone());
            }
        }
        if !data_ciphers.is_empty() {
            out.insert("data_ciphers".to_string(), Value::Array(data_ciphers));
        }
        if let Some(dcf) = data_ciphers_fallback {
            out.insert("data_ciphers_fallback".to_string(), Value::String(dcf));
        }
        let mut tls = Map::new();
        if let Some(ca) = blocks.get("ca") {
            tls.insert("certificate".to_string(), Value::String(ca.clone()));
        }
        if let Some(cert) = blocks.get("cert") {
            tls.insert(
                "client_certificate".to_string(),
                Value::String(cert.clone()),
            );
        }
        if let Some(key) = blocks.get("key") {
            tls.insert("client_key".to_string(), Value::String(key.clone()));
        }
        if !peer_fingerprints.is_empty() {
            tls.insert(
                "peer_fingerprint".to_string(),
                Value::Array(peer_fingerprints),
            );
        }
        if let Some(sn) = server_name {
            tls.insert("server_name".to_string(), Value::String(sn));
        }
        if let Some(snt) = server_name_type {
            tls.insert("server_name_type".to_string(), Value::String(snt));
        }
        if let Some(rct) = remote_cert_tls {
            tls.insert("remote_certificate_tls".to_string(), Value::String(rct));
        }
        if let Some(vmin) = tls_version_min {
            tls.insert("version_min".to_string(), Value::String(vmin));
        }
        if let Some(vmax) = tls_version_max {
            tls.insert("version_max".to_string(), Value::String(vmax));
        }
        if let Some(tc2) = blocks.get("tls-crypt-v2") {
            tls.insert(
                "control_wrap".to_string(),
                json!({ "type": "tls_crypt_v2", "key": tc2 }),
            );
        } else if let Some(tc) = blocks.get("tls-crypt") {
            tls.insert(
                "control_wrap".to_string(),
                json!({ "type": "tls_crypt", "key": tc }),
            );
        } else if let Some(ta) = blocks.get("tls-auth") {
            let mut cw = Map::new();
            cw.insert("type".to_string(), Value::String("tls_auth".to_string()));
            cw.insert("key".to_string(), Value::String(ta.clone()));
            if let Some(kd) = key_direction {
                cw.insert("direction".to_string(), Value::String(kd));
            }
            tls.insert("control_wrap".to_string(), Value::Object(cw));
        }
        if !tls.is_empty() {
            out.insert("tls".to_string(), Value::Object(tls));
        }
    }

    Some(out)
}

#[inline(never)]
fn normalize_openvpn_client_endpoint(val: &mut Value) {
    let Some(obj) = val.as_object_mut() else {
        return;
    };
    obj.set_str("type", "openvpn-client");

    if let Some(net_raw) = obj
        .get("network")
        .and_then(Value::as_str)
        .map(str::to_string)
        && let Some(norm) = normalize_ovpn_proto(&net_raw)
    {
        obj.set_val("network", json!(norm));
    }
    if obj
        .get("servers")
        .and_then(Value::as_array)
        .is_some_and(|arr| !arr.is_empty())
    {
        obj.remove("server");
        obj.remove("server_port");
    }
    let eff_net = obj
        .get("network")
        .and_then(Value::as_str)
        .unwrap_or("udp")
        .to_string();
    if eff_net.starts_with("tcp") {
        obj.remove("fragment");
        obj.remove("explicit_exit_notify");
    }

    let is_static_key = obj.get("mode").and_then(Value::as_str) == Some("static_key");
    if is_static_key {
        obj.remove("tls");
        obj.remove("data_ciphers");
        obj.remove("data_ciphers_fallback");
        obj.remove("username");
        obj.remove("password");
        if let Some(c_raw) = obj
            .get("cipher")
            .and_then(Value::as_str)
            .map(str::to_string)
        {
            let norm = normalize_ovpn_cipher(&c_raw);
            if norm.is_empty() {
                obj.remove("cipher");
            } else {
                obj.set_val("cipher", json!(norm));
            }
        }
        if let Some(kd_raw) = obj
            .get("key_direction")
            .and_then(Value::as_str)
            .map(str::to_string)
        {
            if let Some(kd) = normalize_ovpn_key_direction(&kd_raw) {
                obj.set_val("key_direction", json!(kd));
            } else {
                obj.remove("key_direction");
            }
        }
        return;
    }

    if let Some(cipher_raw) = obj
        .remove("cipher")
        .and_then(|v| v.as_str().map(str::to_string))
    {
        let items: Vec<String> = cipher_raw
            .split([':', ','])
            .map(normalize_ovpn_cipher)
            .filter(|s| !s.is_empty())
            .collect();
        if !items.is_empty() {
            if !obj.contains_key("data_ciphers") {
                obj.insert(
                    "data_ciphers".to_string(),
                    Value::Array(items.iter().cloned().map(Value::String).collect()),
                );
            }
            if items.len() == 1 && !obj.contains_key("data_ciphers_fallback") {
                obj.set_val("data_ciphers_fallback", json!(items[0]));
            }
        }
    }
    if let Some(dc_str) = obj
        .get("data_ciphers")
        .and_then(Value::as_str)
        .map(str::to_string)
    {
        let items: Vec<Value> = dc_str
            .split([':', ','])
            .map(normalize_ovpn_cipher)
            .filter(|s| !s.is_empty())
            .map(Value::String)
            .collect();
        if items.is_empty() {
            obj.remove("data_ciphers");
        } else {
            obj.insert("data_ciphers".to_string(), Value::Array(items));
        }
    } else if let Some(Value::Array(arr)) = obj.get_mut("data_ciphers") {
        let normalized: Vec<Value> = arr
            .iter()
            .filter_map(Value::as_str)
            .map(normalize_ovpn_cipher)
            .filter(|s| !s.is_empty())
            .map(Value::String)
            .collect();
        if normalized.is_empty() {
            obj.remove("data_ciphers");
        } else {
            *arr = normalized;
        }
    }
    if let Some(dcf_raw) = obj
        .get("data_ciphers_fallback")
        .and_then(Value::as_str)
        .map(str::to_string)
    {
        let norm = normalize_ovpn_cipher(&dcf_raw);
        if norm.is_empty() {
            obj.remove("data_ciphers_fallback");
        } else {
            obj.set_val("data_ciphers_fallback", json!(norm));
        }
    }
    if let Some(auth_raw) = obj.get("auth").and_then(Value::as_str).map(str::to_string) {
        let norm = normalize_ovpn_auth(&auth_raw);
        if norm.is_empty() {
            obj.remove("auth");
        } else {
            obj.set_val("auth", json!(norm));
        }
    }

    let top_kd = obj
        .remove("key_direction")
        .and_then(|v| v.as_str().and_then(normalize_ovpn_key_direction));

    let mut tls_map = match obj.remove("tls") {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    if let Some(ca_val) = tls_map.remove("certificate_authority")
        && !tls_map.contains_key("certificate")
    {
        tls_map.insert("certificate".to_string(), ca_val);
    }
    for unsupported in ["enabled", "insecure", "alpn", "utls", "reality", "ech"] {
        tls_map.remove(unsupported);
    }
    if let Some(Value::Object(cw)) = tls_map.get_mut("control_wrap") {
        if let Some(ty) = cw.get("type").and_then(Value::as_str).map(str::to_string) {
            let norm_ty = match ty.trim().to_ascii_lowercase().as_str() {
                "tls-auth" | "tls_auth" => "tls_auth",
                "tls-crypt" | "tls_crypt" => "tls_crypt",
                "tls-crypt-v2" | "tls_crypt_v2" => "tls_crypt_v2",
                other => other,
            }
            .to_string();
            cw.set_val("type", json!(norm_ty));
        }
        let is_tls_auth = cw.get("type").and_then(Value::as_str) == Some("tls_auth");
        if is_tls_auth {
            let dir = cw
                .get("direction")
                .and_then(Value::as_str)
                .and_then(normalize_ovpn_key_direction)
                .or(top_kd);
            if let Some(d) = dir {
                cw.set_val("direction", json!(d));
            } else {
                cw.remove("direction");
            }
        } else {
            cw.remove("direction");
        }
    }
    if tls_map.is_empty() {
        tls_map.set_str("remote_certificate_tls", "server");
    }
    obj.insert("tls".to_string(), Value::Object(tls_map));
}

#[inline(never)]
fn build_openvpn_client_endpoint(src: &OutboundSource) -> Option<(String, Value)> {
    let tag = format!("{}-{}", src.source_type, src.id);
    let mut obj = if !src.openvpn_config.trim().is_empty() {
        parse_ovpn_config_to_endpoint(&src.openvpn_config, &tag)
            .unwrap_or_else(|| json_obj_typed("openvpn-client", &tag))
    } else {
        json_obj_typed("openvpn-client", &tag)
    };

    let has_servers = obj
        .get("servers")
        .and_then(Value::as_array)
        .is_some_and(|arr| !arr.is_empty());
    if !has_servers {
        let has_remote_server = obj
            .get("server")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty());
        if !has_remote_server {
            let srv = src.server.trim();
            if srv.is_empty() {
                return None;
            }
            obj.set_val("server", json!(srv));
        }
        if !obj.contains_key("server_port") {
            let port = if src.server_port > 0 {
                src.server_port
            } else {
                1194
            };
            obj.set_val("server_port", json!(port));
        }
        if !obj.contains_key("network") {
            let proto = normalize_ovpn_proto(&src.openvpn_proto).unwrap_or("udp");
            obj.set_val("network", json!(proto));
        }
    }

    let is_static_key = obj.get("mode").and_then(Value::as_str) == Some("static_key");
    if is_static_key {
        if !obj.contains_key("cipher") && !src.openvpn_cipher.trim().is_empty() {
            let norm = normalize_ovpn_cipher(&src.openvpn_cipher);
            if !norm.is_empty() {
                obj.set_val("cipher", json!(norm));
            }
        }
        if !obj.contains_key("key_direction")
            && let Some(kd) = normalize_ovpn_key_direction(&src.openvpn_key_direction)
        {
            obj.set_val("key_direction", json!(kd));
        }
    } else {
        if !src.username.is_empty() && !obj.contains_key("username") {
            obj.set_val("username", json!(src.username));
        }
        if !src.password.is_empty() && !obj.contains_key("password") {
            obj.set_val("password", json!(src.password));
        }
        if !src.openvpn_cipher.trim().is_empty() {
            let items: Vec<String> = src
                .openvpn_cipher
                .split([':', ','])
                .map(normalize_ovpn_cipher)
                .filter(|s| !s.is_empty())
                .collect();
            if items.len() > 1 {
                obj.insert(
                    "data_ciphers".to_string(),
                    Value::Array(items.iter().cloned().map(Value::String).collect()),
                );
            } else if let Some(single) = items.first() {
                if !obj.contains_key("data_ciphers") {
                    obj.set_val("data_ciphers", json!([single]));
                    if !obj.contains_key("data_ciphers_fallback") {
                        obj.set_val("data_ciphers_fallback", json!(single));
                    }
                } else if let Some(Value::Array(existing)) = obj.get_mut("data_ciphers")
                    && !existing
                        .iter()
                        .any(|v| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case(single)))
                {
                    existing.insert(0, Value::String(single.clone()));
                    obj.set_val("data_ciphers_fallback", json!(single));
                }
            }
        }
        if !obj.contains_key("auth") && !src.openvpn_auth.trim().is_empty() {
            let norm = normalize_ovpn_auth(&src.openvpn_auth);
            if !norm.is_empty() {
                obj.set_val("auth", json!(norm));
            }
        }
        if src.openvpn_mtu > 0 && !obj.contains_key("mtu") {
            obj.set_val("mtu", json!(src.openvpn_mtu));
        }
        let mut tls_map = match obj.remove("tls") {
            Some(Value::Object(m)) => m,
            _ => Map::new(),
        };
        let sni = if !src.sni.trim().is_empty() {
            src.sni.trim()
        } else if !src.tls_sni.trim().is_empty() {
            src.tls_sni.trim()
        } else {
            ""
        };
        if !sni.is_empty() && !tls_map.contains_key("server_name") {
            tls_map.set_val("server_name", json!(sni));
        }
        if !src.openvpn_ca.trim().is_empty() && !tls_map.contains_key("certificate") {
            tls_map.set_val("certificate", json!(src.openvpn_ca.trim()));
        }
        if !src.openvpn_cert.trim().is_empty() && !tls_map.contains_key("client_certificate") {
            tls_map.insert(
                "client_certificate".to_string(),
                json!(src.openvpn_cert.trim()),
            );
        }
        if !src.openvpn_key.trim().is_empty() && !tls_map.contains_key("client_key") {
            tls_map.set_val("client_key", json!(src.openvpn_key.trim()));
        }
        if !tls_map.contains_key("control_wrap") {
            if !src.openvpn_tls_crypt.trim().is_empty() {
                let raw_crypt = src.openvpn_tls_crypt.trim();
                let wrap_type = if raw_crypt.to_ascii_lowercase().contains("tls-crypt-v2") {
                    "tls_crypt_v2"
                } else {
                    "tls_crypt"
                };
                tls_map.insert(
                    "control_wrap".to_string(),
                    json!({ "type": wrap_type, "key": raw_crypt }),
                );
            } else if !src.openvpn_tls_auth.trim().is_empty() {
                let mut cw = Map::new();
                cw.set_str("type", "tls_auth");
                cw.set_val("key", json!(src.openvpn_tls_auth.trim()));
                if let Some(kd) = normalize_ovpn_key_direction(&src.openvpn_key_direction) {
                    cw.set_val("direction", json!(kd));
                }
                tls_map.insert("control_wrap".to_string(), Value::Object(cw));
            }
        }
        if !tls_map.is_empty() {
            obj.insert("tls".to_string(), Value::Object(tls_map));
        }
    }

    let mut val = Value::Object(obj);
    normalize_openvpn_client_endpoint(&mut val);
    Some((tag, val))
}

pub(crate) fn is_usable_external_sub_host(raw: &str) -> bool {
    let bare = extract_host_only(raw.trim()).to_ascii_lowercase();
    if bare.is_empty()
        || matches!(
            bare.as_str(),
            "0.0.0.0" | "127.0.0.1" | "localhost" | "::" | "::1" | "invalid"
        )
        || bare.ends_with(".localhost")
        || bare.ends_with(".invalid")
    {
        return false;
    }
    if let Ok(ip) = bare.parse::<std::net::IpAddr>()
        && (ip.is_loopback() || ip.is_unspecified())
    {
        return false;
    }
    true
}

/// Precomputed per-call snapshot of expanded source outbounds and raw selector/group tag maps.
///
/// Built once per planning or cache-sync pass (`PreparedSources::build`) so callers avoid
/// repeatedly rebuilding `build_all_source_outbounds` across sections, filters, and balancers.
pub(crate) struct PreparedSources {
    pub(crate) all_built: HashMap<String, Vec<(String, Value, bool)>>,
    pub(crate) raw_source_tag_map: HashMap<String, Vec<String>>,
    pub(crate) raw_group_tag_map: HashMap<String, Vec<String>>,
}

impl PreparedSources {
    pub(crate) fn build(store: &RouterStoreData) -> Self {
        let all_built = build_all_source_outbounds(store);
        let mut raw_source_tag_map: HashMap<String, Vec<String>> =
            HashMap::with_capacity(store.outbound_sources.len());
        let mut raw_outbounds: Vec<&Value> = Vec::new();
        let mut seen_source_ids: HashSet<&str> =
            HashSet::with_capacity(store.outbound_sources.len());
        for src in &store.outbound_sources {
            if !seen_source_ids.insert(src.id.as_str()) {
                continue;
            }
            let pairs = all_built.get(&src.id).map(Vec::as_slice).unwrap_or(&[]);
            let mut tags = Vec::new();
            for (tag, obj, visible) in pairs {
                if *visible {
                    tags.push(tag.clone());
                    raw_outbounds.push(obj);
                }
            }
            raw_source_tag_map.insert(src.id.clone(), tags);
        }
        let raw_group_tag_map = build_outbound_group_map_with_outbounds(
            &store.outbound_groups,
            &store.outbound_sources,
            &raw_source_tag_map,
            &raw_outbounds,
        );
        Self {
            all_built,
            raw_source_tag_map,
            raw_group_tag_map,
        }
    }

    pub(crate) fn visible_outbound_refs(&self, store: &RouterStoreData) -> Vec<&Value> {
        let mut out: Vec<&Value> = Vec::new();
        let mut seen_source_ids: HashSet<&str> =
            HashSet::with_capacity(store.outbound_sources.len());
        for src in &store.outbound_sources {
            if !seen_source_ids.insert(src.id.as_str()) {
                continue;
            }
            if let Some(pairs) = self.all_built.get(&src.id) {
                for (_, obj, visible) in pairs {
                    if *visible {
                        out.push(obj);
                    }
                }
            }
        }
        out
    }
}

pub(crate) fn collect_section_direct_candidate_tags(
    sec: &RoutingSection,
    source_tag_map: &HashMap<String, Vec<String>>,
    group_tag_map: &HashMap<String, Vec<String>>,
    out: &mut Vec<String>,
) {
    let mut push_list = |tags: Option<&Vec<String>>| {
        if let Some(tags) = tags {
            for t in tags {
                if !out.contains(t) {
                    out.push(t.clone());
                }
            }
        }
    };
    for sref in &sec.outbound_source_refs {
        push_list(source_tag_map.get(sref));
    }
    if !sec.outbound_group_ref.is_empty() {
        push_list(group_tag_map.get(&sec.outbound_group_ref));
    }
    for gref in &sec.outbound_group_refs {
        push_list(group_tag_map.get(gref));
    }
}

#[cfg(test)]
pub fn resolve_outbound_group_member_tags(store: &RouterStoreData) -> HashMap<String, Vec<String>> {
    PreparedSources::build(store).raw_group_tag_map
}

fn section_allows_all_enabled_sources_fallback(sec: &RoutingSection) -> bool {
    if section_effective_builtin_outbound(sec).is_some() {
        return false;
    }
    if !sec.outbound_source_refs.is_empty()
        || !sec.outbound_group_ref.trim().is_empty()
        || !sec.outbound_group_refs.is_empty()
        || !sec.section_refs.is_empty()
    {
        return false;
    }
    let ct = sec.connection_type.trim().to_ascii_lowercase();
    if matches!(
        ct.as_str(),
        "fptn" | "csqtt" | "wdtt" | "desync" | "tailscale" | "direct" | "block"
    ) {
        return false;
    }
    ct.is_empty()
        || matches!(
            ct.as_str(),
            "proxy" | "group" | "auto" | "urltest" | "selector"
        )
}

fn collect_enabled_source_candidate_tags(
    sources: &[OutboundSource],
    source_tag_map: &HashMap<String, Vec<String>>,
    out: &mut Vec<String>,
) {
    for src in sources.iter().filter(|s| s.enabled) {
        if let Some(tags) = source_tag_map.get(&src.id) {
            for t in tags {
                if !out.contains(t) {
                    out.push(t.clone());
                }
            }
        }
    }
}

pub(crate) fn resolve_section_allowed_member_tags_with_prepared(
    store: &RouterStoreData,
    sec: &RoutingSection,
    prepared: &PreparedSources,
) -> Option<std::collections::HashSet<String>> {
    let sec_spec = resolve_section_filter_spec(sec);
    let dash_spec = resolve_section_dashboard_filter_spec(sec);
    if sec.outbound_group_ref.trim().is_empty()
        && sec.outbound_group_refs.is_empty()
        && sec_spec.is_none()
        && dash_spec.is_none()
    {
        return None;
    }

    let mut candidate_tags: Vec<String> = Vec::new();
    collect_section_direct_candidate_tags(
        sec,
        &prepared.raw_source_tag_map,
        &prepared.raw_group_tag_map,
        &mut candidate_tags,
    );
    if candidate_tags.is_empty()
        && (sec_spec.is_some() || dash_spec.is_some())
        && section_allows_all_enabled_sources_fallback(sec)
    {
        collect_enabled_source_candidate_tags(
            &store.outbound_sources,
            &prepared.raw_source_tag_map,
            &mut candidate_tags,
        );
    }

    let raw_outbounds = prepared.visible_outbound_refs(store);
    candidate_tags = filter_section_subscription_keywords(
        candidate_tags,
        sec,
        &store.outbound_sources,
        &prepared.raw_source_tag_map,
        &raw_outbounds,
    );
    if let Some(sec_spec) = sec_spec {
        candidate_tags = apply_server_filter_spec(
            &candidate_tags,
            &sec_spec,
            &store.outbound_sources,
            &prepared.raw_source_tag_map,
            &raw_outbounds,
        );
    }
    if let Some(dash_spec) = dash_spec {
        let narrowed = apply_server_filter_spec(
            &candidate_tags,
            &dash_spec,
            &store.outbound_sources,
            &prepared.raw_source_tag_map,
            &raw_outbounds,
        );
        if !narrowed.is_empty() {
            candidate_tags = narrowed;
        }
    }

    Some(candidate_tags.into_iter().collect())
}

pub fn compile_core_config(store: &RouterStoreData) -> anyhow::Result<Value> {
    compile_core_config_with_wan6(store, crate::store::detect_wan6_runtime_available())
}

pub fn resolve_section_outbound_tags(store: &RouterStoreData) -> HashMap<String, String> {
    let mut tags = HashMap::new();
    let _ = compile_core_config_inner(
        store,
        crate::store::detect_wan6_runtime_available(),
        Some(&mut tags),
    );
    tags
}

pub fn compile_core_config_with_wan6(
    store: &RouterStoreData,
    wan6_available: bool,
) -> anyhow::Result<Value> {
    compile_core_config_inner(store, wan6_available, None)
}

pub fn compile_core_config_v1_yaml(store: &RouterStoreData) -> anyhow::Result<Value> {
    let legacy = compile_core_config(store)?;
    Ok(crate::yaml_codec::migrate_legacy_json_to_tachyon_v1(
        &legacy,
    ))
}

pub fn compile_core_config_v1_yaml_with_wan6(
    store: &RouterStoreData,
    wan6_available: bool,
) -> anyhow::Result<Value> {
    let legacy = compile_core_config_with_wan6(store, wan6_available)?;
    Ok(crate::yaml_codec::migrate_legacy_json_to_tachyon_v1(
        &legacy,
    ))
}

fn compile_core_config_inner(
    store: &RouterStoreData,
    wan6_available: bool,
    section_tags_out: Option<&mut HashMap<String, String>>,
) -> anyhow::Result<Value> {
    compile_core_config_with_rt_dir(store, wan6_available, None, section_tags_out, None)
}

#[cfg(all(test, feature = "adguard-hosts"))]
pub(crate) fn compile_core_config_with_adguard_dir(
    store: &RouterStoreData,
    wan6_available: bool,
    rt_dir: &std::path::Path,
) -> anyhow::Result<Value> {
    compile_core_config_with_rt_dir(store, wan6_available, None, None, Some(rt_dir))
}

#[cfg(all(test, feature = "server-inbounds"))]
fn compile_core_config_with_lan_env(
    store: &RouterStoreData,
    wan6_available: bool,
    lan_override: Option<(&str, &[String])>,
    section_tags_out: Option<&mut HashMap<String, String>>,
) -> anyhow::Result<Value> {
    compile_core_config_with_rt_dir(store, wan6_available, lan_override, section_tags_out, None)
}

struct CompiledSourceOutbounds {
    source_tag_map: HashMap<String, Vec<String>>,
    outbounds: Vec<Value>,
    endpoints: Vec<Value>,
    ts_dns_metas: Vec<TailscaleEndpointDnsMeta>,
}

fn collect_compiled_source_outbounds(
    store: &RouterStoreData,
    seen_outbound_tags: &mut HashMap<String, bool>,
) -> CompiledSourceOutbounds {
    let mut all_built = build_all_source_outbounds(store);
    let mut source_tag_map: HashMap<String, Vec<String>> = HashMap::new();
    let mut outbounds: Vec<Value> = Vec::new();
    let mut endpoints: Vec<Value> = Vec::new();
    let mut ts_dns_metas: Vec<TailscaleEndpointDnsMeta> = Vec::new();

    for src in &store.outbound_sources {
        let pairs = all_built.remove(&src.id).unwrap_or_default();
        let mut tags = Vec::new();
        for (tag, mut obj, visible_in_selector) in pairs {
            if matches!(
                obj.get("type").and_then(Value::as_str),
                Some("openvpn-client" | "openvpn")
            ) {
                normalize_openvpn_client_endpoint(&mut obj);
                if visible_in_selector {
                    tags.push(tag.clone());
                }
                if let std::collections::hash_map::Entry::Vacant(e) = seen_outbound_tags.entry(tag)
                {
                    e.insert(true);
                    endpoints.push(obj);
                }
                continue;
            }
            if obj.get("type").and_then(Value::as_str) == Some("tailscale") {
                let dns_overrides = if src.source_type == "tailscale" {
                    Some((
                        src.tailscale_accept_dns,
                        src.tailscale_accept_default_resolvers,
                    ))
                } else {
                    None
                };
                let (ep_obj, meta) =
                    normalize_imported_tailscale_endpoint(obj, &tag, dns_overrides);
                let ep_tag = meta.ep_tag.clone();
                if visible_in_selector {
                    tags.push(ep_tag.clone());
                }
                if let std::collections::hash_map::Entry::Vacant(e) =
                    seen_outbound_tags.entry(ep_tag)
                {
                    e.insert(true);
                    ts_dns_metas.push(meta);
                    endpoints.push(ep_obj);
                }
                continue;
            }
            if visible_in_selector {
                tags.push(tag.clone());
            }
            if let std::collections::hash_map::Entry::Vacant(e) = seen_outbound_tags.entry(tag) {
                e.insert(true);
                outbounds.push(obj);
            }
        }
        source_tag_map.insert(src.id.clone(), tags);
    }

    CompiledSourceOutbounds {
        source_tag_map,
        outbounds,
        endpoints,
        ts_dns_metas,
    }
}

#[cfg(feature = "monitoring-full")]
pub(crate) fn resolve_section_selector_members_and_default(
    store: &RouterStoreData,
    section_id: &str,
) -> Option<(Vec<String>, String)> {
    let target_sec = store
        .sections
        .iter()
        .find(|s| s.id == section_id && s.enabled)?;
    let mut cloned_sec = target_sec.clone();
    cloned_sec.active_selected_tag.clear();

    let mut seen_outbound_tags: HashMap<String, bool> = HashMap::new();
    let CompiledSourceOutbounds {
        source_tag_map,
        mut outbounds,
        mut endpoints,
        mut ts_dns_metas,
    } = collect_compiled_source_outbounds(store, &mut seen_outbound_tags);

    let bal_map: HashMap<&str, &BalancerConfig> =
        store.balancers.iter().map(|b| (b.id.as_str(), b)).collect();
    let sec_map: HashMap<&str, &RoutingSection> = store
        .sections
        .iter()
        .map(|s| {
            (
                s.id.as_str(),
                if s.id == section_id { &cloned_sec } else { s },
            )
        })
        .collect();
    let group_tag_map = build_outbound_group_map_with_outbounds(
        &store.outbound_groups,
        &store.outbound_sources,
        &source_tag_map,
        &outbounds,
    );

    let mut visited_secs = Vec::new();
    let resolved_tag = resolve_section_outbound(
        &cloned_sec,
        &store.outbound_sources,
        &source_tag_map,
        &group_tag_map,
        &sec_map,
        &bal_map,
        &mut outbounds,
        &mut endpoints,
        &mut ts_dns_metas,
        &mut seen_outbound_tags,
        &mut visited_secs,
    );

    let sel_tag = format!("sel-{section_id}");
    if resolved_tag != sel_tag {
        return None;
    }
    let sel_obj = outbounds
        .iter()
        .find(|o| o.get("tag").and_then(Value::as_str) == Some(sel_tag.as_str()))?;
    let members: Vec<String> = sel_obj
        .get("outbounds")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    let default_tag = sel_obj
        .get("default")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .or_else(|| members.first().cloned())
        .unwrap_or_default();
    Some((members, default_tag))
}

pub(crate) fn resolve_dns_inbound_bind(
    platform: crate::platform::PlatformKind,
    settings: &GlobalSettings,
    ipv6_active: bool,
) -> (&'static str, u16) {
    if platform.is_entware() {
        if settings
            .entware_dns_mode
            .trim()
            .eq_ignore_ascii_case("override")
        {
            ("0.0.0.0", 53)
        } else {
            let port = if settings.entware_dns_port > 0 {
                settings.entware_dns_port
            } else {
                1053
            };
            let dual = ipv6_active && platform.is_keenetic() && settings.selected_policies();
            (if dual { "::" } else { "0.0.0.0" }, port)
        }
    } else {
        ("127.0.0.42", 53)
    }
}

fn section_effective_builtin_outbound(sec: &RoutingSection) -> Option<&'static str> {
    let act = sec.action.trim().to_ascii_lowercase();
    match act.as_str() {
        "bypass" | "direct" | "hosts" => return Some("direct"),
        "block" | "reject" => return Some("block"),
        _ => {}
    }
    match sec.connection_type.trim().to_ascii_lowercase().as_str() {
        "bypass" | "direct" | "hosts" => Some("direct"),
        "block" | "reject" => Some("block"),
        _ => None,
    }
}

fn is_section_bypass_or_direct(sec: &RoutingSection) -> bool {
    matches!(
        sec.action.trim().to_ascii_lowercase().as_str(),
        "bypass" | "direct"
    ) || matches!(
        sec.connection_type.trim().to_ascii_lowercase().as_str(),
        "bypass" | "direct"
    )
}

fn is_known_ip_only_community_ruleset_tag(tag: &str) -> bool {
    let Some(rest) = tag.strip_prefix("trs-") else {
        return false;
    };
    matches!(
        rest.to_ascii_lowercase().as_str(),
        "vps_clouds"
            | "et_spamhaus_block"
            | "hagezi_tif_ip_block"
            | "botnet_attackers_ip_block"
            | "discord_voice"
            | "tor"
    )
}

fn is_ip_only_ruleset_tag(tag: &str, rule_sets: &[Value]) -> bool {
    if tag.starts_with("geoip-")
        || tag.starts_with("trs-geoip_")
        || tag.ends_with("-subnets-ruleset")
        || is_known_ip_only_community_ruleset_tag(tag)
    {
        return true;
    }
    if tag.starts_with("custom-local-")
        && let Some(entry) = rule_sets
            .iter()
            .find(|rs| rs.get("tag").and_then(Value::as_str) == Some(tag))
        && entry.get("format").and_then(Value::as_str) == Some("source")
        && let Some(path) = entry.get("path").and_then(Value::as_str)
        && local_json_ruleset_is_ip_only(path)
    {
        return true;
    }
    if let Some(entry) = rule_sets
        .iter()
        .find(|rs| rs.get("tag").and_then(Value::as_str) == Some(tag))
        && entry.get("type").and_then(Value::as_str) == Some("inline")
    {
        let rules_arr = entry.get("rules").and_then(Value::as_array);
        let has_domain = rules_arr.is_some_and(|arr| {
            arr.iter().any(|r| {
                r.as_object().is_some_and(|m| {
                    m.keys().any(|k| {
                        matches!(
                            k.as_str(),
                            "domain" | "domain_suffix" | "domain_keyword" | "domain_regex"
                        )
                    })
                })
            })
        });
        let has_ip = rules_arr.is_some_and(|arr| {
            arr.iter()
                .any(|r| r.as_object().is_some_and(|m| m.contains_key("ip_cidr")))
        });
        if has_ip && !has_domain {
            return true;
        }
    }
    false
}

fn rule_matches_ip_criteria(rule: &Value, rule_sets: &[Value]) -> bool {
    let Some(obj) = rule.as_object() else {
        return false;
    };
    if obj.contains_key("ip_cidr") {
        return true;
    }
    if let Some(rs_val) = obj.get("rule_set") {
        let tags: Vec<&str> = match rs_val {
            Value::String(s) => vec![s.as_str()],
            Value::Array(arr) => arr.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        for tag in tags {
            if is_ip_only_ruleset_tag(tag, rule_sets) {
                return true;
            }
            if let Some(svc) = tag.strip_prefix("trs-")
                && community_service_has_subnet_list(svc)
            {
                return true;
            }
        }
    }
    if let Some(subs) = obj.get("rules").and_then(Value::as_array) {
        return subs.iter().any(|s| rule_matches_ip_criteria(s, rule_sets));
    }
    false
}

fn merge_mac_scope_with_fallback(
    extracted: Option<Value>,
    fallback_macs: &[String],
) -> Option<Value> {
    let mut macs = Vec::new();
    match extracted {
        Some(Value::String(s)) => {
            if let Some(m) = crate::store::normalize_lladdr(&s) {
                push_unique_str(&mut macs, &m);
            }
        }
        Some(Value::Array(arr)) => {
            for item in arr {
                if let Some(s) = item.as_str()
                    && let Some(m) = crate::store::normalize_lladdr(s)
                {
                    push_unique_str(&mut macs, &m);
                }
            }
        }
        _ => {}
    }
    for m in crate::store::collect_normalized_lladdrs(fallback_macs) {
        push_unique_str(&mut macs, &m);
    }
    (!macs.is_empty()).then(|| json!(macs))
}

fn emit_scoped_ip_resolve_rule(
    rules: &mut Vec<Value>,
    wrapped: &Value,
    fallback_macs: &[String],
    resolve_dns_server: Option<&str>,
    emitted_ip_resolve_keys: &mut HashSet<String>,
) {
    let src_scope = extract_rule_source_ip_cidr(wrapped);
    let mac_scope =
        merge_mac_scope_with_fallback(extract_rule_source_mac_address(wrapped), fallback_macs);
    let rkey = format!(
        "{}|{}|{}",
        resolve_dns_server.unwrap_or(""),
        src_scope.as_ref().map(Value::to_string).unwrap_or_default(),
        mac_scope.as_ref().map(Value::to_string).unwrap_or_default(),
    );
    if emitted_ip_resolve_keys.insert(rkey) {
        let mut res_rule = json!({
            "action": "resolve"
        });
        if let Some(srv) = resolve_dns_server {
            res_rule.set_val("server", json!(srv));
        }
        if let Some(src) = src_scope {
            res_rule["source_ip_cidr"] = src;
        }
        if let Some(mac) = mac_scope {
            res_rule["source_mac_address"] = mac;
        }
        rules.push(res_rule);
    }
}

#[allow(clippy::too_many_arguments)]
fn maybe_emit_ip_pre_resolve(
    rules: &mut Vec<Value>,
    wrapped: &Value,
    fallback_macs: &[String],
    rule_sets: &[Value],
    fakeip_enabled: bool,
    pre_resolve_ip: bool,
    target_outbound_tag: &str,
    has_following_catchall: bool,
    resolve_dns_server: Option<&str>,
    emitted_ip_resolve_keys: &mut HashSet<String>,
) {
    if fakeip_enabled
        && wrapped.get("action").and_then(Value::as_str) != Some("resolve")
        && (pre_resolve_ip || (target_outbound_tag == "direct" && has_following_catchall))
        && rule_matches_ip_criteria(wrapped, rule_sets)
    {
        emit_scoped_ip_resolve_rule(
            rules,
            wrapped,
            fallback_macs,
            resolve_dns_server,
            emitted_ip_resolve_keys,
        );
    }
}

fn extract_rule_scope_field(rule: &Value, key: &str) -> Option<Value> {
    let obj = rule.as_object()?;
    if let Some(val) = obj.get(key) {
        return Some(val.clone());
    }
    if obj.get("type").and_then(Value::as_str) == Some("logical")
        && obj.get("mode").and_then(Value::as_str) == Some("and")
        && !obj.get("invert").and_then(Value::as_bool).unwrap_or(false)
        && let Some(subs) = obj.get("rules").and_then(Value::as_array)
    {
        for sub in subs {
            if sub.get("invert").and_then(Value::as_bool).unwrap_or(false) {
                continue;
            }
            if let Some(val) = sub.get(key) {
                return Some(val.clone());
            }
        }
    }
    None
}

fn extract_rule_source_ip_cidr(rule: &Value) -> Option<Value> {
    extract_rule_scope_field(rule, "source_ip_cidr")
}

fn extract_rule_source_mac_address(rule: &Value) -> Option<Value> {
    extract_rule_scope_field(rule, "source_mac_address")
}

fn compile_core_config_with_rt_dir(
    store: &RouterStoreData,
    wan6_available: bool,
    lan_override: Option<(&str, &[String])>,
    mut section_tags_out: Option<&mut HashMap<String, String>>,
    adguard_rt_dir_override: Option<&std::path::Path>,
) -> anyhow::Result<Value> {
    crate::keenetic_policy::validate(store)?;
    let ipv6_state = crate::store::resolve_effective_ipv6_state(&store.settings, wan6_available);
    let ipv6_active = ipv6_state.is_active();
    let (source_dns_v4, source_dns_v6) = collect_source_aware_dns_cidrs(store, ipv6_active);
    let has_source_dns = !source_dns_v4.is_empty() || !source_dns_v6.is_empty();
    let has_excluded_dns = has_excluded_dns_bypass(store);
    let mut inbounds: Vec<Value> = Vec::new();
    let mut outbounds: Vec<Value> = Vec::new();
    let mut rules: Vec<Value> = Vec::new();
    let mut rule_sets: Vec<Value> = Vec::new();
    let mut seen_rule_sets: HashMap<String, bool> = HashMap::new();
    let mut seen_outbound_tags: HashMap<String, bool> = HashMap::new();

    let is_tachyon_core = !store
        .settings
        .engine_variant
        .to_ascii_lowercase()
        .contains("sing-box")
        && !store
            .settings
            .core_bin_path
            .to_ascii_lowercase()
            .contains("sing-box");

    // 1. Primary router interception inbound (`tproxy` :1602 or `tun` tun0)
    match store.settings.proxy_mode.as_str() {
        "tun" => {
            let tun_v4 = crate::store::effective_tun_inet4(&store.settings);
            let mut tun_addrs = vec![json!(tun_v4)];
            if let Some(tun_v6) = crate::store::effective_tun_inet6(&store.settings, ipv6_state) {
                tun_addrs.push(json!(tun_v6));
            }
            let mut tun_obj = json!({
                "type": "tun",
                "tag": "tun-in",
                "interface_name": store.settings.tun_interface,
                "address": tun_addrs,
                "mtu": store.settings.tun_mtu,
                "auto_route": store.settings.tun_auto_route,
                "strict_route": store.settings.tun_auto_route,
                "gso": store.settings.tun_gso,
                "endpoint_independent_nat": store.settings.tun_endpoint_independent_nat,
                "stack": store.settings.tun_stack
            });
            if !store.settings.tun_udp_timeout.trim().is_empty() {
                tun_obj.set_val("udp_timeout", json!(store.settings.tun_udp_timeout.trim()));
            }
            if !store.settings.excluded_ips.is_empty() {
                let mut excl: Vec<String> = Vec::new();
                for tok in &store.settings.excluded_ips {
                    if let Some(cidr) = parse_valid_cidr_token(tok)
                        && (ipv6_active || !cidr.contains(':'))
                        && !excl.contains(&cidr)
                    {
                        excl.push(cidr);
                    }
                }
                if !excl.is_empty() {
                    tun_obj.set_val("route_exclude_address", json!(excl));
                }
            }
            inbounds.push(tun_obj);
        }
        "socks" => {
            inbounds.push(json!({
                "type": "mixed",
                "tag": "mixed-in",
                "listen": if ipv6_active { "::" } else { "0.0.0.0" },
                "listen_port": 1080
            }));
        }
        "ebpf" => {
            let ebpf_policy = crate::net_stack::build_ebpf_policy_json(store, ipv6_active);
            let ebpf_ifaces = crate::net_stack::effective_ebpf_interfaces(store);
            let mut ebpf_obj = json!({
                "type": "ebpf",
                "tag": "ebpf-in",
                "listen": if ipv6_active { "::" } else { "0.0.0.0" },
                "listen_port": 1602,
                "tcp_fast_open": true,
                "udp_fragment": true,
                "interfaces": ebpf_ifaces,
                "mode": ebpf_policy["mode"],
                "tproxy_mark": 0x2000_0000u32,
                "bypass_mark": 0x4000_0000u32,
                "route_table": 100u32,
                "auto_route": false,
                "fallback_tproxy": store.settings.ebpf_auto_fallback_tproxy,
                "stats_enabled": store.settings.ebpf_stats_enabled,
                "dscp_enabled": store.settings.ebpf_dscp_enabled,
                "bypass_private": true,
                "auto_sync_fakeip": true,
                "direct_cidrs": ebpf_policy["direct_cidrs"],
                "proxy_cidrs": ebpf_policy["proxy_cidrs"],
                "clients": ebpf_policy["clients"],
                "dscp_rules": ebpf_policy["dscp_rules"]
            });
            if let Some(dscp) = ebpf_policy.get("default_dscp") {
                ebpf_obj["default_dscp"] = dscp.clone();
            }
            if is_tachyon_core && store.settings.tun_endpoint_independent_nat {
                ebpf_obj.set_bool("fullcone", true);
            }
            inbounds.push(ebpf_obj);
        }
        _ => {
            let mut tproxy_obj = json!({
                "type": "tproxy",
                "tag": "tproxy-in",
                "listen": if ipv6_active { "::" } else { "0.0.0.0" },
                "listen_port": 1602,
                "tcp_fast_open": true,
                "udp_fragment": true
            });
            if is_tachyon_core && store.settings.tun_endpoint_independent_nat {
                tproxy_obj.set_bool("fullcone", true);
            }
            inbounds.push(tproxy_obj);
        }
    }

    // Keep the Entware listener and both address families of REDIRECT in sync.
    let (dns_in_listen, dns_in_port) = resolve_dns_inbound_bind(
        crate::platform::detect_platform(),
        &store.settings,
        ipv6_active,
    );
    inbounds.push(json!({
        "type": "direct",
        "tag": "dns-in",
        "listen": dns_in_listen,
        "listen_port": dns_in_port
    }));
    if has_source_dns {
        inbounds.push(json!({
            "type": "direct",
            "tag": "source-dns-in",
            "listen": if ipv6_active { "::" } else { "0.0.0.0" },
            "listen_port": SOURCE_DNS_INBOUND_PORT
        }));
    }
    if has_excluded_dns {
        inbounds.push(json!({
            "type": "direct",
            "tag": "excluded-dns-in",
            "listen": if ipv6_active { "::" } else { "0.0.0.0" },
            "listen_port": EXCLUDED_DNS_INBOUND_PORT
        }));
    }

    // Optional Direct Bypass SOCKS5/HTTP port (`settings.direct_bypass_enabled`)
    if store.settings.direct_bypass_enabled && store.settings.direct_bypass_port > 0 {
        inbounds.push(json!({
            "type": "mixed",
            "tag": "direct-bypass-in",
            "listen": if ipv6_active { "::" } else { "0.0.0.0" },
            "listen_port": store.settings.direct_bypass_port
        }));
        rules.push(json!({
            "inbound": ["direct-bypass-in"],
            "outbound": "direct"
        }));
    }

    // Router-hosted Inbound Servers & Endpoints
    let mut ts_dns_metas: Vec<TailscaleEndpointDnsMeta> = Vec::new();
    let mut endpoints: Vec<Value> = Vec::new();
    #[cfg_attr(not(feature = "server-inbounds"), allow(unused_mut))]
    let mut server_endpoint_tags: HashSet<String> = HashSet::new();
    #[cfg(feature = "server-inbounds")]
    for srv in store.servers.iter().filter(|s| s.enabled) {
        if matches!(srv.protocol.as_str(), "awg" | "wireguard" | "tailscale") {
            if let Some(ep) = build_endpoint_server(srv) {
                if let Some(ep_tag) = ep.get("tag").and_then(Value::as_str) {
                    server_endpoint_tags.insert(ep_tag.to_string());
                    if srv.protocol == "tailscale" {
                        seen_outbound_tags.insert(ep_tag.to_string(), true);
                        ts_dns_metas.push(TailscaleEndpointDnsMeta {
                            ep_tag: ep_tag.to_string(),
                            is_server: true,
                            accept_dns: srv.tailscale_accept_dns,
                            accept_default_resolvers: srv.tailscale_accept_default_resolvers,
                            advertise_exit_node: srv.tailscale_advertise_exit_node,
                        });
                    }
                }
                endpoints.push(ep);
            }
        } else {
            for inb in build_inbound_servers(srv) {
                inbounds.push(inb);
            }
        }
    }

    // Track all configured inbound/endpoint/section/daemon ports before emitting internal loopback inbounds
    let mut used_ports: HashSet<u16> = HashSet::new();
    for inb in &inbounds {
        if let Some(p) = inb.get("listen_port").and_then(Value::as_u64)
            && let Ok(port) = u16::try_from(p)
            && port > 0
        {
            used_ports.insert(port);
        }
    }
    for ep in &endpoints {
        if let Some(p) = ep.get("listen_port").and_then(Value::as_u64)
            && let Ok(port) = u16::try_from(p)
            && port > 0
        {
            used_ports.insert(port);
        }
    }
    for sec in store.sections.iter().filter(|s| s.enabled) {
        if sec.action != "dns"
            && sec.connection_type != "dns"
            && sec.mixed_proxy_enabled
            && sec.mixed_proxy_port > 0
        {
            used_ports.insert(sec.mixed_proxy_port);
        }
    }
    if store.settings.listen_port > 0 {
        used_ports.insert(store.settings.listen_port);
    }
    let clash_port_check = extract_host_port(&store.settings.clash_api_addr, 0);
    if clash_port_check > 0 {
        used_ports.insert(clash_port_check);
    }

    // Internal loopback mixed inbound for daemon services (e.g. Telegram bot auto-proxy)
    let service_mixed_port = allocate_loopback_port(4534, &mut used_ports);
    inbounds.push(json!({
        "type": "mixed",
        "tag": "service-mixed-in",
        "listen": "127.0.0.1",
        "listen_port": service_mixed_port
    }));

    // 2. Collect all outbounds from `outbound_sources` with global tag uniqueness
    let CompiledSourceOutbounds {
        source_tag_map,
        outbounds: mut extra_outbounds,
        endpoints: mut extra_endpoints,
        ts_dns_metas: mut extra_ts_metas,
    } = collect_compiled_source_outbounds(store, &mut seen_outbound_tags);
    outbounds.append(&mut extra_outbounds);
    endpoints.append(&mut extra_endpoints);
    ts_dns_metas.append(&mut extra_ts_metas);

    // Always ensure a default `adaptive-desync-default` outbound exists when any section uses `desync` or `dns_desync_doh_dot` is enabled
    if (store.settings.dns_desync_doh_dot
        || store
            .sections
            .iter()
            .any(|s| s.enabled && s.connection_type == "desync"))
        && !seen_outbound_tags.contains_key("adaptive-desync-default")
    {
        seen_outbound_tags.insert("adaptive-desync-default".to_string(), true);
        outbounds.push(json!({
            "type": "desync",
            "tag": "adaptive-desync-default",
            "preset": "auto"
        }));
    }

    // Ensure a shared `telegram-ws-bridge` outbound exists when any enabled MTProto server bridges over Telegram WebSocket
    #[cfg(feature = "server-inbounds")]
    if store.servers.iter().any(|srv| {
        srv.enabled
            && srv.protocol == "mtproto"
            && (srv.mtproto_telegram_ws
                || srv.routing_mode.trim().eq_ignore_ascii_case("telegram_ws"))
    }) && !seen_outbound_tags.contains_key("telegram-ws-bridge")
    {
        seen_outbound_tags.insert("telegram-ws-bridge".to_string(), true);
        outbounds.push(json!({
            "type": "mtproto",
            "tag": "telegram-ws-bridge",
            "mode": "telegram-ws"
        }));
    }

    // 3. Build section-scoped selectors / balancers, outbound groups, and route rules
    let cond_map: HashMap<&str, &TrafficCondition> = store
        .conditions
        .iter()
        .map(|c| (c.id.as_str(), c))
        .collect();
    let bal_map: HashMap<&str, &BalancerConfig> =
        store.balancers.iter().map(|b| (b.id.as_str(), b)).collect();
    let sec_map: HashMap<&str, &RoutingSection> =
        store.sections.iter().map(|s| (s.id.as_str(), s)).collect();
    let group_tag_map = build_outbound_group_map_with_outbounds(
        &store.outbound_groups,
        &store.outbound_sources,
        &source_tag_map,
        &outbounds,
    );

    let client_intercept_inbounds: Vec<&'static str> = match store.settings.proxy_mode.as_str() {
        "tun" => vec!["tun-in"],
        "socks" => vec!["mixed-in"],
        "ebpf" => vec!["ebpf-in"],
        _ => vec!["tproxy-in"],
    };

    // Protocol sniff + DNS hijack rule first
    rules.push(build_sniff_route_rule(&store.settings));
    let mut dns_hijack_inbounds: Vec<&'static str> = vec!["dns-in"];
    if has_source_dns {
        dns_hijack_inbounds.push("source-dns-in");
    }
    if has_excluded_dns {
        dns_hijack_inbounds.push("excluded-dns-in");
    }
    rules.push(json!({
        "inbound": dns_hijack_inbounds,
        "action": "hijack-dns"
    }));
    if store.settings.block_doh || crate::store::effective_dns_intercept_all(store) {
        let mut doh_cidrs: Vec<_> = DOH_IPS_V4.iter().map(|ip| format!("{ip}/32")).collect();
        if ipv6_active {
            doh_cidrs.extend(DOH_IPS_V6.iter().map(|ip| format!("{ip}/128")));
        }
        rules.push(json!({
            "inbound": &client_intercept_inbounds,
            "network": ["tcp", "udp"],
            "port": [443, 853],
            "ip_cidr": doh_cidrs,
            "action": "reject"
        }));
    }

    if !store.settings.excluded_ips.is_empty() {
        let global_excl = resolve_device_targets_to_cidrs(&store.settings.excluded_ips);
        if !global_excl.is_empty() {
            // Scope global excluded_ips bypass to the transparent client interception inbound
            // so excluded LAN hosts can still explicitly connect to section mixed-sec-* ports.
            rules.push(json!({
                "inbound": &client_intercept_inbounds,
                "source_ip_cidr": global_excl,
                "outbound": "direct"
            }));
        }
    }

    // Optional dedicated loopback inbound + top-priority route rule for Telegram bot section override
    #[cfg(feature = "tg-bot")]
    {
        let tg_sec_ref = store.telegram.bot_proxy_section.trim();
        if !tg_sec_ref.is_empty() {
            let tg_out = if tg_sec_ref.eq_ignore_ascii_case("direct") {
                Some("direct".to_string())
            } else if let Some(sec) = store.sections.iter().find(|s| {
                s.enabled
                    && s.action != "dns"
                    && s.connection_type != "dns"
                    && (s.id == tg_sec_ref || s.label.eq_ignore_ascii_case(tg_sec_ref))
            }) {
                let mut visited_secs = Vec::new();
                Some(resolve_section_outbound(
                    sec,
                    &store.outbound_sources,
                    &source_tag_map,
                    &group_tag_map,
                    &sec_map,
                    &bal_map,
                    &mut outbounds,
                    &mut endpoints,
                    &mut ts_dns_metas,
                    &mut seen_outbound_tags,
                    &mut visited_secs,
                ))
            } else {
                None
            };
            if let Some(tg_out) = tg_out {
                let tg_bot_port = allocate_loopback_port(4535, &mut used_ports);
                inbounds.push(json!({
                    "type": "mixed",
                    "tag": "tg-bot-in",
                    "listen": "127.0.0.1",
                    "listen_port": tg_bot_port
                }));
                rules.push(json!({
                    "inbound": ["tg-bot-in"],
                    "outbound": tg_out
                }));
            }
        }
    }

    // Optional dedicated loopback inbound + top-priority route rule for WARP registration proxy override
    let warp_sec_ref = store
        .settings
        .warp_proxy_section
        .trim()
        .strip_prefix("netif:")
        .unwrap_or(store.settings.warp_proxy_section.trim())
        .trim();
    if !warp_sec_ref.is_empty() {
        let warp_out = if warp_sec_ref.eq_ignore_ascii_case("direct") {
            Some("direct".to_string())
        } else if let Some(sec) = store.sections.iter().find(|s| {
            s.enabled
                && s.action != "dns"
                && s.connection_type != "dns"
                && (s.id == warp_sec_ref || s.label.eq_ignore_ascii_case(warp_sec_ref))
        }) {
            let mut visited_secs = Vec::new();
            Some(resolve_section_outbound(
                sec,
                &store.outbound_sources,
                &source_tag_map,
                &group_tag_map,
                &sec_map,
                &bal_map,
                &mut outbounds,
                &mut endpoints,
                &mut ts_dns_metas,
                &mut seen_outbound_tags,
                &mut visited_secs,
            ))
        } else {
            None
        };
        if let Some(warp_out) = warp_out {
            let warp_reg_port = allocate_loopback_port(4536, &mut used_ports);
            inbounds.push(json!({
                "type": "mixed",
                "tag": "warp-reg-in",
                "listen": "127.0.0.1",
                "listen_port": warp_reg_port
            }));
            rules.push(json!({
                "inbound": ["warp-reg-in"],
                "outbound": warp_out
            }));
        }
    }

    // Parental control (7 categories, SafeSearch, pause/quota, DoH block) & Schedule rules
    #[cfg(feature = "parental")]
    #[cfg(feature = "parental")]
    let safe_search_ips: Vec<String> = {
        let now_unix = unix_now_secs();
        let mut safe_search_ips: Vec<String> = Vec::new();
        for prof in store.profiles.iter().filter(|p| p.enabled) {
            let dev_ips = resolve_device_targets_to_cidrs(&prof.device_ips);
            if dev_ips.is_empty() {
                continue;
            }
            if prof.safe_search {
                for ip in &dev_ips {
                    if !safe_search_ips.contains(ip) {
                        safe_search_ips.push(ip.clone());
                    }
                }
            }
            let quota_exhausted =
                prof.daily_quota_minutes > 0 && prof.used_minutes_today >= prof.daily_quota_minutes;
            if prof.paused_until_unix > now_unix || quota_exhausted {
                rules.push(json!({
                    "source_ip_cidr": dev_ips,
                    "outbound": "block"
                }));
                continue;
            }
            if prof.block_doh {
                let mut doh_cidrs: Vec<String> =
                    DOH_IPS_V4.iter().map(|ip| format!("{ip}/32")).collect();
                if ipv6_active {
                    doh_cidrs.extend(DOH_IPS_V6.iter().map(|ip| format!("{ip}/128")));
                }
                rules.push(json!({
                    "source_ip_cidr": dev_ips,
                    "ip_cidr": doh_cidrs,
                    "port": [443, 853],
                    "outbound": "block"
                }));
            }
            let mut blocked_doms = prof.blocked_domains.clone();
            for cat in &prof.blocked_categories {
                for dom in parental_category_domains(cat) {
                    if !blocked_doms.iter().any(|d| d == dom) {
                        blocked_doms.push((*dom).to_string());
                    }
                }
            }
            if !blocked_doms.is_empty() {
                rules.push(json!({
                    "source_ip_cidr": dev_ips,
                    "domain_suffix": blocked_doms,
                    "outbound": "block"
                }));
            }
        }

        for sched in store.schedules.iter().filter(|s| s.enabled) {
            if sched.start_time.trim().is_empty() || sched.end_time.trim().is_empty() {
                continue;
            }
            let tw = format_schedule_time_window(&sched.days, &sched.start_time, &sched.end_time);
            if tw.is_empty() || tw == "-" {
                continue;
            }
            let mut raw_device_targets: Vec<String> = sched.device_ips.clone();
            for pref in &sched.profile_refs {
                if let Some(p) = store.profiles.iter().find(|p| p.enabled && &p.id == pref) {
                    for target in &p.device_ips {
                        if !raw_device_targets.contains(target) {
                            raw_device_targets.push(target.clone());
                        }
                    }
                }
            }
            let has_device_targets = raw_device_targets.iter().any(|s| !s.trim().is_empty());
            let ips = resolve_device_targets_to_cidrs(&raw_device_targets);
            if has_device_targets && ips.is_empty() {
                continue;
            }
            let mut sched_doms = sched.blocked_domains.clone();
            for cat in &sched.blocked_categories {
                for dom in parental_category_domains(cat) {
                    if !sched_doms.iter().any(|d| d == dom) {
                        sched_doms.push((*dom).to_string());
                    }
                }
            }
            if ips.is_empty() && sched_doms.is_empty() {
                continue;
            }
            let mut r = Map::new();
            r.set_val("time_window", json!(tw));
            if !ips.is_empty() {
                r.set_val("source_ip_cidr", json!(ips));
            }
            if !sched_doms.is_empty() {
                r.set_val("domain_suffix", json!(sched_doms));
            }
            r.insert(
                "outbound".into(),
                json!(if sched.action == "direct" {
                    "direct"
                } else {
                    "block"
                }),
            );
            rules.push(Value::Object(r));
        }
        safe_search_ips
    };
    #[cfg(not(feature = "parental"))]
    let safe_search_ips: Vec<String> = Vec::new();

    let mut base_policy_emitted = false;
    let emit_base_policy = |rules: &mut Vec<Value>, emitted: &mut bool| {
        if *emitted {
            return;
        }
        *emitted = true;
        if store.settings.wifi_calling_direct {
            rules.push(json!({
                "network": "udp",
                "port": [500, 4500],
                "outbound": "direct"
            }));
            rules.push(json!({
                "domain_suffix": ["pub.3gppnetwork.org"],
                "domain_keyword": ["epdg.epc."],
                "outbound": "direct"
            }));
        }
        if store.settings.corporate_vpn_direct {
            if !store.settings.corporate_vpn_gateways.is_empty() {
                let mut gw_cidrs = Vec::new();
                let mut gw_domains = Vec::new();
                for raw in &store.settings.corporate_vpn_gateways {
                    let tok = raw.trim();
                    if tok.is_empty() {
                        continue;
                    }
                    let parsed_cidrs = parse_valid_cidr_list(tok);
                    if !parsed_cidrs.is_empty() {
                        for c in parsed_cidrs {
                            if (ipv6_active || !c.contains(':')) && !gw_cidrs.contains(&c) {
                                gw_cidrs.push(c);
                            }
                        }
                    } else {
                        let norm = normalize_domain_ascii(tok);
                        if !norm.is_empty() && !gw_domains.contains(&norm) {
                            gw_domains.push(norm);
                        }
                    }
                }
                if !gw_cidrs.is_empty() {
                    rules.push(json!({ "ip_cidr": gw_cidrs, "outbound": "direct" }));
                }
                if !gw_domains.is_empty() {
                    rules.push(json!({ "domain_suffix": gw_domains, "outbound": "direct" }));
                }
            }
            rules.push(json!({
                "network": "udp",
                "port": [500, 4500],
                "outbound": "direct"
            }));
        }
        if store.settings.game_console_optimizer && !store.settings.game_console_ips.is_empty() {
            let mut console_cidrs =
                resolve_device_targets_to_cidrs(&store.settings.game_console_ips);
            if !ipv6_active {
                console_cidrs.retain(|c| !c.contains(':'));
            }
            if !console_cidrs.is_empty() {
                rules.push(json!({
                    "source_ip_cidr": console_cidrs,
                    "network": "udp",
                    "outbound": "direct"
                }));
            }
        }
        let bt_policy = store.settings.bittorrent_policy.trim().to_ascii_lowercase();
        let bt_target = if bt_policy == "block" {
            Some("block")
        } else if store.settings.isolate_p2p || bt_policy == "direct" {
            Some("direct")
        } else {
            None
        };
        if let Some(bt_out) = bt_target {
            if bt_out == "block" {
                rules.push(json!({
                    "protocol": ["bittorrent"],
                    "action": "reject"
                }));
            } else {
                rules.push(json!({
                    "protocol": ["bittorrent"],
                    "outbound": "direct"
                }));
            }
            let p2p_raw = store.settings.p2p_ports.trim();
            if !p2p_raw.is_empty() {
                let mut tcp_ports = Vec::new();
                let mut udp_ports = Vec::new();
                for tok in p2p_raw
                    .split([',', ';', ' '])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    if let Some(p) = tok
                        .strip_prefix("tcp:")
                        .or_else(|| tok.strip_prefix("TCP:"))
                    {
                        tcp_ports.push(p.trim().to_string());
                    } else if let Some(p) = tok
                        .strip_prefix("udp:")
                        .or_else(|| tok.strip_prefix("UDP:"))
                    {
                        udp_ports.push(p.trim().to_string());
                    } else {
                        tcp_ports.push(tok.to_string());
                        udp_ports.push(tok.to_string());
                    }
                }
                for (net, plist) in [("tcp", tcp_ports), ("udp", udp_ports)] {
                    if !plist.is_empty() {
                        let mut m = Map::new();
                        m.set_val("network", json!(net));
                        insert_port_matchers(&mut m, &plist, "port", "port_range");
                        if m.contains_key("port") || m.contains_key("port_range") {
                            if bt_out == "block" {
                                m.set_str("action", "reject");
                            } else {
                                m.set_str("outbound", "direct");
                            }
                            rules.push(Value::Object(m));
                        }
                    }
                }
            }
        }
        if crate::net_stack::effective_disable_quic_global(store) {
            rules.push(json!({
                "network": "udp",
                "port": [443],
                "outbound": "block"
            }));
        }
    };

    let ts_route_insert_idx = rules.len();
    let mut section_outbound_tags: HashMap<String, String> = HashMap::new();
    let mut section_order_ids: Vec<(String, String)> = Vec::new();
    let mut per_sec_aaaa_dns_rules: Vec<Value> = Vec::new();
    let mut section_dns_plans: Vec<SectionDnsPlan<'_>> = Vec::new();
    let mut emitted_ip_resolve_keys: HashSet<String> = HashSet::new();
    let has_custom_hosts = store_has_custom_static_hosts(store);
    let any_routed_dns_section = store.sections.iter().any(|s| {
        s.enabled
            && s.routed_dns_enabled
            && !matches!(s.action.as_str(), "hosts" | "block" | "dns")
            && !matches!(s.connection_type.as_str(), "hosts" | "block" | "dns")
            && (s.routed_dns_use_global || !resolve_routed_dns_servers(s).is_empty())
    });
    let mut emitted_mixed_ports: HashSet<u16> = HashSet::new();
    for inb in &inbounds {
        if let Some(p) = inb.get("listen_port").and_then(Value::as_u64)
            && let Ok(port) = u16::try_from(p)
            && port > 0
        {
            emitted_mixed_ports.insert(port);
        }
    }
    if store.settings.listen_port > 0 {
        emitted_mixed_ports.insert(store.settings.listen_port);
    }
    if clash_port_check > 0 {
        emitted_mixed_ports.insert(clash_port_check);
    }
    let enabled_sections: Vec<&RoutingSection> = store
        .sections
        .iter()
        .filter(|s| s.enabled && s.action != "hosts" && s.connection_type != "hosts")
        .collect();
    let is_bypass_or_block = |s: &RoutingSection| {
        is_section_bypass_or_direct(s) || s.action == "block" || s.connection_type == "block"
    };
    let first_catchall_idx = enabled_sections.iter().position(|s| {
        !is_bypass_or_block(s) && s.action != "dns" && s.connection_type != "dns" && s.match_all
    });
    fn is_device_scoped_desync(s: &RoutingSection) -> bool {
        let is_ds = s.action == "desync" || s.connection_type == "desync";
        let has_device_scope = !s.source_ip_cidr.is_empty()
            || !s.source_macs.is_empty()
            || !s.source_policies.is_empty()
            || !s.source_hostnames.is_empty();
        is_ds && has_device_scope && !s.match_all
    }
    fn section_conditions_failed_closed(
        sec: &RoutingSection,
        cond_map: &HashMap<&str, &TrafficCondition>,
    ) -> bool {
        let mut stack: Vec<&str> = sec.condition_refs.iter().map(String::as_str).collect();
        let mut visited = std::collections::HashSet::new();
        while let Some(cid) = stack.pop() {
            if !visited.insert(cid) {
                continue;
            }
            let Some(cond) = cond_map.get(cid).copied() else {
                continue;
            };
            if !cond.enabled {
                continue;
            }
            if cond.source_scope_failed_closed() {
                return true;
            }
            for child in &cond.children {
                stack.push(child.as_str());
            }
        }
        false
    }
    let ordered_sections: Vec<&RoutingSection> = {
        let base_ordered: Vec<&RoutingSection> = if let Some(catchall_idx) = first_catchall_idx {
            let mut reordered = Vec::with_capacity(enabled_sections.len());
            reordered.extend_from_slice(&enabled_sections[..catchall_idx]);
            for s in &enabled_sections[catchall_idx + 1..] {
                if is_bypass_or_block(s) {
                    reordered.push(*s);
                }
            }
            reordered.push(enabled_sections[catchall_idx]);
            for s in &enabled_sections[catchall_idx + 1..] {
                if !is_bypass_or_block(s) {
                    reordered.push(*s);
                }
            }
            reordered
        } else {
            enabled_sections
        };

        // Within each contiguous non-bypass/non-block/non-catchall routing segment,
        // promote device-scoped desync sections ahead of generic desync sections.
        let mut prioritized = Vec::with_capacity(base_ordered.len());
        let mut segment: Vec<&RoutingSection> = Vec::new();
        fn flush_segment<'a>(seg: &mut Vec<&'a RoutingSection>, out: &mut Vec<&'a RoutingSection>) {
            if seg.is_empty() {
                return;
            }
            let (dev_ds, rest): (Vec<_>, Vec<_>) =
                seg.drain(..).partition(|s| is_device_scoped_desync(s));
            out.extend(dev_ds);
            out.extend(rest);
        }
        for s in base_ordered {
            if is_bypass_or_block(s)
                || s.action == "dns"
                || s.connection_type == "dns"
                || s.match_all
            {
                flush_segment(&mut segment, &mut prioritized);
                prioritized.push(s);
            } else {
                segment.push(s);
            }
        }
        flush_segment(&mut segment, &mut prioritized);
        prioritized
    };
    let quic_tunneled_only = crate::net_stack::effective_disable_quic_tunneled(store)
        && !crate::net_stack::effective_disable_quic_global(store);

    let mut sec_rule_spans: Vec<(&RoutingSection, String, usize, usize)> = Vec::new();

    for (sec_idx, sec) in ordered_sections.iter().copied().enumerate() {
        if sec.source_scope_failed_closed() || section_conditions_failed_closed(sec, &cond_map) {
            eprintln!(
                "[tachyon] section '{}' skipped: unresolved source_policies",
                sec.id
            );
            continue;
        }
        let has_following_catchall = effective_routing_strategy(store)
            .eq_ignore_ascii_case("full_tunnel")
            || ordered_sections[sec_idx + 1..].iter().any(|later| {
                !is_bypass_or_block(later)
                    && later.action != "dns"
                    && later.connection_type != "dns"
                    && later.match_all
            });
        if sec.action == "dns" || sec.connection_type == "dns" {
            // DNS sections only override the DNS resolver for their domains; they do not create
            // routing rules, so their domains remain unmatched in the route table. If a later
            // catch-all proxy section uses an IP-based rule-set (e.g. geo-block), the resolved
            // real IPs of these domains may hit that rule and be tunnelled unexpectedly.
            // Fix: emit domain-only `direct` routing rules for every domain/condition in this
            // DNS section so they are matched before any IP-based proxy catch-all.
            {
                // Collect inline user_domains and condition-ref domains into a deduplicated list.
                let mut dns_sec_domains: Vec<String> = Vec::new();
                let mut seen_dns_domains: std::collections::HashSet<String> =
                    std::collections::HashSet::new();
                // Inline domains on the section itself.
                for d in sec.user_domains.iter().chain(sec.domains.iter()) {
                    let t = d.trim().to_string();
                    if !t.is_empty() && seen_dns_domains.insert(t.to_ascii_lowercase()) {
                        dns_sec_domains.push(d.trim().to_string());
                    }
                }
                // Domains from active condition_refs (atomic, non-inverted only).
                for cref in &sec.condition_refs {
                    if let Some(cond) = cond_map.get(cref.as_str()).copied() {
                        if !cond.enabled || cond.invert {
                            continue;
                        }
                        for d in cond.user_domains.iter().chain(cond.domains.iter()) {
                            let t = d.trim().to_string();
                            if !t.is_empty() && seen_dns_domains.insert(t.to_ascii_lowercase()) {
                                dns_sec_domains.push(d.trim().to_string());
                            }
                        }
                    }
                }
                if !dns_sec_domains.is_empty() {
                    // Split into exact domains (full: prefix or no dot-less) vs suffix matches.
                    let mut exact_domains: Vec<String> = Vec::new();
                    let mut suffix_domains: Vec<String> = Vec::new();
                    for d in &dns_sec_domains {
                        let raw = d.trim_start_matches("full:");
                        let norm = normalize_domain_ascii(raw.trim_start_matches('.'));
                        if norm.is_empty() {
                            continue;
                        }
                        if d.starts_with("full:") || (!raw.contains('.') && !raw.starts_with('.')) {
                            if !exact_domains.contains(&norm) {
                                exact_domains.push(norm);
                            }
                        } else if !suffix_domains.contains(&norm) {
                            suffix_domains.push(norm);
                        }
                    }
                    let mut rule = serde_json::Map::new();
                    if !exact_domains.is_empty() {
                        rule.set_val("domain", json!(exact_domains));
                    }
                    if !suffix_domains.is_empty() {
                        rule.set_val("domain_suffix", json!(suffix_domains));
                    }
                    if !rule.is_empty() {
                        rule.set_str("outbound", "direct");
                        let fc_subs = build_fail_closed_dns_exclusion_subrules(
                            store,
                            &sec.id,
                            &cond_map,
                            &mut rule_sets,
                            &mut seen_rule_sets,
                            ipv6_active,
                            if has_custom_hosts {
                                None
                            } else {
                                Some("dns-remote")
                            },
                            &mut outbounds,
                        );
                        rules.push(wrap_rule_with_inverted_subrules(
                            Value::Object(rule),
                            &fc_subs,
                            &[],
                        ));
                    }
                }
            }
            section_dns_plans.push(SectionDnsPlan::CustomDns(sec));
            continue;
        }
        let mut visited_secs = Vec::new();
        let target_outbound_tag = resolve_section_outbound(
            sec,
            &store.outbound_sources,
            &source_tag_map,
            &group_tag_map,
            &sec_map,
            &bal_map,
            &mut outbounds,
            &mut endpoints,
            &mut ts_dns_metas,
            &mut seen_outbound_tags,
            &mut visited_secs,
        );
        section_outbound_tags.insert(sec.id.clone(), target_outbound_tag.clone());
        section_order_ids.push((sec.id.clone(), sec.connection_type.clone()));
        let sec_exc_proto_subs = build_excluded_protocol_subrules(&sec.excluded_protocol);
        let mut sec_exc_domains = sec.exclude_domains.clone();
        for cref in &sec.condition_refs {
            if let Some(cond) = cond_map.get(cref.as_str()).copied()
                && cond.enabled
            {
                for d in &cond.exclude_domains {
                    if !sec_exc_domains.contains(d) {
                        sec_exc_domains.push(d.clone());
                    }
                }
            }
        }
        let sec_exc_dom_subs = build_excluded_domain_subrules(&sec_exc_domains);
        let mut sec_exc_dom_and_src_subs = sec_exc_dom_subs;
        sec_exc_dom_and_src_subs.extend(build_excluded_source_ip_subrules(
            &sec.excluded_ips,
            ipv6_active,
        ));
        let mut sec_exc_route_only_subs = sec_exc_proto_subs.clone();
        sec_exc_route_only_subs.extend(build_excluded_subnet_subrules(
            &sec.exclude_subnets,
            ipv6_active,
        ));
        sec_exc_route_only_subs.extend(build_excluded_port_subrules(&sec.exclude_ports));

        if let Some(ref mut tag_map) = section_tags_out {
            tag_map.insert(sec.id.clone(), target_outbound_tag.clone());
        }

        if target_outbound_tag != "direct" && target_outbound_tag != "block" {
            emit_base_policy(&mut rules, &mut base_policy_emitted);
        }

        // Optional local Mixed Proxy port exposing this section (skip duplicate listen ports to keep core bootable)
        if sec.mixed_proxy_enabled && sec.mixed_proxy_port > 0 {
            if emitted_mixed_ports.insert(sec.mixed_proxy_port) {
                let mixed_in_tag = format!("mixed-sec-{}", sec.id);
                let mut mixed_in = json!({
                    "type": "mixed",
                    "tag": mixed_in_tag,
                    "listen": if ipv6_active { "::" } else { "0.0.0.0" },
                    "listen_port": sec.mixed_proxy_port,
                });
                if sec.mixed_proxy_auth_enabled && !sec.mixed_proxy_username.is_empty() {
                    mixed_in["users"] = json!([{
                        "username": sec.mixed_proxy_username,
                        "password": sec.mixed_proxy_password
                    }]);
                }
                inbounds.push(mixed_in);
                rules.push(json!({
                    "inbound": [mixed_in_tag],
                    "outbound": target_outbound_tag
                }));
            } else {
                eprintln!(
                    "[tachyon] skipping duplicate mixed_proxy_port {} on section '{}'",
                    sec.mixed_proxy_port, sec.id
                );
            }
        }

        // Track rule start for section-level neighbor & route-options overrides.
        let sec_rule_start = rules.len();

        // Capture traffic arriving on selected local Inbound Servers (`source_inbounds`)
        if !sec.source_inbounds.is_empty() {
            let in_tags: Vec<String> = sec
                .source_inbounds
                .iter()
                .map(|id| id.trim())
                .filter(|id| !id.is_empty())
                .map(normalize_source_inbound_tag)
                .collect();
            if !in_tags.is_empty() {
                rules.push(wrap_rule_with_inverted_subrules(
                    json!({
                        "inbound": in_tags,
                        "outbound": target_outbound_tag
                    }),
                    &sec_exc_dom_and_src_subs,
                    &sec_exc_route_only_subs,
                ));
            }
        }

        // Section-level exclusions (domains, devices/IPs/MACs, subnets, ports) are attached as
        // inverted subrules on this section's own rules so subsequent sections can still match them.

        // Pinned Server-to-Domain rules (`ServerName=domain1.com, domain2.com`)
        for pin in &sec.server_domain_rules {
            if let Some((srv_tag, doms_str)) = pin.split_once('=') {
                let st_raw = srv_tag.trim();
                let resolved_tag = outbounds
                    .iter()
                    .chain(endpoints.iter())
                    .filter_map(|v| v.get("tag").and_then(Value::as_str))
                    .find(|t| *t == st_raw || server_filter_name_matches(t, st_raw, &[]))
                    .map(String::from);
                let doms: Vec<String> = doms_str
                    .split([',', ' '])
                    .map(|d| d.trim().to_string())
                    .filter(|d| !d.is_empty())
                    .collect();
                let final_st = resolved_tag.unwrap_or_else(|| st_raw.to_string());
                if !final_st.is_empty() && !doms.is_empty() {
                    rules.push(wrap_rule_with_inverted_subrules(
                        json!({
                            "domain_suffix": doms,
                            "outbound": final_st
                        }),
                        &sec_exc_dom_and_src_subs,
                        &sec_exc_route_only_subs,
                    ));
                }
            }
        }

        let mut fully_routed_rule_idx: Option<usize> = None;
        if !sec.fully_routed_ips.is_empty() {
            let mut cidrs = resolve_device_targets_to_cidrs(&sec.fully_routed_ips);
            if !ipv6_active {
                cidrs.retain(|s| !s.contains(':'));
            }
            if !cidrs.is_empty() {
                fully_routed_rule_idx = Some(rules.len());
                rules.push(wrap_rule_with_inverted_subrules(
                    json!({
                        "source_ip_cidr": cidrs,
                        "outbound": target_outbound_tag
                    }),
                    &sec_exc_dom_and_src_subs,
                    &sec_exc_route_only_subs,
                ));
            }
        }

        let pre_resolve_ip = sec.connection_type == "desync" || sec.resolve_real_ip_for_routing;
        let sec_eff_geoip_mode = {
            let gm = sec.geoip_mode.trim();
            if gm.is_empty() {
                if is_section_bypass_or_direct(sec)
                    || sec.action == "block"
                    || sec.connection_type == "block"
                {
                    "include".to_string()
                } else {
                    "exclude".to_string()
                }
            } else {
                gm.to_string()
            }
        };
        let sec_is_proxy_route = target_outbound_tag != "direct"
            && target_outbound_tag != "block"
            && !target_outbound_tag.starts_with("desync-")
            && sec.connection_type != "desync"
            && sec.action != "desync"
            && !outbound_primary_is_desync(&target_outbound_tag, &outbounds, &mut HashSet::new());
        let rule_allows_udp_443 = |base_rule: &Value| -> bool {
            let Some(obj) = base_rule.as_object() else {
                return false;
            };
            if obj.get("action").and_then(Value::as_str) == Some("resolve") {
                return false;
            }
            if let Some(net) = obj.get("network") {
                let udp_ok = match net {
                    Value::String(s) => s.trim().eq_ignore_ascii_case("udp"),
                    Value::Array(arr) => arr
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|s| s.trim().eq_ignore_ascii_case("udp")),
                    _ => true,
                };
                if !udp_ok {
                    return false;
                }
            }
            if let Some(port) = obj.get("port") {
                let port_ok = match port {
                    Value::Number(n) => n.as_u64() == Some(443),
                    Value::Array(arr) => arr.iter().any(|v| v.as_u64() == Some(443)),
                    _ => true,
                };
                if !port_ok {
                    return false;
                }
            }
            if let Some(pr) = obj.get("port_range") {
                let range_item_allows_443 = |raw: &str| -> Option<bool> {
                    let t = raw.trim();
                    if let Some((a, b)) = t.split_once(':') {
                        let start = a.trim().parse::<u16>().ok()?;
                        let end = b.trim().parse::<u16>().ok()?;
                        Some(start <= 443 && 443 <= end)
                    } else if let Ok(p) = t.parse::<u16>() {
                        Some(p == 443)
                    } else {
                        None
                    }
                };
                let parsed_results: Vec<Option<bool>> = match pr {
                    Value::String(s) => vec![range_item_allows_443(s)],
                    Value::Array(arr) => arr
                        .iter()
                        .filter_map(Value::as_str)
                        .map(range_item_allows_443)
                        .collect(),
                    _ => Vec::new(),
                };
                if !parsed_results.is_empty()
                    && parsed_results.iter().all(Option::is_some)
                    && !parsed_results.into_iter().flatten().any(|ok| ok)
                {
                    return false;
                }
            }
            true
        };
        let emit_tunneled_quic_reject = |rules: &mut Vec<Value>, base_rule: &Value| {
            if !quic_tunneled_only || !sec_is_proxy_route || !rule_allows_udp_443(base_rule) {
                return;
            }
            let Some(mut stripped) = base_rule.as_object().cloned() else {
                return;
            };
            stripped.remove("outbound");
            stripped.remove("action");
            if stripped.is_empty() {
                rules.push(json!({
                    "network": "udp",
                    "port": [443],
                    "action": "reject"
                }));
            } else {
                rules.push(json!({
                    "type": "logical",
                    "mode": "and",
                    "rules": [
                        Value::Object(stripped),
                        { "network": "udp", "port": [443] }
                    ],
                    "action": "reject"
                }));
            }
        };
        let sec_routed_dns_enabled = sec.routed_dns_enabled
            && !matches!(sec.action.as_str(), "hosts" | "block")
            && !matches!(sec.connection_type.as_str(), "hosts" | "block")
            && (sec.routed_dns_use_global || !resolve_routed_dns_servers(sec).is_empty());
        let sec_routed_dns_tag = sec_routed_dns_enabled.then(|| format!("dns-routed-{}", sec.id));
        let resolve_dns_server: Option<&str> = if let Some(tag) = sec_routed_dns_tag.as_deref() {
            Some(tag)
        } else if has_custom_hosts {
            None
        } else {
            Some("dns-remote")
        };

        let mut section_matched_any = false;
        if !sec.anycast_ip_overrides.is_empty() {
            let mut override_domains: Vec<String> = Vec::new();
            let mut override_cidrs: Vec<String> = Vec::new();
            for raw in &sec.anycast_ip_overrides {
                if let Some((dom, ip)) = parse_anycast_ip_override(raw) {
                    if !ipv6_active && ip.contains(':') {
                        continue;
                    }
                    push_unique_str(&mut override_domains, &dom);
                    push_unique_str(&mut override_cidrs, &format_single_host_cidr(&ip));
                }
            }
            if !override_domains.is_empty() {
                if pre_resolve_ip {
                    rules.push(json!({
                        "domain": override_domains,
                        "action": "resolve",
                        "server": "dns-custom-hosts",
                    }));
                }
                rules.push(wrap_rule_with_inverted_subrules(
                    json!({
                        "domain": override_domains,
                        "outbound": target_outbound_tag,
                    }),
                    &sec_exc_dom_and_src_subs,
                    &sec_exc_route_only_subs,
                ));
                rules.push(wrap_rule_with_inverted_subrules(
                    json!({
                        "ip_cidr": override_cidrs,
                        "outbound": target_outbound_tag,
                    }),
                    &sec_exc_dom_and_src_subs,
                    &sec_exc_route_only_subs,
                ));
                section_matched_any = true;
            }
        }
        let mut section_emitted_rules: Vec<Value> = Vec::new();
        if !sec.geoip_codes.is_empty()
            && sec_eff_geoip_mode
                .trim()
                .eq_ignore_ascii_case("exclude_direct")
            && target_outbound_tag != "direct"
        {
            let mut direct_geo_tags = Vec::new();
            for code in &sec.geoip_codes {
                let clean = code.trim().to_ascii_lowercase();
                if clean.is_empty() {
                    continue;
                }
                register_remote_ruleset(
                    &mut direct_geo_tags,
                    format!("geoip-{clean}"),
                    format!(
                        "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/sing/geo/geoip/{clean}.srs"
                    ),
                    "24h",
                    &store.settings.rulesets_dir,
                    &store.settings.github_mirror,
                    &mut rule_sets,
                    &mut seen_rule_sets,
                );
            }
            if !direct_geo_tags.is_empty() {
                let mut direct_rule = Map::new();
                let mut client_scope_ok = true;
                if sec.source_scope_failed_closed() {
                    client_scope_ok = false;
                } else if !sec.source_ip_cidr.is_empty()
                    || !sec.source_macs.is_empty()
                    || !sec.source_policies.is_empty()
                {
                    let cidrs = if !sec.source_ip_cidr.is_empty() {
                        let mut resolved = resolve_device_targets_to_cidrs(&sec.source_ip_cidr);
                        if !ipv6_active {
                            resolved.retain(|s| !s.contains(':'));
                        }
                        resolved
                    } else {
                        Vec::new()
                    };
                    let macs = sec.effective_source_macs();
                    if cidrs.is_empty() && macs.is_empty() {
                        client_scope_ok = false;
                    } else {
                        if !cidrs.is_empty() {
                            direct_rule.set_val("source_ip_cidr", json!(cidrs));
                        }
                        if !macs.is_empty() {
                            direct_rule.set_val("source_mac_address", json!(macs));
                        }
                    }
                }
                if client_scope_ok {
                    direct_rule.set_val("rule_set", json!(direct_geo_tags));
                    direct_rule.set_str("outbound", "direct");
                    let wrapped = wrap_rule_with_inverted_subrules(
                        Value::Object(direct_rule),
                        &sec_exc_dom_and_src_subs,
                        &sec_exc_route_only_subs,
                    );
                    if !section_emitted_rules.contains(&wrapped) {
                        if store.settings.fakeip_enabled {
                            emit_scoped_ip_resolve_rule(
                                &mut rules,
                                &wrapped,
                                &sec.source_macs,
                                resolve_dns_server,
                                &mut emitted_ip_resolve_keys,
                            );
                        }
                        section_emitted_rules.push(wrapped.clone());
                        rules.push(wrapped);
                    }
                }
            }
        }
        let sec_expr_trimmed = sec.condition_expression.trim();
        let sec_op_lower = sec.condition_operator.trim().to_ascii_lowercase();
        let has_cond_refs = sec.condition_refs.iter().any(|cid| !cid.trim().is_empty());
        let has_disabled_or_missing_cond_ref = sec
            .condition_refs
            .iter()
            .filter(|cid| !cid.trim().is_empty())
            .any(|cid| cond_map.get(cid.trim()).is_none_or(|c| !c.enabled));
        let active_cond_count = sec
            .condition_refs
            .iter()
            .filter(|cid| cond_map.get(cid.as_str()).is_some_and(|c| c.enabled))
            .count();
        let has_custom_cond_expr = !sec_expr_trimmed.is_empty();
        let is_not_cond_operator = !has_custom_cond_expr && sec_op_lower == "not";
        let combine_and_conditions =
            !has_custom_cond_expr && sec_op_lower == "and" && has_cond_refs;
        let is_standalone_or_conditions =
            !has_custom_cond_expr && !is_not_cond_operator && !combine_and_conditions;

        if has_custom_cond_expr {
            if let Some(parsed_expr) = crate::store::parse_condition_bool_expr(sec_expr_trimmed)
                && let Some(mut expr_rule) = compile_section_condition_bool_expr(
                    &parsed_expr,
                    &cond_map,
                    &target_outbound_tag,
                    &store.settings.rulesets_dir,
                    &store.settings.github_mirror,
                    &mut rule_sets,
                    &mut seen_rule_sets,
                    ipv6_active,
                    is_section_bypass_or_direct(sec),
                    &mut outbounds,
                    false,
                )
            {
                if let Some(obj) = expr_rule.as_object_mut() {
                    obj.set_val("outbound", json!(target_outbound_tag));
                }
                let wrapped = wrap_rule_with_inverted_subrules(
                    expr_rule,
                    &sec_exc_dom_and_src_subs,
                    &sec_exc_route_only_subs,
                );
                if !section_emitted_rules.contains(&wrapped) {
                    maybe_emit_ip_pre_resolve(
                        &mut rules,
                        &wrapped,
                        &sec.source_macs,
                        &rule_sets,
                        store.settings.fakeip_enabled,
                        pre_resolve_ip,
                        &target_outbound_tag,
                        has_following_catchall,
                        resolve_dns_server,
                        &mut emitted_ip_resolve_keys,
                    );
                    emit_tunneled_quic_reject(&mut rules, &wrapped);
                    section_emitted_rules.push(wrapped.clone());
                    rules.push(wrapped);
                    section_matched_any = true;
                }
            }
        } else if is_not_cond_operator {
            let mut not_branches = Vec::new();
            let mut active_cnt = 0usize;
            for cref in &sec.condition_refs {
                let Some(cond) = cond_map.get(cref.as_str()).copied() else {
                    continue;
                };
                if !cond.enabled {
                    continue;
                }
                active_cnt += 1;
                if let Some(branch) = compile_single_section_condition_subrule(
                    cond,
                    &cond_map,
                    &target_outbound_tag,
                    &store.settings.rulesets_dir,
                    &store.settings.github_mirror,
                    &mut rule_sets,
                    &mut seen_rule_sets,
                    ipv6_active,
                    is_section_bypass_or_direct(sec),
                    &mut outbounds,
                    true,
                ) {
                    not_branches.push(branch);
                }
            }
            if active_cnt >= 1 && not_branches.len() == active_cnt {
                let combined = json!({
                    "type": "logical",
                    "mode": "or",
                    "invert": true,
                    "rules": not_branches,
                    "outbound": target_outbound_tag
                });
                let wrapped = wrap_rule_with_inverted_subrules(
                    combined,
                    &sec_exc_dom_and_src_subs,
                    &sec_exc_route_only_subs,
                );
                if !section_emitted_rules.contains(&wrapped) {
                    maybe_emit_ip_pre_resolve(
                        &mut rules,
                        &wrapped,
                        &sec.source_macs,
                        &rule_sets,
                        store.settings.fakeip_enabled,
                        pre_resolve_ip,
                        &target_outbound_tag,
                        has_following_catchall,
                        resolve_dns_server,
                        &mut emitted_ip_resolve_keys,
                    );
                    emit_tunneled_quic_reject(&mut rules, &wrapped);
                    section_emitted_rules.push(wrapped.clone());
                    rules.push(wrapped);
                    section_matched_any = true;
                }
            }
        } else if combine_and_conditions {
            if !has_disabled_or_missing_cond_ref {
                let mut and_branches = Vec::new();
                for cref in &sec.condition_refs {
                    let trimmed_ref = cref.trim();
                    if trimmed_ref.is_empty() {
                        continue;
                    }
                    let Some(cond) = cond_map.get(trimmed_ref).copied() else {
                        break;
                    };
                    if !cond.enabled {
                        break;
                    }
                    let mut cond_eff = cond.clone();
                    if cond_eff.geoip_mode.trim().is_empty() && !cond_eff.geoip_codes.is_empty() {
                        cond_eff.geoip_mode = "include".to_string();
                    }
                    let mut sub_rules = build_condition_rules(
                        &cond_eff,
                        &cond_map,
                        &target_outbound_tag,
                        &store.settings.rulesets_dir,
                        &store.settings.github_mirror,
                        &mut rule_sets,
                        &mut seen_rule_sets,
                        ipv6_active,
                        false,
                        resolve_dns_server,
                        is_section_bypass_or_direct(sec),
                        &mut outbounds,
                    );
                    for r in &mut sub_rules {
                        if let Some(m) = r.as_object_mut() {
                            m.remove("outbound");
                        }
                    }
                    if sub_rules.len() == 1 {
                        and_branches.push(sub_rules.remove(0));
                    } else if !sub_rules.is_empty() {
                        and_branches.push(json!({
                            "type": "logical",
                            "mode": "or",
                            "rules": sub_rules
                        }));
                    }
                }
                if active_cond_count >= 1 && and_branches.len() == active_cond_count {
                    let mut combined = if and_branches.len() == 1 {
                        and_branches.remove(0)
                    } else {
                        json!({
                            "type": "logical",
                            "mode": "and",
                            "rules": and_branches,
                        })
                    };
                    if let Some(obj) = combined.as_object_mut() {
                        obj.set_val("outbound", json!(target_outbound_tag));
                    }
                    let wrapped = wrap_rule_with_inverted_subrules(
                        combined,
                        &sec_exc_dom_and_src_subs,
                        &sec_exc_route_only_subs,
                    );
                    if !section_emitted_rules.contains(&wrapped) {
                        maybe_emit_ip_pre_resolve(
                            &mut rules,
                            &wrapped,
                            &sec.source_macs,
                            &rule_sets,
                            store.settings.fakeip_enabled,
                            pre_resolve_ip,
                            &target_outbound_tag,
                            has_following_catchall,
                            resolve_dns_server,
                            &mut emitted_ip_resolve_keys,
                        );
                        emit_tunneled_quic_reject(&mut rules, &wrapped);
                        section_emitted_rules.push(wrapped.clone());
                        rules.push(wrapped);
                        section_matched_any = true;
                    }
                }
            }
        } else {
            for cref in &sec.condition_refs {
                let Some(cond) = cond_map.get(cref.as_str()).copied() else {
                    continue;
                };
                if !cond.enabled {
                    continue;
                }
                let cond_owned;
                let eff_cond = if cond.geoip_mode.trim().is_empty() && !cond.geoip_codes.is_empty()
                {
                    let mut c = cond.clone();
                    c.geoip_mode = "include".to_string();
                    cond_owned = c;
                    &cond_owned
                } else {
                    cond
                };
                let cond_rules = build_condition_rules(
                    eff_cond,
                    &cond_map,
                    &target_outbound_tag,
                    &store.settings.rulesets_dir,
                    &store.settings.github_mirror,
                    &mut rule_sets,
                    &mut seen_rule_sets,
                    ipv6_active,
                    pre_resolve_ip,
                    resolve_dns_server,
                    is_section_bypass_or_direct(sec),
                    &mut outbounds,
                );
                if !cond_rules.is_empty() {
                    for rule in cond_rules {
                        let wrapped = wrap_rule_with_inverted_subrules(
                            rule,
                            &sec_exc_dom_and_src_subs,
                            &sec_exc_route_only_subs,
                        );
                        if !section_emitted_rules.contains(&wrapped) {
                            maybe_emit_ip_pre_resolve(
                                &mut rules,
                                &wrapped,
                                &sec.source_macs,
                                &rule_sets,
                                store.settings.fakeip_enabled,
                                pre_resolve_ip,
                                &target_outbound_tag,
                                has_following_catchall,
                                resolve_dns_server,
                                &mut emitted_ip_resolve_keys,
                            );
                            if wrapped.get("action").and_then(Value::as_str) != Some("resolve") {
                                emit_tunneled_quic_reject(&mut rules, &wrapped);
                            }
                            section_emitted_rules.push(wrapped.clone());
                            rules.push(wrapped);
                        }
                    }
                    section_matched_any = true;
                }
            }
        }

        // Also compile inline section lists/domains/subnets/ports/protocols
        // Exclude criteria already covered by active standalone atomic (non-inverted, non-AND)
        // condition_refs so UI-mirrored section fields never emit duplicate unscoped rules.
        let mut covered_comm_lists: HashSet<String> = HashSet::new();
        let mut covered_rule_set: HashSet<String> = HashSet::new();
        let mut covered_rule_set_sub: HashSet<String> = HashSet::new();
        let mut covered_domain_ip: HashSet<String> = HashSet::new();
        let mut covered_domains: HashSet<String> = HashSet::new();
        let mut covered_subnets: HashSet<String> = HashSet::new();
        let mut covered_geoip: HashSet<String> = HashSet::new();
        let mut covered_geosite: HashSet<String> = HashSet::new();
        let mut has_active_cond_ref = has_custom_cond_expr && section_matched_any;
        for cref in &sec.condition_refs {
            if let Some(c) = cond_map.get(cref.as_str()).copied()
                && c.enabled
            {
                has_active_cond_ref = true;
                let ctype = c.condition_type.trim().to_ascii_lowercase();
                let is_standalone_atomic = is_standalone_or_conditions
                    && !c.invert
                    && !matches!(ctype.as_str(), "all" | "not")
                    && (c.children.is_empty() || !matches!(ctype.as_str(), "any"));
                if is_standalone_atomic {
                    for v in &c.community_lists {
                        let t = v.trim().to_ascii_lowercase();
                        if !t.is_empty() {
                            covered_comm_lists.insert(t);
                        }
                    }
                    for v in c.rule_set.iter().chain(c.remote_domain_lists.iter()) {
                        let t = v.trim();
                        if !t.is_empty() {
                            covered_rule_set.insert(t.to_string());
                        }
                    }
                    for v in &c.rule_set_with_subnets {
                        let t = v.trim();
                        if !t.is_empty() {
                            covered_rule_set_sub.insert(t.to_string());
                        }
                    }
                    for v in c.domain_ip_lists.iter().chain(c.remote_subnet_lists.iter()) {
                        let t = v.trim();
                        if !t.is_empty() {
                            covered_domain_ip.insert(t.to_string());
                        }
                    }
                    for v in c.domains.iter().chain(c.user_domains.iter()) {
                        let t = v.trim().to_ascii_lowercase();
                        if !t.is_empty() {
                            covered_domains.insert(t);
                        }
                    }
                    for v in &c.user_subnets {
                        let t = v.trim();
                        if !t.is_empty() {
                            covered_subnets.insert(t.to_string());
                        }
                    }
                    for v in &c.geoip_codes {
                        let t = v.trim().to_ascii_lowercase();
                        if !t.is_empty() {
                            covered_geoip.insert(t);
                        }
                    }
                    for v in &c.geosite_codes {
                        let t = v.trim().to_ascii_lowercase();
                        if !t.is_empty() {
                            covered_geosite.insert(t);
                        }
                    }
                }
            }
        }
        let eff_comm_lists: Vec<String> = sec
            .community_lists
            .iter()
            .filter(|v| !covered_comm_lists.contains(&v.trim().to_ascii_lowercase()))
            .cloned()
            .collect();
        let eff_rule_set_urls: Vec<String> = sec
            .rule_set_urls
            .iter()
            .filter(|v| !covered_rule_set.contains(v.trim()))
            .cloned()
            .collect();
        let eff_rule_set_sub: Vec<String> = sec
            .rule_set_with_subnets
            .iter()
            .filter(|v| !covered_rule_set_sub.contains(v.trim()))
            .cloned()
            .collect();
        let eff_domain_ip_lists: Vec<String> = sec
            .domain_ip_lists
            .iter()
            .filter(|v| !covered_domain_ip.contains(v.trim()))
            .cloned()
            .collect();
        let eff_domains: Vec<String> = sec
            .domains
            .iter()
            .filter(|v| !covered_domains.contains(&v.trim().to_ascii_lowercase()))
            .cloned()
            .collect();
        let eff_user_domains: Vec<String> = sec
            .user_domains
            .iter()
            .filter(|v| !covered_domains.contains(&v.trim().to_ascii_lowercase()))
            .cloned()
            .collect();
        let eff_user_subnets: Vec<String> = sec
            .user_subnets
            .iter()
            .filter(|v| !covered_subnets.contains(v.trim()))
            .cloned()
            .collect();
        let eff_geoip_codes: Vec<String> = sec
            .geoip_codes
            .iter()
            .filter(|v| !covered_geoip.contains(&v.trim().to_ascii_lowercase()))
            .cloned()
            .collect();
        let eff_geosite_codes: Vec<String> = sec
            .geosite_codes
            .iter()
            .filter(|v| !covered_geosite.contains(&v.trim().to_ascii_lowercase()))
            .cloned()
            .collect();
        let has_uncovered_inline_targets = !eff_comm_lists.is_empty()
            || !eff_rule_set_urls.is_empty()
            || !eff_rule_set_sub.is_empty()
            || !eff_domain_ip_lists.is_empty()
            || !eff_domains.is_empty()
            || !eff_user_domains.is_empty()
            || !eff_user_subnets.is_empty()
            || !eff_geoip_codes.is_empty()
            || !eff_geosite_codes.is_empty();
        if has_uncovered_inline_targets
            || (!has_cond_refs
                && !has_active_cond_ref
                && (!sec.ports.is_empty()
                    || !sec.source_ip_cidr.is_empty()
                    || !sec.source_macs.is_empty()
                    || !sec.source_policies.is_empty()
                    || !sec.source_hostnames.is_empty()
                    || !sec.clash_modes.is_empty()
                    || !sec.source_ports.is_empty()
                    || !sec.protocol.is_empty()
                    || !sec.dscp.is_empty()))
        {
            let synthetic = TrafficCondition {
                id: format!("inline-{}", sec.id),
                enabled: true,
                name: sec.label.clone(),
                condition_type: "atomic".to_string(),
                community_lists: eff_comm_lists,
                community_subnets: sec.community_subnets,
                rule_set: eff_rule_set_urls,
                rule_set_with_subnets: eff_rule_set_sub,
                domain_ip_lists: eff_domain_ip_lists,
                domains: eff_domains,
                user_domains: eff_user_domains,
                user_subnets: eff_user_subnets,
                geoip_codes: eff_geoip_codes,
                geoip_mode: sec_eff_geoip_mode.clone(),
                geosite_codes: eff_geosite_codes,
                client_ips: sec.source_ip_cidr.clone(),
                source_macs: sec.source_macs.clone(),
                source_policies: sec.source_policies.clone(),
                resolved_policy_macs: sec.resolved_policy_macs.clone(),
                unresolved_source_policies: sec.unresolved_source_policies.clone(),
                source_hostnames: sec.source_hostnames.clone(),
                clash_modes: sec.clash_modes.clone(),
                override_address: sec.override_address.clone(),
                override_port: sec.override_port,
                udp_timeout: sec.udp_timeout.clone(),
                ports: sec.ports.clone(),
                source_ports: sec.source_ports.clone(),
                protocol: sec.protocol.clone(),
                dscp: sec.dscp.clone(),
                ..Default::default()
            };
            let cond_rules = build_condition_rules(
                &synthetic,
                &cond_map,
                &target_outbound_tag,
                &store.settings.rulesets_dir,
                &store.settings.github_mirror,
                &mut rule_sets,
                &mut seen_rule_sets,
                ipv6_active,
                pre_resolve_ip,
                resolve_dns_server,
                is_section_bypass_or_direct(sec),
                &mut outbounds,
            );
            if !cond_rules.is_empty() {
                for rule in cond_rules {
                    let wrapped = wrap_rule_with_inverted_subrules(
                        rule,
                        &sec_exc_dom_and_src_subs,
                        &sec_exc_route_only_subs,
                    );
                    if !section_emitted_rules.contains(&wrapped) {
                        maybe_emit_ip_pre_resolve(
                            &mut rules,
                            &wrapped,
                            &sec.source_macs,
                            &rule_sets,
                            store.settings.fakeip_enabled,
                            pre_resolve_ip,
                            &target_outbound_tag,
                            has_following_catchall,
                            resolve_dns_server,
                            &mut emitted_ip_resolve_keys,
                        );
                        if wrapped.get("action").and_then(Value::as_str) != Some("resolve") {
                            emit_tunneled_quic_reject(&mut rules, &wrapped);
                        }
                        section_emitted_rules.push(wrapped.clone());
                        rules.push(wrapped);
                    }
                }
                section_matched_any = true;
            }
        }

        let section_has_route_matchers = section_matched_any
            || !section_emitted_rules.is_empty()
            || !sec.fully_routed_ips.is_empty()
            || !sec.source_inbounds.is_empty()
            || !sec.server_domain_rules.is_empty();
        if sec.match_all {
            let base_catchall = json!({ "outbound": target_outbound_tag });
            let wrapped = wrap_rule_with_inverted_subrules(
                base_catchall,
                &sec_exc_dom_and_src_subs,
                &sec_exc_route_only_subs,
            );
            emit_tunneled_quic_reject(&mut rules, &wrapped);
            rules.push(wrapped);
        }

        // Apply section-level per-device filters (`source_ip_cidr`, `source_mac_address`,
        // `source_hostname`), `clash_mode`, and per-rule routing overrides.
        for (offset, r) in rules[sec_rule_start..].iter_mut().enumerate() {
            let is_fully_routed = fully_routed_rule_idx == Some(sec_rule_start + offset);
            apply_section_rule_augmentations(r, sec, ipv6_active, is_fully_routed);
        }
        sec_rule_spans.push((
            sec,
            target_outbound_tag.clone(),
            sec_rule_start,
            rules.len(),
        ));

        let has_direct_mode_override = !is_section_bypass_or_direct(sec)
            && sec
                .mode_overrides
                .iter()
                .any(|ov| ov.behavior.trim().eq_ignore_ascii_case("direct"));

        if sec_routed_dns_enabled {
            section_dns_plans.push(SectionDnsPlan::RoutedDns {
                sec,
                target_outbound_tag: target_outbound_tag.clone(),
                section_matched_any: section_has_route_matchers,
            });
        } else if (store.settings.fakeip_enabled || any_routed_dns_section)
            && (sec.disable_fakeip || is_section_bypass_or_direct(sec))
        {
            section_dns_plans.push(SectionDnsPlan::BypassRealIp {
                sec,
                section_matched_any: section_has_route_matchers,
            });
        } else if (store.settings.fakeip_enabled || any_routed_dns_section)
            && has_direct_mode_override
        {
            section_dns_plans.push(SectionDnsPlan::OverrideBypassRealIp {
                sec,
                section_matched_any: section_has_route_matchers,
            });
        }

        if ipv6_active
            && !section_ipv6_supported(sec)
            && sec.action != "block"
            && sec.connection_type != "block"
            && target_outbound_tag != "block"
            && sec_exc_proto_subs.is_empty()
            // Skip sections that will be re-processed via section_dns_plans
            // (BypassRealIp / RoutedDns) — collect_custom_dns_section_rules
            // calls collect_section_aaaa_noerror_dns_rules internally, so
            // adding them here too would produce byte-identical duplicate rules.
            && !section_dns_plans.last().is_some_and(|plan| matches!(
                plan,
                SectionDnsPlan::BypassRealIp { sec: ps, .. } | SectionDnsPlan::RoutedDns { sec: ps, .. }
                if ps.id == sec.id
            ))
        {
            let prev_aaaa_len = per_sec_aaaa_dns_rules.len();
            collect_section_aaaa_noerror_dns_rules(
                sec,
                &cond_map,
                &store.settings.rulesets_dir,
                &store.settings.github_mirror,
                &mut rule_sets,
                &mut seen_rule_sets,
                ipv6_active,
                section_matched_any,
                &mut per_sec_aaaa_dns_rules,
            );
            if !sec_exc_dom_and_src_subs.is_empty() {
                for r in &mut per_sec_aaaa_dns_rules[prev_aaaa_len..] {
                    let wrapped =
                        wrap_rule_with_inverted_subrules(r.clone(), &sec_exc_dom_and_src_subs, &[]);
                    *r = wrapped;
                }
            }
            let aaaa_excl_modes: Vec<String> = sec
                .mode_overrides
                .iter()
                .filter(|ov| matches!(ov.behavior.as_str(), "disable" | "block"))
                .filter_map(|ov| crate::store::normalize_profile_slug(&ov.mode))
                .collect();
            if !sec.clash_modes.is_empty() || !aaaa_excl_modes.is_empty() {
                scope_dns_rules_with_modes(
                    &mut per_sec_aaaa_dns_rules,
                    prev_aaaa_len,
                    &sec.clash_modes,
                    &aaaa_excl_modes,
                );
            }
        }
    }

    if sec_rule_spans
        .iter()
        .any(|(sec, ..)| !sec.mode_overrides.is_empty())
    {
        let old_rules = std::mem::take(&mut rules);
        let mut cursor = 0usize;
        for (sec, base_target, start, end) in sec_rule_spans {
            if start > cursor {
                rules.extend(old_rules[cursor..start].iter().cloned());
            }
            let slice = &old_rules[start..end];
            if sec.mode_overrides.is_empty() {
                rules.extend(slice.iter().cloned());
            } else {
                let expanded = expand_section_rules_for_mode_overrides(
                    slice,
                    sec,
                    &base_target,
                    &section_outbound_tags,
                    &cond_map,
                    &store.settings.rulesets_dir,
                    &store.settings.github_mirror,
                    &mut rule_sets,
                    &mut seen_rule_sets,
                    ipv6_active,
                    &mut outbounds,
                );
                rules.extend(expanded);
            }
            cursor = end;
        }
        if cursor < old_rules.len() {
            rules.extend(old_rules[cursor..].iter().cloned());
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn build_server_isolation_and_pre_rules(
        store: &RouterStoreData,
        lan_override: Option<(&str, &[String])>,
        ipv6_active: bool,
        is_tachyon_core: bool,
        client_intercept_inbounds: &[&str],
        section_order_ids: &[(String, String)],
        section_outbound_tags: &HashMap<String, String>,
        ts_route_insert_idx: usize,
        emit_base_policy: &dyn Fn(&mut Vec<Value>, &mut bool),
        base_policy_emitted: &mut bool,
        used_ports: &mut HashSet<u16>,
        inbounds: &mut Vec<Value>,
        outbounds: &mut Vec<Value>,
        endpoints: &mut Vec<Value>,
        rules: &mut Vec<Value>,
    ) -> (
        Vec<String>,
        crate::net_stack::DhcpSplitDnsContext,
        HashSet<String>,
        Vec<String>,
        Vec<String>,
        Option<String>,
        usize,
    ) {
        let (lan_iface, lan_cidrs) = match lan_override {
            Some((iface, cidrs)) => (iface.to_string(), cidrs.to_vec()),
            None => {
                let iface = primary_lan_interface(store);
                let cidrs = detect_lan_interface_cidrs(&iface, ipv6_active);
                (iface, cidrs)
            }
        };
        #[cfg_attr(not(feature = "server-inbounds"), allow(unused_variables))]
        let emitted_server_tags: HashSet<String> = inbounds
            .iter()
            .chain(endpoints.iter())
            .filter_map(|v| v.get("tag").and_then(Value::as_str).map(String::from))
            .collect();
        #[cfg_attr(not(feature = "server-inbounds"), allow(unused_mut))]
        let mut all_server_inbounds: Vec<String> = Vec::new();
        #[cfg_attr(not(feature = "server-inbounds"), allow(unused_mut))]
        let mut lan_accessible_inbounds: Vec<String> = Vec::new();
        #[cfg_attr(not(feature = "server-inbounds"), allow(unused_mut))]
        let mut isolated_server_inbounds: Vec<String> = Vec::new();
        #[cfg_attr(not(feature = "server-inbounds"), allow(unused_mut))]
        let mut server_isolate_rules: Vec<Value> = Vec::new();
        let dhcp_ctx = crate::net_stack::read_runtime_dhcp_split_dns_context();
        let mut iso_domain_suffixes: Vec<String> = vec![
            ".local".to_string(),
            ".lan".to_string(),
            ".home.arpa".to_string(),
            ".internal".to_string(),
            ".localdomain".to_string(),
        ];
        for dom in &dhcp_ctx.local_domain_suffixes {
            let clean = dom.trim().trim_start_matches('.').to_ascii_lowercase();
            if clean.is_empty() {
                continue;
            }
            let dotted = format!(".{clean}");
            if !iso_domain_suffixes
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(&dotted))
            {
                iso_domain_suffixes.push(dotted);
            }
        }
        #[cfg(feature = "server-inbounds")]
        for srv in store.servers.iter().filter(|s| s.enabled) {
            let inb_tags = server_effective_inbound_tags(srv);
            let active_tags: Vec<String> = inb_tags
                .into_iter()
                .filter(|t| emitted_server_tags.contains(t))
                .collect();
            if active_tags.is_empty() {
                continue;
            }
            for inb_tag in active_tags {
                push_unique_str(&mut all_server_inbounds, &inb_tag);
                if srv.isolate_lan_for_users {
                    push_unique_str(&mut isolated_server_inbounds, &inb_tag);
                    let mut sub_cidrs: Vec<String> = Vec::new();
                    let mut has_explicit_subnets = false;
                    for raw_sub in &srv.isolated_subnets {
                        if !raw_sub.trim().is_empty() {
                            has_explicit_subnets = true;
                            if let Some(cidr) = parse_valid_cidr_token(raw_sub) {
                                push_unique_str(&mut sub_cidrs, &cidr);
                            }
                        }
                    }
                    let auth_users: Vec<String> = srv
                        .isolated_users
                        .iter()
                        .map(|u| u.trim().to_string())
                        .filter(|u| !u.is_empty())
                        .collect();

                    if !has_explicit_subnets || !sub_cidrs.is_empty() {
                        // Resolve hostnames via remote DNS first so DNS-rebound/internal hostnames
                        // are caught by CIDR/local checks and never fall back to local resolver/direct.
                        let mut resolve_rule = json!({
                            "action": "resolve",
                            "inbound": [inb_tag],
                            "server": "dns-remote",
                        });
                        if is_tachyon_core {
                            resolve_rule.set_bool("reject_unresolved_direct", true);
                        }
                        if !auth_users.is_empty() {
                            resolve_rule.set_val("auth_user", json!(auth_users));
                        }
                        server_isolate_rules.push(resolve_rule);

                        let mut domain_rule = json!({
                            "action": "reject",
                            "inbound": [inb_tag],
                            "domain": ["localhost", "ip6-localhost", "ip6-loopback"],
                            "domain_suffix": iso_domain_suffixes,
                        });
                        if !auth_users.is_empty() {
                            domain_rule.set_val("auth_user", json!(auth_users));
                        }
                        server_isolate_rules.push(domain_rule);

                        if is_tachyon_core {
                            let mut local_rule = json!({
                                "action": "reject",
                                "inbound": [inb_tag],
                                "ip_is_local": true,
                            });
                            if !auth_users.is_empty() {
                                local_rule.set_val("auth_user", json!(auth_users));
                            }
                            server_isolate_rules.push(local_rule);
                        }

                        if !has_explicit_subnets {
                            let mut priv_rule = json!({
                                "action": "reject",
                                "inbound": [inb_tag],
                                "ip_is_private": true,
                            });
                            if !auth_users.is_empty() {
                                priv_rule.set_val("auth_user", json!(auth_users));
                            }
                            server_isolate_rules.push(priv_rule);

                            let all_private_cidrs = vec![
                                "0.0.0.0/8",
                                "127.0.0.0/8",
                                "10.0.0.0/8",
                                "172.16.0.0/12",
                                "192.168.0.0/16",
                                "169.254.0.0/16",
                                "100.64.0.0/10",
                                "198.18.0.0/15",
                                "::/128",
                                "::1/128",
                                "fc00::/7",
                                "fe80::/10",
                                "::ffff:0.0.0.0/104",
                                "::ffff:10.0.0.0/104",
                                "::ffff:100.64.0.0/106",
                                "::ffff:127.0.0.0/104",
                                "::ffff:169.254.0.0/112",
                                "::ffff:172.16.0.0/108",
                                "::ffff:192.168.0.0/112",
                                "::ffff:198.18.0.0/111",
                            ];
                            let mut cidr_rule = json!({
                                "action": "reject",
                                "inbound": [inb_tag],
                                "ip_cidr": all_private_cidrs,
                            });
                            if !auth_users.is_empty() {
                                cidr_rule.set_val("auth_user", json!(auth_users));
                            }
                            server_isolate_rules.push(cidr_rule);
                        } else {
                            let mut cidr_rule = json!({
                                "action": "reject",
                                "inbound": [inb_tag],
                                "ip_cidr": sub_cidrs,
                            });
                            if !auth_users.is_empty() {
                                cidr_rule.set_val("auth_user", json!(auth_users));
                            }
                            server_isolate_rules.push(cidr_rule);
                        }
                    }
                } else {
                    push_unique_str(&mut lan_accessible_inbounds, &inb_tag);
                }
            }
        }

        let mut ts_route_rules: Vec<Value> = Vec::new();
        #[cfg_attr(not(feature = "server-inbounds"), allow(unused_mut))]
        let mut has_cgnat_rule = rules.iter().any(|r| {
            let Some(cidr) = r.get("ip_cidr") else {
                return false;
            };
            cidr.as_str()
                .is_some_and(|s| s == "100.64.0.0/10" || s == "fd7a:115c:a1e0::/48")
                || cidr.as_array().is_some_and(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .any(|s| s == "100.64.0.0/10" || s == "fd7a:115c:a1e0::/48")
                })
        });
        #[cfg(feature = "server-inbounds")]
        for srv in store
            .servers
            .iter()
            .filter(|s| s.enabled && s.is_embedded_tailscale())
        {
            let inb_tag = format!("srv-{}", srv.id);
            // Connections arriving from the Tailscale endpoint itself targeting
            // the router's own Tailscale IP must hit local services instead of
            // looping back into the same endpoint (#885). Only emit when the
            // endpoint is not LAN-isolated (so `lo-direct-out` exists).
            if lan_accessible_inbounds.iter().any(|t| t == &inb_tag) {
                ts_route_rules.push(json!({
                    "inbound": [inb_tag.clone()],
                    "ip_cidr": ["100.64.0.0/10", "fd7a:115c:a1e0::/48"],
                    "outbound": "lo-direct-out",
                }));
            }
            if !has_cgnat_rule {
                has_cgnat_rule = true;
                ts_route_rules.push(json!({
                    "ip_cidr": ["100.64.0.0/10", "fd7a:115c:a1e0::/48"],
                    "outbound": inb_tag,
                }));
            }
            if is_tachyon_core
                && (srv.tailscale_accept_routes || !srv.tailscale_use_exit_node.trim().is_empty())
            {
                ts_route_rules.push(json!({
                    "preferred_by": inb_tag,
                    "outbound": inb_tag,
                }));
            }
        }
        let client_ts_eps: Vec<&Value> = endpoints
            .iter()
            .filter(|ep| {
                ep.get("type").and_then(Value::as_str) == Some("tailscale")
                    && ep
                        .get("tag")
                        .and_then(Value::as_str)
                        .is_some_and(|t| !t.is_empty() && !t.starts_with("srv-"))
            })
            .collect();
        if !client_ts_eps.is_empty() {
            if !has_cgnat_rule
                && let Some(first_tag) = client_ts_eps[0].get("tag").and_then(Value::as_str)
            {
                ts_route_rules.push(json!({
                    "ip_cidr": ["100.64.0.0/10", "fd7a:115c:a1e0::/48"],
                    "outbound": first_tag,
                }));
            }
            if is_tachyon_core {
                for ep in &client_ts_eps {
                    let ep_tag = ep.get("tag").and_then(Value::as_str).unwrap_or("");
                    let accept_routes =
                        ep.get("accept_routes").and_then(Value::as_bool) != Some(false);
                    let exit_node_empty = ep
                        .get("exit_node")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or("")
                        .is_empty();
                    if !ep_tag.is_empty() && accept_routes && exit_node_empty {
                        ts_route_rules.push(json!({
                            "preferred_by": ep_tag,
                            "outbound": ep_tag,
                        }));
                    }
                }
            }
        }

        #[cfg_attr(not(feature = "server-inbounds"), allow(unused_mut))]
        let mut server_mode_rules: Vec<Value> = Vec::new();
        #[cfg(feature = "server-inbounds")]
        for srv in store.servers.iter().filter(|s| s.enabled) {
            let active_tags: Vec<String> = server_effective_inbound_tags(srv)
                .into_iter()
                .filter(|t| emitted_server_tags.contains(t))
                .collect();
            if active_tags.is_empty() {
                continue;
            }
            match srv.routing_mode.trim().to_ascii_lowercase().as_str() {
                "direct" => {
                    server_mode_rules.push(json!({
                        "inbound": active_tags,
                        "outbound": "direct"
                    }));
                }
                "section" => {
                    let sec_ref = srv.routing_section.trim();
                    if !sec_ref.is_empty()
                        && let Some(sec_out) = section_outbound_tags.get(sec_ref)
                    {
                        server_mode_rules.push(json!({
                            "inbound": active_tags,
                            "outbound": sec_out
                        }));
                    }
                }
                "telegram_ws" => {
                    if srv.protocol == "mtproto" {
                        server_mode_rules.push(json!({
                            "inbound": active_tags,
                            "outbound": "telegram-ws-bridge"
                        }));
                    }
                }
                _ => {
                    if srv.protocol == "mtproto" && srv.mtproto_telegram_ws {
                        server_mode_rules.push(json!({
                            "inbound": active_tags,
                            "outbound": "telegram-ws-bridge"
                        }));
                    }
                }
            }
        }

        // Splice server DNS hijack before LAN isolation rules so server DNS (e.g. AWG DNS = 10.8.0.1:53)
        // is never rejected by private-CIDR isolation, followed immediately by `server_isolate_rules`,
        // right after `sniff` and before `excluded_ips`, parental controls, bypass policies, and `server_mode_rules`.
        let sniff_insert_idx = rules
            .iter()
            .position(|r| r.get("action").and_then(Value::as_str) == Some("sniff"))
            .map_or(0, |i| i + 1);
        let mut sniff_splice_rules: Vec<Value> = Vec::new();
        if !all_server_inbounds.is_empty() {
            sniff_splice_rules.push(json!({
                "action": "hijack-dns",
                "inbound": all_server_inbounds.clone(),
                "port": 53
            }));
            sniff_splice_rules.push(json!({
                "action": "hijack-dns",
                "inbound": all_server_inbounds.clone(),
                "protocol": "dns"
            }));
        }
        sniff_splice_rules.extend(server_isolate_rules);
        let splice_len = sniff_splice_rules.len();
        if !sniff_splice_rules.is_empty() {
            rules.splice(sniff_insert_idx..sniff_insert_idx, sniff_splice_rules);
        }
        let eff_ts_route_insert_idx = if ts_route_insert_idx >= sniff_insert_idx {
            ts_route_insert_idx + splice_len
        } else {
            ts_route_insert_idx
        };

        // Splice remaining server-pre rules at `eff_ts_route_insert_idx` in exact top-to-bottom order:
        // lo/lan direct -> Tailscale CGNAT/ULA/preferred_by -> ip_is_private -> routing_mode.
        let mut combined_server_pre_rules: Vec<Value> = Vec::new();
        if !lan_accessible_inbounds.is_empty() {
            combined_server_pre_rules.push(json!({
                "inbound": lan_accessible_inbounds.clone(),
                "ip_cidr": if ipv6_active {
                    json!(["127.0.0.0/8", "::1/128"])
                } else {
                    json!(["127.0.0.0/8"])
                },
                "outbound": "lo-direct-out"
            }));
            if !lan_iface.is_empty() && !lan_cidrs.is_empty() {
                combined_server_pre_rules.push(json!({
                    "inbound": lan_accessible_inbounds.clone(),
                    "ip_cidr": lan_cidrs,
                    "outbound": "lan-direct-out"
                }));
            }
        }
        combined_server_pre_rules.extend(ts_route_rules);
        if !lan_accessible_inbounds.is_empty() {
            combined_server_pre_rules.push(json!({
                "inbound": lan_accessible_inbounds.clone(),
                "ip_is_private": true,
                "outbound": "direct"
            }));
        }
        combined_server_pre_rules.extend(server_mode_rules);
        let pre_splice_len = combined_server_pre_rules.len();
        if !combined_server_pre_rules.is_empty() {
            rules.splice(
                eff_ts_route_insert_idx..eff_ts_route_insert_idx,
                combined_server_pre_rules,
            );
        }

        if !*base_policy_emitted {
            emit_base_policy(rules, base_policy_emitted);
        }

        let def_sec_owned = effective_default_tunnel_section(store);
        let def_sec_id = def_sec_owned.trim();
        let diag_proxy_outbound = section_outbound_tags
            .get(def_sec_id)
            .filter(|t| *t != "direct" && *t != "block" && !t.starts_with("desync-"))
            .cloned()
            .or_else(|| {
                section_order_ids
                    .iter()
                    .filter(|(_, ctype)| {
                        let c = ctype.trim().to_ascii_lowercase();
                        !matches!(
                            c.as_str(),
                            "direct" | "bypass" | "hosts" | "block" | "reject" | "desync" | "dns"
                        )
                    })
                    .find_map(|(id, _)| {
                        section_outbound_tags
                            .get(id)
                            .filter(|t| {
                                *t != "direct" && *t != "block" && !t.starts_with("desync-")
                            })
                            .cloned()
                    })
            });
        let has_diag_proxy = diag_proxy_outbound.is_some();
        if let Some(diag_out) = diag_proxy_outbound {
            let diag_proxy_port = allocate_loopback_port(4536, used_ports);
            inbounds.push(json!({
                "type": "mixed",
                "tag": "diag-proxy-in",
                "listen": "127.0.0.1",
                "listen_port": diag_proxy_port
            }));
            rules.insert(
                eff_ts_route_insert_idx,
                json!({
                    "inbound": ["diag-proxy-in"],
                    "outbound": diag_out
                }),
            );
        }
        let lists_proxy_outbound =
            resolve_lists_download_outbound_tag(store, section_outbound_tags, section_order_ids)
                .map(str::to_string);
        let has_lists_proxy = lists_proxy_outbound.is_some();
        if let Some(ref detour_tag) = lists_proxy_outbound {
            let lists_proxy_port = allocate_loopback_port(4535, used_ports);
            inbounds.push(json!({
                "type": "mixed",
                "tag": "download-lists-mixed-in",
                "listen": "127.0.0.1",
                "listen_port": lists_proxy_port
            }));
            rules.insert(
                eff_ts_route_insert_idx,
                json!({
                    "inbound": ["download-lists-mixed-in"],
                    "outbound": detour_tag
                }),
            );
        }
        let vpn_resolve_insert_idx = eff_ts_route_insert_idx
            + pre_splice_len
            + usize::from(has_diag_proxy)
            + usize::from(has_lists_proxy);

        if effective_routing_strategy(store).eq_ignore_ascii_case("full_tunnel") {
            let def_sec_owned = effective_default_tunnel_section(store);
            let def_sec_id = def_sec_owned.trim();
            let def_sec_obj = store.sections.iter().find(|s| s.id == def_sec_id);
            let def_fail_closed_down = def_sec_obj.is_some_and(|s| {
                s.enabled
                    && crate::store::is_fail_closed_section(s)
                    && section_outbound_tags
                        .get(&s.id)
                        .is_none_or(|t| t == "block" || t == "direct")
            });
            let any_fail_closed_down = store.sections.iter().any(|s| {
                s.enabled
                    && crate::store::is_fail_closed_section(s)
                    && section_outbound_tags
                        .get(&s.id)
                        .is_none_or(|t| t == "block" || t == "direct")
            });
            if def_fail_closed_down || any_fail_closed_down {
                rules.push(json!({
                    "inbound": client_intercept_inbounds,
                    "action": "reject"
                }));
            } else {
                let mut full_tunnel_target = section_outbound_tags
                    .get(def_sec_id)
                    .filter(|t| *t != "direct" && *t != "block")
                    .cloned();
                if full_tunnel_target.is_none() {
                    full_tunnel_target = section_order_ids
                        .iter()
                        .filter(|(_, ctype)| ctype != "desync")
                        .find_map(|(id, _)| {
                            section_outbound_tags
                                .get(id)
                                .filter(|t| *t != "direct" && *t != "block")
                                .cloned()
                        })
                        .or_else(|| {
                            section_order_ids.iter().find_map(|(id, _)| {
                                section_outbound_tags
                                    .get(id)
                                    .filter(|t| *t != "direct" && *t != "block")
                                    .cloned()
                            })
                        });
                }
                if let Some(target_tag) = full_tunnel_target {
                    rules.push(json!({
                        "inbound": client_intercept_inbounds,
                        "outbound": target_tag
                    }));
                } else if crate::store::has_fail_closed_section(store)
                    || !store.settings.emergency_direct_bypass
                {
                    rules.push(json!({
                        "inbound": client_intercept_inbounds,
                        "action": "reject"
                    }));
                }
            }
        }

        if is_tachyon_core {
            move_wireguard_outbounds_to_endpoints(outbounds, endpoints);
            share_wireguard_client_outbounds(outbounds, endpoints);
        }
        sanitize_xhttp_transports(outbounds);
        sanitize_outbound_packet_encoding(outbounds);
        sanitize_invalid_reality_outbounds(outbounds, rules);
        sanitize_incompatible_snell_and_mtproto_outbounds(outbounds, rules);
        sanitize_dialer_fragments(outbounds);
        sanitize_dialer_fragments(endpoints);
        sanitize_tewfai_outbounds(outbounds);
        apply_settings_tcp_profile(outbounds, endpoints, &store.settings.tcp_profile);
        apply_warp_l2tp_mtu_cap(outbounds, endpoints, store);
        let failover_desync_tags =
            collect_failover_desync_tags(outbounds, endpoints, section_outbound_tags);
        apply_desync_settings_to_outbounds(outbounds, &store.settings, &failover_desync_tags);

        if !lan_accessible_inbounds.is_empty() {
            outbounds.push(json!({
                "type": "direct",
                "tag": "lo-direct-out",
                "bind_interface": "lo"
            }));
            if !lan_iface.is_empty() {
                outbounds.push(json!({
                    "type": "direct",
                    "tag": "lan-direct-out",
                    "bind_interface": lan_iface
                }));
            }
        }

        // Resolve any `detour` referencing a RoutingSection ID to its compiled outbound tag.
        for item in outbounds.iter_mut().chain(endpoints.iter_mut()) {
            if let Some(obj) = item.as_object_mut()
                && let Some(det) = obj.get("detour").and_then(Value::as_str).map(str::trim)
                && let Some(resolved_tag) = section_outbound_tags.get(det)
            {
                obj.set_val("detour", json!(resolved_tag));
            }
        }
        break_outbound_detour_cycles(outbounds, endpoints);

        // Built-in `direct` and `block` outbounds
        outbounds.push(json!({
            "type": "direct",
            "tag": "direct"
        }));
        outbounds.push(json!({
            "type": "block",
            "tag": "block"
        }));
        (
            all_server_inbounds,
            dhcp_ctx,
            emitted_server_tags,
            isolated_server_inbounds,
            lan_accessible_inbounds,
            lists_proxy_outbound,
            vpn_resolve_insert_idx,
        )
    }

    let (
        all_server_inbounds,
        dhcp_ctx,
        emitted_server_tags,
        isolated_server_inbounds,
        lan_accessible_inbounds,
        lists_proxy_outbound,
        vpn_resolve_insert_idx,
    ) = build_server_isolation_and_pre_rules(
        store,
        lan_override,
        ipv6_active,
        is_tachyon_core,
        &client_intercept_inbounds,
        &section_order_ids,
        &section_outbound_tags,
        ts_route_insert_idx,
        &emit_base_policy,
        &mut base_policy_emitted,
        &mut used_ports,
        &mut inbounds,
        &mut outbounds,
        &mut endpoints,
        &mut rules,
    );

    // 4. DNS configuration (`127.0.0.42:53` + FakeIP + SafeSearch + resilient DoH failover groups)
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn build_core_dns_block(
        store: &RouterStoreData,
        adguard_rt_dir_override: Option<&std::path::Path>,
        all_server_inbounds: &[String],
        cond_map: &HashMap<&str, &TrafficCondition>,
        dhcp_ctx: &crate::net_stack::DhcpSplitDnsContext,
        emitted_server_tags: &HashSet<String>,
        endpoints: &mut [Value],
        has_source_dns: bool,
        ipv6_active: bool,
        ipv6_state: crate::store::EffectiveIpv6State,
        is_tachyon_core: bool,
        isolated_server_inbounds: &[String],
        lan_accessible_inbounds: &[String],
        outbounds: &mut [Value],
        per_sec_aaaa_dns_rules: Vec<Value>,
        rule_sets: &mut Vec<Value>,
        safe_search_ips: &[String],
        section_dns_plans: &[SectionDnsPlan<'_>],
        section_outbound_tags: &HashMap<String, String>,
        seen_rule_sets: &mut HashMap<String, bool>,
        source_tag_map: &HashMap<String, Vec<String>>,
        ts_dns_metas: &[TailscaleEndpointDnsMeta],
        vpn_resolve_rules: &mut Vec<Value>,
    ) -> Value {
        #[cfg(not(feature = "server-inbounds"))]
        let _ = emitted_server_tags;
        let split_dns_tokens = |items: &[String]| -> Vec<String> {
            let mut out = Vec::new();
            for item in items {
                for part in item.split([',', ' ', '\t', '\n', '\r']) {
                    let t = part.trim();
                    if !t.is_empty() && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(t)) {
                        out.push(t.to_string());
                    }
                }
            }
            out
        };

        let build_tls_obj_for_host = |host: &str, is_ip: bool, doq_ech: bool| -> Value {
            let mut t = json!({ "enabled": true });
            if is_ip {
                if let Some(sni) = lookup_known_dns_server_name(host) {
                    t.set_val("server_name", json!(sni));
                }
            } else {
                t.set_val("server_name", json!(host));
            }
            if doq_ech {
                t.set_val("ech", json!({ "enabled": true }));
            }
            t
        };

        let build_bootstrap_entry = |tag: &str, boot_dns: &str| -> Value {
            let boot_host_owned = extract_host_only(boot_dns);
            let boot_host = if boot_host_owned.is_empty() {
                "77.88.8.8"
            } else {
                boot_host_owned.as_str()
            };
            let boot_is_ip = crate::store::valid_ip_with_zone(boot_host);
            let boot_scheme = boot_dns.trim().to_ascii_lowercase();
            if boot_scheme.starts_with("https://") || boot_scheme.starts_with("doh://") {
                let mut o = json!({
                    "type": "https",
                    "tag": tag,
                    "server": boot_host,
                    "server_port": extract_url_port(boot_dns, 443),
                    "tls": build_tls_obj_for_host(boot_host, boot_is_ip, false)
                });
                let path = extract_url_path(boot_dns).unwrap_or_else(|| "/dns-query".to_string());
                o.set_val(
                    "path",
                    json!(if path == "/" { "/dns-query" } else { &path }),
                );
                o
            } else if boot_scheme.starts_with("quic://") || boot_scheme.starts_with("doq://") {
                let boot_port = extract_url_port(boot_dns, 784);
                json!({
                    "type": "quic",
                    "tag": tag,
                    "server": boot_host,
                    "server_port": boot_port,
                    "tls": build_tls_obj_for_host(boot_host, boot_is_ip, false)
                })
            } else if boot_scheme.starts_with("tls://") || boot_scheme.starts_with("dot://") {
                let boot_port = extract_url_port(boot_dns, 853);
                json!({
                    "type": "tls",
                    "tag": tag,
                    "server": boot_host,
                    "server_port": boot_port,
                    "tls": build_tls_obj_for_host(boot_host, boot_is_ip, false)
                })
            } else {
                let boot_port = extract_url_port(boot_dns, 53);
                json!({
                    "type": "udp",
                    "tag": tag,
                    "server": boot_host,
                    "server_port": boot_port
                })
            }
        };

        let out_iface_pre = store.settings.output_network_interface.trim();
        let bind_default_iface_pre = !store.settings.mwan3_compat
            && store.settings.enable_output_network_interface
            && !out_iface_pre.is_empty();

        let mut boot_list = split_dns_tokens(&store.settings.bootstrap_dns_servers);
        if !ipv6_active {
            boot_list.retain(|x| !extract_host_only(x).contains(':'));
        }
        if store.settings.fallback_wan_bootstrap {
            for wan_ip in get_wan_dns_servers() {
                if !ipv6_active && wan_ip.contains(':') {
                    continue;
                }
                if !boot_list.iter().any(|x| x.eq_ignore_ascii_case(&wan_ip)) {
                    boot_list.push(wan_ip);
                }
            }
        }
        let boot_has_ip = boot_list
            .iter()
            .any(|x| crate::store::valid_ip_with_zone(&extract_host_only(x)));
        let boot_uses_dhcp_only = boot_list.is_empty() && store.settings.dns_dhcp_fallback;
        let boot_needs_dhcp_member =
            !boot_has_ip && !boot_uses_dhcp_only && store.settings.dns_dhcp_fallback;
        if !boot_has_ip && !boot_uses_dhcp_only && !boot_needs_dhcp_member {
            boot_list.push("77.88.8.8".to_string());
        }

        let mut dns_servers_vec: Vec<Value> = Vec::new();
        let mut bootstrap_udp_endpoints: HashSet<String> = HashSet::new();
        if store.settings.dns_dhcp_fallback {
            let mut dhcp_srv = json!({
                "type": "dhcp",
                "tag": "dns-dhcp"
            });
            if bind_default_iface_pre {
                dhcp_srv.set_val("interface", json!(out_iface_pre));
            }
            dns_servers_vec.push(dhcp_srv);
        }
        if store.settings.dns_mdns_enabled {
            dns_servers_vec.push(json!({
                "type": "mdns",
                "tag": "dns-mdns"
            }));
        }
        if boot_uses_dhcp_only {
            let mut boot_dhcp = json!({
                "type": "dhcp",
                "tag": "dns-bootstrap"
            });
            if bind_default_iface_pre {
                boot_dhcp.set_val("interface", json!(out_iface_pre));
            }
            dns_servers_vec.push(boot_dhcp);
        } else if boot_list.len() == 1 && !boot_needs_dhcp_member {
            let entry = build_bootstrap_entry("dns-bootstrap", &boot_list[0]);
            if entry.get("type").and_then(Value::as_str) == Some("udp")
                && let (Some(srv), Some(port)) = (
                    entry.get("server").and_then(Value::as_str),
                    entry.get("server_port").and_then(Value::as_u64),
                )
            {
                bootstrap_udp_endpoints.insert(format!("{srv}:{port}"));
            }
            dns_servers_vec.push(entry);
        } else {
            let first_ip_tag = boot_list.iter().enumerate().find_map(|(idx, raw)| {
                let host = extract_host_only(raw);
                crate::store::valid_ip_with_zone(&host)
                    .then(|| format!("dns-bootstrap-{}", idx + 1))
            });
            let mut boot_tags =
                Vec::with_capacity(boot_list.len() + usize::from(boot_needs_dhcp_member));
            for (i, boot_dns) in boot_list.iter().enumerate() {
                let tag = format!("dns-bootstrap-{}", i + 1);
                let mut entry = build_bootstrap_entry(&tag, boot_dns);
                let host = extract_host_only(boot_dns);
                if !host.is_empty() && !crate::store::valid_ip_with_zone(&host) {
                    if let Some(ref ip_tag) = first_ip_tag {
                        entry.set_val("domain_resolver", json!(ip_tag));
                    } else if boot_needs_dhcp_member {
                        entry.set_str("domain_resolver", "dns-dhcp");
                    }
                }
                if entry.get("type").and_then(Value::as_str) == Some("udp")
                    && let (Some(srv), Some(port)) = (
                        entry.get("server").and_then(Value::as_str),
                        entry.get("server_port").and_then(Value::as_u64),
                    )
                {
                    bootstrap_udp_endpoints.insert(format!("{srv}:{port}"));
                }
                dns_servers_vec.push(entry);
                boot_tags.push(tag);
            }
            if boot_needs_dhcp_member {
                boot_tags.push("dns-dhcp".to_string());
            }
            dns_servers_vec.push(json!({
                "type": "group",
                "tag": "dns-bootstrap",
                "mode": "parallel",
                "error_ttl": "30s",
                "timeout": "3s",
                "servers": boot_tags
            }));
        }

        let primary_detour: Option<&str> = if store.settings.dns_detour_enabled {
            let target = store.settings.dns_detour_section.trim();
            section_outbound_tags
                .get(target)
                .map(String::as_str)
                .filter(|t| !t.is_empty() && *t != "direct")
        } else {
            None
        };
        let desync_dns_detour: Option<&str> =
            if primary_detour.is_none() && store.settings.dns_desync_doh_dot {
                outbounds
                    .iter()
                    .find(|o| o.get("type").and_then(Value::as_str) == Some("desync"))
                    .and_then(|o| o.get("tag").and_then(Value::as_str))
                    .filter(|t| !t.is_empty())
                    .or(Some("adaptive-desync-default"))
            } else {
                None
            };

        let mut main_list = split_dns_tokens(&store.settings.dns_servers);
        if !ipv6_active {
            main_list.retain(|x| !extract_host_only(x).contains(':'));
        }
        if main_list.is_empty() {
            main_list.push("1.1.1.1".to_string());
        }

        let mut remote_group_members: Vec<String> = Vec::new();
        let mut has_encrypted_primary = false;
        let mut seen_non_loopback_primary = false;
        let mut seen_encrypted_fb: HashSet<String> = HashSet::new();
        for (i, main_dns) in main_list.iter().enumerate() {
            let tag = format!("dns-remote-{}", i + 1);
            let main_host_owned = extract_host_only(main_dns);
            let main_host = if main_host_owned.is_empty() {
                "1.1.1.1"
            } else {
                main_host_owned.as_str()
            };
            let main_is_ip = crate::store::valid_ip_with_zone(main_host);
            if !main_host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
            {
                seen_non_loopback_primary = true;
            }
            let lower_dns = main_dns.trim().to_ascii_lowercase();
            if lower_dns.starts_with("tdns://") {
                let tdns_detour = primary_detour.or(desync_dns_detour);
                if let Some(tdns_obj) = parse_tdns_dns_server_entry(&tag, main_dns, tdns_detour) {
                    has_encrypted_primary = true;
                    dns_servers_vec.push(tdns_obj);
                    remote_group_members.push(tag);
                }
                continue;
            }
            let has_explicit_scheme = lower_dns.contains("://");
            let mut obj = if lower_dns.starts_with("tls://") || lower_dns.starts_with("dot://") {
                json!({
                    "type": "tls",
                    "tag": tag,
                    "server": main_host,
                    "server_port": extract_url_port(main_dns, 853),
                    "tls": build_tls_obj_for_host(main_host, main_is_ip, store.settings.dns_doq_ech)
                })
            } else if lower_dns.starts_with("quic://") || lower_dns.starts_with("doq://") {
                json!({
                    "type": "quic",
                    "tag": tag,
                    "server": main_host,
                    "server_port": extract_url_port(main_dns, 784),
                    "tls": build_tls_obj_for_host(main_host, main_is_ip, store.settings.dns_doq_ech)
                })
            } else if lower_dns.starts_with("udp://") {
                json!({
                    "type": "udp",
                    "tag": tag,
                    "server": main_host,
                    "server_port": extract_url_port(main_dns, 53)
                })
            } else if lower_dns.starts_with("tcp://") {
                json!({
                    "type": "tcp",
                    "tag": tag,
                    "server": main_host,
                    "server_port": extract_url_port(main_dns, 53)
                })
            } else if lower_dns.starts_with("https://")
                || lower_dns.starts_with("doh://")
                || (!has_explicit_scheme && store.settings.dns_type == "doh")
            {
                let mut o = json!({
                    "type": "https",
                    "tag": tag,
                    "server": main_host,
                    "server_port": extract_url_port(main_dns, 443),
                    "tls": build_tls_obj_for_host(main_host, main_is_ip, store.settings.dns_doq_ech)
                });
                let path = extract_url_path(main_dns).unwrap_or_else(|| "/dns-query".to_string());
                o["path"] = json!(if path.is_empty() || path == "/" {
                    "/dns-query"
                } else {
                    &path
                });
                o
            } else if store.settings.dns_type == "dot" {
                json!({
                    "type": "tls",
                    "tag": tag,
                    "server": main_host,
                    "server_port": extract_url_port(main_dns, 853),
                    "tls": build_tls_obj_for_host(main_host, main_is_ip, store.settings.dns_doq_ech)
                })
            } else if store.settings.dns_type == "doq" {
                json!({
                    "type": "quic",
                    "tag": tag,
                    "server": main_host,
                    "server_port": extract_url_port(main_dns, 784),
                    "tls": build_tls_obj_for_host(main_host, main_is_ip, store.settings.dns_doq_ech)
                })
            } else {
                json!({
                    "type": "udp",
                    "tag": tag,
                    "server": main_host,
                    "server_port": extract_url_port(main_dns, 53)
                })
            };
            if let Some(det) = primary_detour {
                obj.set_val("detour", json!(det));
            } else if matches!(
                obj.get("type").and_then(Value::as_str),
                Some("https" | "tls" | "quic")
            ) && let Some(desync_det) = desync_dns_detour
            {
                obj.set_val("detour", json!(desync_det));
            }
            if !main_is_ip {
                obj.set_str("domain_resolver", "dns-bootstrap");
            }
            if obj.get("type").and_then(Value::as_str) == Some("udp")
                && let (Some(srv), Some(port)) = (
                    obj.get("server").and_then(Value::as_str),
                    obj.get("server_port").and_then(Value::as_u64),
                )
            {
                bootstrap_udp_endpoints.insert(format!("{srv}:{port}"));
            }
            if matches!(
                obj.get("type").and_then(Value::as_str),
                Some("https" | "tls" | "quic")
            ) {
                has_encrypted_primary = true;
                let enc_key = format!(
                    "{}|{}|{}|{}|{}",
                    obj["type"].as_str().unwrap_or(""),
                    obj["server"].as_str().unwrap_or(""),
                    obj["server_port"].as_u64().unwrap_or(0),
                    obj.get("path").and_then(Value::as_str).unwrap_or(""),
                    obj.get("detour").and_then(Value::as_str).unwrap_or("")
                );
                seen_encrypted_fb.insert(enc_key);
            }
            dns_servers_vec.push(obj);
            remote_group_members.push(tag);
        }

        let all_loopback_primary = !remote_group_members.is_empty() && !seen_non_loopback_primary;
        let fail_closed_detour_dns = primary_detour.is_some()
            && crate::net_stack::direct_fallback_veto(store).is_some()
            && !remote_group_members.is_empty();

        if !fail_closed_detour_dns && !all_loopback_primary {
            let mut fallback_candidates = split_dns_tokens(&store.settings.dns_fallback_servers);
            if !store.settings.fallback_dns_server.trim().is_empty() {
                for tok in
                    split_dns_tokens(std::slice::from_ref(&store.settings.fallback_dns_server))
                {
                    if !fallback_candidates
                        .iter()
                        .any(|x| x.eq_ignore_ascii_case(&tok))
                    {
                        fallback_candidates.push(tok);
                    }
                }
            }
            fallback_candidates
                .retain(|tok| !main_list.iter().any(|m| m.eq_ignore_ascii_case(tok)));
            if has_encrypted_primary {
                // Keep encrypted primary DNS strictly isolated from plain UDP resolvers:
                // tachyon-core's `group[mode=stable]` picks randomly among clean members
                // and treats ISP-spoofed NXDOMAIN/NODATA from UDP as valid answers.
                let mut fb_idx = 0usize;
                for raw_fb in &fallback_candidates {
                    let enc_type = infer_dns_entry_type(raw_fb, "");
                    if !matches!(enc_type, "doh" | "dot" | "doq" | "tdns") {
                        continue;
                    }
                    let fb_tag = format!("dns-fallback-{}", fb_idx + 1);
                    let fb_obj = if enc_type == "tdns" {
                        let Some(obj) =
                            parse_tdns_dns_server_entry(&fb_tag, raw_fb, desync_dns_detour)
                        else {
                            continue;
                        };
                        if !ipv6_active && obj["server"].as_str().is_some_and(|h| h.contains(':')) {
                            continue;
                        }
                        obj
                    } else {
                        let fb_host_owned = extract_host_only(raw_fb);
                        let fb_host = if fb_host_owned.is_empty() {
                            raw_fb.trim()
                        } else {
                            fb_host_owned.as_str()
                        };
                        if fb_host.is_empty() || (!ipv6_active && fb_host.contains(':')) {
                            continue;
                        }
                        let mut obj =
                            build_dns_server_entry(&fb_tag, enc_type, raw_fb, desync_dns_detour);
                        if store.settings.dns_doq_ech
                            && let Some(tls_obj) = obj.get_mut("tls").and_then(Value::as_object_mut)
                        {
                            tls_obj.set_val("ech", json!({ "enabled": true }));
                        }
                        obj
                    };
                    fb_idx += 1;
                    let enc_key = format!(
                        "{}|{}|{}|{}|{}",
                        fb_obj["type"].as_str().unwrap_or(""),
                        fb_obj["server"].as_str().unwrap_or(""),
                        fb_obj["server_port"].as_u64().unwrap_or(0),
                        fb_obj.get("path").and_then(Value::as_str).unwrap_or(""),
                        fb_obj.get("detour").and_then(Value::as_str).unwrap_or("")
                    );
                    if !seen_encrypted_fb.insert(enc_key) {
                        continue;
                    }
                    dns_servers_vec.push(fb_obj);
                    remote_group_members.push(fb_tag);
                }
                if bootstrap_udp_endpoints.is_empty()
                    && !remote_group_members.iter().any(|t| t == "dns-bootstrap")
                {
                    remote_group_members.push("dns-bootstrap".to_string());
                }
            } else {
                if store.settings.fallback_wan_main {
                    for wan_ip in get_wan_dns_servers() {
                        if !ipv6_active && wan_ip.contains(':') {
                            continue;
                        }
                        if !fallback_candidates
                            .iter()
                            .any(|x| x.eq_ignore_ascii_case(&wan_ip))
                            && !main_list.iter().any(|m| m.eq_ignore_ascii_case(&wan_ip))
                        {
                            fallback_candidates.push(wan_ip);
                        }
                    }
                }
                let mut fb_idx = 0usize;
                for raw_fb in &fallback_candidates {
                    let fb_host_owned = extract_host_only(raw_fb);
                    let fb_host = if fb_host_owned.is_empty() {
                        raw_fb.trim()
                    } else {
                        fb_host_owned.as_str()
                    };
                    if fb_host.is_empty() || (!ipv6_active && fb_host.contains(':')) {
                        continue;
                    }
                    let fb_port = extract_url_port(raw_fb, 53);
                    let ep_key = format!("{fb_host}:{fb_port}");
                    if !bootstrap_udp_endpoints.insert(ep_key) {
                        continue;
                    }
                    fb_idx += 1;
                    let fb_tag = format!("dns-fallback-{fb_idx}");
                    let mut fb_obj = json!({
                        "type": "udp",
                        "tag": fb_tag,
                        "server": fb_host,
                        "server_port": fb_port
                    });
                    if !crate::store::valid_ip_with_zone(fb_host) {
                        fb_obj.set_str("domain_resolver", "dns-bootstrap");
                    }
                    dns_servers_vec.push(fb_obj);
                    remote_group_members.push(fb_tag);
                }

                if store.settings.fallback_wan_main
                    && store.settings.dns_dhcp_fallback
                    && !remote_group_members.iter().any(|t| t == "dns-dhcp")
                {
                    remote_group_members.push("dns-dhcp".to_string());
                }
                if !remote_group_members.iter().any(|t| t == "dns-bootstrap") {
                    remote_group_members.push("dns-bootstrap".to_string());
                }
            }
        }
        let dns_group_mode = resolve_dns_group_mode(store);
        dns_servers_vec.push(json!({
            "type": "group",
            "tag": "dns-remote",
            "mode": dns_group_mode,
            "error_ttl": "30s",
            "timeout": "8s",
            "servers": remote_group_members
        }));

        let fakeip_v4 = if store.settings.fakeip_inet4_range.trim().is_empty() {
            "198.18.0.0/15"
        } else {
            store.settings.fakeip_inet4_range.trim()
        };
        let fakeip_v6 = if store.settings.fakeip_inet6_range.trim().is_empty() {
            crate::store::DEFAULT_FAKEIP_V6
        } else {
            store.settings.fakeip_inet6_range.trim()
        };

        if store.settings.fakeip_enabled {
            let mut fakeip_srv = json!({
                "type": "fakeip",
                "tag": "dns-fakeip",
                "inet4_range": fakeip_v4
            });
            if ipv6_active {
                fakeip_srv.set_val("inet6_range", json!(fakeip_v6));
            }
            dns_servers_vec.push(fakeip_srv);
        }
        let mut dns_rules_vec: Vec<Value> = Vec::new();
        let configured_dns_hosts = collect_configured_dns_hostnames(&dns_servers_vec, store);
        let mut endpoint_domains = collect_proxy_endpoint_domains(outbounds, endpoints, store);
        for host in &configured_dns_hosts {
            push_unique_str(&mut endpoint_domains, host);
        }
        if !endpoint_domains.is_empty() {
            let mut ep_rule = json!({
                "domain": endpoint_domains,
                "action": "route",
                "server": "dns-bootstrap"
            });
            if !ipv6_active {
                ep_rule.set_val("query_type", json!(["A"]));
            }
            dns_rules_vec.push(ep_rule);
        }
        let ntp_domains = collect_system_ntp_domains();
        if !ntp_domains.is_empty() {
            dns_rules_vec.push(json!({
                "domain": ntp_domains,
                "action": "route",
                "server": "dns-bootstrap"
            }));
        }
        if store.settings.dns_strip_svcb_hints {
            dns_rules_vec.push(json!({
                "query_type": ["HTTPS", "SVCB"],
                "action": "predefined",
                "rcode": "NOERROR"
            }));
        }
        dns_rules_vec.push(json!({
            "domain": ["use-application-dns.net"],
            "domain_suffix": [".use-application-dns.net"],
            "action": "reject"
        }));
        if crate::store::effective_dns_intercept_all(store) {
            let filtered_doh_suffixes: Vec<&str> = [
                "dns.google",
                "dns.google.com",
                "cloudflare-dns.com",
                "one.one.one.one",
                "cloudflare-gateway.com",
                "dns.quad9.net",
                "quad9.net",
                "doh.opendns.com",
                "dns.umbrella.com",
                "dns.adguard.com",
                "dns.adguard-dns.com",
                "adguard-dns.com",
                "dns.nextdns.io",
                "doh.cleanbrowsing.org",
                "doh.mullvad.net",
                "dns.mullvad.net",
                "dns.controld.com",
                "freedns.controld.com",
                "dot.dns.yandex.net",
                "doh.libredns.gr",
                "dns1.nextdns.io",
                "dns2.nextdns.io",
                "dns.comss.one",
                "router.comss.one",
                "dns.sb",
                "doh.sb",
                "joindns4.eu",
                "dns-ai.ru",
                "dns.alidns.com",
                "doh.pub",
                "dot.pub",
                "doh.360.cn",
                "doh.applied-privacy.net",
                "dns.digitale-gesellschaft.ch",
                "dns.switch.ch",
                "doh.ffmuc.net",
                "dns.njal.la",
                "doh.xfinity.com",
                "dns.twnic.tw",
                "use-application-dns.net",
                "mask.icloud.com",
                "mask-h2.icloud.com",
            ]
            .into_iter()
            .filter(|suffix| {
                let dot_suffix = format!(".{suffix}");
                !configured_dns_hosts
                    .iter()
                    .any(|h| h == suffix || h.ends_with(&dot_suffix))
            })
            .collect();
            if !filtered_doh_suffixes.is_empty() {
                dns_rules_vec.push(json!({
                    "action": "predefined",
                    "domain_suffix": filtered_doh_suffixes,
                    "rcode": "NXDOMAIN"
                }));
            }
        }
        if !safe_search_ips.is_empty() {
            dns_servers_vec.push(json!({
                "type": "hosts",
                "tag": "dns-safesearch",
                "predefined": {
                    "www.google.com": ["216.239.38.120"],
                    "google.com": ["216.239.38.120"],
                    "www.youtube.com": ["216.239.38.120"],
                    "m.youtube.com": ["216.239.38.120"],
                    "youtubei.googleapis.com": ["216.239.38.120"],
                    "www.bing.com": ["204.79.197.220"],
                    "duckduckgo.com": ["52.142.124.215"],
                    "www.duckduckgo.com": ["52.142.124.215"],
                    "yandex.ru": ["213.180.193.56"],
                    "ya.ru": ["213.180.193.56"]
                }
            }));
            let mut safe_rule = json!({
                "source_ip_cidr": safe_search_ips,
                "domain": [
                    "www.google.com",
                    "google.com",
                    "www.youtube.com",
                    "m.youtube.com",
                    "youtubei.googleapis.com",
                    "www.bing.com",
                    "duckduckgo.com",
                    "www.duckduckgo.com",
                    "yandex.ru",
                    "ya.ru"
                ],
                "server": "dns-safesearch"
            });
            if has_source_dns && ipv6_active {
                expand_source_cidrs_with_v4_mapped(&mut safe_rule);
            }
            dns_rules_vec.push(safe_rule);
        }
        let wan_dns = if section_dns_plans.is_empty() {
            Vec::new()
        } else {
            get_wan_dns_servers()
        };
        let eff_dns_strategy = crate::store::effective_dns_strategy(&store.settings, ipv6_state);
        let expand_v4_mapped = has_source_dns && ipv6_active;
        // Explicit custom DNS sections (e.g. IPv6 overlay resolvers) must evaluate before
        // the global `!ipv6_active` AAAA -> NOERROR rule so AAAA lookups still reach them.
        if !section_dns_plans.is_empty() {
            let mut custom_ctx = CustomDnsEmitCtx {
                store,
                cond_map,
                section_outbound_tags,
                rule_sets,
                seen_rule_sets,
                dns_servers_vec: &mut dns_servers_vec,
                dns_rules_vec: &mut dns_rules_vec,
                ipv6_active,
                bind_default_iface_pre,
                out_iface_pre,
                wan_dns: &wan_dns,
                eff_dns_strategy: &eff_dns_strategy,
                expand_v4_mapped,
            };
            for plan in section_dns_plans {
                if let SectionDnsPlan::CustomDns(sec) = plan {
                    emit_custom_dns_plan(&mut custom_ctx, sec, true);
                }
            }
        }
        if !ipv6_active {
            dns_rules_vec.push(json!({
                "query_type": ["AAAA"],
                "action": "predefined",
                "rcode": "NOERROR"
            }));
        } else if !per_sec_aaaa_dns_rules.is_empty() {
            dns_rules_vec.extend(per_sec_aaaa_dns_rules);
        }
        let effective_adguard_rt_dir = adguard_rt_dir_override
            .map(|p| p.to_path_buf())
            .unwrap_or_else(crate::store::runtime_state_dir);
        append_adguard_and_hosts_dns_rules(
            store,
            &effective_adguard_rt_dir,
            adguard_rt_dir_override.is_some(),
            ipv6_active,
            &mut dns_servers_vec,
            &mut dns_rules_vec,
            rule_sets,
            seen_rule_sets,
        );
        if !store.settings.fakeip_exclude.is_empty() && store.settings.fakeip_enabled {
            dns_rules_vec.extend(build_fakeip_exclude_dns_rules_with_ttl(
                &store.settings.fakeip_exclude,
                Some(store.settings.dns_rewrite_ttl),
            ));
        }
        if !section_dns_plans.is_empty() {
            for plan in section_dns_plans {
                match plan {
                    SectionDnsPlan::CustomDns(sec) => {
                        let mut custom_ctx = CustomDnsEmitCtx {
                            store,
                            cond_map,
                            section_outbound_tags,
                            rule_sets,
                            seen_rule_sets,
                            dns_servers_vec: &mut dns_servers_vec,
                            dns_rules_vec: &mut dns_rules_vec,
                            ipv6_active,
                            bind_default_iface_pre,
                            out_iface_pre,
                            wan_dns: &wan_dns,
                            eff_dns_strategy: &eff_dns_strategy,
                            expand_v4_mapped,
                        };
                        emit_custom_dns_plan(&mut custom_ctx, sec, false);
                    }
                    SectionDnsPlan::BypassRealIp {
                        sec,
                        section_matched_any,
                    } => {
                        let start_idx = dns_rules_vec.len();
                        collect_custom_dns_section_rules(
                            sec,
                            "dns-remote",
                            store.settings.dns_rewrite_ttl,
                            cond_map,
                            &store.settings.rulesets_dir,
                            &store.settings.github_mirror,
                            rule_sets,
                            seen_rule_sets,
                            ipv6_active,
                            *section_matched_any,
                            expand_v4_mapped,
                            &mut dns_rules_vec,
                        );
                        let excl_modes: Vec<String> = sec
                            .mode_overrides
                            .iter()
                            .filter(|ov| !matches!(ov.behavior.as_str(), "inherit" | "direct"))
                            .filter_map(|ov| crate::store::normalize_profile_slug(&ov.mode))
                            .collect();
                        if !sec.clash_modes.is_empty() || !excl_modes.is_empty() {
                            scope_dns_rules_with_modes(
                                &mut dns_rules_vec,
                                start_idx,
                                &sec.clash_modes,
                                &excl_modes,
                            );
                        }
                    }
                    SectionDnsPlan::OverrideBypassRealIp {
                        sec,
                        section_matched_any,
                    } => {
                        let direct_modes: Vec<String> = sec
                            .mode_overrides
                            .iter()
                            .filter(|ov| ov.behavior.trim().eq_ignore_ascii_case("direct"))
                            .filter_map(|ov| crate::store::normalize_profile_slug(&ov.mode))
                            .collect();
                        if !direct_modes.is_empty() {
                            let start_idx = dns_rules_vec.len();
                            collect_custom_dns_section_rules(
                                sec,
                                "dns-remote",
                                store.settings.dns_rewrite_ttl,
                                cond_map,
                                &store.settings.rulesets_dir,
                                &store.settings.github_mirror,
                                rule_sets,
                                seen_rule_sets,
                                ipv6_active,
                                *section_matched_any,
                                expand_v4_mapped,
                                &mut dns_rules_vec,
                            );
                            scope_dns_rules_with_modes(
                                &mut dns_rules_vec,
                                start_idx,
                                &direct_modes,
                                &[],
                            );
                        }
                    }
                    SectionDnsPlan::RoutedDns {
                        sec,
                        target_outbound_tag,
                        section_matched_any,
                    } => {
                        let detour = if is_section_bypass_or_direct(sec)
                            || target_outbound_tag == "direct"
                            || target_outbound_tag == "block"
                        {
                            Some("direct")
                        } else {
                            Some(target_outbound_tag.as_str())
                        };
                        let mut entries = build_section_routed_dns_entries(
                            sec,
                            &store.settings,
                            detour,
                            ipv6_active,
                        );
                        if entries.is_empty() {
                            continue;
                        }
                        let base_tag = format!("dns-routed-{}", sec.id);
                        let target_server_tag = if entries.len() == 1 {
                            let mut entry = entries.remove(0);
                            entry.set_val("tag", json!(base_tag));
                            dns_servers_vec.push(entry);
                            base_tag
                        } else {
                            let mut server_tags = Vec::with_capacity(entries.len());
                            for (i, mut entry) in entries.into_iter().enumerate() {
                                let tag_name = format!("{base_tag}-{}", i + 1);
                                entry.set_val("tag", json!(tag_name));
                                dns_servers_vec.push(entry);
                                server_tags.push(tag_name);
                            }
                            let routed_mode = resolve_dns_group_mode_str(
                                &sec.dns_upstream_mode,
                                &store.settings.dns_upstream_mode,
                            );
                            dns_servers_vec.push(json!({
                                "type": "group",
                                "tag": base_tag,
                                "mode": routed_mode,
                                "error_ttl": "30s",
                                "timeout": "8s",
                                "servers": server_tags
                            }));
                            base_tag
                        };
                        let start_idx = dns_rules_vec.len();
                        collect_custom_dns_section_rules(
                            sec,
                            &target_server_tag,
                            store.settings.dns_rewrite_ttl,
                            cond_map,
                            &store.settings.rulesets_dir,
                            &store.settings.github_mirror,
                            rule_sets,
                            seen_rule_sets,
                            ipv6_active,
                            *section_matched_any,
                            expand_v4_mapped,
                            &mut dns_rules_vec,
                        );
                        let excl_modes: Vec<String> = sec
                            .mode_overrides
                            .iter()
                            .filter(|ov| matches!(ov.behavior.as_str(), "disable" | "block"))
                            .filter_map(|ov| crate::store::normalize_profile_slug(&ov.mode))
                            .collect();
                        if !sec.clash_modes.is_empty() || !excl_modes.is_empty() {
                            scope_dns_rules_with_modes(
                                &mut dns_rules_vec,
                                start_idx,
                                &sec.clash_modes,
                                &excl_modes,
                            );
                        }
                    }
                }
            }
        }
        let mut local_dns_inbounds = lan_accessible_inbounds.to_vec();
        if has_source_dns && !local_dns_inbounds.iter().any(|s| s == "source-dns-in") {
            local_dns_inbounds.push("source-dns-in".to_string());
        }
        if has_excluded_dns_bypass(store)
            && !local_dns_inbounds.iter().any(|s| s == "excluded-dns-in")
        {
            local_dns_inbounds.push("excluded-dns-in".to_string());
        }
        let managed_dnsmasq = !store.settings.dont_touch_dhcp
            && crate::platform::has_managed_dnsmasq(store.settings.dont_touch_dhcp);
        let mut local_domain_suffixes = if store.settings.dns_mdns_enabled {
            vec![
                "lan".to_string(),
                "internal".to_string(),
                "home.arpa".to_string(),
                "localdomain".to_string(),
            ]
        } else {
            vec![
                "lan".to_string(),
                "local".to_string(),
                "internal".to_string(),
                "home.arpa".to_string(),
                "localdomain".to_string(),
            ]
        };
        let servers_isolated =
            !all_server_inbounds.is_empty() && lan_accessible_inbounds.is_empty();
        if store.settings.dns_mdns_enabled && !servers_isolated {
            dns_rules_vec.insert(
                0,
                json!({
                    "action": "route",
                    "domain_suffix": [".local"],
                    "server": "dns-mdns"
                }),
            );
        }
        if !servers_isolated && managed_dnsmasq {
            for dom in &dhcp_ctx.local_domain_suffixes {
                if !local_domain_suffixes
                    .iter()
                    .any(|d| d.eq_ignore_ascii_case(dom))
                {
                    local_domain_suffixes.push(dom.clone());
                }
            }
            #[cfg(feature = "adguard-hosts")]
            let inline_static_hosts =
                crate::adguard_hosts::collect_inline_rules(store).static_hosts;
            #[cfg(not(feature = "adguard-hosts"))]
            let inline_static_hosts = collect_inline_static_hosts_map(store);
            for dom in inline_static_hosts.keys() {
                let clean = dom.trim().trim_start_matches('.').to_ascii_lowercase();
                if !clean.is_empty()
                    && !local_domain_suffixes
                        .iter()
                        .any(|d| d.eq_ignore_ascii_case(&clean))
                {
                    local_domain_suffixes.push(clean);
                }
            }
            if !dns_servers_vec
                .iter()
                .any(|s| s.get("tag").and_then(Value::as_str) == Some("dnsmasq-server"))
            {
                dns_servers_vec.push(json!({
                    "type": "udp",
                    "tag": "dnsmasq-server",
                    "server": "127.0.0.1",
                    "server_port": 53
                }));
            }
            let non_dns_in_local_rule = json!({
                "type": "logical",
                "mode": "and",
                "rules": [
                    {
                        "inbound": ["dns-in"],
                        "invert": true
                    },
                    {
                        "domain_suffix": local_domain_suffixes
                    }
                ],
                "action": "route",
                "server": "dnsmasq-server"
            });
            if !local_dns_inbounds.is_empty() {
                dns_rules_vec.insert(
                    0,
                    json!({
                        "action": "route",
                        "inbound": local_dns_inbounds,
                        "domain_suffix": non_dns_in_local_rule["rules"][1]["domain_suffix"].clone(),
                        "server": "dnsmasq-server"
                    }),
                );
                dns_rules_vec.insert(1, non_dns_in_local_rule);
            } else {
                dns_rules_vec.insert(0, non_dns_in_local_rule);
            }
        } else if !servers_isolated && store.settings.fakeip_enabled {
            // Without managed dnsmasq (e.g. dont_touch_dhcp=true with AdGuard Home on :53, or Entware),
            // never loop queries back to 127.0.0.1:53; resolve local suffixes via built-in `local`
            // while leaving static_hosts to `dns-custom-hosts`.
            if !dns_servers_vec
                .iter()
                .any(|s| s.get("tag").and_then(Value::as_str) == Some("dns-local"))
            {
                dns_servers_vec.push(json!({
                    "type": "local",
                    "tag": "dns-local"
                }));
            }
            let insert_idx = dns_rules_vec
                .iter()
                .position(|r| r.get("server").and_then(Value::as_str) == Some("dns-custom-hosts"))
                .map_or(0, |idx| idx + 1);
            dns_rules_vec.insert(
                insert_idx,
                json!({
                    "action": "route",
                    "domain_suffix": local_domain_suffixes,
                    "server": "dns-local"
                }),
            );
        }
        if !ts_dns_metas.is_empty() {
            let mut has_ts_net_rule = false;
            for meta in ts_dns_metas {
                if !meta.accept_dns {
                    continue;
                }
                let safe_ep = safe_tailscale_id(&meta.ep_tag);
                let dns_tag = format!("dns-{safe_ep}");
                if !dns_servers_vec
                    .iter()
                    .any(|s| s.get("tag").and_then(Value::as_str) == Some(dns_tag.as_str()))
                {
                    dns_servers_vec.push(json!({
                        "type": "tailscale",
                        "tag": dns_tag,
                        "endpoint": meta.ep_tag,
                        "accept_default_resolvers": meta.accept_default_resolvers,
                    }));
                }
                if meta.is_server && !meta.advertise_exit_node {
                    dns_rules_vec.push(json!({
                        "inbound": [meta.ep_tag],
                        "server": dns_tag,
                    }));
                }
                if !has_ts_net_rule {
                    has_ts_net_rule = true;
                    dns_rules_vec.push(json!({
                        "domain_suffix": ["ts.net"],
                        "server": dns_tag,
                    }));
                }
                if is_tachyon_core {
                    dns_rules_vec.push(json!({
                        "preferred_by": meta.ep_tag,
                        "server": dns_tag,
                    }));
                }
            }
        }
        if is_tachyon_core {
            emit_tunnel_vpn_dns_servers_and_rules(
                store,
                endpoints,
                outbounds,
                source_tag_map,
                section_outbound_tags,
                ipv6_active,
                &mut dns_servers_vec,
                &mut dns_rules_vec,
                vpn_resolve_rules,
            );
        }
        if store.settings.dns_response_guard
            && !store.settings.dns_response_spoof_answers.is_empty()
            && has_encrypted_primary
            && !dns_rules_vec
                .iter()
                .any(|r| r.get("match_response") == Some(&json!(true)))
        {
            let guard_server = if store.settings.dns_dhcp_fallback {
                "dns-dhcp"
            } else {
                "dns-bootstrap"
            };
            dns_rules_vec.push(json!({
                "action": "evaluate",
                "server": guard_server
            }));
            dns_rules_vec.push(json!({
                "match_response": true,
                "response_answer": store.settings.dns_response_spoof_answers,
                "action": "route",
                "server": "dns-remote"
            }));
            if !store.settings.dns_response_spoof_rcodes.is_empty() {
                dns_rules_vec.push(json!({
                    "match_response": true,
                    "response_rcode": store.settings.dns_response_spoof_rcodes,
                    "action": "route",
                    "server": "dns-remote"
                }));
            }
            dns_rules_vec.push(json!({
                "match_response": true,
                "action": "respond"
            }));
        }
        if has_excluded_dns_bypass(store) {
            dns_rules_vec.push(json!({
                "action": "route",
                "inbound": ["excluded-dns-in"],
                "server": "dns-remote"
            }));
        }
        if store.settings.fakeip_enabled {
            #[cfg_attr(not(feature = "server-inbounds"), allow(unused_mut))]
            let mut server_dns_inbounds: Vec<String> = Vec::new();
            #[cfg(feature = "server-inbounds")]
            for srv in store.servers.iter().filter(|s| s.enabled) {
                if srv.protocol == "tailscale" || srv.is_native_tailscale() {
                    continue;
                }
                for inb_tag in server_effective_inbound_tags(srv) {
                    if emitted_server_tags.contains(&inb_tag)
                        && !server_dns_inbounds.contains(&inb_tag)
                    {
                        server_dns_inbounds.push(inb_tag);
                    }
                }
            }
            if !server_dns_inbounds.is_empty() {
                dns_rules_vec.push(json!({
                    "action": "route",
                    "inbound": server_dns_inbounds,
                    "server": "dns-remote"
                }));
            }
            if crate::net_stack::selective_tproxy_active(store) {
                let expand_v4_mapped = has_source_dns && ipv6_active;
                for sec in store.sections.iter().filter(|s| s.enabled) {
                    if sec.disable_fakeip
                        || sec.routed_dns_enabled
                        || is_section_bypass_or_direct(sec)
                        || matches!(
                            sec.action.trim().to_ascii_lowercase().as_str(),
                            "hosts" | "dns"
                        )
                        || matches!(
                            sec.connection_type.trim().to_ascii_lowercase().as_str(),
                            "hosts" | "dns"
                        )
                    {
                        continue;
                    }
                    collect_custom_dns_section_rules(
                        sec,
                        "dns-fakeip",
                        store.settings.dns_rewrite_ttl,
                        cond_map,
                        &store.settings.rulesets_dir,
                        &store.settings.github_mirror,
                        rule_sets,
                        seen_rule_sets,
                        ipv6_active,
                        true,
                        expand_v4_mapped,
                        &mut dns_rules_vec,
                    );
                }
                dns_rules_vec.push(json!({
                    "domain": [crate::diagnostics::FAKEIP_PROBE_DOMAIN],
                    "query_type": if ipv6_active {
                        json!(["A", "AAAA"])
                    } else {
                        json!(["A"])
                    },
                    "server": "dns-fakeip",
                    "rewrite_ttl": store.settings.dns_rewrite_ttl
                }));
            } else {
                dns_rules_vec.push(json!({
                    "action": "route",
                    "query_type": if ipv6_active {
                        json!(["A", "AAAA"])
                    } else {
                        json!(["A"])
                    },
                    "server": "dns-fakeip",
                    "rewrite_ttl": store.settings.dns_rewrite_ttl
                }));
            }
        }

        if !isolated_server_inbounds.is_empty() {
            dns_rules_vec.insert(
                0,
                json!({
                    "action": "route",
                    "inbound": isolated_server_inbounds,
                    "server": "dns-remote"
                }),
            );
        }

        let has_bootstrap_dns = dns_servers_vec
            .iter()
            .any(|s| s.get("tag").and_then(Value::as_str) == Some("dns-bootstrap"));
        if has_bootstrap_dns {
            apply_bootstrap_domain_resolver_to_transports(outbounds, endpoints);
        }

        let eff_dns_strategy = crate::store::effective_dns_strategy(&store.settings, ipv6_state);
        let mut dns_map = Map::new();
        dns_map.insert("servers".into(), Value::Array(dns_servers_vec));
        dns_map.insert("rules".into(), Value::Array(dns_rules_vec));
        dns_map.set_str("final", "dns-remote");
        dns_map.set_val("strategy", json!(eff_dns_strategy));
        dns_map.insert(
            "reverse_mapping".into(),
            json!(store.settings.dns_reverse_mapping),
        );
        if store.settings.dns_fastest_ip {
            let tms = store.settings.dns_fastest_ip_timeout_ms.clamp(50, 5000);
            dns_map.insert(
                "fastest_ip".into(),
                json!({
                    "enabled": true,
                    "timeout": format!("{tms}ms"),
                    "port": 443
                }),
            );
        }
        if store.settings.dns_optimistic {
            let tm = store.settings.dns_optimistic_timeout.trim();
            if tm.is_empty() {
                dns_map.set_bool("optimistic", true);
            } else {
                dns_map.insert(
                    "optimistic".into(),
                    json!({ "enabled": true, "timeout": tm }),
                );
            }
        }
        if store.settings.dns_serve_stale {
            let tm = store.settings.dns_serve_stale_timeout.trim();
            if tm.is_empty() {
                dns_map.set_bool("serve_stale", true);
            } else {
                dns_map.insert(
                    "serve_stale".into(),
                    json!({ "enabled": true, "timeout": tm }),
                );
            }
        }
        // `dns_local_cache` toggles dnsmasq caching; keep tachyon-core's internal DNS cache
        // active so balancer health checks do not send uncached UDP bursts to `dns-bootstrap`.
        Value::Object(dns_map)
    }

    let mut vpn_resolve_rules: Vec<Value> = Vec::new();
    let dns_block = build_core_dns_block(
        store,
        adguard_rt_dir_override,
        &all_server_inbounds,
        &cond_map,
        &dhcp_ctx,
        &emitted_server_tags,
        &mut endpoints,
        has_source_dns,
        ipv6_active,
        ipv6_state,
        is_tachyon_core,
        &isolated_server_inbounds,
        &lan_accessible_inbounds,
        &mut outbounds,
        per_sec_aaaa_dns_rules,
        &mut rule_sets,
        &safe_search_ips,
        &section_dns_plans,
        &section_outbound_tags,
        &mut seen_rule_sets,
        &source_tag_map,
        &ts_dns_metas,
        &mut vpn_resolve_rules,
    );
    if !vpn_resolve_rules.is_empty() {
        let idx = vpn_resolve_insert_idx.min(rules.len());
        rules.splice(idx..idx, vpn_resolve_rules);
    }

    let clash_api_obj = build_clash_api_object(store, ipv6_active);

    let safe_cache_path = crate::store::sanitize_cache_path(&store.settings.cache_path);
    let has_remote_rule_set = rule_sets.iter().any(|rs| {
        rs.get("type").and_then(Value::as_str) == Some("remote")
            || rs
                .get("http_client")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty())
    });
    let uses_neighbor_matcher = rule_list_uses_neighbor_matchers(&rules)
        || dns_block
            .get("rules")
            .and_then(Value::as_array)
            .is_some_and(|dr| rule_list_uses_neighbor_matchers(dr));

    let default_mark: u32 = if store.settings.proxy_mode == "tun" {
        8226
    } else {
        1073741824
    };
    let out_iface = store.settings.output_network_interface.trim();
    let bind_default_iface = !store.settings.mwan3_compat
        && store.settings.enable_output_network_interface
        && !out_iface.is_empty();
    let eff_update_interval = rulesets::effective_ruleset_update_interval(
        store.settings.list_update_enabled,
        &store.settings.update_interval,
    );
    for rs in &mut rule_sets {
        if let Some(obj) = rs.as_object_mut()
            && obj.get("type").and_then(Value::as_str) == Some("remote")
        {
            match eff_update_interval.as_deref() {
                None => {
                    obj.remove("update_interval");
                }
                Some(interval)
                    if obj.get("update_interval").and_then(Value::as_str) == Some("6h") =>
                {
                    obj.insert("update_interval".into(), json!(interval));
                }
                _ => {}
            }
        }
    }
    let mut route_obj = json!({
        "rules": rules,
        "rule_set": rule_sets,
        "final": "direct",
        "auto_detect_interface": !bind_default_iface && !store.settings.mwan3_compat,
        "default_mark": default_mark,
        "default_domain_resolver": "dns-remote"
    });
    if is_tachyon_core && store.settings.tun_endpoint_independent_nat {
        route_obj.set_bool("fullcone", true);
    }
    if uses_neighbor_matcher {
        route_obj.set_bool("find_neighbor", true);
        route_obj.set_val("dhcp_lease_files", json!(["/tmp/dhcp.leases"]));
    }
    if bind_default_iface {
        route_obj.set_val("default_interface", json!(out_iface));
    }
    if has_remote_rule_set {
        route_obj.set_val(
            "default_http_client",
            json!(DIRECT_DOWNLOAD_HTTP_CLIENT_TAG),
        );
    }

    let mut root_cfg = json!({
        "log": {
            "level": crate::store::normalize_core_log_level(&store.settings.log_level),
            "timestamp": true
        },
        "dns": dns_block,
        "endpoints": endpoints,
        "inbounds": inbounds,
        "outbounds": outbounds,
        "route": route_obj,
        "experimental": {
            "cache_file": {
                "enabled": true,
                "path": safe_cache_path,
                "store_fakeip": store.settings.fakeip_enabled,
                "store_rdrc": store.settings.store_rdrc
            },
            "clash_api": Value::Object(clash_api_obj)
        }
    });
    if has_remote_rule_set {
        let http_detour = lists_proxy_outbound.as_deref().unwrap_or("direct");
        root_cfg["http_clients"] = json!([{
            "tag": DIRECT_DOWNLOAD_HTTP_CLIENT_TAG,
            "detour": http_detour
        }]);
    }
    prune_unreachable_outbounds_and_endpoints(&mut root_cfg, &server_endpoint_tags);
    crate::keenetic_policy::validate_listeners(&store.settings, &root_cfg, ipv6_active)?;
    Ok(root_cfg)
}

fn enqueue_outbound_ref(
    raw: &str,
    queue: &mut std::collections::VecDeque<String>,
    visited: &mut HashSet<String>,
) {
    let tag = raw.trim();
    if !tag.is_empty() && visited.insert(tag.to_string()) {
        queue.push_back(tag.to_string());
    }
}

fn collect_outbound_refs_from_value(
    val: &Value,
    keys: &[&str],
    recurse_keys: &[&str],
    queue: &mut std::collections::VecDeque<String>,
    visited: &mut HashSet<String>,
) {
    match val {
        Value::Object(map) => {
            for k in keys {
                match map.get(*k) {
                    Some(Value::String(s)) => enqueue_outbound_ref(s, queue, visited),
                    Some(Value::Array(arr)) => {
                        for item in arr {
                            match item {
                                Value::String(s) => enqueue_outbound_ref(s, queue, visited),
                                Value::Array(inner) => {
                                    for sub in inner {
                                        if let Some(s) = sub.as_str() {
                                            enqueue_outbound_ref(s, queue, visited);
                                        }
                                    }
                                }
                                Value::Object(_) => {
                                    collect_outbound_refs_from_value(
                                        item,
                                        keys,
                                        recurse_keys,
                                        queue,
                                        visited,
                                    );
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            for rk in recurse_keys {
                if let Some(child) = map.get(*rk) {
                    collect_outbound_refs_from_value(child, keys, recurse_keys, queue, visited);
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_outbound_refs_from_value(item, keys, recurse_keys, queue, visited);
            }
        }
        _ => {}
    }
}

fn prune_unreachable_outbounds_and_endpoints(
    root_cfg: &mut Value,
    server_endpoint_tags: &HashSet<String>,
) {
    let mut visited: HashSet<String> = HashSet::new();
    let mut queue: std::collections::VecDeque<String> = std::collections::VecDeque::new();

    for builtin in [
        "direct",
        "direct-out",
        "block",
        "block-out",
        "dns",
        "dns-out",
    ] {
        enqueue_outbound_ref(builtin, &mut queue, &mut visited);
    }
    for ep_tag in server_endpoint_tags {
        enqueue_outbound_ref(ep_tag, &mut queue, &mut visited);
    }

    const RULE_REF_KEYS: &[&str] = &[
        "outbound",
        "detour",
        "default",
        "download_detour",
        "http_client",
        "preferred_by",
    ];
    const NODE_REF_KEYS: &[&str] = &[
        "outbounds",
        "default",
        "fallback",
        "primary",
        "backups",
        "tiers",
        "detour",
        "dialer_detour",
        "proxy",
        "outbound",
        "endpoint",
    ];

    if let Some(route) = root_cfg.get("route") {
        if let Some(fin) = route.get("final").and_then(Value::as_str) {
            enqueue_outbound_ref(fin, &mut queue, &mut visited);
        }
        if let Some(hc) = route.get("default_http_client").and_then(Value::as_str) {
            enqueue_outbound_ref(hc, &mut queue, &mut visited);
        }
        if let Some(rules) = route.get("rules") {
            collect_outbound_refs_from_value(
                rules,
                RULE_REF_KEYS,
                &["rules"],
                &mut queue,
                &mut visited,
            );
        }
        if let Some(rsets) = route.get("rule_set") {
            collect_outbound_refs_from_value(
                rsets,
                &["download_detour", "http_client"],
                &[],
                &mut queue,
                &mut visited,
            );
        }
    }
    if let Some(dns) = root_cfg.get("dns") {
        if let Some(fin) = dns.get("final").and_then(Value::as_str) {
            enqueue_outbound_ref(fin, &mut queue, &mut visited);
        }
        if let Some(servers) = dns.get("servers") {
            collect_outbound_refs_from_value(
                servers,
                &["detour", "endpoint", "outbound"],
                &[],
                &mut queue,
                &mut visited,
            );
        }
        if let Some(rules) = dns.get("rules") {
            collect_outbound_refs_from_value(
                rules,
                RULE_REF_KEYS,
                &["rules"],
                &mut queue,
                &mut visited,
            );
        }
    }
    if let Some(inbounds) = root_cfg.get("inbounds") {
        collect_outbound_refs_from_value(
            inbounds,
            &["detour", "outbound"],
            &[],
            &mut queue,
            &mut visited,
        );
    }
    if let Some(http_clients) = root_cfg.get("http_clients") {
        collect_outbound_refs_from_value(http_clients, &["detour"], &[], &mut queue, &mut visited);
    }
    if let Some(ntp_detour) = root_cfg
        .get("ntp")
        .and_then(|n| n.get("detour"))
        .and_then(Value::as_str)
    {
        enqueue_outbound_ref(ntp_detour, &mut queue, &mut visited);
    }

    let mut ob_index: HashMap<String, Vec<usize>> = HashMap::new();
    let mut ep_index: HashMap<String, Vec<usize>> = HashMap::new();
    if let Some(obs) = root_cfg.get("outbounds").and_then(Value::as_array) {
        for (i, ob) in obs.iter().enumerate() {
            if let Some(tag) = ob.get("tag").and_then(Value::as_str) {
                ob_index.entry(tag.trim().to_string()).or_default().push(i);
            }
        }
    }
    if let Some(eps) = root_cfg.get("endpoints").and_then(Value::as_array) {
        for (i, ep) in eps.iter().enumerate() {
            if let Some(tag) = ep.get("tag").and_then(Value::as_str) {
                ep_index.entry(tag.trim().to_string()).or_default().push(i);
            }
        }
    }

    while let Some(tag) = queue.pop_front() {
        if let Some(idxs) = ob_index.get(&tag)
            && let Some(obs) = root_cfg.get("outbounds").and_then(Value::as_array)
        {
            for &idx in idxs {
                collect_outbound_refs_from_value(
                    &obs[idx],
                    NODE_REF_KEYS,
                    &["balancer"],
                    &mut queue,
                    &mut visited,
                );
            }
        }
        if let Some(idxs) = ep_index.get(&tag)
            && let Some(eps) = root_cfg.get("endpoints").and_then(Value::as_array)
        {
            for &idx in idxs {
                collect_outbound_refs_from_value(
                    &eps[idx],
                    NODE_REF_KEYS,
                    &["balancer"],
                    &mut queue,
                    &mut visited,
                );
            }
        }
    }

    if let Some(obs) = root_cfg.get_mut("outbounds").and_then(Value::as_array_mut) {
        obs.retain(|ob| {
            ob.get("tag")
                .and_then(Value::as_str)
                .map(str::trim)
                .is_some_and(|tag| visited.contains(tag))
        });
    }
    if let Some(eps) = root_cfg.get_mut("endpoints").and_then(Value::as_array_mut) {
        eps.retain(|ep| {
            ep.get("tag")
                .and_then(Value::as_str)
                .map(str::trim)
                .is_some_and(|tag| visited.contains(tag))
        });
    }
}

struct CustomDnsEmitCtx<'a> {
    store: &'a RouterStoreData,
    cond_map: &'a HashMap<&'a str, &'a TrafficCondition>,
    section_outbound_tags: &'a HashMap<String, String>,
    rule_sets: &'a mut Vec<Value>,
    seen_rule_sets: &'a mut HashMap<String, bool>,
    dns_servers_vec: &'a mut Vec<Value>,
    dns_rules_vec: &'a mut Vec<Value>,
    ipv6_active: bool,
    bind_default_iface_pre: bool,
    out_iface_pre: &'a str,
    wan_dns: &'a [String],
    eff_dns_strategy: &'a str,
    expand_v4_mapped: bool,
}

#[inline(never)]
fn emit_custom_dns_plan(
    ctx: &mut CustomDnsEmitCtx<'_>,
    sec: &RoutingSection,
    require_explicit: bool,
) {
    let (servers, wan_set, has_explicit) = resolve_section_dns_servers_ex(
        sec,
        ctx.wan_dns,
        ctx.ipv6_active,
        ctx.eff_dns_strategy,
        !ctx.store.settings.dns_dhcp_fallback,
    );
    if has_explicit != require_explicit {
        return;
    }
    let mut target_is_wan_or_plain = false;
    let target_server_tag = if servers.is_empty() {
        if sec.dns_use_wan && ctx.store.settings.dns_dhcp_fallback {
            target_is_wan_or_plain = true;
            let base_tag = format!("dns-sec-{}", sec.id);
            let mut dhcp_entry = json!({
                "type": "dhcp",
                "tag": base_tag
            });
            if ctx.bind_default_iface_pre {
                dhcp_entry.set_val("interface", json!(ctx.out_iface_pre));
            }
            ctx.dns_servers_vec.push(dhcp_entry);
            base_tag
        } else if ctx.store.settings.fakeip_enabled
            && (sec.disable_fakeip || sec.action == "dns" || sec.connection_type == "dns")
        {
            "dns-remote".to_string()
        } else {
            return;
        }
    } else {
        let configured_type = if !sec.dns_type.trim().is_empty() {
            sec.dns_type.trim()
        } else if !sec.routed_dns_type.trim().is_empty() {
            sec.routed_dns_type.trim()
        } else {
            "udp"
        };
        let detour = if sec.dns_detour_enabled {
            let target = sec.dns_detour_section.trim();
            ctx.section_outbound_tags
                .get(target)
                .map(String::as_str)
                .filter(|d| !d.is_empty() && *d != "direct")
        } else {
            None
        };
        let base_tag = format!("dns-sec-{}", sec.id);
        if servers.len() == 1 {
            let srv_val = &servers[0];
            let eff_type = if wan_set.contains(srv_val) || (sec.dns_use_wan && !has_explicit) {
                "udp"
            } else {
                infer_dns_entry_type(srv_val, configured_type)
            };
            if matches!(eff_type, "udp" | "tcp")
                && detour.is_none()
                && !extract_host_only(srv_val).contains(':')
            {
                target_is_wan_or_plain = true;
            }
            ctx.dns_servers_vec
                .push(build_dns_server_entry(&base_tag, eff_type, srv_val, detour));
            base_tag
        } else {
            let mut server_tags = Vec::with_capacity(servers.len());
            for (i, srv_val) in servers.iter().enumerate() {
                let tag_name = format!("{base_tag}-{}", i + 1);
                let eff_type = if wan_set.contains(srv_val) || (sec.dns_use_wan && !has_explicit) {
                    "udp"
                } else {
                    infer_dns_entry_type(srv_val, configured_type)
                };
                if matches!(eff_type, "udp" | "tcp")
                    && detour.is_none()
                    && !extract_host_only(srv_val).contains(':')
                {
                    target_is_wan_or_plain = true;
                }
                ctx.dns_servers_vec
                    .push(build_dns_server_entry(&tag_name, eff_type, srv_val, detour));
                server_tags.push(tag_name);
            }
            let sec_mode = resolve_dns_group_mode_str(
                &sec.dns_upstream_mode,
                &ctx.store.settings.dns_upstream_mode,
            );
            ctx.dns_servers_vec.push(json!({
                "type": "group",
                "tag": base_tag,
                "mode": sec_mode,
                "error_ttl": "30s",
                "timeout": "8s",
                "servers": server_tags
            }));
            base_tag
        }
    };
    let before_len = ctx.dns_rules_vec.len();
    collect_custom_dns_section_rules(
        sec,
        &target_server_tag,
        ctx.store.settings.dns_rewrite_ttl,
        ctx.cond_map,
        &ctx.store.settings.rulesets_dir,
        &ctx.store.settings.github_mirror,
        ctx.rule_sets,
        ctx.seen_rule_sets,
        ctx.ipv6_active,
        false,
        ctx.expand_v4_mapped,
        ctx.dns_rules_vec,
    );
    if ctx.store.settings.dns_response_guard
        && target_is_wan_or_plain
        && target_server_tag != "dns-remote"
    {
        wrap_dns_rules_with_match_response(ctx.dns_rules_vec, before_len, &ctx.store.settings);
    }
}

fn resolve_dns_group_mode_str(raw: &str, fallback: &str) -> &'static str {
    let picked = if raw.trim().is_empty() { fallback } else { raw };
    match picked.trim().to_ascii_lowercase().as_str() {
        "parallel" => "parallel",
        "fastest" => "fastest",
        _ => "stable",
    }
}

fn resolve_dns_group_mode(store: &RouterStoreData) -> &'static str {
    resolve_dns_group_mode_str(&store.settings.dns_upstream_mode, "sequential")
}

fn is_valid_lists_download_outbound(tag: &str) -> bool {
    !tag.is_empty() && tag != "direct" && tag != "block"
}

fn resolve_lists_download_outbound_tag<'a>(
    store: &RouterStoreData,
    section_outbound_tags: &'a HashMap<String, String>,
    section_order_ids: &[(String, String)],
) -> Option<&'a str> {
    if !store.settings.download_lists_via_proxy {
        return None;
    }
    let target = store.settings.download_lists_via_proxy_section.trim();
    if !target.is_empty() {
        if let Some(tag) = section_outbound_tags
            .get(target)
            .map(String::as_str)
            .filter(|t| is_valid_lists_download_outbound(t))
        {
            return Some(tag);
        }
        if let Some(sec) = store.sections.iter().find(|s| {
            s.enabled
                && (s.id.trim().eq_ignore_ascii_case(target)
                    || s.label.trim().eq_ignore_ascii_case(target))
        }) && let Some(tag) = section_outbound_tags
            .get(&sec.id)
            .map(String::as_str)
            .filter(|t| is_valid_lists_download_outbound(t))
        {
            return Some(tag);
        }
    }
    if let Some(preferred) = section_order_ids
        .iter()
        .filter(|(_, ctype)| {
            let c = ctype.trim().to_ascii_lowercase();
            !matches!(
                c.as_str(),
                "direct" | "bypass" | "hosts" | "block" | "reject" | "dns" | "desync"
            )
        })
        .find_map(|(id, _)| {
            section_outbound_tags
                .get(id)
                .map(String::as_str)
                .filter(|t| is_valid_lists_download_outbound(t))
        })
    {
        return Some(preferred);
    }
    section_order_ids.iter().find_map(|(id, _)| {
        section_outbound_tags
            .get(id)
            .map(String::as_str)
            .filter(|t| is_valid_lists_download_outbound(t))
    })
}

fn apply_bootstrap_domain_resolver_to_transports(outbounds: &mut [Value], endpoints: &mut [Value]) {
    let assign_if_needed = |obj: &mut Map<String, Value>| {
        if obj
            .get("domain_resolver")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
        {
            return;
        }
        if obj.get("detour").and_then(Value::as_str).is_some_and(|d| {
            let t = d.trim();
            !t.is_empty() && t != "direct"
        }) {
            return;
        }
        obj.set_str("domain_resolver", "dns-bootstrap");
    };

    for item in outbounds {
        let Some(obj) = item.as_object_mut() else {
            continue;
        };
        let otype = obj.get("type").and_then(Value::as_str).unwrap_or("");
        if matches!(
            otype,
            "" | "direct"
                | "desync"
                | "selector"
                | "urltest"
                | "chain"
                | "block"
                | "bridge"
                | "dns"
        ) {
            continue;
        }
        assign_if_needed(obj);
    }

    for item in endpoints {
        let Some(obj) = item.as_object_mut() else {
            continue;
        };
        assign_if_needed(obj);
    }
}

fn build_clash_api_object(store: &RouterStoreData, ipv6_active: bool) -> Map<String, Value> {
    let clash_port = extract_host_port(&store.settings.clash_api_addr, 9090);
    let clash_controller = if store.settings.enable_yacd || store.settings.enable_yacd_wan_access {
        if ipv6_active {
            format!("[::]:{clash_port}")
        } else {
            format!("0.0.0.0:{clash_port}")
        }
    } else if store.settings.clash_api_addr.starts_with("127.0.0.1:") {
        store.settings.clash_api_addr.clone()
    } else {
        format!("127.0.0.1:{clash_port}")
    };
    let clash_secret = if !store.settings.yacd_secret_key.trim().is_empty() {
        store.settings.yacd_secret_key.trim().to_string()
    } else {
        store.settings.clash_api_secret.clone()
    };
    let mut clash_api_obj = Map::new();
    clash_api_obj.set_val("external_controller", json!(clash_controller));
    clash_api_obj.set_val("secret", json!(clash_secret));
    if store.settings.enable_yacd {
        clash_api_obj.set_str("external_ui", "ui");
    }
    let active_profile =
        crate::store::normalize_profile_slug(&store.settings.active_routing_profile);
    let default_mode = active_profile
        .as_deref()
        .filter(|p| *p != "rule")
        .unwrap_or_else(|| store.settings.clash_mode.trim());
    let default_mode = if default_mode.is_empty() {
        "rule"
    } else {
        default_mode
    };
    clash_api_obj.set_val("default_mode", json!(default_mode));
    clash_api_obj
}

/// Build an emergency direct+DNS-only `tachyon-core` config when user config fails check/start.
#[cfg(test)]
pub fn compile_safe_minimal_core_config(store: &RouterStoreData) -> Value {
    compile_safe_minimal_core_config_with_wan6(store, false)
}

/// Build an emergency direct+DNS-only `tachyon-core` config aware of runtime `wan6_available`.
pub fn compile_safe_minimal_core_config_with_wan6(
    store: &RouterStoreData,
    wan6_available: bool,
) -> Value {
    let ipv6_state = crate::store::resolve_effective_ipv6_state(&store.settings, wan6_available);
    let ipv6_active = ipv6_state.is_active();
    let primary_inbound = match store.settings.proxy_mode.as_str() {
        "tun" => {
            let iface = store.settings.tun_interface.trim();
            json!({
                "type": "tun",
                "tag": "tun-in",
                "interface_name": if iface.is_empty() { "tun0" } else { iface },
                "address": ["172.19.0.1/30"],
                "mtu": 1400,
                "auto_route": true,
                "strict_route": true,
                "stack": "system"
            })
        }
        "socks" => json!({
            "type": "mixed",
            "tag": "mixed-in",
            "listen": "0.0.0.0",
            "listen_port": 1080
        }),
        "ebpf" => json!({
            "type": "ebpf",
            "tag": "ebpf-in",
            "listen": if ipv6_active { "::" } else { "0.0.0.0" },
            "listen_port": 1602,
            "tcp_fast_open": true,
            "udp_fragment": true,
            "interfaces": crate::net_stack::effective_ebpf_interfaces(store),
            "mode": "selective",
            "tproxy_mark": 0x2000_0000u32,
            "bypass_mark": 0x4000_0000u32,
            "route_table": 100u32,
            "auto_route": false,
            "fallback_tproxy": true
        }),
        _ => json!({
            "type": "tproxy",
            "tag": "tproxy-in",
            "listen": if ipv6_active { "::" } else { "0.0.0.0" },
            "listen_port": 1602,
            "tcp_fast_open": true,
            "udp_fragment": true
        }),
    };
    let (dns_in_listen, dns_in_port) = resolve_dns_inbound_bind(
        crate::platform::detect_platform(),
        &store.settings,
        ipv6_active,
    );
    let dns_inbound = json!({
        "type": "direct",
        "tag": "dns-in",
        "listen": dns_in_listen,
        "listen_port": dns_in_port
    });
    let clash_api_obj = build_clash_api_object(store, ipv6_active);
    let final_outbound = if crate::net_stack::direct_fallback_veto(store).is_some() {
        "block"
    } else {
        "direct"
    };
    let safe_default_mark: u32 = if store.settings.proxy_mode == "tun" {
        8226
    } else {
        1073741824
    };

    let split_tokens = |raw_list: &[String]| -> Vec<String> {
        let mut out = Vec::new();
        for item in raw_list {
            for part in item.split([',', '\n', ';']) {
                let t = part.trim();
                if !t.is_empty() && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(t)) {
                    out.push(t.to_string());
                }
            }
        }
        out
    };

    let mut safe_boot_ips: Vec<(String, u16)> = Vec::new();
    for tok in split_tokens(&store.settings.bootstrap_dns_servers) {
        let host = extract_host_only(&tok);
        if host.is_empty()
            || (!ipv6_active && host.contains(':'))
            || !crate::store::valid_ip_with_zone(&host)
        {
            continue;
        }
        let port = extract_url_port(&tok, 53);
        if !safe_boot_ips.iter().any(|(h, p)| h == &host && *p == port) {
            safe_boot_ips.push((host, port));
        }
    }
    if safe_boot_ips.is_empty() {
        safe_boot_ips.push(("77.88.8.8".to_string(), 53));
    }

    let mut dns_servers_vec: Vec<Value> = Vec::new();
    if safe_boot_ips.len() == 1 {
        let (host, port) = &safe_boot_ips[0];
        dns_servers_vec.push(json!({
            "type": "udp",
            "tag": "dns-bootstrap",
            "server": host,
            "server_port": port
        }));
    } else {
        let mut boot_tags = Vec::with_capacity(safe_boot_ips.len());
        for (i, (host, port)) in safe_boot_ips.iter().enumerate() {
            let tag = format!("dns-bootstrap-{}", i + 1);
            dns_servers_vec.push(json!({
                "type": "udp",
                "tag": tag,
                "server": host,
                "server_port": port
            }));
            boot_tags.push(tag);
        }
        dns_servers_vec.push(json!({
            "type": "group",
            "tag": "dns-bootstrap",
            "mode": "parallel",
            "error_ttl": "30s",
            "timeout": "3s",
            "servers": boot_tags
        }));
    }

    let mut remote_group_members: Vec<String> = Vec::new();
    let mut configured_enc_hosts: Vec<String> = Vec::new();
    let configured_primary = split_tokens(&store.settings.dns_servers);
    let mut enc_idx = 0usize;
    for raw in &configured_primary {
        let eff_type = infer_dns_entry_type(raw, &store.settings.dns_type);
        if !matches!(eff_type, "doh" | "dot" | "doq") {
            continue;
        }
        let host = extract_host_only(raw);
        if host.is_empty() || (!ipv6_active && host.contains(':')) {
            continue;
        }
        enc_idx += 1;
        let tag = format!("dns-remote-{enc_idx}");
        let mut entry = build_dns_server_entry(&tag, eff_type, raw, None);
        if store.settings.dns_doq_ech
            && let Some(tls_obj) = entry.get_mut("tls").and_then(Value::as_object_mut)
        {
            tls_obj.set_val("ech", json!({ "enabled": true }));
        }
        if !crate::store::valid_ip_with_zone(&host)
            && !configured_enc_hosts
                .iter()
                .any(|h| h.eq_ignore_ascii_case(&host))
        {
            configured_enc_hosts.push(host);
        }
        dns_servers_vec.push(entry);
        remote_group_members.push(tag);
    }

    if remote_group_members.is_empty() {
        let mut udp_idx = 0usize;
        for raw in &configured_primary {
            let host = extract_host_only(raw);
            if host.is_empty()
                || (!ipv6_active && host.contains(':'))
                || !crate::store::valid_ip_with_zone(&host)
            {
                continue;
            }
            udp_idx += 1;
            let tag = format!("dns-remote-{udp_idx}");
            dns_servers_vec.push(json!({
                "type": "udp",
                "tag": tag,
                "server": host,
                "server_port": extract_url_port(raw, 53)
            }));
            remote_group_members.push(tag);
        }
        if remote_group_members.is_empty() {
            dns_servers_vec.push(json!({
                "type": "udp",
                "tag": "dns-remote-1",
                "server": "1.1.1.1",
                "server_port": 53
            }));
            remote_group_members.push("dns-remote-1".to_string());
        }
        remote_group_members.push("dns-bootstrap".to_string());
    }

    let dns_group_mode = resolve_dns_group_mode(store);
    dns_servers_vec.push(json!({
        "type": "group",
        "tag": "dns-remote",
        "mode": dns_group_mode,
        "error_ttl": "30s",
        "timeout": "8s",
        "servers": remote_group_members
    }));

    let mut dns_rules_vec: Vec<Value> = Vec::new();
    if !configured_enc_hosts.is_empty() {
        let mut boot_rule = json!({
            "domain": configured_enc_hosts,
            "action": "route",
            "server": "dns-bootstrap"
        });
        if !ipv6_active {
            boot_rule.set_val("query_type", json!(["A"]));
        }
        dns_rules_vec.push(boot_rule);
    }

    let mut safe_inbounds = vec![primary_inbound, dns_inbound];
    let mut safe_hijack_inbounds = vec!["dns-in"];
    if has_excluded_dns_bypass(store) {
        safe_inbounds.push(json!({
            "type": "direct",
            "tag": "excluded-dns-in",
            "listen": if ipv6_active { "::" } else { "0.0.0.0" },
            "listen_port": EXCLUDED_DNS_INBOUND_PORT
        }));
        safe_hijack_inbounds.push("excluded-dns-in");
    }

    json!({
        "log": {
            "level": crate::store::normalize_core_log_level(&store.settings.log_level),
            "timestamp": true
        },
        "dns": {
            "servers": dns_servers_vec,
            "rules": dns_rules_vec,
            "final": "dns-remote",
            "strategy": if ipv6_active { "prefer_ipv4" } else { "ipv4_only" },
            "reverse_mapping": store.settings.dns_reverse_mapping
        },
        "endpoints": [],
        "inbounds": safe_inbounds,
        "outbounds": [
            { "type": "direct", "tag": "direct" },
            { "type": "block", "tag": "block" }
        ],
        "route": {
            "rules": [
                build_sniff_route_rule(&store.settings),
                { "inbound": safe_hijack_inbounds, "action": "hijack-dns" }
            ],
            "rule_set": [],
            "final": final_outbound,
            "auto_detect_interface": !store.settings.mwan3_compat,
            "default_mark": safe_default_mark,
            "default_domain_resolver": "dns-remote"
        },
        "experimental": {
            "clash_api": Value::Object(clash_api_obj)
        }
    })
}

fn extract_url_port(raw: &str, default_port: u16) -> u16 {
    let s = raw.trim();
    let without_scheme = if let Some((_, rest)) = s.split_once("://") {
        rest
    } else {
        s
    };
    let after_userinfo = without_scheme
        .rsplit_once('@')
        .map_or(without_scheme, |(_, hp)| hp);
    let authority = after_userinfo
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(after_userinfo)
        .trim();
    extract_host_port(authority, default_port)
}

fn extract_url_path(raw: &str) -> Option<String> {
    let s = raw.trim();
    let without_scheme = s.split_once("://").map_or(s, |(_, r)| r);
    let slash_idx = without_scheme.find('/')?;
    let path_and_more = &without_scheme[slash_idx..];
    let path = path_and_more.split(['?', '#']).next().unwrap_or("").trim();
    if path.is_empty() {
        None
    } else {
        Some(path.to_string())
    }
}

fn dns_server_lookup_key(host: &str) -> String {
    let clean = strip_ipv6_brackets(host.trim());
    let no_zone = match clean.split_once('%') {
        Some((addr, _)) => addr,
        None => clean.as_str(),
    };
    if let Ok(v6) = no_zone.parse::<std::net::Ipv6Addr>() {
        return v6.to_string();
    }
    no_zone.to_ascii_lowercase()
}

fn lookup_known_dns_server_name(host: &str) -> Option<&'static str> {
    let key = dns_server_lookup_key(host);
    match key.as_str() {
        "8.8.8.8" | "8.8.4.4" | "2001:4860:4860::8888" | "2001:4860:4860::8844" => {
            Some("dns.google")
        }
        "1.1.1.1" | "1.0.0.1" | "2606:4700:4700::1111" | "2606:4700:4700::1001" => {
            Some("cloudflare-dns.com")
        }
        "2606:4700:4700::1112" => Some("security.cloudflare-dns.com"),
        "2606:4700:4700::1113" => Some("family.cloudflare-dns.com"),
        "77.88.8.8"
        | "77.88.8.1"
        | "2a02:6b8::feed:ff"
        | "2a02:6b8::feed:0ff"
        | "2a02:6b8:0:1::feed:ff"
        | "2a02:6b8:0:1::feed:0ff" => Some("common.dot.dns.yandex.net"),
        "77.88.8.88" | "77.88.8.2" | "2a02:6b8::feed:bad" | "2a02:6b8:0:1::feed:bad" => {
            Some("safe.dot.dns.yandex.net")
        }
        "77.88.8.7" | "77.88.8.3" | "2a02:6b8::feed:a11" | "2a02:6b8:0:1::feed:a11" => {
            Some("family.dot.dns.yandex.net")
        }
        "9.9.9.9" | "149.112.112.112" | "2620:fe::fe" | "2620:fe::9" => Some("dns.quad9.net"),
        "9.9.9.10" | "149.112.112.10" | "2620:fe::10" | "2620:fe::fe:10" => Some("dns10.quad9.net"),
        "94.140.14.14" | "94.140.15.15" | "2a10:50c0::ad1:ff" | "2a10:50c0::ad2:ff" => {
            Some("dns.adguard-dns.com")
        }
        "94.140.14.140" | "94.140.14.141" | "2a10:50c0::1:ff" | "2a10:50c0::2:ff" => {
            Some("unfiltered.adguard-dns.com")
        }
        "94.140.14.15" | "94.140.15.16" | "2a10:50c0::bad1:ff" | "2a10:50c0::bad2:ff" => {
            Some("family.adguard-dns.com")
        }
        "194.242.2.2" | "194.242.2.3" | "194.242.2.4" | "194.242.2.5" | "2a07:e340::2"
        | "2a07:e340::3" => Some("dns.mullvad.net"),
        "76.76.2.0" | "76.76.10.0" | "2606:1a40::" | "2606:1a40:1::" => {
            Some("freedns.controld.com")
        }
        "223.5.5.5" | "223.6.6.6" | "2400:3200::1" | "2400:3200:baba::1" => Some("dns.alidns.com"),
        "208.67.222.222" | "208.67.220.220" | "2620:119:35::35" | "2620:119:53::53" => {
            Some("doh.opendns.com")
        }
        "185.222.222.222" | "45.11.45.11" | "2a09::" | "2a11::" => Some("doh.dns.sb"),
        "185.228.168.9" | "185.228.169.9" | "2a0d:2a00:1::" | "2a0d:2a00:2::" => {
            Some("doh.cleanbrowsing.org")
        }
        _ => None,
    }
}

fn build_fakeip_exclude_dns_rules_with_ttl(
    entries: &[String],
    rewrite_ttl: Option<u32>,
) -> Vec<Value> {
    let mut exact_domains: Vec<String> = Vec::new();
    let mut suffix_domains: Vec<String> = Vec::new();
    let mut keyword_domains: Vec<String> = Vec::new();
    let mut regex_domains: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let mut push_unique = |kind: &str, bucket: &mut Vec<String>, val: &str, lowercase: bool| {
        let clean = val.trim();
        if clean.is_empty() {
            return;
        }
        let norm = if lowercase {
            clean.to_ascii_lowercase()
        } else {
            clean.to_string()
        };
        let key = format!("{kind}:{norm}");
        if seen.insert(key) {
            bucket.push(norm);
        }
    };

    for raw_entry in entries {
        for raw_line in raw_entry.lines() {
            let line_s = raw_line.trim();
            if line_s.is_empty() || line_s.starts_with('#') {
                continue;
            }
            for tok_raw in line_s.split(|c: char| c == ',' || c.is_whitespace()) {
                let tok = tok_raw.trim();
                if tok.is_empty() {
                    continue;
                }
                if tok.starts_with('#') {
                    break;
                }
                if crate::store::valid_ip_with_zone(tok)
                    || (tok.contains('/') && crate::store::mask_cidr(tok).is_some())
                {
                    continue;
                }
                let lower = tok.to_ascii_lowercase();
                if lower.starts_with("full:") {
                    push_unique("domain", &mut exact_domains, &tok[5..], true);
                } else if lower.starts_with("domain:") {
                    push_unique("domain", &mut exact_domains, &tok[7..], true);
                } else if lower.starts_with("domain_suffix:") {
                    push_unique("domain_suffix", &mut suffix_domains, &tok[14..], true);
                } else if lower.starts_with("domain_keyword:") {
                    push_unique("domain_keyword", &mut keyword_domains, &tok[15..], true);
                } else if lower.starts_with("keyword:") {
                    push_unique("domain_keyword", &mut keyword_domains, &tok[8..], true);
                } else if lower.starts_with("domain_regex:") {
                    push_unique("domain_regex", &mut regex_domains, &tok[13..], false);
                } else if lower.starts_with("regex:") {
                    push_unique("domain_regex", &mut regex_domains, &tok[6..], false);
                } else if let Some(rest) = tok.strip_prefix("*.") {
                    push_unique("domain_suffix", &mut suffix_domains, rest, true);
                } else if let Some(rest) = tok.strip_prefix('.') {
                    push_unique("domain_suffix", &mut suffix_domains, rest, true);
                } else {
                    push_unique("domain_suffix", &mut suffix_domains, tok, true);
                }
            }
        }
    }

    let mut rules = Vec::new();
    for (key, vals) in [
        ("domain", exact_domains),
        ("domain_suffix", suffix_domains),
        ("domain_keyword", keyword_domains),
        ("domain_regex", regex_domains),
    ] {
        if vals.is_empty() {
            continue;
        }
        let mut obj = Map::new();
        obj.set_str("action", "route");
        obj.insert(key.into(), json!(vals));
        obj.set_str("server", "dns-remote");
        if let Some(ttl) = rewrite_ttl {
            obj.set_val("rewrite_ttl", json!(ttl));
        }
        rules.push(Value::Object(obj));
    }
    rules
}

#[cfg_attr(not(test), allow(dead_code))]
fn build_fakeip_exclude_dns_rules(entries: &[String]) -> Vec<Value> {
    build_fakeip_exclude_dns_rules_with_ttl(entries, None)
}

#[cfg(feature = "adguard-hosts")]
fn push_adguard_rules_for_tier(
    rules: &[crate::adguard_hosts::CompiledDomainRule],
    kind: crate::adguard_hosts::RuleKind,
    important: bool,
    dns_rules_vec: &mut Vec<Value>,
) {
    use std::collections::BTreeMap;
    type ModRuleKey = (Vec<String>, Vec<String>);
    type ModRuleDomains = (Vec<String>, Vec<String>);
    let mut exact_uncond: Vec<String> = Vec::new();
    let mut suffix_uncond: Vec<String> = Vec::new();
    let mut grouped_mods: BTreeMap<ModRuleKey, ModRuleDomains> = BTreeMap::new();

    for rule in rules {
        if rule.kind != kind || rule.important != important {
            continue;
        }
        if !rule.has_modifiers() {
            match rule.match_kind {
                crate::adguard_hosts::MatchKind::Exact => exact_uncond.push(rule.domain.clone()),
                crate::adguard_hosts::MatchKind::Suffix => suffix_uncond.push(rule.domain.clone()),
            }
        } else {
            let entry = grouped_mods
                .entry((rule.query_types.clone(), rule.client_cidrs.clone()))
                .or_default();
            match rule.match_kind {
                crate::adguard_hosts::MatchKind::Exact => entry.0.push(rule.domain.clone()),
                crate::adguard_hosts::MatchKind::Suffix => entry.1.push(rule.domain.clone()),
            }
        }
    }

    let emit_rule_obj = |mut obj: Map<String, Value>, out: &mut Vec<Value>| {
        match kind {
            crate::adguard_hosts::RuleKind::Allow => {
                obj.set_str("action", "route");
                obj.set_str("server", "dns-remote");
            }
            crate::adguard_hosts::RuleKind::Block => {
                obj.set_str("action", "predefined");
                obj.set_str("rcode", "NXDOMAIN");
            }
        }
        out.push(Value::Object(obj));
    };

    if !exact_uncond.is_empty() || !suffix_uncond.is_empty() {
        let mut obj = Map::new();
        if !exact_uncond.is_empty() {
            obj.set_val("domain", json!(exact_uncond));
        }
        if !suffix_uncond.is_empty() {
            obj.set_val("domain_suffix", json!(suffix_uncond));
        }
        emit_rule_obj(obj, dns_rules_vec);
    }

    for ((qtypes, clients), (exact, suffix)) in grouped_mods {
        let mut obj = Map::new();
        if !qtypes.is_empty() {
            obj.set_val("query_type", json!(qtypes));
        }
        if !clients.is_empty() {
            obj.set_val("source_ip_cidr", json!(clients));
        }
        if !exact.is_empty() {
            obj.set_val("domain", json!(exact));
        }
        if !suffix.is_empty() {
            obj.set_val("domain_suffix", json!(suffix));
        }
        emit_rule_obj(obj, dns_rules_vec);
    }
}

#[cfg(not(feature = "adguard-hosts"))]
pub(crate) fn collect_inline_static_hosts_map(
    store: &RouterStoreData,
) -> std::collections::BTreeMap<String, Vec<String>> {
    let mut map: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    let mut push_entry = |dom: &str, ip: &str| {
        let clean_dom = dom.trim().trim_start_matches('.').to_ascii_lowercase();
        let clean_ip = ip.trim();
        let valid_ip = match clean_ip.parse::<std::net::IpAddr>() {
            Ok(std::net::IpAddr::V4(v4)) => !v4.is_unspecified(),
            Ok(std::net::IpAddr::V6(v6)) => !v6.is_unspecified(),
            Err(_) => false,
        };
        if clean_dom.is_empty() || !valid_ip {
            return;
        }
        let bucket = map.entry(clean_dom).or_default();
        if !bucket.iter().any(|existing| existing == clean_ip) {
            bucket.push(clean_ip.to_string());
        }
    };

    let mut parse_line = |raw_line: &str| {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
            return;
        }
        if let Some((rule_part, opts_part)) = trimmed.split_once('$') {
            for opt in opts_part.split(',') {
                let opt_t = opt.trim();
                let Some(rw) = opt_t.strip_prefix("dnsrewrite=") else {
                    continue;
                };
                let ip_tok = rw.rsplit(';').next().unwrap_or(rw).trim();
                let dom_raw = rule_part
                    .trim()
                    .trim_start_matches("||")
                    .trim_start_matches('|')
                    .trim_end_matches('^');
                push_entry(dom_raw, ip_tok);
            }
            return;
        }
        let no_comment = trimmed.split('#').next().unwrap_or(trimmed).trim();
        let mut parts = no_comment.split_whitespace();
        let Some(ip_tok) = parts.next() else {
            return;
        };
        if ip_tok.parse::<std::net::IpAddr>().is_ok() {
            for host in parts {
                push_entry(host, ip_tok);
            }
        }
    };

    if store.settings.hosts_enabled {
        for entry in &store.settings.static_hosts {
            for line in entry.lines() {
                parse_line(line);
            }
        }
    }
    for sec in store.sections.iter().filter(|s| s.enabled) {
        if !sec.dns_hosts.trim().is_empty() {
            for line in sec.dns_hosts.lines() {
                parse_line(line);
            }
        }
    }
    map
}

fn store_has_custom_static_hosts(store: &RouterStoreData) -> bool {
    if store
        .sections
        .iter()
        .any(|s| s.enabled && !s.anycast_ip_overrides.is_empty())
    {
        return true;
    }
    #[cfg(feature = "adguard-hosts")]
    {
        !crate::adguard_hosts::collect_inline_rules(store)
            .static_hosts
            .is_empty()
    }
    #[cfg(not(feature = "adguard-hosts"))]
    {
        !collect_inline_static_hosts_map(store).is_empty()
    }
}

#[allow(clippy::too_many_arguments)]
fn append_adguard_and_hosts_dns_rules(
    store: &RouterStoreData,
    #[cfg_attr(not(feature = "adguard-hosts"), allow(unused_variables))] rt_dir: &std::path::Path,
    #[cfg_attr(not(feature = "adguard-hosts"), allow(unused_variables))] use_rt_dir_always: bool,
    ipv6_active: bool,
    dns_servers_vec: &mut Vec<Value>,
    dns_rules_vec: &mut Vec<Value>,
    #[cfg_attr(
        not(feature = "adguard-hosts"),
        allow(unused_variables, clippy::ptr_arg)
    )]
    rule_sets: &mut Vec<Value>,
    #[cfg_attr(not(feature = "adguard-hosts"), allow(unused_variables))]
    seen_rule_sets: &mut HashMap<String, bool>,
) {
    #[cfg(not(feature = "adguard-hosts"))]
    let mut merged_static = collect_inline_static_hosts_map(store);
    #[cfg(feature = "adguard-hosts")]
    let mut merged_static: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();

    #[cfg(feature = "adguard-hosts")]
    let (inline_rules, has_remote_urls, remote_index) = {
        use crate::adguard_hosts::{
            collect_active_hosts_list_urls, collect_inline_rules, load_compiled_index_in,
        };
        let inline = collect_inline_rules(store);
        let has_remote_urls = !collect_active_hosts_list_urls(store).is_empty();
        let remote_index = if use_rt_dir_always || has_remote_urls {
            load_compiled_index_in(rt_dir)
        } else {
            None
        };
        for (dom, ips) in inline.static_hosts {
            let bucket = merged_static.entry(dom).or_default();
            for ip in ips {
                if !bucket.contains(&ip) {
                    bucket.push(ip);
                }
            }
        }
        if let Some(ref idx) = remote_index {
            for (dom, ips) in &idx.static_hosts {
                let bucket = merged_static.entry(dom.clone()).or_default();
                for ip in ips {
                    if !bucket.contains(ip) {
                        bucket.push(ip.clone());
                    }
                }
            }
        }
        (inline.rules, has_remote_urls, remote_index)
    };

    // Per-section `anycast_ip_overrides` (`media.discordapp.net=162.159.135.232`).
    for sec in store.sections.iter().filter(|s| s.enabled) {
        for raw in &sec.anycast_ip_overrides {
            if let Some((dom, ip)) = parse_anycast_ip_override(raw) {
                if !ipv6_active && ip.contains(':') {
                    continue;
                }
                let bucket = merged_static.entry(dom).or_default();
                if !bucket.contains(&ip) {
                    bucket.push(ip);
                }
            }
        }
    }
    if !merged_static.is_empty() {
        let mut predefined = Map::new();
        let mut static_domains = Vec::with_capacity(merged_static.len());
        for (dom, ips) in merged_static {
            if !ips.is_empty() {
                static_domains.push(dom.clone());
                predefined.insert(dom, json!(ips));
            }
        }
        if !static_domains.is_empty() {
            dns_servers_vec.push(json!({
                "type": "hosts",
                "tag": "dns-custom-hosts",
                "predefined": Value::Object(predefined),
            }));
            dns_rules_vec.push(json!({
                "domain": static_domains,
                "action": "route",
                "server": "dns-custom-hosts",
            }));
        }
    }

    // 2. Emit DNS exception & block tiers in strict precedence order:
    //    Tier 1: @@...$important -> Tier 2: ...$important -> Tier 3: @@... -> Tier 4: block.
    #[cfg(feature = "adguard-hosts")]
    {
        use crate::adguard_hosts::{
            RuleKind, TAG_ALLOW, TAG_ALLOW_IMPORTANT, TAG_BLOCK, TAG_BLOCK_IMPORTANT,
            resolve_tier_ruleset_in,
        };
        let tiers = [
            (RuleKind::Allow, true, TAG_ALLOW_IMPORTANT),
            (RuleKind::Block, true, TAG_BLOCK_IMPORTANT),
            (RuleKind::Allow, false, TAG_ALLOW),
            (RuleKind::Block, false, TAG_BLOCK),
        ];
        let remote_mods = remote_index
            .as_ref()
            .map(|idx| idx.modifier_rules.as_slice())
            .unwrap_or(&[]);

        for (kind, important, rs_tag) in tiers {
            push_adguard_rules_for_tier(&inline_rules, kind, important, dns_rules_vec);

            if (use_rt_dir_always || has_remote_urls)
                && let Some((rs_path, rs_fmt)) = resolve_tier_ruleset_in(rt_dir, rs_tag)
            {
                if !seen_rule_sets.contains_key(rs_tag) {
                    seen_rule_sets.insert(rs_tag.to_string(), true);
                    rule_sets.push(json!({
                        "tag": rs_tag,
                        "type": "local",
                        "format": rs_fmt,
                        "path": rs_path.to_string_lossy(),
                    }));
                }
                match kind {
                    RuleKind::Allow => dns_rules_vec.push(json!({
                        "rule_set": [rs_tag],
                        "action": "route",
                        "server": "dns-remote",
                    })),
                    RuleKind::Block => dns_rules_vec.push(json!({
                        "rule_set": [rs_tag],
                        "action": "predefined",
                        "rcode": "NXDOMAIN",
                    })),
                }
            }

            if !remote_mods.is_empty() {
                push_adguard_rules_for_tier(remote_mods, kind, important, dns_rules_vec);
            }
        }
    }
}

/// Return true if a routing section supports IPv6 traffic (`ipv6_support` flag
/// and DPI engine `--filter-l3` capabilities).
pub fn section_ipv6_supported(sec: &RoutingSection) -> bool {
    let raw_v6 = sec.ipv6_support.trim().to_ascii_lowercase();
    if matches!(raw_v6.as_str(), "0" | "false" | "off" | "no" | "disabled") {
        return false;
    }
    if sec.action == "desync" || sec.connection_type == "desync" {
        let opts = [&sec.nfqws2_opt, &sec.nfqws_opt, &sec.desync_opts]
            .into_iter()
            .find(|s| !s.trim().is_empty())
            .map(|s| s.trim())
            .unwrap_or("");
        if opts.contains("--filter-l3=ipv4")
            && !opts
                .split_whitespace()
                .any(|tok| tok.starts_with("--filter-l3=") && tok.contains("ipv6"))
        {
            return false;
        }
    }
    true
}

fn local_json_ruleset_is_ip_only(path: &str) -> bool {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return false;
    };
    let Some(rules) = val.get("rules").and_then(Value::as_array) else {
        return false;
    };
    if rules.is_empty() {
        return false;
    }
    let mut has_ip = false;
    let mut has_domain = false;
    for r in rules {
        let Some(obj) = r.as_object() else {
            continue;
        };
        if obj.contains_key("ip_cidr") || obj.contains_key("source_ip_cidr") {
            has_ip = true;
        }
        if obj.contains_key("domain")
            || obj.contains_key("domain_suffix")
            || obj.contains_key("domain_keyword")
            || obj.contains_key("domain_regex")
        {
            has_domain = true;
        }
    }
    has_ip && !has_domain
}

fn extract_dns_domain_rule_sets(
    branch: &Map<String, Value>,
    rule_sets: &[Value],
) -> Option<Vec<String>> {
    let val = branch.get("rule_set")?;
    let tags: Vec<String> = match val {
        Value::String(s) => vec![s.clone()],
        Value::Array(arr) => arr
            .iter()
            .filter_map(Value::as_str)
            .map(String::from)
            .collect(),
        _ => Vec::new(),
    };
    let domain_only: Vec<String> = tags
        .into_iter()
        .filter(|t| {
            if is_ip_only_ruleset_tag(t, rule_sets) {
                return false;
            }
            if let Some(entry) = rule_sets
                .iter()
                .find(|rs| rs.get("tag").and_then(Value::as_str) == Some(t.as_str()))
                && entry.get("type").and_then(Value::as_str) == Some("inline")
            {
                let has_domain = entry
                    .get("rules")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| {
                        arr.iter().any(|r| {
                            r.as_object().is_some_and(|m| {
                                m.keys().any(|k| {
                                    matches!(
                                        k.as_str(),
                                        "domain"
                                            | "domain_suffix"
                                            | "domain_keyword"
                                            | "domain_regex"
                                    )
                                })
                            })
                        })
                    });
                if !has_domain {
                    return false;
                }
            }
            true
        })
        .collect();
    if domain_only.is_empty() {
        None
    } else {
        Some(domain_only)
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_condition_aaaa_dns_rules(
    cond: &TrafficCondition,
    cond_map: &HashMap<&str, &TrafficCondition>,
    rulesets_dir: &str,
    github_mirror: &str,
    rule_sets: &mut Vec<Value>,
    seen_rule_sets: &mut HashMap<String, bool>,
    enable_ipv6: bool,
    inject_ru_domains: bool,
    depth: usize,
    out: &mut Vec<Value>,
) {
    if depth > 8 || !cond.enabled {
        return;
    }
    let ctype = cond.condition_type.trim().to_ascii_lowercase();
    if matches!(
        ctype.as_str(),
        "all" | "any" | "not" | "composite" | "and" | "or"
    ) && !cond.children.is_empty()
    {
        let mut child_matchers = Vec::new();
        for cid in &cond.children {
            if let Some(child) = cond_map.get(cid.as_str()).copied() {
                collect_condition_aaaa_dns_rules(
                    child,
                    cond_map,
                    rulesets_dir,
                    github_mirror,
                    rule_sets,
                    seen_rule_sets,
                    enable_ipv6,
                    inject_ru_domains,
                    depth + 1,
                    &mut child_matchers,
                );
            }
        }
        if child_matchers.is_empty() {
            return;
        }
        let parent_parts = collect_atomic_condition_parts(
            cond,
            rulesets_dir,
            github_mirror,
            rule_sets,
            seen_rule_sets,
            enable_ipv6,
            inject_ru_domains,
        );
        if parent_parts.blocked_unresolved_clients || parent_parts.blocked_unresolved_criteria {
            return;
        }
        let parent_src = parent_parts.scope.get("source_ip_cidr").cloned();
        let parent_mac = parent_parts.scope.get("source_mac_address").cloned();
        if ctype == "any" && !cond.invert {
            for mut m in child_matchers {
                if let Some(obj) = m.as_object_mut() {
                    if let Some(ref psrc) = parent_src {
                        obj.entry("source_ip_cidr").or_insert_with(|| psrc.clone());
                    }
                    if let Some(ref pmac) = parent_mac {
                        obj.entry("source_mac_address")
                            .or_insert_with(|| pmac.clone());
                    }
                }
                out.push(m);
            }
            return;
        }
        let stripped_children: Vec<Value> = child_matchers
            .into_iter()
            .filter_map(|mut m| {
                if let Some(obj) = m.as_object_mut() {
                    obj.remove("query_type");
                    obj.remove("action");
                    obj.remove("rcode");
                    if !obj.is_empty() {
                        return Some(Value::Object(obj.clone()));
                    }
                }
                None
            })
            .collect();
        if !stripped_children.is_empty() {
            let mut logical = json!({
                "type": "logical",
                "mode": if ctype == "any" { "or" } else { "and" },
                "rules": stripped_children,
            });
            if ctype == "not" || cond.invert {
                logical.set_bool("invert", true);
            }
            let mut and_rules = vec![json!({ "query_type": ["AAAA"] }), logical];
            if let Some(psrc) = parent_src {
                and_rules.push(json!({ "source_ip_cidr": psrc }));
            }
            if let Some(pmac) = parent_mac {
                and_rules.push(json!({ "source_mac_address": pmac }));
            }
            out.push(json!({
                "type": "logical",
                "mode": "and",
                "rules": and_rules,
                "action": "predefined",
                "rcode": "NOERROR"
            }));
        }
        return;
    }

    let parts = collect_atomic_condition_parts(
        cond,
        rulesets_dir,
        github_mirror,
        rule_sets,
        seen_rule_sets,
        enable_ipv6,
        inject_ru_domains,
    );
    if parts.blocked_unresolved_clients || parts.blocked_unresolved_criteria {
        return;
    }
    let src_cidr = parts.scope.get("source_ip_cidr").cloned();
    let src_mac = parts.scope.get("source_mac_address").cloned();

    let mut emitted_branch = false;
    for branch in &parts.branches {
        let mut r = Map::new();
        for k in ["domain", "domain_suffix", "domain_keyword", "domain_regex"] {
            if let Some(v) = branch.get(k) {
                r.insert(k.to_string(), v.clone());
            }
        }
        if let Some(rs) = extract_dns_domain_rule_sets(branch, rule_sets) {
            r.set_val("rule_set", json!(rs));
        }
        if r.is_empty() {
            continue;
        }
        if cond.invert {
            r.set_bool("invert", true);
            let mut and_rules = vec![json!({ "query_type": ["AAAA"] }), Value::Object(r)];
            if let Some(ref src) = src_cidr {
                and_rules.push(json!({ "source_ip_cidr": src.clone() }));
            }
            if let Some(ref mac) = src_mac {
                and_rules.push(json!({ "source_mac_address": mac.clone() }));
            }
            out.push(json!({
                "type": "logical",
                "mode": "and",
                "rules": and_rules,
                "action": "predefined",
                "rcode": "NOERROR"
            }));
        } else {
            if let Some(ref src) = src_cidr {
                r.insert("source_ip_cidr".into(), src.clone());
            }
            if let Some(ref mac) = src_mac {
                r.insert("source_mac_address".into(), mac.clone());
            }
            r.set_val("query_type", json!(["AAAA"]));
            r.set_str("action", "predefined");
            r.set_str("rcode", "NOERROR");
            out.push(Value::Object(r));
        }
        emitted_branch = true;
    }

    if !emitted_branch && parts.branches.is_empty() && (src_cidr.is_some() || src_mac.is_some()) {
        if cond.invert {
            let mut scope_match = Map::new();
            if let Some(src) = src_cidr {
                scope_match.insert("source_ip_cidr".into(), src);
            }
            if let Some(mac) = src_mac {
                scope_match.insert("source_mac_address".into(), mac);
            }
            scope_match.set_bool("invert", true);
            out.push(json!({
                "type": "logical",
                "mode": "and",
                "rules": [
                    { "query_type": ["AAAA"] },
                    Value::Object(scope_match)
                ],
                "action": "predefined",
                "rcode": "NOERROR"
            }));
        } else {
            let mut rule = Map::new();
            if let Some(src) = src_cidr {
                rule.insert("source_ip_cidr".into(), src);
            }
            if let Some(mac) = src_mac {
                rule.insert("source_mac_address".into(), mac);
            }
            rule.set_val("query_type", json!(["AAAA"]));
            rule.set_str("action", "predefined");
            rule.set_str("rcode", "NOERROR");
            out.push(Value::Object(rule));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_section_aaaa_noerror_dns_rules(
    sec: &RoutingSection,
    cond_map: &HashMap<&str, &TrafficCondition>,
    rulesets_dir: &str,
    github_mirror: &str,
    rule_sets: &mut Vec<Value>,
    seen_rule_sets: &mut HashMap<String, bool>,
    enable_ipv6: bool,
    _section_matched_any: bool,
    out: &mut Vec<Value>,
) {
    if !sec.fully_routed_ips.is_empty() {
        let mut cidrs = resolve_device_targets_to_cidrs(&sec.fully_routed_ips);
        if !enable_ipv6 {
            cidrs.retain(|s| !s.contains(':'));
        }
        if !cidrs.is_empty() {
            out.push(json!({
                "source_ip_cidr": cidrs,
                "query_type": ["AAAA"],
                "action": "predefined",
                "rcode": "NOERROR"
            }));
        }
    }

    let inject_ru_domains = is_section_bypass_or_direct(sec);
    let sec_op_lower = sec.condition_operator.trim().to_ascii_lowercase();
    let has_cond_refs = sec.condition_refs.iter().any(|c| !c.trim().is_empty());
    let has_disabled_or_missing_cond_ref = sec
        .condition_refs
        .iter()
        .filter(|c| !c.trim().is_empty())
        .any(|c| cond_map.get(c.trim()).is_none_or(|cond| !cond.enabled));
    if has_cond_refs && sec_op_lower == "and" {
        if !has_disabled_or_missing_cond_ref {
            let mut and_branches = Vec::new();
            let mut expected = 0usize;
            for cref in &sec.condition_refs {
                let trimmed = cref.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Some(cond) = cond_map.get(trimmed).copied() else {
                    break;
                };
                if !cond.enabled {
                    break;
                }
                expected += 1;
                let mut cond_out = Vec::new();
                collect_condition_aaaa_dns_rules(
                    cond,
                    cond_map,
                    rulesets_dir,
                    github_mirror,
                    rule_sets,
                    seen_rule_sets,
                    enable_ipv6,
                    inject_ru_domains,
                    0,
                    &mut cond_out,
                );
                let stripped: Vec<Value> = cond_out
                    .into_iter()
                    .filter_map(|mut m| {
                        let obj = m.as_object_mut()?;
                        obj.remove("query_type");
                        obj.remove("action");
                        obj.remove("rcode");
                        (!obj.is_empty()).then_some(m)
                    })
                    .collect();
                if stripped.len() == 1 {
                    and_branches.push(stripped.into_iter().next().unwrap());
                } else if !stripped.is_empty() {
                    and_branches.push(json!({
                        "type": "logical",
                        "mode": "or",
                        "rules": stripped,
                    }));
                }
            }
            if expected >= 1 && and_branches.len() == expected {
                if and_branches.len() == 1 {
                    let mut single = and_branches.remove(0);
                    if let Some(obj) = single.as_object_mut() {
                        obj.insert("query_type".into(), json!(["AAAA"]));
                        obj.insert("action".into(), json!("predefined"));
                        obj.insert("rcode".into(), json!("NOERROR"));
                    }
                    out.push(single);
                } else {
                    out.push(json!({
                        "type": "logical",
                        "mode": "and",
                        "rules": and_branches,
                        "query_type": ["AAAA"],
                        "action": "predefined",
                        "rcode": "NOERROR"
                    }));
                }
            }
        }
    } else {
        for cref in &sec.condition_refs {
            if let Some(cond) = cond_map.get(cref.trim()).copied() {
                collect_condition_aaaa_dns_rules(
                    cond,
                    cond_map,
                    rulesets_dir,
                    github_mirror,
                    rule_sets,
                    seen_rule_sets,
                    enable_ipv6,
                    inject_ru_domains,
                    0,
                    out,
                );
            }
        }
    }

    let has_inline_dns_targets = !sec.community_lists.is_empty()
        || !sec.rule_set_urls.is_empty()
        || !sec.rule_set_with_subnets.is_empty()
        || !sec.domain_ip_lists.is_empty()
        || !sec.domains.is_empty()
        || !sec.user_domains.is_empty()
        || !sec.geoip_codes.is_empty()
        || !sec.geosite_codes.is_empty();
    let has_inline_dns_scope = !sec.source_ip_cidr.is_empty() || !sec.source_macs.is_empty();
    if has_inline_dns_targets || (!has_cond_refs && has_inline_dns_scope) {
        let sec_eff_geoip_mode = if sec.geoip_mode.trim().is_empty() {
            if is_section_bypass_or_direct(sec)
                || sec.action == "block"
                || sec.connection_type == "block"
            {
                "include".to_string()
            } else {
                "exclude".to_string()
            }
        } else {
            sec.geoip_mode.clone()
        };
        let synthetic = TrafficCondition {
            id: format!("inline-dns-{}", sec.id),
            enabled: true,
            name: sec.label.clone(),
            condition_type: "atomic".to_string(),
            community_lists: sec.community_lists.clone(),
            community_subnets: sec.community_subnets,
            rule_set: sec.rule_set_urls.clone(),
            rule_set_with_subnets: sec.rule_set_with_subnets.clone(),
            domain_ip_lists: sec.domain_ip_lists.clone(),
            domains: sec.domains.clone(),
            user_domains: sec.user_domains.clone(),
            geoip_codes: sec.geoip_codes.clone(),
            geoip_mode: sec_eff_geoip_mode,
            geosite_codes: sec.geosite_codes.clone(),
            client_ips: sec.source_ip_cidr.clone(),
            source_macs: sec.source_macs.clone(),
            ..Default::default()
        };
        collect_condition_aaaa_dns_rules(
            &synthetic,
            cond_map,
            rulesets_dir,
            github_mirror,
            rule_sets,
            seen_rule_sets,
            enable_ipv6,
            inject_ru_domains,
            0,
            out,
        );
    }

    if sec.match_all {
        out.push(json!({
            "query_type": ["AAAA"],
            "action": "predefined",
            "rcode": "NOERROR"
        }));
    }
}

fn push_wan_dns_ip(result: &mut Vec<String>, seen: &mut HashSet<String>, raw_ip: &str) {
    let ip = raw_ip.trim();
    if ip.is_empty() || ip == "0.0.0.0" || ip == "::" || ip == "::1" || ip.starts_with("127.") {
        return;
    }
    if crate::store::valid_ip_with_zone(ip) && seen.insert(ip.to_string()) {
        result.push(ip.to_string());
    }
}

fn collect_wan_dns_from_resolv_text(
    result: &mut Vec<String>,
    seen: &mut HashSet<String>,
    text: &str,
) {
    for raw_line in text.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        let mut parts = line.split_whitespace();
        if parts.next() == Some("nameserver")
            && let Some(ip) = parts.next()
        {
            push_wan_dns_ip(result, seen, ip);
        }
    }
}

pub fn get_wan_dns_servers() -> Vec<String> {
    let mut result = Vec::new();
    let mut seen = HashSet::new();

    if let Ok(env_path) = std::env::var("TACHYON_WAN_RESOLV_FILE") {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            if let Ok(text) = std::fs::read_to_string(trimmed) {
                collect_wan_dns_from_resolv_text(&mut result, &mut seen, &text);
            }
            return result;
        }
    }

    if cfg!(windows) {
        return result;
    }

    let mut candidates = Vec::new();
    if let Ok(dhcp_cfg) = std::fs::read_to_string("/etc/config/dhcp") {
        for line in dhcp_cfg.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("option resolvfile") {
                let p = rest.trim().trim_matches('\'').trim_matches('"');
                if !p.is_empty() && p != "/tmp/resolv.conf" && p != "/etc/resolv.conf" {
                    candidates.push(p.to_string());
                }
            }
        }
    }
    for def in [
        "/tmp/resolv.conf.d/resolv.conf.auto",
        "/tmp/resolv.conf.auto",
    ] {
        if !candidates.iter().any(|c| c == def) {
            candidates.push(def.to_string());
        }
    }
    for path in candidates {
        if let Ok(text) = std::fs::read_to_string(&path) {
            collect_wan_dns_from_resolv_text(&mut result, &mut seen, &text);
            if !result.is_empty() {
                return result;
            }
        }
    }

    if let Ok(out) = std::process::Command::new("ubus")
        .args(["-S", "call", "network.interface", "dump"])
        .output()
        && out.status.success()
        && let Ok(dump) = serde_json::from_slice::<Value>(&out.stdout)
        && let Some(ifaces) = dump.get("interface").and_then(Value::as_array)
    {
        for iface in ifaces {
            if iface.get("up").and_then(Value::as_bool) != Some(true) {
                continue;
            }
            let iname = iface.get("interface").and_then(Value::as_str).unwrap_or("");
            let has_default_route =
                iface
                    .get("route")
                    .and_then(Value::as_array)
                    .is_some_and(|routes| {
                        routes.iter().any(|r| {
                            let target = r.get("target").and_then(Value::as_str).unwrap_or("");
                            let mask = r.get("mask").and_then(Value::as_i64);
                            (target == "0.0.0.0" || target == "::") && mask == Some(0)
                        })
                    });
            if iname != "wan" && iname != "wan6" && !has_default_route {
                continue;
            }
            if let Some(dns_arr) = iface.get("dns-server").and_then(Value::as_array) {
                for dip in dns_arr {
                    if let Some(s) = dip.as_str() {
                        push_wan_dns_ip(&mut result, &mut seen, s);
                    }
                }
            }
        }
    }

    if result.is_empty()
        && let Ok(out) = std::process::Command::new("uci")
            .args(["-q", "get", "network.wan.dns"])
            .output()
        && out.status.success()
    {
        for tok in
            String::from_utf8_lossy(&out.stdout).split(|c: char| c == ',' || c.is_whitespace())
        {
            push_wan_dns_ip(&mut result, &mut seen, tok);
        }
    }

    result
}

#[cfg(test)]
fn resolve_section_dns_servers(
    sec: &RoutingSection,
    wan_dns: &[String],
    ipv6_active: bool,
    dns_strategy: &str,
) -> (Vec<String>, HashSet<String>, bool) {
    resolve_section_dns_servers_ex(sec, wan_dns, ipv6_active, dns_strategy, true)
}

fn resolve_section_dns_servers_ex(
    sec: &RoutingSection,
    wan_dns: &[String],
    ipv6_active: bool,
    dns_strategy: &str,
    allow_hardcoded_fallback: bool,
) -> (Vec<String>, HashSet<String>, bool) {
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    let mut wan_set = HashSet::new();

    if sec.dns_use_wan {
        let mut wan_v4 = Vec::new();
        let mut wan_v6 = Vec::new();
        for wip in wan_dns {
            let trimmed = wip.trim();
            if trimmed.is_empty() || seen.contains(trimmed) {
                continue;
            }
            let is_v6 = trimmed.contains(':');
            if is_v6 && !ipv6_active {
                continue;
            }
            seen.insert(trimmed.to_string());
            wan_set.insert(trimmed.to_string());
            if is_v6 {
                wan_v6.push(trimmed.to_string());
            } else {
                wan_v4.push(trimmed.to_string());
            }
        }
        let ordered = if dns_strategy == "prefer_ipv6" || dns_strategy == "ipv6_only" {
            [wan_v6, wan_v4]
        } else {
            [wan_v4, wan_v6]
        };
        for group in ordered {
            for wip in group {
                result.push(wip);
            }
        }
    }

    let mut has_explicit = false;
    for srv in &sec.dns_servers {
        for tok in srv.split([',', '\n', ' ', '\t']) {
            let trimmed = tok.trim();
            if !trimmed.is_empty() {
                has_explicit = true;
                if seen.insert(trimmed.to_string()) {
                    result.push(trimmed.to_string());
                }
            }
        }
    }

    if result.is_empty() && sec.dns_use_wan && allow_hardcoded_fallback {
        result.push("77.88.8.8".to_string());
    }

    (result, wan_set, has_explicit)
}

fn collect_unique_trimmed(items: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        let trimmed = item.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn build_sniff_route_rule(settings: &crate::store::GlobalSettings) -> Value {
    let mut rule = Map::new();
    rule.set_str("action", "sniff");
    let ips_excluded = collect_unique_trimmed(&settings.sniff_ips_excluded);
    if !ips_excluded.is_empty() {
        rule.set_val("ips_excluded", json!(ips_excluded));
    }
    let domains_excluded = collect_unique_trimmed(&settings.sniff_domains_excluded);
    if !domains_excluded.is_empty() {
        rule.set_val("domains_excluded", json!(domains_excluded));
    }
    Value::Object(rule)
}

#[allow(clippy::too_many_arguments)]
fn emit_tunnel_vpn_dns_servers_and_rules(
    store: &RouterStoreData,
    endpoints: &[Value],
    outbounds: &[Value],
    source_tag_map: &HashMap<String, Vec<String>>,
    section_outbound_tags: &HashMap<String, String>,
    ipv6_active: bool,
    dns_servers_vec: &mut Vec<Value>,
    dns_rules_vec: &mut Vec<Value>,
    route_rules: &mut Vec<Value>,
) {
    let mut tag_domains: HashMap<String, Vec<String>> = HashMap::new();
    let mut tag_fakeip_domains: HashMap<String, HashSet<String>> = HashMap::new();
    let mut tag_accept_default: HashMap<String, bool> = HashMap::new();

    for src in &store.outbound_sources {
        let Some(tags) = source_tag_map.get(&src.id) else {
            continue;
        };
        for tag in tags {
            let entry = tag_domains.entry(tag.clone()).or_default();
            let fakeip_entry = tag_fakeip_domains.entry(tag.clone()).or_default();
            for dom in &src.vpn_dns_domains {
                let clean = dom.trim().trim_start_matches('.').to_ascii_lowercase();
                if !clean.is_empty() {
                    if !entry.iter().any(|d| d == &clean) {
                        entry.push(clean.clone());
                    }
                    fakeip_entry.insert(clean);
                }
            }
            tag_accept_default
                .entry(tag.clone())
                .and_modify(|v| *v &= !src.vpn_disable_default_resolvers)
                .or_insert(!src.vpn_disable_default_resolvers);
        }
    }

    for sec in store.sections.iter().filter(|s| s.enabled) {
        if sec.dns_domains.is_empty() {
            continue;
        }
        let mut target_tags = Vec::new();
        if let Some(tag) = section_outbound_tags.get(&sec.id) {
            target_tags.push(tag.clone());
        }
        for sref in &sec.outbound_source_refs {
            if let Some(tags) = source_tag_map.get(sref) {
                for t in tags {
                    if !target_tags.contains(t) {
                        target_tags.push(t.clone());
                    }
                }
            }
        }
        for tag in target_tags {
            let entry = tag_domains.entry(tag.clone()).or_default();
            let fakeip_entry = tag_fakeip_domains.entry(tag).or_default();
            for dom in &sec.dns_domains {
                let clean = dom.trim().trim_start_matches('.').to_ascii_lowercase();
                if !clean.is_empty() {
                    if !entry.iter().any(|d| d == &clean) {
                        entry.push(clean.clone());
                    }
                    if !sec.disable_fakeip {
                        fakeip_entry.insert(clean);
                    }
                }
            }
        }
    }

    let mut register_tunnel = |ep_tag: &str, dns_type: &str| {
        let Some(doms) = tag_domains.get(ep_tag).filter(|d| !d.is_empty()) else {
            return;
        };
        let safe_ep = safe_tailscale_id(ep_tag);
        let prefix = if dns_type == "openvpn" { "ovpn" } else { "oc" };
        let dns_tag = format!("dns-{prefix}-{safe_ep}");
        let accept_default = tag_accept_default.get(ep_tag).copied().unwrap_or(true);
        if !dns_servers_vec
            .iter()
            .any(|s| s.get("tag").and_then(Value::as_str) == Some(dns_tag.as_str()))
        {
            dns_servers_vec.push(json!({
                "type": dns_type,
                "tag": dns_tag,
                "endpoint": ep_tag,
                "accept_default_resolvers": accept_default
            }));
        }
        if store.settings.fakeip_enabled {
            let fakeip_set = tag_fakeip_domains.get(ep_tag);
            let fakeip_doms: Vec<String> = doms
                .iter()
                .filter(|d| fakeip_set.is_some_and(|set| set.contains(*d)))
                .cloned()
                .collect();
            if !fakeip_doms.is_empty() {
                dns_rules_vec.push(json!({
                    "action": "route",
                    "domain_suffix": fakeip_doms,
                    "query_type": if ipv6_active {
                        json!(["A", "AAAA"])
                    } else {
                        json!(["A"])
                    },
                    "server": "dns-fakeip",
                    "rewrite_ttl": store.settings.dns_rewrite_ttl
                }));
                route_rules.push(json!({
                    "action": "resolve",
                    "domain_suffix": fakeip_doms,
                    "server": dns_tag
                }));
            }
        }
        dns_rules_vec.push(json!({
            "action": "route",
            "domain_suffix": doms,
            "server": dns_tag
        }));
    };

    for ep in endpoints {
        if ep.get("type").and_then(Value::as_str) == Some("openvpn-client")
            && let Some(tag) = ep
                .get("tag")
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
        {
            register_tunnel(tag, "openvpn");
        }
    }
    for ob in outbounds {
        if ob.get("type").and_then(Value::as_str) == Some("openconnect")
            && let Some(tag) = ob
                .get("tag")
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
        {
            register_tunnel(tag, "openconnect");
        }
    }
}

fn wrap_dns_rules_with_match_response(
    dns_rules_vec: &mut Vec<Value>,
    start_idx: usize,
    settings: &crate::store::GlobalSettings,
) {
    if start_idx >= dns_rules_vec.len() {
        return;
    }
    let rcodes: Vec<String> = settings
        .dns_response_spoof_rcodes
        .iter()
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| !s.is_empty())
        .collect();
    let answers: Vec<String> = settings
        .dns_response_spoof_answers
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if rcodes.is_empty() && answers.is_empty() {
        return;
    }

    let orig_slice = dns_rules_vec.split_off(start_idx);
    for rule in orig_slice {
        let Some(mut eval_obj) = rule.as_object().cloned() else {
            dns_rules_vec.push(rule);
            continue;
        };
        if eval_obj.get("action").and_then(Value::as_str) != Some("route") {
            dns_rules_vec.push(Value::Object(eval_obj));
            continue;
        }
        let is_logical = eval_obj.get("type").and_then(Value::as_str) == Some("logical");
        eval_obj.set_str("action", "evaluate");

        let mut base_matchers = eval_obj.clone();
        base_matchers.remove("action");
        base_matchers.remove("server");
        base_matchers.remove("rewrite_ttl");
        base_matchers.remove("disable_cache");
        base_matchers.remove("strategy");

        dns_rules_vec.push(Value::Object(eval_obj));

        let make_guarded_fallback = |matcher_field: &str, matcher_val: Value| -> Value {
            if is_logical {
                let mut inner_cond = Map::new();
                inner_cond.set_bool("match_response", true);
                inner_cond.insert(matcher_field.into(), matcher_val);
                json!({
                    "type": "logical",
                    "mode": "and",
                    "match_response": true,
                    "rules": [Value::Object(base_matchers.clone()), Value::Object(inner_cond)],
                    "action": "route",
                    "server": "dns-remote"
                })
            } else {
                let mut obj = base_matchers.clone();
                obj.set_bool("match_response", true);
                obj.insert(matcher_field.into(), matcher_val);
                obj.set_str("action", "route");
                obj.set_str("server", "dns-remote");
                Value::Object(obj)
            }
        };

        if !rcodes.is_empty() {
            dns_rules_vec.push(make_guarded_fallback("response_rcode", json!(rcodes)));
        }
        if !answers.is_empty() {
            dns_rules_vec.push(make_guarded_fallback("response_answer", json!(answers)));
        }

        let mut respond_obj = base_matchers;
        respond_obj.set_bool("match_response", true);
        respond_obj.set_str("action", "respond");
        dns_rules_vec.push(Value::Object(respond_obj));
    }
}

fn rule_value_uses_neighbor_matchers(rule: &Value) -> bool {
    let Some(obj) = rule.as_object() else {
        return false;
    };
    if obj.contains_key("source_mac_address") || obj.contains_key("source_hostname") {
        return true;
    }
    obj.get("rules")
        .and_then(Value::as_array)
        .is_some_and(|arr| rule_list_uses_neighbor_matchers(arr))
}

fn rule_list_uses_neighbor_matchers(rules: &[Value]) -> bool {
    rules.iter().any(rule_value_uses_neighbor_matchers)
}

fn merge_string_list_field(obj: &mut Map<String, Value>, key: &str, additions: &[String]) {
    let mut vals: Vec<String> = Vec::new();
    match obj.get(key) {
        Some(Value::String(s)) => {
            if !s.trim().is_empty() {
                vals.push(s.trim().to_string());
            }
        }
        Some(Value::Array(arr)) => {
            for v in arr {
                if let Some(s) = v.as_str()
                    && !s.trim().is_empty()
                {
                    push_unique_str(&mut vals, s);
                }
            }
        }
        _ => {}
    }
    for a in additions {
        push_unique_str(&mut vals, a);
    }
    if !vals.is_empty() {
        obj.insert(key.into(), json!(vals));
    }
}

fn apply_route_overrides_to_rule(
    rule: &mut Value,
    override_address: &str,
    override_port: u16,
    udp_timeout: &str,
) {
    let Some(obj) = rule.as_object_mut() else {
        return;
    };
    if !obj.contains_key("outbound") {
        return;
    }
    if matches!(
        obj.get("action").and_then(Value::as_str),
        Some("resolve" | "reject" | "sniff" | "hijack-dns")
    ) {
        return;
    }
    let addr = override_address.trim();
    if !addr.is_empty() && !obj.contains_key("override_address") {
        obj.set_val("override_address", json!(addr));
    }
    if override_port > 0 && !obj.contains_key("override_port") {
        obj.set_val("override_port", json!(override_port));
    }
    let ut = udp_timeout.trim();
    if !ut.is_empty() && !obj.contains_key("udp_timeout") {
        obj.set_val("udp_timeout", json!(ut));
    }
}

/// Remove any `detour` field on an outbound or endpoint that creates a self-loop
/// or cycle (directly via `detour` chains or indirectly through group `outbounds`).
fn break_outbound_detour_cycles(outbounds: &mut [Value], endpoints: &mut [Value]) {
    fn tag_of(item: &Value) -> Option<String> {
        item.get("tag")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    }

    fn detour_of(item: &Value) -> Option<String> {
        item.get("detour")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    }

    fn can_reach(start: &str, target: &str, edges: &HashMap<String, Vec<String>>) -> bool {
        let mut visited: HashSet<&str> = HashSet::new();
        let mut stack: Vec<&str> = vec![start];
        while let Some(node) = stack.pop() {
            if node == target {
                return true;
            }
            if !visited.insert(node) {
                continue;
            }
            if let Some(nexts) = edges.get(node) {
                for nxt in nexts {
                    if !visited.contains(nxt.as_str()) {
                        stack.push(nxt.as_str());
                    }
                }
            }
        }
        false
    }

    let build_edges = |outs: &[Value], eps: &[Value]| -> HashMap<String, Vec<String>> {
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        for item in outs.iter().chain(eps.iter()) {
            let Some(tag) = tag_of(item) else {
                continue;
            };
            let entry = map.entry(tag).or_default();
            if let Some(det) = detour_of(item) {
                entry.push(det);
            }
            if let Some(members) = item.get("outbounds").and_then(Value::as_array) {
                for m in members {
                    if let Some(mt) = m.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        entry.push(mt.to_string());
                    }
                }
            }
        }
        map
    };

    // Pass 1: strip direct self-loops (`tag == detour`).
    for item in outbounds.iter_mut().chain(endpoints.iter_mut()) {
        if let (Some(tag), Some(det)) = (tag_of(item), detour_of(item))
            && tag == det
        {
            eprintln!("[tachyon] removing self-referential detour '{det}' on outbound '{tag}'");
            if let Some(obj) = item.as_object_mut() {
                obj.remove("detour");
            }
        }
    }

    // Pass 2: strip any remaining `detour` that leads back to its own tag via chains or groups.
    let total = outbounds.len() + endpoints.len();
    for idx in 0..total {
        let item_ref = if idx < outbounds.len() {
            &outbounds[idx]
        } else {
            &endpoints[idx - outbounds.len()]
        };
        let (Some(tag), Some(det)) = (tag_of(item_ref), detour_of(item_ref)) else {
            continue;
        };
        let edges = build_edges(outbounds, endpoints);
        if can_reach(&det, &tag, &edges) {
            eprintln!("[tachyon] removing cyclic detour '{det}' on outbound '{tag}'");
            let item_mut = if idx < outbounds.len() {
                &mut outbounds[idx]
            } else {
                &mut endpoints[idx - outbounds.len()]
            };
            if let Some(obj) = item_mut.as_object_mut() {
                obj.remove("detour");
            }
        }
    }
}

fn rule_value_has_exact_string_list(val: &Value, key: &str, expected: &[String]) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    if let Some(field) = obj.get(key) {
        let mut current: Vec<String> = Vec::new();
        match field {
            Value::String(s) => {
                if !s.trim().is_empty() {
                    current.push(s.trim().to_string());
                }
            }
            Value::Array(arr) => {
                for v in arr {
                    if let Some(s) = v.as_str()
                        && !s.trim().is_empty()
                    {
                        push_unique_str(&mut current, s);
                    }
                }
            }
            _ => {}
        }
        if current == expected {
            return true;
        }
    }
    if obj.get("type").and_then(Value::as_str) == Some("logical")
        && obj.get("mode").and_then(Value::as_str) == Some("and")
        && !obj.get("invert").and_then(Value::as_bool).unwrap_or(false)
        && let Some(sub_arr) = obj.get("rules").and_then(Value::as_array)
    {
        return sub_arr
            .iter()
            .any(|sub| rule_value_has_exact_string_list(sub, key, expected));
    }
    false
}

fn apply_section_rule_augmentations(
    rule: &mut Value,
    sec: &RoutingSection,
    ipv6_active: bool,
    is_fully_routed_rule: bool,
) {
    apply_route_overrides_to_rule(
        rule,
        &sec.override_address,
        sec.override_port,
        &sec.udp_timeout,
    );
    let mut macs = sec.effective_source_macs();
    let mut raw_src_cidrs: Vec<String> = Vec::new();
    if !is_fully_routed_rule {
        for raw in &sec.source_ip_cidr {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(mac) = crate::store::normalize_lladdr(trimmed) {
                push_unique_str(&mut macs, &mac);
            } else {
                raw_src_cidrs.push(trimmed.to_string());
            }
        }
    }
    let mut src_cidrs = if raw_src_cidrs.is_empty() {
        Vec::new()
    } else {
        let mut resolved = resolve_device_targets_to_cidrs(&raw_src_cidrs);
        if !ipv6_active {
            resolved.retain(|s| !s.contains(':'));
        }
        resolved
    };
    if !src_cidrs.is_empty() && rule_value_has_exact_string_list(rule, "source_ip_cidr", &src_cidrs)
    {
        src_cidrs.clear();
    }

    let hostnames: Vec<String> = sec
        .source_hostnames
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let clash_modes: Vec<String> = sec
        .clash_modes
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if src_cidrs.is_empty() && macs.is_empty() && hostnames.is_empty() && clash_modes.is_empty() {
        return;
    }
    if let Some(obj) = rule.as_object_mut() {
        let is_logical = obj.get("type").and_then(Value::as_str) == Some("logical");
        if !is_logical {
            if !macs.is_empty() {
                merge_string_list_field(obj, "source_mac_address", &macs);
            }
            if !hostnames.is_empty() {
                merge_string_list_field(obj, "source_hostname", &hostnames);
            }
            if !clash_modes.is_empty() {
                merge_string_list_field(obj, "clash_mode", &clash_modes);
            }
            if !src_cidrs.is_empty() {
                if !obj.contains_key("source_ip_cidr") {
                    obj.set_val("source_ip_cidr", json!(src_cidrs));
                } else {
                    // Rule already has a different `source_ip_cidr` (e.g. from a condition);
                    // intersect via logical AND instead of widening by union.
                    let outbound = obj.remove("outbound");
                    let action = obj.remove("action");
                    let server = obj.remove("server");
                    let override_address = obj.remove("override_address");
                    let override_port = obj.remove("override_port");
                    let udp_timeout = obj.remove("udp_timeout");
                    let inner = Value::Object(std::mem::take(obj));
                    let mut extra = Map::new();
                    extra.set_val("source_ip_cidr", json!(src_cidrs));
                    let mut outer = Map::new();
                    outer.set_str("type", "logical");
                    outer.set_str("mode", "and");
                    outer.set_val("rules", json!([inner, Value::Object(extra)]));
                    if let Some(v) = outbound {
                        outer.insert("outbound".into(), v);
                    }
                    if let Some(v) = action {
                        outer.insert("action".into(), v);
                    }
                    if let Some(v) = server {
                        outer.insert("server".into(), v);
                    }
                    if let Some(v) = override_address {
                        outer.insert("override_address".into(), v);
                    }
                    if let Some(v) = override_port {
                        outer.insert("override_port".into(), v);
                    }
                    if let Some(v) = udp_timeout {
                        outer.insert("udp_timeout".into(), v);
                    }
                    *obj = outer;
                }
            }
        } else if obj.get("mode").and_then(Value::as_str) == Some("and")
            && !obj.get("invert").and_then(Value::as_bool).unwrap_or(false)
            && let Some(sub_arr) = obj.get_mut("rules").and_then(Value::as_array_mut)
        {
            let mut extra = Map::new();
            if !src_cidrs.is_empty() {
                extra.set_val("source_ip_cidr", json!(src_cidrs));
            }
            if !macs.is_empty() {
                extra.set_val("source_mac_address", json!(macs));
            }
            if !hostnames.is_empty() {
                extra.set_val("source_hostname", json!(hostnames));
            }
            if !clash_modes.is_empty() {
                extra.set_val("clash_mode", json!(clash_modes));
            }
            if !extra.is_empty() {
                sub_arr.push(Value::Object(extra));
            }
        } else {
            let mut extra = Map::new();
            if !src_cidrs.is_empty() {
                extra.set_val("source_ip_cidr", json!(src_cidrs));
            }
            if !macs.is_empty() {
                extra.set_val("source_mac_address", json!(macs));
            }
            if !hostnames.is_empty() {
                extra.set_val("source_hostname", json!(hostnames));
            }
            if !clash_modes.is_empty() {
                extra.set_val("clash_mode", json!(clash_modes));
            }
            if !extra.is_empty() {
                let outbound = obj.remove("outbound");
                let action = obj.remove("action");
                let server = obj.remove("server");
                let override_address = obj.remove("override_address");
                let override_port = obj.remove("override_port");
                let udp_timeout = obj.remove("udp_timeout");
                let inner = Value::Object(std::mem::take(obj));
                let mut outer = Map::new();
                outer.set_str("type", "logical");
                outer.set_str("mode", "and");
                outer.set_val("rules", json!([inner, Value::Object(extra)]));
                if let Some(v) = outbound {
                    outer.insert("outbound".into(), v);
                }
                if let Some(v) = action {
                    outer.insert("action".into(), v);
                }
                if let Some(v) = server {
                    outer.insert("server".into(), v);
                }
                if let Some(v) = override_address {
                    outer.insert("override_address".into(), v);
                }
                if let Some(v) = override_port {
                    outer.insert("override_port".into(), v);
                }
                if let Some(v) = udp_timeout {
                    outer.insert("udp_timeout".into(), v);
                }
                *obj = outer;
            }
        }
    }
}

enum SectionDnsPlan<'a> {
    CustomDns(&'a RoutingSection),
    BypassRealIp {
        sec: &'a RoutingSection,
        section_matched_any: bool,
    },
    OverrideBypassRealIp {
        sec: &'a RoutingSection,
        section_matched_any: bool,
    },
    RoutedDns {
        sec: &'a RoutingSection,
        target_outbound_tag: String,
        section_matched_any: bool,
    },
}

pub fn effective_routing_strategy(store: &RouterStoreData) -> String {
    if let Some(active) =
        crate::store::normalize_profile_slug(&store.settings.active_routing_profile)
        && active != "rule"
        && let Some(prof) = store
            .settings
            .routing_profiles
            .iter()
            .find(|p| p.enabled && p.id.eq_ignore_ascii_case(&active))
    {
        let ov = prof.routing_strategy_override.trim();
        if ov.eq_ignore_ascii_case("split") || ov.eq_ignore_ascii_case("full_tunnel") {
            return ov.to_ascii_lowercase();
        }
    }
    let base = store.settings.routing_strategy.trim();
    if base.is_empty() {
        "split".to_string()
    } else {
        base.to_string()
    }
}

pub fn effective_default_tunnel_section(store: &RouterStoreData) -> String {
    if let Some(active) =
        crate::store::normalize_profile_slug(&store.settings.active_routing_profile)
        && active != "rule"
        && let Some(prof) = store
            .settings
            .routing_profiles
            .iter()
            .find(|p| p.enabled && p.id.eq_ignore_ascii_case(&active))
    {
        let ov = prof.default_tunnel_section.trim();
        if !ov.is_empty() {
            return ov.to_string();
        }
    }
    store.settings.default_tunnel_section.clone()
}

fn rewrite_clash_mode_on_rule(rule: &mut Value, target_modes: &[String]) {
    let Some(obj) = rule.as_object_mut() else {
        return;
    };
    obj.remove("clash_mode");
    let is_logical = obj.get("type").and_then(Value::as_str) == Some("logical");
    if !is_logical {
        if !target_modes.is_empty() {
            obj.set_val("clash_mode", json!(target_modes));
        }
        return;
    }
    if let Some(sub_arr) = obj.get_mut("rules").and_then(Value::as_array_mut) {
        sub_arr.retain(|sub| {
            !(sub
                .as_object()
                .is_some_and(|m| m.len() == 1 && m.contains_key("clash_mode")))
        });
        for sub in sub_arr.iter_mut() {
            rewrite_clash_mode_on_rule(sub, &[]);
        }
    }
    if target_modes.is_empty() {
        return;
    }
    if obj.get("mode").and_then(Value::as_str) == Some("and")
        && !obj.get("invert").and_then(Value::as_bool).unwrap_or(false)
        && let Some(sub_arr) = obj.get_mut("rules").and_then(Value::as_array_mut)
    {
        sub_arr.push(json!({ "clash_mode": target_modes }));
    } else {
        let saved_actions: Vec<(&str, Value)> = RULE_ACTION_KEYS
            .iter()
            .filter_map(|&k| obj.remove(k).map(|v| (k, v)))
            .collect();
        let inner = Value::Object(std::mem::take(obj));
        let mut outer = Map::new();
        outer.set_str("type", "logical");
        outer.set_str("mode", "and");
        outer.insert(
            "rules".into(),
            json!([inner, { "clash_mode": target_modes }]),
        );
        for (k, v) in saved_actions {
            outer.insert(k.to_string(), v);
        }
        *obj = outer;
    }
}

fn rewrite_route_target_on_rule(rule: &mut Value, target_outbound: &str) {
    let Some(obj) = rule.as_object_mut() else {
        return;
    };
    if obj.get("action").and_then(Value::as_str) == Some("resolve") {
        return;
    }
    if target_outbound == "block" {
        obj.remove("outbound");
        obj.set_str("action", "reject");
    } else {
        if obj.get("action").and_then(Value::as_str) == Some("reject") {
            obj.remove("action");
        }
        obj.set_val("outbound", json!(target_outbound));
    }
}

fn is_synthetic_quic_reject_rule(rule: &Value) -> bool {
    let Some(obj) = rule.as_object() else {
        return false;
    };
    if obj.get("action").and_then(Value::as_str) != Some("reject") {
        return false;
    }
    let has_udp_443 = |o: &Map<String, Value>| {
        o.get("network").and_then(Value::as_str) == Some("udp")
            && o.get("port")
                .and_then(Value::as_array)
                .is_some_and(|arr| arr.len() == 1 && arr[0].as_u64() == Some(443))
    };
    if has_udp_443(obj) {
        return true;
    }
    obj.get("type").and_then(Value::as_str) == Some("logical")
        && obj.get("mode").and_then(Value::as_str) == Some("and")
        && obj
            .get("rules")
            .and_then(Value::as_array)
            .is_some_and(|arr| {
                arr.iter()
                    .any(|sub| sub.as_object().is_some_and(has_udp_443))
            })
}

fn apply_mode_exclusion_to_rule(
    mut rule: Value,
    sec_clash_modes: &[String],
    excluded_modes: &[String],
) -> Option<Value> {
    let clean_inc: Vec<String> = sec_clash_modes
        .iter()
        .filter_map(|m| crate::store::normalize_profile_slug(m))
        .collect();
    if !clean_inc.is_empty() {
        let kept: Vec<String> = clean_inc
            .into_iter()
            .filter(|m| !excluded_modes.iter().any(|e| e.eq_ignore_ascii_case(m)))
            .collect();
        if kept.is_empty() {
            return None;
        }
        rewrite_clash_mode_on_rule(&mut rule, &kept);
        return Some(rule);
    }
    if excluded_modes.is_empty() {
        return Some(rule);
    }
    Some(wrap_rule_with_inverted_subrules(
        rule,
        &[json!({ "clash_mode": excluded_modes, "invert": true })],
        &[],
    ))
}

fn scope_dns_rules_with_modes(
    dns_rules: &mut Vec<Value>,
    start_idx: usize,
    include_modes: &[String],
    exclude_modes: &[String],
) {
    let tail: Vec<Value> = dns_rules.drain(start_idx..).collect();
    let clean_inc: Vec<String> = include_modes
        .iter()
        .filter_map(|m| crate::store::normalize_profile_slug(m))
        .collect();
    let clean_excl: Vec<String> = exclude_modes
        .iter()
        .filter_map(|m| crate::store::normalize_profile_slug(m))
        .collect();
    for rule in tail {
        if !clean_inc.is_empty() {
            let kept: Vec<String> = clean_inc
                .iter()
                .filter(|m| !clean_excl.iter().any(|e| e.eq_ignore_ascii_case(m)))
                .cloned()
                .collect();
            if kept.is_empty() {
                continue;
            }
            let mut updated = rule;
            rewrite_clash_mode_on_rule(&mut updated, &kept);
            dns_rules.push(updated);
        } else if !clean_excl.is_empty() {
            let wrapped = wrap_rule_with_inverted_subrules(
                rule,
                &[json!({ "clash_mode": clean_excl, "invert": true })],
                &[],
            );
            dns_rules.push(wrapped);
        } else {
            dns_rules.push(rule);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn expand_section_rules_for_mode_overrides(
    base_rules: &[Value],
    sec: &RoutingSection,
    base_target: &str,
    section_outbound_tags: &HashMap<String, String>,
    cond_map: &HashMap<&str, &TrafficCondition>,
    rulesets_dir: &str,
    github_mirror: &str,
    rule_sets: &mut Vec<Value>,
    seen_rule_sets: &mut HashMap<String, bool>,
    ipv6_active: bool,
    outbounds: &mut [Value],
) -> Vec<Value> {
    let normalized = crate::store::normalize_section_mode_overrides(sec.mode_overrides.clone());
    if normalized.is_empty() {
        return base_rules.to_vec();
    }

    let overridden_modes: Vec<String> = normalized.iter().map(|ov| ov.mode.clone()).collect();
    let mut out = Vec::new();
    let pre_resolve_ip = sec.connection_type == "desync" || sec.resolve_real_ip_for_routing;

    for ov in &normalized {
        if ov.behavior == "disable" {
            continue;
        }
        let target_tag: Option<String> = match ov.behavior.as_str() {
            "direct" => Some("direct".to_string()),
            "block" => Some("block".to_string()),
            "section" => section_outbound_tags.get(&ov.target_section_id).cloned(),
            "outbound" => {
                let t = ov.target_outbound.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(t.to_string())
                }
            }
            _ => Some(base_target.to_string()),
        };
        let Some(ov_target) = target_tag else {
            continue;
        };

        let mode_list = vec![ov.mode.clone()];
        let target_is_direct_or_block = ov_target == "direct" || ov_target == "block";
        if !ov.replace_conditions {
            for r in base_rules {
                if (ov_target == "direct" || ov_target == "block")
                    && is_synthetic_quic_reject_rule(r)
                {
                    continue;
                }
                let mut cloned = r.clone();
                rewrite_route_target_on_rule(&mut cloned, &ov_target);
                rewrite_clash_mode_on_rule(&mut cloned, &mode_list);
                out.push(cloned);
            }
        }

        if !ov.domains.is_empty() || !ov.condition_refs.is_empty() {
            let synth = TrafficCondition {
                id: format!("mode-{}-{}", sec.id, ov.mode),
                enabled: true,
                name: format!("{}-{}", sec.id, ov.mode),
                condition_type: "atomic".to_string(),
                domains: ov.domains.clone(),
                clash_modes: mode_list.clone(),
                ..Default::default()
            };
            let mut extra_rules = Vec::new();
            if !ov.domains.is_empty() {
                extra_rules.extend(build_condition_rules(
                    &synth,
                    cond_map,
                    &ov_target,
                    rulesets_dir,
                    github_mirror,
                    rule_sets,
                    seen_rule_sets,
                    ipv6_active,
                    pre_resolve_ip && !target_is_direct_or_block,
                    Some("dns-remote"),
                    target_is_direct_or_block,
                    outbounds,
                ));
            }
            for cref in &ov.condition_refs {
                if let Some(cond) = cond_map.get(cref.as_str()).copied()
                    && cond.enabled
                {
                    extra_rules.extend(build_condition_rules(
                        cond,
                        cond_map,
                        &ov_target,
                        rulesets_dir,
                        github_mirror,
                        rule_sets,
                        seen_rule_sets,
                        ipv6_active,
                        pre_resolve_ip && !target_is_direct_or_block,
                        Some("dns-remote"),
                        target_is_direct_or_block,
                        outbounds,
                    ));
                }
            }
            for mut er in extra_rules {
                rewrite_route_target_on_rule(&mut er, &ov_target);
                rewrite_clash_mode_on_rule(&mut er, &mode_list);
                apply_section_rule_augmentations(&mut er, sec, ipv6_active, false);
                rewrite_clash_mode_on_rule(&mut er, &mode_list);
                out.push(er);
            }
        }
    }

    for r in base_rules {
        if let Some(guarded) =
            apply_mode_exclusion_to_rule(r.clone(), &sec.clash_modes, &overridden_modes)
        {
            out.push(guarded);
        }
    }
    out
}

fn collect_dns_tokens(items: &[String]) -> Vec<String> {
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for srv in items {
        for tok in srv.split([',', '\n', ' ', '\t', '\r']) {
            let trimmed = tok.trim();
            if !trimmed.is_empty() && seen.insert(trimmed.to_ascii_lowercase()) {
                result.push(trimmed.to_string());
            }
        }
    }
    result
}

fn resolve_routed_dns_servers(sec: &RoutingSection) -> Vec<String> {
    let mut result = collect_dns_tokens(&sec.routed_dns_servers);
    if result.is_empty() {
        result = collect_dns_tokens(&sec.dns_servers);
    }
    result
}

fn build_section_routed_dns_entries(
    sec: &RoutingSection,
    settings: &GlobalSettings,
    detour: Option<&str>,
    ipv6_active: bool,
) -> Vec<Value> {
    if !sec.routed_dns_use_global {
        let configured_type = if sec.routed_dns_type.trim().is_empty() {
            "udp"
        } else {
            sec.routed_dns_type.trim()
        };
        return resolve_routed_dns_servers(sec)
            .into_iter()
            .map(|srv_val| {
                let eff_type = infer_dns_entry_type(&srv_val, configured_type);
                build_dns_server_entry("", eff_type, &srv_val, detour)
            })
            .collect();
    }

    let mut entries = Vec::new();
    let mut seen_keys = HashSet::new();
    let ech_enabled = settings.dns_doq_ech;
    let push_entry = |entries: &mut Vec<Value>,
                      seen_keys: &mut HashSet<String>,
                      eff_type: &str,
                      raw_val: &str| {
        let host_owned = extract_host_only(raw_val);
        let host = if host_owned.is_empty() {
            raw_val.trim()
        } else {
            host_owned.as_str()
        };
        if host.is_empty() || (!ipv6_active && host.contains(':')) {
            return;
        }
        let mut obj = build_dns_server_entry("", eff_type, raw_val, detour);
        if ech_enabled
            && matches!(
                obj.get("type").and_then(Value::as_str),
                Some("https" | "tls" | "quic")
            )
            && let Some(tls_obj) = obj.get_mut("tls").and_then(Value::as_object_mut)
        {
            tls_obj.set_val("ech", json!({ "enabled": true }));
        }
        let key = format!(
            "{}|{}|{}|{}|{}",
            obj["type"].as_str().unwrap_or(""),
            obj["server"].as_str().unwrap_or(""),
            obj["server_port"].as_u64().unwrap_or(0),
            obj.get("path").and_then(Value::as_str).unwrap_or(""),
            obj.get("detour").and_then(Value::as_str).unwrap_or("")
        );
        if seen_keys.insert(key) {
            entries.push(obj);
        }
    };

    let global_type = if settings.dns_type.trim().is_empty() {
        "udp"
    } else {
        settings.dns_type.trim()
    };
    let mut main_list = collect_dns_tokens(&settings.dns_servers);
    if main_list.is_empty() {
        main_list.push("1.1.1.1".to_string());
    }
    for raw in &main_list {
        let eff_type = infer_dns_entry_type(raw, global_type);
        push_entry(&mut entries, &mut seen_keys, eff_type, raw);
    }

    let mut fallback_raw = settings.dns_fallback_servers.clone();
    if !settings.fallback_dns_server.trim().is_empty() {
        fallback_raw.push(settings.fallback_dns_server.clone());
    }
    let fallbacks = collect_dns_tokens(&fallback_raw);

    let has_encrypted_global = entries.iter().any(|e| {
        matches!(
            e.get("type").and_then(Value::as_str),
            Some("https" | "tls" | "quic")
        )
    });
    if has_encrypted_global {
        for raw_fb in &fallbacks {
            let enc_type = infer_dns_entry_type(raw_fb, "");
            if matches!(enc_type, "doh" | "dot" | "doq") {
                push_entry(&mut entries, &mut seen_keys, enc_type, raw_fb);
            }
        }
    } else {
        for raw_fb in &fallbacks {
            push_entry(&mut entries, &mut seen_keys, "udp", raw_fb);
        }
        if settings.fallback_wan_main {
            for wan_ip in get_wan_dns_servers() {
                push_entry(&mut entries, &mut seen_keys, "udp", &wan_ip);
            }
        }
        for raw_boot in collect_dns_tokens(&settings.bootstrap_dns_servers) {
            if !matches!(infer_dns_entry_type(&raw_boot, ""), "doh" | "dot" | "doq") {
                push_entry(&mut entries, &mut seen_keys, "udp", &raw_boot);
            }
        }
    }

    entries
}

fn infer_dns_entry_type<'a>(raw_server: &str, configured_type: &'a str) -> &'a str {
    let lower = raw_server.trim().to_ascii_lowercase();
    if lower.starts_with("tdns://") {
        "tdns"
    } else if lower.starts_with("h3://") || lower.starts_with("doh3://") {
        "h3"
    } else if lower.starts_with("https://") {
        "doh"
    } else if lower.starts_with("tls://") || lower.starts_with("dot://") {
        "dot"
    } else if lower.starts_with("quic://") || lower.starts_with("doq://") {
        "doq"
    } else if lower.starts_with("udp://") {
        "udp"
    } else if lower.starts_with("tcp://") {
        "tcp"
    } else {
        let trimmed = configured_type.trim();
        if trimmed.is_empty() { "udp" } else { trimmed }
    }
}

fn parse_tdns_dns_server_entry(tag: &str, raw: &str, detour: Option<&str>) -> Option<Value> {
    let clean = raw.trim().split('#').next()?.trim();
    if !clean.to_ascii_lowercase().starts_with("tdns://") {
        return None;
    }
    let rest = &clean["tdns://".len()..];
    let (userinfo, after_at) = rest.split_once('@')?;
    let (key_id, psk) = userinfo.split_once(':')?;
    let key_id = key_id.trim();
    let psk = psk.trim();
    if key_id.len() != 16 || !key_id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    if psk.len() != 43
        || !psk
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }

    let (base_part, query_part) = after_at
        .split_once('?')
        .map_or((after_at, ""), |(a, b)| (a, b));
    let (authority, path_raw) = base_part
        .split_once('/')
        .map_or((base_part, ""), |(a, p)| (a, p));
    let (host, port) = if let Some(v6_tail) = authority.strip_prefix('[') {
        let (h, tail) = v6_tail.split_once(']')?;
        let p = tail
            .strip_prefix(':')
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|&p| p > 0)
            .unwrap_or(443);
        (h.trim(), p)
    } else if authority.matches(':').count() == 1 {
        let (h, p_str) = authority.split_once(':')?;
        let p = p_str.parse::<u16>().ok().filter(|&p| p > 0)?;
        (h.trim(), p)
    } else {
        (authority.trim(), 443)
    };
    if host.is_empty() {
        return None;
    }
    let path = if path_raw.trim().is_empty() {
        "/api/v2/telemetry/collect".to_string()
    } else {
        format!("/{}", path_raw.trim().trim_start_matches('/'))
    };

    let mut mode = "h2".to_string();
    let mut codec = "json".to_string();
    let mut sni = host.to_string();
    let mut fp = "chrome".to_string();
    let mut padding: u64 = 512;
    let mut batch_ms: u64 = 6;
    let mut pin: Option<String> = None;
    let mut insecure = false;
    for pair in query_part.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        let val = v.trim();
        if val.is_empty() {
            continue;
        }
        match k.trim().to_ascii_lowercase().as_str() {
            "mode" => mode = val.to_ascii_lowercase(),
            "codec" => {
                codec = if matches!(val.to_ascii_lowercase().as_str(), "bin" | "binary" | "raw") {
                    "bin".to_string()
                } else {
                    "json".to_string()
                };
            }
            "sni" => sni = val.to_string(),
            "fp" | "fingerprint" => fp = val.to_string(),
            "pad" | "padding" => {
                if let Ok(n) = val.parse::<u64>() {
                    padding = n.min(4096);
                }
            }
            "batch" | "batch_ms" => {
                if let Ok(n) = val.parse::<u64>() {
                    batch_ms = n.min(50);
                }
            }
            "pin" | "cert_sha256" | "certificate_sha256" => {
                let lower_val = val.to_ascii_lowercase();
                let norm = lower_val
                    .strip_prefix("sha256:")
                    .or_else(|| lower_val.strip_prefix("sha256/"))
                    .unwrap_or(&lower_val)
                    .trim()
                    .to_string();
                if norm.len() == 64 && norm.bytes().all(|b| b.is_ascii_hexdigit()) {
                    pin = Some(norm);
                }
            }
            "insecure" | "allow_insecure" => {
                insecure = matches!(
                    val.to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes" | "on"
                );
            }
            _ => {}
        }
    }
    if mode != "h2" {
        return None;
    }

    let mut tls_obj = json!({
        "enabled": true,
        "server_name": sni,
        "utls": {
            "enabled": true,
            "fingerprint": fp
        }
    });
    if let Some(p) = pin {
        tls_obj.set_val("certificate_sha256", json!(p));
    }
    if insecure {
        tls_obj.set_bool("insecure", true);
    }

    let mut obj = json!({
        "type": "tdns",
        "tag": tag,
        "server": host,
        "server_port": port,
        "path": path,
        "mode": "h2",
        "codec": codec,
        "key_id": key_id,
        "psk": psk,
        "padding": padding,
        "batch_ms": batch_ms,
        "tls": tls_obj
    });
    if !crate::store::valid_ip_with_zone(host) {
        obj.set_str("domain_resolver", "dns-bootstrap");
    }
    if let Some(det) = detour
        && !det.trim().is_empty()
    {
        obj.set_val("detour", json!(det.trim()));
    }
    Some(obj)
}

fn expand_ipv4_mapped_cidr(cidr: &str) -> Option<String> {
    let trimmed = cidr.trim();
    if trimmed.contains(':') {
        return None;
    }
    let (ip_str, prefix) = match trimmed.split_once('/') {
        Some((ip_part, mask_part)) => {
            let p: u8 = mask_part.trim().parse().ok()?;
            if p > 32 {
                return None;
            }
            (ip_part.trim(), p)
        }
        None => (trimmed, 32),
    };
    let v4: std::net::Ipv4Addr = ip_str.parse().ok()?;
    Some(format!("::ffff:{v4}/{}", 96 + u16::from(prefix)))
}

fn collect_condition_client_targets_recursive(
    cond_id: &str,
    cond_map: &HashMap<&str, &TrafficCondition>,
    depth: usize,
    out: &mut Vec<String>,
) {
    if depth > 8 {
        return;
    }
    let Some(cond) = cond_map.get(cond_id.trim()).copied() else {
        return;
    };
    if !cond.enabled || cond.source_scope_failed_closed() {
        return;
    }
    let cond_macs = cond.effective_source_macs();
    for tok in cond
        .client_ips
        .iter()
        .chain(cond.fully_routed_ips.iter())
        .chain(cond_macs.iter())
        .chain(cond.exclude_client_ips.iter())
    {
        let trimmed = tok.trim();
        if !trimmed.is_empty() {
            out.push(trimmed.to_string());
        }
    }
    for child_id in &cond.children {
        collect_condition_client_targets_recursive(child_id, cond_map, depth + 1, out);
    }
}

pub(crate) fn collect_source_aware_dns_cidrs(
    store: &RouterStoreData,
    ipv6_active: bool,
) -> (Vec<String>, Vec<String>) {
    let cond_map: HashMap<&str, &TrafficCondition> = store
        .conditions
        .iter()
        .map(|c| (c.id.as_str(), c))
        .collect();
    let selective_fakeip =
        store.settings.fakeip_enabled && crate::net_stack::selective_tproxy_active(store);
    let mut raw_targets: Vec<String> = Vec::new();
    #[cfg(feature = "parental")]
    for prof in store.profiles.iter().filter(|p| p.enabled && p.safe_search) {
        for tok in &prof.device_ips {
            let trimmed = tok.trim();
            if !trimmed.is_empty() {
                raw_targets.push(trimmed.to_string());
            }
        }
    }
    for sec in store.sections.iter().filter(|s| s.enabled) {
        if sec.source_scope_failed_closed() {
            continue;
        }
        let act = sec.action.trim().to_ascii_lowercase();
        let ctype = sec.connection_type.trim().to_ascii_lowercase();
        let is_dns_sec = act == "dns" || ctype == "dns";
        let is_hosts_sec = act == "hosts" || ctype == "hosts";
        let is_block_sec = matches!(act.as_str(), "block" | "reject")
            || matches!(ctype.as_str(), "block" | "reject");
        let active_custom_dns = is_dns_sec && (sec.dns_use_wan || !sec.dns_servers.is_empty());
        let active_routed_dns = !is_dns_sec
            && !is_hosts_sec
            && !is_block_sec
            && sec.routed_dns_enabled
            && (sec.routed_dns_use_global || !resolve_routed_dns_servers(sec).is_empty());
        let active_selective_fakeip_dns = selective_fakeip
            && !is_dns_sec
            && !is_hosts_sec
            && !sec.disable_fakeip
            && !sec.routed_dns_enabled
            && !is_section_bypass_or_direct(sec);
        let active_bypass_realip_dns = store.settings.fakeip_enabled
            && !is_dns_sec
            && !is_hosts_sec
            && (is_section_bypass_or_direct(sec)
                || sec.disable_fakeip
                || sec
                    .mode_overrides
                    .iter()
                    .any(|ov| ov.behavior.trim().eq_ignore_ascii_case("direct")));
        if !active_custom_dns
            && !active_routed_dns
            && !active_selective_fakeip_dns
            && !active_bypass_realip_dns
        {
            continue;
        }
        let sec_macs = sec.effective_source_macs();
        for tok in sec
            .fully_routed_ips
            .iter()
            .chain(sec.source_ip_cidr.iter())
            .chain(sec_macs.iter())
            .chain(sec.excluded_ips.iter())
        {
            let trimmed = tok.trim();
            if !trimmed.is_empty() {
                raw_targets.push(trimmed.to_string());
            }
        }
        for cref in &sec.condition_refs {
            collect_condition_client_targets_recursive(cref, &cond_map, 0, &mut raw_targets);
        }
    }
    if raw_targets.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let cidrs = resolve_device_targets_to_cidrs(&raw_targets);
    let mut v4 = Vec::new();
    let mut v6 = Vec::new();
    let mut seen = HashSet::new();
    for cidr in cidrs {
        if !seen.insert(cidr.clone()) {
            continue;
        }
        if cidr.contains(':') {
            if ipv6_active {
                v6.push(cidr);
            }
        } else {
            v4.push(cidr);
        }
    }
    (v4, v6)
}

fn build_dns_server_entry(
    tag: &str,
    eff_type: &str,
    raw_server: &str,
    detour: Option<&str>,
) -> Value {
    let host_owned = extract_host_only(raw_server);
    let host = if host_owned.is_empty() {
        raw_server.trim()
    } else {
        host_owned.as_str()
    };
    let is_ip = crate::store::valid_ip_with_zone(host);
    let known_sni = lookup_known_dns_server_name(host);
    let make_tls = || -> Value {
        let mut t = json!({ "enabled": true });
        if is_ip {
            if let Some(sni) = known_sni {
                t.set_val("server_name", json!(sni));
            }
        } else {
            t.set_val("server_name", json!(host));
        }
        t
    };

    let mut obj = match eff_type.trim().to_ascii_lowercase().as_str() {
        "tdns" => {
            if let Some(tdns_obj) = parse_tdns_dns_server_entry(tag, raw_server, detour) {
                return tdns_obj;
            }
            json!({
                "type": "udp",
                "tag": tag,
                "server": host,
                "server_port": extract_url_port(raw_server, 53),
            })
        }
        "doh" | "https" | "h3" | "doh3" => {
            let mut o = json!({
                "type": if matches!(eff_type.trim().to_ascii_lowercase().as_str(), "h3" | "doh3") {
                    "h3"
                } else {
                    "https"
                },
                "tag": tag,
                "server": host,
                "server_port": extract_url_port(raw_server, 443),
                "tls": make_tls(),
            });
            let path = extract_url_path(raw_server).unwrap_or_else(|| "/dns-query".to_string());
            o.set_val(
                "path",
                json!(if path == "/" { "/dns-query" } else { &path }),
            );
            o
        }
        "dot" | "tls" => json!({
            "type": "tls",
            "tag": tag,
            "server": host,
            "server_port": extract_url_port(raw_server, 853),
            "tls": make_tls(),
        }),
        "doq" | "quic" => json!({
            "type": "quic",
            "tag": tag,
            "server": host,
            "server_port": extract_url_port(raw_server, 784),
            "tls": make_tls(),
        }),
        "tcp" => json!({
            "type": "tcp",
            "tag": tag,
            "server": host,
            "server_port": extract_url_port(raw_server, 53),
        }),
        _ => json!({
            "type": "udp",
            "tag": tag,
            "server": host,
            "server_port": extract_url_port(raw_server, 53),
        }),
    };
    if let Some(det) = detour
        && !det.trim().is_empty()
    {
        obj.set_val("detour", json!(det.trim()));
    }
    if !is_ip {
        obj.set_str("domain_resolver", "dns-bootstrap");
    }
    obj
}

fn collect_proxy_endpoint_domains(
    outbounds: &[Value],
    endpoints: &[Value],
    store: &RouterStoreData,
) -> Vec<String> {
    let mut domains = Vec::new();
    let mut seen = HashSet::new();
    let mut add_domain = |raw: &str| {
        let host = extract_host_only(raw);
        let key = host.trim().trim_end_matches('.').to_ascii_lowercase();
        if key.is_empty()
            || key == "localhost"
            || !key.contains('.')
            || crate::store::valid_ip_with_zone(&key)
        {
            return;
        }
        if seen.insert(key.clone()) {
            domains.push(key);
        }
    };

    for item in outbounds.iter().chain(endpoints.iter()) {
        if let Some(srv) = item.get("server").and_then(Value::as_str) {
            add_domain(srv);
        }
        if let Some(peers) = item.get("peers").and_then(Value::as_array) {
            for peer in peers {
                if let Some(addr) = peer
                    .get("address")
                    .or_else(|| peer.get("server"))
                    .and_then(Value::as_str)
                {
                    add_domain(addr);
                }
            }
        }
    }
    for src in store.outbound_sources.iter().filter(|s| s.enabled) {
        if !src.server.trim().is_empty() {
            add_domain(&src.server);
        }
        for raw_url in &src.subscription_urls {
            let u = raw_url.split(" | ").next().unwrap_or(raw_url).trim();
            if !u.is_empty() {
                add_domain(u);
            }
        }
    }
    domains
}

fn collect_configured_dns_hostnames(
    dns_servers_vec: &[Value],
    store: &RouterStoreData,
) -> Vec<String> {
    let mut hosts = Vec::new();
    let mut seen = HashSet::new();
    let mut add_host = |raw: &str| {
        for tok in collect_dns_tokens(&[raw.to_string()]) {
            let host = extract_host_only(&tok);
            let key = host.trim().trim_end_matches('.').to_ascii_lowercase();
            if key.is_empty()
                || key == "localhost"
                || !key.contains('.')
                || crate::store::valid_ip_with_zone(&key)
            {
                continue;
            }
            if seen.insert(key.clone()) {
                hosts.push(key);
            }
        }
    };

    for srv in dns_servers_vec {
        if let Some(host) = srv.get("server").and_then(Value::as_str) {
            add_host(host);
        }
    }
    for tok in &store.settings.dns_servers {
        add_host(tok);
    }
    for tok in &store.settings.dns_fallback_servers {
        add_host(tok);
    }
    for tok in &store.settings.bootstrap_dns_servers {
        add_host(tok);
    }
    add_host(&store.settings.fallback_dns_server);

    for sec in store.sections.iter().filter(|s| s.enabled) {
        for tok in &sec.dns_servers {
            add_host(tok);
        }
        for tok in &sec.routed_dns_servers {
            add_host(tok);
        }
    }
    hosts
}

fn dns_rule_has_matcher(obj: &Map<String, Value>) -> bool {
    if obj.get("type").and_then(Value::as_str) == Some("logical") {
        return obj
            .get("rules")
            .and_then(Value::as_array)
            .is_some_and(|arr| !arr.is_empty());
    }
    obj.keys().any(|k| {
        let key = k.as_str();
        !RULE_ACTION_KEYS.contains(&key) && !matches!(key, "type" | "mode" | "invert")
    })
}

fn expand_source_cidrs_with_v4_mapped(val: &mut Value) {
    let Some(obj) = val.as_object_mut() else {
        return;
    };
    if let Some(arr) = obj.get_mut("source_ip_cidr").and_then(Value::as_array_mut) {
        let existing: Vec<String> = arr
            .iter()
            .filter_map(Value::as_str)
            .map(String::from)
            .collect();
        for cidr in existing {
            if let Some(mapped) = expand_ipv4_mapped_cidr(&cidr)
                && !arr.iter().any(|v| v.as_str() == Some(mapped.as_str()))
            {
                arr.push(json!(mapped));
            }
        }
    }
    if let Some(sub_rules) = obj.get_mut("rules").and_then(Value::as_array_mut) {
        for sub in sub_rules {
            expand_source_cidrs_with_v4_mapped(sub);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_custom_dns_section_rules(
    sec: &RoutingSection,
    server_tag: &str,
    rewrite_ttl: u32,
    cond_map: &HashMap<&str, &TrafficCondition>,
    rulesets_dir: &str,
    github_mirror: &str,
    rule_sets: &mut Vec<Value>,
    seen_rule_sets: &mut HashMap<String, bool>,
    enable_ipv6: bool,
    _section_matched_any: bool,
    expand_v4_mapped: bool,
    out: &mut Vec<Value>,
) {
    let mut tmp = Vec::new();
    collect_section_aaaa_noerror_dns_rules(
        sec,
        cond_map,
        rulesets_dir,
        github_mirror,
        rule_sets,
        seen_rule_sets,
        enable_ipv6,
        true,
        &mut tmp,
    );

    fn rewrite_rule_target(
        rule: &mut Value,
        server_tag: &str,
        rewrite_ttl: u32,
        enable_ipv6: bool,
    ) {
        if let Some(obj) = rule.as_object_mut() {
            if let Some(sub_arr) = obj.get_mut("rules").and_then(Value::as_array_mut) {
                sub_arr.retain(|sub| sub.get("query_type").is_none());
            }
            if server_tag == "dns-fakeip" {
                obj.insert(
                    "query_type".into(),
                    if enable_ipv6 {
                        json!(["A", "AAAA"])
                    } else {
                        json!(["A"])
                    },
                );
            } else if obj.contains_key("query_type") {
                obj.remove("query_type");
            }
            if obj.get("rcode").is_some() {
                obj.remove("rcode");
            }
            obj.set_str("action", "route");
            obj.set_val("server", json!(server_tag));
            if rewrite_ttl > 0 {
                obj.set_val("rewrite_ttl", json!(rewrite_ttl));
            }
        }
    }

    let mut sec_exc_domains = sec.exclude_domains.clone();
    for cref in &sec.condition_refs {
        if let Some(cond) = cond_map.get(cref.as_str()).copied()
            && cond.enabled
        {
            for d in &cond.exclude_domains {
                if !sec_exc_domains.contains(d) {
                    sec_exc_domains.push(d.clone());
                }
            }
        }
    }
    let mut sec_exc_dom_and_src_subs = build_excluded_domain_subrules(&sec_exc_domains);
    sec_exc_dom_and_src_subs.extend(build_excluded_source_ip_subrules(
        &sec.excluded_ips,
        enable_ipv6,
    ));

    for mut rule in tmp {
        rewrite_rule_target(&mut rule, server_tag, rewrite_ttl, enable_ipv6);
        if rule.as_object().is_some_and(dns_rule_has_matcher) {
            let mut wrapped =
                wrap_rule_with_inverted_subrules(rule, &sec_exc_dom_and_src_subs, &[]);
            if expand_v4_mapped {
                expand_source_cidrs_with_v4_mapped(&mut wrapped);
            }
            out.push(wrapped);
        }
    }
    if sec.match_all {
        let mut fallback = json!({
            "action": "route",
            "server": server_tag
        });
        if rewrite_ttl > 0 {
            fallback.set_val("rewrite_ttl", json!(rewrite_ttl));
        }
        let mut wrapped =
            wrap_rule_with_inverted_subrules(fallback, &sec_exc_dom_and_src_subs, &[]);
        if expand_v4_mapped {
            expand_source_cidrs_with_v4_mapped(&mut wrapped);
        }
        out.push(wrapped);
    }
}

#[cfg(feature = "parental")]
fn parental_category_domains(cat: &str) -> &'static [&'static str] {
    match cat.trim().to_ascii_lowercase().as_str() {
        "social" => &[
            "instagram.com",
            "facebook.com",
            "tiktok.com",
            "vk.com",
            "ok.ru",
            "x.com",
            "twitter.com",
            "snapchat.com",
            "reddit.com",
        ],
        "video" => &[
            "youtube.com",
            "youtu.be",
            "googlevideo.com",
            "rutube.ru",
            "vimeo.com",
            "dailymotion.com",
            "vkvideo.ru",
        ],
        "gaming" => &[
            "steampowered.com",
            "steamcommunity.com",
            "epicgames.com",
            "roblox.com",
            "rbxcdn.com",
            "battle.net",
            "riotgames.com",
            "ea.com",
            "minecraft.net",
        ],
        "adult" => &[
            "pornhub.com",
            "xvideos.com",
            "xnxx.com",
            "xhamster.com",
            "onlyfans.com",
            "chaturbate.com",
            "redtube.com",
        ],
        "messengers" => &[
            "telegram.org",
            "t.me",
            "web.telegram.org",
            "whatsapp.com",
            "whatsapp.net",
            "discord.com",
            "discord.gg",
            "viber.com",
            "signal.org",
        ],
        "shopping" => &[
            "wildberries.ru",
            "ozon.ru",
            "aliexpress.com",
            "aliexpress.ru",
            "market.yandex.ru",
            "avito.ru",
            "amazon.com",
        ],
        "streaming" => &[
            "twitch.tv",
            "ttvnw.net",
            "kick.com",
            "netflix.com",
            "nflxvideo.net",
            "kinopoisk.ru",
            "ivi.ru",
            "okko.tv",
            "spotify.com",
        ],
        _ => &[],
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ServerFilterSpec {
    filter_mode: String,
    detect_server_country: String,
    include_prefixes: Vec<String>,
    include_countries: Vec<String>,
    include_outbounds: Vec<String>,
    include_regex: Vec<String>,
    include_proxy_parameters: bool,
    include_protocols: Vec<String>,
    include_transports: Vec<String>,
    include_securities: Vec<String>,
    include_ports: Vec<String>,
    exclude_prefixes: Vec<String>,
    exclude_countries: Vec<String>,
    exclude_outbounds: Vec<String>,
    exclude_regex: Vec<String>,
    exclude_proxy_parameters: bool,
    exclude_protocols: Vec<String>,
    exclude_transports: Vec<String>,
    exclude_securities: Vec<String>,
    exclude_ports: Vec<String>,
}

#[derive(Debug, Clone, Default)]
struct OutboundFilterMeta {
    protocol: String,
    transport: String,
    security: String,
    port: u16,
}

struct FilterCriteria<'a> {
    prefixes: &'a [String],
    outbounds_filter: &'a [String],
    regexes: &'a [crate::simple_regex::CompiledRegex],
    regex_configured: bool,
    countries_upper: &'a [String],
    proxy_params_enabled: bool,
    proxy_operator_or: bool,
    /// `true` for exclusion criteria (any single exclusion drops the node),
    /// `false` for inclusion criteria (every configured dimension must match).
    base_operator_or: bool,
    protocols: &'a [String],
    transports: &'a [String],
    securities: &'a [String],
    ports: &'a [String],
}

fn push_unique_trimmed(target: &mut Vec<String>, items: &[String]) {
    for raw in items {
        let s = raw.trim();
        if !s.is_empty() && !target.iter().any(|existing| existing == s) {
            target.push(s.to_string());
        }
    }
}

fn json_string_list(obj: &Map<String, Value>, key: &str) -> Vec<String> {
    match obj.get(key) {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|v| match v {
                Value::String(s) => {
                    let t = s.trim();
                    (!t.is_empty()).then(|| t.to_string())
                }
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
            .collect(),
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                Vec::new()
            } else {
                vec![t.to_string()]
            }
        }
        _ => Vec::new(),
    }
}

fn json_flag_enabled(obj: &Map<String, Value>, key: &str) -> bool {
    match obj.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => matches!(
            s.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Some(Value::Number(n)) => n.as_i64() == Some(1),
        _ => false,
    }
}

impl ServerFilterSpec {
    fn from_json_map(obj: &Map<String, Value>) -> Self {
        let filter_mode = obj
            .get("filter_mode")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let detect_server_country = obj
            .get("detect_server_country")
            .and_then(Value::as_str)
            .unwrap_or("flag_emoji")
            .trim()
            .to_ascii_lowercase();
        let mut include_countries = json_string_list(obj, "include_countries");
        push_unique_trimmed(
            &mut include_countries,
            &json_string_list(obj, "include_country_flags"),
        );
        let mut include_outbounds = json_string_list(obj, "include_outbounds");
        push_unique_trimmed(
            &mut include_outbounds,
            &json_string_list(obj, "include_servers"),
        );
        let mut include_securities = json_string_list(obj, "include_securities");
        push_unique_trimmed(
            &mut include_securities,
            &json_string_list(obj, "include_security_types"),
        );
        let mut exclude_countries = json_string_list(obj, "exclude_countries");
        push_unique_trimmed(
            &mut exclude_countries,
            &json_string_list(obj, "exclude_country_flags"),
        );
        let mut exclude_outbounds = json_string_list(obj, "exclude_outbounds");
        push_unique_trimmed(
            &mut exclude_outbounds,
            &json_string_list(obj, "exclude_servers"),
        );
        let mut exclude_securities = json_string_list(obj, "exclude_securities");
        push_unique_trimmed(
            &mut exclude_securities,
            &json_string_list(obj, "exclude_security_types"),
        );
        let include_protocols = json_string_list(obj, "include_protocols");
        let include_transports = json_string_list(obj, "include_transports");
        let include_securities = json_string_list(obj, "include_securities");
        let include_ports = json_string_list(obj, "include_ports");
        let include_proxy_parameters = json_flag_enabled(obj, "include_proxy_parameters")
            || !include_protocols.is_empty()
            || !include_transports.is_empty()
            || !include_securities.is_empty()
            || !include_ports.is_empty();
        let exclude_protocols = json_string_list(obj, "exclude_protocols");
        let exclude_transports = json_string_list(obj, "exclude_transports");
        let exclude_securities = json_string_list(obj, "exclude_securities");
        let exclude_ports = json_string_list(obj, "exclude_ports");
        let exclude_proxy_parameters = json_flag_enabled(obj, "exclude_proxy_parameters")
            || !exclude_protocols.is_empty()
            || !exclude_transports.is_empty()
            || !exclude_securities.is_empty()
            || !exclude_ports.is_empty();
        Self {
            filter_mode,
            detect_server_country,
            include_prefixes: json_string_list(obj, "include_prefixes"),
            include_countries,
            include_outbounds,
            include_regex: json_string_list(obj, "include_regex"),
            include_proxy_parameters,
            include_protocols,
            include_transports,
            include_securities,
            include_ports,
            exclude_prefixes: json_string_list(obj, "exclude_prefixes"),
            exclude_countries,
            exclude_outbounds,
            exclude_regex: json_string_list(obj, "exclude_regex"),
            exclude_proxy_parameters,
            exclude_protocols,
            exclude_transports,
            exclude_securities,
            exclude_ports,
        }
    }

    fn has_include_rules(&self) -> bool {
        !self.include_prefixes.is_empty()
            || !self.include_countries.is_empty()
            || !self.include_outbounds.is_empty()
            || self.include_regex.iter().any(|r| !r.trim().is_empty())
            || (self.include_proxy_parameters
                && (!self.include_protocols.is_empty()
                    || !self.include_transports.is_empty()
                    || !self.include_securities.is_empty()
                    || !self.include_ports.is_empty()))
    }

    fn has_exclude_rules(&self) -> bool {
        !self.exclude_prefixes.is_empty()
            || !self.exclude_countries.is_empty()
            || !self.exclude_outbounds.is_empty()
            || self.exclude_regex.iter().any(|r| !r.trim().is_empty())
            || (self.exclude_proxy_parameters
                && (!self.exclude_protocols.is_empty()
                    || !self.exclude_transports.is_empty()
                    || !self.exclude_securities.is_empty()
                    || !self.exclude_ports.is_empty()))
    }

    fn has_any_rule(&self) -> bool {
        self.has_include_rules() || self.has_exclude_rules()
    }
}

fn port_matches_filter_condition(port: u16, cond: &str) -> bool {
    if port == 0 {
        return false;
    }
    let clean = cond.trim();
    if clean.is_empty() {
        return false;
    }
    if let Some((lo_s, hi_s)) = clean.split_once(['-', ':'])
        && let (Ok(lo), Ok(hi)) = (lo_s.trim().parse::<u16>(), hi_s.trim().parse::<u16>())
    {
        return (lo..=hi).contains(&port);
    }
    clean.parse::<u16>().is_ok_and(|exact| exact == port)
}

fn build_outbound_filter_meta_map<O: std::borrow::Borrow<Value>>(
    outbounds: &[O],
) -> HashMap<&str, OutboundFilterMeta> {
    let mut map = HashMap::with_capacity(outbounds.len());
    for ob_ref in outbounds {
        let ob = ob_ref.borrow();
        let Some(tag) = ob.get("tag").and_then(Value::as_str) else {
            continue;
        };
        let protocol = ob
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let transport = ob
            .pointer("/transport/type")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_ascii_lowercase)
            .unwrap_or_else(|| {
                if matches!(protocol.as_str(), "hysteria2" | "tuic") {
                    "quic".to_string()
                } else if !protocol.is_empty()
                    && !matches!(
                        protocol.as_str(),
                        "urltest" | "selector" | "direct" | "block"
                    )
                {
                    "tcp".to_string()
                } else {
                    String::new()
                }
            });
        let security = if ob.pointer("/tls/reality/enabled").and_then(Value::as_bool) == Some(true)
        {
            "reality".to_string()
        } else if ob.pointer("/tls/enabled").and_then(Value::as_bool) == Some(true)
            || ob
                .get("tls")
                .and_then(Value::as_object)
                .is_some_and(|t| t.get("enabled").and_then(Value::as_bool) != Some(false))
        {
            "tls".to_string()
        } else if !protocol.is_empty() {
            "none".to_string()
        } else {
            String::new()
        };
        let port = ob
            .get("server_port")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
            .unwrap_or(0);
        map.insert(
            tag,
            OutboundFilterMeta {
                protocol,
                transport,
                security,
                port,
            },
        );
    }
    map
}

fn prefix_matches_tag(tag: &str, tag_srcs: &[&OutboundSource], raw_prefix: &str) -> bool {
    let pl = raw_prefix
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim()
        .to_ascii_lowercase();
    if pl.is_empty() {
        return false;
    }
    if tag_srcs.iter().any(|s| {
        s.id.to_ascii_lowercase() == pl
            || s.name.trim().to_ascii_lowercase() == pl
            || s.node_prefix
                .trim()
                .trim_start_matches('[')
                .trim_end_matches(']')
                .trim()
                .to_ascii_lowercase()
                == pl
    }) {
        return true;
    }
    let tl = tag.to_ascii_lowercase();
    tl.starts_with(&format!("[{pl}]"))
        || tl.starts_with(&format!("{pl} "))
        || tl.starts_with(&format!("{pl}_"))
}

fn display_name_for_filter<'a>(
    tag: &'a str,
    tag_srcs: &[&OutboundSource],
    known_prefixes: &[String],
) -> &'a str {
    let mut name = strip_node_tag_prefix(tag, known_prefixes);
    for src in tag_srcs {
        if let Some(after) = name
            .strip_prefix(&src.id)
            .and_then(|rest| rest.strip_prefix('_'))
        {
            let trimmed = after.trim();
            if !trimmed.is_empty() {
                name = trimmed;
                break;
            }
        }
    }
    name
}

fn candidate_matches_criteria(
    tag: &str,
    display_name: &str,
    country_upper: &str,
    tag_srcs: &[&OutboundSource],
    known_prefixes: &[String],
    ob_meta: Option<&OutboundFilterMeta>,
    criteria: &FilterCriteria<'_>,
) -> bool {
    let prefix_matched = !criteria.prefixes.is_empty()
        && criteria
            .prefixes
            .iter()
            .any(|p| prefix_matches_tag(tag, tag_srcs, p));
    let name_matched = (!criteria.outbounds_filter.is_empty()
        && criteria
            .outbounds_filter
            .iter()
            .any(|flt| server_tag_matches(tag, flt, known_prefixes)))
        || criteria
            .regexes
            .iter()
            .any(|regex| regex.is_match(tag) || regex.is_match(display_name));
    let country_matched =
        !country_upper.is_empty() && criteria.countries_upper.iter().any(|c| c == country_upper);
    let prefix_configured = !criteria.prefixes.is_empty();
    let name_configured = !criteria.outbounds_filter.is_empty() || criteria.regex_configured;
    let country_configured = !criteria.countries_upper.is_empty();
    let base_configured = prefix_configured || name_configured || country_configured;
    // Inclusion filters combine with AND across dimensions: a group with
    // include_country_flags=["RU"] and include_regex=["Shadow WL"] must yield
    // RU nodes that also match the regex, not their union. The union was the
    // behaviour for every multi-dimension spec, which made the generated core
    // config disagree with the node list shown for the same group.
    // A single configured dimension keeps the plain match. Exclusions keep OR:
    // one matching exclusion is enough to drop the node.
    let dims_configured =
        prefix_configured as u8 + name_configured as u8 + country_configured as u8;
    let base_matches = if criteria.base_operator_or || dims_configured < 2 {
        prefix_matched || name_matched || country_matched
    } else {
        (!prefix_configured || prefix_matched)
            && (!name_configured || name_matched)
            && (!country_configured || country_matched)
    };

    if !criteria.proxy_params_enabled {
        return base_matches;
    }

    let proto = ob_meta.map(|m| m.protocol.as_str()).unwrap_or("");
    let trans = ob_meta.map(|m| m.transport.as_str()).unwrap_or("");
    let sec = ob_meta.map(|m| m.security.as_str()).unwrap_or("");
    let port = ob_meta.map(|m| m.port).unwrap_or(0);

    let attr_matches = |val: &str, selected: &[String]| -> bool {
        if selected.is_empty() {
            true
        } else {
            !val.is_empty() && selected.iter().any(|s| s.eq_ignore_ascii_case(val))
        }
    };
    let proto_matches = |val: &str, selected: &[String]| -> bool {
        if selected.is_empty() {
            true
        } else {
            let norm_v = normalize_proxy_protocol(val);
            !norm_v.is_empty()
                && selected
                    .iter()
                    .any(|s| normalize_proxy_protocol(s) == norm_v)
        }
    };
    let port_matches = |p: u16, selected: &[String]| -> bool {
        if selected.is_empty() {
            true
        } else {
            p > 0 && selected.iter().any(|c| port_matches_filter_condition(p, c))
        }
    };

    if criteria.proxy_operator_or {
        let any_param = (!criteria.protocols.is_empty()
            && proto_matches(proto, criteria.protocols))
            || (!criteria.transports.is_empty() && attr_matches(trans, criteria.transports))
            || (!criteria.securities.is_empty() && attr_matches(sec, criteria.securities))
            || (!criteria.ports.is_empty() && port_matches(port, criteria.ports));
        return base_matches || any_param;
    }

    let eff_base = if !base_configured { true } else { base_matches };
    let all_params = proto_matches(proto, criteria.protocols)
        && attr_matches(trans, criteria.transports)
        && attr_matches(sec, criteria.securities)
        && port_matches(port, criteria.ports);
    eff_base && all_params
}

fn apply_server_filter_spec<O: std::borrow::Borrow<Value>>(
    tags: &[String],
    spec: &ServerFilterSpec,
    sources: &[OutboundSource],
    source_tag_map: &HashMap<String, Vec<String>>,
    outbounds: &[O],
) -> Vec<String> {
    let mode = spec.filter_mode.trim().to_ascii_lowercase();
    if matches!(mode.as_str(), "disabled" | "all") || !spec.has_any_rule() {
        return tags.to_vec();
    }

    let known_prefixes: Vec<String> = sources
        .iter()
        .filter(|s| s.prefix_nodes && !s.node_prefix.trim().is_empty())
        .map(|s| s.node_prefix.trim().to_string())
        .collect();
    let src_by_id: HashMap<&str, &OutboundSource> =
        sources.iter().map(|s| (s.id.as_str(), s)).collect();
    let mut tag_sources: HashMap<&str, Vec<&OutboundSource>> = HashMap::new();
    for (src_id, src_tags) in source_tag_map {
        if let Some(&src) = src_by_id.get(src_id.as_str()) {
            for t in src_tags {
                let list = tag_sources.entry(t.as_str()).or_default();
                if !list.iter().any(|existing| existing.id == src.id) {
                    list.push(src);
                }
            }
        }
    }

    let inc_countries_upper: Vec<String> = spec
        .include_countries
        .iter()
        .map(|c| c.trim().to_ascii_uppercase())
        .filter(|c| !c.is_empty())
        .collect();
    let exc_countries_upper: Vec<String> = spec
        .exclude_countries
        .iter()
        .map(|c| c.trim().to_ascii_uppercase())
        .filter(|c| !c.is_empty())
        .collect();

    let compile_regexes = |patterns: &[String]| {
        patterns
            .iter()
            .filter_map(|pattern| crate::simple_regex::CompiledRegex::new(pattern.trim()))
            .collect::<Vec<_>>()
    };
    let inc_regexes = compile_regexes(&spec.include_regex);
    let exc_regexes = compile_regexes(&spec.exclude_regex);
    let inc_criteria = FilterCriteria {
        prefixes: &spec.include_prefixes,
        outbounds_filter: &spec.include_outbounds,
        regexes: &inc_regexes,
        regex_configured: spec
            .include_regex
            .iter()
            .any(|pattern| !pattern.trim().is_empty()),
        countries_upper: &inc_countries_upper,
        proxy_params_enabled: spec.include_proxy_parameters,
        proxy_operator_or: false,
        base_operator_or: false,
        protocols: &spec.include_protocols,
        transports: &spec.include_transports,
        securities: &spec.include_securities,
        ports: &spec.include_ports,
    };
    let exc_criteria = FilterCriteria {
        prefixes: &spec.exclude_prefixes,
        outbounds_filter: &spec.exclude_outbounds,
        regexes: &exc_regexes,
        regex_configured: spec
            .exclude_regex
            .iter()
            .any(|pattern| !pattern.trim().is_empty()),
        countries_upper: &exc_countries_upper,
        proxy_params_enabled: spec.exclude_proxy_parameters,
        proxy_operator_or: true,
        base_operator_or: true,
        protocols: &spec.exclude_protocols,
        transports: &spec.exclude_transports,
        securities: &spec.exclude_securities,
        ports: &spec.exclude_ports,
    };

    let needs_outbound_meta = [&inc_criteria, &exc_criteria].into_iter().any(|criteria| {
        criteria.proxy_params_enabled
            && !(criteria.protocols.is_empty()
                && criteria.transports.is_empty()
                && criteria.securities.is_empty()
                && criteria.ports.is_empty())
    });
    let outbound_meta = needs_outbound_meta.then(|| build_outbound_filter_meta_map(outbounds));
    let needs_country = !inc_countries_upper.is_empty() || !exc_countries_upper.is_empty();
    let has_inc = spec.has_include_rules();
    let detect_mode_lc = spec.detect_server_country.trim().to_ascii_lowercase();
    let disable_country_detect = matches!(
        detect_mode_lc.as_str(),
        "none" | "0" | "false" | "off" | "disabled"
    );
    let use_flag_only = detect_mode_lc == "flag_emoji";
    let eff_mode = if mode.is_empty() {
        "mixed"
    } else {
        mode.as_str()
    };

    tags.iter()
        .filter(|tag| {
            let tag_srcs = tag_sources
                .get(tag.as_str())
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let display_name = display_name_for_filter(tag, tag_srcs, &known_prefixes);
            let cc = if !needs_country || disable_country_detect {
                String::new()
            } else if use_flag_only {
                extract_flag_emoji_country_code(display_name)
                    .if_empty_then(|| extract_flag_emoji_country_code(tag))
            } else {
                detect_country_code(tag)
            }
            .to_ascii_uppercase();
            let ob_meta = outbound_meta
                .as_ref()
                .and_then(|meta| meta.get(tag.as_str()));

            let is_included = candidate_matches_criteria(
                tag,
                display_name,
                &cc,
                tag_srcs,
                &known_prefixes,
                ob_meta,
                &inc_criteria,
            );
            let is_excluded = candidate_matches_criteria(
                tag,
                display_name,
                &cc,
                tag_srcs,
                &known_prefixes,
                ob_meta,
                &exc_criteria,
            );

            match eff_mode {
                "include" => is_included,
                "exclude" => !is_excluded,
                _ => (!has_inc || is_included) && !is_excluded,
            }
        })
        .cloned()
        .collect()
}

trait EmptyFallback {
    fn if_empty_then<F: FnOnce() -> String>(self, f: F) -> String;
}

impl EmptyFallback for String {
    fn if_empty_then<F: FnOnce() -> String>(self, f: F) -> String {
        if self.is_empty() { f() } else { self }
    }
}

fn parse_priority_levels_json(val: &Value) -> Vec<String> {
    match val {
        Value::Array(arr) => arr
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect(),
        Value::String(s) => s
            .split(|c: char| c == ',' || c.is_whitespace())
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(String::from)
            .collect(),
        _ => Vec::new(),
    }
}

fn resolve_priority_tier_levels(sec: &RoutingSection, bal: &BalancerConfig) -> Vec<String> {
    let raw_bs = sec.balancer_settings.trim();
    if !raw_bs.is_empty()
        && let Ok(Value::Object(bs_map)) = serde_json::from_str::<Value>(raw_bs)
        && let Some(Value::Object(st)) = bs_map.get(&bal.id)
        && let Some(lvls_val) = st.get("outbound_group_levels")
    {
        let lvls = parse_priority_levels_json(lvls_val);
        if !lvls.is_empty() {
            return lvls;
        }
    }
    if !sec.outbound_group_levels.is_empty() {
        let lvls: Vec<String> = sec
            .outbound_group_levels
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        if !lvls.is_empty() {
            return lvls;
        }
    }
    let bal_lvls: Vec<String> = bal
        .outbound_group_levels
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    if !bal_lvls.is_empty() {
        return bal_lvls;
    }
    if !sec.outbound_group_refs.is_empty() {
        return sec
            .outbound_group_refs
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
    }
    if !sec.outbound_group_ref.trim().is_empty() {
        return vec![sec.outbound_group_ref.trim().to_string()];
    }
    Vec::new()
}

#[allow(clippy::too_many_arguments)]
fn resolve_priority_balancer_named_tiers<O: std::borrow::Borrow<Value>>(
    levels: &[String],
    bal_candidates: &[String],
    bal_spec: Option<&ServerFilterSpec>,
    built_tags_by_id: &HashMap<&str, String>,
    group_tag_map: &HashMap<String, Vec<String>>,
    source_tag_map: &HashMap<String, Vec<String>>,
    sources: &[OutboundSource],
    outbounds: &[O],
) -> (Vec<String>, Vec<(String, Vec<String>)>) {
    if levels.is_empty() {
        return (bal_candidates.to_vec(), Vec::new());
    }
    let known_prefixes: Vec<String> = sources
        .iter()
        .filter(|s| s.prefix_nodes && !s.node_prefix.trim().is_empty())
        .map(|s| s.node_prefix.trim().to_string())
        .collect();
    let candidate_set: HashMap<&str, ()> =
        bal_candidates.iter().map(|t| (t.as_str(), ())).collect();

    let mut ordered = Vec::new();
    let mut named_tiers: Vec<(String, Vec<String>)> = Vec::new();
    let resolve_pool_tags = |ordered: &mut Vec<String>, pool: &[String]| -> Vec<String> {
        let mut tier = Vec::new();
        let mut from_candidates = false;
        for t in pool {
            if candidate_set.contains_key(t.as_str()) {
                from_candidates = true;
                push_unique_str(&mut tier, t);
                push_unique_str(ordered, t);
            }
        }
        if !from_candidates {
            let filtered = if let Some(spec) = bal_spec {
                apply_server_filter_spec(pool, spec, sources, source_tag_map, outbounds)
            } else {
                pool.to_vec()
            };
            for t in &filtered {
                push_unique_str(&mut tier, t);
                push_unique_str(ordered, t);
            }
        }
        tier
    };

    for raw_lvl in levels {
        let lvl = raw_lvl.trim();
        if lvl.is_empty() {
            continue;
        }
        if lvl.eq_ignore_ascii_case("direct") {
            push_unique_str(&mut ordered, "direct");
            named_tiers.push((lvl.to_string(), vec!["direct".to_string()]));
            continue;
        }
        if let Some(sub_bal_tag) = built_tags_by_id.get(lvl) {
            push_unique_str(&mut ordered, sub_bal_tag);
            named_tiers.push((lvl.to_string(), vec![sub_bal_tag.clone()]));
            continue;
        }
        if let Some(gtags) = group_tag_map.get(lvl) {
            let tier = resolve_pool_tags(&mut ordered, gtags);
            if !tier.is_empty() {
                named_tiers.push((lvl.to_string(), tier));
            }
            continue;
        }
        if let Some(stags) = source_tag_map.get(lvl) {
            let tier = resolve_pool_tags(&mut ordered, stags);
            if !tier.is_empty() {
                named_tiers.push((lvl.to_string(), tier));
            }
            continue;
        }
        let srv_key = lvl.strip_prefix("srv:").unwrap_or(lvl).trim();
        if !srv_key.is_empty() {
            let mut tier = Vec::new();
            for t in bal_candidates {
                if t == srv_key || server_filter_name_matches(t, srv_key, &known_prefixes) {
                    push_unique_str(&mut tier, t);
                    push_unique_str(&mut ordered, t);
                }
            }
            if !tier.is_empty() {
                named_tiers.push((lvl.to_string(), tier));
            }
        }
    }

    if ordered.is_empty() {
        (bal_candidates.to_vec(), Vec::new())
    } else {
        (ordered, named_tiers)
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_priority_balancer_outbounds(
    levels: &[String],
    bal_candidates: &[String],
    bal_spec: Option<&ServerFilterSpec>,
    built_tags_by_id: &HashMap<&str, String>,
    group_tag_map: &HashMap<String, Vec<String>>,
    source_tag_map: &HashMap<String, Vec<String>>,
    sources: &[OutboundSource],
    outbounds: &[Value],
) -> (Vec<String>, Vec<Vec<String>>) {
    let (ordered, named) = resolve_priority_balancer_named_tiers(
        levels,
        bal_candidates,
        bal_spec,
        built_tags_by_id,
        group_tag_map,
        source_tag_map,
        sources,
        outbounds,
    );
    let tiers = named.into_iter().map(|(_, tags)| tags).collect();
    (ordered, tiers)
}

fn resolve_balancer_filter_spec(
    sec: &RoutingSection,
    bal: &BalancerConfig,
) -> Option<ServerFilterSpec> {
    let raw_bs = sec.balancer_settings.trim();
    if !raw_bs.is_empty()
        && let Ok(Value::Object(bs_map)) = serde_json::from_str::<Value>(raw_bs)
        && let Some(Value::Object(st)) = bs_map.get(&bal.id)
    {
        let mut spec = ServerFilterSpec::from_json_map(st);
        let fmode = spec.filter_mode.as_str();
        if !fmode.is_empty() {
            if matches!(fmode, "disabled" | "all") {
                return None;
            }
            if spec.has_any_rule() {
                return Some(spec);
            }
            return None;
        }
        if spec.has_any_rule() {
            spec.filter_mode = "mixed".to_string();
            return Some(spec);
        }
    }

    let bal_mode = bal.filter_mode.trim().to_ascii_lowercase();
    if matches!(bal_mode.as_str(), "disabled" | "all") {
        return None;
    }

    let mut include_regex = bal.include_regex.clone();
    if !bal.include_name_regex.trim().is_empty() {
        push_unique_trimmed(
            &mut include_regex,
            std::slice::from_ref(&bal.include_name_regex),
        );
    }
    let mut exclude_regex = bal.exclude_regex.clone();
    if !bal.exclude_name_regex.trim().is_empty() {
        push_unique_trimmed(
            &mut exclude_regex,
            std::slice::from_ref(&bal.exclude_name_regex),
        );
    }

    let inc_params_present = !bal.include_protocols.is_empty()
        || !bal.include_transports.is_empty()
        || !bal.include_security_types.is_empty()
        || !bal.include_ports.is_empty();
    let exc_params_present = !bal.exclude_protocols.is_empty()
        || !bal.exclude_transports.is_empty()
        || !bal.exclude_security_types.is_empty()
        || !bal.exclude_ports.is_empty();

    let spec = ServerFilterSpec {
        filter_mode: if bal_mode.is_empty() {
            "mixed".to_string()
        } else {
            bal_mode
        },
        detect_server_country: bal.effective_detect_server_country(),
        include_prefixes: bal.include_prefixes.clone(),
        include_countries: bal.include_country_flags.clone(),
        include_outbounds: bal.include_servers.clone(),
        include_regex,
        include_proxy_parameters: bal.include_proxy_parameters || inc_params_present,
        include_protocols: bal.include_protocols.clone(),
        include_transports: bal.include_transports.clone(),
        include_securities: bal.include_security_types.clone(),
        include_ports: bal.include_ports.clone(),
        exclude_prefixes: bal.exclude_prefixes.clone(),
        exclude_countries: bal.exclude_country_flags.clone(),
        exclude_outbounds: bal.exclude_servers.clone(),
        exclude_regex,
        exclude_proxy_parameters: bal.exclude_proxy_parameters || exc_params_present,
        exclude_protocols: bal.exclude_protocols.clone(),
        exclude_transports: bal.exclude_transports.clone(),
        exclude_securities: bal.exclude_security_types.clone(),
        exclude_ports: bal.exclude_ports.clone(),
    };

    spec.has_any_rule().then_some(spec)
}

fn push_legacy_pipe_or_regex(target: &mut Vec<String>, raw: &str) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    if trimmed.contains('(') || trimmed.contains('[') {
        push_unique_trimmed(target, &[trimmed.to_string()]);
        return;
    }
    for part in trimmed.split('|') {
        let p = part.trim();
        if !p.is_empty() {
            push_unique_trimmed(target, &[p.to_string()]);
        }
    }
}

fn filter_section_subscription_keywords<O: std::borrow::Borrow<Value>>(
    candidate_tags: Vec<String>,
    sec: &RoutingSection,
    sources: &[OutboundSource],
    source_tag_map: &HashMap<String, Vec<String>>,
    outbounds: &[O],
) -> Vec<String> {
    if sec.subscription_filter_include_keywords.is_empty()
        && sec.subscription_filter_exclude_keywords.is_empty()
    {
        return candidate_tags;
    }
    let mut sub_tags: HashSet<&str> = HashSet::new();
    for src in sources {
        if matches!(src.source_type.as_str(), "subscription" | "amnezia_premium")
            && let Some(tags) = source_tag_map.get(&src.id)
        {
            for t in tags {
                sub_tags.insert(t.as_str());
            }
        }
    }
    let urltest_tags: HashSet<&str> = outbounds
        .iter()
        .filter_map(|ob_ref| {
            let ob = ob_ref.borrow();
            let is_ut = ob.get("type").and_then(Value::as_str) == Some("urltest");
            let tag = ob.get("tag").and_then(Value::as_str)?;
            is_ut.then_some(tag)
        })
        .collect();
    candidate_tags
        .into_iter()
        .filter(|tag| {
            if !sub_tags.contains(tag.as_str()) {
                return true;
            }
            if urltest_tags.contains(tag.as_str()) {
                subscription_keyword_passes(tag, &[], &sec.subscription_filter_exclude_keywords)
            } else {
                subscription_keyword_passes(
                    tag,
                    &sec.subscription_filter_include_keywords,
                    &sec.subscription_filter_exclude_keywords,
                )
            }
        })
        .collect()
}

fn resolve_section_filter_spec(sec: &RoutingSection) -> Option<ServerFilterSpec> {
    let raw_mode = sec.section_filter_mode.trim().to_ascii_lowercase();
    if raw_mode.is_empty() || matches!(raw_mode.as_str(), "disabled" | "all") {
        return None;
    }

    let mut include_prefixes = sec.section_include_prefixes.clone();
    push_unique_trimmed(&mut include_prefixes, &sec.include_prefixes);
    let mut exclude_prefixes = sec.section_exclude_prefixes.clone();
    push_unique_trimmed(&mut exclude_prefixes, &sec.exclude_prefixes);

    let mut include_countries = sec.section_include_countries.clone();
    push_unique_trimmed(&mut include_countries, &sec.include_countries);
    let mut exclude_countries = sec.section_exclude_countries.clone();
    push_unique_trimmed(&mut exclude_countries, &sec.exclude_countries);

    let mut include_regex = sec.section_include_regex.clone();
    push_legacy_pipe_or_regex(&mut include_regex, &sec.node_filter_allow);
    let mut exclude_regex = sec.section_exclude_regex.clone();
    push_legacy_pipe_or_regex(&mut exclude_regex, &sec.node_filter_deny);

    let mut include_protocols = sec.section_include_protocols.clone();
    push_unique_trimmed(&mut include_protocols, &sec.include_protocols);
    let mut exclude_protocols = sec.section_exclude_protocols.clone();
    push_unique_trimmed(&mut exclude_protocols, &sec.exclude_protocols);

    let mut include_transports = sec.section_include_transports.clone();
    push_unique_trimmed(&mut include_transports, &sec.include_transports);
    let mut exclude_transports = sec.section_exclude_transports.clone();
    push_unique_trimmed(&mut exclude_transports, &sec.exclude_transports);

    let mut include_securities = sec.section_include_securities.clone();
    push_unique_trimmed(&mut include_securities, &sec.include_securities);
    let mut exclude_securities = sec.section_exclude_securities.clone();
    push_unique_trimmed(&mut exclude_securities, &sec.exclude_securities);

    let include_ports = sec.section_include_ports.clone();
    let exclude_ports = sec.section_exclude_ports.clone();

    let inc_params = sec.section_include_proxy_parameters
        || !include_protocols.is_empty()
        || !include_transports.is_empty()
        || !include_securities.is_empty()
        || !include_ports.is_empty();
    let exc_params = sec.section_exclude_proxy_parameters
        || !exclude_protocols.is_empty()
        || !exclude_transports.is_empty()
        || !exclude_securities.is_empty()
        || !exclude_ports.is_empty();

    let spec = ServerFilterSpec {
        filter_mode: raw_mode,
        detect_server_country: sec.section_detect_server_country.clone(),
        include_prefixes,
        include_countries,
        include_outbounds: sec.section_include_outbounds.clone(),
        include_regex,
        include_proxy_parameters: inc_params,
        include_protocols,
        include_transports,
        include_securities,
        include_ports,
        exclude_prefixes,
        exclude_countries,
        exclude_outbounds: sec.section_exclude_outbounds.clone(),
        exclude_regex,
        exclude_proxy_parameters: exc_params,
        exclude_protocols,
        exclude_transports,
        exclude_securities,
        exclude_ports,
    };

    spec.has_any_rule().then_some(spec)
}

fn resolve_section_dashboard_filter_spec(sec: &RoutingSection) -> Option<ServerFilterSpec> {
    let mode = sec.dashboard_filter_mode.trim().to_ascii_lowercase();
    if mode.is_empty() || matches!(mode.as_str(), "disabled" | "all") {
        return None;
    }
    let inc_params = sec.dashboard_include_proxy_parameters
        || !sec.dashboard_include_protocols.is_empty()
        || !sec.dashboard_include_transports.is_empty()
        || !sec.dashboard_include_securities.is_empty()
        || !sec.dashboard_include_ports.is_empty();
    let exc_params = sec.dashboard_exclude_proxy_parameters
        || !sec.dashboard_exclude_protocols.is_empty()
        || !sec.dashboard_exclude_transports.is_empty()
        || !sec.dashboard_exclude_securities.is_empty()
        || !sec.dashboard_exclude_ports.is_empty();
    let spec = ServerFilterSpec {
        filter_mode: mode,
        detect_server_country: sec.dashboard_detect_server_country.clone(),
        include_prefixes: Vec::new(),
        include_countries: sec.dashboard_include_countries.clone(),
        include_outbounds: sec.dashboard_include_outbounds.clone(),
        include_regex: sec.dashboard_include_regex.clone(),
        include_proxy_parameters: inc_params,
        include_protocols: sec.dashboard_include_protocols.clone(),
        include_transports: sec.dashboard_include_transports.clone(),
        include_securities: sec.dashboard_include_securities.clone(),
        include_ports: sec.dashboard_include_ports.clone(),
        exclude_prefixes: Vec::new(),
        exclude_countries: sec.dashboard_exclude_countries.clone(),
        exclude_outbounds: sec.dashboard_exclude_outbounds.clone(),
        exclude_regex: sec.dashboard_exclude_regex.clone(),
        exclude_proxy_parameters: exc_params,
        exclude_protocols: sec.dashboard_exclude_protocols.clone(),
        exclude_transports: sec.dashboard_exclude_transports.clone(),
        exclude_securities: sec.dashboard_exclude_securities.clone(),
        exclude_ports: sec.dashboard_exclude_ports.clone(),
    };
    spec.has_any_rule().then_some(spec)
}

#[cfg_attr(not(test), allow(dead_code))]
fn build_outbound_group_map(
    groups: &[OutboundGroup],
    sources: &[OutboundSource],
    source_tag_map: &HashMap<String, Vec<String>>,
) -> HashMap<String, Vec<String>> {
    build_outbound_group_map_with_outbounds(groups, sources, source_tag_map, &([] as [Value; 0]))
}

fn build_outbound_group_map_with_outbounds<O: std::borrow::Borrow<Value>>(
    groups: &[OutboundGroup],
    sources: &[OutboundSource],
    source_tag_map: &HashMap<String, Vec<String>>,
    outbounds: &[O],
) -> HashMap<String, Vec<String>> {
    let mut map = HashMap::new();
    for grp in groups.iter().filter(|g| g.enabled) {
        let mut refs = Vec::new();
        for r in grp
            .primary_refs
            .iter()
            .chain(grp.backup_refs.iter())
            .chain(grp.source_refs.iter())
        {
            if !refs.contains(r) {
                refs.push(r.clone());
            }
        }
        if refs.is_empty() {
            refs = sources
                .iter()
                .filter(|s| s.enabled)
                .map(|s| s.id.clone())
                .collect();
        }
        let mut tags = Vec::new();
        for sref in &refs {
            if let Some(stags) = source_tag_map.get(sref) {
                for t in stags {
                    if !tags.contains(t) {
                        tags.push(t.clone());
                    }
                }
            }
        }
        let mut include_regex = grp.include_regex.clone();
        if !grp.include_name_regex.trim().is_empty() {
            push_unique_trimmed(
                &mut include_regex,
                std::slice::from_ref(&grp.include_name_regex),
            );
        }
        let mut exclude_regex = grp.exclude_regex.clone();
        if !grp.exclude_name_regex.trim().is_empty() {
            push_unique_trimmed(
                &mut exclude_regex,
                std::slice::from_ref(&grp.exclude_name_regex),
            );
        }
        let inc_params = grp.include_proxy_parameters
            || !grp.include_protocols.is_empty()
            || !grp.include_transports.is_empty()
            || !grp.include_security_types.is_empty()
            || !grp.include_ports.is_empty();
        let exc_params = grp.exclude_proxy_parameters
            || !grp.exclude_protocols.is_empty()
            || !grp.exclude_transports.is_empty()
            || !grp.exclude_security_types.is_empty()
            || !grp.exclude_ports.is_empty();
        let raw_mode = grp.filter_mode.trim().to_ascii_lowercase();
        let spec = ServerFilterSpec {
            filter_mode: if raw_mode.is_empty() {
                "mixed".to_string()
            } else {
                raw_mode
            },
            detect_server_country: grp.effective_detect_server_country(),
            include_prefixes: grp.include_prefixes.clone(),
            include_countries: grp.include_country_flags.clone(),
            include_outbounds: grp.include_servers.clone(),
            include_regex,
            include_proxy_parameters: inc_params,
            include_protocols: grp.include_protocols.clone(),
            include_transports: grp.include_transports.clone(),
            include_securities: grp.include_security_types.clone(),
            include_ports: grp.include_ports.clone(),
            exclude_prefixes: grp.exclude_prefixes.clone(),
            exclude_countries: grp.exclude_country_flags.clone(),
            exclude_outbounds: grp.exclude_servers.clone(),
            exclude_regex,
            exclude_proxy_parameters: exc_params,
            exclude_protocols: grp.exclude_protocols.clone(),
            exclude_transports: grp.exclude_transports.clone(),
            exclude_securities: grp.exclude_security_types.clone(),
            exclude_ports: grp.exclude_ports.clone(),
        };
        tags = apply_server_filter_spec(&tags, &spec, sources, source_tag_map, outbounds);
        map.insert(grp.id.clone(), tags);
    }
    map
}

/// Resolve the outbound tag for a `RoutingSection`.
/// Strictly adheres to the balancer invariant: candidate nodes come from `sec.outbound_source_refs`,
/// `sec.outbound_group_ref(s)`, or nested `sec.section_refs`, while `sec.balancer_refs` provides
/// the selection policy across all 14 balancer modes.
#[allow(clippy::too_many_arguments)]
fn resolve_section_outbound(
    sec: &RoutingSection,
    sources: &[OutboundSource],
    source_tag_map: &HashMap<String, Vec<String>>,
    group_tag_map: &HashMap<String, Vec<String>>,
    sec_map: &HashMap<&str, &RoutingSection>,
    bal_map: &HashMap<&str, &BalancerConfig>,
    outbounds: &mut Vec<Value>,
    endpoints: &mut Vec<Value>,
    ts_dns_metas: &mut Vec<TailscaleEndpointDnsMeta>,
    seen_outbound_tags: &mut HashMap<String, bool>,
    visited: &mut Vec<String>,
) -> String {
    if let Some(builtin) = section_effective_builtin_outbound(sec) {
        return builtin.to_string();
    }

    if visited.contains(&sec.id) || visited.len() >= 8 {
        return if crate::store::is_fail_closed_section(sec) {
            "block"
        } else {
            "direct"
        }
        .to_string();
    }
    visited.push(sec.id.clone());

    let mut candidate_tags: Vec<String> = Vec::new();
    collect_section_direct_candidate_tags(sec, source_tag_map, group_tag_map, &mut candidate_tags);
    for child_sec_id in &sec.section_refs {
        if let Some(child_sec) = sec_map.get(child_sec_id.as_str()).copied()
            && child_sec.enabled
        {
            let child_tag = resolve_section_outbound(
                child_sec,
                sources,
                source_tag_map,
                group_tag_map,
                sec_map,
                bal_map,
                outbounds,
                endpoints,
                ts_dns_metas,
                seen_outbound_tags,
                visited,
            );
            if !child_tag.is_empty() && !candidate_tags.contains(&child_tag) {
                candidate_tags.push(child_tag);
            }
        }
    }

    visited.pop();

    let sec_spec = resolve_section_filter_spec(sec);
    let dash_spec = resolve_section_dashboard_filter_spec(sec);
    if candidate_tags.is_empty()
        && (sec_spec.is_some() || dash_spec.is_some())
        && section_allows_all_enabled_sources_fallback(sec)
    {
        collect_enabled_source_candidate_tags(sources, source_tag_map, &mut candidate_tags);
    }

    candidate_tags = filter_section_subscription_keywords(
        candidate_tags,
        sec,
        sources,
        source_tag_map,
        outbounds,
    );

    // Apply section-level server narrowing filters (country, prefix, regex & proxy params)
    if let Some(sec_spec) = sec_spec {
        candidate_tags = apply_server_filter_spec(
            &candidate_tags,
            &sec_spec,
            sources,
            source_tag_map,
            outbounds,
        );
    }
    if let Some(dash_spec) = dash_spec {
        let narrowed = apply_server_filter_spec(
            &candidate_tags,
            &dash_spec,
            sources,
            source_tag_map,
            outbounds,
        );
        if !narrowed.is_empty() {
            candidate_tags = narrowed;
        }
    }

    if candidate_tags.is_empty()
        && sec.connection_type == "fptn"
        && !sec.fptn_access_token.trim().is_empty()
    {
        let expanded = expand_fptn_token_outbounds(
            &format!("fptn-sec-{}", sec.id),
            &sec.fptn_access_token,
            sec.fptn_sni.trim(),
            sec.fptn_bypass_method.trim(),
            sec.fptn_preferred_server.trim(),
        );
        for (m_tag, m_val) in expanded {
            if !seen_outbound_tags.contains_key(&m_tag) {
                seen_outbound_tags.insert(m_tag.clone(), true);
                outbounds.push(m_val);
            }
            candidate_tags.push(m_tag);
        }
        if candidate_tags.is_empty() {
            let tag = format!("fptn-sec-{}", sec.id);
            let tok = normalize_fptn_token_input(&sec.fptn_access_token)
                .unwrap_or_else(|| sec.fptn_access_token.trim().to_string());
            let mut obj = json_obj_typed("fptn", &tag);
            obj.set_val("token", json!(tok));
            if !sec.fptn_sni.trim().is_empty() {
                obj.set_val("sni", json!(sec.fptn_sni.trim()));
            }
            if !sec.fptn_bypass_method.trim().is_empty() {
                obj.set_val("bypass_method", json!(sec.fptn_bypass_method.trim()));
            }
            if !seen_outbound_tags.contains_key(&tag) {
                seen_outbound_tags.insert(tag.clone(), true);
                outbounds.push(Value::Object(obj));
            }
            candidate_tags.push(tag);
        }
    }

    if candidate_tags.is_empty() {
        if sec.connection_type == "csqtt" || sec.connection_type == "wdtt" {
            let sec_tag = format!("wdtt-sec-{}", sec.id);
            let uri = if !sec.csqtt_uri.trim().is_empty() {
                sec.csqtt_uri.trim()
            } else {
                sec.warp_flow_uri.trim()
            };
            let eff_workers = if sec.csqtt_workers > 0 {
                sec.csqtt_workers
            } else {
                sec.wdtt_workers
            };
            let eff_mtu = if sec.csqtt_mtu > 0 {
                sec.csqtt_mtu
            } else {
                sec.wdtt_mtu
            };
            let eff_did = if !sec.csqtt_device_id.trim().is_empty() {
                sec.csqtt_device_id.trim()
            } else {
                sec.warp_flow_device_id.trim()
            };
            let built_val = if sec.csqtt_server.trim().is_empty() && !uri.is_empty() {
                parse_proxy_uri(uri, 0).map(|mut node| {
                    if let Some(obj) = node.outbound_json.as_object_mut() {
                        obj.set_val("tag", json!(sec_tag));
                        apply_wdtt_uri_overrides(
                            obj,
                            &WdttUriOverrides {
                                workers: eff_workers,
                                mtu: eff_mtu,
                                device_id: eff_did,
                                obfs: &sec.csqtt_obfs,
                                hashes: &sec.csqtt_hashes,
                                vk_auth_mode: &sec.csqtt_vk_auth_mode,
                                vk_cookie: &sec.csqtt_vk_cookie,
                                vk_client_ids: &sec.csqtt_vk_client_ids,
                                turn_server: &sec.csqtt_turn_server,
                                turn_urls: &sec.csqtt_turn_urls,
                                turn_username: &sec.csqtt_turn_username,
                                turn_password: &sec.csqtt_turn_password,
                                turn_transport: &sec.csqtt_turn_transport,
                            },
                        );
                    }
                    node.outbound_json
                })
            } else {
                build_wdtt_outbound_value(
                    &sec_tag,
                    &WdttParams {
                        server: &sec.csqtt_server,
                        server_port: sec.csqtt_server_port,
                        password: &sec.csqtt_password,
                        mode: &sec.csqtt_mode,
                        obfs: &sec.csqtt_obfs,
                        raw_port: sec.csqtt_raw_port,
                        wg_port: sec.csqtt_wg_port,
                        local_port: sec.csqtt_local_port,
                        hashes: &sec.csqtt_hashes,
                        vk_auth_mode: &sec.csqtt_vk_auth_mode,
                        vk_cookie: &sec.csqtt_vk_cookie,
                        vk_client_ids: &sec.csqtt_vk_client_ids,
                        turn_server: &sec.csqtt_turn_server,
                        turn_urls: &sec.csqtt_turn_urls,
                        turn_username: &sec.csqtt_turn_username,
                        turn_password: &sec.csqtt_turn_password,
                        turn_transport: &sec.csqtt_turn_transport,
                        workers: eff_workers,
                        device_id: eff_did,
                        mtu: eff_mtu,
                        chunk1: sec.csqtt_chunk1,
                        wg_private_key: &sec.csqtt_wg_private_key,
                        wg_peer_public_key: &sec.csqtt_wg_peer_public_key,
                        wg_address: &sec.csqtt_wg_address,
                    },
                )
            };
            if let Some(out_obj) = built_val {
                if !seen_outbound_tags.contains_key(&sec_tag) {
                    seen_outbound_tags.insert(sec_tag.clone(), true);
                    outbounds.push(out_obj);
                }
                candidate_tags.push(sec_tag);
            }
        }
        if sec.connection_type == "desync" {
            if !sec.desync_opts.trim().is_empty()
                || !sec.desync_mode.trim().is_empty()
                || !sec.desync_preset.trim().is_empty()
                || !sec.desync_sni_pool.is_empty()
                || sec.desync_host_fake
                || sec.desync_wscale.is_some()
                || !sec.desync_fake_payload.trim().is_empty()
                || !sec.desync_fake_tls.trim().is_empty()
                || !sec.desync_udp_fake_payload.trim().is_empty()
                || !sec.desync_udp_out_range.trim().is_empty()
                || !sec.desync_udp_keep_socket.trim().is_empty()
            {
                let sec_tag = format!("desync-sec-{}", sec.id);
                if !seen_outbound_tags.contains_key(&sec_tag) {
                    seen_outbound_tags.insert(sec_tag.clone(), true);
                    let out_obj = build_desync_outbound_json(
                        &sec_tag,
                        &DesyncParams {
                            opts: &sec.desync_opts,
                            preset: &sec.desync_preset,
                            mode: &sec.desync_mode,
                            auto_tune: sec.desync_auto_tune,
                            fooling: &sec.desync_fooling,
                            split_pos: &sec.desync_split_pos,
                            fake_ttl: sec.desync_fake_ttl,
                            fake_sni: &sec.desync_fake_sni,
                            sni_pool: &sec.desync_sni_pool,
                            repeats: sec.desync_repeats,
                            split_delay_ms: sec.desync_split_delay_ms,
                            tlsrec_first: sec.desync_tlsrec_first,
                            seqovl: sec.desync_seqovl,
                            syndata: sec.desync_syndata,
                            wsize: sec.desync_wsize,
                            wscale: sec.desync_wscale,
                            host_fake: sec.desync_host_fake,
                            fake_payload: &sec.desync_fake_payload,
                            fake_tls: &sec.desync_fake_tls,
                            ipfrag: sec.desync_ipfrag,
                            udp_fake: sec.desync_udp_fake,
                            udp_repeats: sec.desync_udp_repeats,
                            udp_fake_ttl: sec.desync_udp_fake_ttl,
                            udp_fake_payload: &sec.desync_udp_fake_payload,
                            udp_out_range: &sec.desync_udp_out_range,
                            udp_keep_socket: &sec.desync_udp_keep_socket,
                            udplen: sec.desync_udplen,
                        },
                        false,
                    );
                    outbounds.push(out_obj);
                }
                return sec_tag;
            }
            return "adaptive-desync-default".to_string();
        }
        if sec.is_native_tailscale() {
            let sec_tag = format!("tailscale-sec-{}", sec.id);
            if !seen_outbound_tags.contains_key(&sec_tag) {
                seen_outbound_tags.insert(sec_tag.clone(), true);
                let bind_iface = if !sec.bind_interface.trim().is_empty() {
                    sec.bind_interface.trim()
                } else {
                    "tailscale0"
                };
                outbounds.push(json!({
                    "type": "direct",
                    "tag": sec_tag,
                    "bind_interface": bind_iface,
                }));
            }
            return sec_tag;
        }
        if sec.is_embedded_tailscale() {
            let sec_tag = format!("tailscale-sec-{}", sec.id);
            if !seen_outbound_tags.contains_key(&sec_tag) {
                seen_outbound_tags.insert(sec_tag.clone(), true);
                let ep = build_tailscale_endpoint_json(
                    &sec_tag,
                    &sec_tag,
                    false,
                    &TailscaleEndpointParams::from_section(sec),
                );
                ts_dns_metas.push(TailscaleEndpointDnsMeta {
                    ep_tag: sec_tag.clone(),
                    is_server: false,
                    accept_dns: sec.tailscale_accept_dns,
                    accept_default_resolvers: sec.tailscale_accept_default_resolvers,
                    advertise_exit_node: sec.tailscale_advertise_exit_node,
                });
                endpoints.push(ep);
            }
            return sec_tag;
        }
        let fp = sec.fail_policy.trim().to_ascii_lowercase();
        if fp == "block" || fp == "isolate" || fp == "reject" || fp == "drop" {
            return "block".to_string();
        }
        return "direct".to_string();
    }

    // If balancers are attached to this section, synthesize section-scoped balancer outbounds
    // populated strictly with `candidate_tags` from this section across all 14 algorithms!
    // Build non-priority balancers first so priority tiers can reference their tags regardless of order.
    let explicit_bal_ids: HashSet<&str> = sec.balancer_refs.iter().map(String::as_str).collect();
    let mut active_balancers: Vec<&BalancerConfig> = sec
        .balancer_refs
        .iter()
        .filter_map(|bal_id| bal_map.get(bal_id.as_str()).copied())
        .filter(|bal| bal.enabled)
        .collect();
    let is_bal_priority = |bal: &BalancerConfig| -> bool {
        let raw_mode = if !bal.mode.trim().is_empty() {
            bal.mode.trim().to_ascii_lowercase()
        } else {
            bal.balancer_type.trim().to_ascii_lowercase()
        };
        bal.balancer_type == "priority" || matches!(raw_mode.as_str(), "priority" | "failover")
    };
    let mut nested_bal_refs: Vec<&BalancerConfig> = Vec::new();
    for &bal in &active_balancers {
        if !is_bal_priority(bal) {
            continue;
        }
        for lvl in resolve_priority_tier_levels(sec, bal) {
            if let Some(&sub_bal) = bal_map.get(lvl.as_str())
                && sub_bal.enabled
                && !is_bal_priority(sub_bal)
                && !active_balancers.iter().any(|b| b.id == sub_bal.id)
                && !nested_bal_refs.iter().any(|b| b.id == sub_bal.id)
            {
                nested_bal_refs.push(sub_bal);
            }
        }
    }
    let implicit_nested_tags: HashSet<String> = nested_bal_refs
        .iter()
        .map(|b| format!("bal-{}-{}", sec.id, b.id))
        .collect();
    active_balancers.extend(nested_bal_refs);

    let mut built_tags_by_id: HashMap<&str, String> = HashMap::new();
    let mut balancer_member_tags: Vec<String> = Vec::new();
    let active_sel = sec.active_selected_tag.trim();
    let active_sel_opt = (!active_sel.is_empty()).then_some(active_sel);
    for pass_priority in [false, true] {
        for &bal in &active_balancers {
            if is_bal_priority(bal) != pass_priority {
                continue;
            }
            let bal_tag = format!("bal-{}-{}", sec.id, bal.id);
            built_tags_by_id.insert(bal.id.as_str(), bal_tag.clone());
            if !seen_outbound_tags.contains_key(&bal_tag) {
                seen_outbound_tags.insert(bal_tag.clone(), true);
                let bal_spec = resolve_balancer_filter_spec(sec, bal);
                let mut bal_candidates = if let Some(ref spec) = bal_spec {
                    let filtered = apply_server_filter_spec(
                        &candidate_tags,
                        spec,
                        sources,
                        source_tag_map,
                        outbounds,
                    );
                    if filtered.is_empty() && !spec.has_any_rule() {
                        candidate_tags.clone()
                    } else {
                        filtered
                    }
                } else {
                    candidate_tags.clone()
                };
                if !bal.balancer_pool.is_empty() {
                    let pool_filtered: Vec<String> = bal_candidates
                        .iter()
                        .filter(|t| {
                            bal.balancer_pool.iter().any(|p| {
                                t.as_str() == p.trim() || server_filter_name_matches(t, p, &[])
                            })
                        })
                        .cloned()
                        .collect();
                    if !pool_filtered.is_empty() {
                        bal_candidates = pool_filtered;
                    }
                }
                let (mut final_candidates, mut priority_tiers) = if pass_priority {
                    let levels = resolve_priority_tier_levels(sec, bal);
                    resolve_priority_balancer_outbounds(
                        &levels,
                        &bal_candidates,
                        bal_spec.as_ref(),
                        &built_tags_by_id,
                        group_tag_map,
                        source_tag_map,
                        sources,
                        outbounds,
                    )
                } else {
                    (bal_candidates, Vec::new())
                };
                if crate::store::is_fail_closed_section(sec) {
                    final_candidates.retain(|t| t != "direct");
                    for tier in &mut priority_tiers {
                        tier.retain(|t| t != "direct");
                    }
                    priority_tiers.retain(|tier| !tier.is_empty());
                    if final_candidates.is_empty() {
                        final_candidates.push("block".to_string());
                    }
                    if pass_priority && priority_tiers.is_empty() {
                        priority_tiers.push(vec!["block".to_string()]);
                    }
                } else if final_candidates.is_empty()
                    && bal_spec
                        .as_ref()
                        .is_some_and(ServerFilterSpec::has_any_rule)
                    && bal.fallback_section.trim().is_empty()
                {
                    // Explicit filter matched zero nodes: never silently leak unrelated countries.
                    final_candidates.push("block".to_string());
                    if pass_priority && priority_tiers.is_empty() {
                        priority_tiers.push(vec!["block".to_string()]);
                    }
                }
                let mut bal_clone = bal.clone();
                if crate::store::is_fail_closed_section(sec)
                    && bal_clone
                        .fallback_section
                        .trim()
                        .eq_ignore_ascii_case("direct")
                {
                    bal_clone.fallback_section.clear();
                } else if !bal_clone.fallback_section.trim().is_empty() {
                    let fb_key = bal_clone.fallback_section.trim().to_string();
                    if let Some(child_sec) = sec_map.get(fb_key.as_str()).copied() {
                        if child_sec.enabled && !visited.contains(&child_sec.id) {
                            let resolved_fb = resolve_section_outbound(
                                child_sec,
                                sources,
                                source_tag_map,
                                group_tag_map,
                                sec_map,
                                bal_map,
                                outbounds,
                                endpoints,
                                ts_dns_metas,
                                seen_outbound_tags,
                                visited,
                            );
                            if !resolved_fb.is_empty() {
                                if crate::store::is_fail_closed_section(sec)
                                    && resolved_fb == "direct"
                                {
                                    bal_clone.fallback_section.clear();
                                } else {
                                    if resolved_fb != "block"
                                        && !balancer_member_tags
                                            .iter()
                                            .any(|existing| existing == &resolved_fb)
                                    {
                                        balancer_member_tags.push(resolved_fb.clone());
                                    }
                                    bal_clone.fallback_section = resolved_fb;
                                }
                            } else {
                                bal_clone.fallback_section.clear();
                            }
                        } else {
                            bal_clone.fallback_section.clear();
                        }
                    }
                }
                if explicit_bal_ids.contains(bal.id.as_str()) {
                    for m in &final_candidates {
                        if !implicit_nested_tags.contains(m)
                            && !balancer_member_tags.iter().any(|existing| existing == m)
                        {
                            balancer_member_tags.push(m.clone());
                        }
                    }
                }
                outbounds.push(build_balancer_outbound(
                    &bal_tag,
                    &bal_clone,
                    final_candidates,
                    &priority_tiers,
                    active_sel_opt,
                ));
            }
        }
    }

    let mut built_bal_tags = Vec::new();
    let mut priority_bal_tag: Option<String> = None;
    for &bal in &active_balancers {
        if !explicit_bal_ids.contains(bal.id.as_str()) {
            continue;
        }
        let bal_tag = format!("bal-{}-{}", sec.id, bal.id);
        if priority_bal_tag.is_none() && is_bal_priority(bal) {
            priority_bal_tag = Some(bal_tag.clone());
        }
        built_bal_tags.push(bal_tag);
    }
    let sel_mode = sec.section_selection_mode.trim().to_ascii_lowercase();
    let is_manual_mode = matches!(sel_mode.as_str(), "manual" | "default");
    let is_priority_failover = !is_manual_mode
        && matches!(
            sel_mode.as_str(),
            "priority_failover" | "priority" | "failover"
        );
    if built_bal_tags.is_empty() && candidate_tags.len() > 1 && is_priority_failover {
        let auto_bal_tag = format!("bal-{}-auto-failover", sec.id);
        if !seen_outbound_tags.contains_key(&auto_bal_tag) {
            seen_outbound_tags.insert(auto_bal_tag.clone(), true);
            let health_url = if sec.section_health_url.trim().is_empty() {
                "https://www.gstatic.com/generate_204"
            } else {
                sec.section_health_url.trim()
            };
            outbounds.push(json!({
                "type": "urltest",
                "tag": auto_bal_tag,
                "outbounds": candidate_tags,
                "mode": "priority",
                "url": health_url,
                "interval": "60s",
                "tolerance": 150,
                "interrupt_exist_connections": false,
                "idle_timeout": "5m",
                "balancer": {
                    "early_abort_threshold": 6,
                    "early_abort_quarantine": "300s"
                }
            }));
        }
        priority_bal_tag = Some(auto_bal_tag.clone());
        built_bal_tags.push(auto_bal_tag);
    }
    if !built_bal_tags.is_empty() {
        let sel_tag = format!("sel-{}", sec.id);
        if !seen_outbound_tags.contains_key(&sel_tag) {
            seen_outbound_tags.insert(sel_tag.clone(), true);
            let mut sel_outbounds = built_bal_tags.clone();
            for t in candidate_tags.iter().chain(balancer_member_tags.iter()) {
                if !sel_outbounds.iter().any(|existing| existing == t) {
                    sel_outbounds.push(t.clone());
                }
            }
            if let Some(fp_target) = section_runtime_fail_policy_target(sec)
                && !sel_outbounds.iter().any(|existing| existing == fp_target)
            {
                sel_outbounds.push(fp_target.to_string());
            }
            let default_bal = if !active_sel.is_empty()
                && let Some(matched) = find_matching_outbound_tag(&sel_outbounds, active_sel)
            {
                matched
            } else if is_priority_failover && let Some(prio_tag) = priority_bal_tag {
                prio_tag
            } else {
                built_bal_tags[0].clone()
            };
            outbounds.push(json!({
                "type": "selector",
                "tag": sel_tag,
                "outbounds": sel_outbounds,
                "default": default_bal,
                "interrupt_exist_connections": false
            }));
        }
        return sel_tag;
    }

    if candidate_tags.is_empty() {
        return if crate::store::is_fail_closed_section(sec) {
            "block"
        } else {
            "direct"
        }
        .to_string();
    }
    if candidate_tags.len() == 1 {
        if let Some(fp_target) = section_runtime_fail_policy_target(sec)
            && candidate_tags[0] != fp_target
        {
            let sel_tag = format!("sel-{}", sec.id);
            if !seen_outbound_tags.contains_key(&sel_tag) {
                seen_outbound_tags.insert(sel_tag.clone(), true);
                outbounds.push(json!({
                    "type": "selector",
                    "tag": sel_tag,
                    "outbounds": [candidate_tags[0].clone(), fp_target.to_string()],
                    "default": candidate_tags[0].clone(),
                    "interrupt_exist_connections": false
                }));
            }
            return sel_tag;
        }
        return candidate_tags[0].clone();
    }

    let sel_tag = format!("sel-{}", sec.id);
    if !seen_outbound_tags.contains_key(&sel_tag) {
        seen_outbound_tags.insert(sel_tag.clone(), true);
        let default_tag = if !active_sel.is_empty()
            && let Some(matched) = find_matching_outbound_tag(&candidate_tags, active_sel)
        {
            matched
        } else {
            candidate_tags[0].clone()
        };
        let mut sel_outbounds = candidate_tags;
        if let Some(fp_target) = section_runtime_fail_policy_target(sec)
            && !sel_outbounds.iter().any(|existing| existing == fp_target)
        {
            sel_outbounds.push(fp_target.to_string());
        }
        outbounds.push(json!({
            "type": "selector",
            "tag": sel_tag,
            "outbounds": sel_outbounds,
            "default": default_tag,
            "interrupt_exist_connections": false
        }));
    }
    sel_tag
}

fn section_runtime_fail_policy_target(sec: &RoutingSection) -> Option<&'static str> {
    match sec.fail_policy.trim().to_ascii_lowercase().as_str() {
        "direct" => Some("direct"),
        "block" | "isolate" | "reject" | "drop" => Some("block"),
        _ => None,
    }
}

fn normalize_sticky_hash(raw: &str) -> Vec<&'static str> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed == "src_ip" || trimmed == "source_ip" {
        return vec!["source_ip"];
    }
    if trimmed == "src_dst" {
        return vec!["source_ip", "dest_ip"];
    }
    if trimmed == "none" {
        return vec!["none"];
    }
    let mut parts = Vec::new();
    for tok in trimmed.split(|c: char| c == ',' || c.is_whitespace()) {
        let mapped = match tok.trim() {
            "src_ip" | "source_ip" => Some("source_ip"),
            "dst_ip" | "dest_ip" => Some("dest_ip"),
            "dst_port" | "dest_port" => Some("dest_port"),
            "domain" => Some("domain"),
            "process" => Some("process"),
            _ => None,
        };
        if let Some(m) = mapped
            && !parts.contains(&m)
        {
            parts.push(m);
        }
    }
    if parts.is_empty() {
        vec!["source_ip"]
    } else {
        parts
    }
}

pub(crate) fn find_matching_outbound_tag(candidates: &[String], wanted: &str) -> Option<String> {
    let w = wanted.trim();
    if w.is_empty() {
        return None;
    }
    if let Some(exact) = candidates.iter().find(|t| t.as_str() == w) {
        return Some(exact.clone());
    }
    if let Some(matched) = candidates
        .iter()
        .find(|t| server_filter_name_matches(t, w, &[]))
    {
        return Some(matched.clone());
    }
    let canon = strip_dynamic_server_telemetry(w);
    if !canon.is_empty()
        && let Some(matched) = candidates
            .iter()
            .find(|t| strip_dynamic_server_telemetry(t).eq_ignore_ascii_case(&canon))
    {
        return Some(matched.clone());
    }
    None
}

fn parse_duration_str_ms(raw: &str) -> Option<(u64, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with(['+', '-'])
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    if trimmed.bytes().all(|b| b.is_ascii_digit()) {
        let secs = trimmed.parse::<u64>().ok()?;
        let ms = secs.checked_mul(1_000)?;
        return Some((ms, format!("{secs}s")));
    }
    let lower = trimmed.to_ascii_lowercase();
    let mut rest = lower.as_str();
    let mut total_ms: u64 = 0;
    let mut consumed = false;
    while !rest.is_empty() {
        let num_len = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        if num_len == 0 {
            return None;
        }
        let val = rest[..num_len].parse::<u64>().ok()?;
        let after_num = &rest[num_len..];
        let unit_len = after_num
            .bytes()
            .take_while(|b| b.is_ascii_alphabetic())
            .count();
        if unit_len == 0 {
            return None;
        }
        let unit = &after_num[..unit_len];
        let mult: u64 = match unit {
            "ms" => 1,
            "s" => 1_000,
            "m" => 60_000,
            "h" => 3_600_000,
            "d" => 86_400_000,
            _ => return None,
        };
        let term = val.checked_mul(mult)?;
        total_ms = total_ms.checked_add(term)?;
        rest = &after_num[unit_len..];
        consumed = true;
    }
    consumed.then_some((total_ms, lower))
}

fn format_urltest_active_check_interval(raw: &str, interval_secs: u32) -> Option<String> {
    let (active_ms, formatted) = parse_duration_str_ms(raw)?;
    let interval_ms = u64::from(interval_secs).saturating_mul(1_000);
    if active_ms == 0 || active_ms >= interval_ms {
        return None;
    }
    Some(formatted)
}

fn build_balancer_outbound(
    bal_tag: &str,
    bal: &BalancerConfig,
    mut tags: Vec<String>,
    priority_tiers: &[Vec<String>],
    default_tag: Option<&str>,
) -> Value {
    let fb = bal.fallback_section.trim();
    let mut tiers = priority_tiers.to_vec();
    if !fb.is_empty() && !tags.iter().any(|t| t == fb) {
        if tiers.is_empty() && is_balancer_priority(bal) && !tags.is_empty() {
            tiers.push(tags.clone());
        }
        tags.push(fb.to_string());
        if !tiers.is_empty() {
            tiers.push(vec![fb.to_string()]);
        }
    }
    if bal.balancer_type.eq_ignore_ascii_case("selector") {
        let mut obj = json_obj_typed("selector", bal_tag);
        if let Some(def) = default_tag.and_then(|d| find_matching_outbound_tag(&tags, d)) {
            obj.set_val("default", json!(def));
        }
        obj.set_val("outbounds", json!(tags));
        obj.insert(
            "interrupt_exist_connections".into(),
            json!(bal.interrupt_exist_connections),
        );
        return Value::Object(obj);
    }
    let raw_mode = if bal.balancer_type.trim().eq_ignore_ascii_case("priority") {
        "priority".to_string()
    } else if !bal.mode.trim().is_empty() {
        bal.mode.trim().to_ascii_lowercase()
    } else {
        "least_test".to_string()
    };
    let mode = match raw_mode.as_str() {
        "urltest" | "least_test" => "least_test",
        "random" | "round_robin" => "round_robin",
        "least_connections" | "least_load" => "least_load",
        "priority" => "priority",
        "stability" => "stability",
        "sticky" => "sticky",
        "weighted" => "weighted",
        "passive" => "passive",
        "hedged" => "hedged",
        "throughput" => "throughput",
        "quota" => "quota",
        "failover" => "failover",
        _ => "least_test",
    };
    let is_priority = mode == "priority";
    let (effective_mode, effective_tolerance) = if is_priority {
        let tol = if bal.switch_to_faster_same_priority {
            bal.tolerance
        } else if bal.pick_fastest {
            u16::MAX as u32
        } else {
            bal.tolerance
        };
        let eff_mode = if bal.switch_to_faster_same_priority || bal.pick_fastest {
            "least_test"
        } else {
            "priority"
        };
        (eff_mode, tol)
    } else {
        (mode, bal.tolerance)
    };
    let testing_url = {
        let t = bal.testing_url.trim();
        if t.starts_with("http://") || t.starts_with("https://") {
            t
        } else {
            "https://www.gstatic.com/generate_204"
        }
    };
    let idle_timeout_str = {
        let t = bal.idle_timeout.trim();
        if t.is_empty() || t == "0" {
            "5m".to_string()
        } else if t.bytes().all(|b| b.is_ascii_digit()) {
            format!("{t}s")
        } else {
            let lower = t.to_ascii_lowercase();
            if lower.ends_with("ms")
                || lower.ends_with('s')
                || lower.ends_with('m')
                || lower.ends_with('h')
            {
                t.to_string()
            } else {
                "5m".to_string()
            }
        }
    };
    let mut obj = json_obj_typed("urltest", bal_tag);
    obj.set_val("outbounds", json!(tags));
    obj.set_val("mode", json!(effective_mode));
    obj.set_val("url", json!(testing_url));
    let mut extra_urls: Vec<String> = Vec::new();
    for raw_extra in bal.testing_urls.iter().chain(bal.health_urls.iter()) {
        let u = raw_extra.trim();
        if (u.starts_with("http://") || u.starts_with("https://"))
            && u != testing_url
            && !extra_urls.iter().any(|existing| existing == u)
        {
            extra_urls.push(u.to_string());
        }
    }
    if !extra_urls.is_empty() {
        obj.set_val("urls", json!(extra_urls));
        let strat_raw = bal.multi_url_strategy.trim().to_ascii_lowercase();
        let eff_strat = match strat_raw.as_str() {
            "best_case" => "best_case",
            "best_case_target" => "best_case_target",
            "average" => "average",
            _ => "worst_case",
        };
        obj.set_val("multi_url_strategy", json!(eff_strat));
    }
    if !bal.expected_status_by_url.is_empty() {
        let mut expected_obj = Map::new();
        for (raw_url, codes) in &bal.expected_status_by_url {
            let u = raw_url.trim();
            if (u.starts_with("http://") || u.starts_with("https://")) && !codes.is_empty() {
                let mut clean: Vec<u16> = codes
                    .iter()
                    .copied()
                    .filter(|&c| (100..=599).contains(&c))
                    .collect();
                clean.sort_unstable();
                clean.dedup();
                if !clean.is_empty() {
                    expected_obj.insert(u.to_string(), json!(clean));
                }
            }
        }
        if !expected_obj.is_empty() {
            obj.insert("expected_status_by_url".into(), Value::Object(expected_obj));
        }
    }
    let effective_interval_secs = if bal.check_interval == 0 {
        180
    } else {
        bal.check_interval.max(15)
    };
    obj.insert(
        "interval".into(),
        json!(format!("{effective_interval_secs}s")),
    );
    if is_priority {
        let active_raw = if bal.active_check_interval.trim().is_empty() {
            &bal.urltest_active_check_interval
        } else {
            &bal.active_check_interval
        };
        if let Some((active_ms, formatted_active)) = parse_duration_str_ms(active_raw)
            && active_ms >= 50
        {
            obj.set_val("active_check_interval", json!(formatted_active));
        }
    } else if let Some(formatted_active) = format_urltest_active_check_interval(
        &bal.urltest_active_check_interval,
        effective_interval_secs,
    ) {
        obj.set_val("active_check_interval", json!(formatted_active));
    }
    obj.insert(
        "tolerance".into(),
        json!(effective_tolerance.min(u16::MAX as u32)),
    );
    obj.insert(
        "interrupt_exist_connections".into(),
        json!(bal.interrupt_exist_connections),
    );
    obj.set_val("idle_timeout", json!(idle_timeout_str));
    let mut balancer_opts = Map::new();
    if effective_mode == "sticky" {
        balancer_opts.insert(
            "sticky_hash".into(),
            json!(normalize_sticky_hash(&bal.sticky_hash)),
        );
        balancer_opts.insert(
            "pool_tolerance".into(),
            json!(bal.tolerance.max(500).min(u16::MAX as u32)),
        );
    }
    if effective_mode == "quota" && bal.quota_mib > 0 {
        balancer_opts.set_val("quota_mib", json!(bal.quota_mib));
    }
    if is_priority && !tiers.is_empty() {
        balancer_opts.set_val("tiers", json!(tiers));
    }
    let supports_full_balancer_block = matches!(
        effective_mode,
        "round_robin"
            | "sticky"
            | "stability"
            | "least_load"
            | "weighted"
            | "passive"
            | "priority"
            | "hedged"
            | "throughput"
            | "quota"
    );
    let supports_balancer_block = is_priority || supports_full_balancer_block;
    if supports_balancer_block {
        let target_map = if supports_full_balancer_block {
            &mut balancer_opts
        } else {
            &mut obj
        };
        let early_abort_active = bal.passive_check && bal.early_abort != Some(false);
        if !bal.passive_check {
            target_map.set_bool("passive_check", false);
            if bal.early_abort.is_none() {
                target_map.set_bool("early_abort", false);
            }
        }
        if let Some(ea) = bal.early_abort {
            target_map.set_val("early_abort", json!(ea));
        }
        if bal.early_abort_threshold > 0 {
            target_map.insert(
                "early_abort_threshold".into(),
                json!(bal.early_abort_threshold),
            );
        } else if early_abort_active {
            target_map.set_val("early_abort_threshold", json!(6));
        }
        let ea_quarantine_raw = bal.early_abort_quarantine.trim();
        let normalized_ea_quarantine = if ea_quarantine_raw.is_empty() {
            None
        } else if ea_quarantine_raw.bytes().all(|b| b.is_ascii_digit()) {
            Some(format!("{ea_quarantine_raw}s"))
        } else {
            let lower = ea_quarantine_raw.to_ascii_lowercase();
            (lower.ends_with("ms")
                || lower.ends_with('s')
                || lower.ends_with('m')
                || lower.ends_with('h'))
            .then(|| ea_quarantine_raw.to_string())
        };
        if let Some(dur) =
            normalized_ea_quarantine.or_else(|| early_abort_active.then(|| "300s".to_string()))
        {
            target_map.set_val("early_abort_quarantine", json!(dur));
        }
    }
    if !balancer_opts.is_empty() {
        obj.insert("balancer".into(), Value::Object(balancer_opts));
    }
    Value::Object(obj)
}

fn is_balancer_priority(bal: &BalancerConfig) -> bool {
    let raw_mode = if !bal.mode.trim().is_empty() {
        bal.mode.trim().to_ascii_lowercase()
    } else {
        bal.balancer_type.trim().to_ascii_lowercase()
    };
    bal.balancer_type == "priority" || matches!(raw_mode.as_str(), "priority" | "failover")
}

fn resolve_priority_level_display_name(
    raw_lvl: &str,
    idx: usize,
    store: &RouterStoreData,
) -> String {
    let clean = raw_lvl.trim();
    if clean.eq_ignore_ascii_case("direct") {
        return "Direct".to_string();
    }
    if let Some(g) = store.outbound_groups.iter().find(|g| g.id == clean) {
        let name = g.name.trim();
        return if name.is_empty() {
            g.id.clone()
        } else {
            name.to_string()
        };
    }
    if let Some(s) = store.outbound_sources.iter().find(|s| s.id == clean) {
        let name = s.name.trim();
        return if name.is_empty() {
            s.id.clone()
        } else {
            name.to_string()
        };
    }
    if let Some(b) = store.balancers.iter().find(|b| b.id == clean) {
        let name = b.name.trim();
        return if name.is_empty() {
            b.id.clone()
        } else {
            name.to_string()
        };
    }
    let stripped = clean.strip_prefix("srv:").unwrap_or(clean).trim();
    if stripped.is_empty() {
        format!("{}", idx + 1)
    } else {
        stripped.to_string()
    }
}

/// Build `urltestGroups` and `priorityGroups` section-cache objects for all sections in `store`.
pub fn build_all_section_balancer_caches(
    store: &RouterStoreData,
) -> HashMap<String, (Value, Value)> {
    let prepared = PreparedSources::build(store);
    build_all_section_balancer_caches_with_prepared(store, &prepared)
}

pub(crate) fn build_all_section_balancer_caches_with_prepared(
    store: &RouterStoreData,
    prepared: &PreparedSources,
) -> HashMap<String, (Value, Value)> {
    let can_borrow_raw = {
        let mut ok = true;
        let mut seen_ids: HashSet<&str> = HashSet::with_capacity(store.outbound_sources.len());
        let mut seen_eff: HashSet<&str> = HashSet::new();
        for src in &store.outbound_sources {
            if !seen_ids.insert(src.id.as_str()) {
                ok = false;
                break;
            }
            if let Some(pairs) = prepared.all_built.get(&src.id) {
                for (tag, obj, visible) in pairs {
                    if !*visible
                        || obj.get("type").and_then(Value::as_str) == Some("tailscale")
                        || !seen_eff.insert(tag.as_str())
                    {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok {
                break;
            }
        }
        ok
    };

    let mut owned_source_map: Option<HashMap<String, Vec<String>>> = None;
    let mut owned_group_map: Option<HashMap<String, Vec<String>>> = None;
    let outbounds: Vec<&Value> = if can_borrow_raw {
        prepared.visible_outbound_refs(store)
    } else {
        let mut built_source_map: HashMap<String, Vec<String>> = HashMap::new();
        let mut built_outbounds: Vec<&Value> = Vec::new();
        let mut seen_tags: HashMap<String, bool> = HashMap::new();
        for src in &store.outbound_sources {
            let pairs = prepared
                .all_built
                .get(&src.id)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let mut tags = Vec::new();
            for (tag, obj, visible) in pairs {
                let eff_tag = if obj.get("type").and_then(Value::as_str) == Some("tailscale") {
                    format!("ep-{tag}")
                } else {
                    tag.clone()
                };
                if *visible {
                    tags.push(eff_tag.clone());
                }
                if seen_tags.insert(eff_tag, true).is_none() {
                    built_outbounds.push(obj);
                }
            }
            built_source_map.insert(src.id.clone(), tags);
        }
        let built_group_map = build_outbound_group_map_with_outbounds(
            &store.outbound_groups,
            &store.outbound_sources,
            &built_source_map,
            &built_outbounds,
        );
        owned_source_map = Some(built_source_map);
        owned_group_map = Some(built_group_map);
        built_outbounds
    };
    let source_tag_map = owned_source_map
        .as_ref()
        .unwrap_or(&prepared.raw_source_tag_map);
    let group_tag_map = owned_group_map
        .as_ref()
        .unwrap_or(&prepared.raw_group_tag_map);
    let sec_map: HashMap<&str, &RoutingSection> =
        store.sections.iter().map(|s| (s.id.as_str(), s)).collect();
    let bal_map: HashMap<&str, &BalancerConfig> =
        store.balancers.iter().map(|b| (b.id.as_str(), b)).collect();

    let push_direct_refs = |sec: &RoutingSection, cands: &mut Vec<String>| {
        let mut raw = Vec::new();
        collect_section_direct_candidate_tags(sec, source_tag_map, group_tag_map, &mut raw);
        for t in raw {
            push_unique_str(cands, &t);
        }
    };

    fn section_target_tag_hint(
        sec: &RoutingSection,
        sec_map: &HashMap<&str, &RoutingSection>,
        bal_map: &HashMap<&str, &BalancerConfig>,
        visited: &mut Vec<String>,
        push_direct_refs: &dyn Fn(&RoutingSection, &mut Vec<String>),
    ) -> String {
        if let Some(builtin) = section_effective_builtin_outbound(sec) {
            return builtin.to_string();
        }
        if visited.contains(&sec.id) || visited.len() >= 8 {
            return "direct".to_string();
        }
        if sec
            .balancer_refs
            .iter()
            .any(|bid| bal_map.get(bid.as_str()).is_some_and(|b| b.enabled))
        {
            return format!("sel-{}", sec.id);
        }
        visited.push(sec.id.clone());
        let mut cands = Vec::new();
        push_direct_refs(sec, &mut cands);
        for csid in &sec.section_refs {
            if let Some(cs) = sec_map.get(csid.as_str()).copied()
                && cs.enabled
            {
                let ct = section_target_tag_hint(cs, sec_map, bal_map, visited, push_direct_refs);
                push_unique_str(&mut cands, &ct);
            }
        }
        visited.pop();
        if cands.len() > 1 {
            format!("sel-{}", sec.id)
        } else if let Some(first) = cands.first() {
            first.clone()
        } else {
            format!("{}-out", sec.id)
        }
    }

    let mut result = HashMap::new();
    for sec in &store.sections {
        let mut candidate_tags: Vec<String> = Vec::new();
        push_direct_refs(sec, &mut candidate_tags);
        for child_sec_id in &sec.section_refs {
            if let Some(child_sec) = sec_map.get(child_sec_id.as_str()).copied()
                && child_sec.enabled
            {
                let mut visited = vec![sec.id.clone()];
                let child_tag = section_target_tag_hint(
                    child_sec,
                    &sec_map,
                    &bal_map,
                    &mut visited,
                    &push_direct_refs,
                );
                push_unique_str(&mut candidate_tags, &child_tag);
            }
        }
        let sec_spec = resolve_section_filter_spec(sec);
        let dash_spec = resolve_section_dashboard_filter_spec(sec);
        if candidate_tags.is_empty()
            && (sec_spec.is_some() || dash_spec.is_some())
            && section_allows_all_enabled_sources_fallback(sec)
        {
            collect_enabled_source_candidate_tags(
                &store.outbound_sources,
                source_tag_map,
                &mut candidate_tags,
            );
        }
        candidate_tags = filter_section_subscription_keywords(
            candidate_tags,
            sec,
            &store.outbound_sources,
            source_tag_map,
            &outbounds,
        );
        if let Some(sec_spec) = sec_spec {
            candidate_tags = apply_server_filter_spec(
                &candidate_tags,
                &sec_spec,
                &store.outbound_sources,
                source_tag_map,
                &outbounds,
            );
        }
        if let Some(dash_spec) = dash_spec {
            let narrowed = apply_server_filter_spec(
                &candidate_tags,
                &dash_spec,
                &store.outbound_sources,
                source_tag_map,
                &outbounds,
            );
            if !narrowed.is_empty() {
                candidate_tags = narrowed;
            }
        }

        let mut active_balancers: Vec<&BalancerConfig> = sec
            .balancer_refs
            .iter()
            .filter_map(|bal_id| bal_map.get(bal_id.as_str()).copied())
            .filter(|bal| bal.enabled)
            .collect();
        let mut nested_bal_refs: Vec<&BalancerConfig> = Vec::new();
        for &bal in &active_balancers {
            if !is_balancer_priority(bal) {
                continue;
            }
            for lvl in resolve_priority_tier_levels(sec, bal) {
                if let Some(&sub_bal) = bal_map.get(lvl.as_str())
                    && sub_bal.enabled
                    && !is_balancer_priority(sub_bal)
                    && !active_balancers.iter().any(|b| b.id == sub_bal.id)
                    && !nested_bal_refs.iter().any(|b| b.id == sub_bal.id)
                {
                    nested_bal_refs.push(sub_bal);
                }
            }
        }
        active_balancers.extend(nested_bal_refs);

        let mut urltest_groups = Map::new();
        let mut priority_groups = Map::new();
        let mut built_tags_by_id: HashMap<&str, String> = HashMap::new();

        for pass_priority in [false, true] {
            for &bal in &active_balancers {
                if is_balancer_priority(bal) != pass_priority {
                    continue;
                }
                let bal_tag = format!("bal-{}-{}", sec.id, bal.id);
                built_tags_by_id.insert(bal.id.as_str(), bal_tag.clone());
                let bal_spec = resolve_balancer_filter_spec(sec, bal);
                let mut bal_candidates = if let Some(ref spec) = bal_spec {
                    let filtered = apply_server_filter_spec(
                        &candidate_tags,
                        spec,
                        &store.outbound_sources,
                        source_tag_map,
                        &outbounds,
                    );
                    if filtered.is_empty() && !spec.has_any_rule() {
                        candidate_tags.clone()
                    } else {
                        filtered
                    }
                } else {
                    candidate_tags.clone()
                };
                if !bal.balancer_pool.is_empty() {
                    let pool_filtered: Vec<String> = bal_candidates
                        .iter()
                        .filter(|t| {
                            bal.balancer_pool.iter().any(|p| {
                                t.as_str() == p.trim() || server_filter_name_matches(t, p, &[])
                            })
                        })
                        .cloned()
                        .collect();
                    if !pool_filtered.is_empty() {
                        bal_candidates = pool_filtered;
                    }
                }

                let bal_display_name = if bal.name.trim().is_empty() {
                    bal.id.clone()
                } else {
                    bal.name.trim().to_string()
                };
                let fb = bal.fallback_section.trim();

                if pass_priority {
                    let level_keys = resolve_priority_tier_levels(sec, bal);
                    let (mut ordered, named_tiers) = resolve_priority_balancer_named_tiers(
                        &level_keys,
                        &bal_candidates,
                        bal_spec.as_ref(),
                        &built_tags_by_id,
                        group_tag_map,
                        source_tag_map,
                        &store.outbound_sources,
                        &outbounds,
                    );
                    let mut levels_json: Vec<Value> = named_tiers
                        .into_iter()
                        .enumerate()
                        .map(|(idx, (lvl_key, tier_tags))| {
                            let disp = resolve_priority_level_display_name(&lvl_key, idx, store);
                            json!({
                                "id": lvl_key,
                                "displayName": disp,
                                "order": idx,
                                "direct": lvl_key.eq_ignore_ascii_case("direct"),
                                "outbounds": tier_tags,
                            })
                        })
                        .collect();
                    let fb_disabled = !fb.eq_ignore_ascii_case("direct")
                        && store.sections.iter().any(|s| s.id == fb && !s.enabled);
                    if !fb.is_empty() && !fb_disabled && !ordered.iter().any(|t| t == fb) {
                        ordered.push(fb.to_string());
                        let fb_disp = if fb.eq_ignore_ascii_case("direct") {
                            "Direct".to_string()
                        } else if let Some(s) = store.sections.iter().find(|s| s.id == fb) {
                            let lbl = s.label.trim();
                            if lbl.is_empty() {
                                fb.to_string()
                            } else {
                                lbl.to_string()
                            }
                        } else {
                            fb.to_string()
                        };
                        levels_json.push(json!({
                            "id": "fallback",
                            "displayName": fb_disp,
                            "order": levels_json.len(),
                            "direct": fb.eq_ignore_ascii_case("direct"),
                            "outbounds": [fb],
                        }));
                    }
                    if levels_json.is_empty() && !ordered.is_empty() {
                        levels_json.push(json!({
                            "id": "level-1",
                            "displayName": "1",
                            "order": 0,
                            "direct": false,
                            "outbounds": ordered,
                        }));
                    }
                    priority_groups.insert(
                        bal_tag,
                        json!({
                            "displayName": bal_display_name,
                            "outbounds": ordered,
                            "health_url": if bal.testing_url.trim().is_empty() {
                                "https://www.gstatic.com/generate_204"
                            } else {
                                bal.testing_url.trim()
                            },
                            "health_urls": bal.health_urls,
                            "expected_status_by_url": bal.expected_status_by_url,
                            "multi_url_strategy": bal.multi_url_strategy,
                            "active_check_interval": if bal.active_check_interval.trim().is_empty() {
                                "15s"
                            } else {
                                bal.active_check_interval.trim()
                            },
                            "check_timeout": if bal.check_timeout.trim().is_empty() {
                                "2s"
                            } else {
                                bal.check_timeout.trim()
                            },
                            "recovery_check_interval": if bal.recovery_check_interval.trim().is_empty() {
                                "30s"
                            } else {
                                bal.recovery_check_interval.trim()
                            },
                            "pick_fastest": bal.pick_fastest,
                            "switch_to_faster_same_priority": bal.switch_to_faster_same_priority,
                            "fastest_check_interval": if bal.fastest_check_interval.trim().is_empty() {
                                "3m"
                            } else {
                                bal.fastest_check_interval.trim()
                            },
                            "interrupt_exist_connections": bal.interrupt_exist_connections,
                            "levels": levels_json,
                        }),
                    );
                } else {
                    let mut outbounds_list = bal_candidates;
                    if !fb.is_empty() && !outbounds_list.iter().any(|t| t == fb) {
                        outbounds_list.push(fb.to_string());
                    }
                    let effective_interval_secs = if bal.check_interval == 0 {
                        180
                    } else {
                        bal.check_interval.max(15)
                    };
                    let formatted_interval = if effective_interval_secs.is_multiple_of(60) {
                        format!("{}m", effective_interval_secs / 60)
                    } else {
                        format!("{effective_interval_secs}s")
                    };
                    urltest_groups.insert(
                        bal_tag,
                        json!({
                            "displayName": bal_display_name,
                            "outbounds": outbounds_list,
                            "url": if bal.testing_url.trim().is_empty() {
                                "https://www.gstatic.com/generate_204"
                            } else {
                                bal.testing_url.trim()
                            },
                            "testing_urls": bal.testing_urls,
                            "expected_status_by_url": bal.expected_status_by_url,
                            "multi_url_strategy": bal.multi_url_strategy,
                            "interval": formatted_interval,
                            "tolerance": bal.tolerance,
                            "idle_timeout": if bal.idle_timeout.trim().is_empty() {
                                "5m"
                            } else {
                                bal.idle_timeout.trim()
                            },
                            "active_check_interval": bal.urltest_active_check_interval.trim(),
                            "interrupt_exist_connections": bal.interrupt_exist_connections,
                        }),
                    );
                }
            }
        }

        result.insert(
            sec.id.clone(),
            (
                Value::Object(urltest_groups),
                Value::Object(priority_groups),
            ),
        );
    }
    result
}

/// Build `(urltestGroups, priorityGroups)` section-cache objects for `section_id`.
#[cfg_attr(not(test), allow(dead_code))]
pub fn build_section_balancer_cache(store: &RouterStoreData, section_id: &str) -> (Value, Value) {
    build_all_section_balancer_caches(store)
        .remove(section_id)
        .unwrap_or_else(|| (json!({}), json!({})))
}

#[allow(clippy::too_many_arguments)]
struct AtomicConditionParts {
    scope: Map<String, Value>,
    branches: Vec<Map<String, Value>>,
    excluded_geoip_rule_sets: Vec<String>,
    discord_udp_voice_fired: bool,
    blocked_unresolved_clients: bool,
    blocked_unresolved_criteria: bool,
    has_unresolved_ruleset: bool,
}

fn geoip_mode_inverts(mode: &str) -> bool {
    matches!(
        mode.trim().to_ascii_lowercase().as_str(),
        "exclude" | "exclude_direct" | "invert"
    )
}

fn push_unique_str(vec: &mut Vec<String>, s: &str) {
    let clean = s.trim();
    if !clean.is_empty() && !vec.iter().any(|x| x == clean) {
        vec.push(clean.to_string());
    }
}

fn insert_port_matchers(
    map: &mut Map<String, Value>,
    ports: &[String],
    port_key: &str,
    range_key: &str,
) {
    let mut exact_ports: Vec<u16> = Vec::new();
    let mut port_ranges: Vec<String> = Vec::new();
    for p in ports {
        for raw in p.split([',', ';', ' ', '\t', '\n']) {
            let clean = raw.trim().trim_start_matches(':').trim();
            if clean.is_empty() {
                continue;
            }
            if let Some((a, b)) = clean.split_once(['-', ':']) {
                if let (Ok(p1), Ok(p2)) = (a.trim().parse::<u16>(), b.trim().parse::<u16>())
                    && p1 > 0
                    && p2 > 0
                {
                    let (lo, hi) = if p1 <= p2 { (p1, p2) } else { (p2, p1) };
                    if lo == hi {
                        if !exact_ports.contains(&lo) {
                            exact_ports.push(lo);
                        }
                    } else {
                        let range = format!("{lo}:{hi}");
                        if !port_ranges.contains(&range) {
                            port_ranges.push(range);
                        }
                    }
                }
            } else if let Ok(num) = clean.parse::<u16>()
                && num > 0
                && !exact_ports.contains(&num)
            {
                exact_ports.push(num);
            }
        }
    }
    if !exact_ports.is_empty() {
        map.insert(port_key.into(), json!(exact_ports));
    }
    if !port_ranges.is_empty() {
        map.insert(range_key.into(), json!(port_ranges));
    }
}

fn enable_desync_udp_fake(outbounds: &mut [Value], outbound_tag: &str) {
    for ob in outbounds.iter_mut() {
        if ob.get("tag").and_then(|v| v.as_str()) == Some(outbound_tag)
            && ob.get("type").and_then(|v| v.as_str()) == Some("desync")
            && ob.get("udp_fake").and_then(|v| v.as_bool()) != Some(false)
            && let Some(map) = ob.as_object_mut()
        {
            map.set_bool("udp_fake", true);
        }
    }
}

struct AtomicConditionTablesOpts<'a> {
    enable_ipv6: bool,
    inject_ru_domains: bool,
    tables: Option<(&'a str, &'a str)>,
}

fn collect_atomic_condition_parts(
    cond: &TrafficCondition,
    rulesets_dir: &str,
    github_mirror: &str,
    rule_sets: &mut Vec<Value>,
    seen_rule_sets: &mut HashMap<String, bool>,
    enable_ipv6: bool,
    inject_ru_domains: bool,
) -> AtomicConditionParts {
    collect_atomic_condition_parts_with_tables(
        cond,
        rulesets_dir,
        github_mirror,
        rule_sets,
        seen_rule_sets,
        AtomicConditionTablesOpts {
            enable_ipv6,
            inject_ru_domains,
            tables: None,
        },
    )
}

fn is_valid_hhmm_token(s: &str) -> bool {
    let Some((h_s, m_s)) = s.trim().split_once(':') else {
        return false;
    };
    if h_s.is_empty() || h_s.len() > 2 || m_s.len() != 2 {
        return false;
    }
    let (Ok(h), Ok(m)) = (h_s.parse::<u16>(), m_s.parse::<u16>()) else {
        return false;
    };
    (h == 24 && m == 0) || (h < 24 && m < 60)
}

fn is_valid_time_range_token(s: &str) -> bool {
    let Some((start_s, end_s)) = s.trim().split_once('-') else {
        return false;
    };
    is_valid_hhmm_token(start_s) && is_valid_hhmm_token(end_s)
}

fn is_valid_single_day_token(s: &str) -> bool {
    matches!(
        s.trim().to_lowercase().as_str(),
        "mon"
            | "monday"
            | "1"
            | "пн"
            | "tue"
            | "tues"
            | "tuesday"
            | "2"
            | "вт"
            | "wed"
            | "wednesday"
            | "3"
            | "ср"
            | "thu"
            | "thur"
            | "thurs"
            | "thursday"
            | "4"
            | "чт"
            | "fri"
            | "friday"
            | "5"
            | "пт"
            | "sat"
            | "saturday"
            | "6"
            | "сб"
            | "sun"
            | "sunday"
            | "7"
            | "0"
            | "вс"
    )
}

fn is_valid_days_spec_token(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return false;
    }
    for part in trimmed.split(',') {
        let p = part.trim().to_lowercase();
        if p.is_empty() {
            return false;
        }
        if matches!(
            p.as_str(),
            "*" | "all" | "daily" | "everyday" | "weekdays" | "workdays" | "weekends" | "weekend"
        ) {
            continue;
        }
        if let Some((a, b)) = p.split_once('-') {
            if !is_valid_single_day_token(a) || !is_valid_single_day_token(b) {
                return false;
            }
        } else if !is_valid_single_day_token(&p) {
            return false;
        }
    }
    true
}

fn is_valid_tz_spec_token(s: &str) -> bool {
    let lower = s.trim().to_ascii_lowercase();
    if matches!(lower.as_str(), "local" | "utc" | "gmt" | "z") {
        return true;
    }
    let rest = lower.strip_prefix("utc").unwrap_or(&lower);
    let Some(rest) = rest.strip_prefix('+').or_else(|| rest.strip_prefix('-')) else {
        return false;
    };
    let (h, m) = if let Some((h_s, m_s)) = rest.split_once(':') {
        if h_s.is_empty() || m_s.len() != 2 {
            return false;
        }
        let (Ok(h), Ok(m)) = (h_s.parse::<u32>(), m_s.parse::<u32>()) else {
            return false;
        };
        (h, m)
    } else {
        let Ok(h) = rest.parse::<u32>() else {
            return false;
        };
        (h, 0)
    };
    h <= 14 && m < 60
}

/// Normalize whitespace/ordering in `time_window` and validate against the core grammar
/// (`[days] HH:MM-HH:MM [tz]`).
pub fn normalize_and_validate_time_window(raw: &str) -> Result<String, String> {
    let replaced = raw.trim().replace(['–', '—'], "-");
    if replaced.is_empty() {
        return Err("time_window cannot be empty".to_string());
    }
    let raw_tokens: Vec<&str> = replaced.split_whitespace().collect();
    let mut joined_tokens: Vec<String> = Vec::with_capacity(raw_tokens.len());
    for tok in raw_tokens {
        if tok == "-" || tok == "," {
            if let Some(prev) = joined_tokens.last_mut() {
                prev.push_str(tok);
            } else {
                return Err(format!(
                    "некорректный формат расписания '{raw}' (ожидается '[days] HH:MM-HH:MM [tz]')"
                ));
            }
            continue;
        }
        if let Some(prev) = joined_tokens.last_mut()
            && (prev.ends_with('-')
                || prev.ends_with(',')
                || tok.starts_with(',')
                || (tok.starts_with('-')
                    && !prev.contains(':')
                    && !is_valid_time_range_token(prev)))
        {
            prev.push_str(tok);
            continue;
        }
        joined_tokens.push(tok.to_string());
    }

    let mut days_tok: Option<String> = None;
    let mut range_tok: Option<String> = None;
    let mut tz_tok: Option<String> = None;

    for tok in joined_tokens {
        if range_tok.is_none() && is_valid_time_range_token(&tok) {
            range_tok = Some(tok);
        } else if days_tok.is_none() && is_valid_days_spec_token(&tok) {
            days_tok = Some(tok);
        } else if tz_tok.is_none() && is_valid_tz_spec_token(&tok) {
            tz_tok = Some(tok);
        } else {
            return Err(format!(
                "некорректный токен расписания '{tok}' в '{raw}' (ожидается '[days] HH:MM-HH:MM [tz]')"
            ));
        }
    }

    let Some(range) = range_tok else {
        return Err(format!(
            "в расписании '{raw}' не найден диапазон времени HH:MM-HH:MM"
        ));
    };

    let mut parts = Vec::with_capacity(3);
    if let Some(d) = days_tok {
        parts.push(d);
    }
    parts.push(range);
    if let Some(tz) = tz_tok {
        parts.push(tz);
    }
    Ok(parts.join(" "))
}

fn collect_atomic_condition_parts_with_tables(
    cond: &TrafficCondition,
    rulesets_dir: &str,
    github_mirror: &str,
    rule_sets: &mut Vec<Value>,
    seen_rule_sets: &mut HashMap<String, bool>,
    opts: AtomicConditionTablesOpts<'_>,
) -> AtomicConditionParts {
    let AtomicConditionTablesOpts {
        enable_ipv6,
        inject_ru_domains,
        tables,
    } = opts;
    let mut scope = Map::new();
    let mut branches = Vec::new();
    let mut discord_udp_voice_fired = false;

    let mut cidr_targets: Vec<String> = Vec::new();
    let mut mac_targets: Vec<String> = Vec::new();
    let mut invalid_mac_target = false;
    if cond.source_scope_failed_closed() {
        return AtomicConditionParts {
            scope,
            branches,
            excluded_geoip_rule_sets: Vec::new(),
            discord_udp_voice_fired: false,
            blocked_unresolved_clients: true,
            blocked_unresolved_criteria: false,
            has_unresolved_ruleset: false,
        };
    }
    for raw in &cond.client_ips {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(mac) = crate::store::normalize_lladdr(trimmed) {
            push_unique_str(&mut mac_targets, &mac);
        } else {
            cidr_targets.push(trimmed.to_string());
        }
    }
    for raw in &cond.source_macs {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(mac) = crate::store::normalize_lladdr(trimmed) {
            push_unique_str(&mut mac_targets, &mac);
        } else {
            invalid_mac_target = true;
        }
    }
    for mac in &cond.resolved_policy_macs {
        let t = mac.trim().to_ascii_lowercase();
        if t.is_empty() {
            continue;
        }
        if crate::store::is_mac_address(&t) {
            push_unique_str(&mut mac_targets, &t);
        } else {
            invalid_mac_target = true;
        }
    }
    let hostnames: Vec<String> = cond
        .source_hostnames
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if invalid_mac_target {
        return AtomicConditionParts {
            scope,
            branches,
            excluded_geoip_rule_sets: Vec::new(),
            discord_udp_voice_fired: false,
            blocked_unresolved_clients: true,
            blocked_unresolved_criteria: false,
            has_unresolved_ruleset: false,
        };
    }
    if !cidr_targets.is_empty() {
        let mut cidrs = match tables {
            Some((arp, leases)) => resolve_device_targets_with_tables(&cidr_targets, arp, leases),
            None => resolve_device_targets_to_cidrs(&cidr_targets),
        };
        if !enable_ipv6 {
            cidrs.retain(|s| !s.contains(':'));
        }
        if cidrs.is_empty() {
            return AtomicConditionParts {
                scope,
                branches,
                excluded_geoip_rule_sets: Vec::new(),
                discord_udp_voice_fired: false,
                blocked_unresolved_clients: true,
                blocked_unresolved_criteria: false,
                has_unresolved_ruleset: false,
            };
        }
        scope.set_val("source_ip_cidr", json!(cidrs));
    }
    if !mac_targets.is_empty() {
        scope.set_val("source_mac_address", json!(mac_targets));
    }
    if !hostnames.is_empty() {
        scope.set_val("source_hostname", json!(hostnames));
    }
    let clash_modes: Vec<String> = cond
        .clash_modes
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if !clash_modes.is_empty() {
        scope.set_val("clash_mode", json!(clash_modes));
    }

    if !cond.source_inbounds.is_empty() {
        let in_tags: Vec<String> = cond
            .source_inbounds
            .iter()
            .map(|id| id.trim())
            .filter(|id| !id.is_empty())
            .map(normalize_source_inbound_tag)
            .collect();
        if !in_tags.is_empty() {
            scope.set_val("inbound", json!(in_tags));
        }
    }

    if !cond.ports.is_empty() {
        insert_port_matchers(&mut scope, &cond.ports, "port", "port_range");
    }
    let mut l4_from_protocol: Vec<String> = Vec::new();
    let mut l7_protocols: Vec<String> = Vec::new();
    for raw_proto in &cond.protocol {
        let trimmed = raw_proto.trim();
        let lower = trimmed.to_ascii_lowercase();
        if matches!(lower.as_str(), "tcp" | "udp") {
            if !l4_from_protocol.contains(&lower) {
                l4_from_protocol.push(lower);
            }
        } else if !trimmed.is_empty() && !l7_protocols.contains(&trimmed.to_string()) {
            l7_protocols.push(trimmed.to_string());
        }
    }
    let l4 = cond.l4_proto.trim().to_ascii_lowercase();
    if !l4.is_empty() && !matches!(l4.as_str(), "all" | "both") {
        scope.set_val("network", json!(l4));
    } else if l4_from_protocol.len() == 1 {
        scope.set_val("network", json!(l4_from_protocol[0]));
    }
    if !cond.source_ports.is_empty() {
        insert_port_matchers(
            &mut scope,
            &cond.source_ports,
            "source_port",
            "source_port_range",
        );
    }
    if !l7_protocols.is_empty() {
        scope.set_val("protocol", json!(l7_protocols));
    }
    if !cond.dscp.is_empty() {
        scope.set_val("dscp", json!(cond.dscp));
    }
    if !cond.time_window.trim().is_empty() {
        match normalize_and_validate_time_window(&cond.time_window) {
            Ok(norm_tw) => {
                scope.set_val("time_window", json!(norm_tw));
            }
            Err(err) => {
                eprintln!(
                    "[tachyon] condition '{}' has invalid time_window '{}': {err} (ignoring schedule)",
                    cond.id, cond.time_window
                );
            }
        }
    }

    let mut rs_tags = Vec::new();
    let mut ru_domain_tags = Vec::new();
    let mut extra_ru_suffixes: Vec<&'static str> = Vec::new();
    let mut excluded_geoip_rule_sets = Vec::new();
    let geoip_inverted = geoip_mode_inverts(&cond.geoip_mode);
    let mut has_telegram = false;
    let mut has_discord = false;
    let mut has_telegram_with_subnets = false;
    let mut has_discord_with_subnets = false;
    let mut unresolved_ruleset_refs = false;
    let low_ram = is_low_ram_device();
    for list_name in &cond.community_lists {
        let clean = list_name.trim();
        if clean.is_empty() {
            continue;
        }
        let clean_lc = clean.to_ascii_lowercase();
        let list_key = clean_lc.strip_prefix("trs-").unwrap_or(&clean_lc);
        let canonical = resolve_tachyon_list_canonical_name(list_key, low_ram);
        if canonical == "telegram" {
            has_telegram = true;
        }
        if canonical == "discord" {
            has_discord = true;
        }
        register_remote_ruleset(
            &mut rs_tags,
            format!("trs-{clean_lc}"),
            format!(
                "https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon/{canonical}.trs"
            ),
            "6h",
            rulesets_dir,
            github_mirror,
            rule_sets,
            seen_rule_sets,
        );
        if cond.community_subnets
            && canonical != "telegram"
            && canonical != "discord"
            && community_service_has_subnet_list(&canonical)
        {
            ensure_community_subnet_ruleset(
                &mut rs_tags,
                &canonical,
                rulesets_dir,
                rule_sets,
                seen_rule_sets,
                enable_ipv6,
            );
        }
    }
    for rset in cond.rule_set.iter().chain(cond.remote_domain_lists.iter()) {
        if !register_ruleset_reference(
            rset,
            false,
            &mut rs_tags,
            &mut has_telegram,
            &mut has_discord,
            rulesets_dir,
            github_mirror,
            rule_sets,
            seen_rule_sets,
            enable_ipv6,
        ) {
            unresolved_ruleset_refs = true;
        }
    }
    for rset_sub in &cond.rule_set_with_subnets {
        if !register_ruleset_reference(
            rset_sub,
            true,
            &mut rs_tags,
            &mut has_telegram_with_subnets,
            &mut has_discord_with_subnets,
            rulesets_dir,
            github_mirror,
            rule_sets,
            seen_rule_sets,
            enable_ipv6,
        ) {
            unresolved_ruleset_refs = true;
        }
    }
    for dlist in &cond.domain_ip_lists {
        if !register_ruleset_reference(
            dlist,
            false,
            &mut rs_tags,
            &mut has_telegram,
            &mut has_discord,
            rulesets_dir,
            github_mirror,
            rule_sets,
            seen_rule_sets,
            enable_ipv6,
        ) {
            unresolved_ruleset_refs = true;
        }
    }
    for slist in &cond.remote_subnet_lists {
        if !register_ruleset_reference(
            slist,
            true,
            &mut rs_tags,
            &mut has_telegram_with_subnets,
            &mut has_discord_with_subnets,
            rulesets_dir,
            github_mirror,
            rule_sets,
            seen_rule_sets,
            enable_ipv6,
        ) {
            unresolved_ruleset_refs = true;
        }
    }
    for code in &cond.geoip_codes {
        let clean = code.trim().to_ascii_lowercase();
        if clean.is_empty() {
            continue;
        }
        let (norm_code, eff_inverted) = if clean == "non-ru" {
            ("ru", !geoip_inverted)
        } else {
            (clean.as_str(), geoip_inverted)
        };
        let target_tags = if eff_inverted {
            &mut excluded_geoip_rule_sets
        } else {
            &mut rs_tags
        };
        register_remote_ruleset(
            target_tags,
            format!("geoip-{norm_code}"),
            format!(
                "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/sing/geo/geoip/{norm_code}.srs"
            ),
            "24h",
            rulesets_dir,
            github_mirror,
            rule_sets,
            seen_rule_sets,
        );
        if inject_ru_domains && !eff_inverted && norm_code == "ru" {
            register_remote_ruleset(
                &mut ru_domain_tags,
                "trs-ru_domains".to_string(),
                "https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon/ru_domains.trs".to_string(),
                "6h",
                rulesets_dir,
                github_mirror,
                rule_sets,
                seen_rule_sets,
            );
            extra_ru_suffixes.extend(["ru", "su", "xn--p1ai"]);
        }
    }
    for code in &cond.geosite_codes {
        let clean = code.trim().to_ascii_lowercase();
        if clean.is_empty() {
            continue;
        }
        register_remote_ruleset(
            &mut rs_tags,
            format!("geosite-{clean}"),
            format!(
                "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/sing/geo/geosite/{clean}.srs"
            ),
            "24h",
            rulesets_dir,
            github_mirror,
            rule_sets,
            seen_rule_sets,
        );
    }
    let mut exact_domains = Vec::new();
    let mut suffix_domains = Vec::new();
    for sfx in extra_ru_suffixes {
        push_unique_str(&mut suffix_domains, sfx);
    }
    let mut keyword_domains = Vec::new();
    let mut regex_domains = Vec::new();
    for raw in cond.domains.iter().chain(cond.user_domains.iter()) {
        let trimmed = raw.trim().trim_end_matches(',').trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("full:") {
            let norm = normalize_domain_ascii(&trimmed[5..]);
            push_unique_str(&mut exact_domains, &norm);
        } else if lower.starts_with("domain:") {
            let norm = normalize_domain_ascii(&trimmed[7..]);
            push_unique_str(&mut suffix_domains, &norm);
        } else if lower.starts_with("domain_suffix:") {
            let norm = normalize_domain_ascii(&trimmed[14..]);
            push_unique_str(&mut suffix_domains, &norm);
        } else if lower.starts_with("keyword:") {
            push_unique_str(&mut keyword_domains, &trimmed[8..].to_ascii_lowercase());
        } else if lower.starts_with("domain_keyword:") {
            push_unique_str(&mut keyword_domains, &trimmed[15..].to_ascii_lowercase());
        } else if lower.starts_with("regex:") {
            push_unique_str(&mut regex_domains, &trimmed[6..]);
        } else if lower.starts_with("domain_regex:") {
            push_unique_str(&mut regex_domains, &trimmed[13..]);
        } else {
            let norm = normalize_domain_ascii(trimmed);
            push_unique_str(&mut suffix_domains, &norm);
        }
    }
    let mut user_ip_cidrs = Vec::new();
    for sub in &cond.user_subnets {
        if let Some(cidr) = parse_valid_cidr_token(sub) {
            if !enable_ipv6 && cidr.contains(':') {
                continue;
            }
            push_unique_str(&mut user_ip_cidrs, &cidr);
        }
    }
    let mut ip_cidrs = Vec::new();
    if cond.use_inline_ruleset
        && (!exact_domains.is_empty()
            || !suffix_domains.is_empty()
            || !keyword_domains.is_empty()
            || !regex_domains.is_empty()
            || !user_ip_cidrs.is_empty())
    {
        let mut inline_rules = Vec::new();
        if !exact_domains.is_empty()
            || !suffix_domains.is_empty()
            || !keyword_domains.is_empty()
            || !regex_domains.is_empty()
        {
            let mut dr = Map::new();
            if !exact_domains.is_empty() {
                dr.set_val("domain", json!(exact_domains));
            }
            if !suffix_domains.is_empty() {
                dr.set_val("domain_suffix", json!(suffix_domains));
            }
            if !keyword_domains.is_empty() {
                dr.set_val("domain_keyword", json!(keyword_domains));
            }
            if !regex_domains.is_empty() {
                dr.set_val("domain_regex", json!(regex_domains));
            }
            inline_rules.push(Value::Object(dr));
        }
        if !user_ip_cidrs.is_empty() {
            inline_rules.push(json!({ "ip_cidr": user_ip_cidrs }));
        }
        let fingerprint = format!(
            "{}#{}",
            cond.id.trim(),
            serde_json::to_string(&inline_rules).unwrap_or_default()
        );
        let inline_tag = custom_ruleset_tag("inline", &fingerprint);
        if !rs_tags.contains(&inline_tag) {
            rs_tags.push(inline_tag.clone());
        }
        if !seen_rule_sets.contains_key(&inline_tag) {
            seen_rule_sets.insert(inline_tag.clone(), true);
            rule_sets.push(json!({
                "tag": inline_tag,
                "type": "inline",
                "format": "source",
                "rules": inline_rules
            }));
        }
    } else {
        if !exact_domains.is_empty()
            || !suffix_domains.is_empty()
            || !keyword_domains.is_empty()
            || !regex_domains.is_empty()
        {
            let mut b = Map::new();
            if !exact_domains.is_empty() {
                b.set_val("domain", json!(exact_domains));
            }
            if !suffix_domains.is_empty() {
                b.set_val("domain_suffix", json!(suffix_domains));
            }
            if !keyword_domains.is_empty() {
                b.set_val("domain_keyword", json!(keyword_domains));
            }
            if !regex_domains.is_empty() {
                b.set_val("domain_regex", json!(regex_domains));
            }
            branches.push(b);
        }
        ip_cidrs.extend(user_ip_cidrs);
    }

    if !ru_domain_tags.is_empty() {
        let mut b = Map::new();
        b.set_val("rule_set", json!(ru_domain_tags));
        branches.push(b);
    }
    if !rs_tags.is_empty() {
        let mut b = Map::new();
        b.set_val("rule_set", json!(rs_tags));
        branches.push(b);
    }

    if (cond.community_subnets && has_telegram) || has_telegram_with_subnets {
        for sub in DEFAULT_TELEGRAM_SUBNETS {
            if enable_ipv6 || !sub.contains(':') {
                push_unique_str(&mut ip_cidrs, sub);
            }
        }
    }
    if (cond.community_subnets && has_discord) || has_discord_with_subnets {
        for sub in DISCORD_DEDICATED_SUBNETS {
            if enable_ipv6 || !sub.contains(':') {
                push_unique_str(&mut ip_cidrs, sub);
            }
        }
    }
    if !ip_cidrs.is_empty() {
        let mut b = Map::new();
        b.set_val("ip_cidr", json!(ip_cidrs));
        branches.push(b);
    }

    if ((has_discord && cond.community_subnets) || has_discord_with_subnets)
        && cond.ports.is_empty()
    {
        let mut voice_cidrs: Vec<String> = DEFAULT_DISCORD_VOICE_SUBNETS_V4
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        if enable_ipv6 {
            voice_cidrs.push(DISCORD_VOICE_SUBNET_V6.to_string());
        }
        if l4.is_empty() || l4 == "all" || l4 == "both" || l4 == "udp" {
            let mut b = Map::new();
            b.set_str("network", "udp");
            b.set_val("port_range", json!(DISCORD_VOICE_PORT_RANGES));
            b.set_val("ip_cidr", json!(voice_cidrs));
            branches.push(b);
            discord_udp_voice_fired = true;
        }
    }

    let blocked_unresolved_criteria = unresolved_ruleset_refs
        && ((branches.is_empty() && excluded_geoip_rule_sets.is_empty()) || cond.invert);
    AtomicConditionParts {
        scope,
        branches,
        excluded_geoip_rule_sets,
        discord_udp_voice_fired,
        blocked_unresolved_clients: false,
        blocked_unresolved_criteria,
        has_unresolved_ruleset: unresolved_ruleset_refs,
    }
}

fn build_atomic_single_rule(
    mut parts: AtomicConditionParts,
    invert: bool,
    outbound_tag: Option<&str>,
) -> Option<Value> {
    if parts.blocked_unresolved_clients
        || parts.blocked_unresolved_criteria
        || (parts.branches.is_empty()
            && parts.scope.is_empty()
            && parts.excluded_geoip_rule_sets.is_empty())
    {
        return None;
    }
    if !parts.excluded_geoip_rule_sets.is_empty() {
        let excluded_geoip = std::mem::take(&mut parts.excluded_geoip_rule_sets);
        if parts.branches.is_empty() && parts.scope.is_empty() {
            let mut geo_obj = Map::new();
            geo_obj.set_val("rule_set", json!(excluded_geoip));
            if !invert {
                geo_obj.set_bool("invert", true);
            }
            if let Some(tag) = outbound_tag {
                geo_obj.set_val("outbound", json!(tag));
            }
            return Some(Value::Object(geo_obj));
        }
        let base_val = build_atomic_single_rule(parts, false, None)?;
        let geo_sub = json!({
            "rule_set": excluded_geoip,
            "invert": true
        });
        let can_append = base_val.as_object().is_some_and(|obj| {
            obj.get("type").and_then(Value::as_str) == Some("logical")
                && obj.get("mode").and_then(Value::as_str) == Some("and")
                && !obj.get("invert").and_then(Value::as_bool).unwrap_or(false)
                && obj.get("rules").is_some_and(Value::is_array)
        });
        let mut combined = if can_append && let Value::Object(mut m) = base_val {
            if let Some(arr) = m.get_mut("rules").and_then(Value::as_array_mut) {
                arr.push(geo_sub);
            }
            m
        } else {
            let mut and_obj = Map::new();
            and_obj.set_str("type", "logical");
            and_obj.set_str("mode", "and");
            and_obj.set_val("rules", json!([base_val, geo_sub]));
            and_obj
        };
        if invert {
            combined.set_bool("invert", true);
        }
        if let Some(tag) = outbound_tag {
            combined.set_val("outbound", json!(tag));
        }
        return Some(Value::Object(combined));
    }
    if parts.branches.is_empty() {
        if invert {
            parts.scope.set_bool("invert", true);
        }
        if let Some(tag) = outbound_tag {
            parts.scope.set_val("outbound", json!(tag));
        }
        return Some(Value::Object(parts.scope));
    }
    if parts.branches.len() == 1 {
        let mut branch = parts.branches.into_iter().next().unwrap();
        if !invert || parts.scope.is_empty() {
            let mut r = parts.scope;
            for (k, v) in branch {
                r.insert(k, v);
            }
            if invert {
                r.set_bool("invert", true);
            }
            if let Some(tag) = outbound_tag {
                r.set_val("outbound", json!(tag));
            }
            return Some(Value::Object(r));
        }
        branch.set_bool("invert", true);
        let mut and_obj = Map::new();
        and_obj.set_str("type", "logical");
        and_obj.set_str("mode", "and");
        and_obj.insert(
            "rules".into(),
            json!([Value::Object(parts.scope), Value::Object(branch)]),
        );
        if let Some(tag) = outbound_tag {
            and_obj.set_val("outbound", json!(tag));
        }
        return Some(Value::Object(and_obj));
    }

    let branch_vals: Vec<Value> = parts.branches.into_iter().map(Value::Object).collect();
    let mut or_obj = Map::new();
    or_obj.set_str("type", "logical");
    or_obj.set_str("mode", "or");
    or_obj.insert("rules".into(), Value::Array(branch_vals));
    if invert {
        or_obj.set_bool("invert", true);
    }
    if parts.scope.is_empty() {
        if let Some(tag) = outbound_tag {
            or_obj.set_val("outbound", json!(tag));
        }
        return Some(Value::Object(or_obj));
    }

    let mut and_obj = Map::new();
    and_obj.set_str("type", "logical");
    and_obj.set_str("mode", "and");
    and_obj.insert(
        "rules".into(),
        json!([Value::Object(parts.scope), Value::Object(or_obj)]),
    );
    if let Some(tag) = outbound_tag {
        and_obj.set_val("outbound", json!(tag));
    }
    Some(Value::Object(and_obj))
}

fn collect_condition_exclusion_subrules(
    cond: &TrafficCondition,
    enable_ipv6: bool,
) -> (Vec<Value>, Vec<Value>) {
    let mut cond_exc_subs = build_excluded_protocol_subrules(&cond.excluded_protocol);
    cond_exc_subs.extend(build_excluded_subnet_subrules(
        &cond.exclude_subnets,
        enable_ipv6,
    ));
    cond_exc_subs.extend(build_excluded_port_subrules(&cond.exclude_ports));
    let mut cond_exc_dom_subs = build_excluded_domain_subrules(&cond.exclude_domains);
    cond_exc_dom_subs.extend(build_excluded_source_ip_subrules(
        &cond.exclude_client_ips,
        enable_ipv6,
    ));
    (cond_exc_dom_subs, cond_exc_subs)
}

#[allow(clippy::too_many_arguments)]
fn build_condition_rule(
    cond: &TrafficCondition,
    cond_map: &HashMap<&str, &TrafficCondition>,
    outbound_tag: &str,
    rulesets_dir: &str,
    github_mirror: &str,
    rule_sets: &mut Vec<Value>,
    seen_rule_sets: &mut HashMap<String, bool>,
    enable_ipv6: bool,
    inject_ru_domains: bool,
    outbounds: &mut [Value],
    depth: usize,
    in_negation: bool,
) -> Option<Value> {
    if depth > 8 {
        return None;
    }
    let ctype = cond.condition_type.trim().to_ascii_lowercase();
    let effective_negation = in_negation || ctype == "not" || cond.invert;
    if matches!(
        ctype.as_str(),
        "all" | "any" | "not" | "composite" | "and" | "or"
    ) && !cond.children.is_empty()
    {
        let mut sub_rules = Vec::new();
        let mut enabled_child_count = 0usize;
        let mut missing_child = false;
        let mut disabled_child = false;
        for child_id in &cond.children {
            let trimmed_id = child_id.trim();
            if trimmed_id.is_empty() {
                continue;
            }
            let Some(child_cond) = cond_map.get(trimmed_id).copied() else {
                missing_child = true;
                continue;
            };
            if child_cond.enabled {
                enabled_child_count += 1;
                if let Some(mut child_val) = build_condition_rule(
                    child_cond,
                    cond_map,
                    outbound_tag,
                    rulesets_dir,
                    github_mirror,
                    rule_sets,
                    seen_rule_sets,
                    enable_ipv6,
                    inject_ru_domains,
                    outbounds,
                    depth + 1,
                    effective_negation,
                ) {
                    if let Some(m) = child_val.as_object_mut() {
                        m.remove("outbound");
                    }
                    let (child_exc_dom_subs, child_exc_subs) =
                        collect_condition_exclusion_subrules(child_cond, enable_ipv6);
                    let wrapped_child = wrap_rule_with_inverted_subrules(
                        child_val,
                        &child_exc_dom_subs,
                        &child_exc_subs,
                    );
                    sub_rules.push(wrapped_child);
                }
            } else {
                disabled_child = true;
            }
        }
        let is_all_composite = matches!(ctype.as_str(), "all" | "and" | "composite");
        if (is_all_composite || ctype == "not" || effective_negation)
            && (sub_rules.len() < enabled_child_count
                || missing_child
                || (is_all_composite && disabled_child))
        {
            return None;
        }
        if !sub_rules.is_empty() {
            let parent_parts = collect_atomic_condition_parts(
                cond,
                rulesets_dir,
                github_mirror,
                rule_sets,
                seen_rule_sets,
                enable_ipv6,
                inject_ru_domains,
            );
            if parent_parts.blocked_unresolved_clients
                || parent_parts.blocked_unresolved_criteria
                || (effective_negation && parent_parts.has_unresolved_ruleset)
            {
                return None;
            }
            let mut log_obj = Map::new();
            log_obj.set_str("type", "logical");
            log_obj.insert(
                "mode".into(),
                json!(if matches!(ctype.as_str(), "any" | "or") {
                    "or"
                } else {
                    "and"
                }),
            );
            log_obj.insert("rules".into(), Value::Array(sub_rules));
            if ctype == "not" || cond.invert {
                log_obj.set_bool("invert", true);
            }
            if !parent_parts.branches.is_empty()
                || !parent_parts.excluded_geoip_rule_sets.is_empty()
            {
                let parent_rule = build_atomic_single_rule(parent_parts, false, None)?;
                let mut and_obj = Map::new();
                and_obj.set_str("type", "logical");
                and_obj.set_str("mode", "and");
                and_obj.set_val("rules", json!([parent_rule, Value::Object(log_obj)]));
                and_obj.set_val("outbound", json!(outbound_tag));
                let mut val = Value::Object(and_obj);
                apply_route_overrides_to_rule(
                    &mut val,
                    &cond.override_address,
                    cond.override_port,
                    &cond.udp_timeout,
                );
                return Some(val);
            }
            if !parent_parts.scope.is_empty() {
                let mut and_obj = Map::new();
                and_obj.set_str("type", "logical");
                and_obj.set_str("mode", "and");
                and_obj.insert(
                    "rules".into(),
                    json!([Value::Object(parent_parts.scope), Value::Object(log_obj)]),
                );
                and_obj.set_val("outbound", json!(outbound_tag));
                let mut val = Value::Object(and_obj);
                apply_route_overrides_to_rule(
                    &mut val,
                    &cond.override_address,
                    cond.override_port,
                    &cond.udp_timeout,
                );
                return Some(val);
            }
            log_obj.set_val("outbound", json!(outbound_tag));
            let mut val = Value::Object(log_obj);
            apply_route_overrides_to_rule(
                &mut val,
                &cond.override_address,
                cond.override_port,
                &cond.udp_timeout,
            );
            return Some(val);
        }
        return None;
    }

    let parts = collect_atomic_condition_parts(
        cond,
        rulesets_dir,
        github_mirror,
        rule_sets,
        seen_rule_sets,
        enable_ipv6,
        inject_ru_domains,
    );
    if effective_negation && parts.has_unresolved_ruleset {
        return None;
    }
    if parts.discord_udp_voice_fired && !effective_negation {
        enable_desync_udp_fake(outbounds, outbound_tag);
    }
    let mut val = build_atomic_single_rule(parts, cond.invert, Some(outbound_tag))?;
    apply_route_overrides_to_rule(
        &mut val,
        &cond.override_address,
        cond.override_port,
        &cond.udp_timeout,
    );
    Some(val)
}

#[allow(clippy::too_many_arguments)]
fn compile_single_section_condition_subrule(
    cond: &TrafficCondition,
    cond_map: &HashMap<&str, &TrafficCondition>,
    outbound_tag: &str,
    rulesets_dir: &str,
    github_mirror: &str,
    rule_sets: &mut Vec<Value>,
    seen_rule_sets: &mut HashMap<String, bool>,
    enable_ipv6: bool,
    inject_ru_domains: bool,
    outbounds: &mut [Value],
    in_negation: bool,
) -> Option<Value> {
    let cond_owned;
    let eff_cond = if cond.geoip_mode.trim().is_empty() && !cond.geoip_codes.is_empty() {
        let mut c = cond.clone();
        c.geoip_mode = "include".to_string();
        cond_owned = c;
        &cond_owned
    } else {
        cond
    };
    let mut sub_val = build_condition_rule(
        eff_cond,
        cond_map,
        outbound_tag,
        rulesets_dir,
        github_mirror,
        rule_sets,
        seen_rule_sets,
        enable_ipv6,
        inject_ru_domains,
        outbounds,
        0,
        in_negation,
    )?;
    if let Some(m) = sub_val.as_object_mut() {
        m.remove("outbound");
    }
    let (cond_exc_dom_subs, cond_exc_subs) =
        collect_condition_exclusion_subrules(eff_cond, enable_ipv6);
    Some(wrap_rule_with_inverted_subrules(
        sub_val,
        &cond_exc_dom_subs,
        &cond_exc_subs,
    ))
}

enum BoolExprCompile {
    Rule(Value),
    Disabled,
    Unresolved,
}

#[allow(clippy::too_many_arguments)]
fn compile_section_condition_bool_expr(
    expr: &crate::store::ConditionBoolExpr,
    cond_map: &HashMap<&str, &TrafficCondition>,
    outbound_tag: &str,
    rulesets_dir: &str,
    github_mirror: &str,
    rule_sets: &mut Vec<Value>,
    seen_rule_sets: &mut HashMap<String, bool>,
    enable_ipv6: bool,
    inject_ru_domains: bool,
    outbounds: &mut [Value],
    in_negation: bool,
) -> Option<Value> {
    match compile_section_condition_bool_expr_inner(
        expr,
        cond_map,
        outbound_tag,
        rulesets_dir,
        github_mirror,
        rule_sets,
        seen_rule_sets,
        enable_ipv6,
        inject_ru_domains,
        outbounds,
        in_negation,
    ) {
        BoolExprCompile::Rule(v) => Some(v),
        BoolExprCompile::Disabled | BoolExprCompile::Unresolved => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn compile_section_condition_bool_expr_inner(
    expr: &crate::store::ConditionBoolExpr,
    cond_map: &HashMap<&str, &TrafficCondition>,
    outbound_tag: &str,
    rulesets_dir: &str,
    github_mirror: &str,
    rule_sets: &mut Vec<Value>,
    seen_rule_sets: &mut HashMap<String, bool>,
    enable_ipv6: bool,
    inject_ru_domains: bool,
    outbounds: &mut [Value],
    in_negation: bool,
) -> BoolExprCompile {
    match expr {
        crate::store::ConditionBoolExpr::Cond(cid) => {
            let Some(cond) = cond_map.get(cid.trim()).copied() else {
                return BoolExprCompile::Disabled;
            };
            if !cond.enabled {
                return BoolExprCompile::Disabled;
            }
            match compile_single_section_condition_subrule(
                cond,
                cond_map,
                outbound_tag,
                rulesets_dir,
                github_mirror,
                rule_sets,
                seen_rule_sets,
                enable_ipv6,
                inject_ru_domains,
                outbounds,
                in_negation,
            ) {
                Some(rule) => BoolExprCompile::Rule(rule),
                None => BoolExprCompile::Unresolved,
            }
        }
        crate::store::ConditionBoolExpr::Not(inner) => {
            match compile_section_condition_bool_expr_inner(
                inner,
                cond_map,
                outbound_tag,
                rulesets_dir,
                github_mirror,
                rule_sets,
                seen_rule_sets,
                enable_ipv6,
                inject_ru_domains,
                outbounds,
                true,
            ) {
                BoolExprCompile::Rule(inner_rule) => BoolExprCompile::Rule(json!({
                    "type": "logical",
                    "mode": "or",
                    "invert": true,
                    "rules": [inner_rule]
                })),
                other => other,
            }
        }
        crate::store::ConditionBoolExpr::And(items) => {
            let mut branches = Vec::with_capacity(items.len());
            for item in items {
                match compile_section_condition_bool_expr_inner(
                    item,
                    cond_map,
                    outbound_tag,
                    rulesets_dir,
                    github_mirror,
                    rule_sets,
                    seen_rule_sets,
                    enable_ipv6,
                    inject_ru_domains,
                    outbounds,
                    in_negation,
                ) {
                    BoolExprCompile::Rule(branch) => branches.push(branch),
                    BoolExprCompile::Disabled => return BoolExprCompile::Disabled,
                    BoolExprCompile::Unresolved => return BoolExprCompile::Unresolved,
                }
            }
            if branches.is_empty() {
                BoolExprCompile::Disabled
            } else if branches.len() == 1 {
                BoolExprCompile::Rule(branches.pop().unwrap())
            } else {
                BoolExprCompile::Rule(json!({
                    "type": "logical",
                    "mode": "and",
                    "rules": branches
                }))
            }
        }
        crate::store::ConditionBoolExpr::Or(items) => {
            let mut branches = Vec::with_capacity(items.len());
            let mut saw_unresolved = false;
            for item in items {
                match compile_section_condition_bool_expr_inner(
                    item,
                    cond_map,
                    outbound_tag,
                    rulesets_dir,
                    github_mirror,
                    rule_sets,
                    seen_rule_sets,
                    enable_ipv6,
                    inject_ru_domains,
                    outbounds,
                    in_negation,
                ) {
                    BoolExprCompile::Rule(branch) => branches.push(branch),
                    BoolExprCompile::Disabled => continue,
                    BoolExprCompile::Unresolved => {
                        if in_negation {
                            return BoolExprCompile::Unresolved;
                        }
                        saw_unresolved = true;
                    }
                }
            }
            if branches.is_empty() {
                if saw_unresolved {
                    BoolExprCompile::Unresolved
                } else {
                    BoolExprCompile::Disabled
                }
            } else if branches.len() == 1 {
                BoolExprCompile::Rule(branches.pop().unwrap())
            } else {
                BoolExprCompile::Rule(json!({
                    "type": "logical",
                    "mode": "or",
                    "rules": branches
                }))
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_condition_rules(
    cond: &TrafficCondition,
    cond_map: &HashMap<&str, &TrafficCondition>,
    outbound_tag: &str,
    rulesets_dir: &str,
    github_mirror: &str,
    rule_sets: &mut Vec<Value>,
    seen_rule_sets: &mut HashMap<String, bool>,
    enable_ipv6: bool,
    pre_resolve_ip: bool,
    resolve_dns_server: Option<&str>,
    inject_ru_domains: bool,
    outbounds: &mut [Value],
) -> Vec<Value> {
    let (cond_exc_dom_subs, cond_exc_subs) =
        collect_condition_exclusion_subrules(cond, enable_ipv6);
    let ctype = cond.condition_type.trim().to_ascii_lowercase();
    if matches!(
        ctype.as_str(),
        "all" | "any" | "not" | "composite" | "and" | "or"
    ) && !cond.children.is_empty()
    {
        return build_condition_rule(
            cond,
            cond_map,
            outbound_tag,
            rulesets_dir,
            github_mirror,
            rule_sets,
            seen_rule_sets,
            enable_ipv6,
            inject_ru_domains,
            outbounds,
            0,
            false,
        )
        .into_iter()
        .map(|r| {
            let mut wrapped =
                wrap_rule_with_inverted_subrules(r, &cond_exc_dom_subs, &cond_exc_subs);
            apply_route_overrides_to_rule(
                &mut wrapped,
                &cond.override_address,
                cond.override_port,
                &cond.udp_timeout,
            );
            wrapped
        })
        .collect();
    }

    let parts = collect_atomic_condition_parts(
        cond,
        rulesets_dir,
        github_mirror,
        rule_sets,
        seen_rule_sets,
        enable_ipv6,
        inject_ru_domains,
    );
    if parts.blocked_unresolved_clients || parts.blocked_unresolved_criteria {
        return Vec::new();
    }
    if parts.discord_udp_voice_fired && !cond.invert {
        enable_desync_udp_fake(outbounds, outbound_tag);
    }
    if cond.invert {
        return build_atomic_single_rule(parts, true, Some(outbound_tag))
            .into_iter()
            .map(|r| {
                let mut wrapped =
                    wrap_rule_with_inverted_subrules(r, &cond_exc_dom_subs, &cond_exc_subs);
                apply_route_overrides_to_rule(
                    &mut wrapped,
                    &cond.override_address,
                    cond.override_port,
                    &cond.udp_timeout,
                );
                wrapped
            })
            .collect();
    }
    if parts.branches.is_empty() {
        return build_atomic_single_rule(parts, false, Some(outbound_tag))
            .into_iter()
            .map(|r| {
                let mut wrapped =
                    wrap_rule_with_inverted_subrules(r, &cond_exc_dom_subs, &cond_exc_subs);
                apply_route_overrides_to_rule(
                    &mut wrapped,
                    &cond.override_address,
                    cond.override_port,
                    &cond.udp_timeout,
                );
                wrapped
            })
            .collect();
    }

    let mut route_exc_subs = cond_exc_subs;
    if !parts.excluded_geoip_rule_sets.is_empty() {
        route_exc_subs.push(json!({
            "rule_set": parts.excluded_geoip_rule_sets,
            "invert": true
        }));
    }

    let mut out_rules = Vec::new();
    for branch in parts.branches {
        let dns_rs = extract_dns_domain_rule_sets(&branch, rule_sets);
        if pre_resolve_ip
            && (branch.contains_key("domain_suffix")
                || branch.contains_key("domain")
                || branch.contains_key("domain_keyword")
                || branch.contains_key("domain_regex")
                || dns_rs.is_some())
        {
            let mut resolve_rule = parts.scope.clone();
            for (k, v) in &branch {
                if k == "ip_cidr" {
                    continue;
                }
                if k == "rule_set" {
                    if let Some(ref filtered_rs) = dns_rs {
                        resolve_rule.insert(k.clone(), json!(filtered_rs));
                    }
                    continue;
                }
                resolve_rule.insert(k.clone(), v.clone());
            }
            resolve_rule.set_str("action", "resolve");
            if let Some(srv) = resolve_dns_server {
                resolve_rule.set_val("server", json!(srv));
            }
            out_rules.push(wrap_rule_with_inverted_subrules(
                Value::Object(resolve_rule),
                &cond_exc_dom_subs,
                &[],
            ));
        }

        let mut route_rule = parts.scope.clone();
        for (k, v) in branch {
            route_rule.insert(k, v);
        }
        route_rule.set_val("outbound", json!(outbound_tag));
        let mut wrapped = wrap_rule_with_inverted_subrules(
            Value::Object(route_rule),
            &cond_exc_dom_subs,
            &route_exc_subs,
        );
        apply_route_overrides_to_rule(
            &mut wrapped,
            &cond.override_address,
            cond.override_port,
            &cond.udp_timeout,
        );
        out_rules.push(wrapped);
    }
    out_rules
}
