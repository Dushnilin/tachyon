//! Cross-client device enrollment, RFC 9449 DPoP API client, and offline
//! encrypted bundle (`TACHYON-BUNDLE-V1`) support for OpenWrt routers.
//!
//! Pure-Rust implementation with zero C dependencies and zero extra external
//! crates beyond `Cargo.lock`:
//! - HKDF-SHA256 (RFC 5869) over `sha2::Sha256`
//! - ChaCha20-Poly1305 AEAD (RFC 8439) with constant-time tag verification
//! - RFC 1951 / 1952 DEFLATE & gzip decompressor (8 MiB output cap)
//! - ECDSA P-256 (`p256::ecdsa`) + X25519 (`x25519_dalek`) + SPKI + `panel_fp`
//! - NAND-safe atomic persistence (`write_bytes_with_mode_if_changed`, `0600`)

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as B64_STD, URL_SAFE_NO_PAD as B64_URL};
use p256::elliptic_curve::ff::{Field as _, PrimeField as _};
use p256::elliptic_curve::group::Group as _;
use p256::elliptic_curve::ops::{LinearCombination as _, MulByGenerator as _, Reduce};
use p256::elliptic_curve::point::AffineCoordinates as _;
use p256::pkcs8::{
    DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey, LineEnding,
};
use p256::{FieldBytes, NistP256, ProjectivePoint, PublicKey, Scalar, SecretKey};
use rand::RngCore as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey as X25519PublicKey, StaticSecret as X25519StaticSecret};

use crate::config_gen;
use crate::core_mgr::{CoreManager, split_http_response_bytes};
use crate::crypto_gen;
use crate::platform;
use crate::store::{
    AppState, OutboundSource, ParsedProxyNode, RouterStoreData, RoutingSection, unix_now_secs,
};

pub const PROTOCOL_VERSION: u32 = 2;

pub const DELIVERY_HTTPS: &str = "https";
pub const DELIVERY_HTTPS_TG_FALLBACK: &str = "https_tg_fallback";
pub const DELIVERY_TG_ONLY: &str = "tg_only";

pub const OFFLINE_REQUEST_TTL_SECS: i64 = 1800;
pub const MAX_BUNDLE_DECOMPRESSED_BYTES: usize = 8 * 1024 * 1024;

const POP_ENROLL_DOMAIN: &[u8] = b"tachyon-enroll-pop-v1\n";
const POP_POLL_DOMAIN: &[u8] = b"tachyon-poll-pop-v1\n";
const BUNDLE_SIG_DOMAIN: &[u8] = b"tachyon-bundle-sig-v1\n";
const BUNDLE_HKDF_INFO: &[u8] = b"tachyon-device-bundle-v1";
const OFFLINE_ACK_DOMAIN: &[u8] = b"tachyon-offline-ack-v1\n";

// ============================================================================
// Pure-Rust Cryptographic Helpers (HKDF-SHA256, ChaCha20-Poly1305, Gzip/Deflate)
// ============================================================================

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut k_block = [0u8; 64];
    if key.len() > 64 {
        let hashed = Sha256::digest(key);
        k_block[..32].copy_from_slice(&hashed);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k_block[i];
        opad[i] ^= k_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let outer_hash = outer.finalize();

    let mut out = [0u8; 32];
    out.copy_from_slice(&outer_hash);
    out
}

pub fn hkdf_sha256_extract(salt: &[u8], ikm: &[u8]) -> [u8; 32] {
    let zeros = [0u8; 32];
    let eff_salt = if salt.is_empty() { &zeros[..] } else { salt };
    hmac_sha256(eff_salt, ikm)
}

pub fn hkdf_sha256_expand(prk: &[u8; 32], info: &[u8], okm: &mut [u8]) -> anyhow::Result<()> {
    if okm.is_empty() {
        return Ok(());
    }
    let blocks = okm.len().div_ceil(32);
    if blocks > 255 {
        anyhow::bail!("HKDF output length exceeds 255*32 bytes");
    }
    let mut prev: Vec<u8> = Vec::with_capacity(32);
    let mut offset = 0usize;
    for counter in 1..=blocks {
        let mut msg = Vec::with_capacity(prev.len() + info.len() + 1);
        msg.extend_from_slice(&prev);
        msg.extend_from_slice(info);
        msg.push(counter as u8);
        let t = hmac_sha256(prk, &msg);
        let take = (okm.len() - offset).min(32);
        okm[offset..offset + take].copy_from_slice(&t[..take]);
        offset += take;
        prev.clear();
        prev.extend_from_slice(&t);
    }
    Ok(())
}

pub fn hkdf_sha256(salt: &[u8], ikm: &[u8], info: &[u8], okm: &mut [u8]) -> anyhow::Result<()> {
    let prk = hkdf_sha256_extract(salt, ikm);
    hkdf_sha256_expand(&prk, info, okm)
}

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

fn poly1305_mac(key: &[u8; 32], msg: &[u8]) -> [u8; 16] {
    let r0 = (u32::from_le_bytes([key[0], key[1], key[2], key[3]])) & 0x3ff_ffff;
    let r1 = ((u32::from_le_bytes([key[3], key[4], key[5], key[6]])) >> 2) & 0x3ff_ff03;
    let r2 = ((u32::from_le_bytes([key[6], key[7], key[8], key[9]])) >> 4) & 0x3ff_c0ff;
    let r3 = ((u32::from_le_bytes([key[9], key[10], key[11], key[12]])) >> 6) & 0x3f0_3fff;
    let r4 = ((u32::from_le_bytes([key[12], key[13], key[14], key[15]])) >> 8) & 0x00f_ffff;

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

fn poly1305_aead_mac(otk: &[u8; 32], aad: &[u8], ciphertext: &[u8]) -> [u8; 16] {
    let aad_pad = (16 - (aad.len() % 16)) % 16;
    let ct_pad = (16 - (ciphertext.len() % 16)) % 16;
    let total = aad.len() + aad_pad + ciphertext.len() + ct_pad + 16;
    let mut mac_data = Vec::with_capacity(total);
    mac_data.extend_from_slice(aad);
    mac_data.resize(aad.len() + aad_pad, 0);
    mac_data.extend_from_slice(ciphertext);
    mac_data.resize(aad.len() + aad_pad + ciphertext.len() + ct_pad, 0);
    mac_data.extend_from_slice(&(aad.len() as u64).to_le_bytes());
    mac_data.extend_from_slice(&(ciphertext.len() as u64).to_le_bytes());
    poly1305_mac(otk, &mac_data)
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn chacha20_poly1305_encrypt(
    key: &[u8; 32],
    nonce: &[u8; 12],
    plaintext: &[u8],
    aad: &[u8],
) -> Vec<u8> {
    let otk_block = chacha20_block(key, 0, nonce);
    let mut otk = [0u8; 32];
    otk.copy_from_slice(&otk_block[..32]);
    let ct = chacha20_xor(key, 1, nonce, plaintext);
    let tag = poly1305_aead_mac(&otk, aad, &ct);
    let mut out = Vec::with_capacity(ct.len() + 16);
    out.extend_from_slice(&ct);
    out.extend_from_slice(&tag);
    out
}

pub fn chacha20_poly1305_decrypt(
    key: &[u8; 32],
    nonce: &[u8; 12],
    ciphertext_with_tag: &[u8],
    aad: &[u8],
) -> anyhow::Result<Vec<u8>> {
    if ciphertext_with_tag.len() < 16 {
        anyhow::bail!("ciphertext shorter than 16-byte tag");
    }
    let split = ciphertext_with_tag.len() - 16;
    let ct = &ciphertext_with_tag[..split];
    let recv_tag = &ciphertext_with_tag[split..];

    let otk_block = chacha20_block(key, 0, nonce);
    let mut otk = [0u8; 32];
    otk.copy_from_slice(&otk_block[..32]);
    let expected_tag = poly1305_aead_mac(&otk, aad, ct);

    let mut diff = 0u8;
    for i in 0..16 {
        diff |= expected_tag[i] ^ recv_tag[i];
    }
    if diff != 0 {
        anyhow::bail!("ChaCha20-Poly1305 authentication tag mismatch");
    }
    Ok(chacha20_xor(key, 1, nonce, ct))
}

// ============================================================================
// Pure-Rust RFC 1951 / 1952 DEFLATE & Gzip Decompressor (8 MiB Cap)
// ============================================================================

const fn build_crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            if (c & 1) != 0 {
                c = 0xEDB8_8320 ^ (c >> 1);
            } else {
                c >>= 1;
            }
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

static CRC32_TABLE: [u32; 256] = build_crc32_table();

pub fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        let idx = ((crc ^ u32::from(b)) & 0xFF) as usize;
        crc = CRC32_TABLE[idx] ^ (crc >> 8);
    }
    !crc
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bitbuf: u32,
    bitcnt: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos,
            bitbuf: 0,
            bitcnt: 0,
        }
    }

    fn read_bits(&mut self, n: u8) -> anyhow::Result<u32> {
        while self.bitcnt < n {
            if self.pos >= self.data.len() {
                anyhow::bail!("unexpected end of deflate stream");
            }
            self.bitbuf |= u32::from(self.data[self.pos]) << self.bitcnt;
            self.pos += 1;
            self.bitcnt += 8;
        }
        let val = self.bitbuf & ((1u32 << n) - 1);
        self.bitbuf >>= n;
        self.bitcnt -= n;
        Ok(val)
    }

    fn align_to_byte(&mut self) {
        let rewind_bytes = usize::from(self.bitcnt / 8);
        self.pos = self.pos.saturating_sub(rewind_bytes);
        self.bitbuf = 0;
        self.bitcnt = 0;
    }

    fn read_aligned_bytes(&mut self, n: usize) -> anyhow::Result<&'a [u8]> {
        self.align_to_byte();
        if self.pos + n > self.data.len() {
            anyhow::bail!("truncated stored deflate block");
        }
        let slice = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(slice)
    }

    fn read_aligned_u16_le(&mut self) -> anyhow::Result<u16> {
        let b = self.read_aligned_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
}

struct HuffTree {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl HuffTree {
    fn from_lengths(lengths: &[u8]) -> anyhow::Result<Self> {
        let mut counts = [0u16; 16];
        for &len in lengths {
            if usize::from(len) > 15 {
                anyhow::bail!("Huffman code length > 15");
            }
            counts[usize::from(len)] += 1;
        }
        if usize::from(counts[0]) == lengths.len() {
            return Ok(Self {
                counts,
                symbols: Vec::new(),
            });
        }
        let mut left: i32 = 1;
        for &c in counts.iter().skip(1) {
            left <<= 1;
            left -= i32::from(c);
            if left < 0 {
                anyhow::bail!("oversubscribed Huffman code lengths");
            }
        }
        let mut offsets = [0u16; 16];
        for len in 1..15 {
            offsets[len + 1] = offsets[len] + counts[len];
        }
        let total_assigned: usize = counts.iter().skip(1).map(|&c| usize::from(c)).sum();
        let mut symbols = vec![0u16; total_assigned];
        for (sym, &len) in lengths.iter().enumerate() {
            if len != 0 {
                let idx = usize::from(offsets[usize::from(len)]);
                offsets[usize::from(len)] += 1;
                if let Some(slot) = symbols.get_mut(idx) {
                    *slot = sym as u16;
                }
            }
        }
        Ok(Self { counts, symbols })
    }

    fn decode(&self, reader: &mut BitReader<'_>) -> anyhow::Result<u16> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..=15 {
            code |= reader.read_bits(1)? as i32;
            let count = i32::from(self.counts[len]);
            if code - count < first {
                let pos = usize::try_from(index + (code - first))
                    .map_err(|_| anyhow::anyhow!("invalid Huffman index"))?;
                return self
                    .symbols
                    .get(pos)
                    .copied()
                    .ok_or_else(|| anyhow::anyhow!("invalid Huffman symbol"));
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        anyhow::bail!("invalid Huffman code in deflate stream")
    }
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CODELEN_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

fn build_fixed_trees() -> anyhow::Result<(HuffTree, HuffTree)> {
    let mut lit_lengths = vec![0u8; 288];
    for len in &mut lit_lengths[..144] {
        *len = 8;
    }
    for len in &mut lit_lengths[144..256] {
        *len = 9;
    }
    for len in &mut lit_lengths[256..280] {
        *len = 7;
    }
    for len in &mut lit_lengths[280..288] {
        *len = 8;
    }
    let dist_lengths = vec![5u8; 32];
    Ok((
        HuffTree::from_lengths(&lit_lengths)?,
        HuffTree::from_lengths(&dist_lengths)?,
    ))
}

fn build_dynamic_trees(reader: &mut BitReader<'_>) -> anyhow::Result<(HuffTree, HuffTree)> {
    let hlit = (reader.read_bits(5)? as usize) + 257;
    let hdist = (reader.read_bits(5)? as usize) + 1;
    let hclen = (reader.read_bits(4)? as usize) + 4;
    if hlit > 286 || hdist > 30 {
        anyhow::bail!("invalid dynamic Huffman header counts");
    }

    let mut cl_lengths = [0u8; 19];
    for i in 0..hclen {
        cl_lengths[CODELEN_ORDER[i]] = reader.read_bits(3)? as u8;
    }
    let cl_tree = HuffTree::from_lengths(&cl_lengths)?;

    let total = hlit + hdist;
    let mut lengths = Vec::with_capacity(total);
    while lengths.len() < total {
        let sym = cl_tree.decode(reader)?;
        match sym {
            0..=15 => lengths.push(sym as u8),
            16 => {
                let prev = *lengths
                    .last()
                    .ok_or_else(|| anyhow::anyhow!("invalid code length repeat 16"))?;
                let repeat = (reader.read_bits(2)? as usize) + 3;
                if lengths.len() + repeat > total {
                    anyhow::bail!("dynamic code length repeat overflow");
                }
                lengths.resize(lengths.len() + repeat, prev);
            }
            17 => {
                let repeat = (reader.read_bits(3)? as usize) + 3;
                if lengths.len() + repeat > total {
                    anyhow::bail!("dynamic code length zero repeat 17 overflow");
                }
                lengths.resize(lengths.len() + repeat, 0);
            }
            18 => {
                let repeat = (reader.read_bits(7)? as usize) + 11;
                if lengths.len() + repeat > total {
                    anyhow::bail!("dynamic code length zero repeat 18 overflow");
                }
                lengths.resize(lengths.len() + repeat, 0);
            }
            _ => anyhow::bail!("invalid code length symbol"),
        }
    }

    Ok((
        HuffTree::from_lengths(&lengths[..hlit])?,
        HuffTree::from_lengths(&lengths[hlit..])?,
    ))
}

fn decode_huffman_block(
    reader: &mut BitReader<'_>,
    lit_tree: &HuffTree,
    dist_tree: &HuffTree,
    out: &mut Vec<u8>,
    max_bytes: usize,
) -> anyhow::Result<()> {
    loop {
        let sym = lit_tree.decode(reader)?;
        if sym < 256 {
            if out.len() >= max_bytes {
                anyhow::bail!("decompressed gzip payload exceeds safety limit");
            }
            out.push(sym as u8);
        } else if sym == 256 {
            return Ok(());
        } else {
            let lidx = usize::from(sym - 257);
            if lidx >= LEN_BASE.len() {
                anyhow::bail!("invalid deflate length symbol {sym}");
            }
            let len = usize::from(LEN_BASE[lidx]) + (reader.read_bits(LEN_EXTRA[lidx])? as usize);
            let dsym = dist_tree.decode(reader)? as usize;
            if dsym >= DIST_BASE.len() {
                anyhow::bail!("invalid deflate distance symbol {dsym}");
            }
            let dist =
                usize::from(DIST_BASE[dsym]) + (reader.read_bits(DIST_EXTRA[dsym])? as usize);
            if dist == 0 || dist > out.len() {
                anyhow::bail!("invalid deflate back-reference distance");
            }
            if out.len() + len > max_bytes {
                anyhow::bail!("decompressed gzip payload exceeds safety limit");
            }
            for _ in 0..len {
                let b = out[out.len() - dist];
                out.push(b);
            }
        }
    }
}

pub fn inflate_deflate_capped(
    deflate_bytes: &[u8],
    max_bytes: usize,
) -> anyhow::Result<(Vec<u8>, usize)> {
    let mut reader = BitReader::new(deflate_bytes, 0);
    let mut out = Vec::new();
    let mut fixed_cache: Option<(HuffTree, HuffTree)> = None;

    loop {
        let bfinal = reader.read_bits(1)?;
        let btype = reader.read_bits(2)?;
        match btype {
            0 => {
                let len = usize::from(reader.read_aligned_u16_le()?);
                let nlen = reader.read_aligned_u16_le()?;
                if (len as u16) != !nlen {
                    anyhow::bail!("corrupt stored deflate block length");
                }
                if out.len() + len > max_bytes {
                    anyhow::bail!("decompressed gzip payload exceeds safety limit");
                }
                let raw = reader.read_aligned_bytes(len)?;
                out.extend_from_slice(raw);
            }
            1 => {
                if fixed_cache.is_none() {
                    fixed_cache = Some(build_fixed_trees()?);
                }
                if let Some((ref lit, ref dist)) = fixed_cache {
                    decode_huffman_block(&mut reader, lit, dist, &mut out, max_bytes)?;
                }
            }
            2 => {
                let (lit, dist) = build_dynamic_trees(&mut reader)?;
                decode_huffman_block(&mut reader, &lit, &dist, &mut out, max_bytes)?;
            }
            _ => anyhow::bail!("invalid deflate block type"),
        }
        if bfinal == 1 {
            break;
        }
    }

    reader.align_to_byte();
    Ok((out, reader.pos))
}

pub fn gunzip_decompressed_capped(gzip_bytes: &[u8], max_bytes: usize) -> anyhow::Result<Vec<u8>> {
    if gzip_bytes.len() < 18 {
        anyhow::bail!("gzip payload too short");
    }
    if gzip_bytes[0] != 0x1f || gzip_bytes[1] != 0x8b || gzip_bytes[2] != 8 {
        anyhow::bail!("invalid gzip header magic or compression method");
    }
    let flg = gzip_bytes[3];
    if (flg & 0xE0) != 0 {
        anyhow::bail!("unsupported gzip header flags");
    }
    let mut pos = 10usize;
    if (flg & 0x04) != 0 {
        if pos + 2 > gzip_bytes.len() {
            anyhow::bail!("truncated gzip FEXTRA");
        }
        let xlen = usize::from(u16::from_le_bytes([gzip_bytes[pos], gzip_bytes[pos + 1]]));
        pos += 2 + xlen;
    }
    if (flg & 0x08) != 0 {
        while pos < gzip_bytes.len() && gzip_bytes[pos] != 0 {
            pos += 1;
        }
        pos += 1;
    }
    if (flg & 0x10) != 0 {
        while pos < gzip_bytes.len() && gzip_bytes[pos] != 0 {
            pos += 1;
        }
        pos += 1;
    }
    if (flg & 0x02) != 0 {
        pos += 2;
    }
    if pos + 8 > gzip_bytes.len() {
        anyhow::bail!("truncated gzip header or trailer");
    }
    let deflate_slice = &gzip_bytes[pos..gzip_bytes.len() - 8];
    let (plain, consumed) = inflate_deflate_capped(deflate_slice, max_bytes)?;
    let trailer_pos = pos + consumed;
    if trailer_pos + 8 != gzip_bytes.len() {
        anyhow::bail!("gzip trailer length mismatch");
    }
    let expected_crc = u32::from_le_bytes([
        gzip_bytes[trailer_pos],
        gzip_bytes[trailer_pos + 1],
        gzip_bytes[trailer_pos + 2],
        gzip_bytes[trailer_pos + 3],
    ]);
    let expected_isize = u32::from_le_bytes([
        gzip_bytes[trailer_pos + 4],
        gzip_bytes[trailer_pos + 5],
        gzip_bytes[trailer_pos + 6],
        gzip_bytes[trailer_pos + 7],
    ]);
    let actual_crc = crc32_ieee(&plain);
    if actual_crc != expected_crc {
        anyhow::bail!("gzip CRC32 mismatch");
    }
    if (plain.len() as u32) != expected_isize {
        anyhow::bail!("gzip ISIZE mismatch");
    }
    Ok(plain)
}

#[cfg(test)]
fn gzip_compress_stored(plain: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(plain.len() + 32);
    out.extend_from_slice(&[0x1f, 0x8b, 0x08, 0x00, 0, 0, 0, 0, 0x00, 0x03]);
    let mut offset = 0usize;
    loop {
        let remain = plain.len() - offset;
        let chunk_len = remain.min(65535);
        let is_final = offset + chunk_len >= plain.len();
        out.push(u8::from(is_final));
        let len16 = chunk_len as u16;
        out.extend_from_slice(&len16.to_le_bytes());
        out.extend_from_slice(&(!len16).to_le_bytes());
        out.extend_from_slice(&plain[offset..offset + chunk_len]);
        offset += chunk_len;
        if is_final {
            break;
        }
    }
    out.extend_from_slice(&crc32_ieee(plain).to_le_bytes());
    out.extend_from_slice(&(plain.len() as u32).to_le_bytes());
    out
}

// ============================================================================
// Wire Types, Local Router Persistence & Cryptographic Identity Helpers
// ============================================================================

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RouterDeviceEnrollState {
    pub sign_private_pkcs8_pem: String,
    pub sign_pub_b64: String,
    pub x25519_private_b64: String,
    pub x25519_pub_b64: String,
    pub panel_url: String,
    pub panel_pub_key: String,
    pub panel_fp: String,
    pub bot_username: String,
    pub device_id: String,
    pub sub_id: String,
    pub device_name: String,
    pub delivery_mode: String,
    pub access_token: String,
    pub installed_version: u64,
    pub last_sync_at: i64,
    pub last_sync_channel: String,
    pub last_error: String,
    pub pending_request_id: String,
    pub pending_user_code: String,
    pub pending_nonce_b64: String,
    pub pending_deep_link_tg: String,
    pub pending_expires_at: i64,
}

impl RouterDeviceEnrollState {
    pub fn is_enrolled(&self) -> bool {
        !self.device_id.trim().is_empty() && !self.panel_fp.trim().is_empty()
    }

    pub fn has_pending(&self, now: i64) -> bool {
        !self.pending_request_id.trim().is_empty()
            && (self.pending_expires_at == 0 || now < self.pending_expires_at)
    }

    pub fn clear_enrollment_session(&mut self) {
        self.panel_url.clear();
        self.panel_pub_key.clear();
        self.panel_fp.clear();
        self.bot_username.clear();
        self.device_id.clear();
        self.sub_id.clear();
        self.delivery_mode.clear();
        self.access_token.clear();
        self.installed_version = 0;
        self.last_sync_at = 0;
        self.last_sync_channel.clear();
        self.last_error.clear();
        self.clear_pending();
    }

    pub fn clear_pending(&mut self) {
        self.pending_request_id.clear();
        self.pending_user_code.clear();
        self.pending_nonce_b64.clear();
        self.pending_deep_link_tg.clear();
        self.pending_expires_at = 0;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EncryptedBundleHeader {
    pub v: u32,
    pub kind: String,
    pub bundle_id: String,
    pub panel_key_id: String,
    pub panel_fp: String,
    pub device_id: String,
    pub device_name: String,
    pub recipient_enc_pub_b64: String,
    pub recipient_sign_pub_b64: String,
    pub platform: String,
    pub sub_id: String,
    pub sub_remark: String,
    pub delivery_mode: String,
    pub profile_version: u64,
    pub issued_at: i64,
    pub bundle_expires_at: i64,
    pub sub_expires_at: i64,
    pub credentials_expires_at: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub request_nonce_b64: String,
    pub ephemeral_x25519_pub_b64: String,
    pub nonce_12_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TachyonEncryptedBundle {
    pub format: String,
    pub header: EncryptedBundleHeader,
    pub ciphertext_b64: String,
    pub panel_sig_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfflineEnrollRequest {
    pub v: u32,
    pub kind: String,
    pub request_id: String,
    pub user_code: String,
    pub device_name: String,
    pub platform: String,
    #[serde(default)]
    pub app_name: String,
    #[serde(default)]
    pub app_version: String,
    pub sign_pub_b64: String,
    pub enc_pub_b64: String,
    pub nonce_b64: String,
    pub pop_sig_b64: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfflineVersionAck {
    pub v: u32,
    pub kind: String,
    pub device_id: String,
    pub applied_version: u64,
    pub bundle_id: String,
    pub applied_at: i64,
    pub sig_b64: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BundleRejectReason {
    InvalidFormat,
    UntrustedPanelFingerprint,
    InvalidSignature,
    WrongRecipient,
    NonceMismatch,
    BundleExpired,
    RollbackRejected,
    DecryptionFailed,
    CorruptPayload,
}

impl BundleRejectReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::InvalidFormat => "invalid_format",
            Self::UntrustedPanelFingerprint => "untrusted_panel_fingerprint",
            Self::InvalidSignature => "invalid_signature",
            Self::WrongRecipient => "wrong_recipient",
            Self::NonceMismatch => "nonce_mismatch",
            Self::BundleExpired => "bundle_expired",
            Self::RollbackRejected => "rollback_rejected",
            Self::DecryptionFailed => "decryption_failed",
            Self::CorruptPayload => "corrupt_payload",
        }
    }
}

#[derive(Debug, Clone)]
pub struct OpenedBundle {
    pub header: EncryptedBundleHeader,
    pub payload: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedEnrollUri {
    pub kind: String,
    pub panel_url: String,
    pub bot_username: String,
    pub token: String,
    pub panel_pub_key: String,
    pub panel_fp: String,
    pub delivery_mode: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PanelInfoResponse {
    pub protocol_version: u32,
    pub panel_pub_key: String,
    pub panel_fp: String,
    #[serde(default)]
    pub panel_key_id: String,
    #[serde(default)]
    pub bot_username: String,
    #[serde(default)]
    pub supported_delivery_modes: Vec<String>,
    #[serde(default)]
    pub enroll_request_ttl_secs: i64,
    #[serde(default)]
    pub offline_request_ttl_secs: i64,
    #[serde(default)]
    pub dpop_skew_secs: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnrollStartResponse {
    pub request_id: String,
    pub user_code: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub expires_at: i64,
    #[serde(default)]
    pub ttl_secs: i64,
    #[serde(default)]
    pub tg_deep_link: String,
    #[serde(default)]
    pub panel_pub_key: String,
    #[serde(default)]
    pub panel_fp: String,
}

#[derive(Debug, Clone)]
pub enum EnrollPollOutcome {
    Pending {
        status: String,
    },
    Completed {
        device_id: String,
        sub_id: String,
        #[allow(dead_code)]
        access_token: String,
        delivery_mode: String,
        #[allow(dead_code)]
        panel_pub_key: String,
        panel_fp: String,
        #[allow(dead_code)]
        profile_version: u64,
    },
}

#[derive(Debug, Clone)]
pub enum DeviceProfileFetchOutcome {
    UpToDate,
    Updated {
        bundle: Box<TachyonEncryptedBundle>,
        opened: Box<OpenedBundle>,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct OfflineEnrollRequestArtifact {
    pub request_id: String,
    pub user_code: String,
    pub request_uri: String,
    pub request_json: String,
    pub sign_pub_b64: String,
    pub enc_pub_b64: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct OfflineVersionAckArtifact {
    pub ack_uri: String,
    pub ack_json: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppliedProfileSummary {
    pub source_id: String,
    pub sub_id: String,
    pub profile_version: u64,
    pub node_count: usize,
    pub balancer_count: usize,
}

pub fn resolve_device_auth_path(state: &AppState) -> PathBuf {
    state
        .path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join("device_auth.json"))
        .unwrap_or_else(|| platform::paths().data_dir.join("device_auth.json"))
}

pub fn load_device_auth_state_readonly(path: &Path) -> RouterDeviceEnrollState {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return RouterDeviceEnrollState::default();
    };
    crate::store::from_json_str_via_value::<RouterDeviceEnrollState>(&raw).unwrap_or_default()
}

pub fn save_device_auth_state_if_changed(
    path: &Path,
    enroll_state: &RouterDeviceEnrollState,
) -> anyhow::Result<bool> {
    let bytes = crate::store::to_json_vec_pretty_via_compact(enroll_state)?;
    crypto_gen::write_bytes_with_mode_if_changed(path, &bytes, 0o600)
}

pub fn generate_p256_signing_key() -> anyhow::Result<SecretKey> {
    let mut sk_bytes = [0u8; 32];
    loop {
        rand::rngs::OsRng.fill_bytes(&mut sk_bytes);
        if let Ok(sk) = SecretKey::from_slice(&sk_bytes) {
            return Ok(sk);
        }
    }
}

/// RFC 6979 deterministic nonce `k` for NIST P-256 + SHA-256, then ECDSA (r || s) sign.
pub fn p256_ecdsa_sign(sk: &SecretKey, msg: &[u8]) -> anyhow::Result<[u8; 64]> {
    let d_nz = sk.to_nonzero_scalar();
    let d_scalar: Scalar = *d_nz;
    let x_bytes = d_scalar.to_repr();

    let h1_arr = Sha256::digest(msg);
    let mut h1 = FieldBytes::default();
    h1.copy_from_slice(&h1_arr);
    let z = <Scalar as Reduce<<NistP256 as p256::elliptic_curve::Curve>::Uint>>::reduce_bytes(&h1);
    let z_bytes = z.to_repr();

    // RFC 6979 Section 3.2
    let mut v = [0x01u8; 32];
    let mut k_hmac = [0x00u8; 32];

    let mut buf = Vec::with_capacity(32 + 1 + 32 + 32);
    buf.extend_from_slice(&v);
    buf.push(0x00);
    buf.extend_from_slice(&x_bytes);
    buf.extend_from_slice(&z_bytes);
    k_hmac = hmac_sha256(&k_hmac, &buf);
    v = hmac_sha256(&k_hmac, &v);

    buf.clear();
    buf.extend_from_slice(&v);
    buf.push(0x01);
    buf.extend_from_slice(&x_bytes);
    buf.extend_from_slice(&z_bytes);
    k_hmac = hmac_sha256(&k_hmac, &buf);
    v = hmac_sha256(&k_hmac, &v);

    for _ in 0..64 {
        v = hmac_sha256(&k_hmac, &v);
        let cand = Scalar::from_repr(FieldBytes::clone_from_slice(&v));
        if bool::from(cand.is_some()) {
            let k = cand.unwrap_or(Scalar::ZERO);
            if !bool::from(k.is_zero()) {
                let k_inv_opt = k.invert();
                if bool::from(k_inv_opt.is_some()) {
                    let k_inv = k_inv_opt.unwrap_or(Scalar::ZERO);
                    let r_pt = ProjectivePoint::mul_by_generator(&k).to_affine();
                    let r = <Scalar as Reduce<<NistP256 as p256::elliptic_curve::Curve>::Uint>>::reduce_bytes(&r_pt.x());
                    if !bool::from(r.is_zero()) {
                        let s = k_inv * (z + r * d_scalar);
                        if !bool::from(s.is_zero()) {
                            let mut sig = [0u8; 64];
                            sig[..32].copy_from_slice(&r.to_repr());
                            sig[32..].copy_from_slice(&s.to_repr());
                            return Ok(sig);
                        }
                    }
                }
            }
        }
        buf.clear();
        buf.extend_from_slice(&v);
        buf.push(0x00);
        k_hmac = hmac_sha256(&k_hmac, &buf);
        v = hmac_sha256(&k_hmac, &v);
    }

    anyhow::bail!("RFC 6979 P-256 signature generation failed")
}

/// Verify fixed 64-byte IEEE P1363 `(r || s)` ECDSA P-256 signature over SHA-256(msg).
pub fn p256_ecdsa_verify(pk: &PublicKey, msg: &[u8], sig_raw: &[u8]) -> anyhow::Result<()> {
    if sig_raw.len() != 64 {
        anyhow::bail!("ECDSA P-256 signature must be 64 bytes");
    }
    let r_opt = Scalar::from_repr(FieldBytes::clone_from_slice(&sig_raw[..32]));
    let s_opt = Scalar::from_repr(FieldBytes::clone_from_slice(&sig_raw[32..]));
    if !bool::from(r_opt.is_some()) || !bool::from(s_opt.is_some()) {
        anyhow::bail!("ECDSA P-256 signature scalar out of range");
    }
    let r = r_opt.unwrap_or(Scalar::ZERO);
    let s = s_opt.unwrap_or(Scalar::ZERO);
    if bool::from(r.is_zero()) || bool::from(s.is_zero()) {
        anyhow::bail!("ECDSA P-256 signature scalar cannot be zero");
    }

    let h1_arr = Sha256::digest(msg);
    let mut h1 = FieldBytes::default();
    h1.copy_from_slice(&h1_arr);
    let z = <Scalar as Reduce<<NistP256 as p256::elliptic_curve::Curve>::Uint>>::reduce_bytes(&h1);

    let s_inv_opt = s.invert();
    if !bool::from(s_inv_opt.is_some()) {
        anyhow::bail!("ECDSA P-256 signature s inverse undefined");
    }
    let s_inv = s_inv_opt.unwrap_or(Scalar::ZERO);
    let u1 = z * s_inv;
    let u2 = r * s_inv;

    let q = ProjectivePoint::from(*pk.as_affine());
    let pt = ProjectivePoint::lincomb(&ProjectivePoint::generator(), &u1, &q, &u2);
    if bool::from(pt.is_identity()) {
        anyhow::bail!("ECDSA P-256 point at infinity");
    }
    let x = <Scalar as Reduce<<NistP256 as p256::elliptic_curve::Curve>::Uint>>::reduce_bytes(
        &pt.to_affine().x(),
    );
    if x == r {
        Ok(())
    } else {
        anyhow::bail!("ECDSA P-256 signature verification failed")
    }
}

fn parse_p256_secret_pem(pem: &str) -> anyhow::Result<SecretKey> {
    SecretKey::from_pkcs8_pem(pem)
        .map_err(|e| anyhow::anyhow!("invalid P-256 PKCS#8 private key PEM: {e}"))
}

pub fn compute_panel_fingerprint(spki_der: &[u8]) -> (String, String) {
    let hash = Sha256::digest(spki_der);
    let hex_all = crypto_gen::bytes_to_hex(&hash);
    let key_id = hex_all[..16].to_string();
    let up = hex_all.to_ascii_uppercase();
    let fp = format!(
        "TP-{}-{}-{}-{}",
        &up[0..4],
        &up[4..8],
        &up[8..12],
        &up[12..16]
    );
    (key_id, fp)
}

pub fn parse_p256_verifying_key_b64(spki_b64: &str) -> anyhow::Result<(PublicKey, Vec<u8>)> {
    let der = decode_b64_url_or_std(spki_b64.trim())
        .map_err(|e| anyhow::anyhow!("invalid P-256 public key base64url: {e}"))?;
    let pk = PublicKey::from_public_key_der(&der)
        .map_err(|e| anyhow::anyhow!("invalid P-256 SPKI DER key: {e}"))?;
    Ok((pk, der))
}

pub fn parse_x25519_public_key_b64(pub_b64: &str) -> anyhow::Result<[u8; 32]> {
    let raw = decode_b64_url_or_std(pub_b64.trim())
        .map_err(|e| anyhow::anyhow!("invalid X25519 public key base64url: {e}"))?;
    if raw.len() != 32 {
        anyhow::bail!("X25519 public key must be 32 bytes, got {}", raw.len());
    }
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&raw);
    if arr.iter().all(|&b| b == 0) {
        anyhow::bail!("X25519 public key cannot be all-zero");
    }
    Ok(arr)
}

pub fn decode_b64_url_or_std(raw: &str) -> Result<Vec<u8>, base64::DecodeError> {
    let clean = raw.trim().trim_end_matches('=');
    B64_URL
        .decode(clean)
        .or_else(|_| B64_STD.decode(raw.trim()))
}

pub fn ensure_device_keys(enroll_state: &mut RouterDeviceEnrollState) -> anyhow::Result<()> {
    let sign_ok = !enroll_state.sign_private_pkcs8_pem.trim().is_empty()
        && parse_p256_secret_pem(&enroll_state.sign_private_pkcs8_pem).is_ok()
        && parse_p256_verifying_key_b64(&enroll_state.sign_pub_b64).is_ok();
    if !sign_ok {
        let sk = generate_p256_signing_key()?;
        let priv_pem = sk
            .to_pkcs8_pem(LineEnding::LF)
            .map_err(|e| anyhow::anyhow!("P-256 PKCS#8 encode failed: {e}"))?
            .to_string();
        let spki_der = sk
            .public_key()
            .to_public_key_der()
            .map_err(|e| anyhow::anyhow!("P-256 SPKI encode failed: {e}"))?;
        enroll_state.sign_private_pkcs8_pem = priv_pem;
        enroll_state.sign_pub_b64 = B64_URL.encode(spki_der.as_bytes());
    }

    let enc_ok = parse_x25519_private_b64(&enroll_state.x25519_private_b64)
        .map(|priv_bytes| {
            let expected_pub = B64_URL
                .encode(X25519PublicKey::from(&X25519StaticSecret::from(priv_bytes)).as_bytes());
            crypto_gen::constant_time_eq(&expected_pub, &enroll_state.x25519_pub_b64)
        })
        .unwrap_or(false);
    if !enc_ok {
        let mut raw = [0u8; 32];
        loop {
            rand::rngs::OsRng.fill_bytes(&mut raw);
            let secret = X25519StaticSecret::from(raw);
            let pub_k = X25519PublicKey::from(&secret);
            if pub_k.as_bytes().iter().any(|&b| b != 0) {
                enroll_state.x25519_private_b64 = B64_URL.encode(secret.to_bytes());
                enroll_state.x25519_pub_b64 = B64_URL.encode(pub_k.as_bytes());
                break;
            }
        }
    }
    Ok(())
}

fn parse_x25519_private_b64(priv_b64: &str) -> anyhow::Result<[u8; 32]> {
    let raw = decode_b64_url_or_std(priv_b64.trim())?;
    if raw.len() != 32 {
        anyhow::bail!("X25519 private key must be 32 bytes");
    }
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&raw);
    if arr.iter().all(|&b| b == 0) {
        anyhow::bail!("X25519 private key cannot be all-zero");
    }
    Ok(arr)
}

pub fn normalize_user_code(raw: &str) -> String {
    raw.chars().filter(|c| c.is_ascii_digit()).collect()
}

pub fn format_user_code(code: &str) -> String {
    let digits = normalize_user_code(code);
    if digits.len() == 6 {
        format!("{} {}", &digits[..3], &digits[3..])
    } else {
        digits
    }
}

pub fn normalize_delivery_mode(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "https" | "https_only" => DELIVERY_HTTPS,
        "tg_only" | "telegram_only" | "telegram" => DELIVERY_TG_ONLY,
        _ => DELIVERY_HTTPS_TG_FALLBACK,
    }
}

fn canonical_enroll_pop_bytes(
    nonce_b64: &str,
    enc_pub_b64: &str,
    platform: &str,
    device_name: &str,
) -> Vec<u8> {
    let mut buf = Vec::with_capacity(128);
    buf.extend_from_slice(POP_ENROLL_DOMAIN);
    buf.extend_from_slice(nonce_b64.trim().as_bytes());
    buf.push(b'\n');
    buf.extend_from_slice(enc_pub_b64.trim().as_bytes());
    buf.push(b'\n');
    buf.extend_from_slice(platform.trim().as_bytes());
    buf.push(b'\n');
    buf.extend_from_slice(device_name.trim().as_bytes());
    buf
}

fn canonical_poll_pop_bytes(request_id: &str, nonce_b64: &str) -> Vec<u8> {
    let mut buf = Vec::with_capacity(96);
    buf.extend_from_slice(POP_POLL_DOMAIN);
    buf.extend_from_slice(request_id.trim().as_bytes());
    buf.push(b'\n');
    buf.extend_from_slice(nonce_b64.trim().as_bytes());
    buf
}

fn canonical_offline_ack_bytes(
    device_id: &str,
    applied_version: u64,
    bundle_id: &str,
    applied_at: i64,
) -> Vec<u8> {
    let mut buf = Vec::with_capacity(96);
    buf.extend_from_slice(OFFLINE_ACK_DOMAIN);
    buf.extend_from_slice(device_id.trim().as_bytes());
    buf.push(b'\n');
    buf.extend_from_slice(applied_version.to_string().as_bytes());
    buf.push(b'\n');
    buf.extend_from_slice(bundle_id.trim().as_bytes());
    buf.push(b'\n');
    buf.extend_from_slice(applied_at.to_string().as_bytes());
    buf
}

fn bundle_sig_input(header_bytes: &[u8], ciphertext: &[u8]) -> Vec<u8> {
    let mut msg =
        Vec::with_capacity(BUNDLE_SIG_DOMAIN.len() + header_bytes.len() + 1 + ciphertext.len());
    msg.extend_from_slice(BUNDLE_SIG_DOMAIN);
    msg.extend_from_slice(header_bytes);
    msg.push(b'\n');
    msg.extend_from_slice(ciphertext);
    msg
}

fn derive_bundle_key(shared_secret: &[u8; 32], header_bytes: &[u8]) -> anyhow::Result<[u8; 32]> {
    let salt = Sha256::digest(header_bytes);
    let mut key = [0u8; 32];
    hkdf_sha256(&salt, shared_secret, BUNDLE_HKDF_INFO, &mut key)?;
    Ok(key)
}

pub fn build_dpop_proof(
    sign_private_pkcs8_pem: &str,
    htm: &str,
    htu: &str,
    access_token: &str,
    now: i64,
) -> anyhow::Result<String> {
    let sk = parse_p256_secret_pem(sign_private_pkcs8_pem)?;
    let hdr_b64 = B64_URL.encode(serde_json::to_vec(&json!({
        "typ": "dpop+jwt",
        "alg": "ES256",
    }))?);
    let ath = B64_URL.encode(Sha256::digest(access_token.as_bytes()));
    let jti = crypto_gen::generate_hex(16);
    let body_b64 = B64_URL.encode(serde_json::to_vec(&json!({
        "htm": htm,
        "htu": htu,
        "iat": now,
        "jti": jti,
        "ath": ath,
    }))?);
    let signing_input = format!("{hdr_b64}.{body_b64}");
    let sig = p256_ecdsa_sign(&sk, signing_input.as_bytes())?;
    Ok(format!("{signing_input}.{}", B64_URL.encode(sig)))
}

pub fn parse_enrollment_uri(raw: &str) -> anyhow::Result<ParsedEnrollUri> {
    let trimmed = raw.trim();
    if trimmed.starts_with("tachyon://ticket/") {
        anyhow::bail!("legacy tachyon://ticket/ v1 URI must use Transfer Ticket import");
    }
    let (expected_type, rest) = if let Some(r) = trimmed
        .strip_prefix("tachyon://invite/")
        .or_else(|| trimmed.strip_prefix("tachyon://invite?"))
    {
        ("invite", r)
    } else if let Some(r) = trimmed
        .strip_prefix("tachyon://enroll/")
        .or_else(|| trimmed.strip_prefix("tachyon://enroll?"))
    {
        ("enroll", r)
    } else {
        anyhow::bail!("expected tachyon://invite/ or tachyon://enroll/ URI");
    };

    let clean_b64 = rest.split(['#', '?']).next().unwrap_or(rest).trim();
    let payload_bytes = decode_b64_url_or_std(clean_b64)
        .map_err(|e| anyhow::anyhow!("invalid base64 in enrollment URI: {e}"))?;
    let val: Value = serde_json::from_slice(&payload_bytes)?;
    let v = val.get("v").and_then(Value::as_u64).unwrap_or(0);
    if v != u64::from(PROTOCOL_VERSION) {
        anyhow::bail!("unsupported enrollment URI version: {v}");
    }
    let uri_type = val.get("type").and_then(Value::as_str).unwrap_or("");
    if uri_type != expected_type {
        anyhow::bail!("enrollment URI type mismatch: expected {expected_type}, got {uri_type}");
    }
    let panel_url = val
        .get("panel_url")
        .and_then(Value::as_str)
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .unwrap_or_default();
    if !panel_url.starts_with("https://") && !panel_url.starts_with("http://") {
        anyhow::bail!("invalid panel_url in enrollment URI");
    }
    let bot_username = val
        .get("bot_username")
        .and_then(Value::as_str)
        .map(|s| s.trim().trim_start_matches('@').to_string())
        .unwrap_or_default();
    let token = if expected_type == "invite" {
        val.get("invite_token")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    } else {
        val.get("token")
            .or_else(|| val.get("invite_token"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let panel_pub_key = val
        .get("panel_pub_key")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let panel_fp = val
        .get("panel_fp")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    if !panel_pub_key.is_empty() || !panel_fp.is_empty() {
        let (_vk, spki_der) = parse_p256_verifying_key_b64(&panel_pub_key)?;
        let (_kid, computed_fp) = compute_panel_fingerprint(&spki_der);
        if !crypto_gen::constant_time_eq(&computed_fp, &panel_fp) {
            anyhow::bail!("panel fingerprint mismatch in enrollment URI");
        }
    }
    let delivery_mode = val
        .get("delivery_mode")
        .and_then(Value::as_str)
        .map(normalize_delivery_mode)
        .unwrap_or(DELIVERY_HTTPS_TG_FALLBACK)
        .to_string();
    let expires_at = val.get("expires_at").and_then(Value::as_i64).unwrap_or(0);

    Ok(ParsedEnrollUri {
        kind: expected_type.to_string(),
        panel_url,
        bot_username,
        token,
        panel_pub_key,
        panel_fp,
        delivery_mode,
        expires_at,
    })
}

pub fn normalize_panel_url(raw: &str) -> anyhow::Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if (!trimmed.starts_with("https://") && !trimmed.starts_with("http://"))
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        anyhow::bail!("invalid panel URL");
    }
    Ok(trimmed.to_string())
}

fn sanitize_device_name(raw: &str) -> String {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect();
    if clean.is_empty() {
        "OpenWrt Router".to_string()
    } else {
        clean
    }
}

fn extract_http_error(body: &[u8], status: u16) -> String {
    if let Ok(v) = serde_json::from_slice::<Value>(body)
        && let Some(msg) = v.get("error").and_then(Value::as_str)
        && !msg.trim().is_empty()
    {
        return msg.trim().to_string();
    }
    format!("HTTP {status}")
}

pub async fn fetch_panel_info(
    core: &CoreManager,
    panel_url: &str,
) -> anyhow::Result<PanelInfoResponse> {
    let base = normalize_panel_url(panel_url)?;
    let url = format!("{base}/api/device/info");
    let headers = vec![("Accept".to_string(), "application/json".to_string())];
    let res = core
        .curl_fetch_detailed(
            &url,
            true,
            15,
            None,
            None,
            Some("Tachyon-OpenWrt/2.0"),
            &headers,
            false,
        )
        .await
        .map_err(|e| anyhow::anyhow!("{}", e.message))?;
    let (_, body, http_code) = split_http_response_bytes(&res.raw);
    let code = if http_code == 0 {
        res.status_code
    } else {
        http_code
    };
    if code != 200 {
        anyhow::bail!(
            "panel /api/device/info error: {}",
            extract_http_error(body, code)
        );
    }
    let info: PanelInfoResponse = serde_json::from_slice(body)?;
    if info.protocol_version != PROTOCOL_VERSION {
        anyhow::bail!(
            "unsupported panel protocol_version: {}",
            info.protocol_version
        );
    }
    let (_vk, spki_der) = parse_p256_verifying_key_b64(&info.panel_pub_key)?;
    let (_kid, computed_fp) = compute_panel_fingerprint(&spki_der);
    if !crypto_gen::constant_time_eq(&computed_fp, info.panel_fp.trim()) {
        anyhow::bail!("panel /api/device/info fingerprint verification failed");
    }
    Ok(info)
}

#[allow(clippy::too_many_arguments)]
pub async fn start_online_enrollment(
    core: &CoreManager,
    enroll_state: &mut RouterDeviceEnrollState,
    panel_url: &str,
    invite_token: Option<&str>,
    pinned_panel_pub_key: Option<&str>,
    pinned_panel_fp: Option<&str>,
    pinned_bot_username: Option<&str>,
    device_name: &str,
) -> anyhow::Result<EnrollStartResponse> {
    let base = normalize_panel_url(panel_url)?;
    ensure_device_keys(enroll_state)?;

    let (eff_pub_key, eff_fp, eff_bot) = match (
        pinned_panel_pub_key
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        pinned_panel_fp.map(str::trim).filter(|s| !s.is_empty()),
    ) {
        (Some(pk), Some(fp)) => {
            let (_vk, spki_der) = parse_p256_verifying_key_b64(pk)?;
            let (_kid, computed) = compute_panel_fingerprint(&spki_der);
            if !crypto_gen::constant_time_eq(&computed, fp) {
                anyhow::bail!("pinned panel fingerprint mismatch");
            }
            (
                pk.to_string(),
                fp.to_string(),
                pinned_bot_username
                    .unwrap_or("")
                    .trim()
                    .trim_start_matches('@')
                    .to_string(),
            )
        }
        _ => {
            let info = fetch_panel_info(core, &base).await?;
            (
                info.panel_pub_key,
                info.panel_fp,
                info.bot_username.trim().trim_start_matches('@').to_string(),
            )
        }
    };

    let clean_name = sanitize_device_name(device_name);
    let mut nonce_raw = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut nonce_raw);
    let nonce_b64 = B64_URL.encode(nonce_raw);
    let platform_name = "openwrt";
    let msg = canonical_enroll_pop_bytes(
        &nonce_b64,
        &enroll_state.x25519_pub_b64,
        platform_name,
        &clean_name,
    );
    let sk = parse_p256_secret_pem(&enroll_state.sign_private_pkcs8_pem)?;
    let sig = p256_ecdsa_sign(&sk, &msg)?;
    let pop_sig_b64 = B64_URL.encode(sig);

    let mut req_body = serde_json::Map::new();
    req_body.insert("device_name".to_string(), json!(clean_name));
    req_body.insert("platform".to_string(), json!(platform_name));
    req_body.insert("app_name".to_string(), json!("Tachyon Router"));
    req_body.insert(
        "app_version".to_string(),
        json!(crate::store::TACHYON_VERSION),
    );
    req_body.insert("sign_pub_b64".to_string(), json!(enroll_state.sign_pub_b64));
    req_body.insert(
        "enc_pub_b64".to_string(),
        json!(enroll_state.x25519_pub_b64),
    );
    req_body.insert("nonce_b64".to_string(), json!(nonce_b64));
    req_body.insert("pop_sig_b64".to_string(), json!(pop_sig_b64));
    if let Some(tok) = invite_token.map(str::trim).filter(|s| !s.is_empty()) {
        req_body.insert("invite_token".to_string(), json!(tok));
    }
    let body_bytes = serde_json::to_vec(&Value::Object(req_body))?;
    let url = format!("{base}/api/device/enroll/start");
    let headers = vec![
        ("Content-Type".to_string(), "application/json".to_string()),
        ("Accept".to_string(), "application/json".to_string()),
    ];
    let res = core
        .curl_post_json_detailed(
            &url,
            &body_bytes,
            20,
            None,
            None,
            Some("Tachyon-OpenWrt/2.0"),
            &headers,
            false,
        )
        .await
        .map_err(|e| anyhow::anyhow!("{}", e.message))?;
    if !matches!(res.status_code, 200 | 201) {
        anyhow::bail!(
            "panel enroll/start failed: {}",
            extract_http_error(&res.body, res.status_code)
        );
    }
    let mut parsed: EnrollStartResponse = serde_json::from_slice(&res.body)?;
    if !parsed.panel_pub_key.trim().is_empty() && !parsed.panel_fp.trim().is_empty() {
        let (_vk, spki_der) = parse_p256_verifying_key_b64(&parsed.panel_pub_key)?;
        let (_kid, computed_fp) = compute_panel_fingerprint(&spki_der);
        if !crypto_gen::constant_time_eq(&computed_fp, parsed.panel_fp.trim())
            || !crypto_gen::constant_time_eq(parsed.panel_fp.trim(), &eff_fp)
        {
            anyhow::bail!("panel fingerprint mismatch in enroll/start response");
        }
    } else {
        parsed.panel_pub_key = eff_pub_key.clone();
        parsed.panel_fp = eff_fp.clone();
    }

    enroll_state.panel_url = base;
    enroll_state.panel_pub_key = eff_pub_key;
    enroll_state.panel_fp = eff_fp;
    if !eff_bot.is_empty() {
        enroll_state.bot_username = eff_bot;
    }
    enroll_state.device_name = clean_name;
    enroll_state.pending_request_id = parsed.request_id.clone();
    enroll_state.pending_user_code = normalize_user_code(&parsed.user_code);
    enroll_state.pending_nonce_b64 = nonce_b64;
    enroll_state.pending_deep_link_tg = parsed.tg_deep_link.clone();
    enroll_state.pending_expires_at = parsed.expires_at;
    enroll_state.last_error.clear();

    Ok(parsed)
}

pub async fn poll_online_enrollment(
    core: &CoreManager,
    enroll_state: &mut RouterDeviceEnrollState,
) -> anyhow::Result<EnrollPollOutcome> {
    if enroll_state.panel_url.trim().is_empty()
        || enroll_state.pending_request_id.trim().is_empty()
        || enroll_state.pending_nonce_b64.trim().is_empty()
    {
        anyhow::bail!("no active pending enrollment request");
    }
    let sk = parse_p256_secret_pem(&enroll_state.sign_private_pkcs8_pem)?;
    let msg = canonical_poll_pop_bytes(
        &enroll_state.pending_request_id,
        &enroll_state.pending_nonce_b64,
    );
    let sig = p256_ecdsa_sign(&sk, &msg)?;
    let pop_sig_b64 = B64_URL.encode(sig);

    let body_bytes = serde_json::to_vec(&json!({
        "request_id": enroll_state.pending_request_id,
        "nonce_b64": enroll_state.pending_nonce_b64,
        "pop_sig_b64": pop_sig_b64,
    }))?;
    let url = format!(
        "{}/api/device/enroll/poll",
        enroll_state.panel_url.trim_end_matches('/')
    );
    let headers = vec![
        ("Content-Type".to_string(), "application/json".to_string()),
        ("Accept".to_string(), "application/json".to_string()),
    ];
    let res = core
        .curl_post_json_detailed(
            &url,
            &body_bytes,
            20,
            None,
            None,
            Some("Tachyon-OpenWrt/2.0"),
            &headers,
            false,
        )
        .await
        .map_err(|e| anyhow::anyhow!("{}", e.message))?;

    if res.status_code != 200 {
        let err_msg = extract_http_error(&res.body, res.status_code);
        if matches!(res.status_code, 403 | 404 | 409 | 410 | 429) {
            enroll_state.clear_pending();
            enroll_state.last_error = err_msg.clone();
        }
        anyhow::bail!("panel enroll/poll error: {err_msg}");
    }

    let val: Value = serde_json::from_slice(&res.body)?;
    let status = val
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match status.as_str() {
        "pending" | "awaiting_admin" => Ok(EnrollPollOutcome::Pending { status }),
        "completed" => {
            let device_id = val
                .get("device_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let sub_id = val
                .get("sub_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let access_token = val
                .get("access_token")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let delivery_mode = val
                .get("delivery_mode")
                .and_then(Value::as_str)
                .map(normalize_delivery_mode)
                .unwrap_or(DELIVERY_HTTPS_TG_FALLBACK)
                .to_string();
            let resp_pub_key = val
                .get("panel_pub_key")
                .and_then(Value::as_str)
                .unwrap_or(&enroll_state.panel_pub_key)
                .trim()
                .to_string();
            let resp_fp = val
                .get("panel_fp")
                .and_then(Value::as_str)
                .unwrap_or(&enroll_state.panel_fp)
                .trim()
                .to_string();
            let profile_version = val
                .get("profile_version")
                .and_then(Value::as_u64)
                .unwrap_or(1);

            if device_id.is_empty() || sub_id.is_empty() || access_token.is_empty() {
                anyhow::bail!("incomplete completed enrollment payload from panel");
            }
            let (_vk, spki_der) = parse_p256_verifying_key_b64(&resp_pub_key)?;
            let (_kid, computed_fp) = compute_panel_fingerprint(&spki_der);
            if !crypto_gen::constant_time_eq(&computed_fp, &resp_fp) {
                anyhow::bail!("panel fingerprint verification failed in enroll/poll");
            }
            if !enroll_state.panel_fp.trim().is_empty()
                && !crypto_gen::constant_time_eq(&enroll_state.panel_fp, &resp_fp)
            {
                anyhow::bail!("panel fingerprint changed unexpectedly during enrollment");
            }

            enroll_state.device_id = device_id.clone();
            enroll_state.sub_id = sub_id.clone();
            enroll_state.access_token = access_token.clone();
            enroll_state.delivery_mode = delivery_mode.clone();
            enroll_state.panel_pub_key = resp_pub_key.clone();
            enroll_state.panel_fp = resp_fp.clone();
            enroll_state.clear_pending();
            enroll_state.last_error.clear();

            Ok(EnrollPollOutcome::Completed {
                device_id,
                sub_id,
                access_token,
                delivery_mode,
                panel_pub_key: resp_pub_key,
                panel_fp: resp_fp,
                profile_version,
            })
        }
        other => anyhow::bail!("unexpected enroll/poll status: {other}"),
    }
}

pub async fn fetch_device_profile(
    core: &CoreManager,
    enroll_state: &RouterDeviceEnrollState,
    now: i64,
) -> anyhow::Result<DeviceProfileFetchOutcome> {
    if enroll_state.panel_url.trim().is_empty() || enroll_state.access_token.trim().is_empty() {
        anyhow::bail!("device is not enrolled for HTTPS profile sync");
    }
    let base = enroll_state.panel_url.trim_end_matches('/');
    let url = format!("{base}/api/device/profile");
    let dpop = build_dpop_proof(
        &enroll_state.sign_private_pkcs8_pem,
        "POST",
        &url,
        &enroll_state.access_token,
        now,
    )?;
    let headers = vec![
        ("Content-Type".to_string(), "application/json".to_string()),
        ("Accept".to_string(), "application/json".to_string()),
        (
            "Authorization".to_string(),
            format!("DPoP {}", enroll_state.access_token),
        ),
        ("DPoP".to_string(), dpop),
    ];
    let body_bytes = serde_json::to_vec(&json!({
        "installed_version": enroll_state.installed_version,
        "prefer_bundle": true,
    }))?;
    let res = core
        .curl_post_json_detailed(
            &url,
            &body_bytes,
            25,
            None,
            None,
            Some("Tachyon-OpenWrt/2.0"),
            &headers,
            false,
        )
        .await
        .map_err(|e| anyhow::anyhow!("{}", e.message))?;
    if res.status_code == 304 {
        return Ok(DeviceProfileFetchOutcome::UpToDate);
    }
    if res.status_code != 200 {
        anyhow::bail!(
            "panel /api/device/profile error: {}",
            extract_http_error(&res.body, res.status_code)
        );
    }
    let val: Value = serde_json::from_slice(&res.body)?;
    if val
        .get("up_to_date")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Ok(DeviceProfileFetchOutcome::UpToDate);
    }
    let bundle_val = val
        .get("bundle")
        .ok_or_else(|| anyhow::anyhow!("panel response missing encrypted bundle"))?;
    let bundle: TachyonEncryptedBundle = serde_json::from_value(bundle_val.clone())?;
    let x25519_priv = parse_x25519_private_b64(&enroll_state.x25519_private_b64)?;
    let opened = open_encrypted_bundle(
        &bundle,
        &x25519_priv,
        &enroll_state.sign_pub_b64,
        &enroll_state.panel_pub_key,
        &enroll_state.panel_fp,
        enroll_state.installed_version,
        None,
        now,
    )
    .map_err(|reason| anyhow::anyhow!("bundle verification failed: {}", reason.as_str()))?;

    Ok(DeviceProfileFetchOutcome::Updated {
        bundle: Box::new(bundle),
        opened: Box::new(opened),
    })
}

pub async fn send_device_ack(
    core: &CoreManager,
    enroll_state: &RouterDeviceEnrollState,
    applied_version: u64,
    channel: &str,
    now: i64,
) -> anyhow::Result<()> {
    if enroll_state.panel_url.trim().is_empty() || enroll_state.access_token.trim().is_empty() {
        anyhow::bail!("device is not enrolled for HTTPS ack");
    }
    let base = enroll_state.panel_url.trim_end_matches('/');
    let url = format!("{base}/api/device/ack");
    let dpop = build_dpop_proof(
        &enroll_state.sign_private_pkcs8_pem,
        "POST",
        &url,
        &enroll_state.access_token,
        now,
    )?;
    let headers = vec![
        ("Content-Type".to_string(), "application/json".to_string()),
        ("Accept".to_string(), "application/json".to_string()),
        (
            "Authorization".to_string(),
            format!("DPoP {}", enroll_state.access_token),
        ),
        ("DPoP".to_string(), dpop),
    ];
    let body_bytes = serde_json::to_vec(&json!({
        "applied_version": applied_version,
        "status": "applied",
        "channel": channel,
        "vpn_connected": true,
    }))?;
    let res = core
        .curl_post_json_detailed(
            &url,
            &body_bytes,
            15,
            None,
            None,
            Some("Tachyon-OpenWrt/2.0"),
            &headers,
            false,
        )
        .await
        .map_err(|e| anyhow::anyhow!("{}", e.message))?;
    if !(200..300).contains(&res.status_code) {
        anyhow::bail!(
            "panel /api/device/ack error: {}",
            extract_http_error(&res.body, res.status_code)
        );
    }
    Ok(())
}

// ============================================================================
// Offline Pairing & Encrypted Bundle Verification (`TACHYON-BUNDLE-V1`)
// ============================================================================

pub fn build_offline_enroll_request(
    enroll_state: &mut RouterDeviceEnrollState,
    device_name: &str,
    now: i64,
) -> anyhow::Result<OfflineEnrollRequestArtifact> {
    ensure_device_keys(enroll_state)?;
    let clean_name = sanitize_device_name(device_name);
    let request_id = format!("off_req_{}", crypto_gen::generate_hex(8));

    let mut code_bytes = [0u8; 4];
    rand::rngs::OsRng.fill_bytes(&mut code_bytes);
    let code_num = 100_000 + (u32::from_le_bytes(code_bytes) % 900_000);
    let user_code = format!("{code_num:06}");

    let mut nonce_raw = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut nonce_raw);
    let nonce_b64 = B64_URL.encode(nonce_raw);

    let platform_name = "openwrt";
    let msg = canonical_enroll_pop_bytes(
        &nonce_b64,
        &enroll_state.x25519_pub_b64,
        platform_name,
        &clean_name,
    );
    let sk = parse_p256_secret_pem(&enroll_state.sign_private_pkcs8_pem)?;
    let sig = p256_ecdsa_sign(&sk, &msg)?;

    let req = OfflineEnrollRequest {
        v: 1,
        kind: "offline_enroll_request".to_string(),
        request_id: request_id.clone(),
        user_code: user_code.clone(),
        device_name: clean_name.clone(),
        platform: platform_name.to_string(),
        app_name: "Tachyon Router".to_string(),
        app_version: crate::store::TACHYON_VERSION.to_string(),
        sign_pub_b64: enroll_state.sign_pub_b64.clone(),
        enc_pub_b64: enroll_state.x25519_pub_b64.clone(),
        nonce_b64: nonce_b64.clone(),
        pop_sig_b64: B64_URL.encode(sig),
        created_at: now,
    };

    let compact = serde_json::to_vec(&req)?;
    let request_uri = format!("tachyon://enroll-req/{}", B64_URL.encode(compact));
    let request_json = crate::store::to_json_string_pretty_via_compact(&req)?;
    let expires_at = now.saturating_add(OFFLINE_REQUEST_TTL_SECS);

    enroll_state.device_name = clean_name;
    enroll_state.pending_request_id = request_id.clone();
    enroll_state.pending_user_code = user_code.clone();
    enroll_state.pending_nonce_b64 = nonce_b64;
    enroll_state.pending_deep_link_tg.clear();
    enroll_state.pending_expires_at = expires_at;
    enroll_state.last_error.clear();

    Ok(OfflineEnrollRequestArtifact {
        request_id,
        user_code: format_user_code(&user_code),
        request_uri,
        request_json,
        sign_pub_b64: enroll_state.sign_pub_b64.clone(),
        enc_pub_b64: enroll_state.x25519_pub_b64.clone(),
        expires_at,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn open_encrypted_bundle(
    bundle: &TachyonEncryptedBundle,
    device_x25519_priv: &[u8; 32],
    device_sign_pub_b64: &str,
    trusted_panel_pub_b64: &str,
    expected_panel_fp: &str,
    installed_version: u64,
    expected_request_nonce: Option<&str>,
    now: i64,
) -> Result<OpenedBundle, BundleRejectReason> {
    if bundle.format != "tachyon-bundle-v1" || bundle.header.v != 1 {
        return Err(BundleRejectReason::InvalidFormat);
    }
    let exp_fp = expected_panel_fp.trim();
    if exp_fp.is_empty() || trusted_panel_pub_b64.trim().is_empty() {
        return Err(BundleRejectReason::UntrustedPanelFingerprint);
    }
    let (panel_vk, panel_spki_der) = parse_p256_verifying_key_b64(trusted_panel_pub_b64)
        .map_err(|_| BundleRejectReason::UntrustedPanelFingerprint)?;
    let (_kid, computed_fp) = compute_panel_fingerprint(&panel_spki_der);
    if !crypto_gen::constant_time_eq(&computed_fp, exp_fp)
        || !crypto_gen::constant_time_eq(&bundle.header.panel_fp, exp_fp)
    {
        return Err(BundleRejectReason::UntrustedPanelFingerprint);
    }

    let header_bytes =
        serde_json::to_vec(&bundle.header).map_err(|_| BundleRejectReason::InvalidFormat)?;
    let ciphertext = decode_b64_url_or_std(bundle.ciphertext_b64.trim())
        .map_err(|_| BundleRejectReason::InvalidFormat)?;
    let sig_raw = decode_b64_url_or_std(bundle.panel_sig_b64.trim())
        .map_err(|_| BundleRejectReason::InvalidSignature)?;
    let sig_input = bundle_sig_input(&header_bytes, &ciphertext);
    p256_ecdsa_verify(&panel_vk, &sig_input, &sig_raw)
        .map_err(|_| BundleRejectReason::InvalidSignature)?;

    let local_secret = X25519StaticSecret::from(*device_x25519_priv);
    let local_enc_pub_b64 = B64_URL.encode(X25519PublicKey::from(&local_secret).as_bytes());
    if !crypto_gen::constant_time_eq(&bundle.header.recipient_enc_pub_b64, &local_enc_pub_b64)
        || !crypto_gen::constant_time_eq(
            &bundle.header.recipient_sign_pub_b64,
            device_sign_pub_b64.trim(),
        )
    {
        return Err(BundleRejectReason::WrongRecipient);
    }

    if let Some(exp_nonce) = expected_request_nonce
        && !crypto_gen::constant_time_eq(&bundle.header.request_nonce_b64, exp_nonce.trim())
    {
        return Err(BundleRejectReason::NonceMismatch);
    }

    if bundle.header.bundle_expires_at > 0 && now >= bundle.header.bundle_expires_at {
        return Err(BundleRejectReason::BundleExpired);
    }

    if bundle.header.profile_version <= installed_version {
        return Err(BundleRejectReason::RollbackRejected);
    }

    let eph_pub_bytes = parse_x25519_public_key_b64(&bundle.header.ephemeral_x25519_pub_b64)
        .map_err(|_| BundleRejectReason::DecryptionFailed)?;
    let nonce_raw = decode_b64_url_or_std(bundle.header.nonce_12_b64.trim())
        .map_err(|_| BundleRejectReason::DecryptionFailed)?;
    if nonce_raw.len() != 12 {
        return Err(BundleRejectReason::DecryptionFailed);
    }
    let mut nonce_12 = [0u8; 12];
    nonce_12.copy_from_slice(&nonce_raw);

    let shared = local_secret.diffie_hellman(&X25519PublicKey::from(eph_pub_bytes));
    let aead_key = derive_bundle_key(shared.as_bytes(), &header_bytes)
        .map_err(|_| BundleRejectReason::DecryptionFailed)?;
    let compressed = chacha20_poly1305_decrypt(&aead_key, &nonce_12, &ciphertext, &header_bytes)
        .map_err(|_| BundleRejectReason::DecryptionFailed)?;

    let plain = gunzip_decompressed_capped(&compressed, MAX_BUNDLE_DECOMPRESSED_BYTES)
        .map_err(|_| BundleRejectReason::CorruptPayload)?;
    let payload: Value =
        serde_json::from_slice(&plain).map_err(|_| BundleRejectReason::CorruptPayload)?;

    Ok(OpenedBundle {
        header: bundle.header.clone(),
        payload,
    })
}

pub fn build_offline_version_ack(
    enroll_state: &RouterDeviceEnrollState,
    device_id: &str,
    applied_version: u64,
    bundle_id: &str,
    applied_at: i64,
) -> anyhow::Result<OfflineVersionAckArtifact> {
    let sk = parse_p256_secret_pem(&enroll_state.sign_private_pkcs8_pem)?;
    let msg = canonical_offline_ack_bytes(device_id, applied_version, bundle_id, applied_at);
    let sig = p256_ecdsa_sign(&sk, &msg)?;
    let ack = OfflineVersionAck {
        v: 1,
        kind: "offline_version_ack".to_string(),
        device_id: device_id.trim().to_string(),
        applied_version,
        bundle_id: bundle_id.trim().to_string(),
        applied_at,
        sig_b64: B64_URL.encode(sig),
    };
    let compact = serde_json::to_vec(&ack)?;
    let ack_uri = format!("tachyon://ack/{}", B64_URL.encode(compact));
    let ack_json = crate::store::to_json_string_pretty_via_compact(&ack)?;
    Ok(OfflineVersionAckArtifact { ack_uri, ack_json })
}

// ============================================================================
// Router Profile Application (Preserving Balancers & Local Router Safety)
// ============================================================================

fn sanitize_managed_source_id(sub_id: &str) -> String {
    let suffix: String = sub_id
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let clean = suffix.trim_matches('_');
    if clean.is_empty() {
        "tachyon_enrolled_default".to_string()
    } else {
        format!("tachyon_enrolled_{clean}")
    }
}

#[cfg(test)]
pub fn apply_router_device_profile(
    store: &mut RouterStoreData,
    profile: &Value,
    source_label: Option<&str>,
) -> anyhow::Result<AppliedProfileSummary> {
    apply_router_device_profile_with_nodes(store, profile, source_label, Vec::new())
}

pub fn apply_router_device_profile_with_nodes(
    store: &mut RouterStoreData,
    profile: &Value,
    source_label: Option<&str>,
    pre_parsed_uri_nodes: Vec<ParsedProxyNode>,
) -> anyhow::Result<AppliedProfileSummary> {
    let schema_version = profile
        .get("schema_version")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if schema_version != u64::from(PROTOCOL_VERSION) {
        anyhow::bail!("unsupported device profile schema_version: {schema_version}");
    }
    let sub_id = profile
        .get("sub_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("device profile missing sub_id"))?;
    let profile_version = profile
        .get("profile_version")
        .and_then(Value::as_u64)
        .unwrap_or(1);

    let mut extracted_nodes: Vec<ParsedProxyNode> = Vec::new();
    let mut used_config_outbounds = false;
    if let Some(obs) = profile
        .pointer("/config/outbounds")
        .and_then(Value::as_array)
    {
        let parsed = config_gen::normalize_singbox_json_outbounds(obs);
        if !parsed.is_empty() {
            extracted_nodes = parsed;
            used_config_outbounds = true;
        }
    }

    let uri_list: Vec<String> = profile
        .get("uris")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();

    if !used_config_outbounds && !pre_parsed_uri_nodes.is_empty() {
        let mut taken_tags: HashSet<String> = HashSet::new();
        for mut node in pre_parsed_uri_nodes {
            config_gen::assign_unique_node_tag(&mut node, &mut taken_tags);
            extracted_nodes.push(node);
        }
    }

    if extracted_nodes.is_empty() {
        anyhow::bail!("device profile contains no usable outbound nodes or balancer groups");
    }

    let balancer_count = extracted_nodes
        .iter()
        .filter(|n| {
            n.protocol == "urltest"
                || n.outbound_json.get("type").and_then(Value::as_str) == Some("urltest")
        })
        .count();
    let node_count = extracted_nodes.len().saturating_sub(balancer_count);

    let src_id = sanitize_managed_source_id(sub_id);
    let display_name = source_label
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| format!("Tachyon ({sub_id})"));

    // Clone store so validation failures leave the caller's LKG store completely untouched.
    let mut candidate = Box::new(store.clone());

    let new_proxy_links = if used_config_outbounds {
        Vec::new()
    } else {
        uri_list
    };

    if let Some(existing) = candidate
        .outbound_sources
        .iter_mut()
        .find(|s| s.id == src_id)
    {
        existing.enabled = true;
        existing.name = display_name.clone();
        existing.source_type = "subscription".to_string();
        existing.subscription_urls.clear();
        existing.subscription_update_enabled = false;
        existing.include_urltest_groups = true;
        existing.hide_urltest_group_outbounds = false;
        existing.proxy_links = new_proxy_links;
        existing.cached_nodes = extracted_nodes;
        existing.last_updated_unix = unix_now_secs();
        existing.sub_last_error.clear();
    } else {
        candidate.outbound_sources.push(OutboundSource {
            id: src_id.clone(),
            enabled: true,
            name: display_name.clone(),
            source_type: "subscription".to_string(),
            subscription_update_enabled: false,
            include_urltest_groups: true,
            hide_urltest_group_outbounds: false,
            proxy_links: new_proxy_links,
            cached_nodes: extracted_nodes,
            last_updated_unix: unix_now_secs(),
            ..Default::default()
        });
    }

    // Attach to an empty default proxy section or create a dedicated proxy section
    // only if no existing section references this managed source and no populated
    // user proxy sections are disrupted.
    let already_referenced = candidate
        .sections
        .iter()
        .any(|s| s.outbound_source_refs.iter().any(|r| r == &src_id));
    if !already_referenced {
        if let Some(empty_main) = candidate.sections.iter_mut().find(|s| {
            s.id == "Main"
                && (s.connection_type == "proxy" || s.connection_type.is_empty())
                && s.outbound_source_refs.is_empty()
        }) {
            empty_main.outbound_source_refs.push(src_id.clone());
        } else if !candidate
            .sections
            .iter()
            .any(|s| s.connection_type == "proxy" && !s.outbound_source_refs.is_empty())
        {
            candidate.sections.push(RoutingSection {
                id: format!("sec_{src_id}"),
                enabled: true,
                label: display_name,
                connection_type: "proxy".to_string(),
                action: "proxy".to_string(),
                match_all: true,
                outbound_source_refs: vec![src_id.clone()],
                ..Default::default()
            });
        }
    }

    // Validate compiled core config before accepting candidate state.
    let _compiled = config_gen::compile_core_config(&candidate)?;
    *store = *candidate;

    Ok(AppliedProfileSummary {
        source_id: src_id,
        sub_id: sub_id.to_string(),
        profile_version,
        node_count,
        balancer_count,
    })
}

pub fn build_status_json(enroll_state: &RouterDeviceEnrollState, now: i64) -> Value {
    json!({
        "ok": true,
        "enrolled": enroll_state.is_enrolled(),
        "pending": enroll_state.has_pending(now),
        "device_id": enroll_state.device_id,
        "sub_id": enroll_state.sub_id,
        "device_name": enroll_state.device_name,
        "panel_url": enroll_state.panel_url,
        "panel_fp": enroll_state.panel_fp,
        "panel_pub_key": enroll_state.panel_pub_key,
        "bot_username": enroll_state.bot_username,
        "delivery_mode": enroll_state.delivery_mode,
        "installed_version": enroll_state.installed_version,
        "last_sync_at": enroll_state.last_sync_at,
        "last_sync_channel": enroll_state.last_sync_channel,
        "last_error": enroll_state.last_error,
        "sign_pub_b64": enroll_state.sign_pub_b64,
        "enc_pub_b64": enroll_state.x25519_pub_b64,
        "pending_request_id": enroll_state.pending_request_id,
        "pending_user_code": format_user_code(&enroll_state.pending_user_code),
        "pending_deep_link_tg": enroll_state.pending_deep_link_tg,
        "pending_expires_at": enroll_state.pending_expires_at,
    })
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_to_bytes(hex: &str) -> Vec<u8> {
        let clean: String = hex.chars().filter(|c| !c.is_whitespace()).collect();
        (0..clean.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&clean[i..i + 2], 16).expect("valid hex"))
            .collect()
    }

    #[test]
    fn rfc8439_chacha20_poly1305_aead_vector() {
        // RFC 8439 Section 2.8.2 test vector
        let key: [u8; 32] =
            hex_to_bytes("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f")
                .try_into()
                .unwrap();
        let nonce: [u8; 12] = hex_to_bytes("070000004041424344454647").try_into().unwrap();
        let aad = hex_to_bytes("50515253c0c1c2c3c4c5c6c7");
        let plaintext = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
        let expected_ct = hex_to_bytes(
            "d31a8d34648e60db7b86afbc53ef7ec2a4aded51296e08fea9e2b5a736ee62d6\
             3dbea45e8ca9671282fafb69da92728b1a71de0a9e060b2905d6a5b67ecd3b36\
             92ddbd7f2d778b8c9803aee328091b58fab324e4fad675945585808b4831d7bc\
             3ff4def08e4b7a9de576d26586cec64b6116",
        );
        let expected_tag = hex_to_bytes("1ae10b594f09e26a7e902ecbd0600691");

        let sealed = chacha20_poly1305_encrypt(&key, &nonce, plaintext, &aad);
        assert_eq!(&sealed[..sealed.len() - 16], expected_ct.as_slice());
        assert_eq!(&sealed[sealed.len() - 16..], expected_tag.as_slice());

        let opened = chacha20_poly1305_decrypt(&key, &nonce, &sealed, &aad).unwrap();
        assert_eq!(opened.as_slice(), plaintext);

        let mut bad = sealed.clone();
        bad[0] ^= 0x01;
        assert!(chacha20_poly1305_decrypt(&key, &nonce, &bad, &aad).is_err());
    }

    #[test]
    fn rfc5869_hkdf_sha256_vector() {
        // RFC 5869 Test Case 1
        let ikm = hex_to_bytes("0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b");
        let salt = hex_to_bytes("000102030405060708090a0b0c");
        let info = hex_to_bytes("f0f1f2f3f4f5f6f7f8f9");
        let expected_prk =
            hex_to_bytes("077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5");
        let expected_okm = hex_to_bytes(
            "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf\
             34007208d5b887185865",
        );

        let prk = hkdf_sha256_extract(&salt, &ikm);
        assert_eq!(prk.as_slice(), expected_prk.as_slice());

        let mut okm = vec![0u8; 42];
        hkdf_sha256(&salt, &ikm, &info, &mut okm).unwrap();
        assert_eq!(okm, expected_okm);
    }

    #[test]
    fn rfc1952_gzip_stored_fixed_and_dynamic_huffman() {
        // 1. Stored block roundtrip
        let sample = b"{\"schema_version\":2,\"sub_id\":\"sub_home\",\"uris\":[\"vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443#DE\"]}";
        let gz_stored = gzip_compress_stored(sample);
        let out_stored =
            gunzip_decompressed_capped(&gz_stored, MAX_BUNDLE_DECOMPRESSED_BYTES).unwrap();
        assert_eq!(out_stored.as_slice(), sample);

        // 2. Fixed Huffman block (RFC 1951 BTYPE=01): "Hello" -> bytes [0xf3, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00]
        // Verified CRC32("Hello") = 0xf7d18982, ISIZE = 5
        let gz_fixed: Vec<u8> = vec![
            0x1f, 0x8b, 0x08, 0x00, 0, 0, 0, 0, 0x00, 0x03, // gzip header
            0xf3, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00, // fixed huffman "Hello"
            0x82, 0x89, 0xd1, 0xf7, // CRC32 LE
            0x05, 0x00, 0x00, 0x00, // ISIZE = 5
        ];
        let out_fixed =
            gunzip_decompressed_capped(&gz_fixed, MAX_BUNDLE_DECOMPRESSED_BYTES).unwrap();
        assert_eq!(out_fixed, b"Hello");

        // 3. Real zlib-generated fixed Huffman (BTYPE=01) and dynamic Huffman (BTYPE=10) gzip payloads
        let gz_zlib_fixed = hex_to_bytes(
            "1f8b08000000000000ffab564a54b2522a494ccea8cccfd3c5412bd50200f08483f927000000",
        );
        let out_small =
            gunzip_decompressed_capped(&gz_zlib_fixed, MAX_BUNDLE_DECOMPRESSED_BYTES).unwrap();
        assert_eq!(out_small, b"{\"a\":\"tachyon-tachyon-tachyon-tachyon\"}");

        let gz_zlib_dynamic = hex_to_bytes(
            "1f8b08000000000000ffb5cdc90a83301485e17739eb548cc60ef7554a118754859a4806a188ef5e9016\
             374d17859cc5e5f26fbe05b6e9e55895b33476d00a9431585f97430bda9e5e8f120c8d56f7a1032dd0de\
             d5daabd682ae0bdc739220cc0f692d185cd581a0742b0f1c0c569a591a10f8e59c143ce1699aecbd9cb4\
             7120217206ef3791bf77f8723ec3ca7eb959c0cd22bb79c0cd23bb22e08ac86e11708bc8ee31e0ee3d8e\
             7b0ab87bffdbbdadeb0ba77b139689030000",
        );
        assert_eq!((gz_zlib_dynamic[10] >> 1) & 3, 2);
        let out_zlib_dyn =
            gunzip_decompressed_capped(&gz_zlib_dynamic, MAX_BUNDLE_DECOMPRESSED_BYTES).unwrap();
        let parsed_dyn: Value = serde_json::from_slice(&out_zlib_dyn).unwrap();
        assert_eq!(parsed_dyn["schema_version"], 2);
        assert_eq!(
            parsed_dyn["config"]["outbounds"].as_array().unwrap().len(),
            7
        );

        // Explicit dynamic Huffman block fixture (BTYPE=10, bit0=1, bits1..2=10 => first byte & 0x07 == 0x05):
        // Decompressed payload: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA" (64 * 'A') + "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB" (32 * 'B')
        // Let's verify a real BTYPE=10 stream using bit-writer in test:
        let dynamic_plain = b"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB";
        let gz_dyn_real = build_dynamic_huffman_gzip_for_test(dynamic_plain);
        assert_eq!(gz_dyn_real[10] & 0x07, 0x05); // BFINAL=1, BTYPE=10 (dynamic)
        let out_dyn =
            gunzip_decompressed_capped(&gz_dyn_real, MAX_BUNDLE_DECOMPRESSED_BYTES).unwrap();
        assert_eq!(out_dyn, dynamic_plain);

        // Enforce 8 MiB / custom decompression cap
        assert!(gunzip_decompressed_capped(&gz_dyn_real, 16).is_err());
    }

    fn build_dynamic_huffman_gzip_for_test(plain: &[u8]) -> Vec<u8> {
        // Construct a valid BTYPE=10 dynamic Huffman deflate stream encoding literal bytes
        // using a 2-bit/1-bit/etc. canonical code over alphabet containing all byte symbols in `plain` + EOB (256).
        // Specifically: assign code length 8 to literals 0..=255 and code length 9? Even simpler:
        // Use 1-bit for 'A' (65), 2-bit for 'B' (66), 2-bit for EOB (256)!
        // Lengths: [0..65]=0, [65]=1, [66]=2, [67..256]=0, [256]=2 => HLIT = 257, HDIST = 1 (dist[0]=1).
        // Code length tree: only lengths 0, 1, 2, 18 (repeat zero) appear!
        struct BitWriter {
            buf: Vec<u8>,
            cur: u32,
            cnt: u8,
        }
        impl BitWriter {
            fn write_bits(&mut self, val: u32, n: u8) {
                self.cur |= val << self.cnt;
                self.cnt += n;
                while self.cnt >= 8 {
                    self.buf.push((self.cur & 0xff) as u8);
                    self.cur >>= 8;
                    self.cnt -= 8;
                }
            }
            fn write_huff_msb(&mut self, code: u32, len: u8) {
                for shift in (0..len).rev() {
                    self.write_bits((code >> shift) & 1, 1);
                }
            }
            fn finish(mut self) -> Vec<u8> {
                if self.cnt > 0 {
                    self.buf.push((self.cur & 0xff) as u8);
                }
                self.buf
            }
        }
        // HLIT = 257 -> 0 (257-257), HDIST = 1 -> 0 (1-1), HCLEN = 19 -> 15 (19-4)
        // Code-length alphabet lengths: sym 1=2, sym 2=2, sym 18=1, rest=0!
        // Canonical codes for cl_tree: len 1 => 18: 0 (1 bit); len 2 => 1: 10 (2 bits), 2: 11 (2 bits).
        let mut bw = BitWriter {
            buf: vec![0x1f, 0x8b, 0x08, 0x00, 0, 0, 0, 0, 0x00, 0x03],
            cur: 0,
            cnt: 0,
        };
        bw.write_bits(1, 1); // BFINAL = 1
        bw.write_bits(2, 2); // BTYPE = 10 (dynamic)
        bw.write_bits(0, 5); // HLIT = 257
        bw.write_bits(0, 5); // HDIST = 1
        bw.write_bits(15, 4); // HCLEN = 19
        // CODELEN_ORDER = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15]
        for &sym in &CODELEN_ORDER {
            let l = match sym {
                18 => 1,
                1 | 2 => 2,
                _ => 0,
            };
            bw.write_bits(l, 3);
        }
        // Encode 65 zeros via sym 18 (code 0, 1 bit; extra 7 bits = 65 - 11 = 54)
        bw.write_huff_msb(0, 1);
        bw.write_bits(54, 7);
        // Literal 'A' (65) length = 1 -> cl sym 1 (code 0b10, 2 bits)
        bw.write_huff_msb(0b10, 2);
        // Literal 'B' (66) length = 2 -> cl sym 2 (code 0b11, 2 bits)
        bw.write_huff_msb(0b11, 2);
        // Encode 189 zeros (indices 67..256) via two sym 18 runs: 138 + 51
        bw.write_huff_msb(0, 1);
        bw.write_bits(127, 7); // 11 + 127 = 138 zeros
        bw.write_huff_msb(0, 1);
        bw.write_bits(40, 7); // 11 + 40 = 51 zeros
        // Literal EOB (256) length = 2 -> cl sym 2 (code 0b11, 2 bits)
        bw.write_huff_msb(0b11, 2);
        // Distance[0] length = 1 -> cl sym 1 (code 0b10, 2 bits)
        bw.write_huff_msb(0b10, 2);

        // Literal/length tree: 'A'(65)=len 1 (0), 'B'(66)=len 2 (10), 256=len 2 (11)
        for &b in plain {
            match b {
                b'A' => bw.write_huff_msb(0, 1),
                b'B' => bw.write_huff_msb(0b10, 2),
                _ => panic!("unexpected byte in test"),
            }
        }
        bw.write_huff_msb(0b11, 2); // EOB (256)
        let mut out = bw.finish();
        out.extend_from_slice(&crc32_ieee(plain).to_le_bytes());
        out.extend_from_slice(&(plain.len() as u32).to_le_bytes());
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn seal_test_bundle(
        panel_sk: &SecretKey,
        panel_pub_b64: &str,
        panel_fp: &str,
        panel_key_id: &str,
        rec_enc_pub_b64: &str,
        rec_sign_pub_b64: &str,
        profile_version: u64,
        bundle_expires_at: i64,
        request_nonce_b64: &str,
        inner_profile: &Value,
    ) -> TachyonEncryptedBundle {
        let rec_pub_bytes = parse_x25519_public_key_b64(rec_enc_pub_b64).unwrap();
        let mut eph_raw = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut eph_raw);
        let eph_sk = X25519StaticSecret::from(eph_raw);
        let eph_pub = X25519PublicKey::from(&eph_sk);
        let shared = eph_sk.diffie_hellman(&X25519PublicKey::from(rec_pub_bytes));
        let mut nonce_12 = [0u8; 12];
        rand::rngs::OsRng.fill_bytes(&mut nonce_12);

        let header = EncryptedBundleHeader {
            v: 1,
            kind: if request_nonce_b64.is_empty() {
                "profile_update".to_string()
            } else {
                "offline_enroll_response".to_string()
            },
            bundle_id: "bnd_0123456789abcdef".to_string(),
            panel_key_id: panel_key_id.to_string(),
            panel_fp: panel_fp.to_string(),
            device_id: "dev_0123456789abcdef".to_string(),
            device_name: "OpenWrt-Test".to_string(),
            recipient_enc_pub_b64: rec_enc_pub_b64.to_string(),
            recipient_sign_pub_b64: rec_sign_pub_b64.to_string(),
            platform: "openwrt".to_string(),
            sub_id: "sub_home".to_string(),
            sub_remark: "Home".to_string(),
            delivery_mode: DELIVERY_TG_ONLY.to_string(),
            profile_version,
            issued_at: 1_700_000_000,
            bundle_expires_at,
            sub_expires_at: 0,
            credentials_expires_at: 0,
            request_nonce_b64: request_nonce_b64.to_string(),
            ephemeral_x25519_pub_b64: B64_URL.encode(eph_pub.as_bytes()),
            nonce_12_b64: B64_URL.encode(nonce_12),
        };
        let header_bytes = serde_json::to_vec(&header).unwrap();
        let plain_json = serde_json::to_vec(inner_profile).unwrap();
        let compressed = gzip_compress_stored(&plain_json);
        let aead_key = derive_bundle_key(shared.as_bytes(), &header_bytes).unwrap();
        let ciphertext =
            chacha20_poly1305_encrypt(&aead_key, &nonce_12, &compressed, &header_bytes);
        let sig_input = bundle_sig_input(&header_bytes, &ciphertext);
        let sig = p256_ecdsa_sign(panel_sk, &sig_input).unwrap();
        let _ = panel_pub_b64;

        TachyonEncryptedBundle {
            format: "tachyon-bundle-v1".to_string(),
            header,
            ciphertext_b64: B64_URL.encode(ciphertext),
            panel_sig_b64: B64_URL.encode(sig),
        }
    }

    #[test]
    fn rfc6979_p256_ecdsa_vector() {
        // RFC 6979 Appendix A.2.5 (NIST P-256 + SHA-256)
        let x = hex_to_bytes("c9afa9d845ba75166b5c215767b1d6934e50c3db36e89b127b8a622b120f6721");
        let sk = SecretKey::from_slice(&x).unwrap();
        let pk = sk.public_key();
        let sig_sample = p256_ecdsa_sign(&sk, b"sample").unwrap();
        let expected_sample = hex_to_bytes(
            "efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716\
             f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8",
        );
        assert_eq!(sig_sample.as_slice(), expected_sample.as_slice());
        p256_ecdsa_verify(&pk, b"sample", &sig_sample).unwrap();

        let sig_test = p256_ecdsa_sign(&sk, b"test").unwrap();
        let expected_test = hex_to_bytes(
            "f1abb023518351cd71d881567b1ea663ed3efcf6c5132b354f28d3b0b7d38367\
             019f4113742a2b14bd25926b49c649155f267e60d3814b4c0cc84250e46f0083",
        );
        assert_eq!(sig_test.as_slice(), expected_test.as_slice());
        p256_ecdsa_verify(&pk, b"test", &sig_test).unwrap();
    }

    #[test]
    fn bundle_roundtrip_and_five_rejection_cases() {
        let panel_sk = generate_p256_signing_key().unwrap();
        let panel_spki = panel_sk.public_key().to_public_key_der().unwrap();
        let panel_pub_b64 = B64_URL.encode(panel_spki.as_bytes());
        let (panel_key_id, panel_fp) = compute_panel_fingerprint(panel_spki.as_bytes());

        let mut router = RouterDeviceEnrollState::default();
        ensure_device_keys(&mut router).unwrap();
        let x_priv = parse_x25519_private_b64(&router.x25519_private_b64).unwrap();

        let mut stranger = RouterDeviceEnrollState::default();
        ensure_device_keys(&mut stranger).unwrap();
        let stranger_priv = parse_x25519_private_b64(&stranger.x25519_private_b64).unwrap();

        let req_art =
            build_offline_enroll_request(&mut router, "MainRouter", 1_700_000_000).unwrap();
        assert!(req_art.request_uri.starts_with("tachyon://enroll-req/"));

        let profile = json!({
            "schema_version": 2,
            "device_id": "dev_0123456789abcdef",
            "sub_id": "sub_home",
            "platform": "openwrt",
            "profile_version": 1,
            "format": "openwrt",
            "config": {
                "outbounds": [
                    {
                        "type": "vless",
                        "tag": "DE-Node-1",
                        "server": "198.51.100.10",
                        "server_port": 443,
                        "uuid": "11111111-1111-1111-1111-111111111111"
                    },
                    {
                        "type": "urltest",
                        "tag": "Auto-EU",
                        "outbounds": ["DE-Node-1"],
                        "url": "https://www.gstatic.com/generate_204",
                        "interval": "3m"
                    }
                ],
                "experimental": {
                    "clash_api": {
                        "external_controller": "0.0.0.0:9090"
                    }
                }
            },
            "uris": [
                "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443#DE-Node-1"
            ]
        });

        let bundle = seal_test_bundle(
            &panel_sk,
            &panel_pub_b64,
            &panel_fp,
            &panel_key_id,
            &router.x25519_pub_b64,
            &router.sign_pub_b64,
            1,
            1_700_086_400,
            &router.pending_nonce_b64,
            &profile,
        );

        // 1. Untrusted panel fingerprint
        assert_eq!(
            open_encrypted_bundle(
                &bundle,
                &x_priv,
                &router.sign_pub_b64,
                &panel_pub_b64,
                "TP-0000-0000-0000-0000",
                0,
                Some(&router.pending_nonce_b64),
                1_700_000_010,
            )
            .unwrap_err(),
            BundleRejectReason::UntrustedPanelFingerprint
        );

        // 2. Wrong recipient
        assert_eq!(
            open_encrypted_bundle(
                &bundle,
                &stranger_priv,
                &stranger.sign_pub_b64,
                &panel_pub_b64,
                &panel_fp,
                0,
                Some(&router.pending_nonce_b64),
                1_700_000_010,
            )
            .unwrap_err(),
            BundleRejectReason::WrongRecipient
        );

        // 3. Tampered ciphertext
        let mut tampered = bundle.clone();
        let mut ct_bytes = decode_b64_url_or_std(&tampered.ciphertext_b64).unwrap();
        ct_bytes[0] ^= 0x55;
        tampered.ciphertext_b64 = B64_URL.encode(ct_bytes);
        assert_eq!(
            open_encrypted_bundle(
                &tampered,
                &x_priv,
                &router.sign_pub_b64,
                &panel_pub_b64,
                &panel_fp,
                0,
                Some(&router.pending_nonce_b64),
                1_700_000_010,
            )
            .unwrap_err(),
            BundleRejectReason::InvalidSignature
        );

        // 4. Expired bundle
        assert_eq!(
            open_encrypted_bundle(
                &bundle,
                &x_priv,
                &router.sign_pub_b64,
                &panel_pub_b64,
                &panel_fp,
                0,
                Some(&router.pending_nonce_b64),
                1_700_100_000,
            )
            .unwrap_err(),
            BundleRejectReason::BundleExpired
        );

        // 5. Rollback (installed_version >= profile_version)
        assert_eq!(
            open_encrypted_bundle(
                &bundle,
                &x_priv,
                &router.sign_pub_b64,
                &panel_pub_b64,
                &panel_fp,
                1,
                Some(&router.pending_nonce_b64),
                1_700_000_010,
            )
            .unwrap_err(),
            BundleRejectReason::RollbackRejected
        );

        // Valid open & apply to RouterStoreData
        let opened = open_encrypted_bundle(
            &bundle,
            &x_priv,
            &router.sign_pub_b64,
            &panel_pub_b64,
            &panel_fp,
            0,
            Some(&router.pending_nonce_b64),
            1_700_000_010,
        )
        .unwrap();
        assert_eq!(opened.header.profile_version, 1);

        let mut store = RouterStoreData::empty_base();
        store.settings.listen_port = 8888;
        store.settings.clash_api_secret = "local-router-secret".to_string();
        let summary =
            apply_router_device_profile(&mut store, &opened.payload, Some("Home")).unwrap();
        assert_eq!(summary.source_id, "tachyon_enrolled_sub_home");
        assert_eq!(summary.node_count, 1);
        assert_eq!(summary.balancer_count, 1);
        // Local router admin settings must remain untouched
        assert_eq!(store.settings.listen_port, 8888);
        assert_eq!(store.settings.clash_api_secret, "local-router-secret");

        // Invalid profile leaves LKG store untouched
        let prev_sources_len = store.outbound_sources.len();
        assert!(
            apply_router_device_profile(&mut store, &json!({"schema_version": 99}), None).is_err()
        );
        assert_eq!(store.outbound_sources.len(), prev_sources_len);

        // Offline ACK generation
        let ack = build_offline_version_ack(
            &router,
            &opened.header.device_id,
            1,
            &opened.header.bundle_id,
            1_700_000_020,
        )
        .unwrap();
        assert!(ack.ack_uri.starts_with("tachyon://ack/"));
    }

    #[test]
    fn parse_invite_and_enroll_uris_and_reject_legacy_ticket() {
        let sk = generate_p256_signing_key().unwrap();
        let spki = sk.public_key().to_public_key_der().unwrap();
        let pub_b64 = B64_URL.encode(spki.as_bytes());
        let (_, fp) = compute_panel_fingerprint(spki.as_bytes());

        let invite_json = json!({
            "v": 2,
            "type": "invite",
            "panel_url": "https://panel.example.com/",
            "bot_username": "@my_tachyon_bot",
            "invite_token": "AbCdEf1234567890Xy",
            "panel_pub_key": pub_b64,
            "panel_fp": fp,
            "delivery_mode": "https_tg_fallback",
            "expires_at": 1700604800
        });
        let invite_uri = format!(
            "tachyon://invite/{}",
            B64_URL.encode(serde_json::to_vec(&invite_json).unwrap())
        );
        let parsed = parse_enrollment_uri(&invite_uri).unwrap();
        assert_eq!(parsed.kind, "invite");
        assert_eq!(parsed.panel_url, "https://panel.example.com");
        assert_eq!(parsed.bot_username, "my_tachyon_bot");
        assert_eq!(parsed.token, "AbCdEf1234567890Xy");
        assert_eq!(parsed.panel_fp, fp);

        assert!(parse_enrollment_uri("tachyon://ticket/eyJ2IjoxfQ").is_err());
    }

    #[test]
    fn nand_safe_persistence_skips_redundant_writes() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_dev_enroll_nand_{}_{}",
            std::process::id(),
            unix_now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("device_auth.json");

        let mut st = RouterDeviceEnrollState::default();
        ensure_device_keys(&mut st).unwrap();
        assert!(save_device_auth_state_if_changed(&path, &st).unwrap());
        assert!(!save_device_auth_state_if_changed(&path, &st).unwrap());

        let loaded = load_device_auth_state_readonly(&path);
        assert_eq!(loaded.sign_pub_b64, st.sign_pub_b64);
        assert_eq!(loaded.x25519_pub_b64, st.x25519_pub_b64);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
