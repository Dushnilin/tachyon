use super::*;

pub(crate) fn split_http_response_bytes(raw: &[u8]) -> (String, &[u8], u16) {
    let mut rest = raw;
    let mut last_headers: &[u8] = &[];
    let find_subslice = |hay: &[u8], needle: &[u8]| -> Option<usize> {
        hay.windows(needle.len()).position(|w| w == needle)
    };
    while let Some(pos) = find_subslice(rest, b"\r\n\r\n") {
        let hdr = &rest[..pos];
        if hdr.starts_with(b"HTTP/") {
            last_headers = hdr;
            rest = &rest[pos + 4..];
        } else {
            break;
        }
    }
    if last_headers.is_empty() {
        while let Some(pos) = find_subslice(rest, b"\n\n") {
            let hdr = &rest[..pos];
            if hdr.starts_with(b"HTTP/") {
                last_headers = hdr;
                rest = &rest[pos + 2..];
            } else {
                break;
            }
        }
    }
    let hdr_str = String::from_utf8_lossy(last_headers).into_owned();
    let status_code = hdr_str
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
    (hdr_str, rest, status_code)
}

pub(super) async fn send_magic_packet_udp(mac: &str) -> anyhow::Result<()> {
    let mut mac_bytes = [0u8; 6];
    let parts: Vec<&str> = mac.split([':', '-']).collect();
    if parts.len() != 6 {
        anyhow::bail!("Invalid MAC address format: {mac}");
    }
    for (i, part) in parts.iter().enumerate() {
        mac_bytes[i] = u8::from_str_radix(part, 16)?;
    }
    let mut packet = [0xFFu8; 102];
    for i in 0..16 {
        packet[6 + i * 6..6 + (i + 1) * 6].copy_from_slice(&mac_bytes);
    }
    let sock = tokio::net::UdpSocket::bind("0.0.0.0:0").await?;
    sock.set_broadcast(true)?;
    sock.send_to(&packet, "255.255.255.255:9").await?;
    Ok(())
}

pub(super) fn extract_semver_token(raw: &str) -> Option<String> {
    for tok in raw.split(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '-') {
        let trimmed = tok.trim_start_matches(['v', 'V']);
        let parts: Vec<&str> = trimmed.split('.').collect();
        if parts.len() >= 2
            && parts
                .iter()
                .take(2)
                .all(|p| !p.is_empty() && p.chars().all(|ch| ch.is_ascii_digit()))
        {
            return Some(trimmed.to_string());
        }
    }
    None
}

// Provider IDs are literal object keys, not JSON Pointer path components.
#[cfg(test)]
pub(super) fn subscription_info_for_source<'a>(
    listing: &'a Value,
    source_id: &str,
) -> Option<&'a Value> {
    listing
        .get("providers")?
        .as_object()?
        .get(source_id)?
        .get("subscriptionInfo")
}

// Compare the source inputs captured before network I/O, not the fetched
// metadata or the lossy node-reload fingerprint. This is a source-level
// guard; it does not replace transaction-level concurrency control.
#[derive(Clone)]
pub(super) struct MergedSubscriptionSourceSnapshot {
    pub(super) merged_subscription_ids: Vec<String>,
    pub(super) cached_nodes: Vec<crate::store::ParsedProxyNode>,
}

pub(super) struct SubscriptionRefreshSnapshot {
    pub(super) sources: Vec<Box<crate::store::OutboundSource>>,
    pub(super) merged_sources: HashMap<String, MergedSubscriptionSourceSnapshot>,
    pub(super) section_proxy_ports: HashMap<String, u16>,
    pub(super) download_lists_via_proxy: bool,
    pub(super) download_lists_via_proxy_section: String,
}

/// Copy only the fields used by the subscription fetch and stale-request guard.
/// In particular, cached_nodes is intentionally omitted: merged dependencies
/// carry their own node snapshot, and the selected source cache is read at commit.
pub(super) fn snapshot_subscription_source_for_refresh(
    src: &crate::store::OutboundSource,
) -> Box<crate::store::OutboundSource> {
    Box::new(crate::store::OutboundSource {
        id: src.id.clone(),
        enabled: src.enabled,
        source_type: src.source_type.clone(),
        subscription_urls: src.subscription_urls.clone(),
        merged_subscription_ids: src.merged_subscription_ids.clone(),
        subscription_update_interval: src.subscription_update_interval.clone(),
        subscription_update_jitter: src.subscription_update_jitter.clone(),
        subscription_engine: src.subscription_engine.clone(),
        subscription_insecure: src.subscription_insecure,
        sub_title: src.sub_title.clone(),
        sub_support_url: src.sub_support_url.clone(),
        sub_web_page_url: src.sub_web_page_url.clone(),
        sub_announce: src.sub_announce.clone(),
        subscription_filter_include_keywords: src.subscription_filter_include_keywords.clone(),
        subscription_filter_exclude_keywords: src.subscription_filter_exclude_keywords.clone(),
        subscription_update_enabled: src.subscription_update_enabled,
        download_via_proxy_enabled: src.download_via_proxy_enabled,
        download_via_proxy_section: src.download_via_proxy_section.clone(),
        download_via_proxy_strict: src.download_via_proxy_strict,
        auto_user_agent: src.auto_user_agent,
        user_agent: src.user_agent.clone(),
        auto_hwid: src.auto_hwid,
        hwid: src.hwid.clone(),
        custom_device_headers: src.custom_device_headers,
        device_os: src.device_os.clone(),
        ver_os: src.ver_os.clone(),
        device_model: src.device_model.clone(),
        device_locale: src.device_locale.clone(),
        app_version: src.app_version.clone(),
        accept_language: src.accept_language.clone(),
        sub_preferred_user_agent: src.sub_preferred_user_agent.clone(),
        sub_upload_bytes: src.sub_upload_bytes,
        sub_download_bytes: src.sub_download_bytes,
        sub_total_bytes: src.sub_total_bytes,
        sub_expire_unix: src.sub_expire_unix,
        amnezia_premium_key: src.amnezia_premium_key.clone(),
        amnezia_premium_endpoint: src.amnezia_premium_endpoint.clone(),
        amnezia_premium_public_key: src.amnezia_premium_public_key.clone(),
        amnezia_premium_protocol: src.amnezia_premium_protocol.clone(),
        amnezia_premium_countries: src.amnezia_premium_countries.clone(),
        amnezia_device_uuid: src.amnezia_device_uuid.clone(),
        amnezia_wg_privkey: src.amnezia_wg_privkey.clone(),
        amnezia_xray_uuid: src.amnezia_xray_uuid.clone(),
        amnezia_premium_meta: src.amnezia_premium_meta.clone(),
        ..Default::default()
    })
}

#[cfg(test)]
pub(super) fn build_subscription_refresh_snapshot(
    store: &crate::store::RouterStoreData,
    source_id: &str,
) -> SubscriptionRefreshSnapshot {
    build_subscription_refresh_snapshot_filtered(store, source_id, false)
}

pub(super) fn build_subscription_refresh_snapshot_filtered(
    store: &crate::store::RouterStoreData,
    source_id: &str,
    only_auto_update: bool,
) -> SubscriptionRefreshSnapshot {
    let target_ids = resolve_subscription_target_ids(store, source_id);
    let sources_by_id: HashMap<&str, &crate::store::OutboundSource> = store
        .outbound_sources
        .iter()
        .map(|src| (src.id.as_str(), src))
        .collect();
    let sources: Vec<Box<crate::store::OutboundSource>> = store
        .outbound_sources
        .iter()
        .filter(|src| {
            matches!(src.source_type.as_str(), "subscription" | "amnezia_premium")
                && (!only_auto_update || src.subscription_update_enabled)
                && target_ids
                    .as_ref()
                    .map_or(src.enabled, |ids| ids.contains(&src.id))
        })
        .map(snapshot_subscription_source_for_refresh)
        .collect();

    let mut pending_dependency_ids = Vec::new();
    for src in &sources {
        let has_entries = src
            .subscription_urls
            .iter()
            .any(|raw| !CoreManager::strip_sub_entry_label(raw).is_empty());
        if !has_entries {
            pending_dependency_ids.extend(src.merged_subscription_ids.iter().cloned());
        }
    }

    let mut visited = HashSet::new();
    let mut merged_sources = HashMap::new();
    while let Some(dep_id) = pending_dependency_ids.pop() {
        if !visited.insert(dep_id.clone()) {
            continue;
        }
        if let Some(dep_src) = sources_by_id.get(dep_id.as_str()).filter(|s| s.enabled) {
            pending_dependency_ids.extend(dep_src.merged_subscription_ids.iter().cloned());
            merged_sources.insert(
                dep_src.id.clone(),
                MergedSubscriptionSourceSnapshot {
                    merged_subscription_ids: dep_src.merged_subscription_ids.clone(),
                    cached_nodes: dep_src.cached_nodes.clone(),
                },
            );
        }
    }

    let section_proxy_ports = store
        .sections
        .iter()
        .filter(|section| {
            section.enabled && section.mixed_proxy_enabled && section.mixed_proxy_port > 0
        })
        .map(|section| (section.id.clone(), section.mixed_proxy_port))
        .collect();

    SubscriptionRefreshSnapshot {
        sources,
        merged_sources,
        section_proxy_ports,
        download_lists_via_proxy: store.settings.download_lists_via_proxy,
        download_lists_via_proxy_section: store.settings.download_lists_via_proxy_section.clone(),
    }
}

pub(super) fn subscription_request_unchanged(
    original: &crate::store::OutboundSource,
    current: &crate::store::OutboundSource,
) -> bool {
    original.id == current.id
        && original.source_type == current.source_type
        && original.enabled == current.enabled
        && original.subscription_urls == current.subscription_urls
        && original.merged_subscription_ids == current.merged_subscription_ids
        && original.subscription_update_interval == current.subscription_update_interval
        && original.subscription_update_jitter == current.subscription_update_jitter
        && original.subscription_update_enabled == current.subscription_update_enabled
        && original.subscription_engine == current.subscription_engine
        && original.subscription_insecure == current.subscription_insecure
        && original.subscription_filter_include_keywords
            == current.subscription_filter_include_keywords
        && original.subscription_filter_exclude_keywords
            == current.subscription_filter_exclude_keywords
        && original.download_via_proxy_enabled == current.download_via_proxy_enabled
        && original.download_via_proxy_section == current.download_via_proxy_section
        && original.download_via_proxy_strict == current.download_via_proxy_strict
        && original.auto_user_agent == current.auto_user_agent
        && original.user_agent == current.user_agent
        && original.sub_preferred_user_agent == current.sub_preferred_user_agent
        && original.auto_hwid == current.auto_hwid
        && original.hwid == current.hwid
        && original.custom_device_headers == current.custom_device_headers
        && original.device_os == current.device_os
        && original.ver_os == current.ver_os
        && original.device_model == current.device_model
        && original.device_locale == current.device_locale
        && original.app_version == current.app_version
        && original.accept_language == current.accept_language
        && original.amnezia_premium_key == current.amnezia_premium_key
        && original.amnezia_premium_endpoint == current.amnezia_premium_endpoint
        && original.amnezia_premium_public_key == current.amnezia_premium_public_key
        && original.amnezia_premium_protocol == current.amnezia_premium_protocol
        && original.amnezia_premium_countries == current.amnezia_premium_countries
        && original.amnezia_device_uuid == current.amnezia_device_uuid
        && original.amnezia_wg_privkey == current.amnezia_wg_privkey
        && original.amnezia_xray_uuid == current.amnezia_xray_uuid
}

/// Strip volatile `tls.reality.short_id` rotation and dynamic traffic/expiry telemetry
/// from node tags before comparing fetched subscription nodes against cached nodes,
/// avoiding pointless core hot-reloads that drop active client connections.
pub(super) fn canonical_node_fingerprint(node: &crate::store::ParsedProxyNode) -> Value {
    let clean_tag = config_gen::strip_dynamic_server_telemetry(&node.tag);
    let mut obj = node.outbound_json.clone();
    if let Some(map) = obj.as_object_mut() {
        if let Some(raw_t) = map.get("tag").and_then(Value::as_str) {
            let cleaned = config_gen::strip_dynamic_server_telemetry(raw_t);
            map.insert("tag".to_string(), json!(cleaned));
        }
        if let Some(reality) = map
            .get_mut("tls")
            .and_then(|v| v.get_mut("reality"))
            .and_then(Value::as_object_mut)
        {
            reality.remove("short_id");
        }
    }
    json!({
        "tag": clean_tag,
        "protocol": node.protocol,
        "server": node.server,
        "server_port": node.server_port,
        "outbound": obj,
    })
}

pub(super) fn nodes_materially_equal(
    old_nodes: &[crate::store::ParsedProxyNode],
    new_nodes: &[crate::store::ParsedProxyNode],
) -> bool {
    if old_nodes.len() != new_nodes.len() {
        return false;
    }
    let mut old_fps: Vec<String> = old_nodes
        .iter()
        .map(|n| canonical_node_fingerprint(n).to_string())
        .collect();
    let mut new_fps: Vec<String> = new_nodes
        .iter()
        .map(|n| canonical_node_fingerprint(n).to_string())
        .collect();
    old_fps.sort_unstable();
    new_fps.sort_unstable();
    old_fps == new_fps
}

pub(super) struct SubFetchResult {
    pub(super) id: String,
    pub(super) nodes: Vec<ParsedProxyNode>,
    pub(super) skipped_count: usize,
    pub(super) parse_issues: usize,
    pub(super) failed_entries: usize,
    pub(super) last_fetch_err: Option<String>,
    pub(super) updated_src: Box<crate::store::OutboundSource>,
}

pub(super) struct ApplySubOutcome {
    pub(super) updated_sources: usize,
    pub(super) accepted_nodes: usize,
    pub(super) skipped_nodes: usize,
    pub(super) persist_needed: bool,
    pub(super) core_reload_needed: bool,
    pub(super) applied_source_ids: Vec<String>,
}

pub(super) enum SubResultDisposition {
    KeepLkgEmpty,
    KeepLkgPartialShrink,
    Accept {
        persist_needed: bool,
        core_reload_needed: bool,
    },
    RecordEmptyNoLkg,
}

pub(super) fn amnezia_meta_material_changed(
    prev: Option<&crate::store::AmneziaPremiumMeta>,
    next: Option<&crate::store::AmneziaPremiumMeta>,
) -> bool {
    match (prev, next) {
        (None, None) => false,
        (Some(_), None) | (None, Some(_)) => true,
        (Some(a), Some(b)) => {
            a.description != b.description
                || a.api_endpoint != b.api_endpoint
                || a.service_type != b.service_type
                || a.subscription_status != b.subscription_status
                || a.end_date != b.end_date
                || a.expire_unix != b.expire_unix
                || a.active_device_count != b.active_device_count
                || a.max_device_count != b.max_device_count
                || a.locations != b.locations
                || a.last_error != b.last_error
        }
    }
}

pub(super) fn static_sub_metadata_changed(
    src: &crate::store::OutboundSource,
    updated: &crate::store::OutboundSource,
) -> bool {
    src.sub_title != updated.sub_title
        || src.sub_support_url != updated.sub_support_url
        || src.sub_web_page_url != updated.sub_web_page_url
        || src.sub_announce != updated.sub_announce
        || src.sub_total_bytes != updated.sub_total_bytes
        || src.sub_expire_unix != updated.sub_expire_unix
        || src.sub_preferred_user_agent != updated.sub_preferred_user_agent
        || (src.subscription_update_interval.trim().is_empty()
            && !updated.subscription_update_interval.trim().is_empty())
        || src.amnezia_device_uuid != updated.amnezia_device_uuid
        || src.amnezia_wg_privkey != updated.amnezia_wg_privkey
        || src.amnezia_xray_uuid != updated.amnezia_xray_uuid
        || amnezia_meta_material_changed(
            src.amnezia_premium_meta.as_deref(),
            updated.amnezia_premium_meta.as_deref(),
        )
}

pub(super) fn evaluate_sub_result_disposition(
    src: &crate::store::OutboundSource,
    res: &SubFetchResult,
) -> SubResultDisposition {
    let prev_count = src.cached_nodes.len();
    let new_count = res.nodes.len();
    let issue_total = res.parse_issues.saturating_add(res.failed_entries);
    let severe_shrink = prev_count >= 3 && new_count.saturating_mul(2) <= prev_count;
    let partial_corrupt_shrink =
        prev_count > 0 && new_count > 0 && issue_total > 0 && severe_shrink;

    if new_count == 0 && prev_count > 0 {
        SubResultDisposition::KeepLkgEmpty
    } else if partial_corrupt_shrink {
        SubResultDisposition::KeepLkgPartialShrink
    } else if new_count > 0 {
        let nodes_changed = !nodes_materially_equal(&src.cached_nodes, &res.nodes);
        let static_meta_changed = static_sub_metadata_changed(src, &res.updated_src);
        let guard_cleared = !src.sub_guard_status.is_empty()
            || !src.sub_guard_reason.is_empty()
            || !src.sub_impacted_sections.is_empty();
        SubResultDisposition::Accept {
            persist_needed: nodes_changed || static_meta_changed || guard_cleared,
            core_reload_needed: nodes_changed,
        }
    } else {
        SubResultDisposition::RecordEmptyNoLkg
    }
}

pub(super) fn sub_results_need_persist(
    store: &crate::store::RouterStoreData,
    snapshot: &SubscriptionRefreshSnapshot,
    fetched_results: &[SubFetchResult],
) -> bool {
    for res in fetched_results {
        let Some(src) = store.outbound_sources.iter().find(|s| {
            s.id == res.id && matches!(s.source_type.as_str(), "subscription" | "amnezia_premium")
        }) else {
            continue;
        };
        if !snapshot
            .sources
            .iter()
            .any(|original| subscription_request_unchanged(original.as_ref(), src))
        {
            continue;
        }
        if matches!(
            evaluate_sub_result_disposition(src, res),
            SubResultDisposition::Accept {
                persist_needed: true,
                ..
            }
        ) {
            return true;
        }
        if src.source_type == "amnezia_premium"
            && static_sub_metadata_changed(src, &res.updated_src)
        {
            return true;
        }
    }
    false
}

/// Apply fetched subscription results to `candidate` with conservative LKG shrink/corrupt protection.
#[inline(never)]
pub(super) fn apply_fetched_sub_results(
    candidate: &mut crate::store::RouterStoreData,
    snapshot: &SubscriptionRefreshSnapshot,
    fetched_results: &[SubFetchResult],
    finish_ts: i64,
) -> ApplySubOutcome {
    let mut outcome = ApplySubOutcome {
        updated_sources: 0,
        accepted_nodes: 0,
        skipped_nodes: 0,
        persist_needed: false,
        core_reload_needed: false,
        applied_source_ids: Vec::new(),
    };

    for res in fetched_results {
        let disposition = {
            let Some(src) = candidate.outbound_sources.iter().find(|s| {
                s.id == res.id
                    && matches!(s.source_type.as_str(), "subscription" | "amnezia_premium")
            }) else {
                continue;
            };
            if !snapshot
                .sources
                .iter()
                .any(|original| subscription_request_unchanged(original.as_ref(), src))
            {
                continue;
            }
            evaluate_sub_result_disposition(src, res)
        };

        #[cfg(feature = "monitoring-full")]
        let impacted_sections = if matches!(
            disposition,
            SubResultDisposition::KeepLkgEmpty | SubResultDisposition::KeepLkgPartialShrink
        ) {
            crate::ubus_bridge::collect_impacted_sections_for_source(candidate, &res.id)
        } else {
            Vec::new()
        };
        #[cfg(not(feature = "monitoring-full"))]
        let impacted_sections = Vec::new();

        let Some(src) = candidate.outbound_sources.iter_mut().find(|s| {
            s.id == res.id && matches!(s.source_type.as_str(), "subscription" | "amnezia_premium")
        }) else {
            continue;
        };

        if src.source_type == "amnezia_premium" {
            if src.amnezia_device_uuid.trim().is_empty()
                && !res.updated_src.amnezia_device_uuid.trim().is_empty()
            {
                src.amnezia_device_uuid = res.updated_src.amnezia_device_uuid.clone();
            }
            if src.amnezia_wg_privkey.trim().is_empty()
                && !res.updated_src.amnezia_wg_privkey.trim().is_empty()
            {
                src.amnezia_wg_privkey = res.updated_src.amnezia_wg_privkey.clone();
            }
            if src.amnezia_xray_uuid.trim().is_empty()
                && !res.updated_src.amnezia_xray_uuid.trim().is_empty()
            {
                src.amnezia_xray_uuid = res.updated_src.amnezia_xray_uuid.clone();
            }
            if res.updated_src.amnezia_premium_meta.is_some() {
                src.amnezia_premium_meta = res.updated_src.amnezia_premium_meta.clone();
            }
            if res.updated_src.sub_expire_unix > 0 {
                src.sub_expire_unix = res.updated_src.sub_expire_unix;
            }
        }

        let prev_count = src.cached_nodes.len();
        let new_count = res.nodes.len();
        let issue_total = res.parse_issues.saturating_add(res.failed_entries);

        match disposition {
            SubResultDisposition::KeepLkgEmpty => {
                // Keep both cached LKG nodes and provider metadata intact when refresh yields 0 nodes.
                let reason = format!(
                    "Kept {prev_count} cached LKG nodes: refresh returned 0 usable nodes ({issue_total} parse/fetch issues)"
                );
                src.sub_guard_status = "kept_lkg_empty".to_string();
                src.sub_guard_reason = reason.clone();
                src.sub_impacted_sections = impacted_sections;
                src.sub_last_error = res.last_fetch_err.clone().unwrap_or(reason);
                outcome.skipped_nodes += res.skipped_count;
            }
            SubResultDisposition::KeepLkgPartialShrink => {
                // Keep both cached LKG nodes and provider metadata intact on partial/corrupt shrink.
                let reason = format!(
                    "Kept {prev_count} cached LKG nodes instead of {new_count} partial/corrupt nodes ({issue_total} parse/fetch issues)"
                );
                src.sub_guard_status = "kept_lkg_partial_shrink".to_string();
                src.sub_guard_reason = reason.clone();
                src.sub_impacted_sections = impacted_sections;
                src.sub_last_error = res.last_fetch_err.clone().unwrap_or(reason);
                outcome.skipped_nodes += res.skipped_count;
            }
            SubResultDisposition::Accept {
                persist_needed,
                core_reload_needed,
            } => {
                src.sub_title = res.updated_src.sub_title.clone();
                src.sub_support_url = res.updated_src.sub_support_url.clone();
                src.sub_web_page_url = res.updated_src.sub_web_page_url.clone();
                src.sub_announce = res.updated_src.sub_announce.clone();
                src.sub_upload_bytes = res.updated_src.sub_upload_bytes;
                src.sub_download_bytes = res.updated_src.sub_download_bytes;
                src.sub_total_bytes = res.updated_src.sub_total_bytes;
                src.sub_expire_unix = res.updated_src.sub_expire_unix;
                if src.sub_preferred_user_agent != res.updated_src.sub_preferred_user_agent {
                    src.sub_preferred_user_agent = res.updated_src.sub_preferred_user_agent.clone();
                }
                if src.subscription_update_interval.trim().is_empty()
                    && !res
                        .updated_src
                        .subscription_update_interval
                        .trim()
                        .is_empty()
                {
                    src.subscription_update_interval =
                        res.updated_src.subscription_update_interval.clone();
                }
                if core_reload_needed {
                    outcome.core_reload_needed = true;
                }
                if persist_needed {
                    outcome.persist_needed = true;
                    src.cached_nodes = res.nodes.clone();
                }
                src.last_updated_unix = finish_ts;
                src.sub_last_error.clear();
                src.sub_guard_status.clear();
                src.sub_guard_reason.clear();
                src.sub_impacted_sections.clear();
                outcome.updated_sources += 1;
                outcome.accepted_nodes += res.nodes.len();
                outcome.skipped_nodes += res.skipped_count;
            }
            SubResultDisposition::RecordEmptyNoLkg => {
                src.sub_guard_status.clear();
                src.sub_guard_reason.clear();
                src.sub_impacted_sections.clear();
                src.sub_last_error = res.last_fetch_err.clone().unwrap_or_else(|| {
                    "Не удалось загрузить или разобрать узлы подписки".to_string()
                });
                outcome.skipped_nodes += res.skipped_count;
            }
        }

        outcome.applied_source_ids.push(src.id.clone());
    }

    outcome
}

pub(super) fn parse_http_url_host_port(url: &str) -> Option<(String, u16)> {
    let trimmed = url.trim();
    let (default_port, after_scheme) = if let Some(rest) = trimmed.strip_prefix("https://") {
        (443u16, rest)
    } else {
        let rest = trimmed.strip_prefix("http://")?;
        (80u16, rest)
    };
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(after_scheme);
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, hp)| hp)
        .trim();
    if host_port.is_empty() {
        return None;
    }
    if let Some(rest) = host_port.strip_prefix('[') {
        let (ip_part, after_bracket) = rest.split_once(']')?;
        let port = after_bracket
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .filter(|p| *p > 0)
            .unwrap_or(default_port);
        return Some((ip_part.trim().to_string(), port));
    }
    if let Some((h, p_str)) = host_port.rsplit_once(':')
        && let Ok(port) = p_str.parse::<u16>()
        && port > 0
    {
        return Some((h.trim().to_string(), port));
    }
    Some((host_port.to_string(), default_port))
}

pub(super) fn should_tick_lkg_promotion(
    live: &crate::store::LiveTelemetry,
    core_alive: bool,
    manually_stopped: bool,
) -> bool {
    live.lkg_observing
        && core_alive
        && !manually_stopped
        && live.core_fail_streak == 0
        && live.dns_fail_streak == 0
        && !live.safe_minimal_active
        && !live.config_drift
}

pub(super) fn normalize_bootstrap_dns_addr(raw: &str) -> Option<std::net::SocketAddr> {
    let mut t = raw.trim();
    for pfx in ["udp://", "tcp://"] {
        if let Some(rest) = t.strip_prefix(pfx) {
            t = rest;
        }
    }
    if t.contains("://") || t.is_empty() {
        return None;
    }
    if let Ok(sock) = t.parse::<std::net::SocketAddr>() {
        return Some(sock);
    }
    let ip_str = t.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = ip_str.parse::<std::net::IpAddr>() {
        return Some(std::net::SocketAddr::new(ip, 53));
    }
    None
}

pub(super) fn collect_section_source_ids(
    candidate: &crate::store::RouterStoreData,
    section_id: &str,
    visited_sections: &mut HashSet<String>,
    out_sources: &mut HashSet<String>,
) {
    if !visited_sections.insert(section_id.to_string()) {
        return;
    }
    let Some(sec) = candidate.sections.iter().find(|s| s.id == section_id) else {
        return;
    };
    for r in &sec.outbound_source_refs {
        let t = r.trim();
        if !t.is_empty() {
            out_sources.insert(t.to_string());
        }
    }
    let mut group_ids: Vec<&str> = Vec::new();
    if !sec.outbound_group_ref.trim().is_empty() {
        group_ids.push(sec.outbound_group_ref.trim());
    }
    for gref in &sec.outbound_group_refs {
        let g = gref.trim();
        if !g.is_empty() {
            group_ids.push(g);
        }
    }
    for gid in group_ids {
        if let Some(grp) = candidate.outbound_groups.iter().find(|g| g.id == gid) {
            for r in grp
                .primary_refs
                .iter()
                .chain(grp.backup_refs.iter())
                .chain(grp.source_refs.iter())
            {
                let t = r.trim();
                if !t.is_empty() {
                    out_sources.insert(t.to_string());
                }
            }
        } else {
            out_sources.insert(gid.to_string());
        }
    }
    for bref in &sec.balancer_refs {
        let bid = bref.trim();
        if let Some(bal) = candidate.balancers.iter().find(|b| b.id == bid) {
            for r in &bal.balancer_pool {
                let t = r.trim();
                if !t.is_empty() {
                    out_sources.insert(t.to_string());
                }
            }
        }
    }
    for sub_sec in &sec.section_refs {
        let sid = sub_sec.trim();
        if !sid.is_empty() {
            collect_section_source_ids(candidate, sid, visited_sections, out_sources);
        }
    }
}

pub(super) fn resolve_subscription_target_ids(
    candidate: &crate::store::RouterStoreData,
    target: &str,
) -> Option<HashSet<String>> {
    let t = target.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("all") || t == "*" {
        return None;
    }
    if let Some(src) = candidate.outbound_sources.iter().find(|s| s.id == t) {
        let mut ids = HashSet::from([src.id.clone()]);
        for dep in &src.merged_subscription_ids {
            ids.insert(dep.clone());
        }
        return Some(ids);
    }
    if let Some(src_ci) = candidate
        .outbound_sources
        .iter()
        .find(|s| s.id.eq_ignore_ascii_case(t))
    {
        let mut ids = HashSet::from([src_ci.id.clone()]);
        for dep in &src_ci.merged_subscription_ids {
            ids.insert(dep.clone());
        }
        return Some(ids);
    }
    if let Some(sec) = candidate
        .sections
        .iter()
        .find(|s| s.id == t || s.id.eq_ignore_ascii_case(t))
    {
        let mut visited = HashSet::new();
        let mut out = HashSet::new();
        collect_section_source_ids(candidate, &sec.id, &mut visited, &mut out);
        return Some(out);
    }
    Some(HashSet::from([t.to_string()]))
}

pub(super) fn compute_subscription_jitter_offset(
    interval_secs: u64,
    raw_jitter: &str,
    seed: &str,
) -> i64 {
    let trimmed = raw_jitter.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed == "0" || trimmed == "0%" {
        return 0;
    }
    let max_jitter = if let Some(pct_str) = trimmed.strip_suffix('%') {
        let pct = pct_str.trim().parse::<u64>().unwrap_or(0).min(50);
        interval_secs.saturating_mul(pct) / 100
    } else if let Some(m) = trimmed.strip_suffix('m') {
        m.trim().parse::<u64>().unwrap_or(0).saturating_mul(60)
    } else if let Some(h) = trimmed.strip_suffix('h') {
        h.trim().parse::<u64>().unwrap_or(0).saturating_mul(3600)
    } else if let Some(s) = trimmed.strip_suffix('s') {
        s.trim().parse::<u64>().unwrap_or(0)
    } else if let Ok(bare) = trimmed.parse::<u64>() {
        if bare <= 50 {
            interval_secs.saturating_mul(bare) / 100
        } else {
            bare
        }
    } else {
        0
    }
    .min(interval_secs / 2);
    if max_jitter == 0 {
        return 0;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in seed.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let span = max_jitter.saturating_mul(2).saturating_add(1);
    (hash % span) as i64 - max_jitter as i64
}

/// Whether an enabled subscription source is due for its next network check.
/// `last_attempt` is the in-memory timestamp of the previous attempt, which
/// keeps an unchanged body from being fetched again before the interval ends.
pub(super) fn subscription_source_is_due(
    src: &crate::store::OutboundSource,
    last_attempt: i64,
    now: i64,
) -> bool {
    if !src.enabled
        || src.source_type != "subscription"
        || (src.subscription_urls.is_empty() && src.merged_subscription_ids.is_empty())
        || !src.subscription_update_enabled
    {
        return false;
    }
    let base_interval = parse_subscription_interval_secs(&src.subscription_update_interval);
    let jitter_offset =
        compute_subscription_jitter_offset(base_interval, &src.subscription_update_jitter, &src.id);
    let interval_secs = (base_interval as i64 + jitter_offset).max(300);
    let effective_last = src.last_updated_unix.max(last_attempt);
    if src.cached_nodes.is_empty() {
        effective_last <= 0 || now.saturating_sub(effective_last) >= interval_secs.min(900)
    } else {
        effective_last <= 0 || now.saturating_sub(effective_last) >= interval_secs
    }
}

pub(crate) fn read_inbound_port_from_config(config_path: &str, tag: &str) -> Option<u16> {
    let resolved = CoreManager::candidate_runtime_core_config_paths(config_path)
        .into_iter()
        .find(|p| p.is_file())?;
    let raw = std::fs::read_to_string(&resolved).ok()?;
    let val = crate::yaml_codec::parse_json_or_yaml(&raw)?;
    let inbounds = val
        .get("inbounds")
        .or_else(|| val.get("listeners"))
        .and_then(Value::as_array)?;
    inbounds.iter().find_map(|inb| {
        let item_tag = inb
            .get("tag")
            .or_else(|| inb.get("id"))
            .and_then(Value::as_str);
        if item_tag == Some(tag) {
            inb.get("listen_port")
                .or_else(|| inb.get("port"))
                .and_then(Value::as_u64)
                .and_then(|p| u16::try_from(p).ok())
                .filter(|p| *p > 0)
                .or_else(|| {
                    inb.get("listen")
                        .and_then(Value::as_str)
                        .and_then(|s| s.rsplit_once(':'))
                        .and_then(|(_, p)| p.trim().parse::<u16>().ok())
                        .filter(|p| *p > 0)
                })
        } else {
            None
        }
    })
}

pub(super) fn read_service_mixed_port_from_config(config_path: &str) -> Option<u16> {
    read_inbound_port_from_config(config_path, "service-mixed-in")
}

pub(super) fn parse_subscription_interval_secs(raw: &str) -> u64 {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty()
        || matches!(
            trimmed.as_str(),
            "0" | "0s" | "0m" | "0h" | "0d" | "off" | "disabled" | "none" | "never"
        )
    {
        return 6 * 3600;
    }
    let (num_str, mult) = if let Some(n) = trimmed.strip_suffix('d') {
        (n, 86_400u64)
    } else if let Some(n) = trimmed.strip_suffix('h') {
        (n, 3_600u64)
    } else if let Some(n) = trimmed.strip_suffix('m') {
        (n, 60u64)
    } else if let Some(n) = trimmed.strip_suffix('s') {
        (n, 1u64)
    } else {
        let bare = trimmed.parse::<u64>().unwrap_or(6);
        if bare == 0 {
            return 6 * 3600;
        }
        let secs = if bare < 200 {
            bare.saturating_mul(3600)
        } else {
            bare
        };
        return secs.max(300);
    };
    let n = num_str.trim().parse::<u64>().unwrap_or(6);
    if n == 0 {
        return 6 * 3600;
    }
    n.saturating_mul(mult).max(300)
}

#[cfg(test)]
mod subscription_auto_update_tests {
    use super::*;

    #[test]
    fn test_build_subscription_refresh_snapshot_auto_only_skips_disabled_auto_update() {
        let mut store = crate::store::RouterStoreData::empty_base();
        store.outbound_sources = vec![
            crate::store::OutboundSource {
                id: "sub_manual".to_string(),
                enabled: true,
                source_type: "subscription".to_string(),
                subscription_update_enabled: false,
                subscription_urls: vec!["https://example.org/manual".to_string()],
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "sub_auto".to_string(),
                enabled: true,
                source_type: "subscription".to_string(),
                subscription_update_enabled: true,
                subscription_urls: vec!["https://example.org/auto".to_string()],
                ..Default::default()
            },
        ];

        let auto_snap = build_subscription_refresh_snapshot_filtered(&store, "", true);
        let auto_ids: Vec<&str> = auto_snap.sources.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(auto_ids, vec!["sub_auto"]);

        let manual_snap = build_subscription_refresh_snapshot_filtered(&store, "", false);
        assert_eq!(manual_snap.sources.len(), 2);
    }
}
