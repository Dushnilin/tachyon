//! Pure-Rust cryptographic primitives and wire probes for WireGuard / AWG / QUIC / TLS.
//!
//! Zero external C/FFI crates:
//! - BLAKE2s-256 and keyed BLAKE2s-128 (RFC 7693)
//! - ChaCha20-Poly1305 AEAD (RFC 8439)
//! - WireGuard / AmneziaWG Noise_IKpsk2 handshake initiation & response verification
//! - AWG CPS (`i1`) packet parser and junk packet builder
//! - QUIC v1 Initial (RFC 9000/9001, HKDF-SHA256 + AES-128-GCM) & TLS 1.3 ClientHello probes

use std::time::{SystemTime, UNIX_EPOCH};

use rand::RngCore;
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};

const WG_CONSTRUCTION: &[u8] = b"Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s";
const WG_IDENTIFIER: &[u8] = b"WireGuard v1 zx2c4 Jason@zx2c4.com";
const WG_MAC1_LABEL: &[u8] = b"mac1----";

const BLAKE2S_IV: [u32; 8] = [
    0x6A09_E667,
    0xBB67_AE85,
    0x3C6E_F372,
    0xA54F_F53A,
    0x510E_527F,
    0x9B05_688C,
    0x1F83_D9AB,
    0x5BE0_CD19,
];

const BLAKE2S_SIGMA: [[usize; 16]; 10] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
];

// ---------------------------------------------------------------------------
// BLAKE2s (RFC 7693) + WireGuard KDF
// ---------------------------------------------------------------------------

#[inline]
fn blake2s_g(v: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize, x: u32, y: u32) {
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
    v[d] = (v[d] ^ v[a]).rotate_right(16);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(12);
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
    v[d] = (v[d] ^ v[a]).rotate_right(8);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(7);
}

fn blake2s_compress(h: &mut [u32; 8], block: &[u8; 64], t: u64, last: bool) {
    let mut m = [0u32; 16];
    for (i, word) in m.iter_mut().enumerate() {
        let off = i * 4;
        *word = u32::from_le_bytes([block[off], block[off + 1], block[off + 2], block[off + 3]]);
    }

    let mut v = [0u32; 16];
    v[..8].copy_from_slice(h);
    v[8..].copy_from_slice(&BLAKE2S_IV);
    v[12] ^= t as u32;
    v[13] ^= (t >> 32) as u32;
    if last {
        v[14] = !v[14];
    }

    for s in &BLAKE2S_SIGMA {
        blake2s_g(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
        blake2s_g(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
        blake2s_g(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
        blake2s_g(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
        blake2s_g(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
        blake2s_g(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
        blake2s_g(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
        blake2s_g(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
    }

    for i in 0..8 {
        h[i] ^= v[i] ^ v[i + 8];
    }
}

/// Generic BLAKE2s with optional key (up to 32 bytes) and output length (1..=32).
pub(super) fn blake2s_raw(key: &[u8], data: &[u8], out_len: usize) -> Vec<u8> {
    assert!((1..=32).contains(&out_len));
    assert!(key.len() <= 32);

    let mut h = BLAKE2S_IV;
    h[0] ^= 0x0101_0000 ^ ((key.len() as u32) << 8) ^ (out_len as u32);

    let mut buf = [0u8; 64];
    let mut buf_len = 0usize;
    let mut total_compressed = 0u64;

    if !key.is_empty() {
        buf[..key.len()].copy_from_slice(key);
        buf_len = 64;
    }

    let mut offset = 0usize;
    while offset < data.len() {
        if buf_len == 64 {
            total_compressed += 64;
            blake2s_compress(&mut h, &buf, total_compressed, false);
            buf = [0u8; 64];
            buf_len = 0;
        }
        let take = (64 - buf_len).min(data.len() - offset);
        buf[buf_len..buf_len + take].copy_from_slice(&data[offset..offset + take]);
        buf_len += take;
        offset += take;
    }

    total_compressed += buf_len as u64;
    blake2s_compress(&mut h, &buf, total_compressed, true);

    let mut out = Vec::with_capacity(32);
    for word in &h {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.truncate(out_len);
    out
}

pub fn blake2s_256(data: &[u8]) -> [u8; 32] {
    let v = blake2s_raw(&[], data, 32);
    let mut out = [0u8; 32];
    out.copy_from_slice(&v);
    out
}

pub fn blake2s_hash_two(a: &[u8], b: &[u8]) -> [u8; 32] {
    let mut combined = Vec::with_capacity(a.len() + b.len());
    combined.extend_from_slice(a);
    combined.extend_from_slice(b);
    blake2s_256(&combined)
}

pub fn blake2s_mac128(key: &[u8], data: &[u8]) -> [u8; 16] {
    let v = blake2s_raw(key, data, 16);
    let mut out = [0u8; 16];
    out.copy_from_slice(&v);
    out
}

pub fn hmac_blake2s(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut k_pad = [0u8; 64];
    if key.len() > 64 {
        let hashed = blake2s_256(key);
        k_pad[..32].copy_from_slice(&hashed);
    } else {
        k_pad[..key.len()].copy_from_slice(key);
    }

    let mut i_key = [0u8; 64];
    let mut o_key = [0u8; 64];
    for i in 0..64 {
        i_key[i] = k_pad[i] ^ 0x36;
        o_key[i] = k_pad[i] ^ 0x5c;
    }

    let mut inner_in = Vec::with_capacity(64 + data.len());
    inner_in.extend_from_slice(&i_key);
    inner_in.extend_from_slice(data);
    let inner_hash = blake2s_256(&inner_in);

    let mut outer_in = Vec::with_capacity(64 + 32);
    outer_in.extend_from_slice(&o_key);
    outer_in.extend_from_slice(&inner_hash);
    blake2s_256(&outer_in)
}

pub fn wg_kdf1(key: &[u8], input: &[u8]) -> [u8; 32] {
    let prk = hmac_blake2s(key, input);
    hmac_blake2s(&prk, &[0x01])
}

pub fn wg_kdf2(key: &[u8], input: &[u8]) -> ([u8; 32], [u8; 32]) {
    let prk = hmac_blake2s(key, input);
    let t1 = hmac_blake2s(&prk, &[0x01]);
    let mut t2_in = [0u8; 33];
    t2_in[..32].copy_from_slice(&t1);
    t2_in[32] = 0x02;
    let t2 = hmac_blake2s(&prk, &t2_in);
    (t1, t2)
}

pub fn wg_kdf3(key: &[u8], input: &[u8]) -> ([u8; 32], [u8; 32], [u8; 32]) {
    let prk = hmac_blake2s(key, input);
    let t1 = hmac_blake2s(&prk, &[0x01]);
    let mut t2_in = [0u8; 33];
    t2_in[..32].copy_from_slice(&t1);
    t2_in[32] = 0x02;
    let t2 = hmac_blake2s(&prk, &t2_in);
    let mut t3_in = [0u8; 33];
    t3_in[..32].copy_from_slice(&t2);
    t3_in[32] = 0x03;
    let t3 = hmac_blake2s(&prk, &t3_in);
    (t1, t2, t3)
}

// ---------------------------------------------------------------------------
// ChaCha20-Poly1305 AEAD (RFC 8439)
// ---------------------------------------------------------------------------

#[inline]
fn chacha_qr(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(16);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(12);
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(8);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(7);
}

fn chacha20_block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; 64] {
    let mut state = [0u32; 16];
    state[0] = 0x6170_7865;
    state[1] = 0x3320_646e;
    state[2] = 0x7962_2d32;
    state[3] = 0x6b20_6574;
    for i in 0..8 {
        let off = i * 4;
        state[4 + i] = u32::from_le_bytes([key[off], key[off + 1], key[off + 2], key[off + 3]]);
    }
    state[12] = counter;
    for i in 0..3 {
        let off = i * 4;
        state[13 + i] =
            u32::from_le_bytes([nonce[off], nonce[off + 1], nonce[off + 2], nonce[off + 3]]);
    }

    let mut working = state;
    for _ in 0..10 {
        chacha_qr(&mut working, 0, 4, 8, 12);
        chacha_qr(&mut working, 1, 5, 9, 13);
        chacha_qr(&mut working, 2, 6, 10, 14);
        chacha_qr(&mut working, 3, 7, 11, 15);
        chacha_qr(&mut working, 0, 5, 10, 15);
        chacha_qr(&mut working, 1, 6, 11, 12);
        chacha_qr(&mut working, 2, 7, 8, 13);
        chacha_qr(&mut working, 3, 4, 9, 14);
    }

    let mut out = [0u8; 64];
    for i in 0..16 {
        let w = working[i].wrapping_add(state[i]).to_le_bytes();
        out[i * 4..i * 4 + 4].copy_from_slice(&w);
    }
    out
}

fn chacha20_xor(key: &[u8; 32], mut counter: u32, nonce: &[u8; 12], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut offset = 0usize;
    while offset < data.len() {
        let block = chacha20_block(key, counter, nonce);
        counter = counter.wrapping_add(1);
        let take = (data.len() - offset).min(64);
        for i in 0..take {
            out.push(data[offset + i] ^ block[i]);
        }
        offset += take;
    }
    out
}

/// 5x26-bit limb Poly1305 MAC (RFC 8439 Section 2.5), constant-shape across 32/64-bit targets.
fn poly1305_mac(key: &[u8; 32], msg: &[u8]) -> [u8; 16] {
    let mut r0 = (u32::from_le_bytes([key[0], key[1], key[2], key[3]])) & 0x3ff_ffff;
    let mut r1 = ((u32::from_le_bytes([key[3], key[4], key[5], key[6]])) >> 2) & 0x3ff_ff03;
    let mut r2 = ((u32::from_le_bytes([key[6], key[7], key[8], key[9]])) >> 4) & 0x3ff_c0ff;
    let mut r3 = ((u32::from_le_bytes([key[9], key[10], key[11], key[12]])) >> 6) & 0x3f0_3fff;
    let mut r4 = ((u32::from_le_bytes([key[12], key[13], key[14], key[15]])) >> 8) & 0x00f_ffff;

    // Mask guarantees r fits the RFC 8439 clamp (32 bytes -> 5 limbs)
    r0 &= 0x3ff_ffff;
    r1 &= 0x3ff_ff03;
    r2 &= 0x3ff_c0ff;
    r3 &= 0x3f0_3fff;
    r4 &= 0x00f_ffff;

    let s1 = u64::from(r1) * 5;
    let s2 = u64::from(r2) * 5;
    let s3 = u64::from(r3) * 5;
    let s4 = u64::from(r4) * 5;

    let mut h0 = 0u64;
    let mut h1 = 0u64;
    let mut h2 = 0u64;
    let mut h3 = 0u64;
    let mut h4 = 0u64;

    let mut offset = 0usize;
    while offset < msg.len() {
        let take = (msg.len() - offset).min(16);
        let mut blk = [0u8; 17];
        blk[..take].copy_from_slice(&msg[offset..offset + take]);
        blk[take] = 1;
        offset += take;

        let t0 = u64::from(u32::from_le_bytes([blk[0], blk[1], blk[2], blk[3]])) & 0x3ff_ffff;
        let t1 =
            (u64::from(u32::from_le_bytes([blk[3], blk[4], blk[5], blk[6]])) >> 2) & 0x3ff_ffff;
        let t2 =
            (u64::from(u32::from_le_bytes([blk[6], blk[7], blk[8], blk[9]])) >> 4) & 0x3ff_ffff;
        let t3 =
            (u64::from(u32::from_le_bytes([blk[9], blk[10], blk[11], blk[12]])) >> 6) & 0x3ff_ffff;
        let t4 = (u64::from(u32::from_le_bytes([blk[12], blk[13], blk[14], blk[15]])) >> 8)
            | (u64::from(blk[16]) << 24);

        h0 += t0;
        h1 += t1;
        h2 += t2;
        h3 += t3;
        h4 += t4;

        let r0u = u64::from(r0);
        let r1u = u64::from(r1);
        let r2u = u64::from(r2);
        let r3u = u64::from(r3);
        let r4u = u64::from(r4);

        let d0 = h0 * r0u + h1 * s4 + h2 * s3 + h3 * s2 + h4 * s1;
        let mut d1 = h0 * r1u + h1 * r0u + h2 * s4 + h3 * s3 + h4 * s2;
        let mut d2 = h0 * r2u + h1 * r1u + h2 * r0u + h3 * s4 + h4 * s3;
        let mut d3 = h0 * r3u + h1 * r2u + h2 * r1u + h3 * r0u + h4 * s4;
        let mut d4 = h0 * r4u + h1 * r3u + h2 * r2u + h3 * r1u + h4 * r0u;

        let c0 = d0 >> 26;
        h0 = d0 & 0x3ff_ffff;
        d1 += c0;
        let c1 = d1 >> 26;
        h1 = d1 & 0x3ff_ffff;
        d2 += c1;
        let c2 = d2 >> 26;
        h2 = d2 & 0x3ff_ffff;
        d3 += c2;
        let c3 = d3 >> 26;
        h3 = d3 & 0x3ff_ffff;
        d4 += c3;
        let c4 = d4 >> 26;
        h4 = d4 & 0x3ff_ffff;
        h0 += c4 * 5;
        let c5 = h0 >> 26;
        h0 &= 0x3ff_ffff;
        h1 += c5;
    }

    // Full carry and conditional subtraction of p = 2^130 - 5
    let c1 = h1 >> 26;
    h1 &= 0x3ff_ffff;
    h2 += c1;
    let c2 = h2 >> 26;
    h2 &= 0x3ff_ffff;
    h3 += c2;
    let c3 = h3 >> 26;
    h3 &= 0x3ff_ffff;
    h4 += c3;
    let c4 = h4 >> 26;
    h4 &= 0x3ff_ffff;
    h0 += c4 * 5;
    let c0 = h0 >> 26;
    h0 &= 0x3ff_ffff;
    h1 += c0;

    let mut g0 = h0 + 5;
    let gc0 = g0 >> 26;
    g0 &= 0x3ff_ffff;
    let mut g1 = h1 + gc0;
    let gc1 = g1 >> 26;
    g1 &= 0x3ff_ffff;
    let mut g2 = h2 + gc1;
    let gc2 = g2 >> 26;
    g2 &= 0x3ff_ffff;
    let mut g3 = h3 + gc2;
    let gc3 = g3 >> 26;
    g3 &= 0x3ff_ffff;
    let g4 = (h4 + gc3).wrapping_sub(1 << 26);

    // If bit 63 of g4 is 0, h >= p -> use g; else keep h.
    let mask = (g4 >> 63).wrapping_sub(1);
    h0 = (h0 & !mask) | (g0 & mask);
    h1 = (h1 & !mask) | (g1 & mask);
    h2 = (h2 & !mask) | (g2 & mask);
    h3 = (h3 & !mask) | (g3 & mask);
    h4 = (h4 & !mask) | (g4 & mask);

    let f0 = ((h0 | (h1 << 26)) & 0xffff_ffff) as u32;
    let f1 = (((h1 >> 6) | (h2 << 20)) & 0xffff_ffff) as u32;
    let f2 = (((h2 >> 12) | (h3 << 14)) & 0xffff_ffff) as u32;
    let f3 = (((h3 >> 18) | (h4 << 8)) & 0xffff_ffff) as u32;

    let k0 = u32::from_le_bytes([key[16], key[17], key[18], key[19]]);
    let k1 = u32::from_le_bytes([key[20], key[21], key[22], key[23]]);
    let k2 = u32::from_le_bytes([key[24], key[25], key[26], key[27]]);
    let k3 = u32::from_le_bytes([key[28], key[29], key[30], key[31]]);

    let s0 = u64::from(f0) + u64::from(k0);
    let s1 = u64::from(f1) + u64::from(k1) + (s0 >> 32);
    let s2 = u64::from(f2) + u64::from(k2) + (s1 >> 32);
    let s3 = u64::from(f3) + u64::from(k3) + (s2 >> 32);

    let mut tag = [0u8; 16];
    tag[0..4].copy_from_slice(&(s0 as u32).to_le_bytes());
    tag[4..8].copy_from_slice(&(s1 as u32).to_le_bytes());
    tag[8..12].copy_from_slice(&(s2 as u32).to_le_bytes());
    tag[12..16].copy_from_slice(&(s3 as u32).to_le_bytes());
    tag
}

fn build_poly1305_aead_input(aad: &[u8], ct: &[u8]) -> Vec<u8> {
    let aad_pad = (16 - (aad.len() % 16)) % 16;
    let ct_pad = (16 - (ct.len() % 16)) % 16;
    let mut mac_data = Vec::with_capacity(aad.len() + aad_pad + ct.len() + ct_pad + 16);
    mac_data.extend_from_slice(aad);
    mac_data.resize(mac_data.len() + aad_pad, 0);
    mac_data.extend_from_slice(ct);
    mac_data.resize(mac_data.len() + ct_pad, 0);
    mac_data.extend_from_slice(&(aad.len() as u64).to_le_bytes());
    mac_data.extend_from_slice(&(ct.len() as u64).to_le_bytes());
    mac_data
}

pub fn chacha20_poly1305_seal(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    plaintext: &[u8],
) -> Vec<u8> {
    let otk_block = chacha20_block(key, 0, nonce);
    let mut otk = [0u8; 32];
    otk.copy_from_slice(&otk_block[..32]);

    let ct = chacha20_xor(key, 1, nonce, plaintext);
    let mac_input = build_poly1305_aead_input(aad, &ct);
    let tag = poly1305_mac(&otk, &mac_input);

    let mut out = Vec::with_capacity(ct.len() + 16);
    out.extend_from_slice(&ct);
    out.extend_from_slice(&tag);
    out
}

pub fn chacha20_poly1305_open(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    ciphertext_and_tag: &[u8],
) -> Option<Vec<u8>> {
    if ciphertext_and_tag.len() < 16 {
        return None;
    }
    let split = ciphertext_and_tag.len() - 16;
    let ct = &ciphertext_and_tag[..split];
    let tag = &ciphertext_and_tag[split..];

    let otk_block = chacha20_block(key, 0, nonce);
    let mut otk = [0u8; 32];
    otk.copy_from_slice(&otk_block[..32]);

    let mac_input = build_poly1305_aead_input(aad, ct);
    let expected = poly1305_mac(&otk, &mac_input);

    let mut diff = 0u8;
    for i in 0..16 {
        diff |= expected[i] ^ tag[i];
    }
    if diff != 0 {
        return None;
    }

    Some(chacha20_xor(key, 1, nonce, ct))
}

// ---------------------------------------------------------------------------
// WireGuard / AmneziaWG Noise_IKpsk2 Handshake
// ---------------------------------------------------------------------------

pub struct WgInitiationState {
    pub sender_index: u32,
    pub client_private: [u8; 32],
    pub ephemeral_private: [u8; 32],
    pub chaining_key: [u8; 32],
    pub hash: [u8; 32],
}

fn current_tai64n() -> [u8; 12] {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = 0x4000_0000_0000_0000u64.wrapping_add(dur.as_secs());
    let nanos = dur.subsec_nanos();
    let mut out = [0u8; 12];
    out[..8].copy_from_slice(&secs.to_be_bytes());
    out[8..12].copy_from_slice(&nanos.to_be_bytes());
    out
}

/// Build a WireGuard (or AWG when `s1_pad > 0` or `h1_type != 1`) Noise_IKpsk2 handshake initiation.
/// When `h1_type == 1` and `reserved != [0, 0, 0]`, computes `mac1` over `[1, 0, 0, 0, ...]` first
/// per WireGuard/Cloudflare WARP spec and embeds `reserved` (`client_id`) into `[1..4]` afterwards.
pub fn build_wg_handshake_initiation(
    client_priv: &[u8; 32],
    peer_pub: &[u8; 32],
    sender_index: u32,
    h1_type: u32,
    s1_pad: usize,
    reserved: [u8; 3],
) -> (Vec<u8>, WgInitiationState) {
    let client_secret = StaticSecret::from(*client_priv);
    let client_pub = PublicKey::from(&client_secret);

    let mut eph_raw = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut eph_raw);
    let eph_secret = StaticSecret::from(eph_raw);
    let eph_pub = PublicKey::from(&eph_secret);

    let peer_key = PublicKey::from(*peer_pub);

    let mut ck = blake2s_256(WG_CONSTRUCTION);
    let mut h = blake2s_hash_two(&ck, WG_IDENTIFIER);
    h = blake2s_hash_two(&h, peer_pub);

    // Ephemeral key
    let eph_bytes = eph_pub.as_bytes();
    h = blake2s_hash_two(&h, eph_bytes);
    ck = wg_kdf1(&ck, eph_bytes);

    // es = DH(E_i, S_r)
    let es = eph_secret.diffie_hellman(&peer_key);
    let (next_ck, k1) = wg_kdf2(&ck, es.as_bytes());
    ck = next_ck;

    let zero_nonce = [0u8; 12];
    let encrypted_static = chacha20_poly1305_seal(&k1, &zero_nonce, &h, client_pub.as_bytes());
    h = blake2s_hash_two(&h, &encrypted_static);

    // ss = DH(S_i, S_r)
    let ss = client_secret.diffie_hellman(&peer_key);
    let (next_ck, k2) = wg_kdf2(&ck, ss.as_bytes());
    ck = next_ck;

    let tai = current_tai64n();
    let encrypted_ts = chacha20_poly1305_seal(&k2, &zero_nonce, &h, &tai);
    h = blake2s_hash_two(&h, &encrypted_ts);

    // Core 148-byte WireGuard Handshake Initiation.
    // mac1 must be computed before patching Cloudflare WARP reserved[1..4] bytes.
    let header = h1_type.to_le_bytes();
    let mut body = Vec::with_capacity(148);
    body.extend_from_slice(&header);
    body.extend_from_slice(&sender_index.to_le_bytes());
    body.extend_from_slice(eph_bytes);
    body.extend_from_slice(&encrypted_static);
    body.extend_from_slice(&encrypted_ts);

    let mac1_key = blake2s_hash_two(WG_MAC1_LABEL, peer_pub);
    let mac1 = blake2s_mac128(&mac1_key, &body);
    body.extend_from_slice(&mac1);
    body.extend_from_slice(&[0u8; 16]); // mac2
    if h1_type == 1 && reserved != [0, 0, 0] {
        body[1..4].copy_from_slice(&reserved);
    }

    let packet = if s1_pad > 0 {
        let mut padded = vec![0u8; s1_pad + body.len()];
        rand::thread_rng().fill_bytes(&mut padded[..s1_pad]);
        padded[s1_pad..].copy_from_slice(&body);
        padded
    } else {
        body
    };

    let state = WgInitiationState {
        sender_index,
        client_private: *client_priv,
        ephemeral_private: eph_secret.to_bytes(),
        chaining_key: ck,
        hash: h,
    };
    (packet, state)
}

/// Cryptographically verify a WireGuard/AWG Type-2 Handshake Response packet against initiation state.
pub fn verify_wg_handshake_response(
    packet: &[u8],
    state: &WgInitiationState,
    expected_h2: u32,
    expected_s2: usize,
) -> bool {
    if packet.len() != expected_s2 + 92 {
        return false;
    }
    let body = &packet[expected_s2..];
    let type_ok = if expected_h2 == 2 {
        body[0] == 2
    } else {
        u32::from_le_bytes([body[0], body[1], body[2], body[3]]) == expected_h2
    };
    if !type_ok {
        return false;
    }
    let receiver_idx = u32::from_le_bytes([body[8], body[9], body[10], body[11]]);
    if receiver_idx != state.sender_index {
        return false;
    }

    let mut re_bytes = [0u8; 32];
    re_bytes.copy_from_slice(&body[12..44]);
    let re_pub = PublicKey::from(re_bytes);
    let encrypted_nothing = &body[44..60];

    let h = blake2s_hash_two(&state.hash, &re_bytes);
    let mut ck = wg_kdf1(&state.chaining_key, &re_bytes);

    let eph_secret = StaticSecret::from(state.ephemeral_private);
    let ee = eph_secret.diffie_hellman(&re_pub);
    ck = wg_kdf1(&ck, ee.as_bytes());

    let client_secret = StaticSecret::from(state.client_private);
    let se = client_secret.diffie_hellman(&re_pub);
    ck = wg_kdf1(&ck, se.as_bytes());

    let psk = [0u8; 32];
    let (_next_ck, tau, k) = wg_kdf3(&ck, &psk);
    let h = blake2s_hash_two(&h, &tau);

    matches!(
        chacha20_poly1305_open(&k, &[0u8; 12], &h, encrypted_nothing),
        Some(pt) if pt.is_empty()
    )
}

/// Parse an AWG CPS template string (`<b 0x...>`, `<r N>`, `<c>`, `<t>`) into raw packet bytes.
pub fn parse_awg_cps_packet(spec: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = spec.trim();
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        let Some(close) = rest.find('>') else {
            break;
        };
        let tag = rest[..close].trim();
        rest = &rest[close + 1..];

        if let Some(hex_raw) = tag.strip_prefix("b ").map(str::trim) {
            let hex = hex_raw
                .strip_prefix("0x")
                .or_else(|| hex_raw.strip_prefix("0X"))
                .unwrap_or(hex_raw);
            let bytes: Vec<u8> = hex
                .as_bytes()
                .as_chunks::<2>()
                .0
                .iter()
                .filter_map(|pair| std::str::from_utf8(pair).ok())
                .filter_map(|s| u8::from_str_radix(s, 16).ok())
                .collect();
            out.extend_from_slice(&bytes);
        } else if let Some(len_raw) = tag.strip_prefix("r ").map(str::trim) {
            let n = len_raw.parse::<usize>().unwrap_or(0).min(1280);
            if n > 0 {
                let start = out.len();
                out.resize(start + n, 0);
                rand::thread_rng().fill_bytes(&mut out[start..start + n]);
            }
        } else if tag == "t" {
            let secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as u32;
            out.extend_from_slice(&secs.to_be_bytes());
        } else if tag == "c" {
            let mut cnt = [0u8; 4];
            rand::thread_rng().fill_bytes(&mut cnt);
            out.extend_from_slice(&cnt);
        }
    }
    out
}

/// Generate AWG random junk packets within `[jmin, jmax]` bounds.
pub fn build_awg_junk_packets(jc: usize, jmin: usize, jmax: usize) -> Vec<Vec<u8>> {
    let lo = jmin.min(jmax).clamp(16, 1280);
    let hi = jmax.max(lo).clamp(lo, 1280);
    let count = jc.min(32);
    let mut rng = rand::thread_rng();
    let mut packets = Vec::with_capacity(count);
    for _ in 0..count {
        let len = if lo == hi {
            lo
        } else {
            lo + (rng.next_u32() as usize % (hi - lo + 1))
        };
        let mut pkt = vec![0u8; len];
        rng.fill_bytes(&mut pkt);
        packets.push(pkt);
    }
    packets
}

// ---------------------------------------------------------------------------
// TLS 1.3 ClientHello & QUIC v1 Initial Probes (RFC 8446 / 9000 / 9001)
// ---------------------------------------------------------------------------

/// Build a TLS 1.3 + TLS 1.2 ClientHello record with configurable ALPN list.
pub fn build_tls13_client_hello(sni: &str, alpn: &[&str]) -> Vec<u8> {
    let mut random = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut random);
    let mut session_id = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut session_id);
    let mut raw_secret = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut raw_secret);
    let secret = StaticSecret::from(raw_secret);
    let pub_key = PublicKey::from(&secret);

    let hs_body = build_tls13_client_hello_handshake_bytes(
        sni,
        alpn,
        &random,
        &session_id,
        pub_key.as_bytes(),
    );

    let mut record = Vec::with_capacity(5 + hs_body.len());
    record.extend_from_slice(&[0x16, 0x03, 0x01]);
    record.extend_from_slice(&(hs_body.len() as u16).to_be_bytes());
    record.extend_from_slice(&hs_body);
    record
}

fn build_tls13_client_hello_handshake_bytes(
    sni: &str,
    alpn: &[&str],
    random: &[u8; 32],
    session_id: &[u8],
    x25519_pub: &[u8; 32],
) -> Vec<u8> {
    let sni_bytes = sni.as_bytes();
    let mut exts = Vec::with_capacity(256 + sni_bytes.len());

    if !sni_bytes.is_empty() {
        let sni_ext_len = 5 + sni_bytes.len();
        exts.extend_from_slice(&[0x00, 0x00]);
        exts.extend_from_slice(&(sni_ext_len as u16).to_be_bytes());
        exts.extend_from_slice(&((3 + sni_bytes.len()) as u16).to_be_bytes());
        exts.push(0x00);
        exts.extend_from_slice(&(sni_bytes.len() as u16).to_be_bytes());
        exts.extend_from_slice(sni_bytes);
    }

    // 0x000a: supported_groups (x25519, secp256r1)
    exts.extend_from_slice(&[0x00, 0x0a, 0x00, 0x06, 0x00, 0x04, 0x00, 0x1d, 0x00, 0x17]);

    if !alpn.is_empty() {
        let mut proto_list = Vec::new();
        for proto in alpn {
            let pb = proto.as_bytes();
            if !pb.is_empty() && pb.len() < 255 {
                proto_list.push(pb.len() as u8);
                proto_list.extend_from_slice(pb);
            }
        }
        if !proto_list.is_empty() {
            exts.extend_from_slice(&[0x00, 0x10]);
            exts.extend_from_slice(&((proto_list.len() + 2) as u16).to_be_bytes());
            exts.extend_from_slice(&(proto_list.len() as u16).to_be_bytes());
            exts.extend_from_slice(&proto_list);
        }
    }

    // 0x000d: signature_algorithms
    exts.extend_from_slice(&[
        0x00, 0x0d, 0x00, 0x0e, 0x00, 0x0c, 0x04, 0x03, 0x08, 0x04, 0x04, 0x01, 0x05, 0x03, 0x08,
        0x05, 0x05, 0x01,
    ]);
    // 0x002b: supported_versions (TLS 1.3 + TLS 1.2)
    exts.extend_from_slice(&[0x00, 0x2b, 0x00, 0x05, 0x04, 0x03, 0x04, 0x03, 0x03]);
    // 0x002d: psk_key_exchange_modes
    exts.extend_from_slice(&[0x00, 0x2d, 0x00, 0x02, 0x01, 0x01]);
    // 0x0033: key_share (x25519)
    exts.extend_from_slice(&[0x00, 0x33, 0x00, 0x26, 0x00, 0x24, 0x00, 0x1d, 0x00, 0x20]);
    exts.extend_from_slice(x25519_pub);

    let mut body = Vec::with_capacity(96 + exts.len());
    body.extend_from_slice(&[0x03, 0x03]);
    body.extend_from_slice(random);
    body.push(session_id.len() as u8);
    body.extend_from_slice(session_id);
    let ciphers: &[u8] = &[
        0x13, 0x01, 0x13, 0x02, 0x13, 0x03, 0xc0, 0x2b, 0xc0, 0x2f, 0xc0, 0x2c, 0xc0, 0x30,
    ];
    body.extend_from_slice(&(ciphers.len() as u16).to_be_bytes());
    body.extend_from_slice(ciphers);
    body.extend_from_slice(&[0x01, 0x00]);
    body.extend_from_slice(&(exts.len() as u16).to_be_bytes());
    body.extend_from_slice(&exts);

    let hs_len = body.len();
    let mut handshake = Vec::with_capacity(4 + hs_len);
    handshake.push(0x01);
    handshake.push(((hs_len >> 16) & 0xff) as u8);
    handshake.push(((hs_len >> 8) & 0xff) as u8);
    handshake.push((hs_len & 0xff) as u8);
    handshake.extend_from_slice(&body);
    handshake
}

pub fn is_valid_tls_server_hello(buf: &[u8]) -> bool {
    buf.len() >= 44 && buf[0] == 0x16 && buf[5] == 0x02
}

// ---------------------------------------------------------------------------
// Minimal Pure-Rust AES-128-GCM + HKDF-SHA256 for QUIC v1 Initial (RFC 9001)
// ---------------------------------------------------------------------------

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

#[inline]
fn xtime(x: u8) -> u8 {
    (x << 1) ^ (((x >> 7) & 1) * 0x1b)
}

fn aes128_key_schedule(key: &[u8; 16]) -> [[u8; 16]; 11] {
    const RCON: [u8; 10] = [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1b, 0x36];
    let mut rk = [[0u8; 16]; 11];
    rk[0] = *key;
    for round in 1..=10 {
        let prev = rk[round - 1];
        let mut next = [0u8; 16];
        next[0] = prev[0] ^ AES_SBOX[prev[13] as usize] ^ RCON[round - 1];
        next[1] = prev[1] ^ AES_SBOX[prev[14] as usize];
        next[2] = prev[2] ^ AES_SBOX[prev[15] as usize];
        next[3] = prev[3] ^ AES_SBOX[prev[12] as usize];
        for i in 4..16 {
            next[i] = prev[i] ^ next[i - 4];
        }
        rk[round] = next;
    }
    rk
}

fn aes128_encrypt_block(rk: &[[u8; 16]; 11], input: &[u8; 16]) -> [u8; 16] {
    let mut s = *input;
    for i in 0..16 {
        s[i] ^= rk[0][i];
    }
    for (round_idx, key) in rk[1..=10].iter().enumerate() {
        for b in &mut s {
            *b = AES_SBOX[*b as usize];
        }
        // ShiftRows (column-major)
        let r1 = [s[5], s[9], s[13], s[1]];
        s[1] = r1[0];
        s[5] = r1[1];
        s[9] = r1[2];
        s[13] = r1[3];
        let r2 = [s[10], s[14], s[2], s[6]];
        s[2] = r2[0];
        s[6] = r2[1];
        s[10] = r2[2];
        s[14] = r2[3];
        let r3 = [s[15], s[3], s[7], s[11]];
        s[3] = r3[0];
        s[7] = r3[1];
        s[11] = r3[2];
        s[15] = r3[3];

        if round_idx < 9 {
            for col in 0..4 {
                let c = col * 4;
                let a = s[c];
                let b = s[c + 1];
                let d = s[c + 2];
                let e = s[c + 3];
                let t = a ^ b ^ d ^ e;
                s[c] ^= t ^ xtime(a ^ b);
                s[c + 1] ^= t ^ xtime(b ^ d);
                s[c + 2] ^= t ^ xtime(d ^ e);
                s[c + 3] ^= t ^ xtime(e ^ a);
            }
        }
        for i in 0..16 {
            s[i] ^= key[i];
        }
    }
    s
}

fn ghash_mul(x: &[u8; 16], y: &[u8; 16]) -> [u8; 16] {
    let mut z = 0u128;
    let mut v = u128::from_be_bytes(*y);
    let xb = u128::from_be_bytes(*x);
    for i in 0..128 {
        if (xb >> (127 - i)) & 1 != 0 {
            z ^= v;
        }
        let lsb = v & 1;
        v >>= 1;
        if lsb != 0 {
            v ^= 0xE100_0000_0000_0000_0000_0000_0000_0000u128;
        }
    }
    z.to_be_bytes()
}

fn ghash(h: &[u8; 16], aad: &[u8], ct: &[u8]) -> [u8; 16] {
    let mut y = [0u8; 16];
    let mut feed_blocks = |data: &[u8]| {
        for chunk in data.chunks(16) {
            for (i, &b) in chunk.iter().enumerate() {
                y[i] ^= b;
            }
            y = ghash_mul(&y, h);
        }
    };
    feed_blocks(aad);
    feed_blocks(ct);
    let mut len_block = [0u8; 16];
    len_block[..8].copy_from_slice(&((aad.len() as u64) * 8).to_be_bytes());
    len_block[8..16].copy_from_slice(&((ct.len() as u64) * 8).to_be_bytes());
    for i in 0..16 {
        y[i] ^= len_block[i];
    }
    ghash_mul(&y, h)
}

fn aes128_gcm_seal(key: &[u8; 16], nonce: &[u8; 12], aad: &[u8], pt: &[u8]) -> Vec<u8> {
    let rk = aes128_key_schedule(key);
    let h = aes128_encrypt_block(&rk, &[0u8; 16]);

    let mut j0 = [0u8; 16];
    j0[..12].copy_from_slice(nonce);
    j0[15] = 1;

    let mut ct = Vec::with_capacity(pt.len() + 16);
    let mut ctr = 2u32;
    for chunk in pt.chunks(16) {
        let mut cb = j0;
        cb[12..16].copy_from_slice(&ctr.to_be_bytes());
        ctr = ctr.wrapping_add(1);
        let mask = aes128_encrypt_block(&rk, &cb);
        for (i, &b) in chunk.iter().enumerate() {
            ct.push(b ^ mask[i]);
        }
    }

    let s = ghash(&h, aad, &ct);
    let tag_mask = aes128_encrypt_block(&rk, &j0);
    for i in 0..16 {
        ct.push(s[i] ^ tag_mask[i]);
    }
    ct
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut k_pad = [0u8; 64];
    if key.len() > 64 {
        let digest = Sha256::digest(key);
        k_pad[..32].copy_from_slice(&digest);
    } else {
        k_pad[..key.len()].copy_from_slice(key);
    }
    let mut i_key = [0u8; 64];
    let mut o_key = [0u8; 64];
    for i in 0..64 {
        i_key[i] = k_pad[i] ^ 0x36;
        o_key[i] = k_pad[i] ^ 0x5c;
    }
    let mut inner = Sha256::new();
    inner.update(i_key);
    inner.update(data);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(o_key);
    outer.update(inner_digest);
    let res = outer.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&res);
    out
}

fn hkdf_expand_label_sha256(prk: &[u8; 32], label: &[u8], out_len: usize) -> Vec<u8> {
    let mut info = Vec::with_capacity(4 + 6 + label.len());
    info.extend_from_slice(&(out_len as u16).to_be_bytes());
    let full_label_len = 6 + label.len();
    info.push(full_label_len as u8);
    info.extend_from_slice(b"tls13 ");
    info.extend_from_slice(label);
    info.push(0); // context = ""

    let mut okm = Vec::with_capacity(out_len + 32);
    let mut prev: Vec<u8> = Vec::new();
    let mut counter = 1u8;
    while okm.len() < out_len {
        let mut t_in = Vec::with_capacity(prev.len() + info.len() + 1);
        t_in.extend_from_slice(&prev);
        t_in.extend_from_slice(&info);
        t_in.push(counter);
        let blk = hmac_sha256(prk, &t_in);
        prev = blk.to_vec();
        okm.extend_from_slice(&blk);
        counter = counter.wrapping_add(1);
    }
    okm.truncate(out_len);
    okm
}

/// Build an encrypted RFC 9000/9001 QUIC v1 Initial packet >= 1200 bytes carrying a TLS 1.3 ClientHello (h3).
pub fn build_quic_initial_probe(sni: &str) -> Vec<u8> {
    const QUIC_V1_INITIAL_SALT: [u8; 20] = [
        0x38, 0x76, 0x2c, 0xf7, 0xf5, 0x59, 0x34, 0xb3, 0x4d, 0x17, 0x9a, 0xe6, 0xa4, 0xc8, 0x0c,
        0xad, 0xcc, 0xbb, 0x7f, 0x0a,
    ];
    let mut dcid = [0u8; 8];
    let mut scid = [0u8; 8];
    let mut random = [0u8; 32];
    let mut raw_secret = [0u8; 32];
    let mut rng = rand::thread_rng();
    rng.fill_bytes(&mut dcid);
    rng.fill_bytes(&mut scid);
    rng.fill_bytes(&mut random);
    rng.fill_bytes(&mut raw_secret);

    let secret = StaticSecret::from(raw_secret);
    let pub_key = PublicKey::from(&secret);
    let ch =
        build_tls13_client_hello_handshake_bytes(sni, &["h3"], &random, &[], pub_key.as_bytes());

    let initial_secret = hmac_sha256(&QUIC_V1_INITIAL_SALT, &dcid);
    let client_in_vec = hkdf_expand_label_sha256(&initial_secret, b"client in", 32);
    let mut client_in = [0u8; 32];
    client_in.copy_from_slice(&client_in_vec);

    let key_vec = hkdf_expand_label_sha256(&client_in, b"quic key", 16);
    let iv_vec = hkdf_expand_label_sha256(&client_in, b"quic iv", 12);
    let hp_vec = hkdf_expand_label_sha256(&client_in, b"quic hp", 16);
    let mut key = [0u8; 16];
    let mut iv = [0u8; 12];
    let mut hp = [0u8; 16];
    key.copy_from_slice(&key_vec);
    iv.copy_from_slice(&iv_vec);
    hp.copy_from_slice(&hp_vec);

    // CRYPTO frame: type=0x06, offset=0x00, 2-byte QUIC varint length (0x4000 | len)
    let mut plaintext = Vec::with_capacity(1180);
    plaintext.push(0x06);
    plaintext.push(0x00);
    let ch_len = ch.len() as u16;
    plaintext.extend_from_slice(&(0x4000u16 | ch_len).to_be_bytes());
    plaintext.extend_from_slice(&ch);

    // Long Header size before payload: 1 + 4 + 1 + 8 + 1 + 8 + 1 + 2 + 2 (pn) = 28 bytes.
    // AEAD tag adds 16 bytes -> pad plaintext so total packet >= 1200 bytes.
    let min_pt_len = 1200usize.saturating_sub(28 + 16);
    if plaintext.len() < min_pt_len {
        plaintext.resize(min_pt_len, 0); // PADDING frames (0x00)
    }

    let pn_len = 2usize;
    let payload_len = pn_len + plaintext.len() + 16;
    let mut header = Vec::with_capacity(28);
    header.push(0xC0 | ((pn_len - 1) as u8)); // Long Header, Fixed Bit, Initial, 2B PN
    header.extend_from_slice(&0x0000_0001u32.to_be_bytes()); // QUIC v1
    header.push(dcid.len() as u8);
    header.extend_from_slice(&dcid);
    header.push(scid.len() as u8);
    header.extend_from_slice(&scid);
    header.push(0x00); // Token length = 0
    header.extend_from_slice(&(0x4000u16 | (payload_len as u16)).to_be_bytes());
    let pn_offset = header.len();
    header.extend_from_slice(&[0x00, 0x00]); // Packet number = 0 (2 bytes)

    let sealed = aes128_gcm_seal(&key, &iv, &header, &plaintext);

    let mut packet = Vec::with_capacity(header.len() + sealed.len());
    packet.extend_from_slice(&header);
    packet.extend_from_slice(&sealed);

    // Header protection (RFC 9001 Section 5.4): sample starts 4 bytes after pn_offset
    let sample_offset = pn_offset + 4;
    let mut sample = [0u8; 16];
    sample.copy_from_slice(&packet[sample_offset..sample_offset + 16]);
    let hp_rk = aes128_key_schedule(&hp);
    let mask = aes128_encrypt_block(&hp_rk, &sample);
    packet[0] ^= mask[0] & 0x0f;
    for i in 0..pn_len {
        packet[pn_offset + i] ^= mask[1 + i];
    }
    packet
}

pub fn is_valid_quic_response(buf: &[u8]) -> bool {
    if buf.len() < 7 {
        return false;
    }
    if (buf[0] & 0x80) != 0 {
        let ver = u32::from_be_bytes([buf[1], buf[2], buf[3], buf[4]]);
        return ver == 0 || ver == 0x0000_0001;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn from_hex(s: &str) -> Vec<u8> {
        let clean: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        clean
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap())
            .collect()
    }

    #[test]
    fn blake2s_rfc7693_test_vectors() {
        assert_eq!(
            to_hex(&blake2s_256(b"")),
            "69217a3079908094e11121d042354a7c1f55b6482ca1a51e1b250dfd1ed0eef9"
        );
        assert_eq!(
            to_hex(&blake2s_256(b"abc")),
            "508c5e8c327c14e2e1a72ba34eeb452f37458b209ed63a294d999b4c86675982"
        );
        // Keyed BLAKE2s-128 sanity check (different from unkeyed and deterministic)
        let k = b"test-mac-key";
        let m1 = blake2s_mac128(k, b"payload");
        let m2 = blake2s_mac128(k, b"payload");
        let m3 = blake2s_mac128(k, b"other");
        assert_eq!(m1, m2);
        assert_ne!(m1, m3);
    }

    #[test]
    fn chacha20_poly1305_rfc8439_section_2_8_2_vector() {
        let key: [u8; 32] =
            from_hex("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f")
                .try_into()
                .unwrap();
        let nonce: [u8; 12] = from_hex("070000004041424344454647").try_into().unwrap();
        let aad = from_hex("50515253c0c1c2c3c4c5c6c7");
        let pt = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
        let expected_ct = from_hex(
            "d31a8d34648e60db7b86afbc53ef7ec2a4aded51296e08fea9e2b5a736ee62d6\
             3dbea45e8ca9671282fafb69da92728b1a71de0a9e060b2905d6a5b67ecd3b36\
             92ddbd7f2d778b8c9803aee328091b58fab324e4fad675945585808b4831d7bc\
             3ff4def08e4b7a9de576d26586cec64b6116",
        );
        let expected_tag = from_hex("1ae10b594f09e26a7e902ecbd0600691");

        let sealed = chacha20_poly1305_seal(&key, &nonce, &aad, pt);
        assert_eq!(&sealed[..pt.len()], expected_ct.as_slice());
        assert_eq!(&sealed[pt.len()..], expected_tag.as_slice());

        let opened = chacha20_poly1305_open(&key, &nonce, &aad, &sealed).unwrap();
        assert_eq!(opened, pt);

        // Tamper ciphertext -> authentication must fail
        let mut tampered = sealed;
        tampered[0] ^= 0x01;
        assert!(chacha20_poly1305_open(&key, &nonce, &aad, &tampered).is_none());
    }

    fn build_mock_wg_response(
        initiation: &[u8],
        responder_priv: &[u8; 32],
        h1_type: u32,
        s1_pad: usize,
        h2_type: u32,
        s2_pad: usize,
    ) -> Vec<u8> {
        let body = &initiation[s1_pad..];
        assert_eq!(body.len(), 148);
        assert_eq!(
            u32::from_le_bytes([body[0], body[1], body[2], body[3]]),
            h1_type
        );
        let peer_sender_idx = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);

        let resp_secret = StaticSecret::from(*responder_priv);
        let resp_pub = PublicKey::from(&resp_secret);

        let mut ck = blake2s_256(WG_CONSTRUCTION);
        let mut h = blake2s_hash_two(&ck, WG_IDENTIFIER);
        h = blake2s_hash_two(&h, resp_pub.as_bytes());

        let e_i: [u8; 32] = body[8..40].try_into().unwrap();
        let e_i_pub = PublicKey::from(e_i);
        h = blake2s_hash_two(&h, &e_i);
        ck = wg_kdf1(&ck, &e_i);

        let es = resp_secret.diffie_hellman(&e_i_pub);
        let (next_ck, k1) = wg_kdf2(&ck, es.as_bytes());
        ck = next_ck;

        let s_i = chacha20_poly1305_open(&k1, &[0u8; 12], &h, &body[40..88]).unwrap();
        h = blake2s_hash_two(&h, &body[40..88]);
        let s_i_arr: [u8; 32] = s_i.try_into().unwrap();
        let s_i_pub = PublicKey::from(s_i_arr);

        let ss = resp_secret.diffie_hellman(&s_i_pub);
        let (next_ck, k2) = wg_kdf2(&ck, ss.as_bytes());
        ck = next_ck;

        let ts = chacha20_poly1305_open(&k2, &[0u8; 12], &h, &body[88..116]).unwrap();
        assert_eq!(ts.len(), 12);
        h = blake2s_hash_two(&h, &body[88..116]);

        let mac1_key = blake2s_hash_two(WG_MAC1_LABEL, resp_pub.as_bytes());
        assert_eq!(blake2s_mac128(&mac1_key, &body[..116]), body[116..132]);

        let mut re_raw = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut re_raw);
        let re_secret = StaticSecret::from(re_raw);
        let re_pub = PublicKey::from(&re_secret);

        h = blake2s_hash_two(&h, re_pub.as_bytes());
        ck = wg_kdf1(&ck, re_pub.as_bytes());

        let ee = re_secret.diffie_hellman(&e_i_pub);
        ck = wg_kdf1(&ck, ee.as_bytes());

        let se = re_secret.diffie_hellman(&s_i_pub);
        ck = wg_kdf1(&ck, se.as_bytes());

        let (_ck, tau, k3) = wg_kdf3(&ck, &[0u8; 32]);
        h = blake2s_hash_two(&h, &tau);
        let enc_nothing = chacha20_poly1305_seal(&k3, &[0u8; 12], &h, &[]);

        let mut resp = Vec::with_capacity(s2_pad + 92);
        resp.resize(s2_pad, 0x5A);
        resp.extend_from_slice(&h2_type.to_le_bytes());
        resp.extend_from_slice(&0xCAFE_BABEu32.to_le_bytes());
        resp.extend_from_slice(&peer_sender_idx.to_le_bytes());
        resp.extend_from_slice(re_pub.as_bytes());
        resp.extend_from_slice(&enc_nothing);
        let mac1 = blake2s_mac128(&blake2s_hash_two(WG_MAC1_LABEL, &s_i_arr), &resp[s2_pad..]);
        resp.extend_from_slice(&mac1);
        resp.extend_from_slice(&[0u8; 16]);
        resp
    }

    #[test]
    fn wg_and_awg_noise_handshake_roundtrip_and_tamper_rejection() {
        let client_priv = [0x11u8; 32];
        let resp_priv = [0x22u8; 32];
        let resp_pub = PublicKey::from(&StaticSecret::from(resp_priv)).to_bytes();

        // Standard WireGuard (H1=1, H2=2, S1=0, S2=0)
        let (init, state) =
            build_wg_handshake_initiation(&client_priv, &resp_pub, 0x1234_5678, 1, 0, [0, 0, 0]);
        assert_eq!(init.len(), 148);
        let resp = build_mock_wg_response(&init, &resp_priv, 1, 0, 2, 0);
        assert!(verify_wg_handshake_response(&resp, &state, 2, 0));

        // Wrong receiver_index -> reject
        let mut bad_idx = resp.clone();
        bad_idx[8] ^= 0xff;
        assert!(!verify_wg_handshake_response(&bad_idx, &state, 2, 0));

        // Wrong responder key (valid response from another keypair) -> AEAD verification fails
        let other_priv = [0x33u8; 32];
        let other_pub = PublicKey::from(&StaticSecret::from(other_priv)).to_bytes();
        let (init_other, _other_state) =
            build_wg_handshake_initiation(&client_priv, &other_pub, 0x1234_5678, 1, 0, [0, 0, 0]);
        let wrong_resp = build_mock_wg_response(&init_other, &other_priv, 1, 0, 2, 0);
        assert!(!verify_wg_handshake_response(&wrong_resp, &state, 2, 0));

        // AmneziaWG (custom H1/H2 and padding S1=16, S2=12)
        let (awg_init, awg_state) = build_wg_handshake_initiation(
            &client_priv,
            &resp_pub,
            0x9988_7766,
            1001,
            16,
            [0, 0, 0],
        );
        assert_eq!(awg_init.len(), 164);
        let awg_resp = build_mock_wg_response(&awg_init, &resp_priv, 1001, 16, 2002, 12);
        assert!(verify_wg_handshake_response(
            &awg_resp, &awg_state, 2002, 12
        ));
        assert!(!verify_wg_handshake_response(&awg_resp, &awg_state, 2, 12));

        // Cloudflare WARP reserved bytes (`client_id`) embedded in [1..4] AFTER computing mac1
        // over `[1, 0, 0, 0, ...]` (Cloudflare WARP / wireguard-go / sing-box spec).
        let reserved = [0x12, 0x34, 0x56];
        let (warp_init, warp_state) =
            build_wg_handshake_initiation(&client_priv, &resp_pub, 0x5566_7788, 1, 0, reserved);
        assert_eq!(warp_init.len(), 148);
        assert_eq!(&warp_init[0..4], &[1, 0x12, 0x34, 0x56]);
        let mac1_key = blake2s_hash_two(WG_MAC1_LABEL, &resp_pub);
        let mut norm_for_mock = warp_init.clone();
        norm_for_mock[1..4].copy_from_slice(&[0, 0, 0]);
        assert_eq!(
            blake2s_mac128(&mac1_key, &norm_for_mock[..116]),
            warp_init[116..132]
        );
        // Response verification still works cleanly when initiation carried reserved bytes
        let warp_resp = build_mock_wg_response(&norm_for_mock, &resp_priv, 1, 0, 2, 0);
        assert!(verify_wg_handshake_response(&warp_resp, &warp_state, 2, 0));

        // Non-zero reserved[1..4] bytes in a standard Type-2 response must be accepted,
        // while wrong message type or tampered AEAD tag must still fail.
        let mut reserved_resp = warp_resp.clone();
        reserved_resp[1..4].copy_from_slice(&[0x11, 0x22, 0x33]);
        assert!(verify_wg_handshake_response(
            &reserved_resp,
            &warp_state,
            2,
            0
        ));

        let mut wrong_type_resp = reserved_resp.clone();
        wrong_type_resp[0] = 0x03;
        assert!(!verify_wg_handshake_response(
            &wrong_type_resp,
            &warp_state,
            2,
            0
        ));

        let mut bad_aead_resp = reserved_resp;
        // Tamper inside encrypted_nothing AEAD tag (bytes [44..60]); [76..92] is zero mac2.
        bad_aead_resp[50] ^= 0xFF;
        assert!(!verify_wg_handshake_response(
            &bad_aead_resp,
            &warp_state,
            2,
            0
        ));
    }

    #[test]
    fn cps_junk_quic_and_tls_probes_have_expected_shapes() {
        let cps = parse_awg_cps_packet("<b 0xc0000001><r 4><t><c>");
        assert_eq!(&cps[..4], &[0xc0, 0x00, 0x00, 0x01]);
        assert_eq!(cps.len(), 4 + 4 + 4 + 4);

        let junk = build_awg_junk_packets(3, 24, 32);
        assert_eq!(junk.len(), 3);
        assert!(junk.iter().all(|p| (24..=32).contains(&p.len())));

        let quic = build_quic_initial_probe("consumer-masque.cloudflareclient.com");
        assert!(quic.len() >= 1200);
        assert_eq!(&quic[1..5], &[0x00, 0x00, 0x00, 0x01]);
        assert!(is_valid_quic_response(&[0xc3, 0, 0, 0, 1, 0, 0]));
        assert!(!is_valid_quic_response(&[0x40, 1, 2, 3, 4, 5, 6]));

        let tls = build_tls13_client_hello("consumer-masque.cloudflareclient.com", &["h2"]);
        assert!(tls.len() > 100);
        assert_eq!(&tls[..3], &[0x16, 0x03, 0x01]);
        assert_eq!(tls[5], 0x01);

        let mut server_hello = vec![0u8; 44];
        server_hello[0] = 0x16;
        server_hello[5] = 0x02;
        assert!(is_valid_tls_server_hello(&server_hello));
        assert!(!is_valid_tls_server_hello(&[0x15, 0x03, 0x03, 0, 2, 2, 40]));
    }

    #[test]
    fn quic_v1_rfc9001_initial_keys_and_aes128_gcm_vector() {
        // RFC 9001 Appendix A.1
        let salt: [u8; 20] = from_hex("38762cf7f55934b34d179ae6a4c80cadccbb7f0a")
            .try_into()
            .unwrap();
        let dcid = from_hex("8394c8f03e515708");
        let initial_secret = hmac_sha256(&salt, &dcid);
        let client_in: [u8; 32] = hkdf_expand_label_sha256(&initial_secret, b"client in", 32)
            .try_into()
            .unwrap();
        assert_eq!(
            to_hex(&client_in),
            "c00cf151ca5be075ed0ebfb5c80323c42d6b7db67881289af4008f1f6c357aea"
        );
        assert_eq!(
            to_hex(&hkdf_expand_label_sha256(&client_in, b"quic key", 16)),
            "1f369613dd76d5467730efcbe3b1a22d"
        );
        assert_eq!(
            to_hex(&hkdf_expand_label_sha256(&client_in, b"quic iv", 12)),
            "fa044b2f42a3fd3b46fb255c"
        );
        assert_eq!(
            to_hex(&hkdf_expand_label_sha256(&client_in, b"quic hp", 16)),
            "9f50449e04a0e810283a1e9933adedd2"
        );

        // NIST SP 800-38D Test Case 4 (AES-128-GCM with AAD)
        let key: [u8; 16] = from_hex("feffe9928665731c6d6a8f9467308308")
            .try_into()
            .unwrap();
        let nonce: [u8; 12] = from_hex("cafebabefacedbaddecaf888").try_into().unwrap();
        let aad = from_hex("feedfacedeadbeeffeedfacedeadbeefabaddad2");
        let pt = from_hex(
            "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a72\
             1c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39",
        );
        let expected = from_hex(
            "42831ec2217774244b7221b784d0d49ce3aa212f2c02a4e035c17e2329aca12e\
             21d514b25466931c7d8f6a5aac84aa051ba30b396a0aac973d58e091\
             5bc94fbc3221a5db94fae95ae7121a47",
        );
        assert_eq!(aes128_gcm_seal(&key, &nonce, &aad, &pt), expected);
    }
}
