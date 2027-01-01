use std::collections::HashSet;

use super::*;

#[derive(Debug, Clone)]
pub(super) struct SectionRebuildOptions {
    pub(super) disable_old: bool,
    pub(super) rewire_refs: bool,
    pub(super) apply_auto_migrations: bool,
    pub(super) strip_broken_refs: bool,
}

impl Default for SectionRebuildOptions {
    fn default() -> Self {
        Self {
            disable_old: true,
            rewire_refs: true,
            apply_auto_migrations: true,
            strip_broken_refs: true,
        }
    }
}

impl SectionRebuildOptions {
    pub(super) fn from_json(v: &Value) -> Self {
        let b = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(true);
        Self {
            disable_old: b("disable_old"),
            rewire_refs: b("rewire_refs"),
            apply_auto_migrations: b("apply_auto_migrations"),
            strip_broken_refs: b("strip_broken_refs"),
        }
    }
}

fn next_rebuilt_id(store: &RouterStoreData, old_id: &str) -> String {
    let taken: HashSet<&str> = store.sections.iter().map(|s| s.id.as_str()).collect();
    let base = format!("{old_id}_new");
    if !taken.contains(base.as_str()) {
        return base;
    }
    let mut n = 2usize;
    loop {
        let cand = format!("{old_id}_new{n}");
        if !taken.contains(cand.as_str()) {
            return cand;
        }
        n += 1;
    }
}

fn dedup_trimmed(list: &mut Vec<String>) -> bool {
    let mut seen = HashSet::<String>::new();
    let mut out = Vec::with_capacity(list.len());
    let mut changed = false;
    for raw in list.iter() {
        let t = raw.trim();
        if t.is_empty() {
            changed = true;
            continue;
        }
        if t.len() != raw.len() {
            changed = true;
        }
        if seen.insert(t.to_string()) {
            out.push(t.to_string());
        } else {
            changed = true;
        }
    }
    if changed {
        *list = out;
    }
    changed
}

fn migrate_tachyon_srs_url(raw: &str) -> Option<String> {
    let t = raw.trim();
    if !t.contains("Dushnilin/tachyon-lists") {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    if !lower.ends_with(".srs") {
        return None;
    }
    let mut next = format!("{}.trs", &t[..t.len() - 4]);
    if next.contains("/release/sing-box/") {
        next = next.replace("/release/sing-box/", "/release/tachyon/");
    } else if next.contains("/sing-box/") {
        next = next.replace("/sing-box/", "/release/tachyon/");
    }
    Some(next)
}

fn prune_yaml_value(val: &mut Value, is_root: bool) {
    match val {
        Value::Object(map) => {
            map.retain(|k, v| {
                prune_yaml_value(v, false);
                if is_root && k == "enabled" {
                    return true;
                }
                match v {
                    Value::Null => false,
                    Value::Bool(b) => *b,
                    Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
                    Value::String(s) => !s.is_empty(),
                    Value::Array(a) => !a.is_empty(),
                    Value::Object(o) => !o.is_empty(),
                }
            });
        }
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                prune_yaml_value(item, false);
            }
        }
        _ => {}
    }
}

fn compact_section_yaml(sec: &RoutingSection) -> String {
    let mut val = serde_json::to_value(sec).unwrap_or(Value::Null);
    prune_yaml_value(&mut val, true);
    crate::yaml_codec::to_yaml_string(&val)
}

fn collect_references(store: &RouterStoreData, target: &str) -> Vec<Value> {
    let mut refs = Vec::new();
    for sec in &store.sections {
        if sec.id == target {
            continue;
        }
        if sec.outbound_detour_section.trim() == target {
            refs.push(json!({"kind": "section", "id": sec.id, "label": sec.label, "field": "outbound_detour_section"}));
        }
        if sec.dns_detour_section.trim() == target {
            refs.push(json!({"kind": "section", "id": sec.id, "label": sec.label, "field": "dns_detour_section"}));
        }
        if sec.section_refs.iter().any(|r| r.trim() == target) {
            refs.push(json!({"kind": "section", "id": sec.id, "label": sec.label, "field": "section_refs"}));
        }
        if sec
            .mode_overrides
            .iter()
            .any(|ov| ov.target_section_id.trim() == target)
        {
            refs.push(json!({"kind": "section", "id": sec.id, "label": sec.label, "field": "mode_overrides"}));
        }
    }
    for bal in &store.balancers {
        if bal.fallback_section.trim() == target {
            refs.push(json!({"kind": "balancer", "id": bal.id, "label": bal.name, "field": "fallback_section"}));
        }
    }
    for src in &store.outbound_sources {
        if src.download_via_proxy_section.trim() == target {
            refs.push(json!({"kind": "source", "id": src.id, "label": src.name, "field": "download_via_proxy_section"}));
        }
        if src.outbound_detour_section.trim() == target {
            refs.push(json!({"kind": "source", "id": src.id, "label": src.name, "field": "outbound_detour_section"}));
        }
    }
    #[cfg(feature = "server-inbounds")]
    for srv in &store.servers {
        if srv.routing_section.trim() == target {
            refs.push(json!({"kind": "server", "id": srv.id, "label": srv.label, "field": "routing_section"}));
        }
    }
    #[cfg(feature = "tg-bot")]
    if store.telegram.bot_proxy_section.trim() == target {
        refs.push(json!({"kind": "telegram", "id": "telegram", "label": "Telegram Bot", "field": "bot_proxy_section"}));
    }
    for (field, val) in [
        (
            "default_tunnel_section",
            store.settings.default_tunnel_section.as_str(),
        ),
        (
            "route_router_traffic_section",
            store.settings.route_router_traffic_section.as_str(),
        ),
        (
            "dns_detour_section",
            store.settings.dns_detour_section.as_str(),
        ),
        (
            "smart_detect_section",
            store.settings.smart_detect_section.as_str(),
        ),
        (
            "download_lists_via_proxy_section",
            store.settings.download_lists_via_proxy_section.as_str(),
        ),
        (
            "download_components_via_proxy_section",
            store
                .settings
                .download_components_via_proxy_section
                .as_str(),
        ),
        (
            "warp_proxy_section",
            store.settings.warp_proxy_section.as_str(),
        ),
    ] {
        if val.trim() == target {
            refs.push(
                json!({"kind": "settings", "id": "settings", "label": field, "field": field}),
            );
        }
    }
    if store
        .settings
        .smart_detect_sections
        .iter()
        .any(|s| s.trim() == target)
    {
        refs.push(json!({"kind": "settings", "id": "settings", "label": "smart_detect_sections", "field": "smart_detect_sections"}));
    }
    for prof in &store.settings.routing_profiles {
        if prof.default_tunnel_section.trim() == target {
            refs.push(json!({"kind": "profile", "id": prof.id, "label": prof.name, "field": "default_tunnel_section"}));
        }
    }
    refs
}

fn rewire_references(store: &mut RouterStoreData, old_id: &str, new_id: &str) -> usize {
    let mut count = 0usize;
    let mut swap = |field: &mut String| {
        if field.trim() == old_id {
            *field = new_id.to_string();
            count += 1;
        }
    };
    for sec in &mut store.sections {
        if sec.id == old_id || sec.id == new_id {
            continue;
        }
        swap(&mut sec.outbound_detour_section);
        swap(&mut sec.dns_detour_section);
        for r in &mut sec.section_refs {
            swap(r);
        }
        for ov in &mut sec.mode_overrides {
            swap(&mut ov.target_section_id);
        }
    }
    for bal in &mut store.balancers {
        swap(&mut bal.fallback_section);
    }
    for src in &mut store.outbound_sources {
        swap(&mut src.download_via_proxy_section);
        swap(&mut src.outbound_detour_section);
    }
    #[cfg(feature = "server-inbounds")]
    for srv in &mut store.servers {
        swap(&mut srv.routing_section);
    }
    #[cfg(feature = "tg-bot")]
    swap(&mut store.telegram.bot_proxy_section);
    for field in [
        &mut store.settings.default_tunnel_section,
        &mut store.settings.route_router_traffic_section,
        &mut store.settings.dns_detour_section,
        &mut store.settings.smart_detect_section,
        &mut store.settings.download_lists_via_proxy_section,
        &mut store.settings.download_components_via_proxy_section,
        &mut store.settings.warp_proxy_section,
    ] {
        swap(field);
    }
    for s in &mut store.settings.smart_detect_sections {
        swap(s);
    }
    for prof in &mut store.settings.routing_profiles {
        swap(&mut prof.default_tunnel_section);
    }
    count
}

fn push_preserved(out: &mut Vec<Value>, field: &str, count: usize) {
    if count > 0 {
        out.push(json!({"field": field, "count": count}));
    }
}

pub(super) fn build_section_rebuild_preview(
    store: &RouterStoreData,
    section_id: &str,
    opts: &SectionRebuildOptions,
) -> Result<Value, String> {
    let old_idx = store
        .sections
        .iter()
        .position(|s| s.id == section_id)
        .ok_or_else(|| "section not found".to_string())?;
    let old_sec = &store.sections[old_idx];
    let new_id = next_rebuilt_id(store, &old_sec.id);

    let mut cand = old_sec.clone();
    cand.id = new_id.clone();
    cand.enabled = old_sec.enabled;
    cand.active_selected_tag.clear();

    let mut auto_migrated: Vec<Value> = Vec::new();
    let mut new_defaults: Vec<Value> = Vec::new();
    let mut conflicts: Vec<Value> = Vec::new();

    if opts.apply_auto_migrations {
        if cand.action.eq_ignore_ascii_case("proxy") {
            auto_migrated.push(json!({"field": "action", "from": "proxy", "to": "connection"}));
            cand.action = "connection".to_string();
        }
        if cand.connection_type.eq_ignore_ascii_case("proxy") {
            auto_migrated
                .push(json!({"field": "connection_type", "from": "proxy", "to": "connection"}));
            cand.connection_type = "connection".to_string();
        }
        if cand.action.eq_ignore_ascii_case("direct") {
            auto_migrated.push(json!({"field": "action", "from": "direct", "to": "bypass"}));
            cand.action = "bypass".to_string();
        }
        if cand.connection_type.eq_ignore_ascii_case("direct") {
            auto_migrated
                .push(json!({"field": "connection_type", "from": "direct", "to": "bypass"}));
            cand.connection_type = "bypass".to_string();
        }
        for url in &mut cand.rule_set_urls {
            if let Some(next_url) = migrate_tachyon_srs_url(url) {
                auto_migrated
                    .push(json!({"field": "rule_set_urls", "from": url.clone(), "to": next_url}));
                *url = next_url;
            }
        }
        for (name, list) in [
            ("domains", &mut cand.domains),
            ("user_domains", &mut cand.user_domains),
            ("exclude_domains", &mut cand.exclude_domains),
            ("community_lists", &mut cand.community_lists),
            ("condition_refs", &mut cand.condition_refs),
            ("outbound_source_refs", &mut cand.outbound_source_refs),
            ("balancer_refs", &mut cand.balancer_refs),
            ("section_refs", &mut cand.section_refs),
        ] {
            if dedup_trimmed(list) {
                auto_migrated.push(
                    json!({"field": name, "from": "duplicates/spaces", "to": "deduplicated"}),
                );
            }
        }
    }

    let act_low = cand.action.trim().to_ascii_lowercase();
    if cand.condition_operator.trim().is_empty() {
        cand.condition_operator = "or".to_string();
        new_defaults.push(
            json!({"field": "condition_operator", "value": "or", "reason": "default operator"}),
        );
    }
    if cand.geoip_mode.trim().is_empty()
        && (!cand.geoip_codes.is_empty() || matches!(act_low.as_str(), "bypass" | "direct"))
    {
        cand.geoip_mode = "include".to_string();
        new_defaults.push(
            json!({"field": "geoip_mode", "value": "include", "reason": "default geoip mode"}),
        );
    }
    if cand.fail_policy.trim().is_empty()
        && !matches!(
            act_low.as_str(),
            "block" | "bypass" | "direct" | "dns" | "hosts" | "desync"
        )
    {
        cand.fail_policy = "keep".to_string();
        new_defaults.push(
            json!({"field": "fail_policy", "value": "keep", "reason": "default fail policy"}),
        );
    }
    if cand.section_selection_mode.trim().is_empty() {
        cand.section_selection_mode = "auto".to_string();
        new_defaults.push(json!({"field": "section_selection_mode", "value": "auto", "reason": "default selection mode"}));
    }
    if cand.section_filter_mode.trim().is_empty() {
        cand.section_filter_mode = "disabled".to_string();
        new_defaults.push(json!({"field": "section_filter_mode", "value": "disabled", "reason": "default filter mode"}));
    }
    if cand.hosts_list_update_interval.trim().is_empty() && act_low == "hosts" {
        cand.hosts_list_update_interval = "24h".to_string();
        new_defaults.push(json!({"field": "hosts_list_update_interval", "value": "24h", "reason": "default update interval"}));
    }

    let valid_sources: HashSet<&str> = store
        .outbound_sources
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    let valid_groups: HashSet<&str> = store
        .outbound_groups
        .iter()
        .map(|g| g.id.as_str())
        .collect();
    let valid_bals: HashSet<&str> = store.balancers.iter().map(|b| b.id.as_str()).collect();
    let valid_conds: HashSet<&str> = store.conditions.iter().map(|c| c.id.as_str()).collect();
    let valid_secs: HashSet<&str> = store.sections.iter().map(|s| s.id.as_str()).collect();

    let strip_action = if opts.strip_broken_refs {
        "stripped"
    } else {
        "kept"
    };

    let check_vec = |field: &str,
                     list: &mut Vec<String>,
                     valid: &HashSet<&str>,
                     allow_group_prefix: bool,
                     conflicts: &mut Vec<Value>| {
        list.retain(|item| {
            let clean = item.trim();
            let ok = if allow_group_prefix && let Some(gid) = clean.strip_prefix("group:") {
                valid_groups.contains(gid)
            } else {
                valid.contains(clean)
            };
            if !ok {
                conflicts.push(json!({
                    "field": field,
                    "value": clean,
                    "action": strip_action,
                    "reason": "missing target"
                }));
                return !opts.strip_broken_refs;
            }
            true
        });
    };

    check_vec(
        "outbound_source_refs",
        &mut cand.outbound_source_refs,
        &valid_sources,
        true,
        &mut conflicts,
    );
    check_vec(
        "outbound_group_refs",
        &mut cand.outbound_group_refs,
        &valid_groups,
        false,
        &mut conflicts,
    );
    check_vec(
        "balancer_refs",
        &mut cand.balancer_refs,
        &valid_bals,
        false,
        &mut conflicts,
    );
    check_vec(
        "condition_refs",
        &mut cand.condition_refs,
        &valid_conds,
        false,
        &mut conflicts,
    );
    check_vec(
        "section_refs",
        &mut cand.section_refs,
        &valid_secs,
        false,
        &mut conflicts,
    );

    if !cand.outbound_group_ref.trim().is_empty()
        && !valid_groups.contains(cand.outbound_group_ref.trim())
    {
        conflicts.push(json!({
            "field": "outbound_group_ref",
            "value": cand.outbound_group_ref.trim(),
            "action": strip_action,
            "reason": "missing target"
        }));
        if opts.strip_broken_refs {
            cand.outbound_group_ref.clear();
        }
    }
    if !cand.outbound_detour_section.trim().is_empty()
        && !valid_secs.contains(cand.outbound_detour_section.trim())
    {
        conflicts.push(json!({
            "field": "outbound_detour_section",
            "value": cand.outbound_detour_section.trim(),
            "action": strip_action,
            "reason": "missing target"
        }));
        if opts.strip_broken_refs {
            cand.outbound_detour_section.clear();
            cand.outbound_detour_enabled = false;
        }
    }
    if !cand.dns_detour_section.trim().is_empty()
        && !valid_secs.contains(cand.dns_detour_section.trim())
    {
        conflicts.push(json!({
            "field": "dns_detour_section",
            "value": cand.dns_detour_section.trim(),
            "action": strip_action,
            "reason": "missing target"
        }));
        if opts.strip_broken_refs {
            cand.dns_detour_section.clear();
            cand.dns_detour_enabled = false;
        }
    }
    for url in &cand.rule_set_urls {
        if url.trim().to_ascii_lowercase().ends_with(".srs") {
            conflicts.push(json!({
                "field": "rule_set_urls",
                "value": url.trim(),
                "action": "kept",
                "reason": "third-party .srs compatibility"
            }));
        }
    }

    let mut preserved = Vec::new();
    push_preserved(&mut preserved, "domains", cand.domains.len());
    push_preserved(&mut preserved, "user_domains", cand.user_domains.len());
    push_preserved(
        &mut preserved,
        "exclude_domains",
        cand.exclude_domains.len(),
    );
    push_preserved(&mut preserved, "user_subnets", cand.user_subnets.len());
    push_preserved(
        &mut preserved,
        "exclude_subnets",
        cand.exclude_subnets.len(),
    );
    push_preserved(&mut preserved, "source_ip_cidr", cand.source_ip_cidr.len());
    push_preserved(&mut preserved, "source_macs", cand.source_macs.len());
    push_preserved(
        &mut preserved,
        "source_hostnames",
        cand.source_hostnames.len(),
    );
    push_preserved(
        &mut preserved,
        "source_policies",
        cand.source_policies.len(),
    );
    push_preserved(&mut preserved, "ports", cand.ports.len());
    push_preserved(
        &mut preserved,
        "community_lists",
        cand.community_lists.len(),
    );
    push_preserved(&mut preserved, "geosite_codes", cand.geosite_codes.len());
    push_preserved(&mut preserved, "geoip_codes", cand.geoip_codes.len());
    push_preserved(&mut preserved, "condition_refs", cand.condition_refs.len());
    push_preserved(
        &mut preserved,
        "outbound_source_refs",
        cand.outbound_source_refs.len(),
    );
    push_preserved(&mut preserved, "balancer_refs", cand.balancer_refs.len());
    push_preserved(
        &mut preserved,
        "server_domain_rules",
        cand.server_domain_rules.len(),
    );

    let references = collect_references(store, &old_sec.id);

    let mut dry_store = store.clone();
    dry_store.sections[old_idx].enabled = false;
    dry_store.sections.insert(old_idx, cand.clone());
    let validation = match crate::config_gen::compile_core_config_v1_yaml(&dry_store) {
        Ok(_) => json!({"ok": true, "errors": [], "warnings": []}),
        Err(e) => json!({"ok": false, "errors": [e.to_string()], "warnings": []}),
    };

    let old_yaml = compact_section_yaml(old_sec);
    let new_yaml = compact_section_yaml(&cand);

    Ok(json!({
        "ok": true,
        "old_id": old_sec.id,
        "old_label": old_sec.label,
        "new_id": new_id,
        "index": old_idx,
        "candidate": cand,
        "preserved": preserved,
        "new_defaults": new_defaults,
        "auto_migrated": auto_migrated,
        "conflicts": conflicts,
        "references": references,
        "old_yaml": old_yaml,
        "new_yaml": new_yaml,
        "validation": validation,
    }))
}

pub(super) fn apply_section_rebuild_to_store(
    store: &mut RouterStoreData,
    section_id: &str,
    opts: &SectionRebuildOptions,
) -> Result<(String, usize), String> {
    let preview = build_section_rebuild_preview(store, section_id, opts)?;
    if preview["validation"]["ok"].as_bool() != Some(true) {
        let msg = preview["validation"]["errors"]
            .as_array()
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .unwrap_or("dry-run validation failed");
        return Err(msg.to_string());
    }
    let new_sec: RoutingSection = serde_json::from_value(preview["candidate"].clone())
        .map_err(|e| format!("invalid rebuilt section: {e}"))?;
    let new_id = new_sec.id.clone();
    let old_idx = store
        .sections
        .iter()
        .position(|s| s.id == section_id)
        .ok_or_else(|| "section not found".to_string())?;
    if opts.disable_old {
        let old = &mut store.sections[old_idx];
        old.enabled = false;
        if !old.label.trim_end().ends_with("[old]") {
            old.label = format!("{} [old]", old.label.trim_end());
        }
    }
    store.sections.insert(old_idx, new_sec);
    let rewired = if opts.rewire_refs {
        rewire_references(store, section_id, &new_id)
    } else {
        0
    };
    Ok((new_id, rewired))
}
