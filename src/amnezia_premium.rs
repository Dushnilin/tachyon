//! Native Amnezia Premium Gateway client, envelope cryptography, and node discovery.
//!
//! Pure-Rust implementation without C/OpenSSL/ring dependencies:
//! - FIPS-197 AES-256-CBC with PKCS#7 padding
//! - ASN.1 DER SubjectPublicKeyInfo / PKCS#1 RSA public key parser and PKCS#1 v1.5 encryption
//! - Gateway wire envelope builder/unwrapper (`key_payload` + `api_payload`)
//! - `vpn://` Premium key parser, device credential persistence, and multi-location sync

use crate::store::JsonMapExt;
use std::collections::HashSet;
use std::sync::OnceLock;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as B64_STD, URL_SAFE_NO_PAD as B64_URL_NO_PAD};
use num_bigint::BigUint;
use rand::RngCore;
use serde::Serialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256, Sha512};
use tokio::sync::Mutex;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::config_gen::{
    compact_vpn_uri, decode_b64_flex, decode_vpn_uri_payload,
    synthesize_share_uri_from_outbound_json,
};
use crate::core_mgr::CoreManager;
use crate::crypto_gen::{generate_uuid_v4, redact_string};
use crate::geo::detect_country_code;
use crate::store::{
    AmneziaPremiumLocation, AmneziaPremiumMeta, OutboundSource, ParsedProxyNode, unix_now_secs,
};

const AMNEZIA_APP_VERSION: &str = "5.1.1.10";
const AMNEZIA_CLI_NAME: &str = "AmneziaVPN";
const AMNEZIA_DISTRIBUTION: &str = "github";
const AMNEZIA_APP_LANGUAGE: &str = "en";
const AMNEZIA_OS_VERSION: &str = "ubuntu";
pub const MAX_AMNEZIA_SYNC_COUNTRIES: usize = 3;
const AMNEZIA_MULTI_COUNTRY_PACING_MS: u64 = 1500;
const AMNEZIA_RATE_LIMIT_COOLDOWN_SECS: u64 = 300;
const AMNEZIA_LOOPBACK_COOLDOWN_SECS: u64 = 5;
const MAX_VPN_UNWRAP_DEPTH: usize = 4;

const DEFAULT_AMNEZIA_GATEWAY_ENDPOINT: &str = "http://gw.amnezia.org:80";
const DEFAULT_AMNEZIA_GATEWAY_USER_AGENT: &str = "Go-http-client/1.1";
const AMNEZIA_PROXY_HEALTH_PATH: &str = "lmbd-health";
const DEFAULT_AMNEZIA_GATEWAY_PUBLIC_KEY_PEM: &str = "\
-----BEGIN PUBLIC KEY-----\n\
MIICIjANBgkqhkiG9w0BAQEFAAOCAg8AMIICCgKCAgEAj5mxl/4DL3Sk89ntxs5G\n\
X3JawGQWIoq6rvNkOzNGuNgedNS2+pi6hZl3Izl1Io9om4KiUlMT6mgLO1hTr9q+\n\
s7CYhlvroFA7ErucF+9L+7FCt0Igi0kIK/R2/vxd/2HaUrorn/aSvvutkYwbfxqW\n\
SwtzE+RuBeDWGvEt937OW0oqYONPYv9E4T56Dz/EZ6v2t8ejAnKLbGD/GocMmipK\n\
7etFSiSMAB2RmaztqTq4NleBepfO80XpYlW9pCSXuHcE8wxHczkzxsbyMAMsG/K3\n\
vUQY6qPtohqqzSSBwa/8u2ptNHBeor7l7DdYXeR/Nqcc4z92VUkZ5lOVR4evkS5V\n\
/wQqp5tnOJEj3NjUhEhXFoNEapbZd1bh6iQoUk7jC1TdvKJ/nPKGZAsHRpr0rNKz\n\
fx/N/Oo6lr2yh/+ps6VxTkbPmB6E85WOO3UvjImZUY0XQdBjWle/4iJLdEC77Nr0\n\
jXhdgeypucy6jkB6iBHMeVMlrNMEV7UxoBR/cCNx55zu/8sml5ByiDvCDT7sRomN\n\
NgVt5S/FaVjYuzFUifJ12ToChXFgESKFmuso7WluEaWvMIGREdrMrKQKHfYLOzWF\n\
2B5ZJDqw4o03fU4J/6rw61M1b+rjVpXMjPnzc2A+RgcjTvXv955gfZkwe4lt5wk/\n\
3j8zMVo3+zLrMTAaEeIUM0UCAwEAAQ==\n\
-----END PUBLIC KEY-----";

const DEFAULT_AMNEZIA_S3_ENDPOINTS: &[&str] = &[
    "https://s3.cloudruserapi.net/lambda-list/endpoints.json",
    "https://storage.googleapis.com/lambda-list/endpoints.json",
    "https://amnzstrg01.blob.core.windows.net/lambda-list/endpoints.json",
    "https://objectstorage.eu-zurich-1.oraclecloud.com/n/zrhfyaq6qxvh/b/lambda-list/o/endpoints.json",
    "https://s3.eu-north-1.amazonaws.com/amnezia/endpoints.json",
    "https://storage.mwsapis.ru/lambda-list/endpoints.json",
    "https://188.225.57.22/lambda-list/endpoints.json",
];

static WORKING_GATEWAY_RELAY: OnceLock<Mutex<Option<String>>> = OnceLock::new();

fn working_gateway_relay_lock() -> &'static Mutex<Option<String>> {
    WORKING_GATEWAY_RELAY.get_or_init(|| Mutex::new(None))
}

// --- FIPS-197 AES-256 + CBC + PKCS#7 ---

#[rustfmt::skip]
const AES_SBOX: [u8; 256] = [
    0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7, 0xab, 0x76,
    0xca, 0x82, 0xc9, 0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf, 0x9c, 0xa4, 0x72, 0xc0,
    0xb7, 0xfd, 0x93, 0x26, 0x36, 0x3f, 0xf7, 0xcc, 0x34, 0xa5, 0xe5, 0xf1, 0x71, 0xd8, 0x31, 0x15,
    0x04, 0xc7, 0x23, 0xc3, 0x18, 0x96, 0x05, 0x9a, 0x07, 0x12, 0x80, 0xe2, 0xeb, 0x27, 0xb2, 0x75,
    0x09, 0x83, 0x2c, 0x1a, 0x1b, 0x6e, 0x5a, 0xa0, 0x52, 0x3b, 0xd6, 0xb3, 0x29, 0xe3, 0x2f, 0x84,
    0x53, 0xd1, 0x00, 0xed, 0x20, 0xfc, 0xb1, 0x5b, 0x6a, 0xcb, 0xbe, 0x39, 0x4a, 0x4c, 0x58, 0xcf,
    0xd0, 0xef, 0xaa, 0xfb, 0x43, 0x4d, 0x33, 0x85, 0x45, 0xf9, 0x02, 0x7f, 0x50, 0x3c, 0x9f, 0xa8,
    0x51, 0xa3, 0x40, 0x8f, 0x92, 0x9d, 0x38, 0xf5, 0xbc, 0xb6, 0xda, 0x21, 0x10, 0xff, 0xf3, 0xd2,
    0xcd, 0x0c, 0x13, 0xec, 0x5f, 0x97, 0x44, 0x17, 0xc4, 0xa7, 0x7e, 0x3d, 0x64, 0x5d, 0x19, 0x73,
    0x60, 0x81, 0x4f, 0xdc, 0x22, 0x2a, 0x90, 0x88, 0x46, 0xee, 0xb8, 0x14, 0xde, 0x5e, 0x0b, 0xdb,
    0xe0, 0x32, 0x3a, 0x0a, 0x49, 0x06, 0x24, 0x5c, 0xc2, 0xd3, 0xac, 0x62, 0x91, 0x95, 0xe4, 0x79,
    0xe7, 0xc8, 0x37, 0x6d, 0x8d, 0xd5, 0x4e, 0xa9, 0x6c, 0x56, 0xf4, 0xea, 0x65, 0x7a, 0xae, 0x08,
    0xba, 0x78, 0x25, 0x2e, 0x1c, 0xa6, 0xb4, 0xc6, 0xe8, 0xdd, 0x74, 0x1f, 0x4b, 0xbd, 0x8b, 0x8a,
    0x70, 0x3e, 0xb5, 0x66, 0x48, 0x03, 0xf6, 0x0e, 0x61, 0x35, 0x57, 0xb9, 0x86, 0xc1, 0x1d, 0x9e,
    0xe1, 0xf8, 0x98, 0x11, 0x69, 0xd9, 0x8e, 0x94, 0x9b, 0x1e, 0x87, 0xe9, 0xce, 0x55, 0x28, 0xdf,
    0x8c, 0xa1, 0x89, 0x0d, 0xbf, 0xe6, 0x42, 0x68, 0x41, 0x99, 0x2d, 0x0f, 0xb0, 0x54, 0xbb, 0x16,
];

#[rustfmt::skip]
const AES_INV_SBOX: [u8; 256] = [
    0x52, 0x09, 0x6a, 0xd5, 0x30, 0x36, 0xa5, 0x38, 0xbf, 0x40, 0xa3, 0x9e, 0x81, 0xf3, 0xd7, 0xfb,
    0x7c, 0xe3, 0x39, 0x82, 0x9b, 0x2f, 0xff, 0x87, 0x34, 0x8e, 0x43, 0x44, 0xc4, 0xde, 0xe9, 0xcb,
    0x54, 0x7b, 0x94, 0x32, 0xa6, 0xc2, 0x23, 0x3d, 0xee, 0x4c, 0x95, 0x0b, 0x42, 0xfa, 0xc3, 0x4e,
    0x08, 0x2e, 0xa1, 0x66, 0x28, 0xd9, 0x24, 0xb2, 0x76, 0x5b, 0xa2, 0x49, 0x6d, 0x8b, 0xd1, 0x25,
    0x72, 0xf8, 0xf6, 0x64, 0x86, 0x68, 0x98, 0x16, 0xd4, 0xa4, 0x5c, 0xcc, 0x5d, 0x65, 0xb6, 0x92,
    0x6c, 0x70, 0x48, 0x50, 0xfd, 0xed, 0xb9, 0xda, 0x5e, 0x15, 0x46, 0x57, 0xa7, 0x8d, 0x9d, 0x84,
    0x90, 0xd8, 0xab, 0x00, 0x8c, 0xbc, 0xd3, 0x0a, 0xf7, 0xe4, 0x58, 0x05, 0xb8, 0xb3, 0x45, 0x06,
    0xd0, 0x2c, 0x1e, 0x8f, 0xca, 0x3f, 0x0f, 0x02, 0xc1, 0xaf, 0xbd, 0x03, 0x01, 0x13, 0x8a, 0x6b,
    0x3a, 0x91, 0x11, 0x41, 0x4f, 0x67, 0xdc, 0xea, 0x97, 0xf2, 0xcf, 0xce, 0xf0, 0xb4, 0xe6, 0x73,
    0x96, 0xac, 0x74, 0x22, 0xe7, 0xad, 0x35, 0x85, 0xe2, 0xf9, 0x37, 0xe8, 0x1c, 0x75, 0xdf, 0x6e,
    0x47, 0xf1, 0x1a, 0x71, 0x1d, 0x29, 0xc5, 0x89, 0x6f, 0xb7, 0x62, 0x0e, 0xaa, 0x18, 0xbe, 0x1b,
    0xfc, 0x56, 0x3e, 0x4b, 0xc6, 0xd2, 0x79, 0x20, 0x9a, 0xdb, 0xc0, 0xfe, 0x78, 0xcd, 0x5a, 0xf4,
    0x1f, 0xdd, 0xa8, 0x33, 0x88, 0x07, 0xc7, 0x31, 0xb1, 0x12, 0x10, 0x59, 0x27, 0x80, 0xec, 0x5f,
    0x60, 0x51, 0x7f, 0xa9, 0x19, 0xb5, 0x4a, 0x0d, 0x2d, 0xe5, 0x7a, 0x9f, 0x93, 0xc9, 0x9c, 0xef,
    0xa0, 0xe0, 0x3b, 0x4d, 0xae, 0x2a, 0xf5, 0xb0, 0xc8, 0xeb, 0xbb, 0x3c, 0x83, 0x53, 0x99, 0x61,
    0x17, 0x2b, 0x04, 0x7e, 0xba, 0x77, 0xd6, 0x26, 0xe1, 0x69, 0x14, 0x63, 0x55, 0x21, 0x0c, 0x7d,
];

const AES_RCON: [u8; 8] = [0x00, 0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40];

#[inline]
fn xtime(a: u8) -> u8 {
    (a << 1) ^ (((a >> 7) & 1).wrapping_mul(0x1b))
}

#[inline]
fn sub_word(w: u32) -> u32 {
    let b = w.to_be_bytes();
    u32::from_be_bytes([
        AES_SBOX[usize::from(b[0])],
        AES_SBOX[usize::from(b[1])],
        AES_SBOX[usize::from(b[2])],
        AES_SBOX[usize::from(b[3])],
    ])
}

pub fn expand_aes256_key(key: &[u8; 32]) -> [[u8; 16]; 15] {
    let mut w = [0u32; 60];
    for (i, chunk) in key.as_chunks::<4>().0.iter().enumerate() {
        w[i] = u32::from_be_bytes(*chunk);
    }
    for i in 8..60 {
        let mut temp = w[i - 1];
        if i % 8 == 0 {
            temp = sub_word(temp.rotate_left(8)) ^ (u32::from(AES_RCON[i / 8]) << 24);
        } else if i % 8 == 4 {
            temp = sub_word(temp);
        }
        w[i] = w[i - 8] ^ temp;
    }
    let mut round_keys = [[0u8; 16]; 15];
    for (r, rk) in round_keys.iter_mut().enumerate() {
        for c in 0..4 {
            let bytes = w[r * 4 + c].to_be_bytes();
            rk[c * 4..c * 4 + 4].copy_from_slice(&bytes);
        }
    }
    round_keys
}

#[inline]
fn add_round_key(state: &mut [u8; 16], rk: &[u8; 16]) {
    for (s, &k) in state.iter_mut().zip(rk.iter()) {
        *s ^= k;
    }
}

fn shift_rows(s: &mut [u8; 16]) {
    let t1 = s[1];
    s[1] = s[5];
    s[5] = s[9];
    s[9] = s[13];
    s[13] = t1;

    s.swap(2, 10);
    s.swap(6, 14);

    let t3 = s[15];
    s[15] = s[11];
    s[11] = s[7];
    s[7] = s[3];
    s[3] = t3;
}

fn inv_shift_rows(s: &mut [u8; 16]) {
    let t1 = s[13];
    s[13] = s[9];
    s[9] = s[5];
    s[5] = s[1];
    s[1] = t1;

    s.swap(2, 10);
    s.swap(6, 14);

    let t3 = s[3];
    s[3] = s[7];
    s[7] = s[11];
    s[11] = s[15];
    s[15] = t3;
}

fn mix_columns(s: &mut [u8; 16]) {
    for c in 0..4 {
        let base = c * 4;
        let (a0, a1, a2, a3) = (s[base], s[base + 1], s[base + 2], s[base + 3]);
        let t = a0 ^ a1 ^ a2 ^ a3;
        s[base] = a0 ^ t ^ xtime(a0 ^ a1);
        s[base + 1] = a1 ^ t ^ xtime(a1 ^ a2);
        s[base + 2] = a2 ^ t ^ xtime(a2 ^ a3);
        s[base + 3] = a3 ^ t ^ xtime(a3 ^ a0);
    }
}

fn inv_mix_columns(s: &mut [u8; 16]) {
    for c in 0..4 {
        let base = c * 4;
        let u = xtime(xtime(s[base] ^ s[base + 2]));
        let v = xtime(xtime(s[base + 1] ^ s[base + 3]));
        s[base] ^= u;
        s[base + 1] ^= v;
        s[base + 2] ^= u;
        s[base + 3] ^= v;
    }
    mix_columns(s);
}

pub fn aes256_encrypt_block(round_keys: &[[u8; 16]; 15], block: &[u8; 16]) -> [u8; 16] {
    let mut state = *block;
    add_round_key(&mut state, &round_keys[0]);
    for rk in &round_keys[1..14] {
        for b in &mut state {
            *b = AES_SBOX[usize::from(*b)];
        }
        shift_rows(&mut state);
        mix_columns(&mut state);
        add_round_key(&mut state, rk);
    }
    for b in &mut state {
        *b = AES_SBOX[usize::from(*b)];
    }
    shift_rows(&mut state);
    add_round_key(&mut state, &round_keys[14]);
    state
}

pub fn aes256_decrypt_block(round_keys: &[[u8; 16]; 15], block: &[u8; 16]) -> [u8; 16] {
    let mut state = *block;
    add_round_key(&mut state, &round_keys[14]);
    for rk in round_keys[1..14].iter().rev() {
        inv_shift_rows(&mut state);
        for b in &mut state {
            *b = AES_INV_SBOX[usize::from(*b)];
        }
        add_round_key(&mut state, rk);
        inv_mix_columns(&mut state);
    }
    inv_shift_rows(&mut state);
    for b in &mut state {
        *b = AES_INV_SBOX[usize::from(*b)];
    }
    add_round_key(&mut state, &round_keys[0]);
    state
}

pub fn aes256_cbc_encrypt(key: &[u8; 32], iv: &[u8; 16], plaintext: &[u8]) -> Vec<u8> {
    let rks = expand_aes256_key(key);
    let pad_len = 16 - (plaintext.len() % 16);
    let total_len = plaintext.len() + pad_len;
    let mut padded = Vec::with_capacity(total_len);
    padded.extend_from_slice(plaintext);
    padded.resize(total_len, pad_len as u8);

    let mut out = Vec::with_capacity(total_len);
    let mut prev = *iv;
    for chunk in padded.as_chunks::<16>().0 {
        let mut blk = [0u8; 16];
        for i in 0..16 {
            blk[i] = chunk[i] ^ prev[i];
        }
        let enc = aes256_encrypt_block(&rks, &blk);
        out.extend_from_slice(&enc);
        prev = enc;
    }
    out
}

pub fn aes256_cbc_decrypt(
    key: &[u8; 32],
    iv: &[u8; 16],
    ciphertext: &[u8],
) -> anyhow::Result<Vec<u8>> {
    if ciphertext.is_empty() || !ciphertext.len().is_multiple_of(16) {
        anyhow::bail!("AES-256-CBC ciphertext length must be a non-zero multiple of 16 bytes");
    }
    let rks = expand_aes256_key(key);
    let mut out = Vec::with_capacity(ciphertext.len());
    let mut prev = *iv;
    for blk in ciphertext.as_chunks::<16>().0 {
        let dec = aes256_decrypt_block(&rks, blk);
        for i in 0..16 {
            out.push(dec[i] ^ prev[i]);
        }
        prev = *blk;
    }
    let pad_byte = *out.last().unwrap_or(&0);
    let pad_len = usize::from(pad_byte);
    if !(1..=16).contains(&pad_len) || out.len() < pad_len {
        anyhow::bail!("invalid PKCS#7 padding length");
    }
    let pad_start = out.len() - pad_len;
    let mut bad = 0u8;
    for &b in &out[pad_start..] {
        bad |= b ^ pad_byte;
    }
    if bad != 0 {
        anyhow::bail!("invalid PKCS#7 padding bytes");
    }
    out.truncate(pad_start);
    Ok(out)
}

// --- ASN.1 DER RSA Public Key Parser & PKCS#1 v1.5 Encryption ---

#[derive(Debug, Clone)]
pub struct RsaPublicKey {
    pub n: BigUint,
    pub e: BigUint,
    pub modulus_bytes: usize,
}

fn read_der_tlv(data: &[u8]) -> anyhow::Result<(u8, &[u8], &[u8])> {
    if data.len() < 2 {
        anyhow::bail!("truncated ASN.1 DER element");
    }
    let tag = data[0];
    let len0 = data[1];
    let (len, hdr_len) = if (len0 & 0x80) == 0 {
        (usize::from(len0), 2usize)
    } else {
        let octets = usize::from(len0 & 0x7f);
        if octets == 0 || octets > 4 || data.len() < 2 + octets {
            anyhow::bail!("invalid ASN.1 DER length encoding");
        }
        let mut val = 0usize;
        for &b in &data[2..2 + octets] {
            val = (val << 8) | usize::from(b);
        }
        (val, 2 + octets)
    };
    let end = hdr_len
        .checked_add(len)
        .ok_or_else(|| anyhow::anyhow!("ASN.1 DER length overflow"))?;
    if end > data.len() {
        anyhow::bail!("ASN.1 DER element exceeds buffer");
    }
    Ok((tag, &data[hdr_len..end], &data[end..]))
}

fn parse_der_positive_uint(bytes: &[u8]) -> anyhow::Result<BigUint> {
    if bytes.is_empty() || (bytes[0] & 0x80) != 0 {
        anyhow::bail!("expected positive ASN.1 DER integer");
    }
    let mut trimmed = bytes;
    while trimmed.len() > 1 && trimmed[0] == 0 {
        trimmed = &trimmed[1..];
    }
    Ok(BigUint::from_bytes_be(trimmed))
}

fn parse_pkcs1_rsa_public_key_der(der: &[u8]) -> anyhow::Result<RsaPublicKey> {
    let (seq_tag, seq_body, rest) = read_der_tlv(der)?;
    if seq_tag != 0x30 || !rest.is_empty() {
        anyhow::bail!("expected RSAPublicKey ASN.1 SEQUENCE");
    }
    let (n_tag, n_bytes, after_n) = read_der_tlv(seq_body)?;
    if n_tag != 0x02 {
        anyhow::bail!("expected INTEGER modulus in RSAPublicKey");
    }
    let (e_tag, e_bytes, tail) = read_der_tlv(after_n)?;
    if e_tag != 0x02 || !tail.is_empty() {
        anyhow::bail!("expected INTEGER exponent in RSAPublicKey");
    }
    let n = parse_der_positive_uint(n_bytes)?;
    let e = parse_der_positive_uint(e_bytes)?;
    let modulus_bytes = (n.bits() as usize).div_ceil(8);
    if !(64..=1024).contains(&modulus_bytes) {
        anyhow::bail!("unsupported RSA modulus size ({modulus_bytes} bytes)");
    }
    if e < BigUint::from(3u32) || !e.bit(0) {
        anyhow::bail!("invalid RSA public exponent");
    }
    Ok(RsaPublicKey {
        n,
        e,
        modulus_bytes,
    })
}

fn parse_spki_rsa_public_key_der(der: &[u8]) -> anyhow::Result<RsaPublicKey> {
    // OID 1.2.840.113549.1.1.1 (rsaEncryption)
    const RSA_ENCRYPTION_OID: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];

    let (seq_tag, seq_body, rest) = read_der_tlv(der)?;
    if seq_tag != 0x30 || !rest.is_empty() {
        anyhow::bail!("expected SubjectPublicKeyInfo ASN.1 SEQUENCE");
    }
    let (alg_tag, alg_body, after_alg) = read_der_tlv(seq_body)?;
    if alg_tag != 0x30 {
        anyhow::bail!("expected AlgorithmIdentifier SEQUENCE");
    }
    let (oid_tag, oid_bytes, _) = read_der_tlv(alg_body)?;
    if oid_tag != 0x06 || oid_bytes != RSA_ENCRYPTION_OID {
        anyhow::bail!("unsupported SPKI algorithm OID (expected rsaEncryption)");
    }
    let (bit_tag, bit_bytes, tail) = read_der_tlv(after_alg)?;
    if bit_tag != 0x03 || bit_bytes.is_empty() || bit_bytes[0] != 0 || !tail.is_empty() {
        anyhow::bail!("expected SubjectPublicKey BIT STRING");
    }
    parse_pkcs1_rsa_public_key_der(&bit_bytes[1..])
}

pub fn parse_rsa_public_key_pem(raw: &str) -> anyhow::Result<RsaPublicKey> {
    let normalized = raw.trim().replace("\\n", "\n");
    if normalized.is_empty() {
        anyhow::bail!("empty RSA public key");
    }
    let mut is_pkcs1 = false;
    let b64_body: String = if let Some(start) = normalized.find("-----BEGIN PUBLIC KEY-----") {
        let after = &normalized[start + "-----BEGIN PUBLIC KEY-----".len()..];
        let end = after
            .find("-----END PUBLIC KEY-----")
            .ok_or_else(|| anyhow::anyhow!("unterminated PUBLIC KEY PEM block"))?;
        after[..end]
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect()
    } else if let Some(start) = normalized.find("-----BEGIN RSA PUBLIC KEY-----") {
        is_pkcs1 = true;
        let after = &normalized[start + "-----BEGIN RSA PUBLIC KEY-----".len()..];
        let end = after
            .find("-----END RSA PUBLIC KEY-----")
            .ok_or_else(|| anyhow::anyhow!("unterminated RSA PUBLIC KEY PEM block"))?;
        after[..end]
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect()
    } else {
        normalized.chars().filter(|c| !c.is_whitespace()).collect()
    };

    let der = decode_b64_flex(&b64_body)
        .ok_or_else(|| anyhow::anyhow!("invalid base64 in gateway RSA public key"))?;
    if is_pkcs1 {
        parse_pkcs1_rsa_public_key_der(&der)
    } else {
        parse_spki_rsa_public_key_der(&der).or_else(|_| parse_pkcs1_rsa_public_key_der(&der))
    }
}

pub fn rsa_pkcs1_v15_encrypt(pub_key: &RsaPublicKey, msg: &[u8]) -> anyhow::Result<Vec<u8>> {
    let k = pub_key.modulus_bytes;
    if msg.len() + 11 > k {
        anyhow::bail!(
            "message too long for RSA PKCS#1 v1.5 ({} > {})",
            msg.len(),
            k - 11
        );
    }
    let ps_len = k - msg.len() - 3;
    let mut ps = Vec::with_capacity(ps_len);
    let mut rng = rand::thread_rng();
    let mut buf = [0u8; 64];
    while ps.len() < ps_len {
        rng.fill_bytes(&mut buf);
        for &b in &buf {
            if b != 0 {
                ps.push(b);
                if ps.len() == ps_len {
                    break;
                }
            }
        }
    }
    let mut em = Vec::with_capacity(k);
    em.push(0x00);
    em.push(0x02);
    em.extend_from_slice(&ps);
    em.push(0x00);
    em.extend_from_slice(msg);

    let m = BigUint::from_bytes_be(&em);
    let c = m.modpow(&pub_key.e, &pub_key.n);
    let c_bytes = c.to_bytes_be();
    let mut out = vec![0u8; k];
    if c_bytes.len() <= k {
        out[k - c_bytes.len()..].copy_from_slice(&c_bytes);
    } else {
        out.copy_from_slice(&c_bytes[c_bytes.len() - k..]);
    }
    Ok(out)
}

// --- Gateway Envelope ---

pub struct GatewayEnvelopeSession {
    pub aes_key: [u8; 32],
    pub iv16: [u8; 16],
    pub request_id: String,
    pub encrypted: bool,
    pub body_json: Value,
}

pub fn build_gateway_envelope(
    payload: &Value,
    gateway_public_key_pem: &str,
) -> anyhow::Result<GatewayEnvelopeSession> {
    let request_id = generate_uuid_v4();
    let mut aes_key = [0u8; 32];
    let mut aes_iv = [0u8; 32];
    let mut aes_salt = [0u8; 8];
    let mut rng = rand::thread_rng();
    rng.fill_bytes(&mut aes_key);
    rng.fill_bytes(&mut aes_iv);
    rng.fill_bytes(&mut aes_salt);
    let iv16: [u8; 16] = aes_iv[..16].try_into()?;

    let trimmed_pem = gateway_public_key_pem.trim();
    if trimmed_pem.is_empty() {
        return Ok(GatewayEnvelopeSession {
            aes_key,
            iv16,
            request_id,
            encrypted: false,
            body_json: payload.clone(),
        });
    }

    let rsa_pub = parse_rsa_public_key_pem(trimmed_pem)?;
    let key_obj = json!({
        "aes_key": B64_STD.encode(aes_key),
        "aes_iv": B64_STD.encode(aes_iv),
        "aes_salt": B64_STD.encode(aes_salt),
    });
    let key_bytes = serde_json::to_vec(&key_obj)?;
    let key_cipher = rsa_pkcs1_v15_encrypt(&rsa_pub, &key_bytes)?;
    let key_payload = B64_STD.encode(&key_cipher);

    let payload_bytes = serde_json::to_vec(payload)?;
    let api_cipher = aes256_cbc_encrypt(&aes_key, &iv16, &payload_bytes);
    let api_payload = B64_STD.encode(&api_cipher);

    Ok(GatewayEnvelopeSession {
        aes_key,
        iv16,
        request_id,
        encrypted: true,
        body_json: json!({
            "key_payload": key_payload,
            "api_payload": api_payload,
        }),
    })
}

pub fn unwrap_gateway_response(
    raw_body: &[u8],
    session: &GatewayEnvelopeSession,
) -> anyhow::Result<Value> {
    let trimmed_bytes = trim_ascii_bytes(raw_body);
    if trimmed_bytes.is_empty() {
        anyhow::bail!("empty response from Amnezia Premium gateway");
    }

    if let Ok(parsed) = serde_json::from_slice::<Value>(trimmed_bytes) {
        if session.encrypted
            && let Some(obj) = parsed.as_object()
            && obj.len() <= 2
            && let Some(enc_b64) = obj.get("api_payload").and_then(Value::as_str)
            && !obj.contains_key("error")
            && !obj.contains_key("message")
            && let Some(cipher) = decode_gateway_b64(enc_b64)
            && let Ok(plain) = aes256_cbc_decrypt(&session.aes_key, &session.iv16, &cipher)
            && let Ok(inner_json) = serde_json::from_slice::<Value>(&plain)
        {
            return Ok(inner_json);
        }
        return Ok(parsed);
    }

    if session.encrypted {
        if let Ok(text) = std::str::from_utf8(trimmed_bytes) {
            let unquoted = text.trim().trim_matches('"');
            if let Some(cipher) = decode_gateway_b64(unquoted)
                && let Ok(plain) = aes256_cbc_decrypt(&session.aes_key, &session.iv16, &cipher)
                && let Ok(val) = serde_json::from_slice::<Value>(&plain)
            {
                return Ok(val);
            }
        }
        if raw_body.len().is_multiple_of(16)
            && let Ok(plain) = aes256_cbc_decrypt(&session.aes_key, &session.iv16, raw_body)
            && let Ok(val) = serde_json::from_slice::<Value>(&plain)
        {
            return Ok(val);
        }
    }

    let preview = redact_string(&String::from_utf8_lossy(
        &trimmed_bytes[..trimmed_bytes.len().min(180)],
    ));
    anyhow::bail!("failed to parse Amnezia Premium gateway response: {preview}")
}

fn decode_gateway_b64(s: &str) -> Option<Vec<u8>> {
    let clean: String = s.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if clean.is_empty() {
        return None;
    }
    B64_STD
        .decode(&clean)
        .ok()
        .or_else(|| decode_b64_flex(&clean))
}

fn trim_ascii_bytes(mut bytes: &[u8]) -> &[u8] {
    while let Some(&first) = bytes.first() {
        if first.is_ascii_whitespace() {
            bytes = &bytes[1..];
        } else {
            break;
        }
    }
    while let Some(&last) = bytes.last() {
        if last.is_ascii_whitespace() {
            bytes = &bytes[..bytes.len() - 1];
        } else {
            break;
        }
    }
    bytes
}

// --- Key Parser & Credentials ---

#[derive(Debug, Clone, Serialize)]
pub struct AmneziaPremiumKeyInfo {
    pub api_endpoint: String,
    #[serde(skip_serializing)]
    pub api_key: String,
    #[serde(skip_serializing)]
    pub gateway_public_key: String,
    pub has_api_key: bool,
    pub has_gateway_public_key: bool,
    pub service_type: String,
    pub user_country_code: String,
    pub default_protocol: String,
    pub description: String,
    pub available_countries: Vec<AmneziaPremiumLocation>,
    pub subscription_status: String,
    pub end_date: String,
    pub expire_unix: i64,
    pub is_expired: bool,
}

fn lookup_str_in_obj(obj: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    for &k in keys {
        if let Some(s) = obj.get(k).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn sanitize_label_text(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|&c| !c.is_control())
        .take(200)
        .collect()
}

fn normalize_vpn_scheme(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 6 && trimmed[..6].eq_ignore_ascii_case("vpn://") {
        format!("vpn://{}", &trimmed[6..])
    } else {
        trimmed.to_string()
    }
}

fn unwrap_vpn_payload_text(raw: &str) -> anyhow::Result<(String, String)> {
    let mut cur = normalize_vpn_scheme(raw);
    let mut last_frag = String::new();
    for _ in 0..MAX_VPN_UNWRAP_DEPTH {
        let trimmed = cur.trim();
        if trimmed.starts_with("vpn://") {
            let compact = compact_vpn_uri(trimmed);
            let (text, frag) = decode_vpn_uri_payload(&compact)
                .map_err(|code| anyhow::anyhow!("invalid Amnezia vpn:// key ({code})"))?;
            if !frag.is_empty() {
                last_frag = frag;
            }
            cur = normalize_vpn_scheme(&text);
        } else if trimmed.starts_with('{') {
            return Ok((trimmed.to_string(), last_frag));
        } else if let Some(decoded) = decode_b64_flex(trimmed) {
            let synthetic = format!("vpn://{}", B64_STD.encode(decoded));
            let (text, frag) = decode_vpn_uri_payload(&synthetic)
                .map_err(|code| anyhow::anyhow!("invalid Amnezia key payload ({code})"))?;
            if !frag.is_empty() {
                last_frag = frag;
            }
            cur = normalize_vpn_scheme(&text);
        } else {
            return Ok((trimmed.to_string(), last_frag));
        }
    }
    anyhow::bail!("Amnezia vpn:// key nesting exceeds limit")
}

pub fn parse_iso8601_unix(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.bytes().all(|b| b.is_ascii_digit()) {
        let v = trimmed.parse::<i64>().ok()?;
        return (v > 0).then_some(if v > 10_000_000_000 { v / 1000 } else { v });
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() < 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year: i64 = trimmed[0..4].parse().ok()?;
    let month: u32 = trimmed[5..7].parse().ok()?;
    let day: u32 = trimmed[8..10].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (hour, min, sec) = if bytes.len() >= 19 && (bytes[10] == b'T' || bytes[10] == b' ') {
        let h: u32 = trimmed[11..13].parse().ok()?;
        let m: u32 = trimmed[14..16].parse().ok()?;
        let s: u32 = trimmed[17..19].parse().ok()?;
        if h > 23 || m > 59 || s > 60 {
            return None;
        }
        (i64::from(h), i64::from(m), i64::from(s.min(59)))
    } else {
        (23, 59, 59)
    };
    let tz_offset_secs = parse_tz_offset_secs(&trimmed[10..]);
    let days = days_from_civil(year, month, day)?;
    Some(days * 86_400 + hour * 3600 + min * 60 + sec - tz_offset_secs)
}

fn parse_tz_offset_secs(tail: &str) -> i64 {
    let bytes = tail.as_bytes();
    if bytes.len() < 10 {
        return 0;
    }
    let mut idx = 9;
    while idx < bytes.len() {
        let b = bytes[idx];
        if b == b'Z' || b == b'z' {
            return 0;
        }
        if (b == b'+' || b == b'-') && idx + 3 <= bytes.len() {
            let sign = if b == b'-' { -1i64 } else { 1i64 };
            let rest = &tail[idx + 1..];
            let (hh_str, mm_str) = if let Some((h, m)) = rest.split_once(':') {
                (h, m.get(..2).unwrap_or(m))
            } else if rest.len() >= 4 {
                (&rest[..2], &rest[2..4])
            } else if rest.len() >= 2 {
                (&rest[..2], "00")
            } else {
                return 0;
            };
            let hh = hh_str.parse::<i64>().unwrap_or(0);
            let mm = mm_str.parse::<i64>().unwrap_or(0);
            if hh <= 23 && mm <= 59 {
                return sign * (hh * 3600 + mm * 60);
            }
            return 0;
        }
        idx += 1;
    }
    0
}

/// Howard Hinnant's civil-to-days algorithm (days since 1970-01-01).
fn days_from_civil(y: i64, m: u32, d: u32) -> Option<i64> {
    if !(1970..=2100).contains(&y) {
        return None;
    }
    let m_i = i64::from(m);
    let d_i = i64::from(d);
    let y_adj = y - if m_i <= 2 { 1 } else { 0 };
    let era = y_adj.div_euclid(400);
    let yoe = y_adj.rem_euclid(400);
    let doy = (153 * (m_i + if m_i > 2 { -3 } else { 9 }) + 2) / 5 + d_i - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

fn parse_countries_array(val: Option<&Value>) -> Vec<AmneziaPremiumLocation> {
    let Some(arr) = val.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for item in arr {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let code = lookup_str_in_obj(
            obj,
            &[
                "server_country_code",
                "country_code",
                "countryCode",
                "code",
                "id",
            ],
        )
        .unwrap_or_default();
        let name = lookup_str_in_obj(
            obj,
            &[
                "server_country_name",
                "country_name",
                "countryName",
                "name",
                "title",
            ],
        )
        .unwrap_or_default();
        let key_norm = if !code.is_empty() {
            code.to_ascii_uppercase()
        } else {
            name.to_ascii_uppercase()
        };
        if key_norm.is_empty() || !seen.insert(key_norm) {
            continue;
        }
        let protocols: Vec<String> = obj
            .get("available_protocols")
            .or_else(|| obj.get("availableProtocols"))
            .or_else(|| obj.get("protocols"))
            .and_then(Value::as_array)
            .map(|p_arr| {
                p_arr
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        out.push(AmneziaPremiumLocation {
            country_code: code,
            country_name: sanitize_label_text(&name),
            protocols,
        });
    }
    out
}

fn extract_subscription_fields(
    root: &Map<String, Value>,
    now_unix: i64,
) -> (String, String, i64, bool, Option<u32>, Option<u32>) {
    let sub_obj = root
        .get("subscription")
        .or_else(|| root.get("service_info"))
        .and_then(Value::as_object);
    let end_date = sub_obj
        .and_then(|s| {
            lookup_str_in_obj(
                s,
                &[
                    "end_date",
                    "endDate",
                    "expire_date",
                    "expires_at",
                    "expired_at",
                ],
            )
        })
        .or_else(|| {
            lookup_str_in_obj(
                root,
                &[
                    "end_date",
                    "endDate",
                    "subscription_end_date",
                    "expire_date",
                    "expires_at",
                ],
            )
        })
        .unwrap_or_default();
    let status = sub_obj
        .and_then(|s| lookup_str_in_obj(s, &["subscription_status", "status", "state"]))
        .or_else(|| lookup_str_in_obj(root, &["subscription_status", "status", "state"]))
        .unwrap_or_default();
    let explicit_expired = sub_obj
        .and_then(|s| s.get("is_expired").or_else(|| s.get("expired")))
        .or_else(|| root.get("is_expired").or_else(|| root.get("expired")))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let expire_unix = parse_iso8601_unix(&end_date).unwrap_or(0);
    let status_lc = status.trim().to_ascii_lowercase();
    let status_expired = matches!(
        status_lc.as_str(),
        "expired" | "inactive" | "cancelled" | "canceled" | "suspended" | "blocked" | "revoked"
    );
    let date_expired = expire_unix > 0 && expire_unix <= now_unix;
    let is_expired = explicit_expired || status_expired || date_expired;

    let parse_opt_u32 = |keys: &[&str]| -> Option<u32> {
        for &k in keys {
            if let Some(v) = sub_obj.and_then(|s| s.get(k)).or_else(|| root.get(k)) {
                if let Some(n) = v.as_u64().and_then(|n| u32::try_from(n).ok()) {
                    return Some(n);
                }
                if let Some(s) = v.as_str().and_then(|s| s.trim().parse::<u32>().ok()) {
                    return Some(s);
                }
            }
        }
        None
    };

    let active_devices = parse_opt_u32(&[
        "active_device_count",
        "activeDeviceCount",
        "active_devices",
        "devices_count",
        "used_devices",
    ]);
    let max_devices = parse_opt_u32(&[
        "max_device_count",
        "maxDeviceCount",
        "max_devices",
        "device_limit",
    ]);

    (
        status,
        end_date,
        expire_unix,
        is_expired,
        active_devices,
        max_devices,
    )
}

pub fn validate_gateway_endpoint_url(url: &str) -> anyhow::Result<String> {
    let trimmed = url.trim().trim_end_matches('/');
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        anyhow::bail!("invalid Amnezia Premium gateway URL");
    }
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        anyhow::bail!("Amnezia Premium gateway URL must start with http:// or https://");
    }
    Ok(trimmed.to_string())
}

pub fn build_gateway_action_url(endpoint: &str, action: &str) -> anyhow::Result<String> {
    let clean = validate_gateway_endpoint_url(endpoint)?;
    let base = clean.strip_suffix("/v1").unwrap_or(&clean);
    let act = action.trim().trim_start_matches('/');
    if act.starts_with("v1/") {
        Ok(format!("{base}/{act}"))
    } else {
        Ok(format!("{base}/v1/{act}"))
    }
}

pub fn parse_amnezia_premium_key(
    raw_key: &str,
    endpoint_override: &str,
    public_key_override: &str,
) -> anyhow::Result<AmneziaPremiumKeyInfo> {
    let trimmed = raw_key.trim();
    if trimmed.is_empty() {
        anyhow::bail!("Amnezia Premium key is empty");
    }
    let (json_text, frag_label) = unwrap_vpn_payload_text(trimmed)?;
    let root_val: Value = serde_json::from_str(json_text.trim())
        .map_err(|e| anyhow::anyhow!("Amnezia Premium key does not contain valid JSON: {e}"))?;
    let root = root_val
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("Amnezia Premium key JSON must be an object"))?;

    let api_config_obj = root.get("api_config").and_then(Value::as_object);
    let api_config_url = root
        .get("api_config")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| {
            let low = s.to_ascii_lowercase();
            low.starts_with("http://") || low.starts_with("https://")
        })
        .map(str::to_string);
    let lookup_root_or_api = |keys: &[&str]| -> Option<String> {
        lookup_str_in_obj(root, keys)
            .or_else(|| api_config_obj.and_then(|c| lookup_str_in_obj(c, keys)))
    };

    let endpoint_raw = if !endpoint_override.trim().is_empty() {
        endpoint_override.trim().to_string()
    } else {
        lookup_root_or_api(&["api_endpoint", "apiEndpoint", "endpoint", "api_url", "url"])
            .or(api_config_url)
            .unwrap_or_else(|| DEFAULT_AMNEZIA_GATEWAY_ENDPOINT.to_string())
    };
    let api_endpoint = validate_gateway_endpoint_url(&endpoint_raw)?;

    let extract_api_key_in_obj = |obj: &Map<String, Value>| -> Option<String> {
        obj.get("auth_data")
            .and_then(|a| match a {
                Value::Object(m) => lookup_str_in_obj(m, &["api_key", "apiKey", "token"]),
                Value::String(s) => {
                    let t = s.trim();
                    (!t.is_empty()).then(|| t.to_string())
                }
                _ => None,
            })
            .or_else(|| {
                lookup_str_in_obj(
                    obj,
                    &[
                        "api_key",
                        "cloud_api_key",
                        "apiKey",
                        "access_token",
                        "token",
                    ],
                )
            })
    };
    let api_key = extract_api_key_in_obj(root)
        .or_else(|| api_config_obj.and_then(extract_api_key_in_obj))
        .ok_or_else(|| anyhow::anyhow!("Amnezia Premium key is missing auth_data.api_key"))?;

    let gateway_public_key = if !public_key_override.trim().is_empty() {
        public_key_override.trim().replace("\\n", "\n")
    } else {
        lookup_root_or_api(&[
            "gateway_public_key",
            "public_key",
            "rsa_public_key",
            "api_public_key",
            "publicKey",
        ])
        .map(|s| s.replace("\\n", "\n"))
        .unwrap_or_else(|| {
            if api_endpoint.to_ascii_lowercase().contains("gw.amnezia.org") {
                DEFAULT_AMNEZIA_GATEWAY_PUBLIC_KEY_PEM.to_string()
            } else {
                String::new()
            }
        })
    };
    if !gateway_public_key.is_empty() {
        parse_rsa_public_key_pem(&gateway_public_key)?;
    }

    let service_type = lookup_root_or_api(&["service_type", "serviceType"])
        .unwrap_or_else(|| "amnezia-premium".to_string());
    let user_country_code =
        lookup_root_or_api(&["user_country_code", "userCountryCode", "country_code"])
            .unwrap_or_default();

    let raw_proto = lookup_root_or_api(&[
        "service_protocol",
        "serviceProtocol",
        "default_protocol",
        "protocol",
    ])
    .unwrap_or_default();
    let default_protocol = if raw_proto.is_empty()
        || raw_proto.eq_ignore_ascii_case("cloud")
        || raw_proto.to_ascii_lowercase().contains("premium")
    {
        "awg".to_string()
    } else {
        raw_proto
    };

    let description = lookup_root_or_api(&["description", "name", "title"])
        .map(|s| sanitize_label_text(&s))
        .filter(|s| !s.is_empty())
        .unwrap_or(frag_label);

    let available_countries = parse_countries_array(
        root.get("available_countries")
            .or_else(|| root.get("availableCountries"))
            .or_else(|| root.get("countries"))
            .or_else(|| {
                api_config_obj.and_then(|c| {
                    c.get("available_countries")
                        .or_else(|| c.get("availableCountries"))
                        .or_else(|| c.get("countries"))
                })
            }),
    );

    let (subscription_status, end_date, expire_unix, is_expired, _, _) =
        extract_subscription_fields(root, unix_now_secs());

    let has_gateway_public_key = !gateway_public_key.is_empty();
    Ok(AmneziaPremiumKeyInfo {
        api_endpoint,
        api_key,
        gateway_public_key,
        has_api_key: true,
        has_gateway_public_key,
        service_type,
        user_country_code,
        default_protocol,
        description,
        available_countries,
        subscription_status,
        end_date,
        expire_unix,
        is_expired,
    })
}

pub fn inspect_amnezia_premium_key(
    raw_key: &str,
    endpoint_override: &str,
    public_key_override: &str,
) -> anyhow::Result<Value> {
    let info = parse_amnezia_premium_key(raw_key, endpoint_override, public_key_override)?;
    let mut protocols = Vec::new();
    for loc in &info.available_countries {
        for p in &loc.protocols {
            if !protocols.iter().any(|existing| existing == p) {
                protocols.push(p.clone());
            }
        }
    }
    if protocols.is_empty() && !info.default_protocol.is_empty() {
        protocols.push(info.default_protocol.clone());
    }
    Ok(json!({
        "ok": true,
        "info": info,
        "available_protocols": protocols,
    }))
}

pub fn derive_wg_public_key_b64(priv_b64: &str) -> anyhow::Result<String> {
    let raw = decode_b64_flex(priv_b64.trim())
        .ok_or_else(|| anyhow::anyhow!("invalid base64 WireGuard private key"))?;
    let arr: [u8; 32] = raw
        .try_into()
        .map_err(|_| anyhow::anyhow!("WireGuard private key must be 32 bytes"))?;
    let secret = StaticSecret::from(arr);
    let public = PublicKey::from(&secret);
    Ok(B64_STD.encode(public.as_bytes()))
}

fn is_valid_uuid_like(raw: &str) -> bool {
    let t = raw.trim();
    t.len() == 36
        && t != "[REDACTED]"
        && t.as_bytes()[8] == b'-'
        && t.as_bytes()[13] == b'-'
        && t.as_bytes()[18] == b'-'
        && t.as_bytes()[23] == b'-'
}

pub fn ensure_amnezia_credentials(src: &mut OutboundSource) -> bool {
    let mut changed = false;
    if !is_valid_uuid_like(&src.amnezia_device_uuid) {
        src.amnezia_device_uuid = generate_uuid_v4();
        changed = true;
    }
    if derive_wg_public_key_b64(&src.amnezia_wg_privkey).is_err() {
        let secret = StaticSecret::random_from_rng(rand::thread_rng());
        src.amnezia_wg_privkey = B64_STD.encode(secret.to_bytes());
        changed = true;
    }
    if !is_valid_uuid_like(&src.amnezia_xray_uuid) {
        src.amnezia_xray_uuid = generate_uuid_v4();
        changed = true;
    }
    changed
}

// --- Protocol Classification & Placeholder Substitution ---

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmneziaProtoKind {
    Awg,
    Vless,
    Other,
}

pub fn classify_gateway_protocol(raw: &str) -> AmneziaProtoKind {
    let lc = raw.trim().to_ascii_lowercase();
    if matches!(
        lc.as_str(),
        "awg" | "awg2" | "amnezia-awg" | "amnezia-awg2" | "wireguard" | "amnezia-wireguard" | "wg"
    ) || lc.contains("awg")
        || lc.contains("wireguard")
    {
        AmneziaProtoKind::Awg
    } else if matches!(
        lc.as_str(),
        "xray" | "vless" | "amnezia-xray" | "xray-reality" | "amnezia-ssxray" | "ssxray"
    ) || lc.contains("xray")
        || lc.contains("vless")
    {
        AmneziaProtoKind::Vless
    } else {
        AmneziaProtoKind::Other
    }
}

pub fn select_protocols_for_location(
    preference: &str,
    default_proto: &str,
    available: &[String],
) -> Vec<String> {
    let pref = preference.trim().to_ascii_lowercase();
    let mut avail: Vec<String> = available
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    match pref.as_str() {
        "" | "auto" => {
            if avail.is_empty() {
                let def = default_proto.trim();
                return vec![if def.is_empty() {
                    "awg".to_string()
                } else {
                    def.to_string()
                }];
            }
            if !default_proto.trim().is_empty()
                && let Some(matched) = avail
                    .iter()
                    .find(|p| p.eq_ignore_ascii_case(default_proto.trim()))
            {
                return vec![matched.clone()];
            }
            if let Some(awg) = avail
                .iter()
                .find(|p| classify_gateway_protocol(p) == AmneziaProtoKind::Awg)
            {
                return vec![awg.clone()];
            }
            if let Some(vless) = avail
                .iter()
                .find(|p| classify_gateway_protocol(p) == AmneziaProtoKind::Vless)
            {
                return vec![vless.clone()];
            }
            vec![avail.swap_remove(0)]
        }
        "awg" | "wireguard" | "wg" | "amnezia-awg" => {
            if avail.is_empty() {
                return vec!["awg".to_string()];
            }
            avail
                .into_iter()
                .find(|p| classify_gateway_protocol(p) == AmneziaProtoKind::Awg)
                .into_iter()
                .collect()
        }
        "vless" | "xray" | "amnezia-xray" => {
            if avail.is_empty() {
                return vec!["xray".to_string()];
            }
            avail
                .into_iter()
                .find(|p| classify_gateway_protocol(p) == AmneziaProtoKind::Vless)
                .into_iter()
                .collect()
        }
        "all" => {
            if avail.is_empty() {
                let def = default_proto.trim();
                return vec![if def.is_empty() {
                    "awg".to_string()
                } else {
                    def.to_string()
                }];
            }
            let mut out = Vec::new();
            let mut seen = HashSet::new();
            for p in avail {
                if seen.insert(p.to_ascii_lowercase()) {
                    out.push(p);
                }
            }
            out
        }
        other => {
            if avail.is_empty() {
                vec![other.to_string()]
            } else if let Some(exact) = avail.iter().find(|p| p.eq_ignore_ascii_case(other)) {
                vec![exact.clone()]
            } else {
                Vec::new()
            }
        }
    }
}

fn substitute_client_placeholders_str(
    input: &str,
    wg_privkey: &str,
    wg_pubkey: &str,
    xray_uuid: &str,
) -> String {
    let mut out = input.to_string();
    if !wg_privkey.is_empty() && out.contains("$WIREGUARD_CLIENT_PRIVATE_KEY") {
        out = out.replace("$WIREGUARD_CLIENT_PRIVATE_KEY", wg_privkey);
    }
    if !wg_pubkey.is_empty() && out.contains("$WIREGUARD_CLIENT_PUBLIC_KEY") {
        out = out.replace("$WIREGUARD_CLIENT_PUBLIC_KEY", wg_pubkey);
    }
    if !xray_uuid.is_empty() && out.contains("$XRAY_CLIENT_UUID") {
        out = out.replace("$XRAY_CLIENT_UUID", xray_uuid);
    }
    out
}

fn substitute_client_placeholders_json(
    val: &mut Value,
    wg_privkey: &str,
    wg_pubkey: &str,
    xray_uuid: &str,
) {
    match val {
        Value::String(s) => {
            if s.contains("$WIREGUARD_CLIENT_") || s.contains("$XRAY_CLIENT_UUID") {
                *s = substitute_client_placeholders_str(s, wg_privkey, wg_pubkey, xray_uuid);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                substitute_client_placeholders_json(item, wg_privkey, wg_pubkey, xray_uuid);
            }
        }
        Value::Object(map) => {
            for v in map.values_mut() {
                substitute_client_placeholders_json(v, wg_privkey, wg_pubkey, xray_uuid);
            }
        }
        _ => {}
    }
}

fn format_location_node_tag(
    loc: &AmneziaPremiumLocation,
    proto_raw: &str,
    include_proto_badge: bool,
    sub_idx: usize,
    sub_total: usize,
) -> String {
    let code = loc.country_code.trim().to_ascii_uppercase();
    let name = loc.country_name.trim();
    let mut base = if !name.is_empty() && !code.is_empty() {
        if name.to_ascii_uppercase().contains(&code) {
            name.to_string()
        } else {
            format!("{name} ({code})")
        }
    } else if !name.is_empty() {
        name.to_string()
    } else if !code.is_empty() {
        code
    } else {
        "Amnezia Premium".to_string()
    };
    if include_proto_badge {
        let badge = match classify_gateway_protocol(proto_raw) {
            AmneziaProtoKind::Awg => "AWG",
            AmneziaProtoKind::Vless => "VLESS",
            AmneziaProtoKind::Other => proto_raw.trim(),
        };
        if !badge.is_empty() {
            base = format!("{base} [{badge}]");
        }
    }
    if sub_total > 1 {
        base = format!("{base} #{}", sub_idx + 1);
    }
    base
}

fn is_placeholder_server_addr(raw: &str) -> bool {
    let trimmed = raw.trim();
    let host = if let Some(rest) = trimmed.strip_prefix('[') {
        rest.split(']').next().unwrap_or("").trim()
    } else if trimmed.parse::<std::net::IpAddr>().is_ok() {
        trimmed
    } else if let Some((h, p)) = trimmed.rsplit_once(':')
        && p.bytes().all(|b| b.is_ascii_digit())
    {
        h.trim()
    } else {
        trimmed
    };
    if host.is_empty() || host.contains('$') || host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_unspecified(),
            std::net::IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
        };
    }
    false
}

fn substitute_remote_host_placeholder(text: &str) -> String {
    let trimmed = text.trim();
    if !trimmed.starts_with('{') {
        return text.to_string();
    }
    let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
        return text.to_string();
    };
    let host = ["hostName", "host_name", "server", "host"]
        .iter()
        .find_map(|k| val.get(*k).and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let Some(host) = host else {
        return text.to_string();
    };
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let formatted = if bare.contains(':') {
        format!("[{bare}]")
    } else {
        bare.to_string()
    };
    text.replace("$REMOTE_HOST", &formatted)
        .replace("$SERVER_IP_ADDRESS", bare)
}

#[allow(clippy::too_many_arguments)]
pub async fn decode_gateway_config_to_nodes(
    core: &CoreManager,
    raw_config: &str,
    loc: &AmneziaPremiumLocation,
    proto_raw: &str,
    include_proto_badge: bool,
    _idx: usize,
    wg_privkey: &str,
    wg_pubkey: &str,
    xray_uuid: &str,
) -> anyhow::Result<Vec<ParsedProxyNode>> {
    let trimmed = raw_config.trim();
    if trimmed.is_empty() {
        anyhow::bail!("empty config returned for {}", loc.country_code);
    }
    let (decoded_text, _) = unwrap_vpn_payload_text(trimmed)?;
    let with_host = substitute_remote_host_placeholder(&decoded_text);
    let substituted =
        substitute_client_placeholders_str(&with_host, wg_privkey, wg_pubkey, xray_uuid);

    let mut nodes = core
        .parse_subscription_payload_via_core(&substituted)
        .await
        .map_err(|err| anyhow::anyhow!("failed to decode gateway config ({err})"))?;

    let mut skipped_placeholder: Option<String> = None;
    nodes.retain(|node| {
        if is_placeholder_server_addr(&node.server) {
            if skipped_placeholder.is_none() {
                skipped_placeholder = Some(node.server.clone());
            }
            false
        } else {
            true
        }
    });
    if nodes.is_empty() {
        if let Some(bad) = skipped_placeholder {
            anyhow::bail!("gateway returned placeholder server address '{bad}'");
        }
        return Ok(nodes);
    }

    let total = nodes.len();
    let loc_cc = loc.country_code.trim().to_ascii_uppercase();
    for (nidx, node) in nodes.iter_mut().enumerate() {
        substitute_client_placeholders_json(
            &mut node.outbound_json,
            wg_privkey,
            wg_pubkey,
            xray_uuid,
        );
        let desired_tag =
            format_location_node_tag(loc, proto_raw, include_proto_badge, nidx, total);
        node.tag = desired_tag.clone();
        if let Some(obj) = node.outbound_json.as_object_mut() {
            obj.set_val("tag", json!(desired_tag));
        }
        node.country = if !loc_cc.is_empty() {
            loc_cc.clone()
        } else {
            detect_country_code(&node.tag)
        };
        node.raw_uri = synthesize_share_uri_from_outbound_json(&node.tag, &node.outbound_json)
            .unwrap_or_default();
    }
    Ok(nodes)
}

// --- Gateway API Workflow ---

#[derive(Debug, Clone, Serialize)]
pub struct AmneziaPremiumSyncReport {
    pub source_id: String,
    pub node_count: usize,
    pub locations: Vec<AmneziaPremiumLocation>,
    pub protocols: Vec<String>,
    pub meta: AmneziaPremiumMeta,
    pub warnings: Vec<String>,
}

fn insert_non_empty_str(map: &mut Map<String, Value>, key: &str, value: &str) {
    let trimmed = value.trim();
    if !trimmed.is_empty() {
        map.insert(key.to_string(), json!(trimmed));
    }
}

fn subscription_status_for_renewal(
    key_info: &AmneziaPremiumKeyInfo,
    now_unix: i64,
) -> &'static str {
    if key_info.is_expired || (key_info.expire_unix > 0 && key_info.expire_unix <= now_unix) {
        return "expired";
    }
    if key_info.expire_unix > now_unix
        && key_info.expire_unix.saturating_sub(now_unix) <= 30 * 86_400
    {
        return "expire_soon";
    }
    "active"
}

fn build_gateway_base_payload(
    key_info: &AmneziaPremiumKeyInfo,
    device_uuid: &str,
) -> Map<String, Value> {
    let mut map = Map::new();
    map.set_val("os_version", json!(AMNEZIA_OS_VERSION));
    map.set_val("app_version", json!(AMNEZIA_APP_VERSION));
    map.set_val("cli_name", json!(AMNEZIA_CLI_NAME));
    map.set_val("distribution", json!(AMNEZIA_DISTRIBUTION));
    map.set_val("app_language", json!(AMNEZIA_APP_LANGUAGE));
    insert_non_empty_str(&mut map, "installation_uuid", device_uuid);
    insert_non_empty_str(&mut map, "user_country_code", &key_info.user_country_code);
    insert_non_empty_str(&mut map, "service_type", &key_info.service_type);
    if !key_info.api_key.trim().is_empty() {
        map.set_val("auth_data", json!({ "api_key": key_info.api_key }));
    }
    map
}

fn deterministic_preview_device_uuid(api_key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"tachyon-amnezia-preview:");
    hasher.update(api_key.trim().as_bytes());
    let digest = hasher.finalize();
    let mut b = [0u8; 16];
    b.copy_from_slice(&digest[..16]);
    // Set RFC 4122 version (5) and variant bits for a stable UUID representation.
    b[6] = (b[6] & 0x0f) | 0x50;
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

pub fn normalize_selected_countries(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for item in raw {
        for part in item.split([',', ' ', '\n', '\r', ';']) {
            let cc = part.trim().to_ascii_uppercase();
            if !cc.is_empty() && !out.iter().any(|x| x == &cc) {
                out.push(cc);
            }
        }
    }
    out
}

fn select_target_locations<'a>(
    selected_countries: &[String],
    available: &'a [AmneziaPremiumLocation],
    warnings: &mut Vec<String>,
) -> Vec<&'a AmneziaPremiumLocation> {
    if available.is_empty() {
        return Vec::new();
    }
    let normalized = normalize_selected_countries(selected_countries);
    if normalized.is_empty() {
        return vec![&available[0]];
    }
    let mut picked: Vec<&'a AmneziaPremiumLocation> = Vec::new();
    for want in &normalized {
        if let Some(loc) = available.iter().find(|l| {
            l.country_code.trim().eq_ignore_ascii_case(want)
                || l.country_name.trim().eq_ignore_ascii_case(want)
        }) && !picked.iter().any(|p| {
            p.server_country_code_or_name()
                .eq_ignore_ascii_case(loc.server_country_code_or_name())
        }) {
            picked.push(loc);
        }
    }
    if picked.is_empty() {
        warnings.push(format!(
            "Selected country ({}) was not returned by gateway; falling back to {}",
            normalized.join(", "),
            available[0].server_country_code_or_name()
        ));
        return vec![&available[0]];
    }
    if picked.len() > MAX_AMNEZIA_SYNC_COUNTRIES {
        warnings.push(format!(
            "Limiting Amnezia Premium sync to first {} selected countries to avoid gateway rate limits",
            MAX_AMNEZIA_SYNC_COUNTRIES
        ));
        picked.truncate(MAX_AMNEZIA_SYNC_COUNTRIES);
    } else if normalized.len() > MAX_AMNEZIA_SYNC_COUNTRIES {
        warnings.push(format!(
            "Limiting Amnezia Premium sync to first {} selected countries to avoid gateway rate limits",
            MAX_AMNEZIA_SYNC_COUNTRIES
        ));
    }
    picked
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum GatewayLogicalError {
    RateLimited {
        status: u16,
        wait_secs: u64,
        message: String,
    },
    CaptchaRequired {
        status: u16,
        wait_secs: u64,
        message: String,
    },
    ConfigLimit {
        status: u16,
        message: String,
    },
    Terminal {
        status: u16,
        message: String,
    },
}

impl GatewayLogicalError {
    fn message(&self) -> &str {
        match self {
            Self::RateLimited { message, .. }
            | Self::CaptchaRequired { message, .. }
            | Self::ConfigLimit { message, .. }
            | Self::Terminal { message, .. } => message,
        }
    }

    fn cooldown_secs(&self) -> Option<u64> {
        match self {
            Self::RateLimited { wait_secs, .. } | Self::CaptchaRequired { wait_secs, .. } => {
                Some(*wait_secs)
            }
            Self::ConfigLimit { .. } | Self::Terminal { .. } => None,
        }
    }
}

fn parse_inner_http_status(body: &Value) -> Option<u16> {
    let raw = body.get("http_status")?;
    match raw {
        Value::Number(n) => n.as_u64().and_then(|v| u16::try_from(v).ok()),
        Value::String(s) => s.trim().parse::<u16>().ok(),
        _ => None,
    }
}

fn has_non_empty_field(body: &Value, key: &str) -> bool {
    match body.get(key) {
        Some(Value::String(s)) => !s.trim().is_empty(),
        Some(Value::Null) | None => false,
        Some(_) => true,
    }
}

fn inspect_gateway_logical_error(
    outer_status: u16,
    body: &Value,
    retry_after_secs: Option<u64>,
    loopback_gw: bool,
) -> Option<GatewayLogicalError> {
    let inner_status = parse_inner_http_status(body);
    let eff_status = inner_status.filter(|&s| s >= 400).unwrap_or(outer_status);
    let raw_msg = extract_gateway_error_message(eff_status, body);
    let lc = raw_msg.to_ascii_lowercase();
    let has_captcha_fields =
        has_non_empty_field(body, "captcha_id") || has_non_empty_field(body, "captcha_image");
    let mentions_captcha = lc.contains("captcha");
    let mentions_rate_limit = lc.contains("rate_limit_exceeded")
        || lc.contains("rate limit")
        || lc.contains("too many requests");
    let default_wait = if loopback_gw {
        AMNEZIA_LOOPBACK_COOLDOWN_SECS
    } else {
        AMNEZIA_RATE_LIMIT_COOLDOWN_SECS
    };

    if eff_status == 402 || has_captcha_fields || mentions_captcha {
        return Some(GatewayLogicalError::CaptchaRequired {
            status: if eff_status >= 400 { eff_status } else { 402 },
            wait_secs: retry_after_secs.unwrap_or(default_wait).max(default_wait),
            message: format!(
                "Amnezia gateway requires captcha verification (HTTP {}); sync stopped to protect subscription",
                if eff_status >= 400 { eff_status } else { 402 }
            ),
        });
    }
    if eff_status == 429 || mentions_rate_limit {
        let wait_secs = retry_after_secs.unwrap_or(default_wait);
        return Some(GatewayLogicalError::RateLimited {
            status: if eff_status >= 400 { eff_status } else { 429 },
            wait_secs,
            message: raw_msg,
        });
    }
    if eff_status == 409 {
        return Some(GatewayLogicalError::ConfigLimit {
            status: 409,
            message: format!("Amnezia gateway config/device limit reached (HTTP 409): {raw_msg}"),
        });
    }
    if matches!(eff_status, 401..=403 | 422 | 428)
        || is_terminal_gateway_error(eff_status, &raw_msg)
    {
        return Some(GatewayLogicalError::Terminal {
            status: eff_status,
            message: raw_msg,
        });
    }
    if eff_status >= 400 {
        return Some(GatewayLogicalError::Terminal {
            status: eff_status,
            message: raw_msg,
        });
    }
    None
}

fn extract_gateway_error_message(status: u16, val: &Value) -> String {
    let raw = val
        .get("message")
        .or_else(|| val.get("error"))
        .or_else(|| val.get("detail"))
        .or_else(|| val.get("error_description"))
        .and_then(|v| match v {
            Value::String(s) => Some(s.trim().to_string()),
            Value::Object(m) => lookup_str_in_obj(m, &["message", "detail", "code"]),
            _ => None,
        })
        .unwrap_or_default();
    let redacted = redact_string(&raw);
    if redacted.is_empty() {
        format!("HTTP {status} from Amnezia Premium gateway")
    } else {
        format!("HTTP {status}: {redacted}")
    }
}

fn is_terminal_gateway_error(status: u16, msg: &str) -> bool {
    if matches!(status, 401..=403) {
        return true;
    }
    let lc = msg.to_ascii_lowercase();
    lc.contains("expired")
        || lc.contains("device limit")
        || lc.contains("max device")
        || lc.contains("unauthorized")
        || lc.contains("invalid api key")
        || lc.contains("subscription")
}

fn is_loopback_endpoint(endpoint: &str) -> bool {
    let rest = endpoint
        .trim()
        .strip_prefix("http://")
        .or_else(|| endpoint.trim().strip_prefix("https://"))
        .unwrap_or(endpoint.trim());
    let authority = rest.split('/').next().unwrap_or(rest);
    let host = if let Some(inner) = authority.strip_prefix('[') {
        inner.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or(authority)
    };
    is_placeholder_server_addr(host)
}

pub fn decode_s3_proxy_list(raw_text: &str, gateway_pub_pem: &str) -> anyhow::Result<Vec<String>> {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        anyhow::bail!("empty S3 proxy list");
    }
    let cipher = B64_STD
        .decode(trimmed)
        .map_err(|e| anyhow::anyhow!("invalid base64 in S3 proxy list: {e}"))?;
    let mut hasher = Sha512::new();
    hasher.update(gateway_pub_pem.as_bytes());
    let digest = hasher.finalize();
    let key: [u8; 32] = digest[..32].try_into()?;
    let iv: [u8; 16] = digest[32..48].try_into()?;
    let plain = aes256_cbc_decrypt(&key, &iv, &cipher)?;
    let arr: Vec<String> = serde_json::from_slice(&plain)
        .map_err(|e| anyhow::anyhow!("invalid JSON in S3 proxy list: {e}"))?;
    let mut out = Vec::new();
    for item in arr {
        if let Ok(valid) = validate_gateway_endpoint_url(&item)
            && !out.iter().any(|existing| existing == &valid)
        {
            out.push(valid);
        }
    }
    if out.is_empty() {
        anyhow::bail!("S3 proxy list contained no valid endpoints");
    }
    Ok(out)
}

fn shuffle_in_place<T>(items: &mut [T]) {
    if items.len() < 2 {
        return;
    }
    let mut rng = rand::thread_rng();
    for i in (1..items.len()).rev() {
        let j = (rng.next_u64() as usize) % (i + 1);
        items.swap(i, j);
    }
}

fn s3_storage_base(url: &str) -> &str {
    let trimmed = url.trim().trim_end_matches('/');
    trimmed
        .strip_suffix("/endpoints.json")
        .unwrap_or(trimmed)
        .trim_end_matches('/')
}

pub(crate) fn build_s3_storage_urls(
    bases: &[&str],
    service_type: &str,
    user_country_code: &str,
) -> Vec<String> {
    let mut out = Vec::with_capacity(bases.len() * 2);
    let st = service_type.trim();
    if !st.is_empty() {
        let token = format!("endpoints-{st}-{}", user_country_code.trim());
        let encoded = B64_URL_NO_PAD.encode(token.as_bytes());
        for base in bases {
            let clean = s3_storage_base(base);
            if !clean.is_empty() {
                out.push(format!("{clean}/{encoded}.json"));
            }
        }
    }
    for base in bases {
        let clean = s3_storage_base(base);
        if !clean.is_empty() {
            out.push(format!("{clean}/endpoints.json"));
        }
    }
    out
}

pub(crate) fn should_bypass_gateway_response(outer_status: u16, body: &Value) -> bool {
    const NO_BYPASS_404_PATTERNS: &[&str] = &[
        "No active configuration found for",
        "No non-revoked public key found for",
        "Account not found.",
        "QR session not found",
        "Session not found",
    ];
    const UPDATE_REQUIRED_PATTERN: &str = "client version update is required";
    const UNPROCESSABLE_SUB_MESSAGE: &str =
        "Failed to retrieve subscription information. Is it activated?";

    let serialized = serde_json::to_string(body).unwrap_or_default();
    if serialized.contains("html") {
        return true;
    }
    let api_status = parse_inner_http_status(body).unwrap_or(outer_status);
    let message = body
        .get("message")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    match api_status {
        408 | 409 | 402 => false,
        404 => !NO_BYPASS_404_PATTERNS
            .iter()
            .any(|p| serialized.contains(p)),
        501 => !serialized.contains(UPDATE_REQUIRED_PATTERN),
        422 => message != UNPROCESSABLE_SUB_MESSAGE,
        _ => false,
    }
}

fn gateway_get_headers() -> Vec<(String, String)> {
    vec![
        ("Content-Type".to_string(), "application/json".to_string()),
        ("Accept".to_string(), String::new()),
    ]
}

async fn resolve_s3_proxy_relays(
    core: &CoreManager,
    gateway_pub_pem: &str,
    service_type: &str,
    user_country_code: &str,
    proxy_url: Option<&str>,
    strict_proxy: bool,
) -> Vec<String> {
    let mut bases: Vec<&str> = DEFAULT_AMNEZIA_S3_ENDPOINTS.to_vec();
    shuffle_in_place(&mut bases);
    let urls = build_s3_storage_urls(&bases, service_type, user_country_code);
    let get_headers = gateway_get_headers();
    for url in urls {
        let Ok(raw) = core
            .curl_fetch_with_headers_policy(
                &url,
                false,
                4,
                proxy_url,
                Some(DEFAULT_AMNEZIA_GATEWAY_USER_AGENT),
                &get_headers,
                strict_proxy,
            )
            .await
        else {
            continue;
        };
        let text = String::from_utf8_lossy(&raw);
        if let Ok(mut relays) = decode_s3_proxy_list(&text, gateway_pub_pem) {
            shuffle_in_place(&mut relays);
            return relays;
        }
    }
    Vec::new()
}

async fn pick_healthy_gateway_relay(
    core: &CoreManager,
    relays: &[String],
    proxy_url: Option<&str>,
    strict_proxy: bool,
) -> Option<String> {
    let get_headers = gateway_get_headers();
    for relay in relays.iter().take(6) {
        let health_url = format!(
            "{}/{AMNEZIA_PROXY_HEALTH_PATH}",
            relay.trim_end_matches('/')
        );
        if let Ok(res) = core
            .curl_fetch_detailed_with_policy(
                &health_url,
                false,
                4,
                proxy_url,
                None,
                Some(DEFAULT_AMNEZIA_GATEWAY_USER_AGENT),
                &get_headers,
                false,
                strict_proxy,
            )
            .await
            && res.status_code > 0
            && res.status_code < 400
        {
            return Some(relay.clone());
        }
    }
    None
}

struct GatewayPostResp {
    status: u16,
    body: Value,
    retry_after_secs: Option<u64>,
}

#[allow(clippy::too_many_arguments)]
async fn gateway_post_json(
    core: &CoreManager,
    url: &str,
    payload: &Value,
    gateway_pub_pem: &str,
    timeout_secs: u64,
    proxy_url: Option<&str>,
    fallback_proxy_url: Option<&str>,
    insecure: bool,
    strict_proxy: bool,
) -> anyhow::Result<GatewayPostResp> {
    let session = build_gateway_envelope(payload, gateway_pub_pem)?;
    let body_bytes = serde_json::to_vec(&session.body_json)?;
    let headers = vec![
        ("Content-Type".to_string(), "application/json".to_string()),
        (
            "X-Client-Request-ID".to_string(),
            session.request_id.clone(),
        ),
        ("Expect".to_string(), String::new()),
        ("Accept".to_string(), String::new()),
    ];
    let res = core
        .curl_post_json_detailed_with_policy(
            url,
            &body_bytes,
            timeout_secs,
            proxy_url,
            fallback_proxy_url,
            Some(DEFAULT_AMNEZIA_GATEWAY_USER_AGENT),
            &headers,
            insecure,
            strict_proxy,
        )
        .await
        .map_err(|e| anyhow::anyhow!("{}", redact_string(&e.message)))?;

    let decoded = unwrap_gateway_response(&res.body, &session)?;
    Ok(GatewayPostResp {
        status: res.status_code,
        body: decoded,
        retry_after_secs: res.retry_after_secs,
    })
}

#[allow(clippy::too_many_arguments)]
async fn gateway_post_action_with_failover(
    core: &CoreManager,
    base_endpoint: &str,
    action: &str,
    payload: &Value,
    gateway_pub_pem: &str,
    proxy_url: Option<&str>,
    fallback_proxy_url: Option<&str>,
    insecure: bool,
    strict_proxy: bool,
) -> anyhow::Result<GatewayPostResp> {
    let is_default_gw = base_endpoint
        .to_ascii_lowercase()
        .contains("gw.amnezia.org");
    if !is_default_gw {
        let url = build_gateway_action_url(base_endpoint, action)?;
        return gateway_post_json(
            core,
            &url,
            payload,
            gateway_pub_pem,
            20,
            proxy_url,
            fallback_proxy_url,
            insecure,
            strict_proxy,
        )
        .await;
    }

    let cached_relay = working_gateway_relay_lock().lock().await.clone();
    if let Some(ref relay) = cached_relay
        && let Ok(url) = build_gateway_action_url(relay, action)
    {
        if let Ok(res) = gateway_post_json(
            core,
            &url,
            payload,
            gateway_pub_pem,
            15,
            proxy_url,
            fallback_proxy_url,
            insecure,
            strict_proxy,
        )
        .await
            && !should_bypass_gateway_response(res.status, &res.body)
        {
            return Ok(res);
        }
        let mut guard = working_gateway_relay_lock().lock().await;
        if guard.as_deref() == Some(relay.as_str()) {
            *guard = None;
        }
    }

    let direct_url = build_gateway_action_url(base_endpoint, action)?;
    let mut last_resp: Option<GatewayPostResp> = None;
    let mut last_err: Option<anyhow::Error> = None;
    match gateway_post_json(
        core,
        &direct_url,
        payload,
        gateway_pub_pem,
        6,
        proxy_url,
        fallback_proxy_url,
        insecure,
        strict_proxy,
    )
    .await
    {
        Ok(res) if !should_bypass_gateway_response(res.status, &res.body) => return Ok(res),
        Ok(res) => last_resp = Some(res),
        Err(e) => last_err = Some(e),
    }

    let service_type = payload
        .get("service_type")
        .and_then(Value::as_str)
        .unwrap_or("");
    let user_country_code = payload
        .get("user_country_code")
        .and_then(Value::as_str)
        .unwrap_or("");
    let relays: Vec<String> = resolve_s3_proxy_relays(
        core,
        gateway_pub_pem,
        service_type,
        user_country_code,
        proxy_url,
        strict_proxy,
    )
    .await
    .into_iter()
    .filter(|r| cached_relay.as_deref() != Some(r.as_str()))
    .collect();

    let picked = pick_healthy_gateway_relay(core, &relays, proxy_url, strict_proxy).await;
    let mut ordered_relays = Vec::with_capacity(relays.len());
    if let Some(ref healthy) = picked {
        ordered_relays.push(healthy.clone());
    }
    for relay in relays {
        if picked.as_deref() != Some(relay.as_str()) {
            ordered_relays.push(relay);
        }
    }

    for relay in ordered_relays.into_iter().take(6) {
        let Ok(url) = build_gateway_action_url(&relay, action) else {
            continue;
        };
        match gateway_post_json(
            core,
            &url,
            payload,
            gateway_pub_pem,
            10,
            proxy_url,
            fallback_proxy_url,
            insecure,
            strict_proxy,
        )
        .await
        {
            Ok(res) if !should_bypass_gateway_response(res.status, &res.body) => {
                *working_gateway_relay_lock().lock().await = Some(relay);
                return Ok(res);
            }
            Ok(res) => last_resp = Some(res),
            Err(e) => last_err = Some(e),
        }
    }
    if let Some(res) = last_resp {
        return Ok(res);
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("Amnezia Premium gateway request failed")))
}

async fn fetch_account_info(
    core: &CoreManager,
    key_info: &AmneziaPremiumKeyInfo,
    device_uuid: &str,
    proxy_url: Option<&str>,
    fallback_proxy_url: Option<&str>,
    insecure: bool,
    strict_proxy: bool,
) -> anyhow::Result<Option<Value>> {
    let loopback_gw = is_loopback_endpoint(&key_info.api_endpoint);
    let now_unix = unix_now_secs();
    let mut last_err: Option<anyhow::Error> = None;
    for action in ["v1/account_info", "v1/get_info"] {
        let mut payload_map = build_gateway_base_payload(key_info, device_uuid);
        payload_map.set_val("cli_version", json!(AMNEZIA_APP_VERSION));
        if action == "v1/account_info" {
            payload_map.set_val(
                "subscription_status",
                json!(subscription_status_for_renewal(key_info, now_unix)),
            );
        }
        let payload = Value::Object(payload_map);
        match gateway_post_action_with_failover(
            core,
            &key_info.api_endpoint,
            action,
            &payload,
            &key_info.gateway_public_key,
            proxy_url,
            fallback_proxy_url,
            insecure,
            strict_proxy,
        )
        .await
        {
            Ok(GatewayPostResp {
                status,
                body: val,
                retry_after_secs,
            }) => {
                if let Some(logical_err) =
                    inspect_gateway_logical_error(status, &val, retry_after_secs, loopback_gw)
                {
                    let eff_status = match &logical_err {
                        GatewayLogicalError::RateLimited { status, .. }
                        | GatewayLogicalError::CaptchaRequired { status, .. }
                        | GatewayLogicalError::ConfigLimit { status, .. }
                        | GatewayLogicalError::Terminal { status, .. } => *status,
                    };
                    if matches!(eff_status, 404 | 405 | 501)
                        && matches!(logical_err, GatewayLogicalError::Terminal { .. })
                    {
                        last_err = Some(anyhow::anyhow!("{}", logical_err.message()));
                        continue;
                    }
                    if let Some(wait) = logical_err.cooldown_secs() {
                        anyhow::bail!("{} (retry_after_secs={wait})", logical_err.message());
                    }
                    anyhow::bail!("{}", logical_err.message());
                }
                if (200..300).contains(&status) {
                    return Ok(Some(val));
                }
                anyhow::bail!("{}", extract_gateway_error_message(status, &val));
            }
            Err(e) => {
                last_err = Some(e);
                break;
            }
        }
    }
    if !key_info.available_countries.is_empty() {
        return Ok(None);
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("account_info request failed")))
}

fn merge_account_info_into_meta(
    key_info: &AmneziaPremiumKeyInfo,
    acct_opt: Option<&Value>,
    now_unix: i64,
) -> (AmneziaPremiumMeta, bool) {
    let mut meta = AmneziaPremiumMeta {
        description: key_info.description.clone(),
        api_endpoint: key_info.api_endpoint.clone(),
        service_type: key_info.service_type.clone(),
        subscription_status: key_info.subscription_status.clone(),
        end_date: key_info.end_date.clone(),
        expire_unix: key_info.expire_unix,
        active_device_count: None,
        max_device_count: None,
        locations: key_info.available_countries.clone(),
        active_countries: Vec::new(),
        last_error: String::new(),
        last_sync_unix: now_unix,
        rate_limited_until_unix: 0,
    };
    let mut is_expired = key_info.is_expired;

    if let Some(acct_obj) = acct_opt.and_then(Value::as_object) {
        if let Some(st) = lookup_str_in_obj(acct_obj, &["service_type", "serviceType"]) {
            meta.service_type = st;
        }
        let discovered = parse_countries_array(
            acct_obj
                .get("available_countries")
                .or_else(|| acct_obj.get("availableCountries"))
                .or_else(|| acct_obj.get("countries")),
        );
        if !discovered.is_empty() {
            meta.locations = discovered;
        }
        let (status, end_date, expire_unix, acct_expired, active_dev, max_dev) =
            extract_subscription_fields(acct_obj, now_unix);
        if !status.is_empty() {
            meta.subscription_status = status;
        }
        if !end_date.is_empty() {
            meta.end_date = end_date;
        }
        if expire_unix > 0 {
            meta.expire_unix = expire_unix;
        }
        if active_dev.is_some() {
            meta.active_device_count = active_dev;
        }
        if max_dev.is_some() {
            meta.max_device_count = max_dev;
        }
        is_expired = acct_expired
            || (meta.expire_unix > 0 && meta.expire_unix <= now_unix)
            || matches!(
                meta.subscription_status
                    .trim()
                    .to_ascii_lowercase()
                    .as_str(),
                "expired" | "inactive" | "cancelled" | "canceled" | "suspended"
            );
    }

    (meta, is_expired)
}

#[cfg(test)]
pub async fn fetch_live_account_preview(
    core: &CoreManager,
    raw_key: &str,
    endpoint_override: &str,
    public_key_override: &str,
    proxy_url: Option<&str>,
    fallback_proxy_url: Option<&str>,
    insecure: bool,
) -> anyhow::Result<Value> {
    fetch_live_account_preview_with_device(
        core,
        raw_key,
        endpoint_override,
        public_key_override,
        None,
        proxy_url,
        fallback_proxy_url,
        insecure,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn fetch_live_account_preview_with_device(
    core: &CoreManager,
    raw_key: &str,
    endpoint_override: &str,
    public_key_override: &str,
    existing_device_uuid: Option<&str>,
    proxy_url: Option<&str>,
    fallback_proxy_url: Option<&str>,
    insecure: bool,
) -> anyhow::Result<Value> {
    let info = parse_amnezia_premium_key(raw_key, endpoint_override, public_key_override)?;
    let stable_uuid = existing_device_uuid
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| deterministic_preview_device_uuid(&info.api_key));
    let acct = fetch_account_info(
        core,
        &info,
        &stable_uuid,
        proxy_url,
        fallback_proxy_url,
        insecure,
        false,
    )
    .await?;
    let (meta, is_expired) = merge_account_info_into_meta(&info, acct.as_ref(), unix_now_secs());
    Ok(json!({
        "ok": true,
        "info": info,
        "meta": meta,
        "is_expired": is_expired,
    }))
}

pub async fn sync_amnezia_premium_source(
    core: &CoreManager,
    src: &mut OutboundSource,
    proxy_url: Option<&str>,
    fallback_proxy_url: Option<&str>,
) -> anyhow::Result<AmneziaPremiumSyncReport> {
    let key_info = parse_amnezia_premium_key(
        &src.amnezia_premium_key,
        &src.amnezia_premium_endpoint,
        &src.amnezia_premium_public_key,
    )?;
    ensure_amnezia_credentials(src);
    let wg_privkey = src.amnezia_wg_privkey.clone();
    let wg_pubkey = derive_wg_public_key_b64(&wg_privkey)?;
    let xray_uuid = src.amnezia_xray_uuid.clone();
    let device_uuid = src.amnezia_device_uuid.clone();
    let insecure = src.subscription_insecure;
    let strict_proxy = src.download_via_proxy_enabled && src.download_via_proxy_strict;
    let now_unix = unix_now_secs();
    if let Some(prev_meta) = src.amnezia_premium_meta.as_deref()
        && prev_meta.rate_limited_until_unix > now_unix
    {
        let remaining = prev_meta.rate_limited_until_unix - now_unix;
        let msg = format!(
            "gateway rate limit (HTTP 429): waiting {remaining}s until next retry (until unix {})",
            prev_meta.rate_limited_until_unix
        );
        src.sub_last_error = msg.clone();
        anyhow::bail!("{msg}");
    }
    const AMNEZIA_SYNC_MIN_COOLDOWN_SECS: i64 = 60;
    if !src.cached_nodes.is_empty()
        && let Some(prev_meta) = src.amnezia_premium_meta.as_deref()
        && prev_meta.last_sync_unix > 0
        && now_unix.saturating_sub(prev_meta.last_sync_unix) < AMNEZIA_SYNC_MIN_COOLDOWN_SECS
        && normalize_selected_countries(&src.amnezia_premium_countries)
            == normalize_selected_countries(&prev_meta.active_countries)
    {
        let protocols: Vec<String> = src
            .cached_nodes
            .iter()
            .map(|n| n.protocol.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        src.sub_last_error.clear();
        return Ok(AmneziaPremiumSyncReport {
            source_id: src.id.clone(),
            node_count: src.cached_nodes.len(),
            locations: prev_meta.locations.clone(),
            protocols,
            meta: prev_meta.clone(),
            warnings: Vec::new(),
        });
    }

    let acct_val = match fetch_account_info(
        core,
        &key_info,
        &device_uuid,
        proxy_url,
        fallback_proxy_url,
        insecure,
        strict_proxy,
    )
    .await
    {
        Ok(v) => v,
        Err(err) => {
            let msg = format!("{err:#}");
            let mut meta = src
                .amnezia_premium_meta
                .as_deref()
                .cloned()
                .unwrap_or_default();
            meta.api_endpoint = key_info.api_endpoint.clone();
            meta.service_type = key_info.service_type.clone();
            meta.last_error = msg.clone();
            meta.last_sync_unix = now_unix;
            if let Some(wait_pos) = msg.find("(retry_after_secs=") {
                let after = &msg[wait_pos + "(retry_after_secs=".len()..];
                if let Some(wait_str) = after.split(')').next()
                    && let Ok(wait_secs) = wait_str.parse::<i64>()
                {
                    meta.rate_limited_until_unix = now_unix.saturating_add(wait_secs.max(1));
                }
            }
            src.amnezia_premium_meta = Some(Box::new(meta));
            src.sub_last_error = msg.clone();
            return Err(anyhow::anyhow!("{msg}"));
        }
    };

    let (mut meta, is_expired) =
        merge_account_info_into_meta(&key_info, acct_val.as_ref(), now_unix);
    if meta.expire_unix > 0 {
        src.sub_expire_unix = meta.expire_unix;
    }
    if src.sub_title.trim().is_empty() && !meta.description.trim().is_empty() {
        src.sub_title = meta.description.clone();
    }
    if is_expired {
        let msg = if meta.end_date.is_empty() {
            "Amnezia Premium subscription has expired".to_string()
        } else {
            format!("Amnezia Premium subscription expired at {}", meta.end_date)
        };
        meta.last_error = msg.clone();
        src.amnezia_premium_meta = Some(Box::new(meta));
        src.sub_last_error = msg.clone();
        anyhow::bail!("{msg}");
    }
    if meta.locations.is_empty() {
        let msg = "Amnezia Premium gateway returned no available countries".to_string();
        meta.last_error = msg.clone();
        src.amnezia_premium_meta = Some(Box::new(meta));
        src.sub_last_error = msg.clone();
        anyhow::bail!("{msg}");
    }

    let mut nodes: Vec<ParsedProxyNode> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut used_protocols: Vec<String> = Vec::new();
    let mut active_countries: Vec<String> = Vec::new();
    let mut node_seq = 0usize;

    let target_locations = select_target_locations(
        &src.amnezia_premium_countries,
        &meta.locations,
        &mut warnings,
    );
    let mut effective_protocol_pref = src.amnezia_premium_protocol.clone();
    let multi_proto_requested = effective_protocol_pref.trim().eq_ignore_ascii_case("all");
    if multi_proto_requested && target_locations.len() > 1 {
        warnings.push(
            "Protocol 'all' with multiple countries is restricted to one protocol per country to avoid gateway rate limits"
                .to_string(),
        );
        effective_protocol_pref = "auto".to_string();
    }
    let loopback_gw = is_loopback_endpoint(&key_info.api_endpoint);
    let pacing_delay = if loopback_gw {
        std::time::Duration::ZERO
    } else {
        std::time::Duration::from_millis(AMNEZIA_MULTI_COUNTRY_PACING_MS)
    };
    let mut made_config_req = false;

    'sync_locs: for loc in target_locations {
        let protos = select_protocols_for_location(
            &effective_protocol_pref,
            &key_info.default_protocol,
            &loc.protocols,
        );
        if protos.is_empty() {
            continue;
        }
        let include_badge = multi_proto_requested && protos.len() > 1;
        for proto in protos {
            if made_config_req && !pacing_delay.is_zero() {
                tokio::time::sleep(pacing_delay).await;
            }
            made_config_req = true;

            let mut payload = build_gateway_base_payload(&key_info, &device_uuid);
            insert_non_empty_str(
                &mut payload,
                "server_country_code",
                loc.server_country_code_or_name(),
            );
            insert_non_empty_str(&mut payload, "service_protocol", &proto);
            let pub_key_field = match classify_gateway_protocol(&proto) {
                AmneziaProtoKind::Awg => wg_pubkey.as_str(),
                AmneziaProtoKind::Vless | AmneziaProtoKind::Other => xray_uuid.as_str(),
            };
            insert_non_empty_str(&mut payload, "public_key", pub_key_field);
            let payload_val = Value::Object(payload);

            let req_res = gateway_post_action_with_failover(
                core,
                &key_info.api_endpoint,
                "v1/config",
                &payload_val,
                &key_info.gateway_public_key,
                proxy_url,
                fallback_proxy_url,
                insecure,
                strict_proxy,
            )
            .await;

            match req_res {
                Ok(GatewayPostResp {
                    status,
                    body: resp_val,
                    retry_after_secs,
                }) => {
                    if let Some(logical_err) = inspect_gateway_logical_error(
                        status,
                        &resp_val,
                        retry_after_secs,
                        loopback_gw,
                    ) {
                        let err_msg = logical_err.message().to_string();
                        if let Some(wait_secs) = logical_err.cooldown_secs() {
                            let until = unix_now_secs().saturating_add(wait_secs as i64);
                            meta.rate_limited_until_unix = until;
                            meta.last_error = err_msg.clone();
                            warnings.push(format!(
                                "{} ({proto}): {err_msg}; paused source for {wait_secs}s until unix {until}",
                                loc.country_code
                            ));
                            src.amnezia_premium_meta = Some(Box::new(meta.clone()));
                            src.sub_last_error = err_msg.clone();
                            break 'sync_locs;
                        }
                        meta.last_error = err_msg.clone();
                        src.amnezia_premium_meta = Some(Box::new(meta));
                        src.sub_last_error = err_msg.clone();
                        anyhow::bail!("{err_msg}");
                    }
                    if !(200..300).contains(&status) {
                        let err_msg = extract_gateway_error_message(status, &resp_val);
                        warnings.push(format!("{} ({proto}): {err_msg}", loc.country_code));
                        continue;
                    }
                    let Some(raw_cfg) = resp_val
                        .get("config")
                        .or_else(|| resp_val.get("vpn_uri"))
                        .or_else(|| resp_val.get("data"))
                        .and_then(Value::as_str)
                    else {
                        warnings.push(format!(
                            "{} ({proto}): response missing config field",
                            loc.country_code
                        ));
                        continue;
                    };
                    match decode_gateway_config_to_nodes(
                        core,
                        raw_cfg,
                        loc,
                        &proto,
                        include_badge,
                        node_seq,
                        &wg_privkey,
                        &wg_pubkey,
                        &xray_uuid,
                    )
                    .await
                    {
                        Ok(decoded) if !decoded.is_empty() => {
                            node_seq += decoded.len();
                            nodes.extend(decoded);
                            let cc = loc.server_country_code_or_name().to_ascii_uppercase();
                            if !cc.is_empty()
                                && !active_countries.iter().any(|c| c.eq_ignore_ascii_case(&cc))
                            {
                                active_countries.push(cc);
                            }
                            if !used_protocols.iter().any(|p| p == &proto) {
                                used_protocols.push(proto);
                            }
                        }
                        Ok(_) => {
                            warnings.push(format!(
                                "{} ({proto}): decoded 0 usable nodes",
                                loc.country_code
                            ));
                        }
                        Err(e) => {
                            warnings.push(format!("{} ({proto}): {e:#}", loc.country_code));
                        }
                    }
                }
                Err(e) => {
                    warnings.push(format!("{} ({proto}): {e:#}", loc.country_code));
                }
            }
        }
    }

    if nodes.is_empty() {
        let msg = if warnings.is_empty() {
            format!(
                "No Amnezia Premium configs matched protocol '{}'",
                src.amnezia_premium_protocol
            )
        } else {
            warnings.join("; ")
        };
        meta.last_error = msg.clone();
        src.amnezia_premium_meta = Some(Box::new(meta));
        src.sub_last_error = msg.clone();
        anyhow::bail!("{msg}");
    }

    let mut taken_tags = HashSet::new();
    for node in &mut nodes {
        crate::config_gen::assign_unique_node_tag(node, &mut taken_tags);
    }

    meta.last_error.clear();
    meta.last_sync_unix = unix_now_secs().max(now_unix);
    meta.active_countries = active_countries;
    src.cached_nodes = nodes;
    src.last_updated_unix = meta.last_sync_unix;
    src.sub_last_error.clear();
    src.amnezia_premium_meta = Some(Box::new(meta.clone()));

    Ok(AmneziaPremiumSyncReport {
        source_id: src.id.clone(),
        node_count: src.cached_nodes.len(),
        locations: meta.locations.clone(),
        protocols: used_protocols,
        meta,
        warnings,
    })
}

fn collect_revoke_countries(src: &OutboundSource) -> Vec<String> {
    if let Some(meta) = src.amnezia_premium_meta.as_deref()
        && !meta.active_countries.is_empty()
    {
        return normalize_selected_countries(&meta.active_countries);
    }
    let mut from_nodes = Vec::new();
    for node in &src.cached_nodes {
        let cc = node.country.trim().to_ascii_uppercase();
        if !cc.is_empty() && !from_nodes.iter().any(|x| x == &cc) {
            from_nodes.push(cc);
        }
    }
    if !from_nodes.is_empty() {
        return from_nodes;
    }
    let selected = normalize_selected_countries(&src.amnezia_premium_countries);
    if !selected.is_empty() {
        return selected
            .into_iter()
            .take(MAX_AMNEZIA_SYNC_COUNTRIES)
            .collect();
    }
    if let Some(first_loc) = src
        .amnezia_premium_meta
        .as_deref()
        .and_then(|m| m.locations.first())
    {
        let cc = first_loc.server_country_code_or_name().to_ascii_uppercase();
        if !cc.is_empty() {
            return vec![cc];
        }
    }
    Vec::new()
}

pub async fn revoke_amnezia_premium_config(
    core: &CoreManager,
    src: &OutboundSource,
    proxy_url: Option<&str>,
    fallback_proxy_url: Option<&str>,
) -> anyhow::Result<Value> {
    if src.amnezia_device_uuid.trim().is_empty() {
        anyhow::bail!("Amnezia Premium source has no registered device UUID");
    }
    let key_info = parse_amnezia_premium_key(
        &src.amnezia_premium_key,
        &src.amnezia_premium_endpoint,
        &src.amnezia_premium_public_key,
    )?;
    let countries = collect_revoke_countries(src);
    if countries.is_empty() {
        anyhow::bail!("Amnezia Premium source has no known server_country_code to revoke");
    }
    let loopback_gw = is_loopback_endpoint(&key_info.api_endpoint);
    let pacing_delay = if loopback_gw {
        std::time::Duration::ZERO
    } else {
        std::time::Duration::from_millis(AMNEZIA_MULTI_COUNTRY_PACING_MS)
    };
    let mut last_val = Value::Null;
    for (idx, cc) in countries.iter().enumerate() {
        if idx > 0 && !pacing_delay.is_zero() {
            tokio::time::sleep(pacing_delay).await;
        }
        let mut payload = build_gateway_base_payload(&key_info, src.amnezia_device_uuid.trim());
        payload.set_val("server_country_code", json!(cc));
        let GatewayPostResp {
            status,
            body: val,
            retry_after_secs,
        } = gateway_post_action_with_failover(
            core,
            &key_info.api_endpoint,
            "v1/revoke_config",
            &Value::Object(payload),
            &key_info.gateway_public_key,
            proxy_url,
            fallback_proxy_url,
            src.subscription_insecure,
            src.download_via_proxy_enabled && src.download_via_proxy_strict,
        )
        .await?;
        if let Some(logical_err) =
            inspect_gateway_logical_error(status, &val, retry_after_secs, loopback_gw)
        {
            anyhow::bail!("{}", logical_err.message());
        }
        if !(200..300).contains(&status) {
            anyhow::bail!("{}", extract_gateway_error_message(status, &val));
        }
        last_val = val;
    }
    Ok(last_val)
}

trait LocationExt {
    fn server_country_code_or_name(&self) -> &str;
}

impl LocationExt for AmneziaPremiumLocation {
    fn server_country_code_or_name(&self) -> &str {
        if !self.country_code.trim().is_empty() {
            self.country_code.trim()
        } else {
            self.country_name.trim()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use crate::store::AppState;

    fn encode_der_len(len: usize) -> Vec<u8> {
        if len < 0x80 {
            vec![len as u8]
        } else if len <= 0xff {
            vec![0x81, len as u8]
        } else {
            vec![0x82, (len >> 8) as u8, (len & 0xff) as u8]
        }
    }

    fn encode_der_tlv(tag: u8, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(1 + 4 + body.len());
        out.push(tag);
        out.extend_from_slice(&encode_der_len(body.len()));
        out.extend_from_slice(body);
        out
    }

    fn encode_der_uint(val: &BigUint) -> Vec<u8> {
        let mut bytes = val.to_bytes_be();
        if bytes.is_empty() {
            bytes.push(0);
        } else if (bytes[0] & 0x80) != 0 {
            bytes.insert(0, 0);
        }
        encode_der_tlv(0x02, &bytes)
    }

    fn build_spki_pem(n: &BigUint, e: &BigUint) -> String {
        let mut pkcs1_body = encode_der_uint(n);
        pkcs1_body.extend_from_slice(&encode_der_uint(e));
        let pkcs1 = encode_der_tlv(0x30, &pkcs1_body);

        let mut bit_string = Vec::with_capacity(1 + pkcs1.len());
        bit_string.push(0x00);
        bit_string.extend_from_slice(&pkcs1);
        let bit_tlv = encode_der_tlv(0x03, &bit_string);

        let oid = encode_der_tlv(
            0x06,
            &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01],
        );
        let mut alg_body = oid;
        alg_body.extend_from_slice(&[0x05, 0x00]);
        let alg_id = encode_der_tlv(0x30, &alg_body);

        let mut spki_body = alg_id;
        spki_body.extend_from_slice(&bit_tlv);
        let spki = encode_der_tlv(0x30, &spki_body);

        let b64 = B64_STD.encode(&spki);
        format!("-----BEGIN PUBLIC KEY-----\n{b64}\n-----END PUBLIC KEY-----")
    }

    fn test_rsa_keypair() -> (BigUint, BigUint, BigUint, String) {
        // Two deterministic 512-bit primes -> 1024-bit RSA test key (k = 128 bytes).
        let p = BigUint::parse_bytes(
            b"d9c4b23c97b84ef095e7e1cb09a3c4223a29c3f41a2b340219c6b4f212767b57594e509d9566e22a2a8c28d402628b6b0f057f6110e586e18084d2a16755486b",
            16,
        )
        .unwrap();
        let q = BigUint::parse_bytes(
            b"c8b13e896f2d8a645a9e1f03b7c84d2f99a31c154b2c9a6e82b47c2e13c933a1d84e902185b4c2d0f7f291c3489021a5f422b187c4a12937c812945791b42387",
            16,
        )
        .unwrap();
        // Verify primes in case constants are adjusted: ensure coprime with e=65537.
        // Instead use two verified 512-bit Sophie-Germain/safe primes via deterministic hex.
        let _ = (p, q);
        let p = BigUint::parse_bytes(
            b"ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff43ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff2f",
            16,
        )
        .unwrap();
        // Wait: use two proven 384-bit primes (768-bit modulus = 96 bytes, >= 64 bytes) or standard 512-bit primes:
        let _ = p;
        // Verified 256-bit primes -> 512-bit RSA (k = 64 bytes) is fast and wait: key JSON is 136 bytes!
        // key JSON (136 bytes) needs k >= 147 bytes (i.e. >= 1176-bit modulus, e.g. 2048-bit).
        // Let's use 1024-bit proven primes p, q -> 2048-bit RSA modulus (k = 256 bytes).
        let p = BigUint::parse_bytes(
            b"00ee4f3858a1b5b4f6e24e3570c1b4c2d5e8d9a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6f1b",
            16,
        )
        .unwrap();
        let q = BigUint::parse_bytes(
            b"00d43c2198a7b6c5d4e3f20192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5df",
            16,
        )
        .unwrap();
        // Wait: for modular inverse test (m^e)^d mod n == m, p and q MUST actually be prime!
        // Let's pick two known prime numbers >= 2^600:
        // 2^607 - 1 is Mersenne prime M607! And 2^521 - 1 is Mersenne prime M521!
        // Product M607 * M521 is 1128 bits = 141 bytes? Wait: 136 + 11 = 147 bytes -> need >= 1176 bits.
        // M607 * M607? No, p != q! M1279 is prime (2^1279 - 1), and M521 (2^521 - 1) is prime!
        // M1279 * M521 is 1800 bits = 225 bytes (>= 147 bytes)!
        let _ = (p, q);
        let p = (BigUint::from(1u8) << 1279) - BigUint::from(1u8); // M1279 (proven prime)
        let q = (BigUint::from(1u8) << 521) - BigUint::from(1u8); // M521 (proven prime)
        let n = &p * &q;
        let phi = (&p - BigUint::from(1u8)) * (&q - BigUint::from(1u8));
        let e = BigUint::from(65537u32);
        let d = e.modinv(&phi).expect("e invertible mod phi");
        let pem = build_spki_pem(&n, &e);
        (n, e, d, pem)
    }

    fn rsa_decrypt_pkcs1_v15_test(cipher: &[u8], d: &BigUint, n: &BigUint, k: usize) -> Vec<u8> {
        let c = BigUint::from_bytes_be(cipher);
        let m = c.modpow(d, n);
        let raw = m.to_bytes_be();
        let mut em = vec![0u8; k];
        em[k - raw.len()..].copy_from_slice(&raw);
        assert_eq!(em[0], 0x00);
        assert_eq!(em[1], 0x02);
        let sep = em[2..].iter().position(|&b| b == 0x00).expect("0x00 sep");
        assert!(sep >= 8);
        assert!(em[2..2 + sep].iter().all(|&b| b != 0));
        em[2 + sep + 1..].to_vec()
    }

    #[test]
    fn test_nist_fips197_aes256_kat_and_sp800_38a_cbc() {
        // NIST FIPS-197 Appendix C.3 (AES-256)
        let key: [u8; 32] = [
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
            0x0e, 0x0f, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b,
            0x1c, 0x1d, 0x1e, 0x1f,
        ];
        let pt: [u8; 16] = [
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff,
        ];
        let expected_ct: [u8; 16] = [
            0x8e, 0xa2, 0xb7, 0xca, 0x51, 0x67, 0x45, 0xbf, 0xea, 0xfc, 0x49, 0x90, 0x4b, 0x49,
            0x60, 0x89,
        ];
        let rks = expand_aes256_key(&key);
        let ct = aes256_encrypt_block(&rks, &pt);
        assert_eq!(ct, expected_ct, "NIST FIPS-197 AES-256 encrypt vector");
        let dec = aes256_decrypt_block(&rks, &ct);
        assert_eq!(dec, pt, "NIST FIPS-197 AES-256 decrypt vector");

        // NIST SP 800-38A F.2.5 CBC-AES256.Encrypt (first 2 blocks, unpadded prefix)
        let cbc_key: [u8; 32] = [
            0x60, 0x3d, 0xeb, 0x10, 0x15, 0xca, 0x71, 0xbe, 0x2b, 0x73, 0xae, 0xf0, 0x85, 0x7d,
            0x77, 0x81, 0x1f, 0x35, 0x2c, 0x07, 0x3b, 0x61, 0x08, 0xd7, 0x2d, 0x98, 0x10, 0xa3,
            0x09, 0x14, 0xdf, 0xf4,
        ];
        let iv: [u8; 16] = [
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
            0x0e, 0x0f,
        ];
        let cbc_pt: [u8; 32] = [
            0x6b, 0xc1, 0xbe, 0xe2, 0x2e, 0x40, 0x9f, 0x96, 0xe9, 0x3d, 0x7e, 0x11, 0x73, 0x93,
            0x17, 0x2a, 0xae, 0x2d, 0x8a, 0x57, 0x1e, 0x03, 0xac, 0x9c, 0x9e, 0xb7, 0x6f, 0xac,
            0x45, 0xaf, 0x8e, 0x51,
        ];
        let expected_cbc_prefix: [u8; 32] = [
            0xf5, 0x8c, 0x4c, 0x04, 0xd6, 0xe5, 0xf1, 0xba, 0x77, 0x9e, 0xab, 0xfb, 0x5f, 0x7b,
            0xfb, 0xd6, 0x9c, 0xfc, 0x4e, 0x96, 0x7e, 0xdb, 0x80, 0x8d, 0x67, 0x9f, 0x77, 0x7b,
            0xc6, 0x70, 0x2c, 0x7d,
        ];
        let mut full_cbc = aes256_cbc_encrypt(&cbc_key, &iv, &cbc_pt);
        assert_eq!(full_cbc.len(), 48); // 32 bytes + 16 bytes PKCS#7 pad
        assert_eq!(&full_cbc[..32], &expected_cbc_prefix);
        let recovered = aes256_cbc_decrypt(&cbc_key, &iv, &full_cbc).expect("CBC decrypt");
        assert_eq!(recovered, cbc_pt);

        // Corrupt padding byte must be rejected.
        full_cbc[47] ^= 0x01;
        assert!(aes256_cbc_decrypt(&cbc_key, &iv, &full_cbc).is_err());
    }

    #[test]
    fn test_rsa_spki_pkcs1v15_and_gateway_envelope_roundtrip() {
        let (n, e, d, pem) = test_rsa_keypair();
        let parsed = parse_rsa_public_key_pem(&pem).expect("parse SPKI PEM");
        assert_eq!(parsed.n, n);
        assert_eq!(parsed.e, e);

        let payload = json!({
            "service_type": "amnezia-premium",
            "auth_data": { "api_key": "amz_secret_123" },
            "installation_uuid": "11111111-1111-4111-8111-111111111111"
        });
        let session = build_gateway_envelope(&payload, &pem).expect("build envelope");
        assert!(session.encrypted);
        assert_eq!(session.request_id.len(), 36);

        let key_cipher = B64_STD
            .decode(session.body_json["key_payload"].as_str().unwrap())
            .unwrap();
        let key_json_bytes = rsa_decrypt_pkcs1_v15_test(&key_cipher, &d, &n, parsed.modulus_bytes);
        let key_json: Value = serde_json::from_slice(&key_json_bytes).unwrap();
        let server_aes_key: [u8; 32] = B64_STD
            .decode(key_json["aes_key"].as_str().unwrap())
            .unwrap()
            .try_into()
            .unwrap();
        let server_aes_iv = B64_STD
            .decode(key_json["aes_iv"].as_str().unwrap())
            .unwrap();
        assert_eq!(server_aes_iv.len(), 32);
        let server_iv16: [u8; 16] = server_aes_iv[..16].try_into().unwrap();
        assert_eq!(server_aes_key, session.aes_key);
        assert_eq!(server_iv16, session.iv16);

        let api_cipher = B64_STD
            .decode(session.body_json["api_payload"].as_str().unwrap())
            .unwrap();
        let dec_req = aes256_cbc_decrypt(&server_aes_key, &server_iv16, &api_cipher).unwrap();
        let dec_req_json: Value = serde_json::from_slice(&dec_req).unwrap();
        assert_eq!(dec_req_json, payload);

        // Server encrypts response using same AES-256-CBC key & IV -> client unwraps.
        let resp_plain = json!({"status": "ok", "countries": ["DE", "NL"]});
        let resp_cipher = aes256_cbc_encrypt(
            &server_aes_key,
            &server_iv16,
            &serde_json::to_vec(&resp_plain).unwrap(),
        );
        let resp_b64 = B64_STD.encode(&resp_cipher);
        let unwrapped = unwrap_gateway_response(resp_b64.as_bytes(), &session).unwrap();
        assert_eq!(unwrapped, resp_plain);

        // Plain JSON fallback (e.g. error body).
        let err_plain = br#"{"error":"invalid token"}"#;
        let unwrapped_err = unwrap_gateway_response(err_plain, &session).unwrap();
        assert_eq!(unwrapped_err["error"], "invalid token");

        // Regression: valid unpadded base64 ciphertext ending with '/' must not be truncated.
        let mut found_trailing_slash = false;
        for pad_n in 0..4096usize {
            let candidate = json!({"status": "ok", "pad": "0123456789ab", "n": pad_n});
            let cipher = aes256_cbc_encrypt(
                &server_aes_key,
                &server_iv16,
                &serde_json::to_vec(&candidate).unwrap(),
            );
            let b64 = B64_STD.encode(&cipher);
            if b64.ends_with('/') {
                let unwrapped_slash = unwrap_gateway_response(b64.as_bytes(), &session).unwrap();
                assert_eq!(unwrapped_slash, candidate);
                found_trailing_slash = true;
                break;
            }
        }
        assert!(
            found_trailing_slash,
            "expected a ciphertext base64 ending in '/'"
        );
    }

    #[test]
    fn test_parse_amnezia_premium_key_v1_v2_and_overrides() {
        let (_, _, _, pem) = test_rsa_keypair();
        // v2 format (`auth_data.api_key`, `subscription.end_date`, `available_countries`)
        let v2_json = json!({
            "api_endpoint": "https://api.example.invalid/gw/",
            "auth_data": { "api_key": "key-v2-abc" },
            "gateway_public_key": pem,
            "service_type": "amnezia-premium",
            "user_country_code": "RU",
            "service_protocol": "awg",
            "description": "Amnezia Premium Plan",
            "subscription": {
                "status": "active",
                "end_date": "2030-05-01T12:00:00Z"
            },
            "available_countries": [
                {
                    "server_country_code": "DE",
                    "server_country_name": "Germany",
                    "available_protocols": ["awg", "xray"]
                }
            ]
        });
        let uri_v2 = format!(
            "vpn://{}",
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(serde_json::to_vec(&v2_json).unwrap())
        );
        let parsed_v2 = parse_amnezia_premium_key(&uri_v2, "", "").expect("parse v2 key");
        assert_eq!(parsed_v2.api_endpoint, "https://api.example.invalid/gw");
        assert_eq!(parsed_v2.api_key, "key-v2-abc");
        assert!(parsed_v2.has_gateway_public_key);
        assert_eq!(parsed_v2.service_type, "amnezia-premium");
        assert_eq!(parsed_v2.user_country_code, "RU");
        assert_eq!(parsed_v2.default_protocol, "awg");
        assert_eq!(parsed_v2.description, "Amnezia Premium Plan");
        assert_eq!(parsed_v2.available_countries.len(), 1);
        assert!(!parsed_v2.is_expired);

        // v1 format (`cloud_api_key` + `protocol: "cloud"` + overrides)
        let v1_json = json!({
            "cloud_api_key": "cloud-key-xyz",
            "protocol": "cloud",
            "name": "Legacy Cloud"
        });
        let uri_v1 = format!(
            "vpn://{}#MyCloud",
            B64_STD.encode(serde_json::to_vec(&v1_json).unwrap())
        );
        let parsed_v1 =
            parse_amnezia_premium_key(&uri_v1, "https://override.example.invalid", &pem)
                .expect("parse v1 with overrides");
        assert_eq!(parsed_v1.api_endpoint, "https://override.example.invalid");
        assert_eq!(parsed_v1.api_key, "cloud-key-xyz");
        assert_eq!(parsed_v1.default_protocol, "awg");
        assert_eq!(parsed_v1.description, "Legacy Cloud");
        assert!(parsed_v1.has_gateway_public_key);

        // Inspect must not include raw api_key.
        let inspected = inspect_amnezia_premium_key(&uri_v2, "", "").expect("inspect");
        let dump = serde_json::to_string(&inspected).unwrap();
        assert!(!dump.contains("key-v2-abc"));
        assert!(!dump.contains("BEGIN PUBLIC KEY"));
        assert_eq!(inspected["info"]["has_api_key"], true);

        // Key without api_endpoint / gateway_public_key defaults to official Amnezia gateway + RSA key,
        // and config_version 2 fields nested inside `api_config` are honored.
        let official_like = json!({
            "config_version": 2,
            "auth_data": { "api_key": "official-key-123" },
            "api_config": {
                "service_type": "amnezia-awg",
                "user_country_code": "ru",
                "service_protocol": "xray"
            }
        });
        let uri_official = format!(
            "vpn://{}",
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(serde_json::to_vec(&official_like).unwrap())
        );
        let parsed_official =
            parse_amnezia_premium_key(&uri_official, "", "").expect("parse official key");
        assert_eq!(
            parsed_official.api_endpoint,
            DEFAULT_AMNEZIA_GATEWAY_ENDPOINT
        );
        assert_eq!(parsed_official.service_type, "amnezia-awg");
        assert_eq!(parsed_official.user_country_code, "ru");
        assert_eq!(parsed_official.default_protocol, "xray");
        assert!(parsed_official.has_gateway_public_key);
        let env = build_gateway_envelope(&json!({"ping": 1}), &parsed_official.gateway_public_key)
            .expect("encrypt with default 4096-bit RSA key");
        assert!(env.encrypted);
    }

    #[test]
    fn test_decode_gateway_config_filters_placeholder_loopback_nodes() {
        let mut src = OutboundSource {
            id: "amz_ph".to_string(),
            source_type: "amnezia_premium".to_string(),
            ..Default::default()
        };
        ensure_amnezia_credentials(&mut src);
        let wg_pub = derive_wg_public_key_b64(&src.amnezia_wg_privkey).expect("derive wg pub");
        let loc_us = AmneziaPremiumLocation {
            country_code: "US".to_string(),
            country_name: "United States".to_string(),
            protocols: vec!["awg".to_string()],
        };
        let temp_dir =
            std::env::temp_dir().join(format!("tachyon_amz_placeholder_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();
        let state = crate::store::AppState::load_or_create(temp_dir.join("tachyon.json")).unwrap();
        let core = CoreManager::new(std::sync::Arc::clone(&state));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let core_candidate = r"G:\tachyon-suite\tachyon-core\target\debug\tachyon-core.exe";
        if std::path::Path::new(core_candidate).is_file() {
            rt.block_on(async {
                state.data.write().await.settings.core_bin_path = core_candidate.to_string();
            });
            for bad_ip in ["127.0.0.1", "127.0.1.9", "::1", "0.0.0.0", "localhost"] {
                let awg_container = json!({
                    "hostName": bad_ip,
                    "containers": [{
                        "container": "amnezia-awg",
                        "awg": {
                            "port": "51820",
                            "server_pub_key": "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=",
                            "last_config": format!(
                                "[Interface]\nPrivateKey = $WIREGUARD_CLIENT_PRIVATE_KEY\nAddress = 10.8.0.2/32\n[Peer]\nPublicKey = BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=\nEndpoint = {bad_ip}:51820\nAllowedIPs = 0.0.0.0/0\n"
                            )
                        }
                    }]
                });
                let uri = format!(
                    "vpn://{}",
                    B64_STD.encode(serde_json::to_vec(&awg_container).unwrap())
                );
                let err = rt
                    .block_on(decode_gateway_config_to_nodes(
                        &core,
                        &uri,
                        &loc_us,
                        "awg",
                        false,
                        0,
                        &src.amnezia_wg_privkey,
                        &wg_pub,
                        &src.amnezia_xray_uuid,
                    ))
                    .expect_err("placeholder loopback address must be rejected");
                let msg = err.to_string();
                assert!(
                    msg.contains("placeholder server address")
                        || msg.contains("unrecognized or empty subscription format"),
                    "unexpected error for {bad_ip}: {msg}"
                );
            }
        }
        let _ = std::fs::remove_dir_all(&temp_dir);
        assert!(is_placeholder_server_addr("127.0.0.1"));
        assert!(is_placeholder_server_addr("127.0.1.9"));
        assert!(is_placeholder_server_addr("::1"));
        assert!(is_placeholder_server_addr("localhost"));
        assert!(is_placeholder_server_addr("$REMOTE_HOST"));
        assert!(!is_placeholder_server_addr("198.51.100.20"));
    }

    #[test]
    fn test_decode_s3_proxy_list_aes_sha512() {
        let (_, _, _, pem) = test_rsa_keypair();
        let mut hasher = Sha512::new();
        hasher.update(pem.as_bytes());
        let digest = hasher.finalize();
        let key: [u8; 32] = digest[..32].try_into().unwrap();
        let iv: [u8; 16] = digest[32..48].try_into().unwrap();
        let relays_json =
            br#"["https://relay-a.example.com/","https://relay-b.example.com","invalid"]"#;
        let cipher = aes256_cbc_encrypt(&key, &iv, relays_json);
        let b64 = B64_STD.encode(&cipher);
        let decoded = decode_s3_proxy_list(&b64, &pem).expect("decode proxy list");
        assert_eq!(
            decoded,
            vec![
                "https://relay-a.example.com".to_string(),
                "https://relay-b.example.com".to_string(),
            ]
        );
    }

    #[test]
    fn test_credentials_and_placeholder_substitution_for_awg_and_xray() {
        let mut src = OutboundSource {
            id: "amz_test".to_string(),
            source_type: "amnezia_premium".to_string(),
            ..Default::default()
        };
        assert!(ensure_amnezia_credentials(&mut src));
        assert!(!ensure_amnezia_credentials(&mut src));
        let wg_pub = derive_wg_public_key_b64(&src.amnezia_wg_privkey).expect("derive wg pub");
        assert_eq!(B64_STD.decode(&wg_pub).unwrap().len(), 32);

        let loc_de = AmneziaPremiumLocation {
            country_code: "DE".to_string(),
            country_name: "Germany".to_string(),
            protocols: vec!["awg".to_string(), "xray".to_string()],
        };

        let awg_container = json!({
            "hostName": "198.51.100.55",
            "description": "AmneziaVPN",
            "containers": [{
                "container": "amnezia-awg",
                "awg": {
                    "port": "51820",
                    "server_pub_key": "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=",
                    "Jc": "4",
                    "Jmin": "40",
                    "Jmax": "70",
                    "S1": "15",
                    "S2": "25",
                    "H1": "10",
                    "H2": "20",
                    "H3": "30",
                    "H4": "40",
                    "last_config": "[Interface]\nPrivateKey = $WIREGUARD_CLIENT_PRIVATE_KEY\nAddress = 10.8.0.2/32\n[Peer]\nPublicKey = BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=\nEndpoint = $REMOTE_HOST:51820\nAllowedIPs = 0.0.0.0/0\n"
                }
            }]
        });
        let awg_uri = format!(
            "vpn://{}",
            B64_STD.encode(serde_json::to_vec(&awg_container).unwrap())
        );
        let xray_container = json!({
            "hostName": "203.0.113.80",
            "description": "AmneziaVPN",
            "containers": [{
                "container": "amnezia-xray",
                "xray": {
                    "last_config": serde_json::to_string(&json!({
                        "outbounds": [{
                            "protocol": "vless",
                            "settings": {
                                "vnext": [{
                                    "address": "$REMOTE_HOST",
                                    "port": 443,
                                    "users": [{
                                        "id": "$XRAY_CLIENT_UUID",
                                        "flow": "xtls-rprx-vision"
                                    }]
                                }]
                            },
                            "streamSettings": {
                                "network": "tcp",
                                "security": "reality",
                                "realitySettings": {
                                    "serverName": "example.com",
                                    "publicKey": "CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCA",
                                    "shortId": "abcd",
                                    "fingerprint": "chrome"
                                }
                            }
                        }]
                    })).unwrap()
                }
            }]
        });
        let xray_uri = format!(
            "vpn://{}",
            B64_STD.encode(serde_json::to_vec(&xray_container).unwrap())
        );
        let core_candidate = r"G:\tachyon-suite\tachyon-core\target\debug\tachyon-core.exe";
        if std::path::Path::new(core_candidate).is_file() {
            let temp_dir =
                std::env::temp_dir().join(format!("tachyon_amz_creds_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&temp_dir);
            std::fs::create_dir_all(&temp_dir).unwrap();
            let state =
                crate::store::AppState::load_or_create(temp_dir.join("tachyon.json")).unwrap();
            let core = CoreManager::new(std::sync::Arc::clone(&state));
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async {
                state.data.write().await.settings.core_bin_path = core_candidate.to_string();
            });
            let awg_nodes = rt
                .block_on(decode_gateway_config_to_nodes(
                    &core,
                    &awg_uri,
                    &loc_de,
                    "awg",
                    true,
                    0,
                    &src.amnezia_wg_privkey,
                    &wg_pub,
                    &src.amnezia_xray_uuid,
                ))
                .expect("decode awg node");
            assert_eq!(awg_nodes.len(), 1);
            assert_eq!(awg_nodes[0].tag, "Germany (DE) [AWG]");
            assert_eq!(awg_nodes[0].country, "DE");
            assert_eq!(
                awg_nodes[0].outbound_json["private_key"],
                src.amnezia_wg_privkey
            );

            let xray_nodes = rt
                .block_on(decode_gateway_config_to_nodes(
                    &core,
                    &xray_uri,
                    &loc_de,
                    "xray",
                    true,
                    1,
                    &src.amnezia_wg_privkey,
                    &wg_pub,
                    &src.amnezia_xray_uuid,
                ))
                .expect("decode xray node");
            assert_eq!(xray_nodes.len(), 1);
            assert_eq!(xray_nodes[0].tag, "Germany (DE) [VLESS]");
            assert_eq!(xray_nodes[0].protocol, "vless");
            assert_eq!(xray_nodes[0].outbound_json["uuid"], src.amnezia_xray_uuid);
            let _ = std::fs::remove_dir_all(&temp_dir);
        }
    }

    #[test]
    fn test_mock_gateway_encrypted_sync_multi_location_and_revoke() {
        std::thread::Builder::new()
            .name("amz-prem-test".to_string())
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("tokio rt");
                rt.block_on(async {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_amz_prem_mock_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::load_or_create(dir.join("store.json")).expect("load store");
        let core = CoreManager::new(Arc::clone(&state));

        let (n, _e, d, pem) = test_rsa_keypair();
        let mod_bytes = (n.bits() as usize).div_ceil(8);
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local_addr");

        let captured_requests = Arc::new(Mutex::new(Vec::<(String, Value)>::new()));
        let captured_clone = Arc::clone(&captured_requests);
        let d_clone = d.clone();
        let n_clone = n.clone();

        let server = tokio::spawn(async move {
            // Serve 5 requests (on 429 Retry-After, sync stops immediately without retrying):
            // 1. v1/account_info -> 404 (triggers v1/get_info fallback)
            // 2. v1/get_info -> encrypted DE(awg, xray) + NL(awg)
            // 3. v1/config DE awg -> 429 + Retry-After: 60
            // 4. (not sent during rate-limit window)
            let mut de_awg_429_sent = false;
            for _ in 0..4usize {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut content_len = 0usize;
                let mut hdr_end = None;
                while let Ok(read_n) = stream.read(&mut tmp).await {
                    if read_n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..read_n]);
                    if hdr_end.is_none()
                        && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        hdr_end = Some(pos + 4);
                        let hdr = String::from_utf8_lossy(&buf[..pos]);
                        for line in hdr.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length")
                            {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    if let Some(he) = hdr_end
                        && buf.len() >= he + content_len
                    {
                        break;
                    }
                }
                let he = hdr_end.unwrap_or(buf.len());
                let hdr_str = String::from_utf8_lossy(&buf[..he]).to_string();
                let path = hdr_str
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("")
                    .to_string();
                let body_val: Value = serde_json::from_slice(&buf[he..]).unwrap_or_default();

                let key_cipher = B64_STD
                    .decode(body_val["key_payload"].as_str().unwrap())
                    .unwrap();
                let key_plain =
                    rsa_decrypt_pkcs1_v15_test(&key_cipher, &d_clone, &n_clone, mod_bytes);
                let key_obj: Value = serde_json::from_slice(&key_plain).unwrap();
                let aes_key: [u8; 32] = B64_STD
                    .decode(key_obj["aes_key"].as_str().unwrap())
                    .unwrap()
                    .try_into()
                    .unwrap();
                let aes_iv = B64_STD.decode(key_obj["aes_iv"].as_str().unwrap()).unwrap();
                let iv16: [u8; 16] = aes_iv[..16].try_into().unwrap();
                let api_cipher = B64_STD
                    .decode(body_val["api_payload"].as_str().unwrap())
                    .unwrap();
                let api_plain = aes256_cbc_decrypt(&aes_key, &iv16, &api_cipher).unwrap();
                let req_json: Value = serde_json::from_slice(&api_plain).unwrap();
                captured_clone
                    .lock()
                    .unwrap()
                    .push((path.clone(), req_json.clone()));

                let (status_line, resp_val) = if path == "/v1/account_info" {
                    ("404 Not Found", json!({"error": "use get_info"}))
                } else if path == "/v1/get_info" {
                    (
                        "200 OK",
                        json!({
                            "subscription": {
                                "status": "active",
                                "end_date": "2030-01-01T00:00:00Z",
                                "active_device_count": 1,
                                "max_device_count": 5
                            },
                            "available_countries": [
                                {
                                    "server_country_code": "DE",
                                    "server_country_name": "Germany",
                                    "available_protocols": ["awg", "xray"]
                                },
                                {
                                    "server_country_code": "NL",
                                    "server_country_name": "Netherlands",
                                    "available_protocols": ["awg"]
                                }
                            ]
                        }),
                    )
                } else if path == "/v1/config" {
                    let cc = req_json["server_country_code"].as_str().unwrap_or("");
                    let proto = req_json["service_protocol"].as_str().unwrap_or("");
                    if cc == "DE" && proto == "awg" && !de_awg_429_sent {
                        de_awg_429_sent = true;
                        ("429 Too Many Requests", json!({ "message": "rate limited" }))
                    } else {
                        let cfg_json = if proto == "xray" {
                            json!({
                                "hostName": "203.0.113.10",
                                "containers": [{
                                    "container": "amnezia-xray",
                                    "xray": {
                                        "last_config": json!({
                                            "outbounds": [{
                                                "protocol": "vless",
                                                "settings": {
                                                    "vnext": [{
                                                        "address": "$REMOTE_HOST",
                                                        "port": 443,
                                                        "users": [{
                                                            "id": "$XRAY_CLIENT_UUID"
                                                        }]
                                                    }]
                                                }
                                            }]
                                        }).to_string()
                                    }
                                }]
                            })
                        } else {
                            let ip = if cc == "NL" {
                                "198.51.100.20"
                            } else {
                                "198.51.100.10"
                            };
                            json!({
                                "hostName": ip,
                                "containers": [{
                                    "container": "amnezia-awg",
                                    "awg": {
                                        "port": "51820",
                                        "server_pub_key": "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=",
                                        "Jc": "5",
                                        "Jmin": "40",
                                        "Jmax": "70",
                                        "last_config": "[Interface]\nPrivateKey = $WIREGUARD_CLIENT_PRIVATE_KEY\nAddress = 10.8.0.2/32\n[Peer]\nPublicKey = BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=\nEndpoint = $REMOTE_HOST:51820\nAllowedIPs = 0.0.0.0/0\n"
                                    }
                                }]
                            })
                        };
                        let vpn_uri = format!(
                            "vpn://{}",
                            B64_STD.encode(serde_json::to_vec(&cfg_json).unwrap())
                        );
                        ("200 OK", json!({ "config": vpn_uri }))
                    }
                } else {
                    ("200 OK", json!({ "revoked": true }))
                };

                let enc_resp =
                    aes256_cbc_encrypt(&aes_key, &iv16, &serde_json::to_vec(&resp_val).unwrap());
                let resp_b64 = B64_STD.encode(enc_resp);
                let extra_hdr = if status_line.starts_with("429") {
                    "Retry-After: 60\r\n"
                } else {
                    ""
                };
                let http_resp = format!(
                    "HTTP/1.1 {status_line}\r\nContent-Type: text/plain\r\n{extra_hdr}Content-Length: {}\r\nConnection: close\r\n\r\n{resp_b64}",
                    resp_b64.len()
                );
                let _ = stream.write_all(http_resp.as_bytes()).await;
                let _ = stream.flush().await;
                let _ = stream.shutdown().await;
            }
        });

        let key_json = json!({
            "config_version": 2,
            "api_endpoint": format!("http://{addr}"),
            "auth_data": { "api_key": "mock-secret-key" },
            "gateway_public_key": pem,
            "api_config": {
                "service_type": "amnezia-premium",
                "user_country_code": "ru"
            },
            "description": "Mock Premium"
        });
        let vpn_key = format!(
            "vpn://{}",
            B64_STD.encode(serde_json::to_vec(&key_json).unwrap())
        );
        let mut src = OutboundSource {
            id: "amz_mock".to_string(),
            enabled: true,
            name: "Mock Amnezia".to_string(),
            source_type: "amnezia_premium".to_string(),
            amnezia_premium_key: vpn_key,
            amnezia_premium_protocol: "all".to_string(),
            ..Default::default()
        };

        // With Retry-After: 60 on the first v1/config 429, sync must pause immediately
        // without issuing retry loops or requesting remaining locations (#889).
        let err1 = sync_amnezia_premium_source(&core, &mut src, None, None)
            .await
            .expect_err("429 with Retry-After must pause sync");
        assert!(
            err1.to_string().contains("429") || err1.to_string().contains("rate limit"),
            "unexpected err1: {err1:#}"
        );
        let meta = src.amnezia_premium_meta.as_ref().expect("meta");
        assert!(
            meta.rate_limited_until_unix > unix_now_secs(),
            "rate_limited_until_unix must be set into the future"
        );
        let rev = revoke_amnezia_premium_config(&core, &src, None, None)
            .await
            .expect("revoke succeeds");
        assert_eq!(rev["revoked"], true);

        // Second sync during the cooldown window must send 0 HTTP requests.
        let err2 = sync_amnezia_premium_source(&core, &mut src, None, None)
            .await
            .expect_err("sync during cooldown must bail locally");
        assert!(
            err2.to_string().contains("waiting") || err2.to_string().contains("rate limit"),
            "unexpected err2: {err2:#}"
        );

        let _ = server.await;
        let reqs = captured_requests.lock().unwrap();
        assert_eq!(reqs.len(), 4, "expected account_info, get_info, single 429 config, revoke: {reqs:?}");
        assert_eq!(reqs[0].1["user_country_code"], "ru");
        assert_eq!(reqs[0].1["cli_name"], "AmneziaVPN");
        assert_eq!(reqs[0].1["cli_version"], AMNEZIA_APP_VERSION);
        assert_eq!(reqs[0].1["distribution"], "github");
        assert_eq!(reqs[0].1["app_language"], "en");
        let config_reqs = reqs.iter().filter(|(p, _)| p == "/v1/config").count();
        assert_eq!(config_reqs, 1, "must send only 1 v1/config request on 429 Retry-After");
        assert_eq!(reqs[3].0, "/v1/revoke_config");
        assert_eq!(reqs[3].1["installation_uuid"], src.amnezia_device_uuid);
        assert_eq!(reqs[3].1["server_country_code"], "DE");
        assert!(
            reqs[3].1.get("public_key").is_none(),
            "revoke_config must not send public_key"
        );

        let _ = std::fs::remove_dir_all(&dir);
                });
            })
            .expect("spawn amz-prem-test")
            .join()
            .expect("amz-prem-test panicked");
    }

    #[test]
    fn test_parse_amnezia_key_accepts_api_config_url_string() {
        let raw_json = serde_json::json!({
            "api_config": "https://gw.example.org:8443",
            "auth_data": { "api_key": "test-key-123" }
        })
        .to_string();
        let info = parse_amnezia_premium_key(&raw_json, "", "").expect("parse key");
        assert_eq!(info.api_endpoint, "https://gw.example.org:8443");
    }

    async fn spawn_encrypted_mock_gateway(
        handler: impl Fn(&str, &Value) -> (&'static str, Value) + Send + Sync + 'static,
    ) -> (
        std::net::SocketAddr,
        String,
        Arc<Mutex<Vec<(String, Value)>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let (n, _e, d, pem) = test_rsa_keypair();
        let mod_bytes = (n.bits() as usize).div_ceil(8);
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let captured = Arc::new(Mutex::new(Vec::<(String, Value)>::new()));
        let captured_clone = Arc::clone(&captured);
        let handler = Arc::new(handler);

        let handle = tokio::spawn(async move {
            loop {
                let accept_res =
                    tokio::time::timeout(std::time::Duration::from_secs(3), listener.accept())
                        .await;
                let Ok(Ok((mut stream, _))) = accept_res else {
                    break;
                };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut content_len = 0usize;
                let mut hdr_end = None;
                while let Ok(read_n) = stream.read(&mut tmp).await {
                    if read_n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..read_n]);
                    if hdr_end.is_none()
                        && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        hdr_end = Some(pos + 4);
                        let hdr = String::from_utf8_lossy(&buf[..pos]);
                        for line in hdr.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length")
                            {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    if let Some(he) = hdr_end
                        && buf.len() >= he + content_len
                    {
                        break;
                    }
                }
                let he = hdr_end.unwrap_or(buf.len());
                let hdr_str = String::from_utf8_lossy(&buf[..he]).to_string();
                let path = hdr_str
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("")
                    .to_string();
                let body_val: Value = serde_json::from_slice(&buf[he..]).unwrap_or_default();
                let key_cipher = B64_STD
                    .decode(body_val["key_payload"].as_str().unwrap())
                    .unwrap();
                let key_plain = rsa_decrypt_pkcs1_v15_test(&key_cipher, &d, &n, mod_bytes);
                let key_obj: Value = serde_json::from_slice(&key_plain).unwrap();
                let aes_key: [u8; 32] = B64_STD
                    .decode(key_obj["aes_key"].as_str().unwrap())
                    .unwrap()
                    .try_into()
                    .unwrap();
                let aes_iv = B64_STD.decode(key_obj["aes_iv"].as_str().unwrap()).unwrap();
                let iv16: [u8; 16] = aes_iv[..16].try_into().unwrap();
                let api_cipher = B64_STD
                    .decode(body_val["api_payload"].as_str().unwrap())
                    .unwrap();
                let api_plain = aes256_cbc_decrypt(&aes_key, &iv16, &api_cipher).unwrap();
                let req_json: Value = serde_json::from_slice(&api_plain).unwrap();
                captured_clone
                    .lock()
                    .unwrap()
                    .push((path.clone(), req_json.clone()));

                let (status_line, resp_val) = handler(&path, &req_json);
                let enc_resp =
                    aes256_cbc_encrypt(&aes_key, &iv16, &serde_json::to_vec(&resp_val).unwrap());
                let resp_b64 = B64_STD.encode(enc_resp);
                let http_resp = format!(
                    "HTTP/1.1 {status_line}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_b64}",
                    resp_b64.len()
                );
                let _ = stream.write_all(http_resp.as_bytes()).await;
                let _ = stream.flush().await;
                let _ = stream.shutdown().await;
            }
        });
        (addr, pem, captured, handle)
    }

    fn make_mock_vpn_key(addr: std::net::SocketAddr, pem: &str, api_key: &str) -> String {
        let key_json = json!({
            "config_version": 2,
            "api_endpoint": format!("http://{addr}"),
            "auth_data": { "api_key": api_key },
            "gateway_public_key": pem,
            "api_config": {
                "service_type": "amnezia-premium",
                "user_country_code": "ru"
            },
            "description": "Mock Premium"
        });
        format!(
            "vpn://{}",
            B64_STD.encode(serde_json::to_vec(&key_json).unwrap())
        )
    }

    fn mock_awg_config_uri(ip: &str) -> String {
        let cfg_json = json!({
            "hostName": ip,
            "containers": [{
                "container": "amnezia-awg",
                "awg": {
                    "port": "51820",
                    "server_pub_key": "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=",
                    "Jc": "5",
                    "Jmin": "40",
                    "Jmax": "70",
                    "last_config": "[Interface]\nPrivateKey = $WIREGUARD_CLIENT_PRIVATE_KEY\nAddress = 10.8.0.2/32\n[Peer]\nPublicKey = BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=\nEndpoint = $REMOTE_HOST:51820\nAllowedIPs = 0.0.0.0/0\n"
                }
            }]
        });
        format!(
            "vpn://{}",
            B64_STD.encode(serde_json::to_vec(&cfg_json).unwrap())
        )
    }

    #[test]
    fn test_sync_defaults_to_single_country_and_caps_at_three() {
        std::thread::Builder::new()
            .name("amz-cap-test".to_string())
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("tokio rt");
                rt.block_on(async {
                    let dir = std::env::temp_dir().join(format!(
                        "tachyon_amz_cap_{}_{}",
                        std::process::id(),
                        crate::crypto_gen::generate_hex(4)
                    ));
                    let _ = std::fs::remove_dir_all(&dir);
                    let state = AppState::load_or_create(dir.join("store.json")).expect("load");
                    let core = CoreManager::new(Arc::clone(&state));
                    let Some(core_bin) = crate::core_mgr::CoreManager::find_test_core_bin() else {
                        let _ = std::fs::remove_dir_all(&dir);
                        return;
                    };
                    state.data.write().await.settings.core_bin_path = core_bin;
                    let (addr, pem, captured, server) =
                        spawn_encrypted_mock_gateway(|path, req| {
                            if path == "/v1/account_info" {
                                (
                                    "200 OK",
                                    json!({
                                        "subscription": {
                                            "status": "active",
                                            "end_date": "2030-01-01T00:00:00Z"
                                        },
                                        "available_countries": [
                                            {"server_country_code": "DE", "server_country_name": "Germany", "available_protocols": ["awg"]},
                                            {"server_country_code": "NL", "server_country_name": "Netherlands", "available_protocols": ["awg"]},
                                            {"server_country_code": "US", "server_country_name": "United States", "available_protocols": ["awg"]},
                                            {"server_country_code": "SG", "server_country_name": "Singapore", "available_protocols": ["awg"]},
                                            {"server_country_code": "JP", "server_country_name": "Japan", "available_protocols": ["awg"]}
                                        ]
                                    }),
                                )
                            } else if path == "/v1/config" {
                                let ip = match req["server_country_code"].as_str().unwrap_or("") {
                                    "NL" => "198.51.100.2",
                                    "US" => "198.51.100.3",
                                    "SG" => "198.51.100.4",
                                    "JP" => "198.51.100.5",
                                    _ => "198.51.100.1",
                                };
                                ("200 OK", json!({ "config": mock_awg_config_uri(ip) }))
                            } else {
                                ("200 OK", json!({ "revoked": true }))
                            }
                        })
                        .await;
                    let vpn_key = make_mock_vpn_key(addr, &pem, "cap-secret");

                    // 1) Empty country selection -> exactly 1 v1/config request (DE).
                    let mut src1 = OutboundSource {
                        id: "amz_one".to_string(),
                        enabled: true,
                        name: "One".to_string(),
                        source_type: "amnezia_premium".to_string(),
                        amnezia_premium_key: vpn_key.clone(),
                        amnezia_premium_protocol: "auto".to_string(),
                        ..Default::default()
                    };
                    let rep1 = sync_amnezia_premium_source(&core, &mut src1, None, None)
                        .await
                        .expect("single country sync");
                    assert_eq!(rep1.meta.active_countries, vec!["DE".to_string()]);
                    let cfg_calls_1: Vec<String> = captured
                        .lock()
                        .unwrap()
                        .iter()
                        .filter(|(p, _)| p == "/v1/config")
                        .map(|(_, v)| v["server_country_code"].as_str().unwrap().to_string())
                        .collect();
                    assert_eq!(cfg_calls_1, vec!["DE".to_string()]);

                    // 2) 5 selected countries -> capped at 3 with warning.
                    captured.lock().unwrap().clear();
                    let mut src2 = OutboundSource {
                        id: "amz_five".to_string(),
                        enabled: true,
                        name: "Five".to_string(),
                        source_type: "amnezia_premium".to_string(),
                        amnezia_premium_key: vpn_key,
                        amnezia_premium_protocol: "all".to_string(),
                        amnezia_premium_countries: vec![
                            "DE".into(),
                            "NL".into(),
                            "US".into(),
                            "SG".into(),
                            "JP".into(),
                        ],
                        ..Default::default()
                    };
                    let rep2 = sync_amnezia_premium_source(&core, &mut src2, None, None)
                        .await
                        .expect("capped sync");
                    assert_eq!(
                        rep2.meta.active_countries,
                        vec!["DE".to_string(), "NL".to_string(), "US".to_string()]
                    );
                    assert!(
                        rep2.warnings.iter().any(|w| w.contains("first 3")),
                        "expected cap warning: {:?}",
                        rep2.warnings
                    );
                    let cfg_calls_2: Vec<String> = captured
                        .lock()
                        .unwrap()
                        .iter()
                        .filter(|(p, _)| p == "/v1/config")
                        .map(|(_, v)| v["server_country_code"].as_str().unwrap().to_string())
                        .collect();
                    assert_eq!(cfg_calls_2.len(), 3);

                    server.abort();
                    let _ = std::fs::remove_dir_all(&dir);
                });
            })
            .expect("spawn amz-cap-test")
            .join()
            .expect("amz-cap-test panicked");
    }

    #[test]
    fn test_sync_stops_immediately_on_http_200_embedded_402_captcha_and_409() {
        std::thread::Builder::new()
            .name("amz-inner-status".to_string())
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("tokio rt");
                rt.block_on(async {
                    let dir = std::env::temp_dir().join(format!(
                        "tachyon_amz_inner_{}_{}",
                        std::process::id(),
                        crate::crypto_gen::generate_hex(4)
                    ));
                    let _ = std::fs::remove_dir_all(&dir);
                    let state = AppState::load_or_create(dir.join("store.json")).expect("load");
                    let core = CoreManager::new(Arc::clone(&state));
                    let Some(core_bin) = crate::core_mgr::CoreManager::find_test_core_bin() else {
                        let _ = std::fs::remove_dir_all(&dir);
                        return;
                    };
                    state.data.write().await.settings.core_bin_path = core_bin;
                    let mode = Arc::new(Mutex::new(402u16));
                    let mode_clone = Arc::clone(&mode);
                    let (addr, pem, captured, server) =
                        spawn_encrypted_mock_gateway(move |path, _req| {
                            if path == "/v1/account_info" {
                                (
                                    "200 OK",
                                    json!({
                                        "subscription": {"status": "active", "end_date": "2030-01-01T00:00:00Z"},
                                        "available_countries": [
                                            {"server_country_code": "DE", "available_protocols": ["awg"]},
                                            {"server_country_code": "NL", "available_protocols": ["awg"]},
                                            {"server_country_code": "US", "available_protocols": ["awg"]}
                                        ]
                                    }),
                                )
                            } else if *mode_clone.lock().unwrap() == 402 {
                                (
                                    "200 OK",
                                    json!({
                                        "http_status": 402,
                                        "captcha_id": "cap-1",
                                        "message": "rate_limit_exceeded"
                                    }),
                                )
                            } else {
                                (
                                    "200 OK",
                                    json!({
                                        "http_status": 409,
                                        "message": "config limit"
                                    }),
                                )
                            }
                        })
                        .await;
                    let vpn_key = make_mock_vpn_key(addr, &pem, "inner-secret");

                    let mut src402 = OutboundSource {
                        id: "amz_402".to_string(),
                        enabled: true,
                        name: "402".to_string(),
                        source_type: "amnezia_premium".to_string(),
                        amnezia_premium_key: vpn_key.clone(),
                        amnezia_premium_protocol: "auto".to_string(),
                        amnezia_premium_countries: vec!["DE".into(), "NL".into(), "US".into()],
                        ..Default::default()
                    };
                    let err402 = sync_amnezia_premium_source(&core, &mut src402, None, None)
                        .await
                        .expect_err("embedded 402 captcha must abort");
                    assert!(
                        err402.to_string().to_ascii_lowercase().contains("captcha")
                            || err402.to_string().contains("402"),
                        "unexpected err402: {err402:#}"
                    );
                    assert!(
                        src402
                            .amnezia_premium_meta
                            .as_ref()
                            .unwrap()
                            .rate_limited_until_unix
                            > unix_now_secs()
                    );
                    let cfg_402 = captured
                        .lock()
                        .unwrap()
                        .iter()
                        .filter(|(p, _)| p == "/v1/config")
                        .count();
                    assert_eq!(cfg_402, 1, "must stop after 1 config call on embedded 402");

                    captured.lock().unwrap().clear();
                    *mode.lock().unwrap() = 409;
                    let mut src409 = OutboundSource {
                        id: "amz_409".to_string(),
                        enabled: true,
                        name: "409".to_string(),
                        source_type: "amnezia_premium".to_string(),
                        amnezia_premium_key: vpn_key,
                        amnezia_premium_protocol: "auto".to_string(),
                        amnezia_premium_countries: vec!["DE".into(), "NL".into(), "US".into()],
                        ..Default::default()
                    };
                    let err409 = sync_amnezia_premium_source(&core, &mut src409, None, None)
                        .await
                        .expect_err("embedded 409 must abort");
                    assert!(err409.to_string().contains("409"), "unexpected err409: {err409:#}");
                    let cfg_409 = captured
                        .lock()
                        .unwrap()
                        .iter()
                        .filter(|(p, _)| p == "/v1/config")
                        .count();
                    assert_eq!(cfg_409, 1, "must stop after 1 config call on embedded 409");

                    server.abort();
                    let _ = std::fs::remove_dir_all(&dir);
                });
            })
            .expect("spawn amz-inner-status")
            .join()
            .expect("amz-inner-status panicked");
    }

    #[test]
    fn test_live_account_preview_uses_stable_device_uuid() {
        std::thread::Builder::new()
            .name("amz-preview-uuid".to_string())
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("tokio rt");
                rt.block_on(async {
                    let dir = std::env::temp_dir().join(format!(
                        "tachyon_amz_prev_{}_{}",
                        std::process::id(),
                        crate::crypto_gen::generate_hex(4)
                    ));
                    let _ = std::fs::remove_dir_all(&dir);
                    let state = AppState::load_or_create(dir.join("store.json")).expect("load");
                    let core = CoreManager::new(Arc::clone(&state));
                    let Some(core_bin) = crate::core_mgr::CoreManager::find_test_core_bin() else {
                        let _ = std::fs::remove_dir_all(&dir);
                        return;
                    };
                    state.data.write().await.settings.core_bin_path = core_bin;
                    let (addr, pem, captured, server) =
                        spawn_encrypted_mock_gateway(|_path, _req| {
                            (
                                "200 OK",
                                json!({
                                    "subscription": {"status": "active", "end_date": "2030-01-01T00:00:00Z"},
                                    "available_countries": [
                                        {"server_country_code": "DE", "available_protocols": ["awg"]}
                                    ]
                                }),
                            )
                        })
                        .await;
                    let vpn_key = make_mock_vpn_key(addr, &pem, "preview-secret");

                    fetch_live_account_preview(&core, &vpn_key, "", "", None, None, false)
                        .await
                        .expect("preview 1");
                    fetch_live_account_preview(&core, &vpn_key, "", "", None, None, false)
                        .await
                        .expect("preview 2");
                    fetch_live_account_preview_with_device(
                        &core,
                        &vpn_key,
                        "",
                        "",
                        Some("dev-123"),
                        None,
                        None,
                        false,
                    )
                    .await
                    .expect("preview explicit");

                    let reqs = captured.lock().unwrap();
                    assert_eq!(reqs.len(), 3);
                    let u1 = reqs[0].1["installation_uuid"].as_str().unwrap();
                    let u2 = reqs[1].1["installation_uuid"].as_str().unwrap();
                    let u3 = reqs[2].1["installation_uuid"].as_str().unwrap();
                    assert_eq!(u1, u2, "preview must reuse deterministic device uuid");
                    assert_eq!(u3, "dev-123");

                    server.abort();
                    let _ = std::fs::remove_dir_all(&dir);
                });
            })
            .expect("spawn amz-preview-uuid")
            .join()
            .expect("amz-preview-uuid panicked");
    }

    #[test]
    fn test_build_s3_storage_urls_and_bypass_heuristics() {
        let bases = &[
            "https://s3.example.test/lambda-list/endpoints.json",
            "https://backup.example.test/bucket/",
        ];
        let urls = build_s3_storage_urls(bases, "amnezia-premium", "ru");
        let expected_token = B64_URL_NO_PAD.encode(b"endpoints-amnezia-premium-ru");
        assert_eq!(
            urls,
            vec![
                format!("https://s3.example.test/lambda-list/{expected_token}.json"),
                format!("https://backup.example.test/bucket/{expected_token}.json"),
                "https://s3.example.test/lambda-list/endpoints.json".to_string(),
                "https://backup.example.test/bucket/endpoints.json".to_string(),
            ]
        );
        let fallback_only = build_s3_storage_urls(bases, "", "ru");
        assert_eq!(fallback_only.len(), 2);
        assert!(fallback_only[0].ends_with("/endpoints.json"));

        assert!(should_bypass_gateway_response(
            200,
            &json!({"body": "<html>blocked</html>"})
        ));
        assert!(should_bypass_gateway_response(
            404,
            &json!({"http_status": 404, "message": "not found"})
        ));
        assert!(!should_bypass_gateway_response(
            200,
            &json!({"http_status": 404, "message": "Account not found."})
        ));
        assert!(!should_bypass_gateway_response(
            200,
            &json!({"http_status": 402, "captcha_id": "c1"})
        ));
        assert!(!should_bypass_gateway_response(
            200,
            &json!({"http_status": 409, "message": "limit"})
        ));
        assert!(should_bypass_gateway_response(
            200,
            &json!({"http_status": 422, "message": "proxy tamper"})
        ));
        assert!(!should_bypass_gateway_response(
            200,
            &json!({"http_status": 422, "message": "Failed to retrieve subscription information. Is it activated?"})
        ));
        assert!(should_bypass_gateway_response(
            200,
            &json!({"http_status": 501, "message": "gateway block"})
        ));
        assert!(!should_bypass_gateway_response(
            200,
            &json!({"http_status": 501, "message": "client version update is required"})
        ));
    }

    #[test]
    fn test_official_client_wire_headers_and_payload_fingerprint() {
        std::thread::Builder::new()
            .name("amz-wire-fp".to_string())
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("tokio rt");
                rt.block_on(async {
                    let dir = std::env::temp_dir().join(format!(
                        "tachyon_amz_fp_{}_{}",
                        std::process::id(),
                        crate::crypto_gen::generate_hex(4)
                    ));
                    let _ = std::fs::remove_dir_all(&dir);
                    let state = AppState::load_or_create(dir.join("store.json")).expect("load");
                    let core = CoreManager::new(Arc::clone(&state));
                    let (n, _e, d, pem) = test_rsa_keypair();
                    let mod_bytes = (n.bits() as usize).div_ceil(8);
                    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
                    let addr = listener.local_addr().expect("local_addr");
                    let raw_headers = Arc::new(Mutex::new(Vec::<String>::new()));
                    let payloads = Arc::new(Mutex::new(Vec::<(String, Value)>::new()));
                    let hdr_clone = Arc::clone(&raw_headers);
                    let pay_clone = Arc::clone(&payloads);

                    let server = tokio::spawn(async move {
                        let Ok(Ok((mut stream, _))) = tokio::time::timeout(
                            std::time::Duration::from_secs(5),
                            listener.accept(),
                        )
                        .await
                        else {
                            return;
                        };
                        let mut buf = Vec::new();
                        let mut tmp = [0u8; 4096];
                        let mut content_len = 0usize;
                        let mut hdr_end = None;
                        while let Ok(read_n) = stream.read(&mut tmp).await {
                            if read_n == 0 {
                                break;
                            }
                            buf.extend_from_slice(&tmp[..read_n]);
                            if hdr_end.is_none()
                                && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                            {
                                hdr_end = Some(pos + 4);
                                let hdr = String::from_utf8_lossy(&buf[..pos]);
                                for line in hdr.lines() {
                                    if let Some((k, v)) = line.split_once(':')
                                        && k.trim().eq_ignore_ascii_case("content-length")
                                    {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                            if let Some(he) = hdr_end
                                && buf.len() >= he + content_len
                            {
                                break;
                            }
                        }
                        let he = hdr_end.unwrap_or(buf.len());
                        let hdr_str = String::from_utf8_lossy(&buf[..he]).to_string();
                        hdr_clone.lock().unwrap().push(hdr_str.clone());
                        let path = hdr_str
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("")
                            .to_string();
                        let body_val: Value =
                            serde_json::from_slice(&buf[he..]).unwrap_or_default();
                        let key_cipher = B64_STD
                            .decode(body_val["key_payload"].as_str().unwrap())
                            .unwrap();
                        let key_plain =
                            rsa_decrypt_pkcs1_v15_test(&key_cipher, &d, &n, mod_bytes);
                        let key_obj: Value = serde_json::from_slice(&key_plain).unwrap();
                        let aes_key: [u8; 32] = B64_STD
                            .decode(key_obj["aes_key"].as_str().unwrap())
                            .unwrap()
                            .try_into()
                            .unwrap();
                        let aes_iv =
                            B64_STD.decode(key_obj["aes_iv"].as_str().unwrap()).unwrap();
                        let iv16: [u8; 16] = aes_iv[..16].try_into().unwrap();
                        let api_cipher = B64_STD
                            .decode(body_val["api_payload"].as_str().unwrap())
                            .unwrap();
                        let api_plain =
                            aes256_cbc_decrypt(&aes_key, &iv16, &api_cipher).unwrap();
                        let req_json: Value = serde_json::from_slice(&api_plain).unwrap();
                        pay_clone.lock().unwrap().push((path, req_json));

                        let resp_val = json!({
                            "subscription": { "status": "active", "end_date": "2030-01-01T00:00:00Z" },
                            "available_countries": [
                                { "server_country_code": "DE", "available_protocols": ["awg"] }
                            ]
                        });
                        let enc = aes256_cbc_encrypt(
                            &aes_key,
                            &iv16,
                            &serde_json::to_vec(&resp_val).unwrap(),
                        );
                        let resp_b64 = B64_STD.encode(enc);
                        let http_resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_b64}",
                            resp_b64.len()
                        );
                        let _ = stream.write_all(http_resp.as_bytes()).await;
                        let _ = stream.shutdown().await;
                    });

                    // Key with empty user_country_code to verify GatewayPayloadBuilder omits empty fields.
                    let key_json = json!({
                        "config_version": 2,
                        "api_endpoint": format!("http://{addr}"),
                        "auth_data": { "api_key": "fp-secret" },
                        "gateway_public_key": pem,
                        "api_config": { "service_type": "amnezia-premium" }
                    });
                    let vpn_key = format!(
                        "vpn://{}",
                        B64_STD.encode(serde_json::to_vec(&key_json).unwrap())
                    );
                    fetch_live_account_preview(&core, &vpn_key, "", "", None, None, false)
                        .await
                        .expect("preview");
                    let _ = server.await;

                    let hdrs = raw_headers.lock().unwrap();
                    assert_eq!(hdrs.len(), 1);
                    let hdr_lc = hdrs[0].to_ascii_lowercase();
                    assert!(
                        hdr_lc.contains("user-agent: go-http-client/1.1"),
                        "unexpected User-Agent header: {}",
                        hdrs[0]
                    );
                    assert!(
                        hdr_lc.contains("content-type: application/json"),
                        "missing Content-Type header: {}",
                        hdrs[0]
                    );
                    assert!(
                        hdr_lc.contains("x-client-request-id: "),
                        "missing X-Client-Request-ID header: {}",
                        hdrs[0]
                    );
                    assert!(
                        !hdr_lc.contains("expect:"),
                        "curl Expect: 100-continue must be suppressed: {}",
                        hdrs[0]
                    );
                    assert!(
                        !hdr_lc.contains("\naccept:"),
                        "Accept header should match Go net/http (omitted): {}",
                        hdrs[0]
                    );
                    assert!(
                        !hdr_lc.contains("curl/") && !hdr_lc.contains("tachyon"),
                        "non-official client fingerprint leaked in headers: {}",
                        hdrs[0]
                    );

                    let pays = payloads.lock().unwrap();
                    assert_eq!(pays.len(), 1);
                    assert_eq!(pays[0].0, "/v1/account_info");
                    let body = &pays[0].1;
                    assert_eq!(body["os_version"], "ubuntu");
                    assert_eq!(body["app_version"], "5.1.1.10");
                    assert_eq!(body["cli_version"], "5.1.1.10");
                    assert_eq!(body["cli_name"], "AmneziaVPN");
                    assert_eq!(body["distribution"], "github");
                    assert_eq!(body["app_language"], "en");
                    assert_eq!(body["subscription_status"], "active");
                    assert!(
                        body.get("user_country_code").is_none(),
                        "empty user_country_code must be omitted like GatewayPayloadBuilder::addField"
                    );

                    let _ = std::fs::remove_dir_all(&dir);
                });
            })
            .expect("spawn amz-wire-fp")
            .join()
            .expect("amz-wire-fp panicked");
    }
}
