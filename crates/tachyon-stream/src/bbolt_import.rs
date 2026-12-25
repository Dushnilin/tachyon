//! Read-only importer for bbolt key-value configuration databases.
//!
//! Validates meta-page FNV-1a 64-bit checksums, selects the newer valid `txid`,
//! guards B+tree traversal against cycles and excessive depth, and extracts
//! `Settings`, `Torrents`, and `Viewed` buckets (including inline sub-buckets).

use std::collections::HashSet;

use anyhow::{Result, bail};
use serde_json::Value;

use crate::engine::ViewedEntry;
use crate::metainfo::to_hex;

pub const MAX_BBOLT_FILE_BYTES: usize = 64 * 1024 * 1024;

const BBOLT_MAGIC: u32 = 0xED0C_DAED;
const BBOLT_VERSION: u32 = 2;
const PAGE_HEADER_LEN: usize = 16;
const META_PAGE_MIN_LEN: usize = 80;
const BUCKET_HEADER_LEN: usize = 16;
const BRANCH_ELEM_LEN: usize = 16;
const LEAF_ELEM_LEN: usize = 16;

const BRANCH_PAGE_FLAG: u16 = 0x01;
const LEAF_PAGE_FLAG: u16 = 0x02;
const META_PAGE_FLAG: u16 = 0x04;
const BUCKET_LEAF_FLAG: u32 = 0x01;

const MAX_TREE_DEPTH: usize = 16;
const MAX_VISITED_PAGES: usize = 16_384;
const CANDIDATE_PAGE_SIZES: &[usize] = &[1024, 2048, 4096, 8192, 16384, 32768, 65536];

#[derive(Debug, Clone, Default)]
pub struct ImportedTorrent {
    pub hash: String,
    pub link: String,
    pub title: String,
    pub poster: String,
    pub category: String,
    pub data: String,
}

#[derive(Debug, Clone, Default)]
pub struct ImportedConfig {
    pub settings_json: Option<Value>,
    pub torrents: Vec<ImportedTorrent>,
    pub viewed: Vec<ViewedEntry>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy)]
struct MetaPage {
    page_size: usize,
    root_pgid: u64,
    txid: u64,
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3u64);
    }
    h
}

fn read_u16_le(slice: &[u8], off: usize) -> Result<u16> {
    let end = off
        .checked_add(2)
        .ok_or_else(|| anyhow::anyhow!("bbolt offset overflow"))?;
    let bytes = slice
        .get(off..end)
        .ok_or_else(|| anyhow::anyhow!("bbolt truncated read at offset {off}"))?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32_le(slice: &[u8], off: usize) -> Result<u32> {
    let end = off
        .checked_add(4)
        .ok_or_else(|| anyhow::anyhow!("bbolt offset overflow"))?;
    let bytes = slice
        .get(off..end)
        .ok_or_else(|| anyhow::anyhow!("bbolt truncated read at offset {off}"))?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_u64_le(slice: &[u8], off: usize) -> Result<u64> {
    let end = off
        .checked_add(8)
        .ok_or_else(|| anyhow::anyhow!("bbolt offset overflow"))?;
    let bytes = slice
        .get(off..end)
        .ok_or_else(|| anyhow::anyhow!("bbolt truncated read at offset {off}"))?;
    Ok(u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ]))
}

fn parse_meta_at(data: &[u8], offset: usize) -> Option<MetaPage> {
    let end = offset.checked_add(META_PAGE_MIN_LEN)?;
    let page = data.get(offset..end)?;
    let flags = read_u16_le(page, 8).ok()?;
    if flags != META_PAGE_FLAG {
        return None;
    }
    let magic = read_u32_le(page, 16).ok()?;
    let version = read_u32_le(page, 20).ok()?;
    let page_size = read_u32_le(page, 24).ok()? as usize;
    if magic != BBOLT_MAGIC || version != BBOLT_VERSION {
        return None;
    }
    if !page_size.is_power_of_two() || !(1024..=65536).contains(&page_size) {
        return None;
    }
    let checksum = read_u64_le(page, 72).ok()?;
    if fnv1a_64(&page[16..72]) != checksum {
        return None;
    }
    let root_pgid = read_u64_le(page, 32).ok()?;
    let txid = read_u64_le(page, 64).ok()?;
    Some(MetaPage {
        page_size,
        root_pgid,
        txid,
    })
}

fn select_meta(data: &[u8]) -> Result<MetaPage> {
    if data.len() < META_PAGE_MIN_LEN {
        bail!("bbolt database is truncated ({} bytes)", data.len());
    }
    let m0 = parse_meta_at(data, 0);
    let m1 = if let Some(first) = m0 {
        parse_meta_at(data, first.page_size).filter(|m| m.page_size == first.page_size)
    } else {
        CANDIDATE_PAGE_SIZES
            .iter()
            .copied()
            .find_map(|ps| parse_meta_at(data, ps).filter(|m| m.page_size == ps))
    };
    let chosen = match (m0, m1) {
        (Some(a), Some(b)) => {
            if b.txid >= a.txid {
                b
            } else {
                a
            }
        }
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => bail!("invalid or corrupt bbolt meta pages"),
    };
    let min_len = chosen
        .page_size
        .checked_mul(2)
        .ok_or_else(|| anyhow::anyhow!("bbolt page size overflow"))?;
    if data.len() < min_len {
        bail!("bbolt database is truncated below two meta pages");
    }
    Ok(chosen)
}

fn slice_page(data: &[u8], page_size: usize, pgid: u64) -> Result<&[u8]> {
    if pgid < 2 {
        bail!("invalid bbolt data page id {pgid}");
    }
    let off_u64 = pgid
        .checked_mul(page_size as u64)
        .ok_or_else(|| anyhow::anyhow!("bbolt page offset overflow"))?;
    let off =
        usize::try_from(off_u64).map_err(|_| anyhow::anyhow!("bbolt page offset overflow"))?;
    let hdr_end = off
        .checked_add(PAGE_HEADER_LEN)
        .ok_or_else(|| anyhow::anyhow!("bbolt page header overflow"))?;
    if hdr_end > data.len() {
        bail!("bbolt page {pgid} out of bounds");
    }
    let overflow = read_u32_le(data, off + 12)? as usize;
    let total_pages = overflow
        .checked_add(1)
        .ok_or_else(|| anyhow::anyhow!("bbolt overflow count overflow"))?;
    let total_bytes = total_pages
        .checked_mul(page_size)
        .ok_or_else(|| anyhow::anyhow!("bbolt page length overflow"))?;
    let end = off
        .checked_add(total_bytes)
        .ok_or_else(|| anyhow::anyhow!("bbolt page end overflow"))?;
    data.get(off..end)
        .ok_or_else(|| anyhow::anyhow!("bbolt page {pgid} extends past EOF"))
}

#[derive(Debug)]
enum BucketEntry<'a> {
    Kv {
        key: &'a [u8],
        val: &'a [u8],
    },
    SubBucket {
        key: &'a [u8],
        root_pgid: u64,
        inline_page: Option<&'a [u8]>,
    },
}

fn collect_leaf_entries<'a>(page: &'a [u8], out: &mut Vec<BucketEntry<'a>>) -> Result<()> {
    let count = usize::from(read_u16_le(page, 10)?);
    let table_end = PAGE_HEADER_LEN
        .checked_add(
            count
                .checked_mul(LEAF_ELEM_LEN)
                .ok_or_else(|| anyhow::anyhow!("bbolt leaf count overflow"))?,
        )
        .ok_or_else(|| anyhow::anyhow!("bbolt leaf table overflow"))?;
    if table_end > page.len() {
        bail!("bbolt leaf element table exceeds page bounds");
    }
    for i in 0..count {
        let elem_off = PAGE_HEADER_LEN + i * LEAF_ELEM_LEN;
        let flags = read_u32_le(page, elem_off)?;
        let pos = read_u32_le(page, elem_off + 4)? as usize;
        let ksize = read_u32_le(page, elem_off + 8)? as usize;
        let vsize = read_u32_le(page, elem_off + 12)? as usize;

        let key_start = elem_off
            .checked_add(pos)
            .ok_or_else(|| anyhow::anyhow!("bbolt leaf key offset overflow"))?;
        let key_end = key_start
            .checked_add(ksize)
            .ok_or_else(|| anyhow::anyhow!("bbolt leaf key end overflow"))?;
        let val_end = key_end
            .checked_add(vsize)
            .ok_or_else(|| anyhow::anyhow!("bbolt leaf value end overflow"))?;
        let key = page
            .get(key_start..key_end)
            .ok_or_else(|| anyhow::anyhow!("bbolt leaf key out of bounds"))?;
        let val = page
            .get(key_end..val_end)
            .ok_or_else(|| anyhow::anyhow!("bbolt leaf value out of bounds"))?;

        if (flags & BUCKET_LEAF_FLAG) != 0 {
            if val.len() < BUCKET_HEADER_LEN {
                bail!("bbolt sub-bucket header truncated");
            }
            let sub_root = read_u64_le(val, 0)?;
            let inline_page = if sub_root == 0 {
                let embedded = &val[BUCKET_HEADER_LEN..];
                if embedded.is_empty() {
                    None
                } else if embedded.len() < PAGE_HEADER_LEN {
                    bail!("bbolt inline sub-bucket page truncated");
                } else {
                    Some(embedded)
                }
            } else {
                None
            };
            out.push(BucketEntry::SubBucket {
                key,
                root_pgid: sub_root,
                inline_page,
            });
        } else {
            out.push(BucketEntry::Kv { key, val });
        }
    }
    Ok(())
}

fn collect_bucket_entries<'a>(
    data: &'a [u8],
    page_size: usize,
    root_pgid: u64,
    inline_page: Option<&'a [u8]>,
    depth: usize,
    visited: &mut HashSet<u64>,
    out: &mut Vec<BucketEntry<'a>>,
) -> Result<()> {
    if depth > MAX_TREE_DEPTH {
        bail!("bbolt B+tree depth limit exceeded");
    }
    if let Some(page) = inline_page {
        let flags = read_u16_le(page, 8)?;
        if flags != LEAF_PAGE_FLAG {
            bail!("unexpected bbolt inline sub-bucket page flags {flags:#x}");
        }
        return collect_leaf_entries(page, out);
    }
    if root_pgid == 0 {
        return Ok(());
    }
    if visited.len() >= MAX_VISITED_PAGES {
        bail!("bbolt visited page limit exceeded");
    }
    if !visited.insert(root_pgid) {
        bail!("bbolt B+tree cycle detected at page {root_pgid}");
    }

    let page = slice_page(data, page_size, root_pgid)?;
    let flags = read_u16_le(page, 8)?;
    match flags {
        LEAF_PAGE_FLAG => collect_leaf_entries(page, out),
        BRANCH_PAGE_FLAG => {
            let count = usize::from(read_u16_le(page, 10)?);
            let table_end = PAGE_HEADER_LEN
                .checked_add(
                    count
                        .checked_mul(BRANCH_ELEM_LEN)
                        .ok_or_else(|| anyhow::anyhow!("bbolt branch count overflow"))?,
                )
                .ok_or_else(|| anyhow::anyhow!("bbolt branch table overflow"))?;
            if table_end > page.len() {
                bail!("bbolt branch element table exceeds page bounds");
            }
            for i in 0..count {
                let elem_off = PAGE_HEADER_LEN + i * BRANCH_ELEM_LEN;
                let pos = read_u32_le(page, elem_off)? as usize;
                let ksize = read_u32_le(page, elem_off + 4)? as usize;
                let child_pgid = read_u64_le(page, elem_off + 8)?;
                let key_start = elem_off
                    .checked_add(pos)
                    .ok_or_else(|| anyhow::anyhow!("bbolt branch key offset overflow"))?;
                let key_end = key_start
                    .checked_add(ksize)
                    .ok_or_else(|| anyhow::anyhow!("bbolt branch key end overflow"))?;
                if key_end > page.len() {
                    bail!("bbolt branch key out of bounds");
                }
                collect_bucket_entries(data, page_size, child_pgid, None, depth + 1, visited, out)?;
            }
            Ok(())
        }
        other => bail!("unexpected bbolt page flags {other:#x} at page {root_pgid}"),
    }
}

fn normalize_infohash_key(raw: &[u8]) -> Option<String> {
    if raw.len() == 20 {
        let mut ih = [0u8; 20];
        ih.copy_from_slice(raw);
        return Some(to_hex(&ih));
    }
    if let Ok(s) = std::str::from_utf8(raw) {
        let trimmed = s.trim();
        if trimmed.len() == 40 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(trimmed.to_ascii_lowercase());
        }
    }
    None
}

fn json_str(v: &Value, keys: &[&str]) -> Option<String> {
    for &k in keys {
        if let Some(s) = v.get(k).and_then(Value::as_str) {
            return Some(s.to_string());
        }
    }
    None
}

fn json_u64(v: &Value, keys: &[&str]) -> Option<u64> {
    for &k in keys {
        if let Some(n) = v.get(k).and_then(Value::as_u64) {
            return Some(n);
        }
    }
    None
}

fn parse_settings_bucket(
    data: &[u8],
    page_size: usize,
    root_pgid: u64,
    inline_page: Option<&[u8]>,
    visited: &mut HashSet<u64>,
    out: &mut ImportedConfig,
) -> Result<()> {
    let mut entries = Vec::new();
    collect_bucket_entries(
        data,
        page_size,
        root_pgid,
        inline_page,
        1,
        visited,
        &mut entries,
    )?;
    let mut fallback: Option<&[u8]> = None;
    for entry in entries {
        if let BucketEntry::Kv { key, val } = entry {
            let k = String::from_utf8_lossy(key);
            if k.eq_ignore_ascii_case("BitTorr") {
                match serde_json::from_slice::<Value>(val) {
                    Ok(v) if v.is_object() => {
                        out.settings_json = Some(v);
                        return Ok(());
                    }
                    _ => out
                        .warnings
                        .push("invalid JSON in Settings/BitTorr".to_string()),
                }
            } else if k.eq_ignore_ascii_case("default") {
                fallback = Some(val);
            }
        }
    }
    if let Some(val) = fallback {
        match serde_json::from_slice::<Value>(val) {
            Ok(v) if v.is_object() => out.settings_json = Some(v),
            _ => out
                .warnings
                .push("invalid JSON in Settings/default".to_string()),
        }
    }
    Ok(())
}

fn parse_torrents_bucket(
    data: &[u8],
    page_size: usize,
    root_pgid: u64,
    inline_page: Option<&[u8]>,
    visited: &mut HashSet<u64>,
    out: &mut ImportedConfig,
) -> Result<()> {
    let mut entries = Vec::new();
    collect_bucket_entries(
        data,
        page_size,
        root_pgid,
        inline_page,
        1,
        visited,
        &mut entries,
    )?;
    for entry in entries {
        let BucketEntry::Kv { key, val } = entry else {
            continue;
        };
        let mut hash = normalize_infohash_key(key).unwrap_or_default();
        let mut link = String::new();
        let mut title = String::new();
        let mut poster = String::new();
        let mut category = String::new();
        let mut extra_data = String::new();

        if !val.is_empty() {
            match serde_json::from_slice::<Value>(val) {
                Ok(v) if v.is_object() => {
                    if let Some(h) = json_str(&v, &["Hash", "hash"])
                        && let Some(norm) = normalize_infohash_key(h.as_bytes())
                    {
                        hash = norm;
                    } else if let Some(spec) = v.get("TorrentSpec")
                        && let Some(h) = json_str(spec, &["InfoHash", "info_hash", "Hash", "hash"])
                        && let Some(norm) = normalize_infohash_key(h.as_bytes())
                    {
                        hash = norm;
                    }
                    if let Some(l) = json_str(&v, &["Link", "link"]) {
                        link = l.trim().to_string();
                    }
                    if let Some(t) = json_str(&v, &["Title", "title"]) {
                        title = t;
                    }
                    if let Some(p) = json_str(&v, &["Poster", "poster"]) {
                        poster = p;
                    }
                    if let Some(c) = json_str(&v, &["Category", "category"]) {
                        category = c;
                    }
                    if let Some(d) = json_str(&v, &["Data", "data"]) {
                        extra_data = d;
                    }
                }
                _ => {
                    out.warnings.push(format!(
                        "invalid JSON for torrent entry '{}'",
                        String::from_utf8_lossy(key)
                    ));
                }
            }
        }

        if link.is_empty() && !hash.is_empty() {
            link = format!("magnet:?xt=urn:btih:{hash}");
        }
        if hash.is_empty() && link.is_empty() {
            continue;
        }
        out.torrents.push(ImportedTorrent {
            hash,
            link,
            title,
            poster,
            category,
            data: extra_data,
        });
    }
    Ok(())
}

fn parse_viewed_file_index(key: &[u8]) -> Option<usize> {
    if let Ok(s) = std::str::from_utf8(key)
        && let Ok(idx) = s.trim().parse::<usize>()
    {
        return Some(idx);
    }
    match key.len() {
        4 => Some(u32::from_le_bytes([key[0], key[1], key[2], key[3]]) as usize),
        8 => usize::try_from(u64::from_le_bytes([
            key[0], key[1], key[2], key[3], key[4], key[5], key[6], key[7],
        ]))
        .ok(),
        _ => None,
    }
}

fn parse_viewed_value_for_hash(hash: &str, val: &[u8], out: &mut ImportedConfig) {
    if val.is_empty() {
        return;
    }
    let Ok(v) = serde_json::from_slice::<Value>(val) else {
        out.warnings
            .push(format!("invalid JSON in Viewed entry '{hash}'"));
        return;
    };
    match v {
        Value::Object(_) => {
            if let Some(fi) = json_u64(&v, &["file_index", "FileIndex", "index", "file"])
                && let Ok(file_index) = usize::try_from(fi)
            {
                let pos = json_u64(&v, &["position_secs", "position", "Position"]).unwrap_or(0);
                let dur = json_u64(&v, &["duration_secs", "duration", "Duration"]).unwrap_or(0);
                out.viewed.push(ViewedEntry {
                    hash: hash.to_string(),
                    file_index,
                    position_secs: pos,
                    duration_secs: dur,
                });
            }
        }
        Value::Array(items) => {
            for item in items {
                if let Some(fi) = item.as_u64()
                    && let Ok(file_index) = usize::try_from(fi)
                {
                    out.viewed.push(ViewedEntry {
                        hash: hash.to_string(),
                        file_index,
                        position_secs: 0,
                        duration_secs: 0,
                    });
                } else if item.is_object()
                    && let Some(fi) = json_u64(&item, &["file_index", "FileIndex", "index", "file"])
                    && let Ok(file_index) = usize::try_from(fi)
                {
                    let pos =
                        json_u64(&item, &["position_secs", "position", "Position"]).unwrap_or(0);
                    let dur =
                        json_u64(&item, &["duration_secs", "duration", "Duration"]).unwrap_or(0);
                    out.viewed.push(ViewedEntry {
                        hash: hash.to_string(),
                        file_index,
                        position_secs: pos,
                        duration_secs: dur,
                    });
                }
            }
        }
        _ => {}
    }
}

fn parse_viewed_bucket(
    data: &[u8],
    page_size: usize,
    root_pgid: u64,
    inline_page: Option<&[u8]>,
    visited: &mut HashSet<u64>,
    out: &mut ImportedConfig,
) -> Result<()> {
    let mut entries = Vec::new();
    collect_bucket_entries(
        data,
        page_size,
        root_pgid,
        inline_page,
        1,
        visited,
        &mut entries,
    )?;
    for entry in entries {
        match entry {
            BucketEntry::Kv { key, val } => {
                if let Some(hash) = normalize_infohash_key(key) {
                    parse_viewed_value_for_hash(&hash, val, out);
                }
            }
            BucketEntry::SubBucket {
                key,
                root_pgid: sub_root,
                inline_page: sub_inline,
            } => {
                let Some(hash) = normalize_infohash_key(key) else {
                    continue;
                };
                let mut sub_entries = Vec::new();
                collect_bucket_entries(
                    data,
                    page_size,
                    sub_root,
                    sub_inline,
                    2,
                    visited,
                    &mut sub_entries,
                )?;
                for sub in sub_entries {
                    if let BucketEntry::Kv { key: fk, val: fv } = sub
                        && let Some(file_index) = parse_viewed_file_index(fk)
                    {
                        let (mut pos, mut dur) = (0u64, 0u64);
                        if !fv.is_empty()
                            && let Ok(v) = serde_json::from_slice::<Value>(fv)
                            && v.is_object()
                        {
                            pos = json_u64(&v, &["position_secs", "position", "Position"])
                                .unwrap_or(0);
                            dur = json_u64(&v, &["duration_secs", "duration", "Duration"])
                                .unwrap_or(0);
                        }
                        out.viewed.push(ViewedEntry {
                            hash: hash.clone(),
                            file_index,
                            position_secs: pos,
                            duration_secs: dur,
                        });
                    }
                }
            }
        }
    }
    Ok(())
}

pub fn parse_bbolt_bytes(data: &[u8]) -> Result<ImportedConfig> {
    if data.len() > MAX_BBOLT_FILE_BYTES {
        bail!(
            "bbolt database exceeds maximum size of {} MiB",
            MAX_BBOLT_FILE_BYTES / (1024 * 1024)
        );
    }
    let meta = select_meta(data)?;
    let mut visited = HashSet::new();
    let mut root_entries = Vec::new();
    collect_bucket_entries(
        data,
        meta.page_size,
        meta.root_pgid,
        None,
        0,
        &mut visited,
        &mut root_entries,
    )?;

    let mut out = ImportedConfig::default();
    for entry in root_entries {
        let BucketEntry::SubBucket {
            key,
            root_pgid,
            inline_page,
        } = entry
        else {
            continue;
        };
        let name = String::from_utf8_lossy(key);
        if name.eq_ignore_ascii_case("Settings") {
            parse_settings_bucket(
                data,
                meta.page_size,
                root_pgid,
                inline_page,
                &mut visited,
                &mut out,
            )?;
        } else if name.eq_ignore_ascii_case("Torrents") {
            parse_torrents_bucket(
                data,
                meta.page_size,
                root_pgid,
                inline_page,
                &mut visited,
                &mut out,
            )?;
        } else if name.eq_ignore_ascii_case("Viewed") {
            parse_viewed_bucket(
                data,
                meta.page_size,
                root_pgid,
                inline_page,
                &mut visited,
                &mut out,
            )?;
        }
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) fn build_synthetic_bbolt_for_tests() -> Vec<u8> {
    const PAGE_SIZE: usize = 4096;

    fn write_meta(page: &mut [u8], pgid: u64, root: u64, total_pgid: u64, txid: u64) {
        page[0..8].copy_from_slice(&pgid.to_le_bytes());
        page[8..10].copy_from_slice(&META_PAGE_FLAG.to_le_bytes());
        page[16..20].copy_from_slice(&BBOLT_MAGIC.to_le_bytes());
        page[20..24].copy_from_slice(&BBOLT_VERSION.to_le_bytes());
        page[24..28].copy_from_slice(&(PAGE_SIZE as u32).to_le_bytes());
        page[32..40].copy_from_slice(&root.to_le_bytes());
        page[56..64].copy_from_slice(&total_pgid.to_le_bytes());
        page[64..72].copy_from_slice(&txid.to_le_bytes());
        let sum = fnv1a_64(&page[16..72]);
        page[72..80].copy_from_slice(&sum.to_le_bytes());
    }

    fn build_leaf_page(
        id: u64,
        entries: &[(u32, &[u8], &[u8])],
        fixed_len: Option<usize>,
    ) -> Vec<u8> {
        let hdr_table = PAGE_HEADER_LEN + entries.len() * LEAF_ELEM_LEN;
        let data_len: usize = entries.iter().map(|(_, k, v)| k.len() + v.len()).sum();
        let total = fixed_len.unwrap_or(hdr_table + data_len);
        let mut page = vec![0u8; total];
        page[0..8].copy_from_slice(&id.to_le_bytes());
        page[8..10].copy_from_slice(&LEAF_PAGE_FLAG.to_le_bytes());
        page[10..12].copy_from_slice(&(entries.len() as u16).to_le_bytes());
        let mut write_pos = hdr_table;
        for (i, (flags, k, v)) in entries.iter().enumerate() {
            let elem_off = PAGE_HEADER_LEN + i * LEAF_ELEM_LEN;
            let rel_pos = (write_pos - elem_off) as u32;
            page[elem_off..elem_off + 4].copy_from_slice(&flags.to_le_bytes());
            page[elem_off + 4..elem_off + 8].copy_from_slice(&rel_pos.to_le_bytes());
            page[elem_off + 8..elem_off + 12].copy_from_slice(&(k.len() as u32).to_le_bytes());
            page[elem_off + 12..elem_off + 16].copy_from_slice(&(v.len() as u32).to_le_bytes());
            page[write_pos..write_pos + k.len()].copy_from_slice(k);
            write_pos += k.len();
            page[write_pos..write_pos + v.len()].copy_from_slice(v);
            write_pos += v.len();
        }
        page
    }

    let mut db = vec![0u8; PAGE_SIZE * 5];
    // Meta page 0 has older txid=1 pointing to invalid root=99 to verify txid selection.
    write_meta(&mut db[0..PAGE_SIZE], 0, 99, 5, 1);
    // Meta page 1 has newer txid=2 pointing to root leaf page 2.
    write_meta(&mut db[PAGE_SIZE..PAGE_SIZE * 2], 1, 2, 5, 2);

    // Inline sub-bucket for Viewed containing one flat JSON entry.
    let hash1 = "0123456789abcdef0123456789abcdef01234567";
    let viewed_val = br#"{"file_index":2,"position":120,"duration":600}"#;
    let inline_viewed_page = build_leaf_page(0, &[(0, hash1.as_bytes(), viewed_val)], None);
    let mut inline_viewed_bucket = vec![0u8; BUCKET_HEADER_LEN + inline_viewed_page.len()];
    // root=0 marks an inline sub-bucket whose embedded page follows the 16-byte bucket header.
    inline_viewed_bucket[BUCKET_HEADER_LEN..].copy_from_slice(&inline_viewed_page);

    let mut settings_bucket = [0u8; BUCKET_HEADER_LEN];
    settings_bucket[0..8].copy_from_slice(&3u64.to_le_bytes());
    let mut torrents_bucket = [0u8; BUCKET_HEADER_LEN];
    torrents_bucket[0..8].copy_from_slice(&4u64.to_le_bytes());

    let root_page = build_leaf_page(
        2,
        &[
            (BUCKET_LEAF_FLAG, b"Settings", &settings_bucket),
            (BUCKET_LEAF_FLAG, b"Torrents", &torrents_bucket),
            (BUCKET_LEAF_FLAG, b"Viewed", &inline_viewed_bucket),
        ],
        Some(PAGE_SIZE),
    );
    db[PAGE_SIZE * 2..PAGE_SIZE * 3].copy_from_slice(&root_page);

    let settings_json = br#"{"CacheSize":67108864,"ConnectionsLimit":18,"DisableUTP":true,"EnableDLNA":true,"ProxyURL":"socks5h://127.0.0.1:2080"}"#;
    let settings_page = build_leaf_page(3, &[(0, b"BitTorr", settings_json)], Some(PAGE_SIZE));
    db[PAGE_SIZE * 3..PAGE_SIZE * 4].copy_from_slice(&settings_page);

    let torrent_json = format!(
        r#"{{"Link":"magnet:?xt=urn:btih:{hash1}","Title":"Sample Film","Poster":"https://example.com/poster.jpg","Category":"movie","Data":"notes"}}"#
    );
    let torrents_page = build_leaf_page(
        4,
        &[(0, hash1.as_bytes(), torrent_json.as_bytes())],
        Some(PAGE_SIZE),
    );
    db[PAGE_SIZE * 4..PAGE_SIZE * 5].copy_from_slice(&torrents_page);

    db
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bbolt_import_reads_synthetic_torrents_settings_and_viewed() {
        let db = build_synthetic_bbolt_for_tests();
        let imported = parse_bbolt_bytes(&db).unwrap();
        let s = imported.settings_json.expect("settings must be extracted");
        assert_eq!(s.get("ConnectionsLimit").and_then(Value::as_u64), Some(18));
        assert_eq!(s.get("DisableUTP").and_then(Value::as_bool), Some(true));
        assert_eq!(
            s.get("ProxyURL").and_then(Value::as_str),
            Some("socks5h://127.0.0.1:2080")
        );

        assert_eq!(imported.torrents.len(), 1);
        let t = &imported.torrents[0];
        assert_eq!(t.hash, "0123456789abcdef0123456789abcdef01234567");
        assert_eq!(t.title, "Sample Film");
        assert_eq!(t.poster, "https://example.com/poster.jpg");
        assert_eq!(t.category, "movie");
        assert_eq!(t.data, "notes");

        assert_eq!(imported.viewed.len(), 1);
        assert_eq!(
            imported.viewed[0].hash,
            "0123456789abcdef0123456789abcdef01234567"
        );
        assert_eq!(imported.viewed[0].file_index, 2);
        assert_eq!(imported.viewed[0].position_secs, 120);
        assert_eq!(imported.viewed[0].duration_secs, 600);
        assert!(
            imported.warnings.is_empty(),
            "unexpected warnings: {:?}",
            imported.warnings
        );
    }

    #[test]
    fn bbolt_import_rejects_corrupt_cycle_and_truncated_files() {
        // Truncated file
        let trunc_err = parse_bbolt_bytes(&[0u8; 32]).unwrap_err().to_string();
        assert!(
            trunc_err.contains("truncated"),
            "unexpected truncated error: {trunc_err}"
        );

        // Bad magic
        let mut bad_magic = build_synthetic_bbolt_for_tests();
        bad_magic[16..20].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
        bad_magic[4096 + 16..4096 + 20].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
        let magic_err = parse_bbolt_bytes(&bad_magic).unwrap_err().to_string();
        assert!(
            magic_err.contains("meta"),
            "unexpected bad magic error: {magic_err}"
        );

        // Self-referencing branch cycle at root page 2
        let mut cyclic = build_synthetic_bbolt_for_tests();
        let page2 = &mut cyclic[4096 * 2..4096 * 3];
        page2.fill(0);
        page2[0..8].copy_from_slice(&2u64.to_le_bytes());
        page2[8..10].copy_from_slice(&BRANCH_PAGE_FLAG.to_le_bytes());
        page2[10..12].copy_from_slice(&1u16.to_le_bytes());
        page2[16..20].copy_from_slice(&16u32.to_le_bytes());
        page2[20..24].copy_from_slice(&1u32.to_le_bytes());
        page2[24..32].copy_from_slice(&2u64.to_le_bytes());
        page2[32] = b'a';
        let cycle_err = parse_bbolt_bytes(&cyclic).unwrap_err().to_string();
        assert!(
            cycle_err.contains("cycle"),
            "unexpected cycle error: {cycle_err}"
        );
    }

    #[test]
    fn bbolt_import_accepts_empty_subbucket_and_rejects_mismatched_meta_page_size() {
        const PAGE_SIZE: usize = 4096;
        let mut db = vec![0u8; PAGE_SIZE * 3];

        // Meta page 0: valid pageSize=4096, txid=1, root=2.
        {
            let p0 = &mut db[0..PAGE_SIZE];
            p0[8..10].copy_from_slice(&META_PAGE_FLAG.to_le_bytes());
            p0[16..20].copy_from_slice(&BBOLT_MAGIC.to_le_bytes());
            p0[20..24].copy_from_slice(&BBOLT_VERSION.to_le_bytes());
            p0[24..28].copy_from_slice(&(PAGE_SIZE as u32).to_le_bytes());
            p0[32..40].copy_from_slice(&2u64.to_le_bytes());
            p0[56..64].copy_from_slice(&3u64.to_le_bytes());
            p0[64..72].copy_from_slice(&1u64.to_le_bytes());
            let sum = fnv1a_64(&p0[16..72]);
            p0[72..80].copy_from_slice(&sum.to_le_bytes());
        }
        // Meta page 1: higher txid=99 pointing to invalid root=99, but mismatched pageSize=8192.
        {
            let p1 = &mut db[PAGE_SIZE..PAGE_SIZE * 2];
            p1[0..8].copy_from_slice(&1u64.to_le_bytes());
            p1[8..10].copy_from_slice(&META_PAGE_FLAG.to_le_bytes());
            p1[16..20].copy_from_slice(&BBOLT_MAGIC.to_le_bytes());
            p1[20..24].copy_from_slice(&BBOLT_VERSION.to_le_bytes());
            p1[24..28].copy_from_slice(&8192u32.to_le_bytes());
            p1[32..40].copy_from_slice(&99u64.to_le_bytes());
            p1[56..64].copy_from_slice(&3u64.to_le_bytes());
            p1[64..72].copy_from_slice(&99u64.to_le_bytes());
            let sum = fnv1a_64(&p1[16..72]);
            p1[72..80].copy_from_slice(&sum.to_le_bytes());
        }
        // Root leaf page 2 with one empty 16-byte sub-bucket ("Torrents", root=0, no embedded page).
        {
            let p2 = &mut db[PAGE_SIZE * 2..PAGE_SIZE * 3];
            p2[0..8].copy_from_slice(&2u64.to_le_bytes());
            p2[8..10].copy_from_slice(&LEAF_PAGE_FLAG.to_le_bytes());
            p2[10..12].copy_from_slice(&1u16.to_le_bytes());
            let key = b"Torrents";
            let elem_off = PAGE_HEADER_LEN;
            let write_pos = PAGE_HEADER_LEN + LEAF_ELEM_LEN;
            let rel_pos = (write_pos - elem_off) as u32;
            p2[elem_off..elem_off + 4].copy_from_slice(&BUCKET_LEAF_FLAG.to_le_bytes());
            p2[elem_off + 4..elem_off + 8].copy_from_slice(&rel_pos.to_le_bytes());
            p2[elem_off + 8..elem_off + 12].copy_from_slice(&(key.len() as u32).to_le_bytes());
            p2[elem_off + 12..elem_off + 16]
                .copy_from_slice(&(BUCKET_HEADER_LEN as u32).to_le_bytes());
            p2[write_pos..write_pos + key.len()].copy_from_slice(key);
            // 16 zero bytes follow as an empty bucket header (root=0, sequence=0).
        }

        let parsed = parse_bbolt_bytes(&db)
            .expect("mismatched m1 must fall back to m0 and accept empty sub-bucket");
        assert!(parsed.torrents.is_empty());
        assert!(parsed.viewed.is_empty());
        assert!(parsed.settings_json.is_none());
        assert!(parsed.warnings.is_empty());
    }
}
