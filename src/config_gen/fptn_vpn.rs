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

/// Normalizes UI aliases for FPTN transport obfuscation to values accepted by `tachyon-core`.
pub fn normalize_fptn_bypass_method(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "sni_reality" => "reality".to_string(),
        "obfs" => "obfuscation".to_string(),
        _ => trimmed.to_string(),
    }
}

/// Expands an `fptn://`, `fptn:`, `fptnb:`, or raw JSON FPTN token into per-server
/// `tachyon-core` FPTN outbounds, sorting `preferred_server` to the front when specified.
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
    let norm_bypass = normalize_fptn_bypass_method(bypass_method);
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
        let mut obj = json_obj_typed("fptn", &member_tag);
        obj.set_val("server", json!(host));
        obj.set_val("server_port", json!(port));
        obj.set_val("username", json!(username));
        obj.set_val("password", json!(password));
        if let Some(fp) = srv
            .get("md5_fingerprint")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            obj.set_val("md5_fingerprint", json!(fp));
        }
        if !sni_override.trim().is_empty() {
            obj.set_val("sni", json!(sni_override.trim()));
        }
        if !norm_bypass.is_empty() {
            obj.set_val("bypass_method", json!(norm_bypass));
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
        for node in &src.cached_nodes {
            push_ip(&mut ips, &node.server);
        }
        if !src.fptn_access_token.is_empty() {
            inspect_token(&mut ips, &src.fptn_access_token);
        }
        for link in &src.proxy_links {
            inspect_token(&mut ips, link);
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

pub(super) fn parse_fptn_prefix(trimmed: &str) -> Option<(bool, &str)> {
    let lower = trimmed.to_ascii_lowercase();
    for (prefix, is_brotli) in [
        ("fptnb://", true),
        ("fptnb//", true),
        ("fptnb:", true),
        ("fptn://", false),
        ("fptn//", false),
        ("fptn:", false),
    ] {
        if lower.starts_with(prefix) {
            let rest = trimmed[prefix.len()..].trim_start_matches('/');
            return Some((is_brotli, rest));
        }
    }
    None
}

pub(super) fn is_valid_fptn_payload_object(val: &Value) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    let has_creds = obj
        .get("username")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
        && obj
            .get("password")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty());
    let has_srv_arr = [
        "servers",
        "censorship_zone_servers",
        "censored_zone_servers",
    ]
    .into_iter()
    .any(|k| obj.get(k).is_some_and(Value::is_array));
    has_creds && (has_srv_arr || count_fptn_token_servers(val) > 0)
}

pub(super) fn first_port_from_specs(specs: &[String]) -> Option<u16> {
    specs.iter().find_map(|spec| {
        let first = spec.split(['-', ':']).next()?.trim();
        first.parse::<u16>().ok().filter(|&p| p >= 1)
    })
}

fn diagnose_amnezia_container_obj(container: &Map<String, Value>) -> Result<(), &'static str> {
    let kind = container
        .get("container")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let is_wg = matches!(
        kind.as_str(),
        "amnezia-awg" | "amnezia-awg2" | "amnezia-wireguard" | "wireguard" | "awg" | "awg2" | "wg"
    ) || (kind.is_empty()
        && (container.contains_key("awg")
            || container.contains_key("amnezia-awg")
            || container.contains_key("wireguard")
            || container.contains_key("amnezia-wireguard")
            || container.contains_key("wg_config")
            || container.contains_key("awg_config")));
    let is_xray = matches!(
        kind.as_str(),
        "amnezia-xray" | "xray" | "xray-reality" | "amnezia-ssxray" | "ssxray"
    ) || (kind.is_empty()
        && (container.contains_key("xray") || container.contains_key("amnezia-xray")));
    let is_ss = matches!(
        kind.as_str(),
        "amnezia-shadowsocks" | "shadowsocks" | "amnezia-ss" | "ss"
    ) || (kind.is_empty()
        && (container.contains_key("shadowsocks")
            || container.contains_key("amnezia-shadowsocks")));

    if !is_wg && !is_xray && !is_ss {
        return Err("unsupported_container");
    }

    let sub_obj = [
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

    let has_last_cfg = sub_obj
        .and_then(|s| s.get("last_config"))
        .or_else(|| container.get("last_config"))
        .is_some_and(|v| match v {
            Value::String(s) => !s.trim().is_empty(),
            Value::Object(m) => !m.is_empty(),
            _ => false,
        });
    let has_raw_wg = container
        .get("wg_config")
        .or_else(|| container.get("awg_config"))
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());
    let has_sub_fields = sub_obj.is_some_and(|m| !m.is_empty());
    if has_last_cfg || has_raw_wg || has_sub_fields {
        Ok(())
    } else {
        Err("incomplete_container")
    }
}

fn diagnose_amnezia_payload(raw_input: &str, depth: usize) -> Result<(), &'static str> {
    if depth >= MAX_AMNEZIA_DEPTH {
        return Err("recursion_limit_exceeded");
    }
    let trimmed = raw_input.trim();
    let payload = if trimmed.starts_with("vpn://") {
        let compact = compact_vpn_uri(trimmed);
        let (text, _) = decode_vpn_uri_payload(&compact)?;
        text
    } else {
        trimmed.to_string()
    };
    let ptrim = payload.trim();
    if ptrim.starts_with("vpn://") {
        return diagnose_amnezia_payload(ptrim, depth + 1);
    }
    if ptrim.starts_with('{') {
        let root: Value = serde_json::from_str(ptrim).map_err(|_| "invalid_json")?;
        let root_obj = root.as_object().ok_or("invalid_json")?;

        if let (Some(_), Some(inner_cfg)) = (
            root_obj.get("name").and_then(Value::as_str),
            root_obj.get("config").and_then(Value::as_str),
        ) {
            let cfg_trim = inner_cfg.trim();
            if cfg_trim.starts_with("vpn://") {
                return diagnose_amnezia_payload(cfg_trim, depth + 1);
            }
            let lc = cfg_trim.to_ascii_lowercase();
            return if lc.contains("[interface]") && lc.contains("[peer]") {
                Ok(())
            } else {
                Err("incomplete_container")
            };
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
        if root_obj
            .get("protocol")
            .and_then(Value::as_str)
            .is_some_and(|p| p.to_ascii_lowercase().contains("cloud"))
        {
            return Err("cloud_api_key");
        }

        if let Some(containers) = root_obj.get("containers").and_then(Value::as_array) {
            if containers.is_empty() || containers.len() > 32 {
                return Err("incomplete_container");
            }
            let mut last_err = None;
            for c in containers {
                if let Some(m) = c.as_object() {
                    match diagnose_amnezia_container_obj(m) {
                        Ok(()) => return Ok(()),
                        Err(e) => {
                            if last_err.is_none() || e == "incomplete_container" {
                                last_err = Some(e);
                            }
                        }
                    }
                }
            }
            return Err(last_err.unwrap_or("unsupported_container"));
        }

        if root_obj.contains_key("container")
            || root_obj.contains_key("awg")
            || root_obj.contains_key("wireguard")
            || root_obj.contains_key("xray")
            || root_obj.contains_key("shadowsocks")
        {
            return diagnose_amnezia_container_obj(root_obj);
        }

        if root_obj
            .get("outbounds")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
        {
            return Ok(());
        }
        if let Some(raw_wg_str) = root_obj
            .get("config")
            .or_else(|| root_obj.get("wg_config"))
            .or_else(|| root_obj.get("awg_config"))
            .and_then(Value::as_str)
        {
            if raw_wg_str.trim().starts_with("vpn://") {
                return diagnose_amnezia_payload(raw_wg_str, depth + 1);
            }
            let lc = raw_wg_str.to_ascii_lowercase();
            if lc.contains("[interface]") && lc.contains("[peer]") {
                return Ok(());
            }
        }
        return Err("unsupported_container");
    }

    let lc = ptrim.to_ascii_lowercase();
    if lc.contains("[interface]") && lc.contains("[peer]") {
        Ok(())
    } else {
        Err("missing_endpoint_or_keys")
    }
}

/// Diagnose an Amnezia `vpn://` share link without throwing or mutating state,
/// distinguishing compression, encoding, cloud-API, unsupported container, and
/// incomplete configuration errors.
pub fn diagnose_amnezia_vpn_uri(uri: &str) -> Result<(), &'static str> {
    if !uri.trim().starts_with("vpn://") {
        return Err("not_vpn_uri");
    }
    diagnose_amnezia_payload(uri, 0)
}
