use super::*;

pub(crate) fn insert_desync_udp_fake_payload(obj: &mut Map<String, Value>, raw: &str) {
    let trimmed = raw.trim();
    if !trimmed.is_empty() {
        obj.set_val("udp_fake_payload", json!(trimmed));
    }
}

pub(crate) fn insert_desync_udp_out_range(obj: &mut Map<String, Value>, raw: &str) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    if (1..=3).contains(&trimmed.len())
        && trimmed.bytes().all(|b| b.is_ascii_digit())
        && let Ok(n) = trimmed.parse::<u16>()
    {
        obj.set_val("udp_out_range", json!(n));
        return;
    }
    obj.set_val("udp_out_range", json!(trimmed));
}

pub(crate) fn insert_desync_udp_keep_socket(obj: &mut Map<String, Value>, raw: &str) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => {
            obj.set_bool("udp_keep_socket", true);
        }
        "0" | "false" | "no" | "off" => {
            obj.set_bool("udp_keep_socket", false);
        }
        _ => {
            obj.set_val("udp_keep_socket", json!(trimmed));
        }
    }
}

pub(super) fn normalize_desync_arg_key(raw: &str) -> String {
    let stripped = raw.trim().strip_prefix("--").unwrap_or(raw.trim());
    let underscored = stripped.replace('-', "_").to_ascii_lowercase();
    underscored
        .strip_prefix("dpi_desync_")
        .unwrap_or(&underscored)
        .to_string()
}

#[cfg(any(feature = "full", test))]
pub fn parse_desync_args_to_outbound(args_str: &str, tag: &str, sandbox_mark: bool) -> Value {
    let (mut obj, has_preset_or_mode, is_auto_preset, explicit_auto_tune) =
        parse_desync_args_map(args_str, tag, sandbox_mark);
    if !has_preset_or_mode {
        obj.set_str("preset", "auto");
    } else if sandbox_mark && !explicit_auto_tune && !is_auto_preset {
        obj.set_bool("auto_tune", false);
    }
    if sandbox_mark {
        obj.insert(
            "routing_mark".into(),
            json!(crate::net_stack::BYPASS_FWMARK_U32),
        );
    }
    Value::Object(obj)
}

fn parse_desync_args_map(
    args_str: &str,
    tag: &str,
    sandbox_mark: bool,
) -> (Map<String, Value>, bool, bool, bool) {
    let mut obj = json_obj_typed("desync", tag);

    let mut has_preset_or_mode = false;
    let mut is_auto_preset = false;
    let mut explicit_auto_tune = false;
    let mut is_hostfakesplit = false;
    let mut explicit_host_fake = false;

    for tok in args_str.split_whitespace() {
        let Some((k, v)) = tok.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if key.is_empty() || val.is_empty() {
            continue;
        }
        match key {
            "preset" => {
                if val.eq_ignore_ascii_case("custom") {
                    continue;
                }
                let p = if val == "adaptive" { "auto" } else { val };
                if p.eq_ignore_ascii_case("auto") {
                    is_auto_preset = true;
                }
                obj.set_val("preset", json!(p));
                has_preset_or_mode = true;
            }
            "mode" => {
                if val == "hostfakesplit" {
                    is_hostfakesplit = true;
                }
                obj.set_val("mode", json!(val));
                has_preset_or_mode = true;
            }
            "split_pos" => {
                if let Some(sp_val) = parse_split_pos_value(val) {
                    obj.insert("split_pos".into(), sp_val);
                }
            }
            "fooling" => {
                obj.set_val("fooling", json!(normalize_desync_fooling(val)));
            }
            "fake_ttl" | "ttl" => {
                if let Ok(n) = val.parse::<u8>() {
                    obj.set_val("fake_ttl", json!(n.clamp(1, 128)));
                }
            }
            "fake_offset" => {
                if let Ok(n) = val.parse::<u16>() {
                    obj.set_val("fake_offset", json!(n.min(1400)));
                }
            }
            "quic_mode" => {
                let low = val.to_ascii_lowercase();
                if matches!(
                    low.as_str(),
                    "auto" | "reject" | "fail_fast" | "relay_fallback"
                ) {
                    obj.set_val("quic_mode", json!(low));
                }
            }
            "disable_wsize_recipes" => {
                obj.insert(
                    "disable_wsize_recipes".into(),
                    json!(val == "true" || val == "1"),
                );
            }
            "fake_sni" => {
                obj.set_val("fake_sni", json!(val));
            }
            "repeats" => {
                if let Ok(n) = val.parse::<u8>() {
                    obj.set_val("repeats", json!(n.clamp(1, 24)));
                }
            }
            "split_delay_ms" => {
                if let Ok(n) = val.parse::<u32>() {
                    obj.set_val("split_delay_ms", json!(n.min(500)));
                }
            }
            "udp_fake" | "quic_fake" => {
                obj.set_val("udp_fake", json!(val == "true" || val == "1"));
            }
            "udp_repeats" => {
                if let Ok(n) = val.parse::<u8>() {
                    obj.set_val("udp_repeats", json!(n.clamp(1, 16)));
                }
            }
            "udp_fake_ttl" => {
                if let Ok(n) = val.parse::<u8>() {
                    obj.set_val("udp_fake_ttl", json!(n.clamp(1, 128)));
                }
            }
            "seqovl" => {
                if let Ok(n) = val.parse::<u16>() {
                    obj.set_val("seqovl", json!(n.min(1024)));
                }
            }
            "syndata" => {
                obj.set_val("syndata", json!(val == "true" || val == "1"));
            }
            "wsize" | "wssize" => {
                if let Some((win_s, scale_s)) = val.split_once(':') {
                    if let Ok(n) = win_s.trim().parse::<u32>() {
                        obj.set_val("wsize", json!(n));
                    }
                    if let Ok(sc) = scale_s.trim().parse::<u8>() {
                        obj.entry("wscale".to_string())
                            .or_insert_with(|| json!(sc.clamp(0, 14)));
                    }
                } else if let Ok(n) = val.parse::<u32>() {
                    obj.set_val("wsize", json!(n));
                }
            }
            "wscale" | "scale" => {
                if let Ok(n) = val.parse::<u8>() {
                    obj.set_val("wscale", json!(n.clamp(0, 14)));
                }
            }
            "badseq_increment" | "badseq" | "tcp_seq" => {
                if let Ok(n) = val.parse::<i32>() {
                    obj.set_val("badseq_increment", json!(n));
                }
            }
            "badack_increment" | "badack" | "tcp_ack" => {
                if let Ok(n) = val.parse::<i32>() {
                    obj.set_val("badack_increment", json!(n));
                }
            }
            "ipfrag" => {
                obj.set_val("ipfrag", json!(val == "true" || val == "1"));
            }
            "udplen" => {
                if let Ok(n) = val.parse::<u16>() {
                    obj.set_val("udplen", json!(n));
                }
            }
            "tlsrec_first" => {
                obj.set_val("tlsrec_first", json!(val == "true" || val == "1"));
            }
            "auto_tune" => {
                explicit_auto_tune = true;
                obj.set_val("auto_tune", json!(val == "true" || val == "1"));
            }
            "host_fake" => {
                explicit_host_fake = true;
                obj.set_val("host_fake", json!(val == "true" || val == "1"));
            }
            "sni_pool" => {
                let pool: Vec<Value> = val
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| json!(s))
                    .collect();
                if !pool.is_empty() {
                    obj.insert("sni_pool".into(), Value::Array(pool));
                }
            }
            "fake_payload" => {
                obj.set_val("fake_payload", json!(val));
            }
            "fake_tls" => {
                obj.set_val("fake_tls", json!(val));
            }
            "ip_id" => {
                obj.set_val("ip_id", json!(val));
            }
            "ipfrag_pos_tcp" => {
                if let Ok(n) = val.parse::<u16>()
                    && n > 0
                {
                    obj.set_val("ipfrag_pos_tcp", json!(n));
                }
            }
            "ipfrag_pos_udp" => {
                if let Ok(n) = val.parse::<u16>()
                    && n > 0
                {
                    obj.set_val("ipfrag_pos_udp", json!(n));
                }
            }
            "ts_delta" => {
                if let Ok(n) = val.parse::<i32>() {
                    obj.set_val("ts_delta", json!(n));
                }
            }
            "firstbyte_delay_ms" => {
                if let Ok(n) = val.parse::<u64>() {
                    obj.set_val("firstbyte_delay_ms", json!(n.clamp(1, 1000)));
                }
            }
            "tls_minor" => {
                if let Ok(n) = val.parse::<u8>() {
                    obj.set_val("tls_minor", json!(n.min(4)));
                }
            }
            "drop_sack" | "rst_shield" | "route_dna_probe" => {
                obj.insert(key.to_string(), json!(val == "true" || val == "1"));
            }
            "http_mutations" => {
                let muts: Vec<Value> = val
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| json!(s))
                    .collect();
                if !muts.is_empty() {
                    obj.insert("http_mutations".into(), Value::Array(muts));
                }
            }
            "fallback_outbound" => {
                if !sandbox_mark {
                    obj.set_val("fallback_outbound", json!(val));
                }
            }
            "fallback_on" => {
                if !sandbox_mark {
                    let triggers: Vec<Value> = val
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(|s| json!(s))
                        .collect();
                    if !triggers.is_empty() {
                        obj.insert("fallback_on".into(), Value::Array(triggers));
                    }
                }
            }
            _ => match normalize_desync_arg_key(key).as_str() {
                "udp_fake_payload" => insert_desync_udp_fake_payload(&mut obj, val),
                "udp_out_range" => insert_desync_udp_out_range(&mut obj, val),
                "udp_keep_socket" => insert_desync_udp_keep_socket(&mut obj, val),
                _ => {}
            },
        }
    }

    if is_hostfakesplit && !explicit_host_fake {
        obj.set_bool("host_fake", true);
    }
    (obj, has_preset_or_mode, is_auto_preset, explicit_auto_tune)
}

pub(super) fn build_desync_outbound_json(
    tag: &str,
    p: &DesyncParams<'_>,
    with_defaults: bool,
) -> Value {
    let mut obj = json_obj_typed("desync", tag);

    let preset_lc = p.preset.trim().to_ascii_lowercase();
    let gt_profile = gt_udp_desync_profile(&preset_lc);
    let has_udp_opts = p.udp_fake
        || p.udp_repeats > 0
        || !p.udp_fake_payload.trim().is_empty()
        || !p.udp_out_range.trim().is_empty()
        || !p.udp_keep_socket.trim().is_empty()
        || p.udplen > 0;
    let has_tcp_opts = !p.fake_sni.trim().is_empty()
        || !p.sni_pool.is_empty()
        || !p.split_pos.trim().is_empty()
        || !p.fooling.trim().is_empty()
        || !p.fake_payload.trim().is_empty()
        || !p.fake_tls.trim().is_empty()
        || p.tlsrec_first
        || p.seqovl > 0
        || p.syndata
        || p.host_fake
        || p.wsize > 0
        || p.wscale.is_some();

    let mut effective_mode: Option<&str> = None;
    if gt_profile.is_some() {
        let mode = if !p.mode.trim().is_empty() {
            p.mode.trim()
        } else {
            "none"
        };
        obj.set_val("mode", json!(mode));
        effective_mode = Some(mode);
    } else if preset_lc == "custom" {
        // tachyon-core DesyncPreset has no "custom" variant; resolve to explicit mode.
        let mode = if !p.mode.trim().is_empty() {
            p.mode.trim()
        } else if has_udp_opts && !has_tcp_opts {
            "none"
        } else {
            "fake_split"
        };
        obj.set_val("mode", json!(mode));
        effective_mode = Some(mode);
    } else if matches!(preset_lc.as_str(), "none" | "off" | "disabled") {
        obj.set_str("mode", "none");
        effective_mode = Some("none");
    } else if !p.mode.trim().is_empty() && preset_lc.is_empty() {
        let mode = p.mode.trim();
        obj.set_val("mode", json!(mode));
        effective_mode = Some(mode);
    } else {
        let preset = if preset_lc.is_empty() || preset_lc == "adaptive" {
            "auto"
        } else {
            p.preset.trim()
        };
        obj.set_val("preset", json!(preset));
    }

    let is_adaptive_preset = gt_profile.is_none()
        && effective_mode.is_none()
        && (preset_lc.is_empty() || preset_lc == "auto" || preset_lc == "adaptive");

    if !is_adaptive_preset {
        let apply_tcp_defaults = with_defaults
            && gt_profile.is_none()
            && !matches!(
                effective_mode.map(str::to_ascii_lowercase).as_deref(),
                Some("none" | "off" | "disabled")
            );

        let pool: Vec<String> = p
            .sni_pool
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if !p.fake_sni.trim().is_empty() {
            obj.set_val("fake_sni", json!(p.fake_sni.trim()));
        } else if let Some(first) = pool.first() {
            obj.set_val("fake_sni", json!(first));
        } else if apply_tcp_defaults {
            obj.set_str("fake_sni", "ozon.ru");
        }
        if !pool.is_empty() {
            obj.set_val("sni_pool", json!(pool));
        }

        let sp_raw = if !p.split_pos.trim().is_empty() {
            p.split_pos.trim()
        } else if apply_tcp_defaults {
            "sni"
        } else {
            ""
        };
        if !sp_raw.is_empty()
            && let Some(sp_val) = parse_split_pos_value(sp_raw)
        {
            obj.insert("split_pos".into(), sp_val);
        }

        let fooling = if !p.fooling.trim().is_empty() {
            normalize_desync_fooling(p.fooling)
        } else if apply_tcp_defaults {
            "autottl"
        } else {
            ""
        };
        if !fooling.is_empty() {
            obj.set_val("fooling", json!(fooling));
        }
        if p.fake_ttl > 0 {
            obj.set_val("fake_ttl", json!(p.fake_ttl.clamp(1, 128)));
        }
        if p.repeats > 0 {
            obj.set_val("repeats", json!(p.repeats.clamp(1, 100)));
        }
        if p.split_delay_ms > 0 {
            obj.set_val("split_delay_ms", json!(p.split_delay_ms.min(1000)));
        }
        if p.tlsrec_first {
            obj.set_bool("tlsrec_first", true);
        }
        if p.seqovl > 0 {
            obj.set_val("seqovl", json!(p.seqovl.min(1024)));
        }
        if p.syndata {
            obj.set_bool("syndata", true);
        }
        if p.wsize > 0 {
            obj.set_val("wsize", json!(p.wsize));
        }
        if let Some(ws) = p.wscale {
            obj.set_val("wscale", json!(ws.min(14)));
        }
        if p.host_fake {
            obj.set_bool("host_fake", true);
        }
        if !p.fake_payload.trim().is_empty() {
            obj.set_val("fake_payload", json!(p.fake_payload.trim()));
        }
        if !p.fake_tls.trim().is_empty() {
            obj.set_val("fake_tls", json!(p.fake_tls.trim()));
        }
        if p.ipfrag {
            obj.set_bool("ipfrag", true);
        }
        if p.auto_tune {
            obj.set_bool("auto_tune", true);
        }
    }
    if let Some((default_repeats, default_range)) = gt_profile {
        obj.set_bool("udp_fake", true);
        obj.insert(
            "udp_repeats".into(),
            json!(if p.udp_repeats > 0 {
                p.udp_repeats
            } else {
                default_repeats
            }),
        );
        if p.udp_fake_ttl > 0 {
            obj.set_val("udp_fake_ttl", json!(p.udp_fake_ttl.min(128)));
        }
        if !p.udp_fake_payload.trim().is_empty() {
            insert_desync_udp_fake_payload(&mut obj, p.udp_fake_payload);
        } else {
            obj.set_val("udp_fake_payload", json!(CS2_STUN_UDP_FAKE_PAYLOAD));
        }
        if !p.udp_out_range.trim().is_empty() {
            insert_desync_udp_out_range(&mut obj, p.udp_out_range);
        } else {
            obj.set_val("udp_out_range", json!(default_range));
        }
        if !p.udp_keep_socket.trim().is_empty() {
            insert_desync_udp_keep_socket(&mut obj, p.udp_keep_socket);
        } else {
            obj.set_bool("udp_keep_socket", true);
        }
    } else {
        if p.udp_fake {
            obj.set_bool("udp_fake", true);
        }
        if p.udp_repeats > 0 {
            obj.set_val("udp_repeats", json!(p.udp_repeats));
        }
        if p.udp_fake_ttl > 0 {
            obj.set_val("udp_fake_ttl", json!(p.udp_fake_ttl.min(128)));
        }
        insert_desync_udp_fake_payload(&mut obj, p.udp_fake_payload);
        insert_desync_udp_out_range(&mut obj, p.udp_out_range);
        insert_desync_udp_keep_socket(&mut obj, p.udp_keep_socket);
    }
    if p.udplen > 0 {
        obj.set_val("udplen", json!(p.udplen));
    }
    if !p.opts.trim().is_empty() {
        let (opts_map, opts_has_preset_or_mode, _, _) = parse_desync_args_map(p.opts, tag, false);
        if opts_has_preset_or_mode {
            if opts_map.contains_key("mode") {
                obj.remove("preset");
            } else if opts_map.contains_key("preset") {
                obj.remove("mode");
            }
        }
        for (k, v) in opts_map {
            if k == "type" || k == "tag" {
                continue;
            }
            obj.insert(k, v);
        }
        if p.auto_tune && !obj.contains_key("auto_tune") {
            obj.set_bool("auto_tune", true);
        }
    }
    Value::Object(obj)
}

pub(super) fn apply_desync_settings_to_outbounds(
    outbounds: &mut [Value],
    settings: &crate::store::GlobalSettings,
    failover_desync_tags: &HashSet<String>,
) {
    let extra_map = {
        let raw = settings.desync_extra.trim();
        if raw.is_empty() {
            None
        } else {
            serde_json::from_str::<Map<String, Value>>(raw).ok()
        }
    };
    for ob in outbounds {
        let Some(obj) = ob.as_object_mut() else {
            continue;
        };
        if obj.get("type").and_then(Value::as_str) != Some("desync") {
            continue;
        }
        if let Some(ref extra) = extra_map {
            for (k, v) in extra {
                if k == "type" || k == "tag" {
                    continue;
                }
                obj.insert(k.clone(), v.clone());
            }
        }
        let is_failover_desync = obj
            .get("tag")
            .and_then(Value::as_str)
            .is_some_and(|t| failover_desync_tags.contains(t));
        if (settings.desync_addr_health || is_failover_desync)
            && !obj.contains_key("address_health")
        {
            obj.insert(
                "address_health".into(),
                json!({
                    "enabled": true,
                    "fail_threshold": settings.desync_addr_fail_threshold.clamp(1, 10),
                    "quarantine_secs": settings.desync_addr_quarantine_secs.clamp(60, 7200),
                    "probe_attribution": settings.desync_addr_probe_attribution,
                }),
            );
        }
        if is_failover_desync
            && obj.get("udp_fake") != Some(&Value::Bool(true))
            && !obj.contains_key("fallback_outbound")
        {
            obj.set_str("fallback_outbound", "block");
            if !obj.contains_key("fallback_on") {
                obj.set_val("fallback_on", json!(["quic_dead"]));
            }
        }
    }
}

/// Collect `desync` outbound tags that participate in any enabled section alongside
/// at least one non-desync backup candidate (multi-source, `section_refs`, or `fallback_section`).
pub(super) fn collect_failover_desync_tags(
    outbounds: &[Value],
    endpoints: &[Value],
    section_outbound_tags: &HashMap<String, String>,
) -> HashSet<String> {
    let mut desync_tags: HashSet<&str> = HashSet::new();
    let mut non_desync_leaf_tags: HashSet<&str> = HashSet::new();
    let mut group_members: HashMap<&str, Vec<&str>> = HashMap::new();

    for ob in outbounds {
        let Some(obj) = ob.as_object() else {
            continue;
        };
        let Some(tag) = obj
            .get("tag")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let ty = obj.get("type").and_then(Value::as_str).unwrap_or("");
        if let Some(members) = obj.get("outbounds").and_then(Value::as_array) {
            let member_tags: Vec<&str> = members
                .iter()
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty())
                .collect();
            group_members.insert(tag, member_tags);
        } else if ty == "desync" {
            desync_tags.insert(tag);
        } else if !matches!(ty, "block" | "reject") {
            non_desync_leaf_tags.insert(tag);
        }
    }
    for ep in endpoints {
        let Some(obj) = ep.as_object() else {
            continue;
        };
        let Some(tag) = obj
            .get("tag")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let ty = obj.get("type").and_then(Value::as_str).unwrap_or("");
        if !matches!(ty, "block" | "reject") {
            non_desync_leaf_tags.insert(tag);
        }
    }

    let mut failover_tags = HashSet::new();
    if desync_tags.is_empty() {
        return failover_tags;
    }

    for root_tag in section_outbound_tags.values() {
        let root = root_tag.as_str();
        if !group_members.contains_key(root) {
            continue;
        }
        let mut stack: Vec<&str> = vec![root];
        let mut visited: HashSet<&str> = HashSet::new();
        let mut sec_desyncs: Vec<&str> = Vec::new();
        let mut has_non_desync_backup = false;

        while let Some(tag) = stack.pop() {
            if !visited.insert(tag) {
                continue;
            }
            if let Some(members) = group_members.get(tag) {
                for &m in members {
                    if !visited.contains(m) {
                        stack.push(m);
                    }
                }
            } else if desync_tags.contains(tag) {
                sec_desyncs.push(tag);
            } else if tag == "direct" || non_desync_leaf_tags.contains(tag) {
                has_non_desync_backup = true;
            }
        }

        if has_non_desync_backup {
            for d in sec_desyncs {
                failover_tags.insert(d.to_string());
            }
        }
    }
    failover_tags
}

/// Return `true` when `tag` resolves via default selection or primary balancer Tier 1
/// to a `desync` outbound, so `emit_tunneled_quic_reject` does not break UDP on backup.
pub(super) fn outbound_primary_is_desync(
    tag: &str,
    outbounds: &[Value],
    visited: &mut HashSet<String>,
) -> bool {
    let trimmed = tag.trim();
    if trimmed.is_empty() || !visited.insert(trimmed.to_string()) {
        return false;
    }
    let Some(obj) = outbounds
        .iter()
        .find(|o| o.get("tag").and_then(Value::as_str) == Some(trimmed))
        .and_then(Value::as_object)
    else {
        return false;
    };
    let ty = obj.get("type").and_then(Value::as_str).unwrap_or("");
    if ty == "desync" {
        return true;
    }
    if ty == "selector" {
        let def = obj
            .get("default")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(def_tag) = def
            && outbound_primary_is_desync(def_tag, outbounds, visited)
        {
            return true;
        }
        if let Some(first_member) = obj
            .get("outbounds")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(Value::as_str)
            && let Some(first_obj) = outbounds
                .iter()
                .find(|o| o.get("tag").and_then(Value::as_str) == Some(first_member))
                .and_then(Value::as_object)
        {
            let first_ty = first_obj.get("type").and_then(Value::as_str).unwrap_or("");
            if (first_ty == "urltest" || (def.is_none() && first_ty == "desync"))
                && outbound_primary_is_desync(first_member, outbounds, visited)
            {
                return true;
            }
        }
        return false;
    }
    if ty == "urltest" {
        if let Some(tiers) = obj
            .get("balancer")
            .and_then(|b| b.get("tiers"))
            .and_then(Value::as_array)
            && let Some(tier1) = tiers.first().and_then(Value::as_array)
        {
            return tier1
                .iter()
                .filter_map(Value::as_str)
                .any(|t| outbound_primary_is_desync(t, outbounds, visited));
        }
        if let Some(first) = obj
            .get("outbounds")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(Value::as_str)
        {
            return outbound_primary_is_desync(first, outbounds, visited);
        }
    }
    false
}

/// Cap WARP endpoint/outbound MTU below `(tun_mtu - 80)` when `tun_mtu` is under 1500
/// (e.g. L2TP ~1460) to avoid outer+inner WireGuard fragmentation.
pub(super) fn apply_warp_l2tp_mtu_cap(
    outbounds: &mut [Value],
    endpoints: &mut [Value],
    store: &RouterStoreData,
) {
    if store.settings.tun_mtu == 0 || store.settings.tun_mtu >= 1500 {
        return;
    }
    let cap = u64::from(store.settings.tun_mtu.saturating_sub(80).max(1280)).clamp(1280, 1420);
    let mut warp_tags: HashSet<String> = HashSet::new();
    for s in store.outbound_sources.iter().filter(|s| s.enabled) {
        if s.source_type == "warp" {
            warp_tags.insert(format!("warp-{}", s.id));
        } else if s.source_type == "warp_auto" {
            for node in &s.cached_nodes {
                if !node.tag.trim().is_empty() {
                    warp_tags.insert(node.tag.clone());
                }
            }
        }
    }
    if warp_tags.is_empty() {
        return;
    }
    for item in outbounds.iter_mut().chain(endpoints.iter_mut()) {
        let Some(obj) = item.as_object_mut() else {
            continue;
        };
        let Some(tag) = obj.get("tag").and_then(Value::as_str) else {
            continue;
        };
        if !warp_tags.contains(tag) {
            continue;
        }
        if let Some(cur) = obj.get("mtu").and_then(Value::as_u64)
            && cur > cap
        {
            obj.set_val("mtu", json!(cap));
        }
    }
}

/// Service and display-metadata keys that parsers keep on `cached_nodes`
/// entries (subscription JSON passthrough keeps the raw object) but the
/// tachyon-core outbound schema rejects as unknown fields. Legacy pool files
/// additionally carry `__tachyon_*` internal markers, matched by prefix below.
pub(super) const OUTBOUND_SERVICE_FIELDS: &[&str] =
    &["share_link", "remark", "remarks", "ps", "extra", "link"];

/// `name` / `id` are display metadata on regular outbounds but valid fields of
/// the tachyon-core endpoint schema, so endpoint-bound types keep them.
pub(super) const ENDPOINT_BOUND_OUTBOUND_TYPES: &[&str] =
    &["wireguard", "awg", "tailscale", "openvpn-client"];

/// Drop service/metadata fields the core schema does not know so the compiled
/// config always passes `tachyon-core check`.
pub(super) fn strip_outbound_service_fields(v: &mut Value) {
    let Some(obj) = v.as_object_mut() else {
        return;
    };
    obj.retain(|key, _| {
        !key.starts_with("__tachyon_") && !OUTBOUND_SERVICE_FIELDS.contains(&key.as_str())
    });
    let ty = obj.get("type").and_then(Value::as_str).unwrap_or("");
    if !ENDPOINT_BOUND_OUTBOUND_TYPES.contains(&ty) {
        obj.remove("name");
        obj.remove("id");
    }
}

/// Build outbound JSON objects for an `OutboundSource` and return `(tag, json, visible_in_selector)` tuples.
pub(crate) fn build_source_outbounds(src: &OutboundSource) -> Vec<(String, Value, bool)> {
    build_source_outbounds_inner(src)
        .into_iter()
        .map(|(tag, mut val, visible)| {
            strip_outbound_service_fields(&mut val);
            (tag, val, visible)
        })
        .collect()
}

pub(super) fn apply_wg_keepalive_and_awg_from_source(
    src: &OutboundSource,
    obj: &mut Map<String, Value>,
    emit_warp_defaults: bool,
    force_awg: bool,
    reserved_raw: &str,
) {
    let ka_trimmed = src.awg_keepalive.trim();
    if !ka_trimmed.is_empty()
        && ka_trimmed != "0"
        && let Some(ka_val) = parse_awg_int_or_range(ka_trimmed)
    {
        obj.insert("persistent_keepalive_interval".into(), ka_val);
    }

    let ver = src.awg_version.trim();
    let allow_v3 = ver == "3.0" || ver == "3.1" || ver.is_empty();
    let allow_v31 = ver == "3.1" || ver.is_empty();
    let hpk = src.awg_header_protection_key.trim();
    let has_hpk = allow_v3 && is_valid_non_zero_awg_hpk(hpk);
    let has_explicit_awg = !ver.is_empty()
        || src.awg_jc > 0
        || src.awg_jmin > 0
        || src.awg_jmax > 0
        || src.awg_s1 > 0
        || src.awg_s2 > 0
        || src.awg_s3 > 0
        || src.awg_s4 > 0
        || src.awg_itime > 0
        || has_hpk
        || (allow_v3 && !src.awg_content_padding_addition.trim().is_empty())
        || (allow_v31 && (src.awg_random_trailers || src.awg_disable_cookies))
        || [&src.awg_h1, &src.awg_h2, &src.awg_h3, &src.awg_h4]
            .iter()
            .any(|s| !s.trim().is_empty() && s.trim() != "0")
        || [
            &src.awg_i1,
            &src.awg_i2,
            &src.awg_i3,
            &src.awg_i4,
            &src.awg_i5,
            &src.awg_j1,
            &src.awg_j2,
            &src.awg_j3,
        ]
        .iter()
        .any(|s| !s.trim().is_empty() && s.trim() != "0")
        || (allow_v31
            && [
                &src.awg_rekey_after_time,
                &src.awg_rekey_timeout,
                &src.awg_reject_after_time,
                &src.awg_keepalive_timeout,
                &src.awg_max_handshake_attempts,
            ]
            .iter()
            .any(|s| !s.trim().is_empty() && s.trim() != "0"));

    if has_explicit_awg || force_awg {
        let (eff_jmin, eff_jmax) = normalize_awg_jmin_jmax(src.awg_jmin, src.awg_jmax);
        if src.awg_jc > 0 || eff_jmin > 0 || eff_jmax > 0 {
            obj.set_val("jc", json!(src.awg_jc));
            obj.set_val("jmin", json!(eff_jmin));
            obj.set_val("jmax", json!(eff_jmax));
        }
        if has_hpk {
            let s1 = if src.awg_s1 < 12 { 20 } else { src.awg_s1 };
            let s2 = if src.awg_s2 < 12 { 20 } else { src.awg_s2 };
            let s3 = if src.awg_s3 < 12 { 20 } else { src.awg_s3 };
            let s4 = if src.awg_s4 < 12 { 20 } else { src.awg_s4 };
            obj.set_val("s1", json!(s1));
            obj.set_val("s2", json!(s2));
            obj.set_val("s3", json!(s3));
            obj.set_val("s4", json!(s4));
        } else {
            if src.awg_s1 > 0 || src.awg_jc > 0 {
                obj.set_val("s1", json!(src.awg_s1));
            }
            if src.awg_s2 > 0 || src.awg_jc > 0 {
                obj.set_val("s2", json!(src.awg_s2));
            }
            if src.awg_s3 > 0 {
                obj.set_val("s3", json!(src.awg_s3));
            }
            if src.awg_s4 > 0 {
                obj.set_val("s4", json!(src.awg_s4));
            }
        }
        for (h_key, h_raw) in [
            ("h1", &src.awg_h1),
            ("h2", &src.awg_h2),
            ("h3", &src.awg_h3),
            ("h4", &src.awg_h4),
        ] {
            let trimmed = h_raw.trim();
            if !trimmed.is_empty()
                && trimmed != "0"
                && let Some(val) = parse_awg_h_value(trimmed)
            {
                obj.insert(h_key.into(), val);
            }
        }
        for (k, v) in [
            ("i1", &src.awg_i1),
            ("i2", &src.awg_i2),
            ("i3", &src.awg_i3),
            ("i4", &src.awg_i4),
            ("i5", &src.awg_i5),
            ("j1", &src.awg_j1),
            ("j2", &src.awg_j2),
            ("j3", &src.awg_j3),
        ] {
            if let Some(norm) = normalize_awg_tag_chain(v) {
                obj.insert(k.into(), json!(norm));
            }
        }
        if src.awg_itime > 0 {
            obj.set_val("itime", json!(src.awg_itime));
        }
        if allow_v3 {
            if has_hpk {
                obj.set_val("header_protection_key", json!(hpk));
            }
            let cpa = src.awg_content_padding_addition.trim();
            if !cpa.is_empty()
                && cpa != "0"
                && let Some(val) = parse_awg_int_or_range(cpa)
            {
                obj.insert("content_padding_addition".into(), val);
            }
        }
        if allow_v31 {
            if src.awg_random_trailers {
                obj.set_bool("random_trailers", true);
            }
            if src.awg_disable_cookies {
                obj.set_bool("disable_cookies", true);
            }
            for (r_key, r_raw) in [
                ("rekey_after_time", &src.awg_rekey_after_time),
                ("rekey_timeout", &src.awg_rekey_timeout),
                ("reject_after_time", &src.awg_reject_after_time),
                ("keepalive_timeout", &src.awg_keepalive_timeout),
                ("max_handshake_attempts", &src.awg_max_handshake_attempts),
            ] {
                let trimmed = r_raw.trim();
                if !trimmed.is_empty()
                    && trimmed != "0"
                    && let Some(val) = parse_awg_int_or_range(trimmed)
                {
                    obj.insert(r_key.into(), val);
                }
            }
        }
    } else if emit_warp_defaults {
        obj.set_val("jc", json!(4));
        obj.set_val("jmin", json!(40));
        obj.set_val("jmax", json!(70));
        obj.set_val("s1", json!(0));
        obj.set_val("s2", json!(0));
        obj.set_val("h1", json!(1));
        obj.set_val("h2", json!(2));
        obj.set_val("h3", json!(3));
        obj.set_val("h4", json!(4));
    }

    if !obj.contains_key("header_protection_key")
        && wg_h1_allows_reserved(obj.get("h1"))
        && let Some(bytes) = parse_wg_reserved(reserved_raw)
    {
        obj.set_val("reserved", json!(bytes));
    }
}

pub(super) fn build_source_outbounds_inner(src: &OutboundSource) -> Vec<(String, Value, bool)> {
    let mut raw_out: Vec<(String, Value)> = Vec::new();
    if !src.enabled {
        return Vec::new();
    }
    let out = &mut raw_out;
    match src.source_type.as_str() {
        "desync" => {
            let tag = format!("desync-{}", src.id);
            let val = build_desync_outbound_json(
                &tag,
                &DesyncParams {
                    opts: &src.desync_opts,
                    preset: &src.desync_preset,
                    mode: &src.desync_mode,
                    auto_tune: src.desync_auto_tune,
                    fooling: &src.desync_fooling,
                    split_pos: &src.desync_split_pos,
                    fake_ttl: src.desync_ttl,
                    fake_sni: &src.desync_fake_sni,
                    sni_pool: &src.desync_sni_pool,
                    repeats: src.desync_repeats,
                    split_delay_ms: src.desync_split_delay_ms as u32,
                    tlsrec_first: src.desync_tlsrec_first,
                    seqovl: src.desync_seqovl,
                    syndata: src.desync_syndata,
                    wsize: src.desync_wsize as u32,
                    wscale: src.desync_wscale,
                    host_fake: src.desync_host_fake,
                    fake_payload: &src.desync_fake_payload,
                    fake_tls: &src.desync_fake_tls,
                    ipfrag: src.desync_ipfrag,
                    udp_fake: src.desync_quic_fake,
                    udp_repeats: src.desync_udp_repeats,
                    udp_fake_ttl: src.desync_udp_fake_ttl,
                    udp_fake_payload: &src.desync_udp_fake_payload,
                    udp_out_range: &src.desync_udp_out_range,
                    udp_keep_socket: &src.desync_udp_keep_socket,
                    udplen: src.desync_udplen,
                },
                true,
            );
            out.push((tag, val));
        }
        "wireguard" | "awg" => {
            if src.wg_endpoint.trim().is_empty()
                && src.wg_private_key.trim().is_empty()
                && src.wg_peer_public_key.trim().is_empty()
            {
                return Vec::new();
            }
            let tag = format!("wg-{}", src.id);
            let (host, port) = split_host_port(&src.wg_endpoint, 51820)
                .unwrap_or_else(|| ("127.0.0.1".to_string(), 51820));
            let mut obj = json_obj_typed("wireguard", &tag);
            obj.set_val("server", json!(host));
            obj.set_val("server_port", json!(port));
            obj.set_val("private_key", json!(src.wg_private_key));
            obj.set_val("peer_public_key", json!(src.wg_peer_public_key));
            if !src.wg_preshared_key.trim().is_empty() {
                obj.set_val("pre_shared_key", json!(src.wg_preshared_key.trim()));
            }
            let local_addrs = normalize_wg_local_addresses(
                std::slice::from_ref(&src.wg_local_address),
                "10.8.0.2/32",
            );
            obj.set_val("local_address", json!(local_addrs));
            let reserved_raw = if !src.wg_reserved.trim().is_empty() {
                &src.wg_reserved
            } else {
                &src.warp_reserved
            };
            if src.wg_mtu > 0 {
                obj.set_val("mtu", json!(src.wg_mtu));
            }
            if !src.server_ports.is_empty() {
                obj.set_val("server_ports", json!(src.server_ports));
            }
            if !src.hop_interval.is_empty() {
                obj.set_val("hop_interval", json!(src.hop_interval));
            }
            apply_wg_keepalive_and_awg_from_source(
                src,
                &mut obj,
                false,
                src.source_type.eq_ignore_ascii_case("awg"),
                reserved_raw,
            );
            out.push((tag, Value::Object(obj)));
        }
        "amnezia_config" => {
            let mut parsed_any = false;
            for node in &src.cached_nodes {
                let tag = node.tag.clone();
                let val = node.outbound_json.clone();
                if val.get("type").and_then(Value::as_str) == Some("wireguard") {
                    let server = val
                        .get("server")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase();
                    let port = val.get("server_port").and_then(Value::as_u64).unwrap_or(0);
                    let priv_key = val
                        .get("private_key")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let peer_pub = val
                        .get("peer_public_key")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let dup = !server.is_empty()
                        && !priv_key.is_empty()
                        && out.iter().any(|(_, existing)| {
                            existing.get("type").and_then(Value::as_str) == Some("wireguard")
                                && existing
                                    .get("server")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .trim()
                                    .to_ascii_lowercase()
                                    == server
                                && existing
                                    .get("server_port")
                                    .and_then(Value::as_u64)
                                    .unwrap_or(0)
                                    == port
                                && existing
                                    .get("private_key")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .trim()
                                    == priv_key
                                && existing
                                    .get("peer_public_key")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .trim()
                                    == peer_pub
                        });
                    if dup {
                        continue;
                    }
                }
                parsed_any = true;
                out.push((tag, val));
            }
            if !parsed_any && !src.wg_private_key.is_empty() {
                let tag = format!("awg-{}", src.id);
                let (host, port) = split_host_port(&src.wg_endpoint, 51820)
                    .unwrap_or_else(|| ("127.0.0.1".to_string(), 51820));
                let local_addrs = normalize_wg_local_addresses(
                    std::slice::from_ref(&src.wg_local_address),
                    "10.8.0.2/32",
                );
                let mut obj = json_obj_typed("wireguard", &tag);
                obj.set_val("server", json!(host));
                obj.set_val("server_port", json!(port));
                obj.set_val("private_key", json!(src.wg_private_key));
                obj.set_val("peer_public_key", json!(src.wg_peer_public_key));
                obj.set_val("local_address", json!(local_addrs));
                apply_wg_keepalive_and_awg_from_source(
                    src,
                    &mut obj,
                    false,
                    false,
                    &src.wg_reserved,
                );
                out.push((tag, Value::Object(obj)));
            }
        }
        "warp" => {
            let tag = format!("warp-{}", src.id);
            let server = if src.warp_server.trim().is_empty() {
                "engage.cloudflareclient.com"
            } else {
                src.warp_server.trim()
            };
            let port = if src.warp_server_port > 0 {
                src.warp_server_port
            } else {
                2408
            };
            let priv_key = if !src.warp_private_key.is_empty() {
                &src.warp_private_key
            } else {
                &src.wg_private_key
            };
            let pub_key = if !src.warp_peer_public_key.is_empty() {
                src.warp_peer_public_key.as_str()
            } else if !src.wg_peer_public_key.is_empty() {
                src.wg_peer_public_key.as_str()
            } else {
                "bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo="
            };
            let local_addrs = if !src.warp_local_address.trim().is_empty() {
                let mut cand = vec![src.warp_local_address.clone()];
                if !src.warp_local_address.contains(':') && !src.warp_ipv6.trim().is_empty() {
                    cand.push(src.warp_ipv6.clone());
                }
                normalize_wg_local_addresses(&cand, "172.16.0.2/32")
            } else if !src.warp_ipv4.trim().is_empty() || !src.warp_ipv6.trim().is_empty() {
                normalize_wg_local_addresses(
                    &[src.warp_ipv4.clone(), src.warp_ipv6.clone()],
                    "172.16.0.2/32",
                )
            } else {
                normalize_wg_local_addresses(
                    std::slice::from_ref(&src.wg_local_address),
                    "172.16.0.2/32",
                )
            };
            let mut obj = json_obj_typed("wireguard", &tag);
            obj.set_val("server", json!(server));
            obj.set_val("server_port", json!(port));
            obj.set_val("private_key", json!(priv_key));
            obj.set_val("peer_public_key", json!(pub_key));
            obj.set_val("local_address", json!(local_addrs));
            let raw_warp_mtu = if src.warp_mtu > 0 {
                src.warp_mtu
            } else if src.wg_mtu > 0 {
                src.wg_mtu
            } else {
                1280
            };
            obj.set_val("mtu", json!(raw_warp_mtu.clamp(1280, 1420)));
            let reserved_raw = if !src.warp_reserved.trim().is_empty() {
                &src.warp_reserved
            } else {
                &src.wg_reserved
            };
            apply_wg_keepalive_and_awg_from_source(src, &mut obj, true, false, reserved_raw);
            out.push((tag, Value::Object(obj)));
        }
        "warp_auto" => {
            let max_slots = usize::from(if src.warp_auto_count == 0 {
                3
            } else {
                src.warp_auto_count.clamp(1, 16)
            });
            for node in src.cached_nodes.iter().take(max_slots) {
                if node.tag.trim().is_empty() || !node.outbound_json.is_object() {
                    continue;
                }
                let mut val = node.outbound_json.clone();
                if let Some(obj) = val.as_object_mut() {
                    obj.set_val("tag", json!(node.tag));
                    #[cfg(feature = "warp-auto")]
                    crate::warp_auto::apply_runtime_transport_overrides(src, &node.protocol, obj);
                }
                out.push((node.tag.clone(), val));
            }
        }
        "wdtt" | "csqtt" => {
            let uri_overrides = WdttUriOverrides {
                workers: src.csqtt_workers,
                mtu: src.csqtt_mtu,
                device_id: &src.csqtt_device_id,
                obfs: &src.csqtt_obfs,
                hashes: &src.csqtt_hashes,
                vk_auth_mode: &src.csqtt_vk_auth_mode,
                vk_cookie: &src.csqtt_vk_cookie,
                vk_client_ids: &src.csqtt_vk_client_ids,
                turn_server: &src.csqtt_turn_server,
                turn_urls: &src.csqtt_turn_urls,
                turn_username: &src.csqtt_turn_username,
                turn_password: &src.csqtt_turn_password,
                turn_transport: &src.csqtt_turn_transport,
            };
            for node in &src.cached_nodes {
                if passes_source_filters(src, &node.tag, &node.country, &node.protocol)
                    && !out.iter().any(|(t, _)| t == &node.tag)
                {
                    let mut val = node.outbound_json.clone();
                    if let Some(obj) = val.as_object_mut()
                        && obj.get("type").and_then(Value::as_str) == Some("wdtt")
                    {
                        apply_wdtt_uri_overrides(obj, &uri_overrides);
                    }
                    out.push((node.tag.clone(), val));
                }
            }
            if out.is_empty() {
                let tag = format!("wdtt-{}", src.id);
                let direct_server = if !src.csqtt_server.trim().is_empty() {
                    src.csqtt_server.trim()
                } else {
                    src.server.trim()
                };
                if !direct_server.is_empty() {
                    let server_port = if src.csqtt_server_port > 0 {
                        src.csqtt_server_port
                    } else {
                        src.server_port
                    };
                    let password = if !src.csqtt_password.is_empty() {
                        src.csqtt_password.as_str()
                    } else {
                        src.password.as_str()
                    };
                    let params = WdttParams {
                        server: direct_server,
                        server_port,
                        password,
                        mode: &src.csqtt_mode,
                        obfs: &src.csqtt_obfs,
                        raw_port: src.csqtt_raw_port,
                        wg_port: src.csqtt_wg_port,
                        local_port: src.csqtt_local_port,
                        hashes: &src.csqtt_hashes,
                        vk_auth_mode: &src.csqtt_vk_auth_mode,
                        vk_cookie: &src.csqtt_vk_cookie,
                        vk_client_ids: &src.csqtt_vk_client_ids,
                        turn_server: &src.csqtt_turn_server,
                        turn_urls: &src.csqtt_turn_urls,
                        turn_username: &src.csqtt_turn_username,
                        turn_password: &src.csqtt_turn_password,
                        turn_transport: &src.csqtt_turn_transport,
                        workers: src.csqtt_workers,
                        device_id: &src.csqtt_device_id,
                        mtu: src.csqtt_mtu,
                        chunk1: src.csqtt_chunk1,
                        wg_private_key: &src.csqtt_wg_private_key,
                        wg_peer_public_key: &src.csqtt_wg_peer_public_key,
                        wg_address: &src.csqtt_wg_address,
                    };
                    if let Some(val) = build_wdtt_outbound_value(&tag, &params) {
                        out.push((tag, val));
                    }
                }
            }
        }
        "fptn" => {
            let sni_val = if !src.fptn_sni.trim().is_empty() {
                src.fptn_sni.trim()
            } else {
                src.sni.trim()
            };
            let bypass_val = normalize_fptn_bypass_method(&src.fptn_bypass_method);
            let pref_val = src.fptn_preferred_server.trim();
            let pref_lc = pref_val.to_ascii_lowercase();

            let mut cached: Vec<&ParsedProxyNode> = src.cached_nodes.iter().collect();
            if !pref_lc.is_empty() {
                cached.sort_by_key(|n| {
                    let tag_lc = n.tag.to_ascii_lowercase();
                    let srv_lc = n.server.to_ascii_lowercase();
                    if tag_lc == pref_lc
                        || tag_lc.ends_with(&format!("/{pref_lc}"))
                        || srv_lc == pref_lc
                    {
                        0usize
                    } else {
                        1usize
                    }
                });
            }
            for node in cached {
                if !passes_source_filters(src, &node.tag, &node.country, &node.protocol) {
                    continue;
                }
                let mut val = node.outbound_json.clone();
                if let Some(obj) = val.as_object_mut()
                    && obj.get("type").and_then(Value::as_str) == Some("fptn")
                {
                    if !sni_val.is_empty() {
                        obj.set_val("sni", json!(sni_val));
                    }
                    if !bypass_val.is_empty() {
                        obj.set_val("bypass_method", json!(bypass_val));
                    }
                }
                if !out.iter().any(|(t, _)| t == &node.tag) {
                    out.push((node.tag.clone(), val));
                }
            }
            if out.is_empty() {
                if !src.fptn_access_token.trim().is_empty() {
                    let expanded = expand_fptn_token_outbounds(
                        &format!("fptn-{}", src.id),
                        &src.fptn_access_token,
                        sni_val,
                        &bypass_val,
                        pref_val,
                    );
                    for (tag, val) in expanded {
                        if !out.iter().any(|(t, _)| t == &tag) {
                            out.push((tag, val));
                        }
                    }
                }
                for (idx, link) in src.proxy_links.iter().enumerate() {
                    let expanded = expand_fptn_token_outbounds(
                        &format!("fptn-{}-{idx}", src.id),
                        link,
                        sni_val,
                        &bypass_val,
                        pref_val,
                    );
                    for (tag, val) in expanded {
                        if !out.iter().any(|(t, _)| t == &tag) {
                            out.push((tag, val));
                        }
                    }
                }
            }
            if out.is_empty() {
                let mut push_raw_token = |tag: String, raw_tok: &str| {
                    if let Some(tok) = normalize_fptn_token_input(raw_tok).or_else(|| {
                        (!raw_tok.trim().is_empty()).then(|| raw_tok.trim().to_string())
                    }) {
                        let mut obj = json_obj_typed("fptn", &tag);
                        obj.set_val("token", json!(tok));
                        if !sni_val.is_empty() {
                            obj.set_val("sni", json!(sni_val));
                        }
                        if !bypass_val.is_empty() {
                            obj.set_val("bypass_method", json!(bypass_val));
                        }
                        if !out.iter().any(|(t, _)| t == &tag) {
                            out.push((tag, Value::Object(obj)));
                        }
                    }
                };
                if !src.fptn_access_token.trim().is_empty() {
                    push_raw_token(format!("fptn-{}", src.id), &src.fptn_access_token);
                }
                for (idx, link) in src.proxy_links.iter().enumerate() {
                    if !link.trim().is_empty() {
                        push_raw_token(format!("fptn-{}-{idx}", src.id), link);
                    }
                }
            }
        }
        "tailscale" => {
            let tag = format!("tailscale-{}", src.id);
            if src.is_native_tailscale() {
                let bind_iface = if !src.bind_interface.trim().is_empty() {
                    src.bind_interface.trim()
                } else if !src.interface_name.trim().is_empty() {
                    src.interface_name.trim()
                } else {
                    "tailscale0"
                };
                out.push((
                    tag.clone(),
                    json!({
                        "type": "direct",
                        "tag": tag,
                        "bind_interface": bind_iface,
                    }),
                ));
            } else {
                let ep = build_tailscale_endpoint_json(
                    &tag,
                    &tag,
                    false,
                    &TailscaleEndpointParams::from_source(src),
                );
                out.push((tag, ep));
            }
        }
        "mtproto" => {
            let tag = format!("mtproto-{}", src.id);
            let mut obj = json_obj_typed("mtproto", &tag.clone());
            if src.mtproto_telegram_ws {
                obj.set_str("mode", "telegram-ws");
                if !src.server.trim().is_empty() {
                    obj.set_val("server", json!(src.server.trim()));
                }
                if src.server_port > 0 {
                    obj.set_val("server_port", json!(src.server_port));
                }
                let ws_path = src.mtproto_ws_path.trim();
                if !ws_path.is_empty() {
                    obj.set_val("ws_path", json!(ws_path));
                }
                let ws_fb = src.mtproto_ws_fallback.trim().to_ascii_lowercase();
                if matches!(ws_fb.as_str(), "direct" | "reject" | "none") {
                    obj.set_val("ws_fallback", json!(ws_fb));
                }
                if !src.mtproto_ws_dc_ips.trim().is_empty() {
                    let mut dc_map = Map::new();
                    for part in src.mtproto_ws_dc_ips.split([',', ';', '\n']) {
                        let trimmed = part.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        if let Some((dc_raw, ip_raw)) =
                            trimmed.split_once('=').or_else(|| trimmed.split_once(':'))
                        {
                            let dc_clean = dc_raw.trim().trim_start_matches(|c: char| {
                                c.eq_ignore_ascii_case(&'d') || c.eq_ignore_ascii_case(&'c')
                            });
                            let ip_clean = ip_raw.trim();
                            if let Ok(dc_num) = dc_clean.parse::<u16>()
                                && (1..=5).contains(&dc_num)
                                && !ip_clean.is_empty()
                            {
                                dc_map.insert(dc_num.to_string(), json!(ip_clean));
                            }
                        }
                    }
                    if !dc_map.is_empty() {
                        obj.insert("dc_ips".into(), Value::Object(dc_map));
                    }
                }
            } else {
                obj.set_str("mode", "mtproto");
                if !src.server.trim().is_empty() {
                    obj.set_val("server", json!(src.server.trim()));
                    obj.insert(
                        "server_port".into(),
                        json!(if src.server_port > 0 {
                            src.server_port
                        } else {
                            443
                        }),
                    );
                }
                let raw_secret = if !src.password.trim().is_empty() {
                    src.password.trim()
                } else {
                    src.uuid.trim()
                };
                if !raw_secret.is_empty() {
                    obj.set_val("secret", json!(raw_secret));
                }
                if !src.mtproto_transport.trim().is_empty() {
                    obj.set_val("transport", json!(src.mtproto_transport.trim()));
                }
                if !src.sni.trim().is_empty() {
                    obj.set_val("faketls_domain", json!(src.sni.trim()));
                }
                let _ = sanitize_mtproto_outbound_obj(&mut obj);
            }
            out.push((tag, Value::Object(obj)));
        }
        "vless" | "vmess" | "trojan" | "shadowsocks" | "ss" | "hysteria2" | "tuic" | "socks"
        | "http" | "direct"
            if !src.server.trim().is_empty() || src.source_type == "direct" =>
        {
            let tag = format!("{}-{}", src.source_type, src.id);
            let proto = if src.source_type == "ss" {
                "shadowsocks"
            } else {
                src.source_type.as_str()
            };
            let mut obj = Map::new();
            obj.set_val("type", json!(proto));
            obj.set_val("tag", json!(tag));
            if !src.server.trim().is_empty() {
                obj.set_val("server", json!(src.server.trim()));
            }
            if src.server_port > 0 {
                obj.set_val("server_port", json!(src.server_port));
            }
            if !src.uuid.is_empty() {
                obj.set_val("uuid", json!(src.uuid));
            }
            if !src.username.is_empty() {
                obj.set_val("username", json!(src.username));
            }
            if !src.password.is_empty() {
                obj.set_val("password", json!(src.password));
            }
            if !src.method.is_empty() && proto == "shadowsocks" {
                obj.set_val("method", json!(src.method));
            }
            if proto == "shadowsocks" && !src.plugin.trim().is_empty() {
                obj.set_val("plugin", json!(src.plugin.trim()));
                if !src.plugin_opts.trim().is_empty() {
                    obj.set_val("plugin_opts", json!(src.plugin_opts.trim()));
                }
            }
            if !src.flow.is_empty() && src.flow != "none" && proto == "vless" {
                obj.set_val("flow", json!(src.flow));
            }
            let eff_sni = if !src.sni.trim().is_empty() {
                src.sni.trim()
            } else {
                src.tls_sni.trim()
            };
            if !eff_sni.is_empty()
                || !src.reality_public_key.is_empty()
                || matches!(proto, "hysteria2" | "tuic" | "trojan")
            {
                let mut tls = Map::new();
                tls.set_bool("enabled", true);
                tls.insert(
                    "server_name".into(),
                    json!(if eff_sni.is_empty() {
                        &src.server
                    } else {
                        eff_sni
                    }),
                );
                if src.tls_insecure || src.insecure {
                    tls.set_bool("insecure", true);
                }
                if !src.reality_public_key.is_empty() {
                    tls.insert(
                        "reality".into(),
                        json!({
                            "enabled": true,
                            "public_key": src.reality_public_key,
                            "short_id": src.reality_short_id
                        }),
                    );
                }
                obj.insert("tls".into(), Value::Object(tls));
            }
            let tr_lc = src.transport.trim().to_ascii_lowercase();
            if !tr_lc.is_empty() && tr_lc != "tcp" {
                let mut tr = Map::new();
                if matches!(tr_lc.as_str(), "kcp" | "mkcp") {
                    tr.set_str("type", "kcp");
                    apply_kcp_transport_fields(
                        &mut tr,
                        KcpSourceFields {
                            header_type: &src.kcp_header_type,
                            seed: &src.kcp_seed,
                            domain: &src.transport_host,
                            mtu: src.kcp_mtu,
                            tti: src.kcp_tti,
                            uplink_capacity: src.kcp_uplink_capacity,
                            downlink_capacity: src.kcp_downlink_capacity,
                            congestion: src.kcp_congestion,
                            read_buffer_size: src.kcp_read_buffer_size,
                            write_buffer_size: src.kcp_write_buffer_size,
                            raw: src.kcp_raw,
                        },
                    );
                } else if tr_lc == "quic" {
                    tr.set_str("type", "quic");
                } else {
                    tr.set_val("type", json!(src.transport));
                    if !src.transport_path.is_empty() {
                        let key = if src.transport == "grpc" {
                            "service_name"
                        } else {
                            "path"
                        };
                        tr.insert(key.into(), json!(src.transport_path));
                    }
                    if !src.transport_host.is_empty() && src.transport == "ws" {
                        tr.set_val("headers", json!({"Host": src.transport_host}));
                    }
                }
                obj.insert("transport".into(), Value::Object(tr));
            }
            out.push((tag, Value::Object(obj)));
        }
        "tor" => {
            let tag = format!("tor-{}", src.id);
            let host = if src.server.trim().is_empty() {
                "127.0.0.1"
            } else {
                src.server.trim()
            };
            let port = if src.tor_socks_port > 0 {
                src.tor_socks_port
            } else if src.server_port > 0 {
                src.server_port
            } else {
                9050
            };
            out.push((
                tag.clone(),
                json!({
                    "type": "socks",
                    "tag": tag,
                    "server": host,
                    "server_port": port,
                    "version": "5",
                }),
            ));
        }
        "masque" if !src.masque_configs.is_empty() => {
            let mut used_tags: HashSet<String> = HashSet::new();
            for (idx, raw) in src.masque_configs.iter().enumerate() {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Some((base_tag, mut val)) =
                    build_masque_config_entry_outbound(src, trimmed, idx)
                {
                    let tag = make_unique_tag(&base_tag, &mut used_tags);
                    if let Some(obj) = val.as_object_mut() {
                        obj.set_val("tag", json!(tag));
                    }
                    out.push((tag, val));
                }
            }
        }
        "openvpn" if !src.server.trim().is_empty() || !src.openvpn_config.trim().is_empty() => {
            if let Some(pair) = build_openvpn_client_endpoint(src) {
                out.push(pair);
            }
        }
        "anytls" | "naive" | "mieru" | "snell" | "masque" | "openconnect" | "shadowtls"
        | "trusttunnel" | "tewfai"
            if !src.server.trim().is_empty() =>
        {
            let st = src.source_type.as_str();
            if st == "mieru" && src.server_port == 0 && src.server_ports.is_empty() {
                return Vec::new();
            }
            let srv_trimmed = src.server.trim();
            let tag = format!("{}-{}", src.source_type, src.id);
            let mut obj = Map::new();
            obj.set_val("type", json!(st));
            obj.set_val("tag", json!(tag));
            if !srv_trimmed.is_empty() {
                obj.set_val("server", json!(srv_trimmed));
            }
            let eff_port: Option<u16> = if st == "mieru" || st == "tor" {
                (src.server_port > 0).then_some(src.server_port)
            } else if st == "snell" {
                Some(if src.server_port > 0 {
                    src.server_port
                } else {
                    8388
                })
            } else {
                Some(if src.server_port > 0 {
                    src.server_port
                } else {
                    443
                })
            };
            if let Some(p) = eff_port {
                obj.set_val("server_port", json!(p));
            }
            if !src.username.is_empty()
                && matches!(
                    st,
                    "naive" | "mieru" | "trusttunnel" | "openconnect" | "openvpn"
                )
            {
                obj.set_val("username", json!(src.username));
            }
            if st == "snell" {
                let psk_val = if !src.psk.is_empty() {
                    &src.psk
                } else {
                    &src.password
                };
                if !psk_val.is_empty() {
                    obj.set_val("psk", json!(psk_val));
                }
            } else if st == "masque" {
                if !src.password.is_empty() {
                    obj.set_val("auth_token", json!(src.password));
                }
            } else if !src.password.is_empty() {
                obj.set_val("password", json!(src.password));
            } else if !src.psk.is_empty() {
                obj.set_val("psk", json!(src.psk));
            }
            let effective_uuid = if !src.uuid.is_empty() {
                src.uuid.as_str()
            } else if st == "tewfai" && !src.username.is_empty() {
                src.username.as_str()
            } else {
                ""
            };
            if !effective_uuid.is_empty() {
                obj.set_val("uuid", json!(effective_uuid));
            }

            let sni_or_server = if !src.sni.trim().is_empty() {
                src.sni.trim()
            } else if !src.tls_sni.trim().is_empty() {
                src.tls_sni.trim()
            } else {
                srv_trimmed
            };

            match st {
                "mieru" => {
                    let tr = src.mieru_transport.trim();
                    let tr_norm = if tr.eq_ignore_ascii_case("UDP") {
                        "UDP"
                    } else {
                        "TCP"
                    };
                    obj.set_val("transport", json!(tr_norm));
                    if !src.server_ports.is_empty() {
                        obj.set_val("server_ports", json!(src.server_ports));
                    }
                    if !src.mieru_multiplexing.trim().is_empty() {
                        obj.set_val("multiplexing", json!(src.mieru_multiplexing.trim()));
                    }
                    if !src.mieru_handshake_mode.trim().is_empty() {
                        obj.insert(
                            "handshake_mode".into(),
                            json!(src.mieru_handshake_mode.trim()),
                        );
                    }
                    if !src.mieru_traffic_pattern.trim().is_empty() {
                        obj.insert(
                            "traffic_pattern".into(),
                            json!(src.mieru_traffic_pattern.trim()),
                        );
                    }
                }
                "anytls" => {
                    if src.anytls_min_idle_session > 0 {
                        obj.insert(
                            "min_idle_session".into(),
                            json!(src.anytls_min_idle_session),
                        );
                    }
                    if !src.anytls_idle_session_check_interval.trim().is_empty() {
                        obj.insert(
                            "idle_session_check_interval".into(),
                            json!(src.anytls_idle_session_check_interval.trim()),
                        );
                    }
                    if !src.anytls_idle_session_timeout.trim().is_empty() {
                        obj.insert(
                            "idle_session_timeout".into(),
                            json!(src.anytls_idle_session_timeout.trim()),
                        );
                    }
                    let mut tls = json!({
                        "enabled": true,
                        "server_name": sni_or_server,
                        "insecure": src.tls_insecure
                    });
                    if !src.anytls_alpn.is_empty() {
                        tls.set_val("alpn", json!(src.anytls_alpn));
                    }
                    obj.insert("tls".into(), tls);
                }
                "naive" => {
                    if src.naive_quic {
                        obj.set_bool("quic", true);
                    }
                    if !src.naive_quic_congestion_control.trim().is_empty() {
                        obj.insert(
                            "quic_congestion_control".into(),
                            json!(src.naive_quic_congestion_control.trim()),
                        );
                    }
                    if src.naive_insecure_concurrency > 0 {
                        obj.insert(
                            "insecure_concurrency".into(),
                            json!(src.naive_insecure_concurrency),
                        );
                    }
                    if src.naive_udp_over_tcp {
                        obj.set_bool("udp_over_tcp", true);
                    }
                    let raw_hdrs = src.naive_extra_headers.trim();
                    if !raw_hdrs.is_empty() {
                        if raw_hdrs.starts_with('{')
                            && let Ok(Value::Object(hdrs_map)) =
                                serde_json::from_str::<Value>(raw_hdrs)
                        {
                            obj.insert("extra_headers".into(), Value::Object(hdrs_map));
                        } else {
                            let mut hdrs_map = Map::new();
                            for line in raw_hdrs.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    let kt = k.trim();
                                    if !kt.is_empty() {
                                        hdrs_map.insert(kt.to_string(), json!(v.trim()));
                                    }
                                }
                            }
                            if !hdrs_map.is_empty() {
                                obj.insert("extra_headers".into(), Value::Object(hdrs_map));
                            }
                        }
                    }
                    let mut tls = json!({
                        "enabled": true,
                        "server_name": sni_or_server
                    });
                    if src.tls_insecure {
                        tls.set_bool("insecure", true);
                    }
                    obj.insert("tls".into(), tls);
                }
                "trusttunnel" => {
                    if src.trusttunnel_quic {
                        obj.set_bool("quic", true);
                    }
                    if src.trusttunnel_health_check {
                        obj.set_bool("health_check", true);
                    }
                    obj.insert(
                        "tls".into(),
                        json!({
                            "enabled": true,
                            "server_name": sni_or_server,
                            "insecure": src.tls_insecure
                        }),
                    );
                }
                "tewfai" => {
                    let mut tr_list: Vec<String> = Vec::new();
                    for tok in src
                        .tewfai_transport
                        .split(|c: char| c == ',' || c.is_whitespace())
                    {
                        let norm = match tok.trim().to_ascii_lowercase().as_str() {
                            "raw_tls" | "h2" | "ws" | "tcp" => "tcp",
                            "h3_stream" | "h3_datagram" | "quic" => "quic",
                            _ => continue,
                        };
                        if !tr_list.iter().any(|x| x == norm) {
                            tr_list.push(norm.to_string());
                        }
                    }
                    if !tr_list.is_empty() {
                        obj.set_val("transport", json!(tr_list));
                    }
                    if !src.tewfai_inner_cipher.trim().is_empty() {
                        obj.set_val("inner_cipher", json!(src.tewfai_inner_cipher.trim()));
                    }
                    if !src.tewfai_morph_profile.trim().is_empty() {
                        obj.insert(
                            "morph_profile".into(),
                            json!(src.tewfai_morph_profile.trim()),
                        );
                    }
                    if src.tewfai_desync_enabled {
                        obj.set_bool("desync", true);
                    }
                    obj.insert(
                        "tls".into(),
                        json!({
                            "enabled": true,
                            "server_name": sni_or_server,
                            "insecure": src.tls_insecure
                        }),
                    );
                }
                "snell" => {
                    let ver = if (4..=6).contains(&src.snell_version) {
                        src.snell_version
                    } else {
                        4
                    };
                    obj.set_val("version", json!(ver));
                    if ver != 6 {
                        let obfs = src.snell_obfs.trim();
                        if !obfs.is_empty() && !obfs.eq_ignore_ascii_case("none") {
                            let mut obfs_obj = json!({ "type": obfs });
                            if !src.snell_obfs_host.trim().is_empty() {
                                obfs_obj.set_val("host", json!(src.snell_obfs_host.trim()));
                            }
                            obj.insert("obfs".into(), obfs_obj);
                        }
                        if src.snell_uot {
                            obj.set_bool("udp_over_tcp", true);
                        }
                    }
                }
                "shadowtls" => {
                    obj.insert(
                        "version".into(),
                        json!(if src.shadowtls_version > 0 {
                            src.shadowtls_version
                        } else {
                            3
                        }),
                    );
                    let mut tls = json!({
                        "enabled": true,
                        "server_name": sni_or_server
                    });
                    if src.tls_insecure {
                        tls.set_bool("insecure", true);
                    }
                    obj.insert("tls".into(), tls);
                }
                "masque" => {
                    let profile = if src.masque_profile.trim().eq_ignore_ascii_case("standard") {
                        "standard"
                    } else {
                        "cloudflare"
                    };
                    obj.set_val("profile", json!(profile));
                    let priv_key = if !src.masque_private_key.trim().is_empty() {
                        normalize_masque_key_b64(&src.masque_private_key)
                    } else if !src.wg_private_key.trim().is_empty() {
                        normalize_masque_key_b64(&src.wg_private_key)
                    } else {
                        normalize_masque_key_b64(&src.warp_private_key)
                    };
                    if !priv_key.is_empty() {
                        obj.set_val("private_key", json!(priv_key));
                    }
                    let pub_key = normalize_masque_key_b64(&src.masque_public_key);
                    if !pub_key.is_empty() {
                        obj.set_val("public_key", json!(pub_key));
                    }
                    if !src.masque_local_address.trim().is_empty() {
                        obj.set_val("ip", json!(src.masque_local_address.trim()));
                    }
                    if !src.masque_ipv6.trim().is_empty() {
                        obj.set_val("ipv6", json!(src.masque_ipv6.trim()));
                    }
                    if !src.masque_uri.trim().is_empty() {
                        obj.set_val("uri", json!(src.masque_uri.trim()));
                    }
                    if src.masque_mtu > 0 {
                        obj.set_val("mtu", json!(src.masque_mtu));
                    }
                    if let Some(vhttp) =
                        normalize_masque_vhttp(&src.masque_vhttp_mode, src.masque_vhttp)
                    {
                        obj.set_val("vhttp", json!(vhttp));
                    }
                    let explicit_sni = if !src.masque_sni.trim().is_empty() {
                        src.masque_sni.trim()
                    } else if !src.sni.trim().is_empty() {
                        src.sni.trim()
                    } else {
                        src.tls_sni.trim()
                    };
                    if !explicit_sni.is_empty() || src.tls_insecure {
                        let mut tls = json!({ "enabled": true });
                        if !explicit_sni.is_empty() {
                            tls.set_val("server_name", json!(explicit_sni));
                        }
                        if src.tls_insecure {
                            tls.set_bool("insecure", true);
                        }
                        obj.insert("tls".into(), tls);
                    }
                }
                "openconnect" => {
                    let flavor = normalize_openconnect_flavor(&src.openconnect_protocol);
                    obj.set_val("flavor", json!(flavor));
                    if src.openconnect_hip_report {
                        obj.set_bool("hip_report", true);
                    }
                    if !src.openconnect_authgroup.trim().is_empty() {
                        obj.set_val("authgroup", json!(src.openconnect_authgroup.trim()));
                    }
                    if !src.openconnect_servercert.trim().is_empty() {
                        obj.insert(
                            "server_cert_pin".into(),
                            json!(src.openconnect_servercert.trim()),
                        );
                    }
                    obj.set_val("dtls", json!(!src.openconnect_no_dtls));
                    obj.insert(
                        "tls".into(),
                        json!({
                            "enabled": true,
                            "server_name": sni_or_server,
                            "insecure": src.tls_insecure
                        }),
                    );
                }
                _ => {
                    let fallback_sni = if !src.sni.trim().is_empty() {
                        src.sni.trim()
                    } else {
                        src.tls_sni.trim()
                    };
                    if !fallback_sni.is_empty() {
                        obj.insert(
                            "tls".into(),
                            json!({
                                "enabled": true,
                                "server_name": fallback_sni,
                                "insecure": src.tls_insecure
                            }),
                        );
                    }
                }
            }
            out.push((tag, Value::Object(obj)));
        }
        "interface" if !src.interface_name.trim().is_empty() => {
            let tag = format!("iface-{}", src.id);
            out.push((
                tag.clone(),
                json!({
                    "type": "direct",
                    "tag": tag,
                    "bind_interface": src.interface_name.trim(),
                }),
            ));
        }
        "custom_json" | "outbound_json" | "json" => {
            let mut raw_entries: Vec<&str> = src
                .outbound_jsons
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            let custom_trimmed = src.custom_json.trim();
            if !custom_trimmed.is_empty() && !raw_entries.contains(&custom_trimmed) {
                raw_entries.push(custom_trimmed);
            }
            let mut used_tags: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut push_json_item = |val: Value, idx: usize| {
                let fallback_tag = if idx == 0 {
                    format!("custom-{}", src.id)
                } else {
                    format!("custom-{}-{idx}", src.id)
                };
                let normalized = if let Some(usque) =
                    convert_usque_config_to_masque_outbound(&val, &fallback_tag)
                {
                    usque
                } else if val
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|t| !t.trim().is_empty())
                {
                    val
                } else {
                    return;
                };
                let mut normalized = normalized;
                let base_tag = normalized
                    .get("tag")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .unwrap_or(fallback_tag);
                let tag = if used_tags.insert(base_tag.clone()) {
                    base_tag
                } else {
                    let unique = format!("{base_tag}-{idx}");
                    used_tags.insert(unique.clone());
                    unique
                };
                if let Some(obj) = normalized.as_object_mut() {
                    obj.set_val("tag", json!(tag));
                    if !src.server_ports.is_empty() {
                        obj.set_val("server_ports", json!(src.server_ports));
                    }
                    if !src.hop_interval.is_empty() {
                        obj.set_val("hop_interval", json!(src.hop_interval));
                    }
                    if !src.hop_interval_max.is_empty() {
                        obj.set_val("hop_interval_max", json!(src.hop_interval_max));
                    }
                }
                out.push((tag, normalized));
            };
            let mut item_idx = 0usize;
            for raw in raw_entries {
                if let Ok(parsed) = serde_json::from_str::<Value>(raw) {
                    match parsed {
                        Value::Array(items) => {
                            for item in items {
                                push_json_item(item, item_idx);
                                item_idx += 1;
                            }
                        }
                        other => {
                            push_json_item(other, item_idx);
                            item_idx += 1;
                        }
                    }
                }
            }
        }
        "amnezia_premium" => {
            let mut nodes = build_filtered_source_nodes(src);
            let proto_filter = src.amnezia_premium_protocol.trim().to_ascii_lowercase();
            if !proto_filter.is_empty() && !matches!(proto_filter.as_str(), "auto" | "all") {
                let want_norm = normalize_proxy_protocol(&proto_filter);
                let filtered: Vec<_> = nodes
                    .iter()
                    .filter(|(_, val, _)| {
                        val.get("type").and_then(Value::as_str).is_some_and(|t| {
                            let tn = normalize_proxy_protocol(t);
                            tn == want_norm
                                || (want_norm == "amneziawg" && tn == "wireguard")
                                || (want_norm == "wireguard" && tn == "amneziawg")
                        })
                    })
                    .cloned()
                    .collect();
                if !filtered.is_empty() {
                    nodes = filtered;
                }
            }
            return nodes;
        }
        _ => {
            return build_filtered_source_nodes(src);
        }
    }
    raw_out
        .into_iter()
        .map(|(tag, mut v)| {
            apply_outbound_common_opts(src, &mut v);
            (tag, v, true)
        })
        .collect()
}

/// Build outbound JSON objects for all `outbound_sources` in `store`, enforcing
/// globally unique outbound tags across sources and rewriting internal `detour` /
/// `outbounds` references when cross-source tag collisions occur.
pub(crate) fn build_all_source_outbounds(
    store: &RouterStoreData,
) -> HashMap<String, Vec<(String, Value, bool)>> {
    // Reserve built-in outbound tags so subscription nodes cannot collide
    // with the system-provided direct and block outbounds.
    let mut global_taken: HashSet<String> =
        HashSet::from(["direct".to_string(), "block".to_string()]);
    let mut out: HashMap<String, Vec<(String, Value, bool)>> =
        HashMap::with_capacity(store.outbound_sources.len());
    let src_map: HashMap<&str, &OutboundSource> = store
        .outbound_sources
        .iter()
        .map(|s| (s.id.as_str(), s))
        .collect();

    for src in &store.outbound_sources {
        let mut pairs =
            if src.source_type == "subscription" && !src.merged_subscription_ids.is_empty() {
                let mut merged = src.clone();
                let mut seen_ids: HashSet<String> = HashSet::from([src.id.clone()]);
                let mut seen_node_keys: HashSet<String> = merged
                    .cached_nodes
                    .iter()
                    .filter(|n| !n.raw_uri.starts_with("json:hidden"))
                    .map(outbound_dedup_key_pub)
                    .filter(|k| !k.is_empty())
                    .collect();
                let mut seen_hidden_keys: HashSet<(String, String)> = merged
                    .cached_nodes
                    .iter()
                    .filter(|n| n.raw_uri.starts_with("json:hidden"))
                    .filter_map(|n| {
                        let k = outbound_dedup_key_pub(n);
                        (!k.is_empty()).then_some((n.tag.clone(), k))
                    })
                    .collect();
                for dep_id in &src.merged_subscription_ids {
                    let mut stack = vec![dep_id.as_str()];
                    while let Some(cur_id) = stack.pop() {
                        if !seen_ids.insert(cur_id.to_string()) {
                            continue;
                        }
                        let Some(dep_src) = src_map.get(cur_id).filter(|s| s.enabled) else {
                            continue;
                        };
                        for child_id in &dep_src.merged_subscription_ids {
                            stack.push(child_id.as_str());
                        }
                        for n in &dep_src.cached_nodes {
                            let k = outbound_dedup_key_pub(n);
                            let keep = if k.is_empty() {
                                true
                            } else if n.raw_uri.starts_with("json:hidden") {
                                seen_hidden_keys.insert((n.tag.clone(), k))
                            } else {
                                seen_node_keys.insert(k)
                            };
                            if keep {
                                merged.cached_nodes.push(n.clone());
                            }
                        }
                    }
                }
                build_source_outbounds(&merged)
            } else {
                build_source_outbounds(src)
            };
        if pairs.is_empty() {
            out.insert(src.id.clone(), pairs);
            continue;
        }
        let mut rename_map: HashMap<String, String> = HashMap::new();
        for (tag, val, _) in &mut pairs {
            let unique_tag = make_unique_tag(tag, &mut global_taken);
            if unique_tag != *tag {
                rename_map.insert(tag.clone(), unique_tag.clone());
                *tag = unique_tag.clone();
                if let Some(obj) = val.as_object_mut() {
                    obj.set_val("tag", json!(unique_tag));
                }
            }
        }
        if !rename_map.is_empty() {
            for (_, val, _) in &mut pairs {
                if let Some(obj) = val.as_object_mut() {
                    if let Some(d_new) = obj
                        .get("detour")
                        .and_then(Value::as_str)
                        .and_then(|s| rename_map.get(s).cloned())
                    {
                        obj.set_val("detour", json!(d_new));
                    }
                    if let Some(arr) = obj.get_mut("outbounds").and_then(Value::as_array_mut) {
                        for item in arr.iter_mut() {
                            if let Some(old_m) = item.as_str()
                                && let Some(new_m) = rename_map.get(old_m)
                            {
                                *item = json!(new_m);
                            }
                        }
                    }
                }
            }
        }
        out.insert(src.id.clone(), pairs);
    }

    out
}

pub(super) fn safe_tailscale_id(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[derive(Clone, Debug)]
pub(super) struct TailscaleEndpointDnsMeta {
    pub(super) ep_tag: String,
    pub(super) is_server: bool,
    pub(super) accept_dns: bool,
    pub(super) accept_default_resolvers: bool,
    pub(super) advertise_exit_node: bool,
}

pub(super) struct TailscaleEndpointParams<'a> {
    auth_key: &'a str,
    control_url: &'a str,
    hostname: &'a str,
    ephemeral: bool,
    accept_routes: bool,
    exit_node: &'a str,
    exit_node_allow_lan_access: bool,
    advertise_routes: &'a [String],
    advertise_exit_node: bool,
    relay_server_port: &'a str,
    relay_server_static_endpoints: &'a [String],
    system_interface: bool,
    system_interface_name: &'a str,
    system_interface_mtu: &'a str,
    udp_timeout: &'a str,
    detour: &'a str,
    bind_interface: &'a str,
}

impl<'a> TailscaleEndpointParams<'a> {
    fn from_source(src: &'a OutboundSource) -> Self {
        let detour =
            if src.outbound_detour_enabled && !src.outbound_detour_section.trim().is_empty() {
                src.outbound_detour_section.trim()
            } else {
                ""
            };
        let bind_interface = if !src.bind_interface.trim().is_empty() {
            src.bind_interface.trim()
        } else {
            src.interface_name.trim()
        };
        Self {
            auth_key: &src.tailscale_auth_key,
            control_url: &src.tailscale_control_url,
            hostname: &src.tailscale_hostname,
            ephemeral: src.tailscale_ephemeral,
            accept_routes: src.tailscale_accept_routes,
            exit_node: &src.tailscale_use_exit_node,
            exit_node_allow_lan_access: src.tailscale_exit_node_allow_lan_access,
            advertise_routes: &src.tailscale_advertise_routes,
            advertise_exit_node: src.tailscale_advertise_exit_node,
            relay_server_port: &src.tailscale_relay_server_port,
            relay_server_static_endpoints: &src.tailscale_relay_server_static_endpoints,
            system_interface: src.tailscale_system_interface,
            system_interface_name: &src.tailscale_system_interface_name,
            system_interface_mtu: &src.tailscale_system_interface_mtu,
            udp_timeout: &src.tailscale_udp_timeout,
            detour,
            bind_interface,
        }
    }

    pub(super) fn from_section(sec: &'a RoutingSection) -> Self {
        let detour =
            if sec.outbound_detour_enabled && !sec.outbound_detour_section.trim().is_empty() {
                sec.outbound_detour_section.trim()
            } else {
                ""
            };
        Self {
            auth_key: &sec.tailscale_auth_key,
            control_url: &sec.tailscale_control_url,
            hostname: &sec.tailscale_hostname,
            ephemeral: sec.tailscale_ephemeral,
            accept_routes: sec.tailscale_accept_routes,
            exit_node: &sec.tailscale_use_exit_node,
            exit_node_allow_lan_access: sec.tailscale_exit_node_allow_lan_access,
            advertise_routes: &sec.tailscale_advertise_routes,
            advertise_exit_node: sec.tailscale_advertise_exit_node,
            relay_server_port: &sec.tailscale_relay_server_port,
            relay_server_static_endpoints: &sec.tailscale_relay_server_static_endpoints,
            system_interface: sec.tailscale_system_interface,
            system_interface_name: &sec.tailscale_system_interface_name,
            system_interface_mtu: &sec.tailscale_system_interface_mtu,
            udp_timeout: &sec.tailscale_udp_timeout,
            detour,
            bind_interface: sec.bind_interface.trim(),
        }
    }

    #[cfg(feature = "server-inbounds")]
    pub(super) fn from_server(srv: &'a InboundServer) -> Self {
        Self {
            auth_key: &srv.tailscale_auth_key,
            control_url: &srv.tailscale_control_url,
            hostname: &srv.tailscale_hostname,
            ephemeral: srv.tailscale_ephemeral,
            accept_routes: srv.tailscale_accept_routes,
            exit_node: &srv.tailscale_use_exit_node,
            exit_node_allow_lan_access: srv.tailscale_exit_node_allow_lan_access,
            advertise_routes: &srv.tailscale_advertise_routes,
            advertise_exit_node: srv.tailscale_advertise_exit_node,
            relay_server_port: &srv.tailscale_relay_server_port,
            relay_server_static_endpoints: &srv.tailscale_relay_server_static_endpoints,
            system_interface: srv.tailscale_system_interface,
            system_interface_name: &srv.tailscale_system_interface_name,
            system_interface_mtu: &srv.tailscale_system_interface_mtu,
            udp_timeout: &srv.tailscale_udp_timeout,
            detour: "",
            bind_interface: "",
        }
    }
}

pub(super) fn split_csv_list(items: &[String]) -> Vec<String> {
    items
        .iter()
        .flat_map(|item| item.split(','))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

pub(super) fn resolve_tailscale_state_dir(ephemeral: bool, safe_id: &str) -> String {
    if crate::platform::is_entware() {
        let p = crate::platform::paths();
        let base = if ephemeral {
            &p.runtime_tmpfs_dir
        } else {
            &p.data_dir
        };
        format!(
            "{}/tailscale/{safe_id}",
            base.to_string_lossy()
                .replace('\\', "/")
                .trim_end_matches('/')
        )
    } else if ephemeral {
        format!("/var/run/tachyon/tailscale/{safe_id}")
    } else {
        format!("/etc/tachyon/tailscale/{safe_id}")
    }
}

pub(super) fn build_tailscale_endpoint_json(
    tag: &str,
    state_id: &str,
    is_server: bool,
    p: &TailscaleEndpointParams<'_>,
) -> Value {
    let safe_id = safe_tailscale_id(state_id);
    let state_dir = resolve_tailscale_state_dir(p.ephemeral, &safe_id);
    let ctrl = if p.control_url.trim().is_empty() {
        "https://controlplane.tailscale.com"
    } else {
        p.control_url.trim()
    };
    let hostname = if p.hostname.trim().is_empty() {
        format!("tachyon-{safe_id}")
    } else {
        p.hostname.trim().to_string()
    };
    let mut ep = json_obj_typed("tailscale", tag);
    ep.set_val("state_directory", json!(state_dir));
    ep.set_val("control_url", json!(ctrl));
    ep.set_val("hostname", json!(hostname));
    if !p.auth_key.trim().is_empty() {
        ep.set_val("auth_key", json!(p.auth_key.trim()));
    }
    if !is_server || p.ephemeral {
        ep.set_val("ephemeral", json!(p.ephemeral));
    }
    if !is_server || p.accept_routes {
        ep.set_val("accept_routes", json!(p.accept_routes));
    }
    if !p.exit_node.trim().is_empty() {
        ep.set_val("exit_node", json!(p.exit_node.trim()));
    }
    if p.exit_node_allow_lan_access {
        ep.set_bool("exit_node_allow_lan_access", true);
    }
    let advertise_routes = split_csv_list(p.advertise_routes);
    if !advertise_routes.is_empty() {
        ep.set_val("advertise_routes", json!(advertise_routes));
    }
    if p.advertise_exit_node {
        ep.set_bool("advertise_exit_node", true);
    }
    if let Ok(port) = p.relay_server_port.trim().parse::<u16>()
        && port > 0
    {
        ep.set_val("relay_server_port", json!(port));
    }
    let relay_endpoints = split_csv_list(p.relay_server_static_endpoints);
    if !relay_endpoints.is_empty() {
        ep.insert(
            "relay_server_static_endpoints".into(),
            json!(relay_endpoints),
        );
    }
    if p.system_interface {
        ep.set_bool("system_interface", true);
        if !p.system_interface_name.trim().is_empty() {
            ep.insert(
                "system_interface_name".into(),
                json!(p.system_interface_name.trim()),
            );
        }
        if let Ok(mtu) = p.system_interface_mtu.trim().parse::<u32>()
            && mtu > 0
        {
            ep.set_val("system_interface_mtu", json!(mtu));
        }
    }
    if !p.udp_timeout.trim().is_empty() {
        ep.set_val("udp_timeout", json!(p.udp_timeout.trim()));
    }
    if !is_server {
        if !p.detour.trim().is_empty() {
            ep.set_val("detour", json!(p.detour.trim()));
        } else if !p.bind_interface.trim().is_empty() {
            ep.set_val("bind_interface", json!(p.bind_interface.trim()));
        }
    }
    Value::Object(ep)
}

pub(super) fn normalize_imported_tailscale_endpoint(
    mut val: Value,
    default_tag: &str,
    dns_overrides: Option<(bool, bool)>,
) -> (Value, TailscaleEndpointDnsMeta) {
    let mut ep_tag = default_tag.to_string();
    let mut accept_dns = true;
    let mut accept_default_resolvers = true;
    let mut advertise_exit_node = false;
    if let Some(obj) = val.as_object_mut() {
        if let Some(t) = obj
            .get("tag")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            ep_tag = t.to_string();
        } else {
            obj.set_val("tag", json!(ep_tag));
        }
        let json_accept_dns = obj
            .remove("accept_dns")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let json_accept_default_resolvers = obj
            .remove("accept_default_resolvers")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        if let Some((ovr_dns, ovr_res)) = dns_overrides {
            accept_dns = ovr_dns;
            accept_default_resolvers = ovr_res;
        } else {
            accept_dns = json_accept_dns;
            accept_default_resolvers = json_accept_default_resolvers;
        }
        advertise_exit_node = obj
            .get("advertise_exit_node")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if obj
            .get("auth_key")
            .and_then(Value::as_str)
            .is_some_and(|s| s.trim().is_empty())
        {
            obj.remove("auth_key");
        }
        if let Some(legacy_exit) = obj.remove("use_exit_node")
            && !obj.contains_key("exit_node")
            && let Some(s) = legacy_exit
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            obj.set_val("exit_node", json!(s));
        }
        let missing_state = obj
            .get("state_directory")
            .and_then(Value::as_str)
            .is_none_or(|s| s.trim().is_empty());
        if missing_state {
            let ephemeral = obj
                .get("ephemeral")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            obj.insert(
                "state_directory".into(),
                json!(resolve_tailscale_state_dir(
                    ephemeral,
                    &safe_tailscale_id(&ep_tag)
                )),
            );
        }
    }
    (
        val,
        TailscaleEndpointDnsMeta {
            ep_tag,
            is_server: false,
            accept_dns,
            accept_default_resolvers,
            advertise_exit_node,
        },
    )
}

pub(super) fn json_str_at<'a>(val: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| val.get(*k).and_then(Value::as_str).map(str::trim))
        .filter(|s| !s.is_empty())
}

pub(crate) fn url_decode_percent(s: &str) -> String {
    let mut bytes = Vec::with_capacity(s.len());
    let raw = s.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%'
            && i + 2 < raw.len()
            && let (Some(hi), Some(lo)) = (
                (raw[i + 1] as char).to_digit(16),
                (raw[i + 2] as char).to_digit(16),
            )
        {
            bytes.push(((hi << 4) | lo) as u8);
            i += 3;
            continue;
        }
        bytes.push(raw[i]);
        i += 1;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

pub(crate) fn decode_b64_flex(s: &str) -> Option<Vec<u8>> {
    let clean: String = s
        .trim()
        .trim_end_matches('/')
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if clean.is_empty() {
        return None;
    }
    let mut padded = clean.replace('-', "+").replace('_', "/");
    while !padded.len().is_multiple_of(4) {
        padded.push('=');
    }
    B64_STD
        .decode(&padded)
        .or_else(|_| B64_URL.decode(clean.trim_end_matches('=')))
        .ok()
}

pub(super) fn parse_wdtt_port_val(raw: &str) -> Option<u16> {
    let p: u16 = raw.trim().parse().ok()?;
    (p >= 1).then_some(p)
}

pub(super) fn parse_json_u16(val: &Value) -> Option<u16> {
    val.as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .filter(|&p| p >= 1)
        .or_else(|| val.as_str().and_then(parse_wdtt_port_val))
}

pub(super) fn strip_ipv6_brackets(host: &str) -> String {
    let t = host.trim();
    if t.starts_with('[') && t.ends_with(']') && t.len() >= 2 {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

pub(super) struct WdttParams<'a> {
    pub(super) server: &'a str,
    pub(super) server_port: u16,
    pub(super) password: &'a str,
    pub(super) mode: &'a str,
    pub(super) obfs: &'a str,
    pub(super) raw_port: u16,
    pub(super) wg_port: u16,
    pub(super) local_port: u16,
    pub(super) hashes: &'a [String],
    pub(super) vk_auth_mode: &'a str,
    pub(super) vk_cookie: &'a str,
    pub(super) vk_client_ids: &'a [String],
    pub(super) turn_server: &'a str,
    pub(super) turn_urls: &'a [String],
    pub(super) turn_username: &'a str,
    pub(super) turn_password: &'a str,
    pub(super) turn_transport: &'a str,
    pub(super) workers: u16,
    pub(super) device_id: &'a str,
    pub(super) mtu: u16,
    pub(super) chunk1: bool,
    pub(super) wg_private_key: &'a str,
    pub(super) wg_peer_public_key: &'a str,
    pub(super) wg_address: &'a str,
}

pub(super) struct WdttUriOverrides<'a> {
    pub(super) workers: u16,
    pub(super) mtu: u16,
    pub(super) device_id: &'a str,
    pub(super) obfs: &'a str,
    pub(super) hashes: &'a [String],
    pub(super) vk_auth_mode: &'a str,
    pub(super) vk_cookie: &'a str,
    pub(super) vk_client_ids: &'a [String],
    pub(super) turn_server: &'a str,
    pub(super) turn_urls: &'a [String],
    pub(super) turn_username: &'a str,
    pub(super) turn_password: &'a str,
    pub(super) turn_transport: &'a str,
}

pub(super) fn is_valid_wdtt_vk_auth_mode(mode: &str) -> bool {
    matches!(
        mode,
        "vkcalls"
            | "legacy"
            | "cookie"
            | "oneme"
            | "max"
            | "yandex"
            | "telemost"
            | "auto"
            | "anonymous"
            | "token"
    )
}

pub(super) fn apply_wdtt_uri_overrides(obj: &mut Map<String, Value>, ov: &WdttUriOverrides<'_>) {
    if (1..=126).contains(&ov.workers) {
        obj.set_val("workers", json!(ov.workers));
    }
    if (576..=1500).contains(&ov.mtu) {
        obj.set_val("mtu", json!(ov.mtu));
    }
    let did = ov.device_id.trim();
    if !did.is_empty() && !obj.contains_key("device_id") {
        obj.set_val("device_id", json!(did));
    }
    let obfs = ov.obfs.trim().to_ascii_lowercase();
    if matches!(obfs.as_str(), "audio" | "video" | "unified") {
        obj.set_val("obfs", json!(obfs));
    }
    if !ov.hashes.is_empty() {
        let mut merged_hashes: Vec<String> = obj
            .get("hashes")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        for h in parse_csqtt_hashes_tokens(ov.hashes.iter().map(String::as_str)) {
            if !merged_hashes.iter().any(|existing| existing == &h) {
                merged_hashes.push(h);
            }
        }
        if !merged_hashes.is_empty() {
            obj.set_val("hashes", json!(merged_hashes));
        }
    }
    let vk_auth = ov.vk_auth_mode.trim().to_ascii_lowercase();
    if is_valid_wdtt_vk_auth_mode(&vk_auth) {
        obj.set_val("vk_auth_mode", json!(vk_auth));
    }
    if !ov.vk_cookie.is_empty() {
        obj.set_val("vk_cookie", json!(ov.vk_cookie));
    }
    if !ov.vk_client_ids.is_empty() {
        obj.set_val("vk_client_ids", json!(ov.vk_client_ids));
    }
    if !ov.turn_server.trim().is_empty() {
        obj.set_val("turn_server", json!(ov.turn_server.trim()));
    }
    if !ov.turn_urls.is_empty() {
        obj.set_val("turn_urls", json!(ov.turn_urls));
    }
    if !ov.turn_username.is_empty() {
        obj.set_val("turn_username", json!(ov.turn_username));
    }
    if !ov.turn_password.is_empty() {
        obj.set_val("turn_password", json!(ov.turn_password));
    }
    let turn_tr = ov.turn_transport.trim().to_ascii_lowercase();
    if matches!(turn_tr.as_str(), "auto" | "tcp" | "udp" | "tcp_tls" | "tls") {
        obj.set_val("turn_transport", json!(turn_tr));
    }
}

pub(super) fn build_wdtt_outbound_value(tag: &str, p: &WdttParams<'_>) -> Option<Value> {
    let server = p.server.trim();
    if server.is_empty() || p.password.is_empty() {
        return None;
    }
    let mode_lc = p.mode.trim().to_ascii_lowercase();
    let mode = match mode_lc.as_str() {
        "wg" | "raw" | "csqtt" | "csqtt_v1" => mode_lc.as_str(),
        _ => "csqtt",
    };
    let default_port = if mode == "wg" || mode == "raw" {
        56000
    } else {
        46000
    };
    let port = if p.server_port > 0 {
        p.server_port
    } else {
        default_port
    };

    let mut obj = json_obj_typed("wdtt", tag);
    obj.set_val("server", json!(server));
    obj.set_val("server_port", json!(port));
    obj.set_val("password", json!(p.password));
    obj.set_val("mode", json!(mode));
    if p.raw_port > 0 {
        obj.set_val("raw_port", json!(p.raw_port));
    }
    if p.wg_port > 0 {
        obj.set_val("wg_port", json!(p.wg_port));
    }
    if p.local_port > 0 {
        obj.set_val("local_port", json!(p.local_port));
    }
    let obfs = p.obfs.trim().to_ascii_lowercase();
    if matches!(obfs.as_str(), "audio" | "video" | "unified") {
        obj.set_val("obfs", json!(obfs));
    }
    if !p.hashes.is_empty() {
        obj.set_val("hashes", json!(p.hashes));
    }
    let vk_auth = p.vk_auth_mode.trim().to_ascii_lowercase();
    if is_valid_wdtt_vk_auth_mode(&vk_auth) {
        obj.set_val("vk_auth_mode", json!(vk_auth));
    }
    if !p.vk_cookie.is_empty() {
        obj.set_val("vk_cookie", json!(p.vk_cookie));
    }
    if !p.vk_client_ids.is_empty() {
        obj.set_val("vk_client_ids", json!(p.vk_client_ids));
    }
    if !p.turn_server.trim().is_empty() {
        obj.set_val("turn_server", json!(p.turn_server.trim()));
    }
    if !p.turn_urls.is_empty() {
        obj.set_val("turn_urls", json!(p.turn_urls));
    }
    if !p.turn_username.is_empty() {
        obj.set_val("turn_username", json!(p.turn_username));
    }
    if !p.turn_password.is_empty() {
        obj.set_val("turn_password", json!(p.turn_password));
    }
    let turn_tr = p.turn_transport.trim().to_ascii_lowercase();
    if matches!(turn_tr.as_str(), "auto" | "tcp" | "udp" | "tcp_tls" | "tls") {
        obj.set_val("turn_transport", json!(turn_tr));
    }
    if (1..=126).contains(&p.workers) {
        obj.set_val("workers", json!(p.workers));
    }
    if !p.device_id.trim().is_empty() {
        obj.set_val("device_id", json!(p.device_id.trim()));
    }
    if (576..=1500).contains(&p.mtu) {
        obj.set_val("mtu", json!(p.mtu));
    }
    if p.chunk1 {
        obj.set_bool("chunk1", true);
    }
    if !p.wg_private_key.trim().is_empty() {
        obj.set_val("wg_private_key", json!(p.wg_private_key.trim()));
    }
    if !p.wg_peer_public_key.trim().is_empty() {
        obj.insert(
            "wg_peer_public_key".into(),
            json!(p.wg_peer_public_key.trim()),
        );
    }
    if !p.wg_address.trim().is_empty() {
        obj.set_val("wg_address", json!(p.wg_address.trim()));
    }
    Some(Value::Object(obj))
}
