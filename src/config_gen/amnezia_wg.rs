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
