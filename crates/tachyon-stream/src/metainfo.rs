//! Torrent metainfo (`.torrent` single/multi-file) and `magnet:` URI parser.

use std::collections::BTreeSet;

use anyhow::{Result, bail};

use crate::bencode::{self, BValue};
use crate::sha1::Sha1;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TorrentFileInfo {
    /// 1-based file index matching streaming API (`id=1..N`).
    pub id: usize,
    pub path: String,
    pub length: u64,
    pub offset: u64,
}

#[derive(Debug, Clone)]
pub struct TorrentMeta {
    pub info_hash: [u8; 20],
    pub hash_hex: String,
    pub name: String,
    pub piece_length: usize,
    pub total_size: u64,
    pub piece_hashes: Vec<[u8; 20]>,
    pub files: Vec<TorrentFileInfo>,
    pub trackers: Vec<String>,
    pub raw_info: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct MagnetLink {
    pub info_hash: [u8; 20],
    pub hash_hex: String,
    pub name: String,
    pub trackers: Vec<String>,
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn decode_hex_hash(raw: &str) -> Result<[u8; 20]> {
    let s = raw.trim();
    if s.len() != 40 {
        bail!("expected 40-char hex info_hash, got {}", s.len());
    }
    let mut out = [0u8; 20];
    for (i, chunk) in s.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let hex_str = std::str::from_utf8(chunk)?;
        out[i] = u8::from_str_radix(hex_str, 16)?;
    }
    Ok(out)
}

/// Decode 32-character RFC 4648 base32 BitTorrent info_hash (common in magnet links).
pub fn decode_base32_hash(raw: &str) -> Result<[u8; 20]> {
    let clean: Vec<u8> = raw
        .trim()
        .trim_end_matches('=')
        .bytes()
        .map(|b| b.to_ascii_uppercase())
        .collect();
    if clean.len() != 32 {
        bail!("expected 32-char base32 info_hash, got {}", clean.len());
    }
    let mut out = [0u8; 20];
    let mut buffer: u32 = 0;
    let mut bits: u8 = 0;
    let mut out_idx = 0usize;
    for b in clean {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'2'..=b'7' => 26 + (b - b'2'),
            other => bail!("invalid base32 char byte 0x{other:02x}"),
        };
        buffer = (buffer << 5) | u32::from(val);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out[out_idx] = ((buffer >> bits) & 0xff) as u8;
            out_idx += 1;
        }
    }
    Ok(out)
}

pub fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(s) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(s, 16)
        {
            out.push(val);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn parse_magnet_uri(uri: &str) -> Result<MagnetLink> {
    let trimmed = uri.trim();
    let query = trimmed
        .strip_prefix("magnet:?")
        .ok_or_else(|| anyhow::anyhow!("not a magnet URI"))?;

    let mut hash: Option<[u8; 20]> = None;
    let mut name = String::new();
    let mut trackers_set = BTreeSet::new();

    for part in query.split('&') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        let dec = percent_decode(v);
        match k {
            "xt" => {
                if let Some(btih) = dec.strip_prefix("urn:btih:") {
                    let b = btih.trim();
                    if b.len() == 40 {
                        hash = Some(decode_hex_hash(b)?);
                    } else if b.len() == 32 {
                        hash = Some(decode_base32_hash(b)?);
                    } else {
                        bail!("unsupported btih length {}", b.len());
                    }
                }
            }
            "dn" if name.is_empty() => {
                name = dec.trim().to_string();
            }
            "tr" => {
                let t = dec.trim();
                if !t.is_empty() {
                    trackers_set.insert(t.to_string());
                }
            }
            _ => {}
        }
    }

    let info_hash = hash.ok_or_else(|| anyhow::anyhow!("magnet URI missing urn:btih"))?;
    let hash_hex = to_hex(&info_hash);
    if name.is_empty() {
        name = hash_hex.clone();
    }
    Ok(MagnetLink {
        info_hash,
        hash_hex,
        name,
        trackers: trackers_set.into_iter().collect(),
    })
}

/// Build `TorrentMeta` from an `info` dictionary's exact raw bencoded bytes plus optional trackers.
pub fn parse_info_dict_bytes(
    raw_info: &[u8],
    expected_hash: Option<[u8; 20]>,
    trackers: Vec<String>,
) -> Result<TorrentMeta> {
    let computed_hash = Sha1::digest(raw_info);
    if let Some(exp) = expected_hash
        && exp != computed_hash
    {
        bail!(
            "info_hash mismatch: expected {}, got {}",
            to_hex(&exp),
            to_hex(&computed_hash)
        );
    }
    let info = bencode::decode(raw_info)?;
    let piece_length_i64 = info
        .get("piece length")
        .and_then(BValue::as_int)
        .ok_or_else(|| anyhow::anyhow!("torrent info missing piece length"))?;
    if piece_length_i64 <= 0 || piece_length_i64 > 64 * 1024 * 1024 {
        bail!("invalid piece length {piece_length_i64}");
    }
    let piece_length = piece_length_i64 as usize;

    let pieces_raw = info
        .get("pieces")
        .and_then(BValue::as_bytes)
        .ok_or_else(|| anyhow::anyhow!("torrent info missing pieces"))?;
    if pieces_raw.is_empty() || !pieces_raw.len().is_multiple_of(20) {
        bail!("invalid pieces length {}", pieces_raw.len());
    }
    let mut piece_hashes = Vec::with_capacity(pieces_raw.len() / 20);
    for chunk in pieces_raw.as_chunks::<20>().0 {
        piece_hashes.push(*chunk);
    }

    let name = info
        .get("name")
        .and_then(BValue::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("torrent")
        .to_string();

    let mut files = Vec::new();
    let mut total_size = 0u64;
    if let Some(file_list) = info.get("files").and_then(BValue::as_list) {
        for (idx, item) in file_list.iter().enumerate() {
            let len_i64 = item
                .get("length")
                .and_then(BValue::as_int)
                .ok_or_else(|| anyhow::anyhow!("file missing length"))?;
            if len_i64 < 0 {
                bail!("negative file length {len_i64}");
            }
            let len = len_i64 as u64;
            let path_parts = item
                .get("path")
                .and_then(BValue::as_list)
                .ok_or_else(|| anyhow::anyhow!("file missing path"))?;
            let path: Vec<String> = path_parts
                .iter()
                .filter_map(|p| {
                    p.as_bytes()
                        .map(|b| String::from_utf8_lossy(b).into_owned())
                })
                .collect();
            let joined = if path.is_empty() {
                format!("file_{}", idx + 1)
            } else {
                path.join("/")
            };
            files.push(TorrentFileInfo {
                id: idx + 1,
                path: joined,
                length: len,
                offset: total_size,
            });
            total_size = total_size.saturating_add(len);
        }
    } else {
        let len_i64 = info
            .get("length")
            .and_then(BValue::as_int)
            .ok_or_else(|| anyhow::anyhow!("single-file torrent missing length"))?;
        if len_i64 < 0 {
            bail!("negative torrent length {len_i64}");
        }
        let len = len_i64 as u64;
        files.push(TorrentFileInfo {
            id: 1,
            path: name.clone(),
            length: len,
            offset: 0,
        });
        total_size = len;
    }

    Ok(TorrentMeta {
        info_hash: computed_hash,
        hash_hex: to_hex(&computed_hash),
        name,
        piece_length,
        total_size,
        piece_hashes,
        files,
        trackers,
        raw_info: raw_info.to_vec(),
    })
}

pub fn parse_torrent_bytes(raw: &[u8]) -> Result<TorrentMeta> {
    let root = bencode::decode(raw)?;
    let raw_info = bencode::extract_info_raw_slice(raw)?;

    let mut trackers_set = BTreeSet::new();
    if let Some(a) = root.get("announce").and_then(BValue::as_str) {
        let t = a.trim();
        if !t.is_empty() {
            trackers_set.insert(t.to_string());
        }
    }
    if let Some(tiers) = root.get("announce-list").and_then(BValue::as_list) {
        for tier in tiers {
            if let Some(urls) = tier.as_list() {
                for u in urls {
                    if let Some(s) = u.as_str() {
                        let t = s.trim();
                        if !t.is_empty() {
                            trackers_set.insert(t.to_string());
                        }
                    }
                }
            }
        }
    }

    parse_info_dict_bytes(raw_info, None, trackers_set.into_iter().collect())
}

impl TorrentMeta {
    pub fn piece_size(&self, piece_idx: usize) -> usize {
        if piece_idx >= self.piece_hashes.len() {
            return 0;
        }
        let start = (piece_idx as u64).saturating_mul(self.piece_length as u64);
        let rem = self.total_size.saturating_sub(start);
        rem.min(self.piece_length as u64) as usize
    }

    pub fn file_piece_range(&self, file: &TorrentFileInfo) -> (usize, usize) {
        if file.length == 0 || self.piece_length == 0 || self.piece_hashes.is_empty() {
            return (0, 0);
        }
        let pl = self.piece_length as u64;
        let first = (file.offset / pl) as usize;
        let last_byte = file.offset.saturating_add(file.length - 1);
        let last = ((last_byte / pl) as usize).min(self.piece_hashes.len() - 1);
        (first, last)
    }

    pub fn select_file(&self, id: Option<usize>) -> Option<&TorrentFileInfo> {
        if let Some(target_id) = id
            && let Some(f) = self.files.iter().find(|f| f.id == target_id)
        {
            return Some(f);
        }
        // Default: pick largest media file (or largest file)
        self.files
            .iter()
            .max_by_key(|f| (is_media_extension(&f.path), f.length))
    }
}

pub fn is_media_extension(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [
        ".mkv", ".mp4", ".avi", ".mov", ".webm", ".ts", ".m2ts", ".m4v", ".mpg", ".mpeg", ".flv",
        ".wmv", ".mp3", ".flac", ".aac", ".ogg", ".wav", ".m4a",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext))
}

pub fn is_subtitle_ext(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".srt", ".vtt", ".ass", ".ssa", ".sub"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

pub fn is_subtitle_or_ext_audio_ext(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [
        ".srt", ".vtt", ".ass", ".ssa", ".sub", ".idx", ".sup", ".mka", ".ac3", ".eac3", ".dts",
        ".aac",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext))
}

pub fn file_stem_for_match(path: &str) -> &str {
    let fname = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match fname.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => fname,
    }
}

/// Checks whether `candidate_path`'s filename contains `media_stem` as a whole token
/// (avoiding false matches like `Movie2.srt` or `MyMovie.srt` for `Movie`).
pub fn contains_whole_name(candidate_path: &str, media_stem: &str) -> bool {
    if media_stem.is_empty() {
        return false;
    }
    let fname = candidate_path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(candidate_path);
    let cand_low = fname.to_lowercase();
    let stem_low = media_stem.to_lowercase();
    let mut search_from = 0usize;
    while let Some(rel) = cand_low[search_from..].find(&stem_low) {
        let start = search_from + rel;
        let end = start + stem_low.len();
        let left_ok = start == 0
            || cand_low[..start]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric());
        let right_ok = end == cand_low.len()
            || cand_low[end..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric());
        if left_ok && right_ok {
            return true;
        }
        if let Some(ch) = cand_low[start..].chars().next() {
            search_from = start + ch.len_utf8();
        } else {
            break;
        }
    }
    false
}

/// Converts SubRip (`.srt`) subtitle timestamps/markup into WebVTT (`WEBVTT`).
pub fn srt_to_vtt(srt: &str) -> String {
    let mut out = String::with_capacity(srt.len() + 16);
    out.push_str("WEBVTT\n\n");
    for line in srt.trim_start_matches('\u{FEFF}').lines() {
        let clean = line.trim_end_matches('\r');
        if clean.contains("-->") {
            out.push_str(&clean.replace(',', "."));
        } else {
            out.push_str(clean);
        }
        out.push('\n');
    }
    out
}

pub fn mime_for_filename(path: &str) -> &'static str {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".mkv") {
        "video/x-matroska"
    } else if lower.ends_with(".mp4") || lower.ends_with(".m4v") {
        "video/mp4"
    } else if lower.ends_with(".webm") {
        "video/webm"
    } else if lower.ends_with(".avi") {
        "video/x-msvideo"
    } else if lower.ends_with(".mov") {
        "video/quicktime"
    } else if lower.ends_with(".ts") || lower.ends_with(".m2ts") || lower.ends_with(".mts") {
        "video/mp2t"
    } else if lower.ends_with(".mp3") {
        "audio/mpeg"
    } else if lower.ends_with(".flac") {
        "audio/flac"
    } else if lower.ends_with(".ogg") {
        "audio/ogg"
    } else if lower.ends_with(".wav") {
        "audio/wav"
    } else if lower.ends_with(".m4a") || lower.ends_with(".aac") {
        "audio/mp4"
    } else if lower.ends_with(".mka") {
        "audio/x-matroska"
    } else if lower.ends_with(".srt") {
        "application/x-subrip"
    } else if lower.ends_with(".vtt") {
        "text/vtt"
    } else if lower.ends_with(".ass") || lower.ends_with(".ssa") {
        "text/x-ssa"
    } else {
        "application/octet-stream"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn magnet_parses_hex_and_base32_and_trackers() {
        let hex_uri = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Sample+Video.mkv&tr=udp%3A%2F%2F127.0.0.1%3A6969";
        let m1 = parse_magnet_uri(hex_uri).unwrap();
        assert_eq!(m1.hash_hex, "0123456789abcdef0123456789abcdef01234567");
        assert_eq!(m1.name, "Sample Video.mkv");
        assert_eq!(m1.trackers, vec!["udp://127.0.0.1:6969"]);

        // 32 A's in base32 = 20 zero bytes
        let b32_uri = "magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
        let m2 = parse_magnet_uri(b32_uri).unwrap();
        assert_eq!(m2.info_hash, [0u8; 20]);
    }

    #[test]
    fn multifile_torrent_calculates_offsets_and_piece_ranges() {
        let mut f1 = BTreeMap::new();
        f1.insert(b"length".to_vec(), BValue::Int(1000));
        f1.insert(
            b"path".to_vec(),
            BValue::List(vec![BValue::Bytes(b"poster.jpg".to_vec())]),
        );
        let mut f2 = BTreeMap::new();
        f2.insert(b"length".to_vec(), BValue::Int(40000));
        f2.insert(
            b"path".to_vec(),
            BValue::List(vec![BValue::Bytes(b"video.mkv".to_vec())]),
        );

        let mut info = BTreeMap::new();
        info.insert(
            b"files".to_vec(),
            BValue::List(vec![BValue::Dict(f1), BValue::Dict(f2)]),
        );
        info.insert(b"name".to_vec(), BValue::Bytes(b"Release".to_vec()));
        info.insert(b"piece length".to_vec(), BValue::Int(16384));
        info.insert(b"pieces".to_vec(), BValue::Bytes(vec![0x11; 60])); // 3 pieces

        let mut root = BTreeMap::new();
        root.insert(b"info".to_vec(), BValue::Dict(info));
        let raw = bencode::encode(&BValue::Dict(root));

        let meta = parse_torrent_bytes(&raw).unwrap();
        assert_eq!(meta.files.len(), 2);
        assert_eq!(meta.total_size, 41000);
        assert_eq!(meta.piece_size(0), 16384);
        assert_eq!(meta.piece_size(2), 41000 - 32768);
        let vid = meta.select_file(None).unwrap();
        assert_eq!(vid.id, 2);
        assert_eq!(vid.path, "video.mkv");
        assert_eq!(meta.file_piece_range(vid), (0, 2));
    }
}
