//! Pure-Rust cryptographic generators, secret redaction, and NAND-safe atomic file writers.

use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as B64_STD, URL_SAFE_NO_PAD as B64_URL};
#[cfg(feature = "warp-auto")]
use p256::elliptic_curve::pkcs8::AssociatedOid as _;
#[cfg(feature = "warp-auto")]
use p256::elliptic_curve::sec1::ToEncodedPoint as _;
#[cfg(feature = "warp-auto")]
use p256::pkcs8::{EncodePublicKey, LineEnding};
#[cfg(feature = "warp-auto")]
use p256::{NistP256, SecretKey};
use rand::RngCore;
#[cfg(feature = "warp-auto")]
use sec1::der::Encode as _;
#[cfg(feature = "warp-auto")]
use sec1::{EcParameters, EcPrivateKey};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};

#[derive(Debug, Clone, Serialize)]
pub struct X25519Keypair {
    pub private_key: String,
    pub public_key: String,
}

/// Generate a RFC 4122 UUIDv4 string.
pub fn generate_uuid_v4() -> String {
    let mut b = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0],
        b[1],
        b[2],
        b[3],
        b[4],
        b[5],
        b[6],
        b[7],
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
    )
}

/// Encode bytes to lowercase hex without per-byte heap allocations.
pub fn bytes_to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Constant-time string equality check for secrets, tokens, and password hashes.
pub fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn generate_x25519_raw() -> ([u8; 32], [u8; 32]) {
    let mut raw = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut raw);
    let secret = StaticSecret::from(raw);
    let public = PublicKey::from(&secret);
    (secret.to_bytes(), *public.as_bytes())
}

/// Generate an X25519 keypair in URL-safe base64 without padding (used by REALITY).
pub fn generate_reality_keypair() -> X25519Keypair {
    let (priv_b, pub_b) = generate_x25519_raw();
    X25519Keypair {
        private_key: B64_URL.encode(priv_b),
        public_key: B64_URL.encode(pub_b),
    }
}

/// Generate an X25519 keypair in standard base64 with padding (used by WireGuard / AmneziaWG).
pub fn generate_wg_keypair() -> X25519Keypair {
    let (priv_b, pub_b) = generate_x25519_raw();
    X25519Keypair {
        private_key: B64_STD.encode(priv_b),
        public_key: B64_STD.encode(pub_b),
    }
}

/// Validate a standard base64 WireGuard / AmneziaWG 32-byte key (rejecting all-zero keys).
#[cfg(feature = "server-inbounds")]
pub fn is_valid_wg_key(key_b64: &str) -> bool {
    let Ok(bytes) = B64_STD.decode(key_b64.trim()) else {
        return false;
    };
    bytes.len() == 32 && bytes.iter().any(|&b| b != 0)
}

/// Derive the X25519 public key from a standard base64 WireGuard / AmneziaWG private key.
#[cfg(feature = "server-inbounds")]
pub fn derive_wg_public_key(private_key_b64: &str) -> Option<String> {
    let bytes = B64_STD.decode(private_key_b64.trim()).ok()?;
    if bytes.len() != 32 || bytes.iter().all(|&b| b == 0) {
        return None;
    }
    let arr: [u8; 32] = bytes.try_into().ok()?;
    let secret = StaticSecret::from(arr);
    let public = PublicKey::from(&secret);
    Some(B64_STD.encode(public.as_bytes()))
}

/// Generate a Shadowsocks-2022 base64 PSK (16 bytes for aes-128-gcm, 32 bytes for 256/chacha20).
pub fn generate_ss2022_key(method: &str) -> String {
    let len = if method.contains("128") { 16 } else { 32 };
    let mut buf = vec![0u8; len];
    rand::thread_rng().fill_bytes(&mut buf);
    B64_STD.encode(&buf)
}

/// Generate a random hex `short_id` for REALITY (8 hex chars = 4 bytes by default).
pub fn generate_short_id(byte_len: usize) -> String {
    generate_hex(byte_len.clamp(1, 8))
}

/// Generate an alphanumeric token (used for subscription IDs, passwords, session tokens).
pub fn generate_alnum(len: usize) -> String {
    const CHARSET: &[u8] = b"abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut buf = vec![0u8; len];
    rand::thread_rng().fill_bytes(&mut buf);
    buf.into_iter()
        .map(|b| CHARSET[(b as usize) % CHARSET.len()] as char)
        .collect()
}

/// Generate a hex string of `byte_len` random bytes.
pub fn generate_hex(byte_len: usize) -> String {
    let mut buf = vec![0u8; byte_len];
    rand::thread_rng().fill_bytes(&mut buf);
    bytes_to_hex(&buf)
}

/// Salted PBKDF-like iterated SHA-256 password hash (pure Rust, zero external C deps).
pub fn hash_password(password: &str, salt: &str) -> String {
    let mut acc = [0u8; 32];
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update(b":");
    hasher.update(password.as_bytes());
    acc.copy_from_slice(&hasher.finalize());
    for round in 0..10_000u32 {
        let mut h = Sha256::new();
        h.update(acc);
        h.update(round.to_le_bytes());
        h.update(salt.as_bytes());
        acc.copy_from_slice(&h.finalize());
    }
    bytes_to_hex(&acc)
}

pub fn verify_password(password: &str, salt: &str, expected_hex: &str) -> bool {
    let actual = hash_password(password, salt);
    constant_time_eq(&actual, expected_hex)
}

/// Check if a JSON/UCI field key holds sensitive credentials that must be scrubbed.
pub fn is_sensitive_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k.contains("password")
        || k.contains("pass_hash")
        || k.contains("pass_salt")
        || k.contains("secret")
        || k.contains("private_key")
        || k.contains("preshared_key")
        || k.contains("pre_shared_key")
        || k.contains("client_key")
        || k.contains("static_key")
        || k.contains("tls_auth_key")
        || k.contains("tls_crypt_key")
        || k == "key"
        || k.contains("api_key")
        || k.contains("bot_token")
        || k.contains("auth_key")
        || k.contains("token")
        || k.contains("uuid")
        || k.contains("sub_web_page_url")
        || k.contains("web_page_url")
        || k.contains("webpageurl")
        || k.contains("subscription_url")
        || k.contains("subscription_link")
        || k.contains("sub_url")
        || k.contains("raw_links")
        || k.contains("raw_config")
        || k.contains("proxy_links")
        || k.contains("proxy_url")
        || k.contains("outbound_json")
        || k.contains("custom_json")
        || k.contains("inbound_json")
        || k.contains("amnezia_config")
        || k.contains("amnezia_conf")
        || k == "amnezia_premium_key"
        || k == "amnezia_wg_privkey"
        || k.contains("openvpn_key")
        || k.contains("openvpn_tls_auth")
        || k.contains("openvpn_tls_crypt")
        || k.contains("openvpn_cert")
        || k.contains("openvpn_config")
        || k == "psk"
        || k.ends_with("_psk")
        || k.contains("short_id")
        || k.contains("public_key")
        || k.contains("crypto_key")
        || k.contains("protection_key")
        || k.contains("cookie")
        || matches!(
            k.as_str(),
            "csqtt_hashes"
                | "csqtt_uri"
                | "masque_uri"
                | "warp_flow_uri"
                | "raw_uri"
                | "naive_extra_headers"
                | "hwid"
                | "sub_id"
                | "auth_str"
                | "sub_support_url"
                | "sub_title"
                | "sub_announce"
                | "masque_configs"
        )
}

fn is_extra_star_sensitive_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    is_sensitive_key(&k)
        || matches!(
            k.as_str(),
            "subscription_urls"
                | "urltest_proxy_links"
                | "selector_proxy_links"
                | "selector_proxy_links_text"
                | "urltest_proxy_links_text"
                | "proxy_links_text"
                | "outbound_jsons"
                | "amnezia_configs"
                | "selector_amnezia_configs"
                | "amnezia_conf_text"
                | "fallback_socks"
                | "tls_key"
                | "client_key"
                | "client_certificate"
                | "allowed_chat_ids"
                | "chat_id"
                | "admin_ids"
                | "hwid_token"
                | "user_agent"
                | "warp_account_id"
                | "server_users"
        )
}

fn is_private_host_or_identity_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    matches!(
        k.as_str(),
        "server"
            | "server_name"
            | "sni"
            | "endpoint"
            | "endpoints"
            | "public_host"
            | "wan_ip"
            | "wan_ipv6"
            | "public_host_ips"
            | "username"
            | "user"
            | "email"
            | "mac"
            | "mac_address"
            | "bssid"
            | "ssid"
            | "device_id"
            | "serial"
            | "awg_endpoint"
            | "awg_server_address"
            | "warp_endpoint_host"
            | "masque_server"
            | "openvpn_server"
            | "openconnect_server"
            | "tewfai_server"
            | "trusttunnel_server"
            | "shadowtls_server"
            | "mieru_server"
            | "snell_server"
            | "naive_server"
            | "anytls_server"
            | "anytls_sni"
            | "naive_sni"
            | "tewfai_sni"
            | "trusttunnel_sni"
            | "openconnect_sni"
            | "reality_handshake_server"
            | "transport_host"
            | "transport_hosts"
            | "transport_path"
            | "tailscale_control_url"
            | "tailscale_exit_node"
            | "tailscale_hostname"
            | "dns_mtls_endpoint"
            | "amnezia_premium_endpoint"
            | "exit_ip"
            | "router_ip"
            | "fakeip_exit_ip"
            | "control_exit_ip"
    )
}

fn is_safe_diagnostic_host(raw: &str) -> bool {
    let s = raw.trim().to_ascii_lowercase();
    let host = s
        .strip_prefix('[')
        .and_then(|rest| rest.split(']').next())
        .unwrap_or_else(|| {
            if let Some((h, port)) = s.rsplit_once(':')
                && !h.contains(':')
                && port.chars().all(|c| c.is_ascii_digit())
            {
                h
            } else {
                s.as_str()
            }
        })
        .trim_end_matches('.');

    if host.is_empty()
        || matches!(
            host,
            "localhost"
                | "127.0.0.1"
                | "::1"
                | "0.0.0.0"
                | "1.1.1.1"
                | "1.0.0.1"
                | "8.8.8.8"
                | "8.8.4.4"
                | "9.9.9.9"
                | "149.112.112.112"
                | "94.140.14.14"
                | "94.140.15.15"
                | "dns.google"
                | "cloudflare-dns.com"
                | "dns.cloudflare.com"
                | "dns.quad9.net"
                | "dns.adguard-dns.com"
                | "dns-ai.ru"
                | "github.com"
                | "api.github.com"
                | "raw.githubusercontent.com"
                | "cdn.jsdelivr.net"
                | "fastly.jsdelivr.net"
                | "controlplane.tailscale.com"
        )
        || host.ends_with(".joindns4.eu")
        || host.ends_with(".dns-ai.ru")
    {
        return true;
    }

    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || (v4.octets()[0] == 198 && (v4.octets()[1] == 18 || v4.octets()[1] == 19))
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
            }
        };
    }

    false
}

fn is_safe_diagnostic_http_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    let Some(rest) = rest else {
        return false;
    };
    if rest.contains('@') {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    is_safe_diagnostic_host(authority)
}

fn mask_uuids_and_macs_with_stars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // Canonical UUID: 8-4-4-4-12 hex digits
        if i + 36 <= bytes.len()
            && bytes[i + 8] == b'-'
            && bytes[i + 13] == b'-'
            && bytes[i + 18] == b'-'
            && bytes[i + 23] == b'-'
        {
            let prev_ok = i == 0 || !bytes[i - 1].is_ascii_hexdigit();
            let next_ok = i + 36 == bytes.len() || !bytes[i + 36].is_ascii_hexdigit();
            let hex_ok = [0..8, 9..13, 14..18, 19..23, 24..36].into_iter().all(|r| {
                bytes[i + r.start..i + r.end]
                    .iter()
                    .all(u8::is_ascii_hexdigit)
            });
            if prev_ok && next_ok && hex_ok {
                out.push_str("***");
                i += 36;
                continue;
            }
        }
        // MAC address: xx:xx:xx:xx:xx:xx
        if i + 17 <= bytes.len()
            && bytes[i + 2] == b':'
            && bytes[i + 5] == b':'
            && bytes[i + 8] == b':'
            && bytes[i + 11] == b':'
            && bytes[i + 14] == b':'
        {
            let prev_ok = i == 0 || (!bytes[i - 1].is_ascii_hexdigit() && bytes[i - 1] != b':');
            let next_ok = i + 17 == bytes.len()
                || (!bytes[i + 17].is_ascii_hexdigit() && bytes[i + 17] != b':');
            let hex_ok = [0, 3, 6, 9, 12, 15].into_iter().all(|off| {
                bytes[i + off].is_ascii_hexdigit() && bytes[i + off + 1].is_ascii_hexdigit()
            });
            if prev_ok && next_ok && hex_ok {
                let slice = &input[i..i + 17];
                if !slice.eq_ignore_ascii_case("00:00:00:00:00:00")
                    && !slice.eq_ignore_ascii_case("ff:ff:ff:ff:ff:ff")
                {
                    out.push_str("***");
                    i += 17;
                    continue;
                }
            }
        }
        // External IPv4 address: a.b.c.d (4 decimal octets 0..=255), preserving safe/local/DNS IPs & versions.
        if bytes[i].is_ascii_digit()
            && (i == 0
                || (!bytes[i - 1].is_ascii_alphanumeric()
                    && bytes[i - 1] != b'.'
                    && bytes[i - 1] != b'_'))
        {
            let mut end = i;
            while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
                end += 1;
            }
            let cand = &input[i..end];
            let next_ok = end == bytes.len()
                || (!bytes[end].is_ascii_alphanumeric()
                    && bytes[end] != b'.'
                    && bytes[end] != b'_');
            if next_ok
                && cand.bytes().filter(|&b| b == b'.').count() == 3
                && let Ok(v4) = cand.parse::<std::net::Ipv4Addr>()
            {
                let oct = v4.octets();
                let keep = is_safe_diagnostic_host(cand) || oct[0] == 255;
                if !keep {
                    out.push_str("***");
                    i = end;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Redact inline URI credentials, UUIDs, and tokens from free-form text or logs.
pub fn redact_string(input: &str) -> String {
    redact_string_with_mask(input, "[REDACTED]", "[REDACTED PRIVATE KEY]", false)
}

fn redact_string_with_mask(
    input: &str,
    mask: &str,
    pem_mask: &str,
    mask_extra_private: bool,
) -> String {
    let mut out = input.to_string();
    for scheme in [
        "vless://",
        "vmess://",
        "trojan://",
        "ss://",
        "ssr://",
        "hysteria2://",
        "hy2://",
        "tuic://",
        "mierus://",
        "mieru://",
        "wg://",
        "awg://",
        "fptn://",
        "fptnb://",
        "wdtt://",
        "csqtt://",
        "qwdtt://",
        "anytls://",
        "naive://",
        "naive+https://",
        "snell://",
        "masque://",
        "tewfai://",
        "trusttunnel://",
        "shadowtls://",
        "socks5://",
        "socks4://",
        "socks://",
        "turn://",
        "turns://",
        "http://",
        "https://",
    ] {
        let mut search_from = 0;
        while let Some(pos) = out[search_from..].find(scheme) {
            let start = search_from + pos + scheme.len();
            let payload_len = out[start..]
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ')' | ']' | '}' | ';' | '<')
                })
                .unwrap_or(out.len() - start);
            if mask_extra_private {
                let token = &out[start..start + payload_len];
                if !token.is_empty() && token != mask {
                    let full_url = &out[search_from + pos..start + payload_len];
                    let is_http = matches!(scheme, "http://" | "https://");
                    let is_local_socks = scheme.starts_with("socks")
                        && !token.contains('@')
                        && is_safe_diagnostic_host(
                            token.split(['/', '?', '#']).next().unwrap_or(""),
                        );
                    let keep = (is_http && is_safe_diagnostic_http_url(full_url)) || is_local_socks;
                    if !keep {
                        out.replace_range(start..start + payload_len, mask);
                        search_from = start + mask.len();
                        continue;
                    }
                }
            } else if let Some(at_rel) = out[start..].find('@') {
                let at_idx = start + at_rel;
                let line_end = out[start..]
                    .find(char::is_whitespace)
                    .unwrap_or(out.len() - start)
                    + start;
                if at_idx < line_end {
                    out.replace_range(start..at_idx, mask);
                    search_from = start + mask.len() + 1;
                    continue;
                }
            }
            search_from = start;
        }
    }

    // Mask opaque Base64/Brotli URI payloads without userinfo `@`.
    for prefix in ["vmess://", "vpn://", "fptnb:", "fptn:", "ssr://", "ss://"] {
        let mut search_from = 0;
        while let Some(pos) = out[search_from..].find(prefix) {
            let start = search_from + pos + prefix.len();
            if prefix == "fptn:" && out[start..].starts_with("//") {
                search_from = start;
                continue;
            }
            if out[start..].starts_with(mask) {
                search_from = start + mask.len();
                continue;
            }
            let payload_len = out[start..]
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ')' | ']' | '}' | ';' | '<')
                })
                .unwrap_or(out.len() - start);
            if prefix == "ss://" {
                // Legacy `ss://<base64>#name` has no `@`; SIP002 `ss://userinfo@host` was already handled above.
                let token = &out[start..start + payload_len];
                if token.contains('@') {
                    search_from = start + payload_len;
                    continue;
                }
                let mask_len = token.find('#').unwrap_or(payload_len);
                if mask_len > 0 {
                    out.replace_range(start..start + mask_len, mask);
                    search_from = start + mask.len();
                } else {
                    search_from = start;
                }
                continue;
            }
            if payload_len > 0 {
                out.replace_range(start..start + payload_len, mask);
                search_from = start + mask.len();
            } else {
                search_from = start;
            }
        }
    }

    // Mask PEM private key blocks.
    let mut pem_cursor = 0;
    while let Some(rel) = out[pem_cursor..].find("-----BEGIN ") {
        let begin_pos = pem_cursor + rel;
        if let Some(hdr_end_rel) = out[begin_pos..].find("PRIVATE KEY-----") {
            let hdr_end = begin_pos + hdr_end_rel + "PRIVATE KEY-----".len();
            if let Some(end_rel) = out[hdr_end..].find("-----END ")
                && let Some(tail_rel) = out[hdr_end + end_rel..].find("PRIVATE KEY-----")
            {
                let end_pos = hdr_end + end_rel + tail_rel + "PRIVATE KEY-----".len();
                out.replace_range(begin_pos..end_pos, pem_mask);
                pem_cursor = begin_pos + pem_mask.len();
                continue;
            }
        }
        pem_cursor = begin_pos + "-----BEGIN ".len();
    }

    // Mask WireGuard / AmneziaWG INI assignments with spaces around `=` (`PrivateKey = ...`, `PresharedKey = ...`).
    for marker in ["privatekey", "presharedkey"] {
        let mut cursor = 0;
        loop {
            let lower = out[cursor..].to_ascii_lowercase();
            let Some(rel) = lower.find(marker) else {
                break;
            };
            let match_start = cursor + rel;
            let after_key = match_start + marker.len();
            if !out.is_char_boundary(after_key) {
                break;
            }
            let prev_is_ident = match_start > 0
                && out.is_char_boundary(match_start)
                && out[..match_start]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
            if prev_is_ident {
                cursor = after_key;
                continue;
            }
            let rest = &out[after_key..];
            let ws_before_eq = rest.len() - rest.trim_start_matches([' ', '\t']).len();
            let after_ws = &rest[ws_before_eq..];
            if !after_ws.starts_with('=') {
                cursor = after_key;
                continue;
            }
            let after_eq = &after_ws[1..];
            let ws_after_eq = after_eq.len() - after_eq.trim_start_matches([' ', '\t']).len();
            let val_start = after_key + ws_before_eq + 1 + ws_after_eq;
            let val_end_rel = out[val_start..]
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, '&' | '"' | '\'' | ';' | ',' | ')' | ']')
                })
                .unwrap_or(out.len() - val_start);
            let val_end = val_start + val_end_rel;
            if val_end > val_start && &out[val_start..val_end] != mask {
                out.replace_range(val_start..val_end, mask);
                cursor = val_start + mask.len();
            } else {
                cursor = val_end.max(val_start).min(out.len());
            }
        }
    }

    // Mask Bearer tokens and sensitive key=value assignments in arbitrary logs/commands.
    for (marker, require_boundary) in [
        ("bearer ", false),
        ("password=", false),
        ("token=", false),
        ("secret=", false),
        ("api_key=", false),
        ("apikey=", false),
        ("key=", false),
        ("auth_str=", false),
        ("csqtt_vk_cookie=", false),
        ("vk_cookie=", false),
        ("header_protection_key=", false),
        ("preshared_key=", false),
        ("private_key=", false),
        ("bot_token=", false),
        ("pass=", true),
        ("sid=", true),
        ("pbk=", true),
        ("psk=", true),
    ] {
        let mut cursor = 0;
        loop {
            let lower = out[cursor..].to_ascii_lowercase();
            let Some(rel) = lower.find(marker) else {
                break;
            };
            let match_start = cursor + rel;
            let val_start = match_start + marker.len();
            if !out.is_char_boundary(val_start) {
                let Some(ch) = out[cursor..].chars().next() else {
                    break;
                };
                cursor += ch.len_utf8();
                continue;
            }
            if require_boundary && match_start > 0 && out.is_char_boundary(match_start) {
                let prev_is_ident = out[..match_start]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
                if prev_is_ident {
                    cursor = val_start;
                    continue;
                }
            }
            let val_end_rel = out[val_start..]
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, '&' | '"' | '\'' | ';' | ',' | ')' | ']')
                })
                .unwrap_or(out.len() - val_start);
            let val_end = val_start + val_end_rel;
            if val_end > val_start && &out[val_start..val_end] != mask {
                out.replace_range(val_start..val_end, mask);
                cursor = val_start + mask.len();
            } else {
                let next_char_end = out[val_start..]
                    .chars()
                    .next()
                    .map(|c| val_start + c.len_utf8())
                    .unwrap_or(out.len());
                cursor = val_end.max(next_char_end).min(out.len());
            }
        }
    }

    // Mask sk-* provider API keys (length >= 15) and Google AIza* API keys (length >= 24).
    for (prefix, min_total_len) in [("sk-", 15usize), ("AIza", 24usize)] {
        let mut p_cursor = 0;
        while p_cursor < out.len() {
            let Some(rel) = out[p_cursor..].find(prefix) else {
                break;
            };
            let start = p_cursor + rel;
            let boundary_ok = start == 0
                || out[..start]
                    .chars()
                    .next_back()
                    .is_some_and(|c| !c.is_ascii_alphanumeric() && c != '_');
            let tok_len = out[start..]
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                .unwrap_or(out.len() - start);
            if boundary_ok && tok_len >= min_total_len {
                out.replace_range(start..start + tok_len, mask);
                p_cursor = start + mask.len();
            } else {
                p_cursor = (start + prefix.len()).min(out.len());
            }
        }
    }

    // Mask Telegram Bot API tokens (`<8..12 digits>:<>=25 chars>`), including `/bot<token>/`.
    let mut tg_cursor = 0;
    while tg_cursor < out.len() {
        let Some(rel) = out[tg_cursor..].find(':') else {
            break;
        };
        let colon = tg_cursor + rel;
        let digits_before = out[..colon]
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .count();
        let start = colon - digits_before;
        let prev_is_digit = start > 0
            && out[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_digit());
        let after_colon = colon + 1;
        let secret_len = out[after_colon..]
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
            .unwrap_or(out.len() - after_colon);
        if !prev_is_digit && (8..=12).contains(&digits_before) && secret_len >= 25 {
            out.replace_range(start..after_colon + secret_len, mask);
            tg_cursor = start + mask.len();
        } else {
            tg_cursor = after_colon.min(out.len());
        }
    }
    if mask_extra_private {
        out = mask_uuids_and_macs_with_stars(&out);
    }
    out
}

/// Deep-clone and scrub a JSON value so LLMs, support bundles, and public logs never see secrets.
pub fn redact_json_value(val: &Value) -> Value {
    redact_json_value_with_mask(val, "[REDACTED]", "[REDACTED PRIVATE KEY]", false, None)
}

/// Deep-clone and scrub all private credentials, subscriptions, keys, and hosts using `***` stars.
pub fn redact_json_value_stars(val: &Value) -> Value {
    redact_json_value_with_mask(val, "***", "***", true, None)
}

fn redact_json_value_with_mask(
    val: &Value,
    mask: &str,
    pem_mask: &str,
    mask_extra_private: bool,
    parent_key: Option<&str>,
) -> Value {
    let redact_elem = |item: &Value| match item {
        Value::Null => Value::Null,
        Value::String(s) if s.is_empty() => Value::String(String::new()),
        Value::String(s) if s == mask || s.contains("[REDACTED]") => Value::String(s.clone()),
        _ => Value::String(mask.to_string()),
    };
    let in_transport =
        mask_extra_private && parent_key.is_some_and(|p| p.eq_ignore_ascii_case("transport"));
    let in_peers =
        mask_extra_private && parent_key.is_some_and(|p| p.eq_ignore_ascii_case("peers"));

    match val {
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                let kl = k.to_ascii_lowercase();
                let sensitive = if mask_extra_private {
                    is_extra_star_sensitive_key(k)
                        || (in_transport && matches!(kl.as_str(), "host" | "path" | "service_name"))
                } else {
                    is_sensitive_key(k)
                };
                if sensitive {
                    let redacted_val = match v {
                        Value::Array(arr) => Value::Array(arr.iter().map(redact_elem).collect()),
                        other => redact_elem(other),
                    };
                    out.insert(k.clone(), redacted_val);
                } else if in_transport && kl == "headers" {
                    let redacted_val = match v {
                        Value::Object(hdrs) => Value::Object(
                            hdrs.iter()
                                .map(|(hk, hv)| (hk.clone(), redact_elem(hv)))
                                .collect(),
                        ),
                        other => redact_elem(other),
                    };
                    out.insert(k.clone(), redacted_val);
                } else if mask_extra_private
                    && (is_private_host_or_identity_key(k) || (in_peers && kl == "address"))
                {
                    let mask_host_elem = |item: &Value| match item {
                        Value::Null => Value::Null,
                        Value::String(s) if s.is_empty() || is_safe_diagnostic_host(s) => {
                            Value::String(redact_string_with_mask(s, mask, pem_mask, true))
                        }
                        _ => Value::String(mask.to_string()),
                    };
                    let redacted_val = match v {
                        Value::Array(arr) => Value::Array(arr.iter().map(mask_host_elem).collect()),
                        other => mask_host_elem(other),
                    };
                    out.insert(k.clone(), redacted_val);
                } else if mask_extra_private && matches!(kl.as_str(), "url" | "urls") {
                    let mask_url_elem = |item: &Value| match item {
                        Value::Null => Value::Null,
                        Value::String(s) if s.is_empty() || is_safe_diagnostic_http_url(s) => {
                            Value::String(redact_string_with_mask(s, mask, pem_mask, true))
                        }
                        _ => Value::String(mask.to_string()),
                    };
                    let redacted_val = match v {
                        Value::Array(arr) => Value::Array(arr.iter().map(mask_url_elem).collect()),
                        other => mask_url_elem(other),
                    };
                    out.insert(k.clone(), redacted_val);
                } else {
                    out.insert(
                        k.clone(),
                        redact_json_value_with_mask(
                            v,
                            mask,
                            pem_mask,
                            mask_extra_private,
                            Some(k.as_str()),
                        ),
                    );
                }
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(
            arr.iter()
                .map(|item| {
                    redact_json_value_with_mask(
                        item,
                        mask,
                        pem_mask,
                        mask_extra_private,
                        parent_key,
                    )
                })
                .collect(),
        ),
        Value::String(s) => Value::String(redact_string_with_mask(
            s,
            mask,
            pem_mask,
            mask_extra_private,
        )),
        other => other.clone(),
    }
}

/// Check if an existing file on disk already has identical byte content using constant stack memory.
pub fn content_unchanged(path: &Path, new_bytes: &[u8]) -> bool {
    use std::io::Read as _;
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if meta.len() != new_bytes.len() as u64 {
        return false;
    }
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut buf = [0u8; 8192];
    let mut offset = 0usize;
    while offset < new_bytes.len() {
        let to_read = (new_bytes.len() - offset).min(buf.len());
        let mut filled = 0usize;
        while filled < to_read {
            match file.read(&mut buf[filled..to_read]) {
                Ok(0) => return false,
                Ok(n) => filled += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return false,
            }
        }
        if buf[..to_read] != new_bytes[offset..offset + to_read] {
            return false;
        }
        offset += to_read;
    }
    let mut extra = [0u8; 1];
    matches!(file.read(&mut extra), Ok(0))
}

/// NAND-wear-safe atomic file writer with explicit Unix permission mode (`content_unchanged` check + `.tmp` + `rename`).
/// If the file already exists with identical bytes but a different Unix mode, updates permissions in place without rewriting content.
pub fn write_bytes_with_mode_if_changed(
    path: impl AsRef<Path>,
    new_bytes: &[u8],
    mode: u32,
) -> anyhow::Result<bool> {
    let path = path.as_ref();
    if let Ok(meta) = std::fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        anyhow::bail!("refusing to write through symlink: {}", path.display());
    }
    if content_unchanged(path, new_bytes) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = std::fs::metadata(path)
                && (meta.permissions().mode() & 0o777) != (mode & 0o777)
            {
                let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
            }
        }
        let _ = mode;
        return Ok(false);
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    static TMP_SEQ: crate::store::PortableAtomicU64 = crate::store::PortableAtomicU64::new(0);
    let base_name = path
        .file_name()
        .map(|s| s.to_string_lossy())
        .unwrap_or_else(|| "file".into());
    let mut created: Option<(std::path::PathBuf, std::fs::File)> = None;
    let mut last_exists_err: Option<std::io::Error> = None;
    for _ in 0..32 {
        let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let candidate =
            path.with_file_name(format!(".{base_name}.tmp.{}.{seq}", std::process::id()));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(mode);
        }
        match opts.open(&candidate) {
            Ok(file) => {
                created = Some((candidate, file));
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                last_exists_err = Some(err);
            }
            Err(err) => return Err(err.into()),
        }
    }
    let (tmp_path, mut file) = match created {
        Some(pair) => pair,
        None => {
            return Err(last_exists_err
                .unwrap_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::AlreadyExists,
                        "temp file collision limit exceeded",
                    )
                })
                .into());
        }
    };
    let write_res = (|| -> anyhow::Result<()> {
        use std::io::Write as _;
        file.write_all(new_bytes)?;
        file.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(mode));
        }
        std::fs::rename(&tmp_path, path)?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(true)
}

/// String wrapper around `write_bytes_with_mode_if_changed` returning `std::io::Result<bool>`.
pub fn write_file_with_mode_if_changed(
    path: &Path,
    content: &str,
    mode: u32,
) -> std::io::Result<bool> {
    write_bytes_with_mode_if_changed(path, content.as_bytes(), mode).map_err(std::io::Error::other)
}

/// NAND-wear-safe atomic file writer (`content_unchanged` check + `.tmp` + `rename`).
/// Returns `Ok(true)` if the file was modified on disk, or `Ok(false)` if skipped because identical.
pub fn write_file_if_changed(path: impl AsRef<Path>, new_bytes: &[u8]) -> anyhow::Result<bool> {
    if content_unchanged(path.as_ref(), new_bytes) {
        return Ok(false);
    }
    write_bytes_with_mode_if_changed(path, new_bytes, 0o600)
}

/// Compute lowercase SHA-256 hex digest of a byte slice.
pub fn sha256_bytes_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    bytes_to_hex(&hasher.finalize())
}

/// Auto-generate cryptographic keys, ports, SNI, and obfuscation defaults for any of the 22 inbound server protocols.
pub(crate) fn generate_valid_awg_padding<R: rand::Rng>(
    rng: &mut R,
    v2: bool,
) -> (u16, u16, u16, u16) {
    let s1 = rng.gen_range(15..=45);
    let mut s2 = rng.gen_range(46..=95);
    while 148 + s1 == 92 + s2 {
        s2 = rng.gen_range(46..=95);
    }
    if !v2 {
        return (s1, s2, 0, 0);
    }
    let mut s3 = rng.gen_range(15..=45);
    while 148 + s1 == 64 + s3 || 92 + s2 == 64 + s3 {
        s3 = rng.gen_range(15..=45);
    }
    let s4 = rng.gen_range(15..=45);
    (s1, s2, s3, s4)
}

pub fn auto_configure_server(protocol: &str) -> Value {
    use rand::Rng;
    let mut rng = rand::thread_rng();
    let proto = protocol.trim().to_ascii_lowercase();
    let random_port: u16 = rng.gen_range(20000..=55000);
    let uuid = generate_uuid_v4();
    let password = generate_alnum(22);

    match proto.as_str() {
        "vless" => {
            let kp = generate_reality_keypair();
            let sid = generate_short_id(4);
            serde_json::json!({
                "protocol": "vless",
                "listen_port": 443,
                "security": "reality",
                "vless_flow": "xtls-rprx-vision",
                "server_uuid": uuid,
                "reality_handshake_server": "www.microsoft.com",
                "reality_handshake_server_port": 443,
                "reality_private_key": kp.private_key,
                "reality_public_key": kp.public_key,
                "reality_short_id": sid,
                "client_fingerprint": "chrome",
                "transport": "tcp"
            })
        }
        "shadowsocks" | "ss" => {
            let method = "2022-blake3-aes-128-gcm";
            let psk = generate_ss2022_key(method);
            serde_json::json!({
                "protocol": "shadowsocks",
                "listen_port": random_port,
                "method": method,
                "shadowsocks_method": method,
                "password": psk,
                "server_password": psk
            })
        }
        "awg" | "wireguard" => {
            let srv_kp = generate_wg_keypair();
            let cli_kp = generate_wg_keypair();
            let psk = generate_wg_keypair().private_key;
            let jc: u16 = rng.gen_range(4..=8);
            let jmin: u16 = rng.gen_range(35..=55);
            let jmax: u16 = jmin + rng.gen_range(30..=60);
            let (s1, s2, s3, s4) = generate_valid_awg_padding(&mut rng, true);
            let h1: u32 = rng.gen_range(100_000_000..=500_000_000);
            let h2: u32 = rng.gen_range(500_000_001..=1_000_000_000);
            let h3: u32 = rng.gen_range(1_000_000_001..=1_500_000_000);
            let h4: u32 = rng.gen_range(1_500_000_001..=2_000_000_000);
            serde_json::json!({
                "protocol": proto,
                "listen_port": random_port,
                "awg_version": "2.0",
                "awg_mtu": 1280,
                "awg_local_address": "10.8.0.1/24",
                "awg_client_address": "10.8.0.2/32",
                "awg_dns": "1.1.1.1",
                "awg_private_key": srv_kp.private_key,
                "awg_server_public_key": srv_kp.public_key,
                "awg_client_private_key": cli_kp.private_key,
                "awg_peer_public_key": cli_kp.public_key,
                "awg_preshared_key": psk,
                "awg_jc": jc,
                "awg_jmin": jmin,
                "awg_jmax": jmax,
                "awg_s1": s1,
                "awg_s2": s2,
                "awg_s3": s3,
                "awg_s4": s4,
                "awg_h1": h1,
                "awg_h2": h2,
                "awg_h3": h3,
                "awg_h4": h4,
                "awg_i1": "<r 32><t>",
                "awg_keepalive": 25
            })
        }
        "mtproto" => {
            let faketls_host = "www.google.com";
            let secret = format!(
                "ee{}{}",
                generate_hex(16),
                bytes_to_hex(faketls_host.as_bytes())
            );
            serde_json::json!({
                "protocol": "mtproto",
                "listen_port": 443,
                "mtproto_secret": secret,
                "mtproto_faketls": faketls_host,
                "mtproto_padding": true,
                "mtproto_tolerate_time_skewness": true
            })
        }
        "hysteria2" | "hy2" => {
            let obfs_pw = generate_alnum(18);
            serde_json::json!({
                "protocol": "hysteria2",
                "listen_port": random_port,
                "security": "tls",
                "password": password,
                "server_password": password,
                "hysteria2_obfs_type": "salamander",
                "hysteria2_obfs_password": obfs_pw,
                "hysteria2_up_mbps": 100,
                "hysteria2_down_mbps": 100
            })
        }
        "tuic" => serde_json::json!({
            "protocol": "tuic",
            "listen_port": random_port,
            "security": "tls",
            "server_uuid": uuid,
            "password": password,
            "server_password": password,
            "tuic_congestion_control": "bbr"
        }),
        "tewfai" => serde_json::json!({
            "protocol": "tewfai",
            "listen_port": random_port,
            "tewfai_uuid": uuid,
            "tewfai_password": password,
            "tewfai_inbound_transport": "quic",
            "tewfai_inner_cipher": "aes-256-gcm",
            "tewfai_shaper_profile": "adaptive",
            "tewfai_morph_profile": "auto",
            "tewfai_pqc_enabled": true
        }),
        "wdtt" => serde_json::json!({
            "protocol": "wdtt",
            "listen_port": 46000,
            "password": password,
            "server_password": password,
            "wdtt_mode": "csqtt",
            "wdtt_obfs": "audio",
            "wdtt_network": "10.66.0.1/16",
            "wdtt_mtu": 1350
        }),
        "shadowtls" => serde_json::json!({
            "protocol": "shadowtls",
            "listen_port": 443,
            "password": password,
            "server_password": password,
            "shadowtls_version": 3,
            "shadowtls_handshake_server": "www.microsoft.com",
            "shadowtls_handshake_server_port": 443
        }),
        "tailscale" => serde_json::json!({
            "protocol": "tailscale",
            "listen_port": 0,
            "open_firewall_port": false,
            "tailscale_mode": "singbox",
            "tailscale_control_url": "https://controlplane.tailscale.com",
            "tailscale_hostname": "tachyon-router",
            "tailscale_advertise_exit_node": true,
            "tailscale_accept_dns": true,
            "tailscale_accept_default_resolvers": true,
            "tailscale_ephemeral": false,
            "tailscale_exit_node_allow_lan_access": false,
            "tailscale_auto_firewall": true
        }),
        _ => serde_json::json!({
            "protocol": proto,
            "listen_port": random_port,
            "server_uuid": uuid,
            "server_username": "tachyon",
            "password": password,
            "server_password": password
        }),
    }
}

/// Serialize a value to pretty JSON and write it atomically only if content changed.
pub fn write_json_if_changed<T: Serialize>(
    path: impl AsRef<Path>,
    value: &T,
) -> anyhow::Result<bool> {
    let raw = serde_json::to_vec_pretty(value)?;
    write_file_if_changed(path, &raw)
}

/// Extract and Base64-decode the first X.509 certificate block from PEM bytes into DER.
pub fn pem_certificate_to_der(pem: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(pem).ok()?;
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let start = text.find(BEGIN)? + BEGIN.len();
    let end = text[start..].find(END)?;
    let b64: String = text[start..start + end]
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    if b64.is_empty() {
        return None;
    }
    B64_STD.decode(b64.as_bytes()).ok()
}

/// Pure-Rust RFC 1321 MD5 message digest (used only for TLS certificate pin compatibility).
pub fn md5_hex(data: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];

    let mut msg = Vec::with_capacity(((data.len() + 8) / 64 + 1) * 64);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.extend_from_slice(&bit_len.to_le_bytes());

    let mut a0: u32 = 0x67452301;
    let mut b0: u32 = 0xefcdab89;
    let mut c0: u32 = 0x98badcfe;
    let mut d0: u32 = 0x10325476;

    for chunk in msg.as_chunks::<64>().0 {
        let mut m = [0u32; 16];
        for (i, w) in chunk.as_chunks::<4>().0.iter().enumerate() {
            m[i] = u32::from_le_bytes(*w);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = if i < 16 {
                ((b & c) | ((!b) & d), i)
            } else if i < 32 {
                ((d & b) | ((!d) & c), (5 * i + 1) % 16)
            } else if i < 48 {
                (b ^ c ^ d, (3 * i + 5) % 16)
            } else {
                (c ^ (b | (!d)), (7 * i) % 16)
            };
            let temp = d;
            d = c;
            c = b;
            let sum = a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(m[g]);
            b = b.wrapping_add(sum.rotate_left(S[i]));
            a = temp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    bytes_to_hex(&out)
}

/// Compute SHA-256 and MD5 fingerprints over X.509 DER bytes (decoding PEM if present).
pub fn cert_fingerprints_sha256_md5(pem_or_der: &[u8]) -> (String, String) {
    let der = pem_certificate_to_der(pem_or_der);
    let target = der.as_deref().unwrap_or(pem_or_der);
    let mut sha = Sha256::new();
    sha.update(target);
    (bytes_to_hex(&sha.finalize()), md5_hex(target))
}

fn extract_pem_block(raw: &str, label: &str) -> Option<String> {
    let begin_marker = format!("-----BEGIN {label}-----");
    let end_marker = format!("-----END {label}-----");
    let start = raw.find(&begin_marker)?;
    let after_begin = &raw[start..];
    let end_rel = after_begin.find(&end_marker)?;
    let block = after_begin[..end_rel + end_marker.len()].trim();
    Some(format!("{block}\n"))
}

/// Extract private key PEM (`PRIVATE KEY` / `EC PRIVATE KEY`) and certificate PEM (`CERTIFICATE`)
/// from `tachyon-core generate tls-keypair` stdout.
pub fn split_tls_keypair_pem(raw: &str) -> Option<(String, String)> {
    let key_pem = extract_pem_block(raw, "PRIVATE KEY")
        .or_else(|| extract_pem_block(raw, "EC PRIVATE KEY"))?;
    let cert_pem = extract_pem_block(raw, "CERTIFICATE")?;
    Some((key_pem, cert_pem))
}

/// Sanitize a TLS CommonName / SAN host for self-signed server certificates.
pub fn sanitize_tls_cn(raw: &str) -> String {
    let cn: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    if cn.trim_matches(|c| matches!(c, '.' | '-' | '_')).is_empty() {
        "tachyon.lan".to_string()
    } else {
        cn
    }
}

/// Generate a self-signed P-256 TLS certificate and private key using `tachyon-core generate tls-keypair`
/// cleanly with zero external dependencies, falling back to `openssl` only when `core_bin` is unavailable.
pub async fn generate_tls_keypair_files(
    core_bin: Option<&str>,
    server_name: &str,
    cert_path: &Path,
    key_path: &Path,
) -> anyhow::Result<()> {
    for target in [cert_path, key_path] {
        if let Some(parent) = target.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
    }

    let cn = sanitize_tls_cn(server_name);
    let mut errors: Vec<String> = Vec::new();

    if let Some(bin) = core_bin.map(str::trim).filter(|b| !b.is_empty())
        && Path::new(bin).exists()
    {
        let invocations: [&[&str]; 2] = [
            &["generate", "tls-keypair", &cn],
            &["generate", "tls-keypair", &cn, "-m", "120"],
        ];
        for args in invocations {
            let mut cmd = tokio::process::Command::new(bin);
            cmd.args(args).kill_on_drop(true);
            match tokio::time::timeout(std::time::Duration::from_secs(15), cmd.output()).await {
                Ok(Ok(out)) if out.status.success() => {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    if let Some((key_pem, cert_pem)) = split_tls_keypair_pem(&stdout) {
                        write_bytes_with_mode_if_changed(key_path, key_pem.as_bytes(), 0o600)?;
                        write_bytes_with_mode_if_changed(cert_path, cert_pem.as_bytes(), 0o644)?;
                        return Ok(());
                    }
                    errors.push(format!(
                        "tachyon-core {} returned invalid PEM",
                        args.join(" ")
                    ));
                }
                Ok(Ok(out)) => {
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    errors.push(format!(
                        "tachyon-core {} exited with {}: {}",
                        args.join(" "),
                        out.status,
                        stderr.trim()
                    ));
                }
                Ok(Err(e)) => {
                    errors.push(format!("tachyon-core {} failed: {e}", args.join(" ")));
                }
                Err(_) => {
                    errors.push(format!(
                        "tachyon-core {} timed out after 15s",
                        args.join(" ")
                    ));
                }
            }
        }
    }

    let mut cmd = tokio::process::Command::new("openssl");
    cmd.args([
        "req",
        "-x509",
        "-newkey",
        "ec",
        "-pkeyopt",
        "ec_paramgen_curve:prime256v1",
        "-days",
        "3650",
        "-nodes",
        "-subj",
        &format!("/CN={cn}"),
        "-keyout",
        &key_path.to_string_lossy(),
        "-out",
        &cert_path.to_string_lossy(),
    ])
    .kill_on_drop(true);
    match tokio::time::timeout(std::time::Duration::from_secs(15), cmd.output()).await {
        Ok(Ok(out)) if out.status.success() => {
            let cert_ok = std::fs::metadata(cert_path)
                .map(|m| m.is_file() && m.len() > 0)
                .unwrap_or(false);
            let key_ok = std::fs::metadata(key_path)
                .map(|m| m.is_file() && m.len() > 0)
                .unwrap_or(false);
            if cert_ok && key_ok {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ =
                        std::fs::set_permissions(key_path, std::fs::Permissions::from_mode(0o600));
                }
                return Ok(());
            }
            errors.push("openssl produced empty certificate or key file".to_string());
        }
        Ok(Ok(out)) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            errors.push(format!(
                "openssl exited with {}: {}",
                out.status,
                stderr.trim()
            ));
        }
        Ok(Err(e)) => {
            errors.push(format!("openssl failed: {e}"));
        }
        Err(_) => {
            errors.push("openssl req timed out after 15s".to_string());
        }
    }

    anyhow::bail!("TLS keypair generation failed: {}", errors.join("; "))
}

#[cfg(feature = "warp-auto")]
#[derive(Debug, Clone, Serialize)]
pub struct EcdsaP256Keypair {
    pub private_key_der_b64: String,
    pub public_key_spki_b64: String,
    pub public_key_pem: String,
}

#[cfg(feature = "warp-auto")]
fn p256_keypair_from_secret(secret: &SecretKey) -> anyhow::Result<EcdsaP256Keypair> {
    let raw_bytes = secret.to_bytes();
    let public = secret.public_key();
    let uncompressed = public.to_encoded_point(false);
    let ec_priv = EcPrivateKey {
        private_key: raw_bytes.as_slice(),
        parameters: Some(EcParameters::NamedCurve(NistP256::OID)),
        public_key: Some(uncompressed.as_bytes()),
    };
    let sec1_der = ec_priv
        .to_der()
        .map_err(|e| anyhow::anyhow!("p256 SEC1 DER encode failed: {e}"))?;
    let spki = public
        .to_public_key_der()
        .map_err(|e| anyhow::anyhow!("p256 SPKI DER encode failed: {e}"))?;
    let pem = public
        .to_public_key_pem(LineEnding::LF)
        .map_err(|e| anyhow::anyhow!("p256 SPKI PEM encode failed: {e}"))?;
    Ok(EcdsaP256Keypair {
        private_key_der_b64: B64_STD.encode(&sec1_der),
        public_key_spki_b64: B64_STD.encode(spki.as_bytes()),
        public_key_pem: pem,
    })
}

/// Generate a fresh NIST P-256 (`secp256r1`) keypair via audited `p256` crate for Cloudflare WARP MASQUE.
#[cfg(feature = "warp-auto")]
pub fn generate_ecdsa_p256_der() -> EcdsaP256Keypair {
    loop {
        let mut raw = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut raw);
        if let Ok(secret) = SecretKey::from_slice(&raw)
            && let Ok(kp) = p256_keypair_from_secret(&secret)
        {
            return kp;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_uuid_and_keys() {
        let u = generate_uuid_v4();
        assert_eq!(u.len(), 36);
        let r = generate_reality_keypair();
        assert_eq!(r.private_key.len(), 43);
        let wg = generate_wg_keypair();
        assert_eq!(wg.private_key.len(), 44);
    }

    #[test]
    fn test_redact_secrets() {
        let s =
            "node: vless://11111111-2222-3333-4444-555555555555@1.2.3.4:443?security=reality#Test";
        let scrubbed = redact_string(s);
        assert!(!scrubbed.contains("11111111-2222"));
        assert!(scrubbed.contains("vless://[REDACTED]@1.2.3.4:443"));

        let j = serde_json::json!({
            "ai_doctor_api_key": "sk-secret123",
            "label": "My Section",
            "sub_web_page_url": "https://portal.example/sub/info",
            "webPageUrl": "https://portal.example/sub/info2",
            "proxy": "trojan://my_pass@example.com:443",
            "mieru_proxy": "mierus://testuser:supersecret@198.51.100.10?port=20100#Mieru"
        });
        let rj = redact_json_value(&j);
        assert_eq!(rj["ai_doctor_api_key"], "[REDACTED]");
        assert_eq!(rj["label"], "My Section");
        assert_eq!(rj["sub_web_page_url"], "[REDACTED]");
        assert_eq!(rj["webPageUrl"], "[REDACTED]");
        assert_eq!(rj["proxy"], "trojan://[REDACTED]@example.com:443");
        assert_eq!(
            rj["mieru_proxy"],
            "mierus://[REDACTED]@198.51.100.10?port=20100#Mieru"
        );
        assert!(!rj["mieru_proxy"].as_str().unwrap().contains("supersecret"));
    }

    #[test]
    fn test_redact_stars_masks_private_data_and_preserves_safe_diagnostics() {
        let val = serde_json::json!({
            "subscription_urls": ["https://panel.secret.example/api/sub/xyz"],
            "server": "198.51.100.44",
            "local_dns": { "server": "1.1.1.1" },
            "lan_gw": { "endpoint": "192.168.1.1" },
            "sni": "secret.cdn.example",
            "url": "https://raw.githubusercontent.com/org/repo/main/list.srs",
            "private_key": "priv-123",
            "bot_token": "123456789:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBk"
        });
        let rv = redact_json_value_stars(&val);
        assert_eq!(rv["subscription_urls"], serde_json::json!(["***"]));
        assert_eq!(rv["server"], "***");
        assert_eq!(rv["local_dns"]["server"], "1.1.1.1");
        assert_eq!(rv["lan_gw"]["endpoint"], "192.168.1.1");
        assert_eq!(rv["sni"], "***");
        assert_eq!(
            rv["url"],
            "https://raw.githubusercontent.com/org/repo/main/list.srs"
        );
        assert_eq!(rv["private_key"], "***");
        assert_eq!(rv["bot_token"], "***");
    }

    #[test]
    fn test_nand_guard_write_if_changed() {
        let dir = std::env::temp_dir().join(format!("tachyon_test_{}", generate_hex(4)));
        let file = dir.join("config.json");
        let modified1 = write_file_if_changed(&file, b"{\"a\":1}").unwrap();
        assert!(modified1);
        let modified2 = write_file_if_changed(&file, b"{\"a\":1}").unwrap();
        assert!(!modified2);
        let modified3 = write_file_if_changed(&file, b"{\"a\":2}").unwrap();
        assert!(modified3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_auto_configure_server_protocols() {
        let vless = auto_configure_server("vless");
        assert_eq!(vless["security"], "reality");
        assert!(!vless["reality_private_key"].as_str().unwrap().is_empty());

        let ss = auto_configure_server("shadowsocks");
        assert_eq!(ss["method"], "2022-blake3-aes-128-gcm");
        assert!(!ss["password"].as_str().unwrap().is_empty());

        let awg = auto_configure_server("awg");
        assert_eq!(awg["awg_version"], "2.0");
        assert!(!awg["awg_private_key"].as_str().unwrap().is_empty());

        for _ in 0..500 {
            let sample = auto_configure_server("awg");
            let s1 = sample["awg_s1"].as_u64().unwrap();
            let s2 = sample["awg_s2"].as_u64().unwrap();
            let s3 = sample["awg_s3"].as_u64().unwrap();
            let s4 = sample["awg_s4"].as_u64().unwrap();
            assert_ne!(148 + s1, 92 + s2);
            assert_ne!(148 + s1, 64 + s3);
            assert_ne!(92 + s2, 64 + s3);
            assert!(s3 >= 15);
            assert!(s4 >= 15);
        }

        let mtp = auto_configure_server("mtproto");
        assert!(mtp["mtproto_secret"].as_str().unwrap().starts_with("ee"));
    }

    #[test]
    fn test_md5_and_pem_der_fingerprints() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");

        let pem = format!(
            "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
            B64_STD.encode(b"abc")
        );
        let der = pem_certificate_to_der(pem.as_bytes()).expect("PEM should decode");
        assert_eq!(der, b"abc");
        let (sha256, md5) = cert_fingerprints_sha256_md5(pem.as_bytes());
        assert_eq!(
            sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(md5, "900150983cd24fb0d6963f7d28e17f72");
    }

    #[test]
    fn test_auto_configure_server_tailscale() {
        let ts = auto_configure_server("tailscale");
        assert_eq!(ts["listen_port"], 0);
        assert_eq!(ts["open_firewall_port"], false);
        assert_eq!(ts["tailscale_mode"], "singbox");
        assert_eq!(ts["tailscale_hostname"], "tachyon-router");
        assert_eq!(
            ts["tailscale_control_url"],
            "https://controlplane.tailscale.com"
        );
    }

    #[test]
    fn test_split_tls_keypair_pem() {
        let pkcs8 = "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n\
                     -----BEGIN CERTIFICATE-----\nBBBB\n-----END CERTIFICATE-----\n";
        let (k1, c1) = split_tls_keypair_pem(pkcs8).expect("parse PKCS#8 + CERTIFICATE");
        assert!(k1.starts_with("-----BEGIN PRIVATE KEY-----"));
        assert!(k1.ends_with("-----END PRIVATE KEY-----\n"));
        assert!(c1.starts_with("-----BEGIN CERTIFICATE-----"));
        assert!(c1.ends_with("-----END CERTIFICATE-----\n"));

        let ec = "noise\n-----BEGIN EC PRIVATE KEY-----\nCCCC\n-----END EC PRIVATE KEY-----\r\n\
                  -----BEGIN CERTIFICATE-----\nDDDD\n-----END CERTIFICATE-----\n";
        let (k2, c2) = split_tls_keypair_pem(ec).expect("parse EC PRIVATE KEY + CERTIFICATE");
        assert!(k2.contains("BEGIN EC PRIVATE KEY"));
        assert!(c2.contains("BEGIN CERTIFICATE"));

        assert!(split_tls_keypair_pem("").is_none());
        assert!(
            split_tls_keypair_pem("-----BEGIN CERTIFICATE-----\nBBBB\n-----END CERTIFICATE-----")
                .is_none()
        );
        assert!(
            split_tls_keypair_pem("-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----")
                .is_none()
        );

        assert_eq!(sanitize_tls_cn("my.host-1"), "my.host-1");
        assert_eq!(sanitize_tls_cn("///"), "tachyon.lan");
    }

    #[test]
    fn redact_string_handles_multibyte_unicode_whitespace_after_marker() {
        let raw = "token=\u{00A0}abc bearer \u{3000}xyz password=\u{2003}123 key=\u{202F}";
        let redacted = redact_string(raw);
        assert!(redacted.contains("token=\u{00A0}abc"));
        assert!(redacted.contains("bearer \u{3000}xyz"));
        assert!(redacted.contains("password=\u{2003}123"));
        assert!(redacted.contains("key=\u{202F}"));

        let mixed = "token=\u{00A0} token=supersecret bearer \u{00A0} bearer realtok";
        let redacted_mixed = redact_string(mixed);
        assert!(!redacted_mixed.contains("supersecret"));
        assert!(!redacted_mixed.contains("realtok"));

        let extended = "Проверка vmess://eyJhZGQiOiIxLjEuMS4xIn0= vpn://secretPayload99 \
                        fptn:eyJzZXJ2ZXJzIjpbXX0= fptnb:QkJCQkJCQkI= \
                        wdtt://user:pass@1.2.3.4:443?pass=qpass&bypass=1 \
                        csqtt_vk_cookie=vkcookie123 auth_str=hysteriaAuth \
                        AIzaSyD1234567890ABCDEFGHIJKLMNOPQRS \
                        https://api.telegram.org/bot1234567890:AAF_abcdefghijklmnopqrstuvwxyz12345/getMe";
        let out = redact_string(extended);
        assert!(!out.contains("eyJhZGQi"));
        assert!(!out.contains("secretPayload99"));
        assert!(!out.contains("eyJzZXJ2ZXJz"));
        assert!(!out.contains("QkJCQkJCQkI="));
        assert!(!out.contains("user:pass@"));
        assert!(!out.contains("qpass"));
        assert!(out.contains("bypass=1"));
        assert!(!out.contains("vkcookie123"));
        assert!(!out.contains("hysteriaAuth"));
        assert!(!out.contains("AIzaSyD"));
        assert!(!out.contains("1234567890:AAF_"));
        assert!(out.contains("Проверка vmess://[REDACTED]"));
    }

    #[test]
    fn write_file_if_changed_leaves_no_tmp_files() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_atomic_write_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("store.json");
        assert!(write_file_if_changed(&target, b"{\"v\":1}\n").unwrap());
        assert!(!write_file_if_changed(&target, b"{\"v\":1}\n").unwrap());
        assert!(write_file_if_changed(&target, b"{\"v\":2}\n").unwrap());
        assert_eq!(std::fs::read(&target).unwrap(), b"{\"v\":2}\n");

        let leftover: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".tmp."))
            .collect();
        assert!(leftover.is_empty(), "leftover tmp files: {leftover:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn content_unchanged_streams_large_payload_without_false_positives() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_stream_cmp_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("blob.bin");
        assert!(!content_unchanged(&target, b"abc"));

        let mut data = vec![b'A'; 32 * 1024 + 17];
        data[16 * 1024 + 3] = b'B';
        std::fs::write(&target, &data).unwrap();
        assert!(content_unchanged(&target, &data));

        let mut modified = data.clone();
        modified[16 * 1024 + 3] = b'C';
        assert!(!content_unchanged(&target, &modified));
        assert!(!content_unchanged(&target, &data[..data.len() - 1]));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_bug007_write_bytes_retries_on_stale_tmp_collision() {
        let dir = std::env::temp_dir().join(format!("tachyon_bug007_cg_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("blob.bin");
        for seq in 0..24 {
            let stale = dir.join(format!(".blob.bin.tmp.{}.{seq}", std::process::id()));
            std::fs::write(stale, b"stale").unwrap();
        }
        let changed = write_bytes_with_mode_if_changed(&target, b"fresh-data", 0o644)
            .expect("must retry past stale tmp collision");
        assert!(changed);
        assert_eq!(std::fs::read(&target).unwrap(), b"fresh-data");
        assert_eq!(
            std::fs::read(dir.join(format!(".blob.bin.tmp.{}.0", std::process::id()))).unwrap(),
            b"stale"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn redact_json_value_masks_subscription_urls_arrays_and_raw_links() {
        let j = serde_json::json!({
            "outbound_sources": [
                {
                    "id": "sub1",
                    "source_type": "subscription",
                    "subscription_urls": [
                        "https://example.invalid/private-sub-token-123",
                        ""
                    ],
                    "subscription_url": "https://example.invalid/single-token",
                    "sub_web_page_url": "https://example.invalid/panel",
                    "raw_links": ["vless://uuid@example.com:443#Test"],
                    "empty_urls": []
                }
            ]
        });
        let rj = redact_json_value(&j);
        let src = &rj["outbound_sources"][0];
        assert_eq!(src["id"], "sub1");
        assert_eq!(
            src["subscription_urls"],
            serde_json::json!(["[REDACTED]", ""])
        );
        assert_eq!(src["subscription_url"], "[REDACTED]");
        assert_eq!(src["sub_web_page_url"], "[REDACTED]");
        assert_eq!(src["raw_links"], serde_json::json!(["[REDACTED]"]));
        assert_eq!(src["empty_urls"], serde_json::json!([]));
    }

    #[test]
    fn redact_masks_extended_secrets_uris_pem_and_ini() {
        let j = serde_json::json!({
            "sections": [{
                "id": "main",
                "warp_flow_subscription_links": ["https://example.invalid/warp-secret-1"],
                "olcrtc_subscription_links": ["https://example.invalid/olcrtc-secret-2"],
                "csqtt_vk_cookie": "remixsid=secretcookie"
            }],
            "outbound_sources": [{
                "id": "src1",
                "outbound_jsons": ["{\"uuid\":\"1111-secret\"}"],
                "amnezia_configs": ["[Interface]\nPrivateKey = superprivkey\nPresharedKey = superpsk\n"],
                "openvpn_key": "-----BEGIN PRIVATE KEY-----\nSECRETBASE64\n-----END PRIVATE KEY-----",
                "psk": "my-snell-psk",
                "reality_short_id": "abcd1234",
                "awg_header_protection_key": "awg-secret",
                "hwid": "hw-secret-99"
            }],
            "inbounds": [{
                "id": "in1",
                "inbound_json": "{\"password\":\"inpass\"}"
            }],
            "log_line": "err on ss://YWVzLTI1Ni1nY206cGFzc0AxLjIuMy40OjQ0Mw==#Node1 sid=deadbeef pbk=pub123 psk=psk99"
        });
        let r = redact_json_value(&j);
        assert_eq!(
            r["sections"][0]["warp_flow_subscription_links"],
            serde_json::json!(["[REDACTED]"])
        );
        assert_eq!(
            r["sections"][0]["olcrtc_subscription_links"],
            serde_json::json!(["[REDACTED]"])
        );
        assert_eq!(r["sections"][0]["csqtt_vk_cookie"], "[REDACTED]");
        assert_eq!(
            r["outbound_sources"][0]["outbound_jsons"],
            serde_json::json!(["[REDACTED]"])
        );
        assert_eq!(
            r["outbound_sources"][0]["amnezia_configs"],
            serde_json::json!(["[REDACTED]"])
        );
        assert_eq!(r["outbound_sources"][0]["openvpn_key"], "[REDACTED]");
        assert_eq!(r["outbound_sources"][0]["psk"], "[REDACTED]");
        assert_eq!(r["outbound_sources"][0]["reality_short_id"], "[REDACTED]");
        assert_eq!(
            r["outbound_sources"][0]["awg_header_protection_key"],
            "[REDACTED]"
        );
        assert_eq!(r["outbound_sources"][0]["hwid"], "[REDACTED]");
        assert_eq!(r["inbounds"][0]["inbound_json"], "[REDACTED]");
        let log = r["log_line"].as_str().unwrap();
        assert!(!log.contains("YWVzLTI1Ni"));
        assert!(!log.contains("deadbeef"));
        assert!(!log.contains("pub123"));
        assert!(!log.contains("psk99"));
        assert!(log.contains("ss://[REDACTED]#Node1"));

        let raw_ini = "[Interface]\nPrivateKey = AAAA1111BBBB\nPresharedKey = CCCC2222\n";
        let ini_redacted = redact_string(raw_ini);
        assert!(!ini_redacted.contains("AAAA1111BBBB"));
        assert!(!ini_redacted.contains("CCCC2222"));

        let pem = "cert:\n-----BEGIN EC PRIVATE KEY-----\nMIIEpAIBAAKCAQEA\n-----END EC PRIVATE KEY-----\ndone";
        let pem_redacted = redact_string(pem);
        assert!(!pem_redacted.contains("MIIEpAIBAAKCAQEA"));
        assert!(pem_redacted.contains("[REDACTED PRIVATE KEY]"));
    }

    #[test]
    fn redact_json_value_masks_masque_configs_array() {
        let j = serde_json::json!({
            "outbound_sources": [
                {
                    "id": "mq_batch",
                    "source_type": "masque",
                    "masque_configs": [
                        r#"{"name":"warp-AMS","server":"162.159.198.1","server_port":4443,"private_key":"SYNTH_PRIV_KEY","auth_token":"SYNTH_AUTH_TOK"}"#
                    ]
                }
            ]
        });
        let rj = redact_json_value(&j);
        let serialized = serde_json::to_string(&rj).expect("serialize");
        assert!(!serialized.contains("SYNTH_PRIV_KEY"));
        assert!(!serialized.contains("SYNTH_AUTH_TOK"));
        assert_eq!(
            rj["outbound_sources"][0]["masque_configs"],
            serde_json::json!(["[REDACTED]"])
        );
    }

    #[cfg(feature = "warp-auto")]
    #[test]
    fn ecdsa_p256_known_vectors_and_der_encoding() {
        // FIPS 186-4 known vectors: d = 1 -> G, d = 2 -> 2*G
        let mut d1 = [0u8; 32];
        d1[31] = 1;
        let sk1 = SecretKey::from_slice(&d1).expect("d=1 scalar");
        let kp1 = p256_keypair_from_secret(&sk1).expect("1*G keypair");
        let spki1 = B64_STD.decode(&kp1.public_key_spki_b64).unwrap();
        assert_eq!(spki1.len(), 91);
        assert_eq!(
            &spki1[27..59],
            &hex_literal_32("6b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c296")
        );
        assert_eq!(
            &spki1[59..91],
            &hex_literal_32("4fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5")
        );

        let mut d2 = [0u8; 32];
        d2[31] = 2;
        let sk2 = SecretKey::from_slice(&d2).expect("d=2 scalar");
        let kp2 = p256_keypair_from_secret(&sk2).expect("2*G keypair");
        let spki2 = B64_STD.decode(&kp2.public_key_spki_b64).unwrap();
        assert_eq!(
            &spki2[27..59],
            &hex_literal_32("7cf27b188d034f7e8a52380304b51ac3c08969e277f21b35a60b48fc47669978")
        );
        assert_eq!(
            &spki2[59..91],
            &hex_literal_32("07775510db8ed040293d9ac69f7430dbba7dade63ce982299e04b79d227873d1")
        );

        // Zero and out-of-range scalars + corrupt DER must be rejected
        assert!(SecretKey::from_slice(&[0u8; 32]).is_err());
        assert!(SecretKey::from_slice(&[0xffu8; 32]).is_err());
        assert!(SecretKey::from_sec1_der(b"not-a-key").is_err());

        // Random generated keypair -> valid SEC1 (121 bytes) + SPKI (91 bytes)
        let kp = generate_ecdsa_p256_der();
        let priv_bytes = B64_STD.decode(&kp.private_key_der_b64).unwrap();
        let pub_bytes = B64_STD.decode(&kp.public_key_spki_b64).unwrap();
        assert_eq!(priv_bytes.len(), 121);
        assert_eq!(pub_bytes.len(), 91);
        assert!(
            kp.public_key_spki_b64
                .starts_with("MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE")
        );
        assert!(kp.public_key_pem.contains("-----BEGIN PUBLIC KEY-----"));
        assert!(SecretKey::from_sec1_der(&priv_bytes).is_ok());

        // Cross-check with system OpenSSL if installed on host
        if let Ok(openssl_check) = std::process::Command::new("openssl")
            .args(["version"])
            .output()
            && openssl_check.status.success()
        {
            let tmp_dir = std::env::temp_dir().join(format!("tachyon_p256_{}", std::process::id()));
            let _ = std::fs::create_dir_all(&tmp_dir);
            let priv_path = tmp_dir.join("priv.der");
            std::fs::write(&priv_path, &priv_bytes).unwrap();
            let is_libressl = String::from_utf8_lossy(&openssl_check.stdout).contains("LibreSSL");
            let mut args = vec![
                "ec".to_string(),
                "-inform".to_string(),
                "DER".to_string(),
                "-in".to_string(),
                priv_path.to_string_lossy().into_owned(),
            ];
            if !is_libressl {
                args.push("-check".to_string());
            }
            args.extend([
                "-pubout".to_string(),
                "-outform".to_string(),
                "DER".to_string(),
            ]);
            let out = std::process::Command::new("openssl")
                .args(&args)
                .output()
                .expect("openssl ec invocation");
            let _ = std::fs::remove_dir_all(&tmp_dir);
            assert!(
                out.status.success(),
                "openssl ec check failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(
                out.stdout, pub_bytes,
                "openssl derived SPKI must match p256 SPKI"
            );
        }
    }

    #[test]
    fn write_bytes_with_mode_if_changed_rejects_symlink() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon_crypto_sym_{}",
            crate::crypto_gen::generate_hex(6)
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let target = tmp_dir.join("real_secret.txt");
        #[cfg_attr(not(unix), allow(unused_variables))]
        let link = tmp_dir.join("link_secret.txt");
        std::fs::write(&target, b"original").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).unwrap();
        #[cfg(unix)]
        {
            let res = write_bytes_with_mode_if_changed(&link, b"overwritten", 0o600);
            assert!(res.is_err(), "writing through symlink must fail closed");
            assert_eq!(std::fs::read(&target).unwrap(), b"original");
        }
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[cfg(feature = "warp-auto")]
    fn hex_literal_32(hex: &str) -> [u8; 32] {
        assert_eq!(hex.len(), 64);
        let mut out = [0u8; 32];
        for i in 0..32 {
            out[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap();
        }
        out
    }

    #[test]
    fn redacts_amnezia_premium_secrets_in_json_and_stars() {
        use serde_json::json;
        let input = json!({
            "outbound_sources": [{
                "id": "amz1",
                "source_type": "amnezia_premium",
                "amnezia_premium_key": "vpn://secret-payload",
                "amnezia_premium_endpoint": "https://gw.private.example",
                "amnezia_premium_public_key": "-----BEGIN PUBLIC KEY-----\nMIIB\n-----END PUBLIC KEY-----",
                "amnezia_wg_privkey": "wg-secret-privkey-value",
                "amnezia_xray_uuid": "11111111-1111-4111-8111-111111111111",
                "amnezia_device_uuid": "22222222-2222-4222-8222-222222222222"
            }]
        });
        let redacted = redact_json_value(&input);
        let s = &redacted["outbound_sources"][0];
        assert_eq!(s["amnezia_premium_key"], "[REDACTED]");
        assert_eq!(s["amnezia_premium_public_key"], "[REDACTED]");
        assert_eq!(s["amnezia_wg_privkey"], "[REDACTED]");
        assert_eq!(s["amnezia_xray_uuid"], "[REDACTED]");
        assert_eq!(s["amnezia_device_uuid"], "[REDACTED]");

        let starred = redact_json_value_stars(&input);
        let ss = &starred["outbound_sources"][0];
        assert_eq!(ss["amnezia_premium_key"], "***");
        assert_eq!(ss["amnezia_premium_endpoint"], "***");
        assert_eq!(ss["amnezia_wg_privkey"], "***");
        assert_eq!(ss["amnezia_xray_uuid"], "***");
        assert_eq!(ss["amnezia_device_uuid"], "***");
    }

    #[test]
    fn redact_json_value_masks_preshared_client_static_and_literal_key() {
        let input = serde_json::json!({
            "pre_shared_key": "wg-psk-123",
            "client_key": "pem-client-key",
            "static_key": "ovpn-static-key",
            "tls_auth_key": "ovpn-tls-auth",
            "tls_crypt_key": "ovpn-tls-crypt",
            "key": "raw-secret-key",
            "public_label": "safe-value"
        });
        let redacted = redact_json_value(&input);
        assert_eq!(redacted["pre_shared_key"], "[REDACTED]");
        assert_eq!(redacted["client_key"], "[REDACTED]");
        assert_eq!(redacted["static_key"], "[REDACTED]");
        assert_eq!(redacted["tls_auth_key"], "[REDACTED]");
        assert_eq!(redacted["tls_crypt_key"], "[REDACTED]");
        assert_eq!(redacted["key"], "[REDACTED]");
        assert_eq!(redacted["public_label"], "safe-value");
    }
}
