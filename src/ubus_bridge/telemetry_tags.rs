use super::*;

pub(crate) fn build_telemetry_tag_display_map(
    d: &crate::store::RouterStoreData,
) -> std::collections::HashMap<String, String> {
    const SOURCE_PREFIXES: &[&str] = &[
        "awgconf-",
        "awg-",
        "warp-",
        "ovpn-",
        "sub-",
        "link-",
        "fptn-",
        "iface-",
        "desync-",
        "wg-",
        "vless-",
        "vmess-",
        "trojan-",
        "ss-",
        "hy2-",
        "tuic-",
        "mieru-",
        "naive-",
        "anytls-",
        "snell-",
        "trusttunnel-",
        "tewfai-",
        "masque-",
        "openconnect-",
        "shadowtls-",
        "tailscale-",
        "custom-",
    ];

    let mut map = std::collections::HashMap::new();
    let mut unique_source_section: std::collections::HashMap<String, Option<String>> =
        std::collections::HashMap::new();
    for sec in d.sections.iter().filter(|s| s.enabled) {
        let sec_label = if !sec.label.trim().is_empty() {
            sec.label.trim().to_string()
        } else {
            sec.id.trim().to_string()
        };
        if sec_label.is_empty() {
            continue;
        }
        for sref in &sec.outbound_source_refs {
            let sid = sref.trim();
            if sid.is_empty() {
                continue;
            }
            match unique_source_section.get_mut(sid) {
                None => {
                    unique_source_section.insert(sid.to_string(), Some(sec_label.clone()));
                }
                Some(slot) => {
                    if slot.as_deref() != Some(sec_label.as_str()) {
                        *slot = None;
                    }
                }
            }
        }
    }

    for sec in &d.sections {
        let sec_id = sec.id.trim();
        if sec_id.is_empty() {
            continue;
        }
        let sec_label = if !sec.label.trim().is_empty() {
            sec.label.trim().to_string()
        } else {
            sec_id.to_string()
        };
        map.insert(format!("sel-{sec_id}"), sec_label.clone());
        map.insert(format!("{sec_id}-out"), sec_label.clone());
        map.insert(format!("desync-sec-{sec_id}"), sec_label.clone());
        map.insert(format!("tailscale-sec-{sec_id}"), sec_label.clone());
        map.entry(sec_id.to_string()).or_insert(sec_label);
    }

    for bal in &d.balancers {
        let bal_id = bal.id.trim();
        if bal_id.is_empty() {
            continue;
        }
        let named = bal.name.trim();
        for sec in &d.sections {
            let sec_id = sec.id.trim();
            if sec_id.is_empty() {
                continue;
            }
            let bal_label = if !named.is_empty() {
                named.to_string()
            } else {
                clean_balancer_display_id(sec_id, bal_id)
            };
            map.insert(format!("bal-{sec_id}-{bal_id}"), bal_label.clone());
            map.insert(format!("{sec_id}-urltest-{bal_id}"), bal_label.clone());
            map.insert(format!("{sec_id}-priority-{bal_id}"), bal_label);
        }
        if !named.is_empty() {
            map.insert(bal_id.to_string(), named.to_string());
        }
    }

    for src in &d.outbound_sources {
        let src_id = src.id.trim();
        if src_id.is_empty() {
            continue;
        }
        let owner_sec_label = unique_source_section.get(src_id).and_then(|v| v.clone());
        let src_name = src.name.trim();
        let src_label = if src.source_type == "desync" {
            owner_sec_label
                .or_else(|| (!src_name.is_empty()).then(|| src_name.to_string()))
                .unwrap_or_else(|| src_id.to_string())
        } else if !src_name.is_empty() {
            src_name.to_string()
        } else {
            owner_sec_label.unwrap_or_else(|| src_id.to_string())
        };
        for pfx in SOURCE_PREFIXES {
            map.insert(format!("{pfx}{src_id}"), src_label.clone());
            map.insert(format!("{pfx}{src_id}-0"), src_label.clone());
        }
        if matches!(
            src.source_type.trim().to_ascii_lowercase().as_str(),
            "outbound_json" | "json" | "custom_json"
        ) {
            for raw in src
                .outbound_jsons
                .iter()
                .map(String::as_str)
                .chain(std::iter::once(src.custom_json.as_str()))
            {
                if let Ok(parsed) = serde_json::from_str::<Value>(raw)
                    && let Some(custom_tag) = parsed
                        .get("tag")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|t| !t.is_empty())
                {
                    map.insert(custom_tag.to_string(), src_label.clone());
                }
            }
        }
        map.entry(src_id.to_string()).or_insert(src_label);
    }

    #[cfg(feature = "server-inbounds")]
    for srv in &d.servers {
        let srv_id = srv.id.trim();
        if srv_id.is_empty() {
            continue;
        }
        let srv_label = if !srv.label.trim().is_empty() {
            srv.label.trim().to_string()
        } else {
            srv_id.to_string()
        };
        map.insert(format!("srv-{srv_id}"), srv_label.clone());
        map.insert(format!("srv-{srv_id}-inner"), srv_label.clone());
        map.insert(format!("server-{srv_id}-in"), srv_label.clone());
        map.insert(format!("server-{srv_id}-in-inner"), srv_label);
    }

    map
}

pub(super) fn clean_technical_source_stem(stem: &str) -> String {
    let stripped = stem.trim();
    if let Some(after) = stripped.strip_prefix("src_")
        && !after.is_empty()
    {
        return after.to_string();
    }
    stripped.to_string()
}

pub(crate) fn resolve_telemetry_tag_display_name(
    raw_tag: &str,
    display_map: &std::collections::HashMap<String, String>,
    d: &crate::store::RouterStoreData,
) -> String {
    const INDEXED_SOURCE_PREFIXES: &[&str] = &[
        "awgconf-",
        "awg-",
        "wg-",
        "warp-",
        "fptn-",
        "ovpn-",
        "desync-",
        "iface-",
        "tailscale-",
        "sub-",
        "link-",
        "json-",
    ];

    let tag = raw_tag.trim();
    if tag.is_empty() {
        return String::new();
    }
    if let Some(exact) = display_map.get(tag) {
        return exact.clone();
    }
    if let Some((_, matched)) = display_map
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(tag))
    {
        return matched.clone();
    }

    let find_section_label = |sec_id: &str| -> String {
        d.sections
            .iter()
            .find(|s| s.id.eq_ignore_ascii_case(sec_id))
            .map(|s| {
                if !s.label.trim().is_empty() {
                    s.label.trim().to_string()
                } else {
                    s.id.trim().to_string()
                }
            })
            .unwrap_or_else(|| sec_id.to_string())
    };

    if let Some(rest) = tag.strip_prefix("sel-") {
        return find_section_label(rest);
    }
    if let Some(rest) = tag.strip_prefix("desync-sec-") {
        return find_section_label(rest);
    }
    if let Some(rest) = tag.strip_prefix("tailscale-sec-") {
        return find_section_label(rest);
    }
    #[cfg(feature = "server-inbounds")]
    if let Some(rest) = tag.strip_prefix("srv-") {
        let srv_id = rest.strip_suffix("-inner").unwrap_or(rest);
        if let Some(srv) = d.servers.iter().find(|s| s.id.eq_ignore_ascii_case(srv_id)) {
            let lbl = srv.label.trim();
            return if lbl.is_empty() {
                srv.id.trim().to_string()
            } else {
                lbl.to_string()
            };
        }
        return srv_id.to_string();
    }
    #[cfg(feature = "server-inbounds")]
    if let Some(rest) = tag.strip_prefix("server-")
        && let Some(srv_id) = rest
            .strip_suffix("-in-inner")
            .or_else(|| rest.strip_suffix("-in"))
    {
        if let Some(srv) = d.servers.iter().find(|s| s.id.eq_ignore_ascii_case(srv_id)) {
            let lbl = srv.label.trim();
            return if lbl.is_empty() {
                srv.id.trim().to_string()
            } else {
                lbl.to_string()
            };
        }
        return srv_id.to_string();
    }
    if let Some(rest) = tag.strip_suffix("-out")
        && let Some(sec) = d.sections.iter().find(|s| s.id.eq_ignore_ascii_case(rest))
    {
        let lbl = sec.label.trim();
        return if lbl.is_empty() {
            sec.id.trim().to_string()
        } else {
            lbl.to_string()
        };
    }
    if let Some(rest) = tag.strip_prefix("bal-") {
        let mut best_sec: Option<&crate::store::RoutingSection> = None;
        for sec in &d.sections {
            let sid = sec.id.trim();
            if !sid.is_empty()
                && rest.len() > sid.len() + 1
                && rest
                    .get(..sid.len())
                    .is_some_and(|p| p.eq_ignore_ascii_case(sid))
                && rest.as_bytes()[sid.len()] == b'-'
                && best_sec.is_none_or(|prev| sid.len() > prev.id.len())
            {
                best_sec = Some(sec);
            }
        }
        if let Some(sec) = best_sec {
            let bal_part = &rest[sec.id.trim().len() + 1..];
            if let Some(bal) = d
                .balancers
                .iter()
                .find(|b| b.id.eq_ignore_ascii_case(bal_part))
                && !bal.name.trim().is_empty()
            {
                return bal.name.trim().to_string();
            }
            return clean_balancer_display_id(&sec.id, bal_part);
        }
        if let Some((sec_part, bal_part)) = rest.split_once('-') {
            return clean_balancer_display_id(sec_part, bal_part);
        }
        return rest.to_string();
    }

    // Multi-peer AWG tags like `awgconf-src_rtest (2)`
    if let Some(paren_idx) = tag.rfind(" (")
        && let Some(num_str) = tag[paren_idx + 2..].strip_suffix(')')
        && let Ok(peer_num) = num_str.parse::<usize>()
        && peer_num >= 1
    {
        let base_tag = &tag[..paren_idx];
        let base_label = resolve_telemetry_tag_display_name(base_tag, display_map, d);
        if peer_num == 1 {
            return base_label;
        }
        return format!("{base_label} #{peer_num}");
    }

    for &pfx in INDEXED_SOURCE_PREFIXES {
        if tag.len() > pfx.len()
            && tag
                .get(..pfx.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(pfx))
        {
            let rest = &tag[pfx.len()..];
            if let Some((stem, idx_str)) = rest.rsplit_once('-')
                && !stem.is_empty()
                && idx_str.bytes().all(|b| b.is_ascii_digit())
                && let Ok(idx_num) = idx_str.parse::<usize>()
            {
                let base_key = format!("{pfx}{stem}");
                let base_label = display_map
                    .get(&base_key)
                    .or_else(|| {
                        display_map
                            .iter()
                            .find(|(k, _)| k.eq_ignore_ascii_case(&base_key))
                            .map(|(_, v)| v)
                    })
                    .cloned()
                    .unwrap_or_else(|| clean_technical_source_stem(stem));
                return if idx_num == 0 {
                    base_label
                } else {
                    format!("{base_label} #{}", idx_num + 1)
                };
            }
            return clean_technical_source_stem(rest);
        }
    }

    tag.to_string()
}

pub(super) fn truncate_telemetry_rule(raw_rule: &str) -> String {
    if raw_rule.len() > 72 {
        let mut end = 69;
        while end > 0 && !raw_rule.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}...", &raw_rule[..end])
    } else {
        raw_rule.to_string()
    }
}

/// Resolve a telemetry tag using a per-snapshot memoization map so repeated occurrences
/// within `/connections`, `/tachyon/flight`, `/tachyon/failover`, and `/tachyon/leak`
/// skip redundant linear scans and prefix parsing.
pub(super) fn resolve_telemetry_tag_cached(
    tag: &str,
    display_map: &std::collections::HashMap<String, String>,
    d: &crate::store::RouterStoreData,
    cache: &mut std::collections::HashMap<String, String>,
) -> String {
    if let Some(cached) = cache.get(tag) {
        return cached.clone();
    }
    let resolved = resolve_telemetry_tag_display_name(tag, display_map, d);
    cache.insert(tag.to_string(), resolved.clone());
    resolved
}

/// Batch-resolve a slice of telemetry tags with per-call memoization.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn resolve_telemetry_tags_batch(
    tags: &[String],
    display_map: &std::collections::HashMap<String, String>,
    d: &crate::store::RouterStoreData,
) -> Vec<String> {
    let mut cache: std::collections::HashMap<String, String> =
        std::collections::HashMap::with_capacity(tags.len().min(64));
    tags.iter()
        .map(|t| resolve_telemetry_tag_cached(t.as_str(), display_map, d, &mut cache))
        .collect()
}

pub(super) struct DeviceTrafficStats {
    pub(super) upload_bps: u64,
    pub(super) download_bps: u64,
    pub(super) upload_total: u64,
    pub(super) download_total: u64,
    pub(super) proxied_upload: u64,
    pub(super) proxied_download: u64,
    pub(super) direct_upload: u64,
    pub(super) direct_download: u64,
    pub(super) total_devices: u64,
    pub(super) active_connections: u64,
    pub(super) history_points: Vec<Value>,
}

pub(super) fn aggregate_device_traffic_and_history(dev_val: Option<&Value>) -> DeviceTrafficStats {
    let mut history_up = [0u64; 60];
    let mut history_down = [0u64; 60];
    let mut upload_bps = 0u64;
    let mut download_bps = 0u64;
    let mut upload_total = 0u64;
    let mut download_total = 0u64;
    let mut proxied_upload = 0u64;
    let mut proxied_download = 0u64;
    let mut direct_upload = 0u64;
    let mut direct_download = 0u64;
    let mut total_devices = 0u64;
    let mut active_connections = 0u64;

    if let Some(dev_val) = dev_val {
        if let Some(summary) = dev_val.get("summary") {
            upload_bps = summary
                .get("upload_bps")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            download_bps = summary
                .get("download_bps")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            upload_total = summary.get("upload").and_then(Value::as_u64).unwrap_or(0);
            download_total = summary.get("download").and_then(Value::as_u64).unwrap_or(0);
            proxied_upload = summary
                .get("proxied_upload")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            proxied_download = summary
                .get("proxied_download")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            direct_upload = summary
                .get("direct_upload")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            direct_download = summary
                .get("direct_download")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            total_devices = summary
                .get("total_devices")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            active_connections = summary
                .get("active_connections")
                .and_then(Value::as_u64)
                .unwrap_or(0);
        }
        if let Some(devices) = dev_val.get("devices").and_then(Value::as_array) {
            for dev in devices {
                if let Some(hist) = dev.get("history").and_then(Value::as_array) {
                    let len = hist.len().min(60);
                    let offset = 60 - len;
                    for (idx, item) in hist.iter().take(len).enumerate() {
                        if let Some(pair) = item.as_array() {
                            let up = pair.first().and_then(Value::as_u64).unwrap_or(0);
                            let down = pair.get(1).and_then(Value::as_u64).unwrap_or(0);
                            history_up[offset + idx] = history_up[offset + idx].saturating_add(up);
                            history_down[offset + idx] =
                                history_down[offset + idx].saturating_add(down);
                        }
                    }
                }
            }
        }
    }

    let history_points: Vec<Value> = (0..60)
        .map(|i| json!([history_up[i], history_down[i]]))
        .collect();

    DeviceTrafficStats {
        upload_bps,
        download_bps,
        upload_total,
        download_total,
        proxied_upload,
        proxied_download,
        direct_upload,
        direct_download,
        total_devices,
        active_connections,
        history_points,
    }
}

pub(super) struct ConnFlightStats {
    pub(super) active_connections: u64,
    pub(super) tcp_count: u64,
    pub(super) udp_count: u64,
    pub(super) quic_count: u64,
    pub(super) outbounds_json: Vec<Value>,
    pub(super) flight_count: u64,
    pub(super) flight_entries: Vec<Value>,
}

pub(super) fn aggregate_connection_and_flight_stats(
    conn_val: Option<&Value>,
    flight_val: Option<&Value>,
    mut active_connections: u64,
    tag_display_map: &std::collections::HashMap<String, String>,
    store_snap: &crate::store::RouterStoreData,
    tag_cache: &mut std::collections::HashMap<String, String>,
) -> ConnFlightStats {
    let mut outbound_map: std::collections::HashMap<&str, (u64, u64, u64, u64)> =
        std::collections::HashMap::new();
    let mut tcp_count = 0u64;
    let mut udp_count = 0u64;
    let mut quic_count = 0u64;

    if let Some(conn_val) = conn_val
        && let Some(conns) = conn_val.get("connections").and_then(Value::as_array)
    {
        if active_connections == 0 {
            active_connections = conns.len() as u64;
        }
        for c in conns {
            let net = c
                .get("metadata")
                .and_then(|m| m.get("network"))
                .and_then(Value::as_str)
                .unwrap_or("tcp");
            let dst_port = c
                .get("metadata")
                .and_then(|m| m.get("destinationPort"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if net
                .as_bytes()
                .windows(3)
                .any(|part| part.eq_ignore_ascii_case(b"udp"))
            {
                if dst_port == "443" {
                    quic_count += 1;
                } else {
                    udp_count += 1;
                }
            } else {
                tcp_count += 1;
            }
            let chain = c
                .get("chains")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(Value::as_str)
                .unwrap_or("direct-out");
            let up = c.get("upload").and_then(Value::as_u64).unwrap_or(0);
            let down = c.get("download").and_then(Value::as_u64).unwrap_or(0);
            let entry = outbound_map.entry(chain).or_insert((0, 0, 0, 0));
            entry.0 += 1;
            entry.1 = entry.1.saturating_add(up);
            entry.2 = entry.2.saturating_add(down);
        }
    }

    let mut flight_entries = Vec::new();
    let mut flight_count = 0u64;
    if let Some(fl_val) = flight_val {
        flight_count = fl_val.get("count").and_then(Value::as_u64).unwrap_or(0);
        if let Some(arr) = fl_val.get("entries").and_then(Value::as_array) {
            for e in arr.iter().take(24) {
                let outbound = e
                    .get("outbound")
                    .and_then(Value::as_str)
                    .unwrap_or("direct-out");
                let up = e.get("upload").and_then(Value::as_u64).unwrap_or(0);
                let down = e.get("download").and_then(Value::as_u64).unwrap_or(0);
                let entry = outbound_map.entry(outbound).or_insert((0, 0, 0, 0));
                entry.1 = entry.1.saturating_add(up);
                entry.2 = entry.2.saturating_add(down);
                entry.3 += 1;

                let raw_rule = e.get("rule").and_then(Value::as_str).unwrap_or("");
                let short_rule = truncate_telemetry_rule(raw_rule);
                flight_entries.push(json!({
                    "id": e.get("id").and_then(Value::as_u64).unwrap_or(0),
                    "timestamp_ms": e.get("timestamp_ms").and_then(Value::as_u64).unwrap_or(0),
                    "network": e.get("network").and_then(Value::as_str).unwrap_or("tcp"),
                    "inbound": e.get("inbound").and_then(Value::as_str).unwrap_or(""),
                    "source": e.get("source").and_then(Value::as_str).unwrap_or(""),
                    "host": e.get("host").and_then(Value::as_str).unwrap_or(""),
                    "destination": e.get("destination").and_then(Value::as_str).unwrap_or(""),
                    "outbound": outbound,
                    "outbound_display_name": resolve_telemetry_tag_cached(outbound, tag_display_map, store_snap, tag_cache),
                    "rule": short_rule,
                    "upload": up,
                    "download": down,
                    "duration_ms": e.get("duration_ms").and_then(Value::as_u64).unwrap_or(0),
                    "status": e.get("status").and_then(Value::as_str).unwrap_or("ok"),
                }));
            }
        }
    }

    let mut outbounds_vec: Vec<(&str, u64, u64, u64, u64)> = outbound_map
        .into_iter()
        .map(|(k, (act, up, down, hits))| (k, act, up, down, hits))
        .collect();
    outbounds_vec.sort_by_key(|a| std::cmp::Reverse(a.1 * 1_000_000 + a.2 + a.3 + a.4));
    let outbounds_json: Vec<Value> = outbounds_vec
        .into_iter()
        .take(8)
        .map(|(tag, act, up, down, hits)| {
            let display_name =
                resolve_telemetry_tag_cached(tag, tag_display_map, store_snap, tag_cache);
            json!({
                "tag": tag,
                "display_name": display_name,
                "active_connections": act,
                "upload": up,
                "download": down,
                "recent_hits": hits,
            })
        })
        .collect();

    ConnFlightStats {
        active_connections,
        tcp_count,
        udp_count,
        quic_count,
        outbounds_json,
        flight_count,
        flight_entries,
    }
}

pub(super) fn lookup_proxy_delay_ms(
    proxies_map: Option<&serde_json::Map<String, Value>>,
    tag: &str,
) -> Option<u64> {
    let pmap = proxies_map?;
    let key = tag.trim();
    if key.is_empty() {
        return None;
    }
    pmap.get(key)
        .and_then(|o| o.get("history"))
        .and_then(Value::as_array)
        .and_then(|h| h.last())
        .and_then(|entry| entry.get("delay"))
        .and_then(Value::as_u64)
        .filter(|&d| d > 0)
}

pub(super) fn collect_failover_and_balancer_groups(
    fo_val: Option<&Value>,
    proxies_val: Option<&Value>,
    store_snap: &crate::store::RouterStoreData,
    tag_display_map: &std::collections::HashMap<String, String>,
    tag_cache: &mut std::collections::HashMap<String, String>,
) -> (bool, Vec<Value>) {
    let proxies_map = proxies_val
        .and_then(|v| v.get("proxies"))
        .and_then(Value::as_object);
    let mut failover_any_backup = crate::diagnostics::has_true_failover_backup(fo_val);
    let mut failover_groups = Vec::new();
    let mut covered_tags: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Some(fo_val) = fo_val
        && let Some(groups) = fo_val.get("groups").and_then(Value::as_array)
    {
        for g in groups {
            let member_count = g
                .get("members")
                .and_then(Value::as_array)
                .map(|m| m.len())
                .unwrap_or(0);
            let raw_tag = g.get("tag").and_then(Value::as_str).unwrap_or("");
            let raw_primary = g.get("primary").and_then(Value::as_str).unwrap_or("");
            let raw_current = g.get("current").and_then(Value::as_str).unwrap_or("");
            if !raw_tag.is_empty() {
                covered_tags.insert(raw_tag.to_ascii_lowercase());
            }
            let current_rtt_ms = lookup_proxy_delay_ms(proxies_map, raw_current)
                .or_else(|| lookup_proxy_delay_ms(proxies_map, raw_tag));
            failover_groups.push(json!({
                "tag": raw_tag,
                "display_name": resolve_telemetry_tag_cached(raw_tag, tag_display_map, store_snap, tag_cache),
                "type": g.get("type").and_then(Value::as_str).unwrap_or(""),
                "mode": g.get("mode").and_then(Value::as_str).unwrap_or(""),
                "primary": raw_primary,
                "primary_display_name": resolve_telemetry_tag_cached(raw_primary, tag_display_map, store_snap, tag_cache),
                "current": raw_current,
                "current_display_name": resolve_telemetry_tag_cached(raw_current, tag_display_map, store_snap, tag_cache),
                "on_backup": g.get("on_backup").and_then(Value::as_bool).unwrap_or(false),
                "primary_healthy": g.get("primary_healthy").and_then(Value::as_bool).unwrap_or(true),
                "primary_rtt_ms": g.get("primary_rtt_ms").and_then(Value::as_u64),
                "current_rtt_ms": current_rtt_ms,
                "primary_failures": g.get("primary_failures").and_then(Value::as_u64).unwrap_or(0),
                "primary_quarantine_rem_s": g.get("primary_quarantine_rem_s").and_then(Value::as_u64).unwrap_or(0),
                "member_count": member_count,
            }));
        }
    }

    for bal in &store_snap.balancers {
        let bal_id = bal.id.trim();
        if !bal.enabled || bal_id.is_empty() {
            continue;
        }
        let bal_id_lower = bal_id.to_ascii_lowercase();
        let bal_suffix = format!("-{bal_id_lower}");
        let already_present = covered_tags
            .iter()
            .any(|t| t == &bal_id_lower || t.ends_with(&bal_suffix));
        if already_present {
            continue;
        }

        let mut pushed_for_bal = false;
        if let Some(pmap) = proxies_map {
            let mut matched_tags: Vec<&String> = pmap
                .keys()
                .filter(|k| {
                    let kl = k.to_ascii_lowercase();
                    kl == bal_id_lower || (kl.starts_with("bal-") && kl.ends_with(&bal_suffix))
                })
                .collect();
            matched_tags.sort();
            for ptag in matched_tags {
                let Some(pobj) = pmap.get(ptag) else {
                    continue;
                };
                covered_tags.insert(ptag.to_ascii_lowercase());
                let raw_current = pobj.get("now").and_then(Value::as_str).unwrap_or("");
                let all_members = pobj.get("all").and_then(Value::as_array);
                let member_count = all_members.map(Vec::len).unwrap_or(0);
                let raw_primary = all_members
                    .and_then(|arr| arr.first())
                    .and_then(Value::as_str)
                    .unwrap_or(raw_current);
                let rtt_lookup_tag = if !raw_current.is_empty() {
                    raw_current
                } else {
                    ptag.as_str()
                };
                let rtt_ms = lookup_proxy_delay_ms(proxies_map, rtt_lookup_tag)
                    .or_else(|| lookup_proxy_delay_ms(proxies_map, ptag));
                let ptype = pobj.get("type").and_then(Value::as_str).unwrap_or_else(|| {
                    if bal.balancer_type.trim().is_empty() {
                        "urltest"
                    } else {
                        bal.balancer_type.trim()
                    }
                });
                let on_backup = !raw_primary.is_empty()
                    && !raw_current.is_empty()
                    && raw_primary != raw_current
                    && matches!(
                        bal.mode.trim().to_ascii_lowercase().as_str(),
                        "failover" | "priority" | "fallback"
                    );
                if on_backup {
                    failover_any_backup = true;
                }
                failover_groups.push(json!({
                    "tag": ptag,
                    "display_name": resolve_telemetry_tag_cached(ptag, tag_display_map, store_snap, tag_cache),
                    "type": if ptype.eq_ignore_ascii_case("urltest") { "urltest" } else { ptype },
                    "mode": bal.mode,
                    "primary": raw_primary,
                    "primary_display_name": resolve_telemetry_tag_cached(raw_primary, tag_display_map, store_snap, tag_cache),
                    "current": raw_current,
                    "current_display_name": resolve_telemetry_tag_cached(raw_current, tag_display_map, store_snap, tag_cache),
                    "on_backup": on_backup,
                    "primary_healthy": true,
                    "primary_rtt_ms": rtt_ms,
                    "current_rtt_ms": rtt_ms,
                    "primary_failures": 0,
                    "primary_quarantine_rem_s": 0,
                    "member_count": member_count,
                }));
                pushed_for_bal = true;
            }
        }

        if !pushed_for_bal {
            let ref_sec = store_snap
                .sections
                .iter()
                .find(|s| s.enabled && s.balancer_refs.iter().any(|r| r == bal_id));
            let syn_tag = ref_sec
                .map(|s| format!("bal-{}-{}", s.id.trim(), bal_id))
                .unwrap_or_else(|| bal_id.to_string());
            let disp = if !bal.name.trim().is_empty() {
                bal.name.trim().to_string()
            } else {
                bal_id.to_string()
            };
            let est_members = bal
                .balancer_pool
                .len()
                .max(bal.outbound_group_levels.len())
                .max(bal.priority_levels.len());
            let bal_type = if bal.balancer_type.trim().is_empty() {
                "urltest"
            } else {
                bal.balancer_type.trim()
            };
            failover_groups.push(json!({
                "tag": syn_tag,
                "display_name": disp,
                "type": bal_type,
                "mode": bal.mode,
                "primary": "",
                "primary_display_name": "",
                "current": "",
                "current_display_name": "",
                "on_backup": false,
                "primary_healthy": true,
                "primary_rtt_ms": Value::Null,
                "current_rtt_ms": Value::Null,
                "primary_failures": 0,
                "primary_quarantine_rem_s": 0,
                "member_count": est_members,
            }));
        }
    }

    (failover_any_backup, failover_groups)
}

pub(super) fn enrich_leak_telemetry(
    leak_val: Option<Value>,
    tag_display_map: &std::collections::HashMap<String, String>,
    store_snap: &crate::store::RouterStoreData,
    tag_cache: &mut std::collections::HashMap<String, String>,
) -> Value {
    let mut leak = leak_val.unwrap_or_else(|| {
        json!({
            "status": "ok",
            "ipv4": { "outbound": "direct-out", "rule": "final", "is_direct": true },
            "ipv6": { "outbound": "direct-out", "rule": "final", "is_direct": true, "leak_risk": false },
            "webrtc_stun": { "outbound": "direct-out", "rule": "final", "is_direct": true, "leak_risk": false },
            "dns": { "engine_enabled": true }
        })
    });
    for key in ["ipv4", "ipv6", "webrtc_stun"] {
        if let Some(obj) = leak.get_mut(key).and_then(Value::as_object_mut)
            && let Some(ob_tag) = obj
                .get("outbound")
                .and_then(Value::as_str)
                .map(String::from)
        {
            obj.insert(
                "outbound_display_name".to_string(),
                json!(resolve_telemetry_tag_cached(
                    &ob_tag,
                    tag_display_map,
                    store_snap,
                    tag_cache
                )),
            );
        }
    }
    leak
}

/// Fill `system_available_bytes` (and `total_ram_mb`) from `/proc/meminfo` fallback
/// when `tachyon-core` returns `0` (for example on Linux < 3.14 without `MemAvailable:`).
pub(crate) fn enrich_core_memory_fallback(memory: &mut Value) {
    let Some(obj) = memory.as_object_mut() else {
        return;
    };
    let cur_avail = obj
        .get("system_available_bytes")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cur_total_mb = obj.get("total_ram_mb").and_then(Value::as_u64).unwrap_or(0);
    if cur_avail > 0 && cur_total_mb > 0 {
        return;
    }
    let (total_bytes, avail_bytes_opt) =
        crate::sys_info::read_system_memory_total_and_available_bytes();
    if cur_avail == 0
        && let Some(avail_bytes) = avail_bytes_opt
        && avail_bytes > 0
    {
        obj.insert("system_available_bytes".to_string(), json!(avail_bytes));
    }
    if cur_total_mb == 0 && total_bytes > 0 {
        obj.insert(
            "total_ram_mb".to_string(),
            json!(total_bytes / (1024 * 1024)),
        );
    }
}
