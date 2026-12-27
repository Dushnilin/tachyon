use super::*;

/// Collects server JSON objects across all supported FPTN server arrays.
pub fn collect_fptn_token_servers(decoded: &Value) -> Vec<Value> {
    let mut servers = Vec::new();
    for key in [
        "servers",
        "censorship_zone_servers",
        "censored_zone_servers",
    ] {
        if let Some(arr) = decoded.get(key).and_then(Value::as_array) {
            for item in arr {
                if item.is_object() {
                    servers.push(item.clone());
                }
            }
        }
    }
    servers
}

/// Counts valid servers across all supported FPTN server arrays.
pub fn count_fptn_token_servers(decoded: &Value) -> usize {
    let mut count = 0usize;
    for key in [
        "servers",
        "censorship_zone_servers",
        "censored_zone_servers",
    ] {
        if let Some(arr) = decoded.get(key).and_then(Value::as_array) {
            for item in arr {
                let has_host = item
                    .get("host")
                    .or_else(|| item.get("ip"))
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty());
                if item.is_object() && has_host {
                    count += 1;
                }
            }
        }
    }
    count
}

/// Normalizes an FPTN token (`fptn:`, `fptn://`, `fptnb:`, `fptnb://`, multi-line, or raw JSON)
/// into a canonical single-line `fptn:` or `fptnb:` token accepted by `tachyon-core`.
pub fn normalize_fptn_token_input(raw_token: &str) -> Option<String> {
    let trimmed = raw_token.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('{') {
        let val: Value = serde_json::from_str(trimmed).ok()?;
        if !is_valid_fptn_payload_object(&val) {
            return None;
        }
        let compact = serde_json::to_vec(&val).ok()?;
        return Some(format!("fptn:{}", B64_STD.encode(&compact)));
    }
    let (is_brotli, mut body) = parse_fptn_prefix(trimmed)?;
    if let Some((before_hash, _)) = body.split_once('#') {
        body = before_hash;
    }
    let clean: String = body.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.is_empty() {
        return None;
    }
    Some(if is_brotli {
        format!("fptnb:{clean}")
    } else {
        format!("fptn:{clean}")
    })
}

/// Decodes an FPTN access token (`fptn:`, `fptn://`, `fptnb:`, `fptnb://`, raw JSON, or multi-line)
/// into its JSON payload, falling back to `<core_bin> fptn decode` for Brotli `fptnb:` tokens.
pub fn decode_fptn_token_json_with_core_bin(
    raw_token: &str,
    core_bin: Option<&str>,
) -> Option<Value> {
    let trimmed = raw_token.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('{')
        && let Ok(val) = serde_json::from_str::<Value>(trimmed)
        && is_valid_fptn_payload_object(&val)
    {
        return Some(val);
    }

    let (is_brotli, mut body) = parse_fptn_prefix(trimmed).unwrap_or((false, trimmed));
    if let Some((before_hash, _)) = body.split_once('#') {
        body = before_hash;
    }
    let clean: String = body.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.is_empty() {
        return None;
    }

    let mut padded = clean.replace('-', "+").replace('_', "/");
    while !padded.len().is_multiple_of(4) {
        padded.push('=');
    }
    if let Ok(decoded) = B64_STD
        .decode(&padded)
        .or_else(|_| B64_URL.decode(clean.trim_end_matches('=')))
        && let Ok(val) = serde_json::from_slice::<Value>(&decoded)
        && val.is_object()
    {
        return Some(val);
    }

    if is_brotli {
        const MAX_FPTN_DECODED_BYTES: usize = 4 * 1024 * 1024;
        let cli_token = format!("fptnb:{clean}");
        let mut candidates: Vec<String> = Vec::new();
        if let Some(bin) = core_bin.map(str::trim).filter(|s| !s.is_empty()) {
            candidates.push(bin.to_string());
        }
        let platform_core_bin = crate::platform::paths()
            .bin_dir
            .join("tachyon-core")
            .to_string_lossy()
            .replace('\\', "/");
        for fallback in [
            platform_core_bin.as_str(),
            "/usr/bin/tachyon-core",
            "/usr/sbin/tachyon-core",
            "tachyon-core",
        ] {
            if !fallback.is_empty() && !candidates.iter().any(|c| c == fallback) {
                candidates.push(fallback.to_string());
            }
        }
        for bin in candidates {
            if bin.starts_with('/') && !std::path::Path::new(&bin).is_file() {
                continue;
            }
            if let Ok(out) = std::process::Command::new(&bin)
                .args(["fptn", "decode", &cli_token])
                .output()
                && out.status.success()
                && out.stdout.len() <= MAX_FPTN_DECODED_BYTES
                && let Ok(val) = serde_json::from_slice::<Value>(&out.stdout)
                && val.is_object()
            {
                return Some(val);
            }
        }
    }
    None
}

/// Decodes a Base64-encoded `fptn://`, `fptn:`, `fptnb:`, or raw JSON FPTN token into its JSON payload.
pub fn decode_fptn_token_json(raw_token: &str) -> Option<Value> {
    decode_fptn_token_json_with_core_bin(raw_token, None)
}

/// Expands an `fptn://` access token into per-server `tachyon-core` FPTN outbounds,
/// sorting `preferred_server` to the front when specified.
pub fn expand_fptn_token_outbounds(
    base_tag: &str,
    raw_token: &str,
    sni_override: &str,
    bypass_method: &str,
    preferred_server: &str,
) -> Vec<(String, Value)> {
    let Some(decoded) = decode_fptn_token_json(raw_token) else {
        return Vec::new();
    };
    let username = decoded
        .get("username")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let password = decoded
        .get("password")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if username.is_empty() || password.is_empty() {
        return Vec::new();
    }
    let mut servers = collect_fptn_token_servers(&decoded);
    if servers.is_empty() {
        return Vec::new();
    }
    let pref_lc = preferred_server.trim().to_ascii_lowercase();
    if !pref_lc.is_empty() {
        servers.sort_by_key(|srv| {
            let nm = srv
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            let h = srv
                .get("host")
                .or_else(|| srv.get("ip"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            if nm == pref_lc || h == pref_lc {
                0usize
            } else {
                1usize
            }
        });
    }
    let mut out = Vec::new();
    let mut used_tags: HashSet<String> = HashSet::new();
    for (idx, srv) in servers.iter().enumerate() {
        let host = srv
            .get("host")
            .or_else(|| srv.get("ip"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if host.is_empty() {
            continue;
        }
        let port = srv.get("port").and_then(Value::as_u64).unwrap_or(443) as u16;
        let name = srv
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(host)
            .trim();
        let base_member_tag = if servers.len() == 1 && idx == 0 {
            base_tag.to_string()
        } else {
            format!("{base_tag}/{name}")
        };
        let mut member_tag = base_member_tag.clone();
        let mut dup_n = 2usize;
        while !used_tags.insert(member_tag.clone()) {
            member_tag = format!("{base_member_tag}-{dup_n}");
            dup_n += 1;
        }
        let mut obj = Map::new();
        obj.insert("type".into(), json!("fptn"));
        obj.insert("tag".into(), json!(member_tag));
        obj.insert("server".into(), json!(host));
        obj.insert("server_port".into(), json!(port));
        obj.insert("username".into(), json!(username));
        obj.insert("password".into(), json!(password));
        if let Some(fp) = srv
            .get("md5_fingerprint")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            obj.insert("md5_fingerprint".into(), json!(fp));
        }
        if !sni_override.is_empty() {
            obj.insert("sni".into(), json!(sni_override));
        }
        if !bypass_method.is_empty() {
            obj.insert("bypass_method".into(), json!(bypass_method));
        }
        out.push((member_tag, Value::Object(obj)));
    }
    out
}

/// Extracts all IPv4 FPTN server addresses across enabled outbound sources and sections
/// so `net_stack` can exclude them from TProxy self-interception.
pub fn extract_fptn_server_ips(store: &RouterStoreData) -> Vec<String> {
    let mut ips = Vec::new();
    fn push_ip(ips: &mut Vec<String>, candidate: &str) {
        let trimmed = candidate.trim();
        if trimmed.parse::<std::net::Ipv4Addr>().is_ok() && !ips.iter().any(|x| x == trimmed) {
            ips.push(trimmed.to_string());
        }
    }
    fn inspect_token(ips: &mut Vec<String>, tok: &str) {
        if let Some(decoded) = decode_fptn_token_json(tok) {
            for key in [
                "servers",
                "censorship_zone_servers",
                "censored_zone_servers",
            ] {
                if let Some(arr) = decoded.get(key).and_then(Value::as_array) {
                    for srv in arr {
                        if let Some(h) = srv
                            .get("host")
                            .or_else(|| srv.get("ip"))
                            .and_then(Value::as_str)
                        {
                            push_ip(ips, h);
                        }
                    }
                }
            }
        }
    }
    for src in &store.outbound_sources {
        if !src.enabled || src.source_type != "fptn" {
            continue;
        }
        if !src.server.is_empty() {
            push_ip(&mut ips, &src.server);
        }
        if !src.fptn_access_token.is_empty() {
            inspect_token(&mut ips, &src.fptn_access_token);
        }
        for link in &src.proxy_links {
            inspect_token(&mut ips, link);
            if let Some(node) = parse_proxy_uri(link, 0) {
                push_ip(&mut ips, &node.server);
            }
        }
    }
    for sec in &store.sections {
        if !sec.enabled {
            continue;
        }
        if !sec.fptn_access_token.is_empty() {
            inspect_token(&mut ips, &sec.fptn_access_token);
        }
        if !sec.fptn_preferred_server.is_empty() {
            push_ip(&mut ips, &sec.fptn_preferred_server);
        }
    }
    ips
}

pub(super) const AMNEZIA_VPN_MAX_PAYLOAD_BYTES: usize = 65536;
pub(super) const MAX_AMNEZIA_DEPTH: usize = 4;

/// Compact multiline or whitespace-wrapped `vpn://` share URIs into a single token line
/// while preserving any `#fragment` label.
pub fn compact_vpn_uri(raw: &str) -> String {
    let trimmed = raw.trim();
    if !trimmed.starts_with("vpn://") {
        return trimmed.to_string();
    }
    match trimmed.split_once('#') {
        Some((head, frag)) => {
            let compact_head: String = head.chars().filter(|c| !c.is_whitespace()).collect();
            let clean_frag = frag.trim();
            if clean_frag.is_empty() {
                compact_head
            } else {
                format!("{compact_head}#{clean_frag}")
            }
        }
        None => trimmed.chars().filter(|c| !c.is_whitespace()).collect(),
    }
}

pub(super) fn is_zlib_cmf_flg(cmf: u8, flg: u8) -> bool {
    (cmf & 0x0f) == 8
        && (cmf >> 4) <= 7
        && (flg & 0x20) == 0
        && ((u16::from(cmf) << 8) | u16::from(flg)).is_multiple_of(31)
}

pub(super) fn looks_like_zlib_or_qt(data: &[u8]) -> bool {
    if data.len() < 6 {
        return false;
    }
    if data[0] == 0 {
        return data.len() >= 10 && is_zlib_cmf_flg(data[4], data[5]);
    }
    is_zlib_cmf_flg(data[0], data[1])
}

pub(super) fn compute_adler32(bytes: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65521;
    let mut s1: u32 = 1;
    let mut s2: u32 = 0;
    for chunk in bytes.chunks(5552) {
        for &b in chunk {
            s1 += u32::from(b);
            s2 += s1;
        }
        s1 %= MOD_ADLER;
        s2 %= MOD_ADLER;
    }
    (s2 << 16) | s1
}

pub(super) struct DeflateReader<'a> {
    bytes: &'a [u8],
    pos: usize,
    bit_buf: u32,
    bit_cnt: u8,
}

impl<'a> DeflateReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            pos: 0,
            bit_buf: 0,
            bit_cnt: 0,
        }
    }

    #[inline]
    fn ensure(&mut self, n: u8) -> Option<()> {
        while self.bit_cnt < n {
            if self.pos >= self.bytes.len() {
                return None;
            }
            self.bit_buf |= u32::from(self.bytes[self.pos]) << self.bit_cnt;
            self.pos += 1;
            self.bit_cnt += 8;
        }
        Some(())
    }

    #[inline]
    fn read_bits(&mut self, n: u8) -> Option<u32> {
        if n == 0 {
            return Some(0);
        }
        self.ensure(n)?;
        let mask = (1u32 << n) - 1;
        let val = self.bit_buf & mask;
        self.bit_buf >>= n;
        self.bit_cnt -= n;
        Some(val)
    }

    /// Discard partial bits from the current byte and rewind any full unread bytes
    /// already pulled into `bit_buf`.
    fn align_byte(&mut self) {
        let discard = self.bit_cnt & 7;
        if discard > 0 {
            self.bit_buf >>= discard;
            self.bit_cnt -= discard;
        }
        let whole_bytes = (self.bit_cnt / 8) as usize;
        self.pos = self.pos.saturating_sub(whole_bytes);
        self.bit_buf = 0;
        self.bit_cnt = 0;
    }
}

pub(super) struct HuffTable {
    max_bits: u8,
    counts: [u16; 16],
    offsets: [u16; 16],
    symbols: Vec<u16>,
}

impl HuffTable {
    fn build(lengths: &[u8]) -> Option<Self> {
        const MAX_BITS: usize = 15;
        let mut counts = [0u16; 16];
        let mut max_bits = 0u8;
        for &len in lengths {
            if len as usize > MAX_BITS {
                return None;
            }
            if len > 0 {
                counts[len as usize] = counts[len as usize].checked_add(1)?;
                if len > max_bits {
                    max_bits = len;
                }
            }
        }
        if max_bits == 0 {
            return Some(Self {
                max_bits: 0,
                counts,
                offsets: [0u16; 16],
                symbols: Vec::new(),
            });
        }
        let mut left: i32 = 1;
        for &cnt in &counts[1..=usize::from(max_bits)] {
            left <<= 1;
            left -= i32::from(cnt);
            if left < 0 {
                return None;
            }
        }
        let mut offsets = [0u16; 16];
        let mut total = 0u16;
        for bits in 1..=MAX_BITS {
            offsets[bits] = total;
            total = total.checked_add(counts[bits])?;
        }
        let mut next_slot = offsets;
        let mut symbols = vec![0u16; total as usize];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let l = len as usize;
                let slot = next_slot[l] as usize;
                symbols[slot] = sym as u16;
                next_slot[l] += 1;
            }
        }
        Some(Self {
            max_bits,
            counts,
            offsets,
            symbols,
        })
    }

    fn decode(&self, reader: &mut DeflateReader<'_>) -> Option<u16> {
        if self.max_bits == 0 {
            return None;
        }
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        for len in 1..=self.max_bits as usize {
            let bit = reader.read_bits(1)? as i32;
            code = (code << 1) | bit;
            let count = i32::from(self.counts[len]);
            if code - count < first {
                let idx = usize::from(self.offsets[len]) + (code - first) as usize;
                return self.symbols.get(idx).copied();
            }
            first = (first + count) << 1;
        }
        None
    }
}

/// Pure-Rust RFC 1950 zlib + RFC 1951 DEFLATE (stored/fixed/dynamic) + Qt `qCompress`
/// decompressor with strict uncompressed upper-bound enforcement (`max_size`).
pub fn inflate_zlib_bounded(data: &[u8], max_size: usize) -> Option<Vec<u8>> {
    if max_size == 0 || data.len() < 8 {
        return None;
    }

    let (has_qt_header, expected_exact_len, zlib_slice) = if data[0] == 0 {
        if data.len() < 12 {
            return None;
        }
        let declared = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
        if declared == 0xFF {
            (true, None, &data[4..])
        } else if declared == 0 || declared > max_size {
            return None;
        } else {
            (true, Some(declared), &data[4..])
        }
    } else {
        (false, None, data)
    };

    if zlib_slice.len() < 8 {
        return None;
    }
    let cmf = zlib_slice[0];
    let flg = zlib_slice[1];
    if !is_zlib_cmf_flg(cmf, flg) {
        return None;
    }
    let window_size = 1usize << (usize::from(cmf >> 4) + 8);
    let out_limit = expected_exact_len.unwrap_or(max_size);
    let expected_adler = u32::from_be_bytes([
        zlib_slice[zlib_slice.len() - 4],
        zlib_slice[zlib_slice.len() - 3],
        zlib_slice[zlib_slice.len() - 2],
        zlib_slice[zlib_slice.len() - 1],
    ]);
    let deflate_bytes = &zlib_slice[2..zlib_slice.len() - 4];

    const CL_ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    const LENGTH_BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LENGTH_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];

    let mut reader = DeflateReader::new(deflate_bytes);
    let mut out = Vec::with_capacity(expected_exact_len.unwrap_or_else(|| out_limit.min(4096)));

    loop {
        let bfinal = reader.read_bits(1)?;
        let btype = reader.read_bits(2)?;
        match btype {
            0 => {
                reader.align_byte();
                if reader.pos.checked_add(4)? > deflate_bytes.len() {
                    return None;
                }
                let len =
                    u16::from_le_bytes([deflate_bytes[reader.pos], deflate_bytes[reader.pos + 1]]);
                let nlen = u16::from_le_bytes([
                    deflate_bytes[reader.pos + 2],
                    deflate_bytes[reader.pos + 3],
                ]);
                reader.pos += 4;
                if (len ^ nlen) != 0xFFFF {
                    return None;
                }
                let n = usize::from(len);
                if out.len().checked_add(n)? > out_limit {
                    return None;
                }
                if reader.pos.checked_add(n)? > deflate_bytes.len() {
                    return None;
                }
                out.extend_from_slice(&deflate_bytes[reader.pos..reader.pos + n]);
                reader.pos += n;
            }
            1 | 2 => {
                let (lit_table, dist_table) = if btype == 1 {
                    let mut lit_lens = [0u8; 288];
                    lit_lens[..144].fill(8);
                    lit_lens[144..256].fill(9);
                    lit_lens[256..280].fill(7);
                    lit_lens[280..288].fill(8);
                    let dist_lens = [5u8; 32];
                    (HuffTable::build(&lit_lens)?, HuffTable::build(&dist_lens)?)
                } else {
                    let hlit = (reader.read_bits(5)? as usize) + 257;
                    if hlit > 286 {
                        return None;
                    }
                    let hdist = (reader.read_bits(5)? as usize) + 1;
                    if hdist > 32 {
                        return None;
                    }
                    let hclen = (reader.read_bits(4)? as usize) + 4;
                    let mut cl_lens = [0u8; 19];
                    for &slot in CL_ORDER.iter().take(hclen) {
                        cl_lens[slot] = reader.read_bits(3)? as u8;
                    }
                    let cl_table = HuffTable::build(&cl_lens)?;
                    let total = hlit + hdist;
                    let mut all_lens = Vec::with_capacity(total);
                    while all_lens.len() < total {
                        let sym = cl_table.decode(&mut reader)?;
                        match sym {
                            0..=15 => all_lens.push(sym as u8),
                            16 => {
                                let &prev = all_lens.last()?;
                                let rep = (reader.read_bits(2)? as usize) + 3;
                                if all_lens.len() + rep > total {
                                    return None;
                                }
                                all_lens.resize(all_lens.len() + rep, prev);
                            }
                            17 => {
                                let rep = (reader.read_bits(3)? as usize) + 3;
                                if all_lens.len() + rep > total {
                                    return None;
                                }
                                all_lens.resize(all_lens.len() + rep, 0);
                            }
                            18 => {
                                let rep = (reader.read_bits(7)? as usize) + 11;
                                if all_lens.len() + rep > total {
                                    return None;
                                }
                                all_lens.resize(all_lens.len() + rep, 0);
                            }
                            _ => return None,
                        }
                    }
                    if all_lens.get(256).copied().unwrap_or(0) == 0 {
                        return None;
                    }
                    (
                        HuffTable::build(&all_lens[..hlit])?,
                        HuffTable::build(&all_lens[hlit..])?,
                    )
                };

                loop {
                    let sym = lit_table.decode(&mut reader)?;
                    if sym < 256 {
                        if out.len() >= out_limit {
                            return None;
                        }
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else if sym <= 285 {
                        let idx = usize::from(sym - 257);
                        let copy_len = usize::from(LENGTH_BASE[idx])
                            + (reader.read_bits(LENGTH_EXTRA[idx])? as usize);
                        let dist_sym = dist_table.decode(&mut reader)?;
                        if dist_sym >= 30 {
                            return None;
                        }
                        let didx = usize::from(dist_sym);
                        let distance = usize::from(DIST_BASE[didx])
                            + (reader.read_bits(DIST_EXTRA[didx])? as usize);
                        if distance == 0 || distance > out.len() || distance > window_size {
                            return None;
                        }
                        if out.len().checked_add(copy_len)? > out_limit {
                            return None;
                        }
                        for _ in 0..copy_len {
                            let b = out[out.len() - distance];
                            out.push(b);
                        }
                    } else {
                        return None;
                    }
                }
            }
            _ => return None,
        }
        if bfinal == 1 {
            break;
        }
    }

    reader.align_byte();
    if reader.pos != deflate_bytes.len() {
        return None;
    }
    if let Some(exact) = expected_exact_len {
        if out.len() != exact {
            return None;
        }
    } else if has_qt_header && out.is_empty() {
        return None;
    }
    if out.len() > max_size {
        return None;
    }
    if compute_adler32(&out) != expected_adler {
        return None;
    }
    Some(out)
}

pub(super) fn sanitize_amnezia_label(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 200 {
        return String::new();
    }
    trimmed.chars().filter(|&c| !c.is_control()).collect()
}

pub(crate) fn decode_vpn_uri_payload(uri: &str) -> Result<(String, String), &'static str> {
    let compact = compact_vpn_uri(uri);
    let Some(rest) = compact.strip_prefix("vpn://") else {
        return Err("not_vpn_uri");
    };
    let (b64_part, raw_tag) = match rest.split_once('#') {
        Some((b, t)) => (b.trim(), url_decode(t)),
        None => (rest.trim(), String::new()),
    };
    if b64_part.is_empty() {
        return Err("empty_payload");
    }
    if b64_part.len() > 262_144 {
        return Err("payload_too_large");
    }
    let Some(decoded) = decode_b64_flex(b64_part) else {
        return Err("invalid_base64");
    };
    let raw_bytes = if looks_like_zlib_or_qt(&decoded) {
        inflate_zlib_bounded(&decoded, AMNEZIA_VPN_MAX_PAYLOAD_BYTES)
            .ok_or("decompression_failed")?
    } else if (decoded.len() >= 6 && decoded[0] == 0) || decoded.contains(&0) {
        return Err("decompression_failed");
    } else {
        if decoded.len() > AMNEZIA_VPN_MAX_PAYLOAD_BYTES {
            return Err("payload_too_large");
        }
        decoded
    };
    if raw_bytes.len() > AMNEZIA_VPN_MAX_PAYLOAD_BYTES {
        return Err("payload_too_large");
    }
    if raw_bytes.contains(&0) {
        return Err("decompression_failed");
    }
    let text = String::from_utf8(raw_bytes).map_err(|_| "invalid_utf8")?;
    Ok((text, sanitize_amnezia_label(&raw_tag)))
}

pub(super) fn substitute_amnezia_placeholders(text: &str, remote_host: &str) -> String {
    let host = remote_host.trim();
    if host.is_empty() {
        return text.to_string();
    }
    let clean_host = strip_ipv6_brackets(host);
    let host_for_port = format_uri_host_only(&clean_host);
    let mut out = text.to_string();
    for placeholder in ["$REMOTE_HOST", "$SERVER_IP_ADDRESS"] {
        let with_colon = format!("{placeholder}:");
        if clean_host.contains(':') && out.contains(&with_colon) {
            out = out.replace(&with_colon, &format!("{host_for_port}:"));
        }
        out = out.replace(placeholder, &clean_host);
    }
    out
}

pub(super) fn replace_placeholders_in_json(val: &mut Value, remote_host: &str) {
    match val {
        Value::String(s) => {
            if s.contains("$REMOTE_HOST") || s.contains("$SERVER_IP_ADDRESS") {
                *s = substitute_amnezia_placeholders(s, remote_host);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                replace_placeholders_in_json(item, remote_host);
            }
        }
        Value::Object(map) => {
            for v in map.values_mut() {
                replace_placeholders_in_json(v, remote_host);
            }
        }
        _ => {}
    }
}

pub(super) fn lookup_json_scalar_str(
    maps: &[&Map<String, Value>],
    keys: &[&str],
) -> Option<String> {
    for map in maps {
        for &k in keys {
            if let Some(v) = map.get(k) {
                match v {
                    Value::String(s) => {
                        let t = s.trim();
                        if !t.is_empty() && !t.starts_with('$') {
                            return Some(t.to_string());
                        }
                    }
                    Value::Number(n) => return Some(n.to_string()),
                    Value::Bool(b) => return Some(b.to_string()),
                    _ => {}
                }
            }
        }
    }
    None
}

pub(super) fn format_amnezia_endpoint(host: &str, port: &str) -> String {
    let h = strip_ipv6_brackets(host.trim());
    let p = port.trim();
    if h.is_empty() {
        return String::new();
    }
    if p.is_empty() {
        return h;
    }
    format!("{}:{p}", format_uri_host_only(&h))
}

pub(super) fn finalize_amnezia_wg_conf(
    raw_conf: &str,
    meta_maps: &[&Map<String, Value>],
    remote_host: &str,
) -> String {
    let substituted = substitute_amnezia_placeholders(raw_conf, remote_host);
    let mut lines: Vec<String> = substituted
        .lines()
        .map(|l| l.trim_end_matches('\r').to_string())
        .collect();
    let has_interface = lines
        .iter()
        .any(|l| l.trim().eq_ignore_ascii_case("[interface]"));
    if !has_interface {
        return String::new();
    }

    let mut present_keys: HashSet<String> = HashSet::new();
    let mut iface_idx: Option<usize> = None;
    let mut has_peer = false;
    for (idx, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t.eq_ignore_ascii_case("[interface]") && iface_idx.is_none() {
            iface_idx = Some(idx);
        } else if t.eq_ignore_ascii_case("[peer]") {
            has_peer = true;
        } else if !t.is_empty()
            && !t.starts_with('#')
            && !t.starts_with(';')
            && let Some((k, _)) = t.split_once('=')
        {
            present_keys.insert(k.trim().to_ascii_lowercase());
        }
    }

    const AWG_JSON_TO_INI: &[(&[&str], &str)] = &[
        (&["Jc", "jc"], "Jc"),
        (&["Jmin", "jmin"], "Jmin"),
        (&["Jmax", "jmax"], "Jmax"),
        (&["S1", "s1"], "S1"),
        (&["S2", "s2"], "S2"),
        (&["S3", "s3"], "S3"),
        (&["S4", "s4"], "S4"),
        (&["H1", "h1"], "H1"),
        (&["H2", "h2"], "H2"),
        (&["H3", "h3"], "H3"),
        (&["H4", "h4"], "H4"),
        (&["I1", "i1"], "I1"),
        (&["I2", "i2"], "I2"),
        (&["I3", "i3"], "I3"),
        (&["I4", "i4"], "I4"),
        (&["I5", "i5"], "I5"),
        (&["J1", "j1"], "J1"),
        (&["J2", "j2"], "J2"),
        (&["J3", "j3"], "J3"),
        (&["Itime", "itime"], "Itime"),
        (
            &[
                "HeaderProtectionKey",
                "header_protection_key",
                "headerProtectionKey",
            ],
            "HeaderProtectionKey",
        ),
        (
            &["ContentPaddingAddition", "content_padding_addition"],
            "ContentPaddingAddition",
        ),
        (
            &["RandomTrailers", "random_trailers", "randomTrailers"],
            "RandomTrailers",
        ),
        (
            &["DisableCookies", "disable_cookies", "disableCookies"],
            "DisableCookies",
        ),
        (
            &["RekeyAfterTime", "rekey_after_time", "rekeyAfterTime"],
            "RekeyAfterTime",
        ),
        (
            &["RekeyTimeout", "rekey_timeout", "rekeyTimeout"],
            "RekeyTimeout",
        ),
        (
            &["RejectAfterTime", "reject_after_time", "rejectAfterTime"],
            "RejectAfterTime",
        ),
        (
            &["KeepaliveTimeout", "keepalive_timeout", "keepaliveTimeout"],
            "KeepaliveTimeout",
        ),
        (
            &[
                "MaxHandshakeAttempts",
                "max_handshake_attempts",
                "maxHandshakeAttempts",
            ],
            "MaxHandshakeAttempts",
        ),
        (&["mtu", "MTU"], "MTU"),
    ];

    let mut inject_lines = Vec::new();
    for &(json_keys, ini_name) in AWG_JSON_TO_INI {
        let ini_lower = ini_name.to_ascii_lowercase();
        if present_keys.contains(&ini_lower) {
            continue;
        }
        if let Some(val) = lookup_json_scalar_str(meta_maps, json_keys) {
            inject_lines.push(format!("{ini_name} = {val}"));
        }
    }
    if !present_keys.contains("address")
        && let Some(addr) =
            lookup_json_scalar_str(meta_maps, &["client_ip", "address", "local_address"])
    {
        let formatted = normalize_wg_local_addresses(&[addr], "10.8.0.2/32").join(", ");
        inject_lines.push(format!("Address = {formatted}"));
    }
    if !inject_lines.is_empty()
        && let Some(iidx) = iface_idx
    {
        let mut insert_at = iidx + 1;
        while insert_at < lines.len() {
            let t = lines[insert_at].trim();
            if t.starts_with('[') && t.ends_with(']') {
                break;
            }
            insert_at += 1;
        }
        for (off, line) in inject_lines.into_iter().enumerate() {
            lines.insert(insert_at + off, line);
        }
    }

    if !has_peer {
        let peer_pub = lookup_json_scalar_str(
            meta_maps,
            &[
                "server_pub_key",
                "peer_public_key",
                "public_key",
                "publicKey",
            ],
        );
        let psk = lookup_json_scalar_str(
            meta_maps,
            &["psk_key", "pre_shared_key", "preshared_key", "presharedKey"],
        );
        let allowed = lookup_json_scalar_str(meta_maps, &["allowed_ips", "allowedIps"])
            .unwrap_or_else(|| "0.0.0.0/0, ::/0".to_string());
        let port = lookup_json_scalar_str(meta_maps, &["port", "server_port"])
            .unwrap_or_else(|| "51820".to_string());
        let host = lookup_json_scalar_str(meta_maps, &["hostName", "host_name", "server", "host"])
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| remote_host.trim().to_string());
        let endpoint = format_amnezia_endpoint(&host, &port);
        let keepalive = lookup_json_scalar_str(
            meta_maps,
            &["persistent_keepalive", "persistentKeepalive", "keepalive"],
        )
        .unwrap_or_else(|| "25".to_string());
        if let Some(pk) = peer_pub
            && !endpoint.is_empty()
        {
            lines.push(String::new());
            lines.push("[Peer]".to_string());
            lines.push(format!("PublicKey = {pk}"));
            if let Some(psk_val) = psk {
                lines.push(format!("PresharedKey = {psk_val}"));
            }
            lines.push(format!("AllowedIPs = {allowed}"));
            lines.push(format!("Endpoint = {endpoint}"));
            if keepalive != "0" {
                lines.push(format!("PersistentKeepalive = {keepalive}"));
            }
        }
    }

    lines.join("\n")
}

pub(super) fn synthesize_wg_conf_from_maps(
    meta_maps: &[&Map<String, Value>],
    remote_host: &str,
) -> Option<String> {
    let priv_key =
        lookup_json_scalar_str(meta_maps, &["client_priv_key", "private_key", "privateKey"])?;
    let addr = lookup_json_scalar_str(meta_maps, &["client_ip", "address", "local_address"])
        .unwrap_or_else(|| "10.8.0.2/32".to_string());
    let addr_cidr = normalize_wg_local_addresses(&[addr], "10.8.0.2/32").join(", ");
    let mut conf = format!("[Interface]\nPrivateKey = {priv_key}\nAddress = {addr_cidr}\n");
    if let Some(dns1) = lookup_json_scalar_str(meta_maps, &["dns1", "dns"]) {
        conf.push_str(&format!("DNS = {dns1}\n"));
    }
    Some(finalize_amnezia_wg_conf(&conf, meta_maps, remote_host))
}

pub(super) fn extract_amnezia_shadowsocks_node(
    meta_maps: &[&Map<String, Value>],
    remote_host: &str,
    tag_name: &str,
    raw_uri: &str,
) -> Result<ParsedProxyNode, &'static str> {
    let server = lookup_json_scalar_str(
        meta_maps,
        &["server", "hostName", "host_name", "host", "address"],
    )
    .map(|s| substitute_amnezia_placeholders(&s, remote_host))
    .filter(|s| !s.trim().is_empty())
    .unwrap_or_else(|| strip_ipv6_brackets(remote_host));
    let port_raw = lookup_json_scalar_str(
        meta_maps,
        &["server_port", "port", "remote_port", "local_port"],
    )
    .unwrap_or_default();
    let server_port = port_raw.trim().parse::<u16>().unwrap_or(0);
    let method =
        lookup_json_scalar_str(meta_maps, &["method", "cipher", "encryption"]).unwrap_or_default();
    let password = lookup_json_scalar_str(meta_maps, &["password", "pass"]).unwrap_or_default();
    if server.is_empty() || server_port == 0 || method.is_empty() || password.is_empty() {
        return Err("incomplete_container");
    }
    let clean_server = strip_ipv6_brackets(&server);
    let mut obj = Map::new();
    obj.insert("type".into(), json!("shadowsocks"));
    obj.insert("tag".into(), json!(tag_name));
    obj.insert("server".into(), json!(clean_server));
    obj.insert("server_port".into(), json!(server_port));
    obj.insert("method".into(), json!(method));
    obj.insert("password".into(), json!(password));
    if let Some(plugin) = lookup_json_scalar_str(meta_maps, &["plugin"]) {
        obj.insert("plugin".into(), json!(plugin));
    }
    if let Some(plugin_opts) = lookup_json_scalar_str(meta_maps, &["plugin_opts", "pluginOpts"]) {
        obj.insert("plugin_opts".into(), json!(plugin_opts));
    }
    let country = detect_country_code(tag_name);
    Ok(ParsedProxyNode {
        tag: tag_name.to_string(),
        protocol: "shadowsocks".to_string(),
        server: clean_server,
        server_port,
        country,
        raw_uri: raw_uri.to_string(),
        outbound_json: Value::Object(obj),
    })
}

pub(super) fn is_amnezia_generic_tag(tag: &str) -> bool {
    let tl = tag.trim().to_ascii_lowercase();
    tl.is_empty()
        || tl == "proxy"
        || tl == "outbound"
        || tl.starts_with("xray-")
        || tl.starts_with("singbox-")
        || tl.starts_with("vless-")
        || tl.starts_with("vmess-")
        || tl.starts_with("trojan-")
}

pub(super) fn retag_parsed_node(node: &mut ParsedProxyNode, desired_tag: &str) {
    if desired_tag.trim().is_empty() {
        return;
    }
    node.tag = desired_tag.trim().to_string();
    node.country = detect_country_code(&node.tag);
    if let Some(obj) = node.outbound_json.as_object_mut() {
        obj.insert("tag".into(), json!(node.tag));
    }
}

pub(super) fn extract_amnezia_container_nodes(
    container: &Map<String, Value>,
    outer_host: &str,
    base_tag: &str,
    idx: usize,
    raw_uri: &str,
    depth: usize,
) -> Result<Vec<ParsedProxyNode>, &'static str> {
    if depth >= MAX_AMNEZIA_DEPTH {
        return Err("recursion_limit_exceeded");
    }
    let kind = container
        .get("container")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let local_host =
        lookup_json_scalar_str(&[container], &["hostName", "host_name", "server", "host"])
            .unwrap_or_else(|| outer_host.to_string());

    let sub_obj: Option<&Map<String, Value>> = [
        kind.as_str(),
        "awg",
        "amnezia-awg",
        "amnezia-awg2",
        "wireguard",
        "amnezia-wireguard",
        "xray",
        "amnezia-xray",
        "xray-reality",
        "amnezia-ssxray",
        "ssxray",
        "shadowsocks",
        "amnezia-shadowsocks",
        "ss",
        "amnezia-ss",
    ]
    .into_iter()
    .filter(|k| !k.is_empty())
    .find_map(|k| container.get(k).and_then(Value::as_object));

    let lc_val: Option<Value> = sub_obj
        .and_then(|s| s.get("last_config"))
        .or_else(|| container.get("last_config"))
        .and_then(|v| match v {
            Value::String(s) => {
                let subst = substitute_amnezia_placeholders(s, &local_host);
                let tr = subst.trim();
                if tr.starts_with('{') {
                    serde_json::from_str::<Value>(tr).ok()
                } else {
                    None
                }
            }
            Value::Object(_) => {
                let mut cloned = v.clone();
                replace_placeholders_in_json(&mut cloned, &local_host);
                Some(cloned)
            }
            _ => None,
        });
    let lc_map = lc_val.as_ref().and_then(Value::as_object);

    let is_wg_kind = matches!(
        kind.as_str(),
        "amnezia-awg" | "amnezia-awg2" | "amnezia-wireguard" | "wireguard" | "awg" | "awg2" | "wg"
    ) || (kind.is_empty()
        && (container.contains_key("awg")
            || container.contains_key("amnezia-awg")
            || container.contains_key("wireguard")
            || container.contains_key("amnezia-wireguard")
            || container.contains_key("wg_config")
            || container.contains_key("awg_config")));

    let is_xray_kind = matches!(
        kind.as_str(),
        "amnezia-xray" | "xray" | "xray-reality" | "amnezia-ssxray" | "ssxray"
    ) || (kind.is_empty()
        && (container.contains_key("xray")
            || container.contains_key("amnezia-xray")
            || container.contains_key("xray-reality")
            || container.contains_key("amnezia-ssxray")
            || container.contains_key("ssxray")));

    let is_ss_kind = matches!(
        kind.as_str(),
        "amnezia-shadowsocks" | "shadowsocks" | "amnezia-ss" | "ss"
    ) || (kind.is_empty()
        && (container.contains_key("shadowsocks")
            || container.contains_key("amnezia-shadowsocks")
            || container.contains_key("ss")));

    if is_wg_kind {
        let mut meta_maps: Vec<&Map<String, Value>> = Vec::new();
        if let Some(m) = lc_map {
            meta_maps.push(m);
        }
        if let Some(m) = sub_obj {
            meta_maps.push(m);
        }
        meta_maps.push(container);

        let raw_conf = meta_maps.iter().find_map(|m| {
            ["config", "wg_config", "awg_config", "last_config"]
                .iter()
                .find_map(|k| m.get(*k).and_then(Value::as_str))
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.starts_with('{'))
        });

        let conf_text = if let Some(raw_str) = raw_conf {
            if raw_str.starts_with("vpn://") {
                return extract_amnezia_vpn_nodes_inner(raw_str, idx, base_tag, depth + 1);
            }
            finalize_amnezia_wg_conf(raw_str, &meta_maps, &local_host)
        } else if let Some(synthesized) = synthesize_wg_conf_from_maps(&meta_maps, &local_host) {
            synthesized
        } else {
            return Err("incomplete_container");
        };

        let peers = parse_amnezia_conf_outbounds_with_prefix(base_tag, &conf_text);
        if peers.is_empty() {
            return Err("incomplete_container");
        }
        return Ok(peers
            .into_iter()
            .map(|(tag, val)| {
                let server = val
                    .get("server")
                    .and_then(Value::as_str)
                    .unwrap_or("127.0.0.1")
                    .to_string();
                let server_port = val
                    .get("server_port")
                    .and_then(Value::as_u64)
                    .unwrap_or(51820) as u16;
                let country = detect_country_code(&tag);
                ParsedProxyNode {
                    tag,
                    protocol: "wireguard".to_string(),
                    server,
                    server_port,
                    country,
                    raw_uri: raw_uri.to_string(),
                    outbound_json: val,
                }
            })
            .collect());
    }

    if is_xray_kind {
        let Some(xc) = lc_val.as_ref().or_else(|| {
            sub_obj
                .and_then(|s| s.get("config"))
                .or_else(|| container.get("config"))
        }) else {
            return Err("incomplete_container");
        };
        let mut xc_owned = xc.clone();
        replace_placeholders_in_json(&mut xc_owned, &local_host);
        let (xray_cfg, raw_outbounds): (Value, Vec<Value>) =
            if let Some(arr) = xc_owned.get("outbounds").and_then(Value::as_array) {
                let items = arr.clone();
                (xc_owned, items)
            } else if xc_owned.get("protocol").and_then(Value::as_str).is_some()
                || xc_owned.get("type").and_then(Value::as_str).is_some()
            {
                let items = vec![xc_owned];
                (json!({ "outbounds": &items }), items)
            } else {
                return Err("incomplete_container");
            };
        let mut nodes = normalize_xray_json_configs(&[xray_cfg]);
        if nodes.is_empty() {
            nodes = normalize_singbox_json_outbounds(&raw_outbounds);
        }
        if nodes.is_empty() {
            return Err("incomplete_container");
        }
        let multi = nodes.len() > 1;
        for (nidx, n) in nodes.iter_mut().enumerate() {
            n.raw_uri = raw_uri.to_string();
            if is_amnezia_generic_tag(&n.tag) && !base_tag.trim().is_empty() {
                let desired = if multi {
                    format!("{base_tag} ({})", nidx + 1)
                } else {
                    base_tag.to_string()
                };
                retag_parsed_node(n, &desired);
            }
        }
        return Ok(nodes);
    }

    if is_ss_kind {
        let mut meta_maps: Vec<&Map<String, Value>> = Vec::new();
        if let Some(m) = lc_map {
            meta_maps.push(m);
        }
        if let Some(m) = sub_obj {
            meta_maps.push(m);
        }
        meta_maps.push(container);
        let node = extract_amnezia_shadowsocks_node(&meta_maps, &local_host, base_tag, raw_uri)?;
        return Ok(vec![node]);
    }

    Err("unsupported_container")
}

pub(crate) fn extract_amnezia_vpn_nodes_inner(
    raw_input: &str,
    idx: usize,
    default_tag_prefix: &str,
    depth: usize,
) -> Result<Vec<ParsedProxyNode>, &'static str> {
    if depth >= MAX_AMNEZIA_DEPTH {
        return Err("recursion_limit_exceeded");
    }
    let trimmed = raw_input.trim();
    let (payload, frag_tag, orig_uri) = if trimmed.starts_with("vpn://") {
        let compact = compact_vpn_uri(trimmed);
        let (text, frag) = decode_vpn_uri_payload(&compact)?;
        (text, frag, compact)
    } else {
        (trimmed.to_string(), String::new(), trimmed.to_string())
    };

    let ptrim = payload.trim();
    if ptrim.starts_with("vpn://") {
        let inner = extract_amnezia_vpn_nodes_inner(ptrim, idx, default_tag_prefix, depth + 1)?;
        if !frag_tag.is_empty() && inner.len() == 1 {
            let mut single = inner;
            retag_parsed_node(&mut single[0], &frag_tag);
            return Ok(single);
        }
        return Ok(inner);
    }

    if ptrim.starts_with('{') {
        let Ok(root) = serde_json::from_str::<Value>(ptrim) else {
            return Err("invalid_json");
        };
        let Some(root_obj) = root.as_object() else {
            return Err("invalid_json");
        };

        // Named .conf import wrapper: `{ "name": "...", "config": "..." }`
        if let (Some(named), Some(inner_cfg)) = (
            root_obj.get("name").and_then(Value::as_str),
            root_obj.get("config").and_then(Value::as_str),
        ) {
            let clean_name = sanitize_amnezia_label(named);
            let effective_prefix = if !frag_tag.is_empty() {
                frag_tag
            } else if !clean_name.is_empty() {
                clean_name
            } else if !default_tag_prefix.trim().is_empty() {
                default_tag_prefix.trim().to_string()
            } else {
                format!("vpn-{idx}")
            };
            let cfg_trim = inner_cfg.trim();
            if cfg_trim.starts_with("vpn://") {
                return extract_amnezia_vpn_nodes_inner(
                    cfg_trim,
                    idx,
                    &effective_prefix,
                    depth + 1,
                );
            }
            let peers = parse_amnezia_conf_outbounds_with_prefix(&effective_prefix, inner_cfg);
            if peers.is_empty() {
                return Err("incomplete_container");
            }
            return Ok(peers
                .into_iter()
                .map(|(tag, val)| {
                    let server = val
                        .get("server")
                        .and_then(Value::as_str)
                        .unwrap_or("127.0.0.1")
                        .to_string();
                    let server_port = val
                        .get("server_port")
                        .and_then(Value::as_u64)
                        .unwrap_or(51820) as u16;
                    let country = detect_country_code(&tag);
                    ParsedProxyNode {
                        tag,
                        protocol: "wireguard".to_string(),
                        server,
                        server_port,
                        country,
                        raw_uri: orig_uri.clone(),
                        outbound_json: val,
                    }
                })
                .collect());
        }

        if root_obj.contains_key("cloud_api_key") || root_obj.contains_key("api_key") {
            return Err("cloud_api_key");
        }
        if root_obj
            .get("auth_data")
            .and_then(|v| v.get("api_key").or_else(|| v.get("apiKey")))
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
            || (root_obj.contains_key("api_endpoint")
                && !root_obj.contains_key("containers")
                && !root_obj.contains_key("container")
                && !root_obj.contains_key("outbounds"))
        {
            return Err("cloud_api_key");
        }
        if let Some(proto) = root_obj.get("protocol").and_then(Value::as_str)
            && proto.to_ascii_lowercase().contains("cloud")
        {
            return Err("cloud_api_key");
        }

        let outer_host =
            lookup_json_scalar_str(&[root_obj], &["hostName", "host_name", "server", "host"])
                .unwrap_or_default();
        let outer_name = lookup_json_scalar_str(&[root_obj], &["description", "name"])
            .map(|s| sanitize_amnezia_label(&s))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| sanitize_amnezia_label(&outer_host));

        let base_tag = if !frag_tag.is_empty() {
            frag_tag
        } else if !outer_name.is_empty() {
            outer_name
        } else if !default_tag_prefix.trim().is_empty() {
            default_tag_prefix.trim().to_string()
        } else {
            format!("vpn-{idx}")
        };

        if let Some(containers) = root_obj.get("containers").and_then(Value::as_array) {
            if containers.is_empty() || containers.len() > 32 {
                return Err("incomplete_container");
            }
            let def_kind = root_obj
                .get("defaultContainer")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_ascii_lowercase())
                .unwrap_or_default();
            let mut ordered: Vec<&Map<String, Value>> = Vec::with_capacity(containers.len());
            for c in containers {
                if let Some(m) = c.as_object()
                    && m.get("container")
                        .and_then(Value::as_str)
                        .is_some_and(|k| k.trim().eq_ignore_ascii_case(&def_kind))
                {
                    ordered.push(m);
                }
            }
            for c in containers {
                if let Some(m) = c.as_object()
                    && !m
                        .get("container")
                        .and_then(Value::as_str)
                        .is_some_and(|k| k.trim().eq_ignore_ascii_case(&def_kind))
                {
                    ordered.push(m);
                }
            }

            let mut all_nodes = Vec::new();
            let mut last_err: Option<&'static str> = None;
            for c_map in ordered {
                let c_kind = c_map
                    .get("container")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                let c_tag = if containers.len() > 1 && !c_kind.is_empty() {
                    let short = c_kind.strip_prefix("amnezia-").unwrap_or(c_kind);
                    format!("{base_tag} [{short}]")
                } else {
                    base_tag.clone()
                };
                match extract_amnezia_container_nodes(
                    c_map,
                    &outer_host,
                    if all_nodes.is_empty() {
                        &base_tag
                    } else {
                        &c_tag
                    },
                    idx,
                    &orig_uri,
                    depth + 1,
                ) {
                    Ok(nodes) => all_nodes.extend(nodes),
                    Err(e) => {
                        if last_err.is_none() || e == "incomplete_container" {
                            last_err = Some(e);
                        }
                    }
                }
            }
            if !all_nodes.is_empty() {
                return Ok(all_nodes);
            }
            return Err(last_err.unwrap_or("unsupported_container"));
        }

        if root_obj.contains_key("container")
            || root_obj.contains_key("awg")
            || root_obj.contains_key("wireguard")
            || root_obj.contains_key("xray")
            || root_obj.contains_key("shadowsocks")
        {
            return extract_amnezia_container_nodes(
                root_obj,
                &outer_host,
                &base_tag,
                idx,
                &orig_uri,
                depth + 1,
            );
        }

        if root_obj
            .get("outbounds")
            .and_then(Value::as_array)
            .is_some()
        {
            let mut root_val = Value::Object(root_obj.clone());
            replace_placeholders_in_json(&mut root_val, &outer_host);
            let mut nodes = normalize_xray_json_configs(std::slice::from_ref(&root_val));
            if nodes.is_empty()
                && let Some(arr) = root_val.get("outbounds").and_then(Value::as_array)
            {
                nodes = normalize_singbox_json_outbounds(arr);
            }
            if !nodes.is_empty() {
                return Ok(nodes);
            }
        }
        if let Some(raw_wg_str) = root_obj
            .get("config")
            .or_else(|| root_obj.get("wg_config"))
            .or_else(|| root_obj.get("awg_config"))
            .and_then(Value::as_str)
        {
            if raw_wg_str.trim().starts_with("vpn://") {
                return extract_amnezia_vpn_nodes_inner(raw_wg_str, idx, &base_tag, depth + 1);
            }
            let conf = finalize_amnezia_wg_conf(raw_wg_str, &[root_obj], &outer_host);
            let peers = parse_amnezia_conf_outbounds_with_prefix(&base_tag, &conf);
            if !peers.is_empty() {
                return Ok(peers
                    .into_iter()
                    .map(|(tag, val)| {
                        let server = val
                            .get("server")
                            .and_then(Value::as_str)
                            .unwrap_or("127.0.0.1")
                            .to_string();
                        let server_port = val
                            .get("server_port")
                            .and_then(Value::as_u64)
                            .unwrap_or(51820) as u16;
                        let country = detect_country_code(&tag);
                        ParsedProxyNode {
                            tag,
                            protocol: "wireguard".to_string(),
                            server,
                            server_port,
                            country,
                            raw_uri: orig_uri.clone(),
                            outbound_json: val,
                        }
                    })
                    .collect());
            }
        }
        return Err("unsupported_container");
    }

    let tag_prefix = if !frag_tag.is_empty() {
        frag_tag
    } else if !default_tag_prefix.trim().is_empty() {
        default_tag_prefix.trim().to_string()
    } else {
        format!("vpn-{idx}")
    };
    let peers = parse_amnezia_conf_outbounds_with_prefix(&tag_prefix, ptrim);
    if peers.is_empty() {
        return Err("missing_endpoint_or_keys");
    }
    Ok(peers
        .into_iter()
        .map(|(tag, outbound_json)| {
            let server = outbound_json
                .get("server")
                .and_then(Value::as_str)
                .unwrap_or("127.0.0.1")
                .to_string();
            let server_port = outbound_json
                .get("server_port")
                .and_then(Value::as_u64)
                .unwrap_or(51820) as u16;
            let country = detect_country_code(&tag);
            ParsedProxyNode {
                tag,
                protocol: "wireguard".to_string(),
                server,
                server_port,
                country,
                raw_uri: orig_uri.clone(),
                outbound_json,
            }
        })
        .collect())
}

/// Diagnose an Amnezia `vpn://` share link without throwing or mutating state,
/// distinguishing compression, encoding, cloud-API, unsupported container, and
/// incomplete configuration errors.
pub fn diagnose_amnezia_vpn_uri(uri: &str) -> Result<(), &'static str> {
    if !uri.trim().starts_with("vpn://") {
        return Err("not_vpn_uri");
    }
    extract_amnezia_vpn_nodes_inner(uri, 0, "", 0).map(|_| ())
}

pub(super) fn parse_phobos_uri(full_uri: &str, _rest: &str, idx: usize) -> Option<ParsedProxyNode> {
    let trimmed = full_uri.trim();
    if trimmed.len() <= "phobos://".len()
        || !trimmed[.."phobos://".len()].eq_ignore_ascii_case("phobos://")
    {
        return None;
    }
    let body = &trimmed["phobos://".len()..];
    let (payload_raw, frag_raw) = match body.split_once('#') {
        Some((b, f)) => (b, Some(f)),
        None => (body, None),
    };
    let payload_trimmed = payload_raw.trim();
    let payload = payload_trimmed
        .strip_prefix("v1.")
        .unwrap_or(payload_trimmed);
    let decoded = decode_b64_flex(payload)?;
    let conf_text = String::from_utf8(decoded).ok()?;
    let fallback_tag = format!("phobos-{idx}");
    let (_, mut outbound_json) =
        parse_amnezia_conf_outbounds_with_prefix(&fallback_tag, &conf_text)
            .into_iter()
            .next()?;
    let server = outbound_json
        .get("server")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let server_port = outbound_json
        .get("server_port")
        .and_then(Value::as_u64)
        .unwrap_or(51820) as u16;
    let tag_from_frag = frag_raw
        .map(|f| url_decode_percent(f).trim().to_string())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("none"));
    let tag = tag_from_frag.unwrap_or_else(|| format!("phobos-{server}:{server_port}-{idx}"));
    if let Some(obj) = outbound_json.as_object_mut() {
        obj.insert("tag".into(), json!(tag));
    }
    let country = detect_country_code(&tag);
    Some(ParsedProxyNode {
        tag,
        protocol: "wireguard".to_string(),
        server,
        server_port,
        country,
        raw_uri: trimmed.to_string(),
        outbound_json,
    })
}

pub(super) fn parse_vpn_uri(full_uri: &str, _rest: &str, idx: usize) -> Option<ParsedProxyNode> {
    extract_amnezia_vpn_nodes_inner(full_uri, idx, "", 0)
        .ok()
        .and_then(|mut nodes| {
            if nodes.is_empty() {
                None
            } else {
                Some(nodes.swap_remove(0))
            }
        })
}

pub(super) fn split_mieru_host_optional_port(hp: &str) -> Option<(String, Option<u16>)> {
    let trimmed = hp.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        let (ipv6, after) = rest.split_once(']')?;
        let host = ipv6.trim();
        if host.is_empty() || host.chars().any(char::is_whitespace) {
            return None;
        }
        if after.is_empty() {
            return Some((host.to_string(), None));
        }
        let port_str = after.strip_prefix(':')?;
        if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let port = port_str.parse::<u16>().ok().filter(|&p| p >= 1)?;
        return Some((host.to_string(), Some(port)));
    }

    if let Some((h, p_str)) = trimmed.rsplit_once(':') {
        if h.contains(':') {
            return None;
        }
        let host = h.trim();
        if host.is_empty() || host.chars().any(char::is_whitespace) {
            return None;
        }
        if p_str.is_empty() || !p_str.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let port = p_str.parse::<u16>().ok().filter(|&p| p >= 1)?;
        return Some((host.to_string(), Some(port)));
    }

    if trimmed.chars().any(char::is_whitespace) {
        return None;
    }
    Some((trimmed.to_string(), None))
}

pub(super) fn first_port_from_specs(specs: &[String]) -> Option<u16> {
    specs.iter().find_map(|spec| {
        let first = spec.split(['-', ':']).next()?.trim();
        first.parse::<u16>().ok().filter(|&p| p >= 1)
    })
}

pub(super) fn append_mieru_port_specs(
    raw: &str,
    query_specs: &mut Vec<String>,
    seen_specs: &mut HashSet<String>,
    has_explicit_range: &mut bool,
    force_range: bool,
) -> bool {
    if force_range {
        *has_explicit_range = true;
    }
    for raw_tok in raw.split(|c: char| c == ',' || c.is_whitespace()) {
        let norm = raw_tok.trim().replace(':', "-");
        if norm.is_empty() {
            continue;
        }
        let spec = if let Some((lo_s, hi_s)) = norm.split_once('-') {
            if lo_s.is_empty()
                || hi_s.is_empty()
                || !lo_s.bytes().all(|b| b.is_ascii_digit())
                || !hi_s.bytes().all(|b| b.is_ascii_digit())
            {
                return false;
            }
            let Ok(lo) = lo_s.parse::<u32>() else {
                return false;
            };
            let Ok(hi) = hi_s.parse::<u32>() else {
                return false;
            };
            if !(1..=65535).contains(&lo) || !(1..=65535).contains(&hi) || lo > hi {
                return false;
            }
            if lo == hi {
                lo.to_string()
            } else {
                *has_explicit_range = true;
                format!("{lo}-{hi}")
            }
        } else {
            if !norm.bytes().all(|b| b.is_ascii_digit()) {
                return false;
            }
            let Ok(p) = norm.parse::<u16>() else {
                return false;
            };
            if p == 0 {
                return false;
            }
            p.to_string()
        };
        if seen_specs.insert(spec.clone()) {
            query_specs.push(spec);
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_mieru_parsed_node(
    full_uri: &str,
    scheme_lower: &str,
    host: String,
    auth_port: Option<u16>,
    query_specs: Vec<String>,
    has_explicit_range: bool,
    username: String,
    password: String,
    transport_raw: Option<&str>,
    multiplexing: Option<&str>,
    traffic_pattern: Option<&str>,
    handshake_mode: Option<&str>,
    tag_override: &str,
    profile: Option<&str>,
) -> Option<ParsedProxyNode> {
    if host.is_empty() || username.is_empty() || password.is_empty() {
        return None;
    }

    let single_port: Option<u16>;
    let mut port_ranges: Vec<String> = Vec::new();
    if !query_specs.is_empty() {
        let single_query_port = if query_specs.len() == 1
            && !has_explicit_range
            && query_specs[0].bytes().all(|b| b.is_ascii_digit())
        {
            query_specs[0].parse::<u16>().ok().filter(|&p| p >= 1)
        } else {
            None
        };
        if let Some(sqp) = single_query_port {
            if auth_port.is_none() || auth_port == Some(sqp) || scheme_lower == "mierus" {
                single_port = Some(sqp);
            } else {
                single_port = auth_port;
                port_ranges = query_specs;
            }
        } else {
            port_ranges = query_specs;
            single_port = auth_port;
        }
    } else {
        single_port = Some(auth_port?);
    }

    let transport = if transport_raw
        .map(|s| s.trim().eq_ignore_ascii_case("UDP"))
        .unwrap_or(false)
    {
        "UDP"
    } else {
        "TCP"
    };

    let display_port = port_ranges
        .first()
        .cloned()
        .or_else(|| single_port.map(|p| p.to_string()))
        .unwrap_or_default();
    let tag_trim = tag_override.trim();
    let tag = if !tag_trim.is_empty() {
        tag_trim.to_string()
    } else if let Some(prof) = profile.map(str::trim).filter(|s| !s.is_empty()) {
        prof.to_string()
    } else {
        format!("{host}:{display_port}")
    };
    let country = detect_country_code(&tag);

    let mut obj = Map::new();
    obj.insert("type".into(), json!("mieru"));
    obj.insert("tag".into(), json!(tag));
    obj.insert("server".into(), json!(host));
    obj.insert("transport".into(), json!(transport));
    obj.insert("username".into(), json!(username));
    obj.insert("password".into(), json!(password));
    if !port_ranges.is_empty() {
        obj.insert("server_ports".into(), json!(port_ranges));
    }
    if let Some(sp) = single_port {
        obj.insert("server_port".into(), json!(sp));
    }
    if let Some(mux) = multiplexing.map(str::trim).filter(|s| !s.is_empty()) {
        obj.insert("multiplexing".into(), json!(mux));
    }
    if let Some(tp) = traffic_pattern.map(str::trim).filter(|s| !s.is_empty()) {
        obj.insert("traffic_pattern".into(), json!(tp));
    }
    if let Some(hm) = handshake_mode.map(str::trim).filter(|s| !s.is_empty()) {
        obj.insert("handshake_mode".into(), json!(hm));
    }

    let summary_port = single_port
        .or_else(|| first_port_from_specs(&port_ranges))
        .unwrap_or(0);
    let out_val = Value::Object(obj);
    let raw_uri = if full_uri.is_empty() {
        serialize_mieru_outbound(&out_val).unwrap_or_else(|| "clash:mieru".to_string())
    } else {
        full_uri.to_string()
    };

    Some(ParsedProxyNode {
        tag,
        protocol: "mieru".to_string(),
        server: host,
        server_port: summary_port,
        country,
        raw_uri,
        outbound_json: out_val,
    })
}

pub(super) fn parse_mieru_uri(
    full_uri: &str,
    scheme_lower: &str,
    rest: &str,
) -> Option<ParsedProxyNode> {
    let (before_hash, raw_fragment) = match rest.split_once('#') {
        Some((b, f)) => (b, url_decode_percent(f).trim().to_string()),
        None => (rest, String::new()),
    };
    let (authority_and_path, query_str) = match before_hash.split_once('?') {
        Some((a, q)) => (a, q),
        None => (before_hash, ""),
    };
    let authority = authority_and_path
        .split('/')
        .next()
        .unwrap_or(authority_and_path);

    let (raw_userinfo, host_port_part) = match authority.rsplit_once('@') {
        Some((u, hp)) => (u, hp),
        None => ("", authority),
    };
    let (host, auth_port) = split_mieru_host_optional_port(host_port_part)?;

    let (username, mut password) = if raw_userinfo.is_empty() {
        (String::new(), String::new())
    } else if let Some((raw_u, raw_p)) = raw_userinfo.split_once(':') {
        (url_decode_percent(raw_u), url_decode_percent(raw_p))
    } else {
        (url_decode_percent(raw_userinfo), String::new())
    };

    let mut params: HashMap<String, String> = HashMap::new();
    let mut query_specs: Vec<String> = Vec::new();
    let mut seen_specs: HashSet<String> = HashSet::new();
    let mut has_explicit_range = false;

    for pair in query_str.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (raw_k, raw_v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = url_decode(raw_k).trim().to_ascii_lowercase();
        if key.is_empty() {
            continue;
        }
        let val = if matches!(
            key.as_str(),
            "traffic-pattern" | "traffic_pattern" | "password" | "pass"
        ) {
            url_decode_percent(raw_v)
        } else {
            url_decode(raw_v)
        }
        .trim()
        .to_string();
        if !val.is_empty()
            && matches!(
                key.as_str(),
                "port" | "ports" | "port-range" | "server_ports"
            )
            && !append_mieru_port_specs(
                &val,
                &mut query_specs,
                &mut seen_specs,
                &mut has_explicit_range,
                key != "port",
            )
        {
            return None;
        }
        params.insert(key, val);
    }

    if password.is_empty() {
        password = params
            .get("password")
            .or_else(|| params.get("pass"))
            .cloned()
            .unwrap_or_default();
    }

    build_mieru_parsed_node(
        full_uri,
        scheme_lower,
        host,
        auth_port,
        query_specs,
        has_explicit_range,
        username,
        password,
        params
            .get("protocol")
            .or_else(|| params.get("transport"))
            .or_else(|| params.get("network"))
            .map(String::as_str),
        params
            .get("multiplexing")
            .or_else(|| params.get("mux"))
            .map(String::as_str),
        params
            .get("traffic-pattern")
            .or_else(|| params.get("traffic_pattern"))
            .map(String::as_str),
        params
            .get("handshake-mode")
            .or_else(|| params.get("handshake_mode"))
            .map(String::as_str),
        &raw_fragment,
        params.get("profile").map(String::as_str),
    )
}
