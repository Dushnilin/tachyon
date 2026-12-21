//! Strict Bencode decoder, encoder, and exact `info` dictionary slice extractor (BEP-3).

use std::collections::BTreeMap;

use anyhow::{Result, bail};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BValue {
    Int(i64),
    Bytes(Vec<u8>),
    List(Vec<BValue>),
    Dict(BTreeMap<Vec<u8>, BValue>),
}

impl BValue {
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        self.as_bytes().and_then(|b| std::str::from_utf8(b).ok())
    }

    pub fn as_list(&self) -> Option<&[BValue]> {
        match self {
            Self::List(l) => Some(l),
            _ => None,
        }
    }

    pub fn as_dict(&self) -> Option<&BTreeMap<Vec<u8>, BValue>> {
        match self {
            Self::Dict(d) => Some(d),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&BValue> {
        self.as_dict()?.get(key.as_bytes())
    }
}

pub fn decode(data: &[u8]) -> Result<BValue> {
    let (val, consumed) = decode_prefix(data)?;
    if consumed != data.len() {
        bail!(
            "trailing bytes after bencode root: {}",
            data.len() - consumed
        );
    }
    Ok(val)
}

pub fn decode_prefix(data: &[u8]) -> Result<(BValue, usize)> {
    let mut pos = 0usize;
    let val = parse_value(data, &mut pos, 0)?;
    Ok((val, pos))
}

fn parse_value(data: &[u8], pos: &mut usize, depth: usize) -> Result<BValue> {
    if depth > 64 {
        bail!("bencode nesting depth exceeded");
    }
    let Some(&ch) = data.get(*pos) else {
        bail!("unexpected end of bencode input");
    };
    match ch {
        b'i' => {
            *pos += 1;
            let start = *pos;
            let Some(rel_end) = data[start..].iter().position(|&b| b == b'e') else {
                bail!("unterminated bencode integer");
            };
            let raw = std::str::from_utf8(&data[start..start + rel_end])?;
            if raw.is_empty()
                || raw == "-0"
                || (raw.len() > 1 && raw.starts_with('0'))
                || (raw.len() > 2 && raw.starts_with("-0"))
            {
                bail!("invalid bencode integer encoding: {raw}");
            }
            let num = raw.parse::<i64>()?;
            *pos = start + rel_end + 1;
            Ok(BValue::Int(num))
        }
        b'l' => {
            *pos += 1;
            let mut items = Vec::new();
            while *pos < data.len() && data[*pos] != b'e' {
                items.push(parse_value(data, pos, depth + 1)?);
            }
            if data.get(*pos) != Some(&b'e') {
                bail!("unterminated bencode list");
            }
            *pos += 1;
            Ok(BValue::List(items))
        }
        b'd' => {
            *pos += 1;
            let mut map = BTreeMap::new();
            while *pos < data.len() && data[*pos] != b'e' {
                let key = match parse_value(data, pos, depth + 1)? {
                    BValue::Bytes(b) => b,
                    _ => bail!("bencode dictionary key must be bytes"),
                };
                let val = parse_value(data, pos, depth + 1)?;
                map.insert(key, val);
            }
            if data.get(*pos) != Some(&b'e') {
                bail!("unterminated bencode dict");
            }
            *pos += 1;
            Ok(BValue::Dict(map))
        }
        b'0'..=b'9' => {
            let start = *pos;
            let Some(rel_colon) = data[start..].iter().position(|&b| b == b':') else {
                bail!("missing colon in bencode byte string");
            };
            let len_str = std::str::from_utf8(&data[start..start + rel_colon])?;
            if len_str.len() > 1 && len_str.starts_with('0') {
                bail!("leading zero in bencode byte string length");
            }
            let len: usize = len_str.parse()?;
            let bytes_start = start + rel_colon + 1;
            let bytes_end = bytes_start
                .checked_add(len)
                .ok_or_else(|| anyhow::anyhow!("bencode length overflow"))?;
            if bytes_end > data.len() {
                bail!("bencode byte string truncated");
            }
            *pos = bytes_end;
            Ok(BValue::Bytes(data[bytes_start..bytes_end].to_vec()))
        }
        other => bail!(
            "invalid bencode prefix byte 0x{other:02x} at offset {}",
            *pos
        ),
    }
}

pub fn encode(val: &BValue) -> Vec<u8> {
    let mut out = Vec::new();
    encode_into(val, &mut out);
    out
}

fn encode_into(val: &BValue, out: &mut Vec<u8>) {
    match val {
        BValue::Int(n) => {
            out.push(b'i');
            out.extend_from_slice(n.to_string().as_bytes());
            out.push(b'e');
        }
        BValue::Bytes(b) => {
            out.extend_from_slice(b.len().to_string().as_bytes());
            out.push(b':');
            out.extend_from_slice(b);
        }
        BValue::List(list) => {
            out.push(b'l');
            for item in list {
                encode_into(item, out);
            }
            out.push(b'e');
        }
        BValue::Dict(dict) => {
            out.push(b'd');
            for (k, v) in dict {
                out.extend_from_slice(k.len().to_string().as_bytes());
                out.push(b':');
                out.extend_from_slice(k);
                encode_into(v, out);
            }
            out.push(b'e');
        }
    }
}

/// Extract the exact raw byte slice of the top-level `"info"` dictionary from a `.torrent` file,
/// preserving non-canonical byte layout if any, so `Sha1::digest(slice)` matches the swarm `info_hash`.
pub fn extract_info_raw_slice(data: &[u8]) -> Result<&[u8]> {
    let mut pos = 0usize;
    if data.first() != Some(&b'd') {
        bail!("torrent root is not a bencode dictionary");
    }
    pos += 1;
    while pos < data.len() && data[pos] != b'e' {
        let key = match parse_value(data, &mut pos, 1)? {
            BValue::Bytes(b) => b,
            _ => bail!("non-bytes key in root dict"),
        };
        let val_start = pos;
        let _ = parse_value(data, &mut pos, 1)?;
        let val_end = pos;
        if key == b"info" {
            return Ok(&data[val_start..val_end]);
        }
    }
    bail!("torrent metadata missing 'info' dictionary")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sha1::Sha1;

    #[test]
    fn roundtrip_bencode_and_exact_info_slice() {
        let mut info = BTreeMap::new();
        info.insert(b"length".to_vec(), BValue::Int(12345));
        info.insert(b"name".to_vec(), BValue::Bytes(b"movie.mkv".to_vec()));
        info.insert(b"piece length".to_vec(), BValue::Int(16384));
        info.insert(b"pieces".to_vec(), BValue::Bytes(vec![0xAB; 20]));
        let mut root = BTreeMap::new();
        root.insert(
            b"announce".to_vec(),
            BValue::Bytes(b"http://127.0.0.1/announce".to_vec()),
        );
        root.insert(b"info".to_vec(), BValue::Dict(info.clone()));

        let raw = encode(&BValue::Dict(root));
        let decoded = decode(&raw).unwrap();
        assert_eq!(
            decoded.get("announce").unwrap().as_str(),
            Some("http://127.0.0.1/announce")
        );

        let info_slice = extract_info_raw_slice(&raw).unwrap();
        assert_eq!(
            Sha1::digest(info_slice),
            Sha1::digest(&encode(&BValue::Dict(info)))
        );
    }

    #[test]
    fn rejects_malformed_bencode() {
        assert!(decode(b"i-0e").is_err());
        assert!(decode(b"i01e").is_err());
        assert!(decode(b"5:abc").is_err());
        assert!(decode(b"d1:ai1e").is_err());
    }
}
