//! Incremental delta updates (TDLT) and TSRS v2 binary codec for rule-sets.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;

#[allow(dead_code)]
pub const TSRS_MAGIC: &[u8; 4] = b"TSRS";
#[allow(dead_code)]
pub const TSRS_VERSION: u32 = 2;

pub const TDLT_MAGIC: &[u8; 4] = b"TDLT";
pub const TDLT_VERSION: u32 = 1;

pub const DOMAIN_BLOCK_SIZE: usize = 128;
pub const DOM_FLAG_EXACT: u8 = 0x01;
pub const DOM_FLAG_SUFFIX: u8 = 0x02;

pub const HEADER_FLAG_HAS_EXTRA: u32 = 0x01;
pub const HEADER_FLAG_DOM_DICT: u32 = 0x02;
pub const HEADER_FLAG_V6_64BIT: u32 = 0x04;
pub const HEADER_SIZE: usize = 96;

pub const OP_ADD_DOMAIN: u8 = 0x01;
pub const OP_DEL_DOMAIN: u8 = 0x02;
pub const OP_ADD_SUFFIX: u8 = 0x03;
pub const OP_DEL_SUFFIX: u8 = 0x04;
pub const OP_ADD_KEYWORD: u8 = 0x05;
pub const OP_DEL_KEYWORD: u8 = 0x06;
pub const OP_ADD_CIDR: u8 = 0x07;
pub const OP_DEL_CIDR: u8 = 0x08;
pub const OP_ADD_PORT: u8 = 0x09;
pub const OP_DEL_PORT: u8 = 0x0A;

const MAX_DELTA_PATCH_BYTES: usize = 128 * 1024 * 1024;
const MAX_DELTA_OPS: usize = 4_000_000;

/// 87 unused 7-bit ASCII codes (`2..128` excluding valid reversed domain bytes
/// `{1, 45, 46, 48..=57, 95, 97..=122}`).
pub const UNUSED_7BIT_CODES: [u8; 87] = [
    2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27,
    28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 47, 58, 59, 60, 61, 62, 63,
    64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87,
    88, 89, 90, 91, 92, 93, 94, 96, 123, 124, 125, 126, 127,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeltaError {
    InvalidMagic,
    InvalidVersion,
    PayloadTooShort,
    BaseHashMismatch {
        expected: [u8; 32],
        actual: [u8; 32],
    },
    TargetHashMismatch {
        expected: [u8; 32],
        actual: [u8; 32],
    },
    BaseParseFailed,
    MalformedOperation,
}

impl std::fmt::Display for DeltaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidMagic => write!(f, "invalid delta patch magic"),
            Self::InvalidVersion => write!(f, "unsupported delta patch version"),
            Self::PayloadTooShort => write!(f, "delta patch payload truncated"),
            Self::BaseHashMismatch { .. } => write!(f, "base rule-set hash mismatch"),
            Self::TargetHashMismatch { .. } => {
                write!(f, "target rule-set hash verification failed")
            }
            Self::BaseParseFailed => write!(f, "failed to parse base rule-set"),
            Self::MalformedOperation => write!(f, "malformed delta operation"),
        }
    }
}

impl std::error::Error for DeltaError {}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CatalogIndex {
    #[serde(default)]
    #[allow(dead_code)]
    pub version: u32,
    #[serde(default)]
    #[allow(dead_code)]
    pub generated_at: String,
    #[serde(default)]
    pub lists: Vec<CatalogEntry>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CatalogEntry {
    pub id: String,
    #[serde(default)]
    #[allow(dead_code)]
    pub kind: String,
    #[serde(default)]
    pub files: CatalogFiles,
    #[serde(default)]
    pub sha256_trs: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    pub size_trs: Option<u64>,
    #[serde(default)]
    pub base_sha256_trs_delta: Option<String>,
    #[serde(default)]
    pub sha256_trs_delta: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    pub size_trs_delta: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct CatalogFiles {
    #[serde(default)]
    #[allow(dead_code)]
    pub trs: Option<String>,
    #[serde(default)]
    pub trs_delta: Option<String>,
}

pub fn sha256_digest(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().into()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = sha256_digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn parse_catalog_json(bytes: &[u8]) -> Option<CatalogIndex> {
    crate::store::from_json_slice_via_value::<CatalogIndex>(bytes).ok()
}

#[derive(Clone, Copy, Debug)]
struct DomToken {
    bytes: [u8; 15],
    len: u8,
}

impl DomToken {
    const fn identity_table() -> [Self; 128] {
        let mut table = [Self {
            bytes: [0u8; 15],
            len: 1,
        }; 128];
        let mut i = 0;
        while i < 128 {
            table[i].bytes[0] = i as u8;
            table[i].len = 1;
            i += 1;
        }
        table
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Header {
    flags: u32,
    total_rules: u32,
    kw_bloom: u64,
    dom_blocks_offset: u32,
    dom_blocks_count: u32,
    dom_data_offset: u32,
    dom_data_len: u32,
    keywords_offset: u32,
    keywords_count: u32,
    v4_dir_offset: u32,
    v4_intervals_offset: u32,
    v4_count: u32,
    v6_dir_offset: u32,
    v6_intervals_offset: u32,
    v6_count: u32,
    dest_ports_offset: u32,
    dest_ports_count: u32,
    string_table_offset: u32,
    string_table_len: u32,
    extra_offset: u32,
    extra_len: u32,
}

fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    let slice: [u8; 4] = bytes.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(slice))
}

fn read_u16_le(bytes: &[u8], off: usize) -> Option<u16> {
    let slice: [u8; 2] = bytes.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(slice))
}

fn read_u64_le(bytes: &[u8], off: usize) -> Option<u64> {
    let slice: [u8; 8] = bytes.get(off..off + 8)?.try_into().ok()?;
    Some(u64::from_le_bytes(slice))
}

impl Header {
    fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < HEADER_SIZE || &bytes[0..4] != TSRS_MAGIC {
            return None;
        }
        let version = read_u32_le(bytes, 4)?;
        if version != TSRS_VERSION {
            return None;
        }
        Some(Self {
            flags: read_u32_le(bytes, 8)?,
            total_rules: read_u32_le(bytes, 12)?,
            kw_bloom: read_u64_le(bytes, 16)?,
            dom_blocks_offset: read_u32_le(bytes, 24)?,
            dom_blocks_count: read_u32_le(bytes, 28)?,
            dom_data_offset: read_u32_le(bytes, 32)?,
            dom_data_len: read_u32_le(bytes, 36)?,
            keywords_offset: read_u32_le(bytes, 40)?,
            keywords_count: read_u32_le(bytes, 44)?,
            v4_dir_offset: read_u32_le(bytes, 48)?,
            v4_intervals_offset: read_u32_le(bytes, 52)?,
            v4_count: read_u32_le(bytes, 56)?,
            v6_dir_offset: read_u32_le(bytes, 60)?,
            v6_intervals_offset: read_u32_le(bytes, 64)?,
            v6_count: read_u32_le(bytes, 68)?,
            dest_ports_offset: read_u32_le(bytes, 72)?,
            dest_ports_count: read_u32_le(bytes, 76)?,
            string_table_offset: read_u32_le(bytes, 80)?,
            string_table_len: read_u32_le(bytes, 84)?,
            extra_offset: read_u32_le(bytes, 88)?,
            extra_len: read_u32_le(bytes, 92)?,
        })
    }

    fn write_to(&self, out: &mut [u8]) {
        out[0..4].copy_from_slice(TSRS_MAGIC);
        out[4..8].copy_from_slice(&TSRS_VERSION.to_le_bytes());
        out[8..12].copy_from_slice(&self.flags.to_le_bytes());
        out[12..16].copy_from_slice(&self.total_rules.to_le_bytes());
        out[16..24].copy_from_slice(&self.kw_bloom.to_le_bytes());
        out[24..28].copy_from_slice(&self.dom_blocks_offset.to_le_bytes());
        out[28..32].copy_from_slice(&self.dom_blocks_count.to_le_bytes());
        out[32..36].copy_from_slice(&self.dom_data_offset.to_le_bytes());
        out[36..40].copy_from_slice(&self.dom_data_len.to_le_bytes());
        out[40..44].copy_from_slice(&self.keywords_offset.to_le_bytes());
        out[44..48].copy_from_slice(&self.keywords_count.to_le_bytes());
        out[48..52].copy_from_slice(&self.v4_dir_offset.to_le_bytes());
        out[52..56].copy_from_slice(&self.v4_intervals_offset.to_le_bytes());
        out[56..60].copy_from_slice(&self.v4_count.to_le_bytes());
        out[60..64].copy_from_slice(&self.v6_dir_offset.to_le_bytes());
        out[64..68].copy_from_slice(&self.v6_intervals_offset.to_le_bytes());
        out[68..72].copy_from_slice(&self.v6_count.to_le_bytes());
        out[72..76].copy_from_slice(&self.dest_ports_offset.to_le_bytes());
        out[76..80].copy_from_slice(&self.dest_ports_count.to_le_bytes());
        out[80..84].copy_from_slice(&self.string_table_offset.to_le_bytes());
        out[84..88].copy_from_slice(&self.string_table_len.to_le_bytes());
        out[88..92].copy_from_slice(&self.extra_offset.to_le_bytes());
        out[92..96].copy_from_slice(&self.extra_len.to_le_bytes());
    }
}

#[derive(Clone, Copy, Debug)]
struct DomainBlockIndex {
    first_prefix_be: u32,
    block_offset: u32,
}

pub struct TsrsView<'a> {
    header: Header,
    dom_blocks: Vec<DomainBlockIndex>,
    dom_data: &'a [u8],
    keywords: Vec<(u32, u16)>,
    dest_v4: Vec<(u32, u32)>,
    dest_v6_32: Vec<(u128, u128)>,
    dest_v6_64: Vec<(u64, u64)>,
    dest_ports: Vec<(u16, u16)>,
    string_table: &'a [u8],
    extra_bytes: &'a [u8],
}

impl<'a> TsrsView<'a> {
    fn bytes_at(bytes: &'a [u8], offset: usize, len: usize) -> Option<&'a [u8]> {
        if len == 0 {
            return Some(&[]);
        }
        let end = offset.checked_add(len)?;
        bytes.get(offset..end)
    }

    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let header = Header::parse(bytes)?;

        let dom_blocks_raw = Self::bytes_at(
            bytes,
            header.dom_blocks_offset as usize,
            (header.dom_blocks_count as usize).checked_mul(8)?,
        )?;
        let mut dom_blocks = Vec::with_capacity(header.dom_blocks_count as usize);
        for chunk in dom_blocks_raw.as_chunks::<8>().0 {
            dom_blocks.push(DomainBlockIndex {
                first_prefix_be: read_u32_le(chunk, 0)?,
                block_offset: read_u32_le(chunk, 4)?,
            });
        }

        let dom_data = Self::bytes_at(
            bytes,
            header.dom_data_offset as usize,
            header.dom_data_len as usize,
        )?;

        let kw_raw = Self::bytes_at(
            bytes,
            header.keywords_offset as usize,
            (header.keywords_count as usize).checked_mul(8)?,
        )?;
        let mut keywords = Vec::with_capacity(header.keywords_count as usize);
        for chunk in kw_raw.as_chunks::<8>().0 {
            keywords.push((read_u32_le(chunk, 0)?, read_u16_le(chunk, 4)?));
        }

        let v4_count = header.v4_count as usize;
        if v4_count > 0 && header.v4_dir_offset > 0 {
            let _ = Self::bytes_at(bytes, header.v4_dir_offset as usize, 257 * 4)?;
        }
        let v4_raw = Self::bytes_at(
            bytes,
            header.v4_intervals_offset as usize,
            v4_count.checked_mul(8)?,
        )?;
        let mut dest_v4 = Vec::with_capacity(v4_count);
        for chunk in v4_raw.as_chunks::<8>().0 {
            dest_v4.push((read_u32_le(chunk, 0)?, read_u32_le(chunk, 4)?));
        }

        let v6_count = header.v6_count as usize;
        if v6_count > 0 && header.v6_dir_offset > 0 {
            let _ = Self::bytes_at(bytes, header.v6_dir_offset as usize, 257 * 4)?;
        }
        let is_v6_64 = (header.flags & HEADER_FLAG_V6_64BIT) != 0;
        let mut dest_v6_32 = Vec::new();
        let mut dest_v6_64 = Vec::new();
        if is_v6_64 {
            let v6_raw = Self::bytes_at(
                bytes,
                header.v6_intervals_offset as usize,
                v6_count.checked_mul(16)?,
            )?;
            dest_v6_64.reserve(v6_count);
            for chunk in v6_raw.as_chunks::<16>().0 {
                dest_v6_64.push((read_u64_le(chunk, 0)?, read_u64_le(chunk, 8)?));
            }
        } else {
            let v6_raw = Self::bytes_at(
                bytes,
                header.v6_intervals_offset as usize,
                v6_count.checked_mul(32)?,
            )?;
            dest_v6_32.reserve(v6_count);
            for chunk in v6_raw.as_chunks::<32>().0 {
                let s: [u8; 16] = chunk[0..16].try_into().ok()?;
                let e: [u8; 16] = chunk[16..32].try_into().ok()?;
                dest_v6_32.push((u128::from_be_bytes(s), u128::from_be_bytes(e)));
            }
        }

        let ports_raw = Self::bytes_at(
            bytes,
            header.dest_ports_offset as usize,
            (header.dest_ports_count as usize).checked_mul(4)?,
        )?;
        let mut dest_ports = Vec::with_capacity(header.dest_ports_count as usize);
        for chunk in ports_raw.as_chunks::<4>().0 {
            dest_ports.push((read_u16_le(chunk, 0)?, read_u16_le(chunk, 2)?));
        }

        let string_table = Self::bytes_at(
            bytes,
            header.string_table_offset as usize,
            header.string_table_len as usize,
        )?;
        let extra_bytes = Self::bytes_at(
            bytes,
            header.extra_offset as usize,
            header.extra_len as usize,
        )?;

        Some(Self {
            header,
            dom_blocks,
            dom_data,
            keywords,
            dest_v4,
            dest_v6_32,
            dest_v6_64,
            dest_ports,
            string_table,
            extra_bytes,
        })
    }

    fn decode_dom_dict(&self) -> [DomToken; 128] {
        let mut dict = DomToken::identity_table();
        if (self.header.flags & HEADER_FLAG_DOM_DICT) == 0 || self.dom_data.is_empty() {
            return dict;
        }
        let num = self.dom_data[0] as usize;
        let mut pos = 1usize;
        for _ in 0..num {
            if pos + 2 > self.dom_data.len() {
                break;
            }
            let code = self.dom_data[pos] as usize;
            let tlen = self.dom_data[pos + 1] as usize;
            pos += 2;
            if code >= 128 || tlen == 0 || tlen > 15 || pos + tlen > self.dom_data.len() {
                break;
            }
            dict[code].bytes[..tlen].copy_from_slice(&self.dom_data[pos..pos + tlen]);
            dict[code].len = tlen as u8;
            pos += tlen;
        }
        dict
    }

    fn block_slice(&self, blk_idx: usize) -> Option<&'a [u8]> {
        let blk = self.dom_blocks.get(blk_idx)?;
        let start = blk.block_offset as usize;
        let end = if blk_idx + 1 < self.dom_blocks.len() {
            self.dom_blocks[blk_idx + 1].block_offset as usize
        } else {
            self.dom_data.len()
        };
        if start <= end && end <= self.dom_data.len() {
            Some(&self.dom_data[start..end])
        } else {
            None
        }
    }

    pub fn for_each_domain_entry<F: FnMut(String, u8)>(&self, mut f: F) {
        let dict = self.decode_dom_dict();
        let mut cur = [0u8; 256];
        for blk_idx in 0..self.dom_blocks.len() {
            let Some(block) = self.block_slice(blk_idx) else {
                continue;
            };
            let mut pos = 0usize;
            let mut cur_len = 0usize;
            while pos < block.len() {
                let hdr = block[pos];
                pos += 1;
                let flags = hdr >> 6;
                let mut shared = (hdr & 0x3F) as usize;
                if shared == 63 {
                    if pos >= block.len() {
                        break;
                    }
                    shared += block[pos] as usize;
                    pos += 1;
                }
                if shared > cur_len {
                    break;
                }
                let mut key_len = shared;
                let mut ok = true;
                while pos < block.len() {
                    let tb = block[pos];
                    pos += 1;
                    let is_last = (tb & 0x80) != 0;
                    let tok = &dict[(tb & 0x7F) as usize];
                    let tlen = tok.len as usize;
                    if key_len + tlen > 256 {
                        ok = false;
                        break;
                    }
                    cur[key_len..key_len + tlen].copy_from_slice(&tok.bytes[..tlen]);
                    key_len += tlen;
                    if is_last {
                        break;
                    }
                }
                if !ok {
                    break;
                }
                cur_len = key_len;
                f(decode_reversed_domain(&cur[..cur_len]), flags);
            }
        }
    }

    pub fn preview_items(&self, limit: usize) -> (Vec<String>, usize) {
        let mut items = Vec::new();
        let mut total = 0usize;

        self.for_each_domain_entry(|domain, flags| {
            total = total.saturating_add(1);
            if items.len() < limit {
                if (flags & DOM_FLAG_SUFFIX) != 0 {
                    items.push(format!("*.{domain}"));
                } else {
                    items.push(domain);
                }
            }
        });

        for &(offset, len) in &self.keywords {
            total = total.saturating_add(1);
            if items.len() < limit
                && let Some(slice) =
                    Self::bytes_at(self.string_table, offset as usize, len as usize)
            {
                items.push(format!("keyword:{}", String::from_utf8_lossy(slice)));
            }
        }

        for &(start, end) in &self.dest_v4 {
            total = total.saturating_add(1);
            if items.len() < limit {
                items.push(format_ipv4_interval(start, end));
            }
        }

        for &(start, end) in &self.dest_v6_32 {
            total = total.saturating_add(1);
            if items.len() < limit {
                items.push(format_ipv6_interval(start, end));
            }
        }

        for &(start_hi, end_hi) in &self.dest_v6_64 {
            total = total.saturating_add(1);
            if items.len() < limit {
                let start = (start_hi as u128) << 64;
                let end = ((end_hi as u128) << 64) | 0xFFFF_FFFF_FFFF_FFFF;
                items.push(format_ipv6_interval(start, end));
            }
        }

        for &(start, end) in &self.dest_ports {
            total = total.saturating_add(1);
            if items.len() < limit {
                if start == end {
                    items.push(format!("port:{start}"));
                } else {
                    items.push(format!("port:{start}-{end}"));
                }
            }
        }

        (items, total)
    }
}

fn format_ipv4_interval(start: u32, end: u32) -> String {
    if start == end {
        return std::net::Ipv4Addr::from(start).to_string();
    }
    let prefix = (start ^ end).leading_zeros();
    let mask = if prefix == 0 {
        0
    } else {
        !0u32 << (32 - prefix)
    };
    if (start & mask) == start && (end | !mask) == end {
        format!("{}/{prefix}", std::net::Ipv4Addr::from(start))
    } else {
        format!(
            "{}-{}",
            std::net::Ipv4Addr::from(start),
            std::net::Ipv4Addr::from(end)
        )
    }
}

fn format_ipv6_interval(start: u128, end: u128) -> String {
    if start == end {
        return std::net::Ipv6Addr::from(start).to_string();
    }
    let prefix = (start ^ end).leading_zeros();
    let mask = if prefix == 0 {
        0
    } else {
        !0u128 << (128 - prefix)
    };
    if (start & mask) == start && (end | !mask) == end {
        format!("{}/{prefix}", std::net::Ipv6Addr::from(start))
    } else {
        format!(
            "{}-{}",
            std::net::Ipv6Addr::from(start),
            std::net::Ipv6Addr::from(end)
        )
    }
}

#[inline]
const fn trigram_bit(b0: u8, b1: u8, b2: u8) -> u64 {
    let h = (b0 as u32)
        .wrapping_mul(31)
        .wrapping_add(b1 as u32)
        .wrapping_mul(31)
        .wrapping_add(b2 as u32);
    1u64 << (h & 63)
}

#[inline]
fn is_valid_tsrs_domain_byte(b: u8) -> bool {
    matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.')
}

#[inline]
fn is_valid_tsrs_rev_byte(b: u8) -> bool {
    b == 1 || matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_')
}

#[inline]
fn normalize_tsrs_domain(raw: &str) -> Option<String> {
    let d = raw.trim().trim_matches('.').to_ascii_lowercase();
    if d.is_empty() || d.len() > 255 || !d.bytes().all(is_valid_tsrs_domain_byte) {
        return None;
    }
    Some(d)
}

#[inline]
fn encode_reversed_domain(domain: &str) -> Vec<u8> {
    let d = domain.trim().trim_matches('.');
    d.bytes()
        .rev()
        .map(|b| {
            let low = b.to_ascii_lowercase();
            if low == b'.' { 1 } else { low }
        })
        .collect()
}

#[inline]
fn decode_reversed_domain(rev_key: &[u8]) -> String {
    let bytes: Vec<u8> = rev_key
        .iter()
        .rev()
        .map(|&b| if b == 1 { b'.' } else { b })
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

#[inline]
fn prefix_be_u32(rev_key: &[u8]) -> u32 {
    let mut buf = [0u8; 4];
    let n = rev_key.len().min(4);
    let mut i = 0;
    while i < n {
        buf[i] = rev_key[i];
        i += 1;
    }
    u32::from_be_bytes(buf)
}

pub struct RuleSetCompiler {
    domains: HashSet<String>,
    suffixes: HashSet<String>,
    keywords: HashSet<String>,
    v4_intervals: Vec<(u32, u32)>,
    v4_del_pending: Vec<(u32, u32)>,
    v6_intervals: Vec<(u128, u128)>,
    v6_del_pending: Vec<(u128, u128)>,
    port_intervals: Vec<(u16, u16)>,
    port_del_pending: Vec<(u16, u16)>,
    extra_rules: Vec<Value>,
    total_rules: usize,
}

impl Default for RuleSetCompiler {
    fn default() -> Self {
        Self::new()
    }
}

impl RuleSetCompiler {
    pub fn new() -> Self {
        Self {
            domains: HashSet::new(),
            suffixes: HashSet::new(),
            keywords: HashSet::new(),
            v4_intervals: Vec::new(),
            v4_del_pending: Vec::new(),
            v6_intervals: Vec::new(),
            v6_del_pending: Vec::new(),
            port_intervals: Vec::new(),
            port_del_pending: Vec::new(),
            extra_rules: Vec::new(),
            total_rules: 0,
        }
    }

    pub fn set_total_rules(&mut self, count: usize) {
        self.total_rules = count;
    }

    pub fn add_domain(&mut self, domain: &str) {
        if let Some(d) = normalize_tsrs_domain(domain) {
            self.domains.insert(d);
        }
    }

    pub fn remove_domain(&mut self, domain: &str) {
        if let Some(d) = normalize_tsrs_domain(domain) {
            self.domains.remove(&d);
        }
    }

    pub fn add_suffix(&mut self, suffix: &str) {
        if let Some(s) = normalize_tsrs_domain(suffix) {
            self.suffixes.insert(s);
        }
    }

    pub fn remove_suffix(&mut self, suffix: &str) {
        if let Some(s) = normalize_tsrs_domain(suffix) {
            self.suffixes.remove(&s);
        }
    }

    pub fn add_keyword(&mut self, keyword: &str) {
        let k = keyword.trim().to_ascii_lowercase();
        if !k.is_empty() {
            self.keywords.insert(k);
        }
    }

    pub fn remove_keyword(&mut self, keyword: &str) {
        let k = keyword.trim().to_ascii_lowercase();
        self.keywords.remove(&k);
    }

    fn flush_v4_deletes(&mut self) {
        if self.v4_del_pending.is_empty() {
            return;
        }
        let base = merge_intervals(std::mem::take(&mut self.v4_intervals));
        let dels = merge_intervals(std::mem::take(&mut self.v4_del_pending));
        self.v4_intervals = subtract_sorted(&base, &dels);
    }

    fn flush_v6_deletes(&mut self) {
        if self.v6_del_pending.is_empty() {
            return;
        }
        let base = merge_intervals(std::mem::take(&mut self.v6_intervals));
        let dels = merge_intervals(std::mem::take(&mut self.v6_del_pending));
        self.v6_intervals = subtract_sorted(&base, &dels);
    }

    fn flush_port_deletes(&mut self) {
        if self.port_del_pending.is_empty() {
            return;
        }
        let base = merge_intervals(std::mem::take(&mut self.port_intervals));
        let dels = merge_intervals(std::mem::take(&mut self.port_del_pending));
        self.port_intervals = subtract_sorted(&base, &dels);
    }

    pub fn add_v4_interval(&mut self, start: u32, end: u32) {
        if start <= end {
            self.flush_v4_deletes();
            self.v4_intervals.push((start, end));
        }
    }

    pub fn add_v6_interval(&mut self, start: u128, end: u128) {
        if start <= end {
            self.flush_v6_deletes();
            self.v6_intervals.push((start, end));
        }
    }

    pub fn add_cidr(&mut self, cidr: &str) {
        match parse_cidr_bounds(cidr) {
            Some(ParsedCidr::V4(start, end)) => self.add_v4_interval(start, end),
            Some(ParsedCidr::V6(start, end)) => self.add_v6_interval(start, end),
            None => {}
        }
    }

    pub fn remove_cidr(&mut self, cidr: &str) {
        match parse_cidr_bounds(cidr) {
            Some(ParsedCidr::V4(del_s, del_e)) if del_s <= del_e => {
                self.v4_del_pending.push((del_s, del_e));
            }
            Some(ParsedCidr::V6(del_s, del_e)) if del_s <= del_e => {
                self.v6_del_pending.push((del_s, del_e));
            }
            _ => {}
        }
    }

    pub fn add_port_range(&mut self, start: u16, end: u16) {
        if start <= end {
            self.flush_port_deletes();
            self.port_intervals.push((start, end));
        }
    }

    pub fn remove_port_range(&mut self, del_s: u16, del_e: u16) {
        if del_s <= del_e {
            self.port_del_pending.push((del_s, del_e));
        }
    }

    pub fn add_extra_rule(&mut self, rule: Value) {
        self.extra_rules.push(rule);
    }

    /// Compile into binary TSRS v2 image matching `tachyon-core` byte-for-byte.
    pub fn finish(mut self) -> Vec<u8> {
        self.flush_v4_deletes();
        self.flush_v6_deletes();
        self.flush_port_deletes();

        let mut rev_map: BTreeMap<Vec<u8>, u8> = BTreeMap::new();
        for d in &self.domains {
            let rev = encode_reversed_domain(d);
            if !rev.is_empty() && rev.iter().all(|&b| is_valid_tsrs_rev_byte(b)) {
                *rev_map.entry(rev).or_insert(0) |= DOM_FLAG_EXACT;
            }
        }
        for s in &self.suffixes {
            let rev = encode_reversed_domain(s);
            if !rev.is_empty() && rev.iter().all(|&b| is_valid_tsrs_rev_byte(b)) {
                *rev_map.entry(rev).or_insert(0) |= DOM_FLAG_SUFFIX;
            }
        }

        let mut kept_keys: Vec<(Vec<u8>, u8)> = Vec::with_capacity(rev_map.len());
        let mut active_suffix: Option<Vec<u8>> = None;
        for (rev_key, flags) in rev_map {
            if let Some(ref suf) = active_suffix {
                if rev_key.len() > suf.len()
                    && rev_key[suf.len()] == 1
                    && rev_key.starts_with(suf.as_slice())
                {
                    continue;
                }
                active_suffix = None;
            }
            if (flags & DOM_FLAG_SUFFIX) != 0 {
                active_suffix = Some(rev_key.clone());
            }
            kept_keys.push((rev_key, flags));
        }

        let mut dom_blocks: Vec<DomainBlockIndex> =
            Vec::with_capacity(kept_keys.len().div_ceil(DOMAIN_BLOCK_SIZE));
        let mut dom_data: Vec<u8> = Vec::with_capacity(kept_keys.len() * 8 + 1024);
        let mut use_dom_dict = false;

        if !kept_keys.is_empty() {
            use_dom_dict = true;
            let mut raw_suffixes: Vec<&[u8]> = Vec::with_capacity(kept_keys.len());
            for chunk in kept_keys.chunks(DOMAIN_BLOCK_SIZE) {
                let mut prev_key: &[u8] = &[];
                for (idx, (key, _)) in chunk.iter().enumerate() {
                    let shared = if idx == 0 {
                        0
                    } else {
                        prev_key
                            .iter()
                            .zip(key.iter())
                            .take_while(|(a, b)| a == b)
                            .count()
                            .min(255)
                    };
                    raw_suffixes.push(&key[shared..]);
                    prev_key = key;
                }
            }

            let dict_tokens = build_dom_dictionary(&raw_suffixes);
            dom_data.push(dict_tokens.len() as u8);
            for (code, tok) in &dict_tokens {
                dom_data.push(*code);
                dom_data.push(tok.len() as u8);
                dom_data.extend_from_slice(tok);
            }

            let mut by_first: [Vec<(&[u8], u8)>; 128] = std::array::from_fn(|_| Vec::new());
            for (code, tok) in &dict_tokens {
                if let Some(&first) = tok.first()
                    && (first as usize) < 128
                {
                    by_first[first as usize].push((tok.as_slice(), *code));
                }
            }
            for bucket in &mut by_first {
                bucket.sort_unstable_by_key(|(a, _)| std::cmp::Reverse(a.len()));
            }

            let mut tok_buf: Vec<u8> = Vec::with_capacity(256);
            for chunk in kept_keys.chunks(DOMAIN_BLOCK_SIZE) {
                let block_offset = dom_data.len() as u32;
                let first_prefix_be = prefix_be_u32(&chunk[0].0);
                let mut prev_key: &[u8] = &[];

                for (idx, (key, flags)) in chunk.iter().enumerate() {
                    let shared = if idx == 0 {
                        0
                    } else {
                        prev_key
                            .iter()
                            .zip(key.iter())
                            .take_while(|(a, b)| a == b)
                            .count()
                            .min(255)
                    };
                    let suffix_bytes = &key[shared..];

                    if shared < 63 {
                        dom_data.push((flags << 6) | (shared as u8));
                    } else {
                        dom_data.push((flags << 6) | 63);
                        dom_data.push((shared - 63) as u8);
                    }

                    tok_buf.clear();
                    let mut p = 0usize;
                    let slen = suffix_bytes.len();
                    while p < slen {
                        let b0 = suffix_bytes[p] as usize;
                        let rem = &suffix_bytes[p..];
                        let mut matched_code = 0u8;
                        let mut matched_len = 0usize;
                        if b0 < 128 {
                            for &(tok, code) in &by_first[b0] {
                                if rem.starts_with(tok) {
                                    matched_code = code;
                                    matched_len = tok.len();
                                    break;
                                }
                            }
                        }
                        if matched_len > 0 {
                            tok_buf.push(matched_code);
                            p += matched_len;
                        } else {
                            tok_buf.push(suffix_bytes[p]);
                            p += 1;
                        }
                    }
                    if let Some(last) = tok_buf.last_mut() {
                        *last |= 0x80;
                    }
                    dom_data.extend_from_slice(&tok_buf);
                    prev_key = key;
                }

                dom_blocks.push(DomainBlockIndex {
                    first_prefix_be,
                    block_offset,
                });
            }
        }

        let mut string_table = Vec::new();
        let mut sorted_keywords: Vec<String> = self.keywords.into_iter().collect();
        sorted_keywords.sort_unstable();
        let mut keyword_entries: Vec<(u32, u16)> = Vec::with_capacity(sorted_keywords.len());
        let mut kw_bloom = 0u64;
        let mut has_short_kw = false;

        for k in &sorted_keywords {
            let offset = string_table.len() as u32;
            let bytes = k.as_bytes();
            if bytes.len() < 3 {
                has_short_kw = true;
            } else {
                kw_bloom |= trigram_bit(bytes[0], bytes[1], bytes[2]);
            }
            string_table.extend_from_slice(bytes);
            keyword_entries.push((offset, bytes.len() as u16));
        }
        if has_short_kw {
            kw_bloom = u64::MAX;
        }

        let merged_v4 = merge_intervals(self.v4_intervals);
        let mut v4_dir = [0u32; 257];
        if !merged_v4.is_empty() {
            for octet in 0..256u32 {
                let idx = merged_v4.partition_point(|&(start, _)| (start >> 24) < octet);
                v4_dir[octet as usize] = idx as u32;
            }
            v4_dir[256] = merged_v4.len() as u32;
        }

        let merged_v6 = merge_intervals(self.v6_intervals);
        let v6_is_64bit = !merged_v6.is_empty()
            && merged_v6.iter().all(|&(s, e)| {
                (s & 0xFFFF_FFFF_FFFF_FFFF) == 0
                    && (e & 0xFFFF_FFFF_FFFF_FFFF) == 0xFFFF_FFFF_FFFF_FFFF
            });
        let mut v6_dir = [0u32; 257];
        if !merged_v6.is_empty() {
            for byte0 in 0..256u128 {
                let idx = merged_v6.partition_point(|&(start, _)| (start >> 120) < byte0);
                v6_dir[byte0 as usize] = idx as u32;
            }
            v6_dir[256] = merged_v6.len() as u32;
        }

        let merged_ports = merge_intervals(self.port_intervals);

        let extra_bytes = if self.extra_rules.is_empty() {
            Vec::new()
        } else {
            serde_json::to_vec(&self.extra_rules).unwrap_or_default()
        };

        #[inline]
        fn align_8(pos: usize) -> usize {
            (pos + 7) & !7
        }

        let mut offset = HEADER_SIZE;

        offset = align_8(offset);
        let dom_blocks_offset = offset as u32;
        let dom_blocks_count = dom_blocks.len() as u32;
        offset += dom_blocks.len() * 8;

        offset = align_8(offset);
        let dom_data_offset = offset as u32;
        let dom_data_len = dom_data.len() as u32;
        offset += dom_data.len();

        offset = align_8(offset);
        let keywords_offset = offset as u32;
        let keywords_count = keyword_entries.len() as u32;
        offset += keyword_entries.len() * 8;

        offset = align_8(offset);
        let v4_dir_offset = if merged_v4.is_empty() {
            0
        } else {
            let off = offset as u32;
            offset += 257 * 4;
            off
        };

        offset = align_8(offset);
        let v4_intervals_offset = offset as u32;
        let v4_count = merged_v4.len() as u32;
        offset += merged_v4.len() * 8;

        offset = align_8(offset);
        let v6_dir_offset = if merged_v6.is_empty() {
            0
        } else {
            let off = offset as u32;
            offset += 257 * 4;
            off
        };

        offset = align_8(offset);
        let v6_intervals_offset = offset as u32;
        let v6_count = merged_v6.len() as u32;
        offset += merged_v6.len() * if v6_is_64bit { 16 } else { 32 };

        offset = align_8(offset);
        let dest_ports_offset = offset as u32;
        let dest_ports_count = merged_ports.len() as u32;
        offset += merged_ports.len() * 4;

        offset = align_8(offset);
        let string_table_offset = offset as u32;
        let string_table_len = string_table.len() as u32;
        offset += string_table.len();

        offset = align_8(offset);
        let extra_offset = offset as u32;
        let extra_len = extra_bytes.len() as u32;
        offset += extra_bytes.len();

        let mut flags = 0u32;
        if !extra_bytes.is_empty() {
            flags |= HEADER_FLAG_HAS_EXTRA;
        }
        if use_dom_dict {
            flags |= HEADER_FLAG_DOM_DICT;
        }
        if v6_is_64bit {
            flags |= HEADER_FLAG_V6_64BIT;
        }

        let header = Header {
            flags,
            total_rules: self.total_rules as u32,
            kw_bloom,
            dom_blocks_offset,
            dom_blocks_count,
            dom_data_offset,
            dom_data_len,
            keywords_offset,
            keywords_count,
            v4_dir_offset,
            v4_intervals_offset,
            v4_count,
            v6_dir_offset,
            v6_intervals_offset,
            v6_count,
            dest_ports_offset,
            dest_ports_count,
            string_table_offset,
            string_table_len,
            extra_offset,
            extra_len,
        };

        let mut output = vec![0u8; offset];
        header.write_to(&mut output[0..HEADER_SIZE]);

        let mut pos = dom_blocks_offset as usize;
        for blk in &dom_blocks {
            output[pos..pos + 4].copy_from_slice(&blk.first_prefix_be.to_le_bytes());
            output[pos + 4..pos + 8].copy_from_slice(&blk.block_offset.to_le_bytes());
            pos += 8;
        }

        if !dom_data.is_empty() {
            let s = dom_data_offset as usize;
            output[s..s + dom_data.len()].copy_from_slice(&dom_data);
        }

        pos = keywords_offset as usize;
        for &(kw_off, kw_len) in &keyword_entries {
            output[pos..pos + 4].copy_from_slice(&kw_off.to_le_bytes());
            output[pos + 4..pos + 6].copy_from_slice(&kw_len.to_le_bytes());
            output[pos + 6..pos + 8].copy_from_slice(&0u16.to_le_bytes());
            pos += 8;
        }

        if !merged_v4.is_empty() {
            pos = v4_dir_offset as usize;
            for &val in &v4_dir {
                output[pos..pos + 4].copy_from_slice(&val.to_le_bytes());
                pos += 4;
            }
            pos = v4_intervals_offset as usize;
            for &(s, e) in &merged_v4 {
                output[pos..pos + 4].copy_from_slice(&s.to_le_bytes());
                output[pos + 4..pos + 8].copy_from_slice(&e.to_le_bytes());
                pos += 8;
            }
        }

        if !merged_v6.is_empty() {
            pos = v6_dir_offset as usize;
            for &val in &v6_dir {
                output[pos..pos + 4].copy_from_slice(&val.to_le_bytes());
                pos += 4;
            }
            pos = v6_intervals_offset as usize;
            if v6_is_64bit {
                for &(s, e) in &merged_v6 {
                    output[pos..pos + 8].copy_from_slice(&((s >> 64) as u64).to_le_bytes());
                    output[pos + 8..pos + 16].copy_from_slice(&((e >> 64) as u64).to_le_bytes());
                    pos += 16;
                }
            } else {
                for &(s, e) in &merged_v6 {
                    output[pos..pos + 16].copy_from_slice(&s.to_be_bytes());
                    output[pos + 16..pos + 32].copy_from_slice(&e.to_be_bytes());
                    pos += 32;
                }
            }
        }

        pos = dest_ports_offset as usize;
        for &(s, e) in &merged_ports {
            output[pos..pos + 2].copy_from_slice(&s.to_le_bytes());
            output[pos + 2..pos + 4].copy_from_slice(&e.to_le_bytes());
            pos += 4;
        }

        if !string_table.is_empty() {
            let s = string_table_offset as usize;
            output[s..s + string_table.len()].copy_from_slice(&string_table);
        }

        if !extra_bytes.is_empty() {
            let s = extra_offset as usize;
            output[s..s + extra_bytes.len()].copy_from_slice(&extra_bytes);
        }

        output
    }
}

pub fn inspect_trs_bytes(bytes: &[u8], limit: usize) -> Result<Value, String> {
    let header = Header::parse(bytes)
        .ok_or_else(|| "invalid TRS file: expected TSRS v2 header".to_string())?;
    let img = TsrsView::parse(bytes)
        .ok_or_else(|| "invalid TRS file: truncated or malformed payload".to_string())?;

    let mut domains_exact = 0usize;
    let mut domains_suffix = 0usize;
    img.for_each_domain_entry(|_, flags| {
        if (flags & DOM_FLAG_EXACT) != 0 {
            domains_exact = domains_exact.saturating_add(1);
        }
        if (flags & DOM_FLAG_SUFFIX) != 0 {
            domains_suffix = domains_suffix.saturating_add(1);
        }
    });

    let (preview_items, preview_total) = img.preview_items(limit);
    Ok(serde_json::json!({
        "format": "TSRS v2",
        "size_bytes": bytes.len(),
        "sha256": sha256_hex(bytes),
        "total_rules": header.total_rules,
        "flags": {
            "raw": header.flags,
            "has_extra": (header.flags & HEADER_FLAG_HAS_EXTRA) != 0,
            "dom_dict": (header.flags & HEADER_FLAG_DOM_DICT) != 0,
            "v6_64bit": (header.flags & HEADER_FLAG_V6_64BIT) != 0,
        },
        "counts": {
            "domains_exact": domains_exact,
            "domains_suffix": domains_suffix,
            "keywords": header.keywords_count,
            "ipv4_intervals": header.v4_count,
            "ipv6_intervals": header.v6_count,
            "dest_ports": header.dest_ports_count,
            "extra_bytes": header.extra_len,
        },
        "preview_total": preview_total,
        "preview": preview_items,
    }))
}

pub fn apply_delta(base_bytes: &[u8], patch_bytes: &[u8]) -> Result<Vec<u8>, DeltaError> {
    if patch_bytes.len() < 72 {
        return Err(DeltaError::PayloadTooShort);
    }
    if patch_bytes.len() > MAX_DELTA_PATCH_BYTES {
        return Err(DeltaError::MalformedOperation);
    }
    if &patch_bytes[0..4] != TDLT_MAGIC {
        return Err(DeltaError::InvalidMagic);
    }
    let version = read_u32_le(patch_bytes, 4).ok_or(DeltaError::PayloadTooShort)?;
    if version != TDLT_VERSION {
        return Err(DeltaError::InvalidVersion);
    }

    let mut base_sha256 = [0u8; 32];
    base_sha256.copy_from_slice(&patch_bytes[8..40]);
    let mut target_sha256 = [0u8; 32];
    target_sha256.copy_from_slice(&patch_bytes[40..72]);

    let actual_base_hash = sha256_digest(base_bytes);
    if base_sha256 != [0u8; 32] && base_sha256 != actual_base_hash {
        return Err(DeltaError::BaseHashMismatch {
            expected: base_sha256,
            actual: actual_base_hash,
        });
    }

    let base_view = TsrsView::parse(base_bytes).ok_or(DeltaError::BaseParseFailed)?;
    let mut compiler = RuleSetCompiler::new();
    compiler.set_total_rules(base_view.header.total_rules as usize);

    base_view.for_each_domain_entry(|domain, flags| {
        if (flags & DOM_FLAG_EXACT) != 0 {
            compiler.add_domain(&domain);
        }
        if (flags & DOM_FLAG_SUFFIX) != 0 {
            compiler.add_suffix(&domain);
        }
    });
    for &(off, len) in &base_view.keywords {
        let start = off as usize;
        if let Some(end) = start.checked_add(len as usize)
            && end <= base_view.string_table.len()
            && let Ok(s) = std::str::from_utf8(&base_view.string_table[start..end])
        {
            compiler.add_keyword(s);
        }
    }
    for &(s, e) in &base_view.dest_v4 {
        compiler.add_v4_interval(s, e);
    }
    for &(s, e) in &base_view.dest_v6_32 {
        compiler.add_v6_interval(s, e);
    }
    for &(s_hi, e_hi) in &base_view.dest_v6_64 {
        compiler.add_v6_interval(
            (s_hi as u128) << 64,
            ((e_hi as u128) << 64) | 0xFFFF_FFFF_FFFF_FFFF,
        );
    }
    for &(s, e) in &base_view.dest_ports {
        compiler.add_port_range(s, e);
    }
    if !base_view.extra_bytes.is_empty()
        && let Ok(extra_rules) = serde_json::from_slice::<Vec<Value>>(base_view.extra_bytes)
    {
        for rule in extra_rules {
            compiler.add_extra_rule(rule);
        }
    }

    let mut pos = 72usize;
    let mut op_count = 0usize;
    while pos < patch_bytes.len() {
        if op_count >= MAX_DELTA_OPS {
            return Err(DeltaError::MalformedOperation);
        }
        op_count += 1;
        let op = patch_bytes[pos];
        pos += 1;

        match op {
            OP_ADD_DOMAIN | OP_DEL_DOMAIN | OP_ADD_SUFFIX | OP_DEL_SUFFIX | OP_ADD_KEYWORD
            | OP_DEL_KEYWORD => {
                let len =
                    read_u16_le(patch_bytes, pos).ok_or(DeltaError::MalformedOperation)? as usize;
                pos += 2;
                let slice = patch_bytes
                    .get(pos..pos + len)
                    .ok_or(DeltaError::MalformedOperation)?;
                let s = std::str::from_utf8(slice).map_err(|_| DeltaError::MalformedOperation)?;
                pos += len;

                match op {
                    OP_ADD_DOMAIN => compiler.add_domain(s),
                    OP_DEL_DOMAIN => compiler.remove_domain(s),
                    OP_ADD_SUFFIX => compiler.add_suffix(s),
                    OP_DEL_SUFFIX => compiler.remove_suffix(s),
                    OP_ADD_KEYWORD => compiler.add_keyword(s),
                    OP_DEL_KEYWORD => compiler.remove_keyword(s),
                    _ => unreachable!(),
                }
            }
            OP_ADD_CIDR | OP_DEL_CIDR => {
                let len =
                    read_u16_le(patch_bytes, pos).ok_or(DeltaError::MalformedOperation)? as usize;
                pos += 2;
                let slice = patch_bytes
                    .get(pos..pos + len)
                    .ok_or(DeltaError::MalformedOperation)?;
                let s = std::str::from_utf8(slice).map_err(|_| DeltaError::MalformedOperation)?;
                pos += len;

                match op {
                    OP_ADD_CIDR => compiler.add_cidr(s),
                    OP_DEL_CIDR => compiler.remove_cidr(s),
                    _ => unreachable!(),
                }
            }
            OP_ADD_PORT | OP_DEL_PORT => {
                let start = read_u16_le(patch_bytes, pos).ok_or(DeltaError::MalformedOperation)?;
                let end =
                    read_u16_le(patch_bytes, pos + 2).ok_or(DeltaError::MalformedOperation)?;
                pos += 4;

                match op {
                    OP_ADD_PORT => compiler.add_port_range(start, end),
                    OP_DEL_PORT => compiler.remove_port_range(start, end),
                    _ => unreachable!(),
                }
            }
            _ => return Err(DeltaError::MalformedOperation),
        }
    }

    let new_tsrs = compiler.finish();

    if target_sha256 != [0u8; 32] {
        let actual_target_hash = sha256_digest(&new_tsrs);
        if target_sha256 != actual_target_hash {
            return Err(DeltaError::TargetHashMismatch {
                expected: target_sha256,
                actual: actual_target_hash,
            });
        }
    }

    Ok(new_tsrs)
}

enum ParsedCidr {
    V4(u32, u32),
    V6(u128, u128),
}

fn parse_cidr_bounds(cidr: &str) -> Option<ParsedCidr> {
    let cidr = cidr.trim();
    if let Some((base, bits_str)) = cidr.split_once('/') {
        let bits = bits_str.trim().parse::<u8>().ok()?;
        let base_ip = base.trim().parse::<IpAddr>().ok()?;
        match base_ip {
            IpAddr::V4(v4) => {
                let len = bits.min(32);
                let mask = if len == 0 { 0 } else { u32::MAX << (32 - len) };
                let start = u32::from(v4) & mask;
                let end = if len == 0 { u32::MAX } else { start | !mask };
                Some(ParsedCidr::V4(start, end))
            }
            IpAddr::V6(v6) => {
                let len = bits.min(128);
                if len >= 96
                    && let Some(v4) = v6.to_ipv4_mapped()
                {
                    let v4_len = len - 96;
                    let mask = if v4_len == 0 {
                        0
                    } else {
                        u32::MAX << (32 - v4_len)
                    };
                    let start = u32::from(v4) & mask;
                    let end = if v4_len == 0 { u32::MAX } else { start | !mask };
                    return Some(ParsedCidr::V4(start, end));
                }
                let mask = if len == 0 {
                    0
                } else {
                    u128::MAX << (128 - len)
                };
                let start = u128::from(v6) & mask;
                let end = if len == 0 { u128::MAX } else { start | !mask };
                Some(ParsedCidr::V6(start, end))
            }
        }
    } else {
        match cidr.parse::<IpAddr>().ok()? {
            IpAddr::V4(v4) => {
                let ip = u32::from(v4);
                Some(ParsedCidr::V4(ip, ip))
            }
            IpAddr::V6(v6) => {
                if let Some(v4) = v6.to_ipv4_mapped() {
                    let ip = u32::from(v4);
                    Some(ParsedCidr::V4(ip, ip))
                } else {
                    let ip = u128::from(v6);
                    Some(ParsedCidr::V6(ip, ip))
                }
            }
        }
    }
}

trait IntervalInt: Copy + Ord {
    fn sat_add_one(self) -> Self;
    fn sub_one(self) -> Self;
    fn add_one(self) -> Self;
}

impl IntervalInt for u16 {
    fn sat_add_one(self) -> Self {
        self.saturating_add(1)
    }
    fn sub_one(self) -> Self {
        self - 1
    }
    fn add_one(self) -> Self {
        self + 1
    }
}

impl IntervalInt for u32 {
    fn sat_add_one(self) -> Self {
        self.saturating_add(1)
    }
    fn sub_one(self) -> Self {
        self - 1
    }
    fn add_one(self) -> Self {
        self + 1
    }
}

impl IntervalInt for u128 {
    fn sat_add_one(self) -> Self {
        self.saturating_add(1)
    }
    fn sub_one(self) -> Self {
        self - 1
    }
    fn add_one(self) -> Self {
        self + 1
    }
}

fn merge_intervals<T: IntervalInt>(mut raw: Vec<(T, T)>) -> Vec<(T, T)> {
    if raw.is_empty() {
        return Vec::new();
    }
    raw.sort_unstable_by_key(|&(s, e)| (s, e));
    let mut out = Vec::with_capacity(raw.len());
    let (mut cur_s, mut cur_e) = raw[0];
    for &(s, e) in &raw[1..] {
        if s <= cur_e.sat_add_one() {
            if e > cur_e {
                cur_e = e;
            }
        } else {
            out.push((cur_s, cur_e));
            cur_s = s;
            cur_e = e;
        }
    }
    out.push((cur_s, cur_e));
    out
}

fn subtract_sorted<T: IntervalInt>(base: &[(T, T)], dels: &[(T, T)]) -> Vec<(T, T)> {
    if base.is_empty() || dels.is_empty() {
        return base.to_vec();
    }
    let mut out = Vec::with_capacity(base.len());
    let mut j = 0usize;
    for &(mut a, b) in base {
        while j < dels.len() && dels[j].1 < a {
            j += 1;
        }
        let mut exhausted = false;
        while j < dels.len() && dels[j].0 <= b {
            let (ds, de) = dels[j];
            if a < ds {
                out.push((a, ds.sub_one()));
            }
            if de >= b {
                exhausted = true;
                break;
            }
            a = de.add_one();
            j += 1;
        }
        if !exhausted {
            out.push((a, b));
        }
    }
    out
}

fn build_dom_dictionary(raw_suffixes: &[&[u8]]) -> Vec<(u8, Vec<u8>)> {
    if raw_suffixes.len() < 32 {
        return Vec::new();
    }
    let step = (raw_suffixes.len() / 20_000).max(1);
    let mut counts: HashMap<&[u8], usize> = HashMap::with_capacity(16_384);
    for s in raw_suffixes.iter().step_by(step) {
        if !s.iter().all(|&b| is_valid_tsrs_rev_byte(b)) {
            continue;
        }
        let slen = s.len();
        for l in [2usize, 3, 4, 5, 6, 7, 8, 10, 12, 15] {
            if slen >= l {
                for j in 0..=(slen - l) {
                    *counts.entry(&s[j..j + l]).or_insert(0) += 1;
                }
            }
        }
    }

    let mut candidates: Vec<(usize, &[u8])> = counts
        .into_iter()
        .filter_map(|(sub, cnt)| {
            let gain = cnt.saturating_mul(sub.len().saturating_sub(1)) * step;
            if gain > 64 { Some((gain, sub)) } else { None }
        })
        .collect();
    candidates.sort_unstable_by(|(ga, sa), (gb, sb)| gb.cmp(ga).then_with(|| sa.cmp(sb)));

    let mut chosen: Vec<&[u8]> = Vec::with_capacity(UNUSED_7BIT_CODES.len());
    for (_, sub) in candidates {
        if chosen.len() >= UNUSED_7BIT_CODES.len() {
            break;
        }
        if chosen.iter().any(|c| {
            sub.windows(c.len()).any(|w| w == *c) || c.windows(sub.len()).any(|w| w == sub)
        }) {
            continue;
        }
        chosen.push(sub);
    }

    chosen
        .into_iter()
        .zip(UNUSED_7BIT_CODES.iter().copied())
        .map(|(sub, code)| (code, sub.to_vec()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DeltaBuilder {
        base_sha256: [u8; 32],
        target_sha256: [u8; 32],
        ops: Vec<u8>,
    }

    impl DeltaBuilder {
        fn new(base_sha256: [u8; 32], target_sha256: [u8; 32]) -> Self {
            Self {
                base_sha256,
                target_sha256,
                ops: Vec::new(),
            }
        }

        fn push_str(&mut self, op: u8, val: &str) {
            self.ops.push(op);
            let bytes = val.as_bytes();
            self.ops
                .extend_from_slice(&(bytes.len() as u16).to_le_bytes());
            self.ops.extend_from_slice(bytes);
        }

        fn build(&self) -> Vec<u8> {
            let mut out = Vec::with_capacity(72 + self.ops.len());
            out.extend_from_slice(TDLT_MAGIC);
            out.extend_from_slice(&TDLT_VERSION.to_le_bytes());
            out.extend_from_slice(&self.base_sha256);
            out.extend_from_slice(&self.target_sha256);
            out.extend_from_slice(&self.ops);
            out
        }
    }

    #[test]
    fn tdlt_roundtrip_and_sha_verification() {
        let mut base_c = RuleSetCompiler::new();
        base_c.set_total_rules(4);
        base_c.add_domain("alpha.example.com");
        base_c.add_suffix("old-suffix.org");
        base_c.add_keyword("tracker");
        base_c.add_cidr("192.0.2.0/24");
        base_c.add_port_range(443, 443);
        let base_bytes = base_c.finish();
        let base_sha = sha256_digest(&base_bytes);

        let mut target_c = RuleSetCompiler::new();
        target_c.set_total_rules(4);
        target_c.add_domain("alpha.example.com");
        target_c.add_suffix("new-suffix.net");
        target_c.add_keyword("tracker");
        target_c.add_cidr("198.51.100.0/24");
        target_c.add_port_range(8443, 8443);
        let target_bytes = target_c.finish();
        let target_sha = sha256_digest(&target_bytes);

        let mut db = DeltaBuilder::new(base_sha, target_sha);
        db.push_str(OP_DEL_SUFFIX, "old-suffix.org");
        db.push_str(OP_ADD_SUFFIX, "new-suffix.net");
        db.push_str(OP_DEL_CIDR, "192.0.2.0/24");
        db.push_str(OP_ADD_CIDR, "198.51.100.0/24");
        db.ops.push(OP_DEL_PORT);
        db.ops.extend_from_slice(&443u16.to_le_bytes());
        db.ops.extend_from_slice(&443u16.to_le_bytes());
        db.ops.push(OP_ADD_PORT);
        db.ops.extend_from_slice(&8443u16.to_le_bytes());
        db.ops.extend_from_slice(&8443u16.to_le_bytes());
        let patch = db.build();

        let patched = apply_delta(&base_bytes, &patch).expect("valid delta should apply");
        assert_eq!(sha256_digest(&patched), target_sha);
        assert_eq!(patched, target_bytes);

        let wrong_base = apply_delta(b"TSRS-wrong", &patch);
        assert!(matches!(
            wrong_base,
            Err(DeltaError::BaseHashMismatch { .. })
        ));

        let mut bad_target_patch = patch.clone();
        bad_target_patch[40] ^= 0xff;
        let bad_target = apply_delta(&base_bytes, &bad_target_patch);
        assert!(matches!(
            bad_target,
            Err(DeltaError::TargetHashMismatch { .. })
        ));
    }

    #[test]
    fn tdlt_roundtrip_with_dom_dictionary_compression() {
        let mut base_c = RuleSetCompiler::new();
        for i in 0..80 {
            base_c.add_suffix(&format!("service-{i:02}.cdn-edge.example.com"));
        }
        let base_bytes = base_c.finish();
        let base_sha = sha256_digest(&base_bytes);

        let mut target_c = RuleSetCompiler::new();
        for i in 1..85 {
            target_c.add_suffix(&format!("service-{i:02}.cdn-edge.example.com"));
        }
        let target_bytes = target_c.finish();
        let target_sha = sha256_digest(&target_bytes);

        let mut db = DeltaBuilder::new(base_sha, target_sha);
        db.push_str(OP_DEL_SUFFIX, "service-00.cdn-edge.example.com");
        for i in 80..85 {
            db.push_str(
                OP_ADD_SUFFIX,
                &format!("service-{i:02}.cdn-edge.example.com"),
            );
        }
        let patched = apply_delta(&base_bytes, &db.build()).expect("compressed dict delta");
        assert_eq!(patched, target_bytes);
    }

    #[test]
    fn catalog_json_parses_delta_fields() {
        let sample = br#"{
          "version": 1,
          "generated_at": "2026-12-06T14:42:54Z",
          "lists": [{
            "id": "ai_all",
            "kind": "domains",
            "files": {
              "trs": "release/tachyon/ai_all.trs",
              "trs_delta": "release/tachyon/ai_all.trs.delta"
            },
            "sha256_trs": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "size_trs": 4285,
            "base_sha256_trs_delta": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "sha256_trs_delta": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
            "size_trs_delta": 278
          }]
        }"#;
        let idx = parse_catalog_json(sample).expect("catalog should parse");
        assert_eq!(idx.lists.len(), 1);
        assert_eq!(idx.lists[0].id, "ai_all");
        assert_eq!(
            idx.lists[0].files.trs_delta.as_deref(),
            Some("release/tachyon/ai_all.trs.delta")
        );
        assert!(idx.lists[0].base_sha256_trs_delta.is_some());
    }

    #[test]
    fn test_inspect_trs_bytes_reports_counts_and_preview() {
        let mut b = RuleSetCompiler::new();
        b.add_domain("exact.example");
        b.add_suffix("suffix.example");
        b.add_keyword("video");
        b.add_cidr("198.51.100.0/24");
        b.add_port_range(8080, 8081);
        b.set_total_rules(5);
        let built = b.finish();

        let report = inspect_trs_bytes(&built, 10).expect("inspect valid TSRS v2");
        assert_eq!(report["format"], "TSRS v2");
        assert_eq!(report["total_rules"], 5);
        assert_eq!(report["counts"]["domains_exact"], 1);
        assert_eq!(report["counts"]["domains_suffix"], 1);
        assert_eq!(report["counts"]["keywords"], 1);
        assert_eq!(report["counts"]["ipv4_intervals"], 1);
        assert_eq!(report["counts"]["dest_ports"], 1);
        let preview = report["preview"].as_array().expect("preview array");
        assert!(!preview.is_empty());

        assert!(inspect_trs_bytes(b"NOT_A_TRS", 10).is_err());
    }
}
