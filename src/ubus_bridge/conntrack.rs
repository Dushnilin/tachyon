use super::*;

pub(crate) fn collect_infra_outbound_endpoints(
    d: &crate::store::RouterStoreData,
) -> (
    std::collections::HashSet<String>,
    std::collections::HashSet<String>,
) {
    let mut ips = std::collections::HashSet::new();
    let mut hosts = std::collections::HashSet::new();
    for ip in crate::config_gen::extract_fptn_server_ips(d) {
        push_infra_endpoint(&ip, &mut ips, &mut hosts);
    }
    for src in d.outbound_sources.iter().filter(|s| s.enabled) {
        for field in [
            &src.server,
            &src.wg_endpoint,
            &src.warp_server,
            &src.fptn_preferred_server,
            &src.csqtt_server,
            &src.csqtt_turn_server,
        ] {
            push_infra_endpoint(field, &mut ips, &mut hosts);
        }
        for node in &src.cached_nodes {
            push_infra_endpoint(&node.server, &mut ips, &mut hosts);
        }
        for link in &src.proxy_links {
            if let Some(parsed) = crate::config_gen::parse_proxy_uri(link, 0) {
                push_infra_endpoint(&parsed.server, &mut ips, &mut hosts);
            } else {
                push_infra_endpoint(link, &mut ips, &mut hosts);
            }
        }
        for raw_conf in src
            .amnezia_configs
            .iter()
            .map(String::as_str)
            .chain(std::iter::once(src.amnezia_conf_text.as_str()))
        {
            for line in raw_conf.lines() {
                if let Some((k, v)) = line.split_once('=')
                    && k.trim().eq_ignore_ascii_case("endpoint")
                {
                    push_infra_endpoint(v, &mut ips, &mut hosts);
                }
            }
        }
        for raw_json in src
            .outbound_jsons
            .iter()
            .map(String::as_str)
            .chain(src.masque_configs.iter().map(String::as_str))
            .chain(std::iter::once(src.custom_json.as_str()))
        {
            if !raw_json.trim().is_empty()
                && let Ok(val) = serde_json::from_str::<Value>(raw_json)
            {
                collect_infra_from_json_value(&val, &mut ips, &mut hosts);
            }
        }
    }
    (ips, hosts)
}

pub(super) fn is_loopback_ip_str(ip: &str) -> bool {
    let t = ip.trim().trim_start_matches('[').trim_end_matches(']');
    t.is_empty()
        || t == "127.0.0.1"
        || t == "::1"
        || t == "0.0.0.0"
        || t == "::"
        || t.starts_with("127.")
}

pub(super) fn is_dns_only_core_connection(obj: &serde_json::Map<String, Value>) -> bool {
    let meta = obj.get("metadata").and_then(Value::as_object);
    if meta
        .and_then(|m| m.get("type"))
        .and_then(Value::as_str)
        .is_some_and(|t| t.trim().eq_ignore_ascii_case("dns"))
    {
        return true;
    }
    if let Some(chains) = obj.get("chains").and_then(Value::as_array)
        && !chains.is_empty()
        && chains.iter().all(|c| {
            c.as_str()
                .map(|s| s.trim().to_ascii_lowercase())
                .is_some_and(|s| s == "dns" || s == "dns-out")
        })
    {
        return true;
    }
    false
}

pub(crate) fn filter_core_connections_array(
    conns: &mut Vec<Value>,
    show_router_connections: bool,
    infra_ips: &std::collections::HashSet<String>,
    infra_hosts: &std::collections::HashSet<String>,
) {
    if show_router_connections {
        return;
    }
    conns.retain(|item| {
        let Some(obj) = item.as_object() else {
            return false;
        };
        if is_dns_only_core_connection(obj) {
            return false;
        }
        let Some(meta) = obj.get("metadata").and_then(Value::as_object) else {
            return true;
        };
        let src_ip = meta.get("sourceIP").and_then(Value::as_str).unwrap_or("");
        if is_loopback_ip_str(src_ip) {
            return false;
        }
        if meta
            .get("inbound")
            .and_then(Value::as_str)
            .is_some_and(|s| s.trim().eq_ignore_ascii_case("service-mixed-in"))
        {
            return false;
        }
        let dst_ip = meta
            .get("destinationIP")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if !dst_ip.is_empty() && infra_ips.contains(&dst_ip.to_ascii_lowercase()) {
            return false;
        }
        let host = meta
            .get("host")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .trim_end_matches('.')
            .to_ascii_lowercase();
        host.is_empty() || (!infra_hosts.contains(&host) && !infra_ips.contains(&host))
    });
}

pub(crate) async fn filter_core_connections_for_state(
    state: &Arc<AppState>,
    clash_val: &mut Value,
) {
    let (show_router_connections, infra_ips, infra_hosts) = {
        let d = state.data.read().await;
        let (ips, hosts) = collect_infra_outbound_endpoints(&d);
        (d.settings.show_router_connections, ips, hosts)
    };
    if let Some(conns) = clash_val
        .get_mut("connections")
        .and_then(Value::as_array_mut)
    {
        filter_core_connections_array(conns, show_router_connections, &infra_ips, &infra_hosts);
    }
}

#[cfg(test)]
pub(super) fn parse_conntrack_connections_text(
    raw: &str,
    ip_host_map: &std::collections::HashMap<String, String>,
    seen_tuples: &std::collections::HashSet<String>,
    seen_client_sockets: &std::collections::HashSet<String>,
    fakeip_cidr: Option<&str>,
    show_router_connections: bool,
    max_entries: usize,
) -> Vec<Value> {
    parse_conntrack_connections_text_with_infra(
        raw,
        ip_host_map,
        seen_tuples,
        seen_client_sockets,
        fakeip_cidr,
        show_router_connections,
        &std::collections::HashSet::new(),
        &std::collections::HashSet::new(),
        max_entries,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn parse_conntrack_connections_text_with_infra(
    raw: &str,
    ip_host_map: &std::collections::HashMap<String, String>,
    seen_tuples: &std::collections::HashSet<String>,
    seen_client_sockets: &std::collections::HashSet<String>,
    fakeip_cidr: Option<&str>,
    show_router_connections: bool,
    infra_ips: &std::collections::HashSet<String>,
    infra_hosts: &std::collections::HashSet<String>,
    max_entries: usize,
) -> Vec<Value> {
    let fakeip_cidr = fakeip_cidr.map(str::trim).filter(|c| !c.is_empty());
    let mut result = Vec::new();
    let mut local_seen = seen_tuples.clone();

    for line in raw.lines() {
        let mut proto = "";
        let mut tcp_closed = false;
        let mut in_meta = false;
        let mut orig_src = "";
        let mut orig_dst = "";
        let mut orig_sport = "";
        let mut orig_dport = "";
        let mut orig_bytes = 0u64;
        let mut reply_dst = "";
        let mut reply_bytes = 0u64;
        let mut src_seen = 0usize;
        let mut dst_seen = 0usize;
        let mut sport_seen = 0usize;
        let mut dport_seen = 0usize;
        let mut bytes_seen = 0usize;
        let mut mark_val = 0u32;

        for (idx, tok) in line.split_ascii_whitespace().enumerate() {
            if idx == 2 {
                proto = tok;
                if !proto.eq_ignore_ascii_case("tcp") && !proto.eq_ignore_ascii_case("udp") {
                    break;
                }
            } else if idx >= 3 {
                if !in_meta {
                    if tok.starts_with("src=") {
                        in_meta = true;
                    } else if proto.eq_ignore_ascii_case("tcp")
                        && matches!(
                            tok,
                            "TIME_WAIT"
                                | "CLOSE"
                                | "CLOSE_WAIT"
                                | "LAST_ACK"
                                | "FIN_WAIT"
                                | "FIN_WAIT2"
                        )
                    {
                        tcp_closed = true;
                        break;
                    }
                }
                if in_meta {
                    if let Some(v) = tok.strip_prefix("src=") {
                        src_seen += 1;
                        if src_seen == 1 {
                            orig_src = v;
                        }
                    } else if let Some(v) = tok.strip_prefix("dst=") {
                        dst_seen += 1;
                        if dst_seen == 1 {
                            orig_dst = v;
                        } else if dst_seen == 2 {
                            reply_dst = v;
                        }
                    } else if let Some(v) = tok.strip_prefix("sport=") {
                        sport_seen += 1;
                        if sport_seen == 1 {
                            orig_sport = v;
                        }
                    } else if let Some(v) = tok.strip_prefix("dport=") {
                        dport_seen += 1;
                        if dport_seen == 1 {
                            orig_dport = v;
                        }
                    } else if let Some(v) = tok.strip_prefix("bytes=") {
                        bytes_seen += 1;
                        if bytes_seen == 1 {
                            orig_bytes = v.parse::<u64>().unwrap_or(0);
                        } else if bytes_seen == 2 {
                            reply_bytes = v.parse::<u64>().unwrap_or(0);
                        }
                    } else if let Some(v) = tok.strip_prefix("mark=") {
                        mark_val = if let Some(hex) = v.strip_prefix("0x") {
                            u32::from_str_radix(hex, 16).unwrap_or(0)
                        } else {
                            v.parse::<u32>().unwrap_or(0)
                        };
                    }
                }
            }
        }
        if tcp_closed || (!proto.eq_ignore_ascii_case("tcp") && !proto.eq_ignore_ascii_case("udp"))
        {
            continue;
        }
        let proto = if proto.eq_ignore_ascii_case("tcp") {
            "tcp"
        } else {
            "udp"
        };
        if orig_src.is_empty()
            || orig_dst.is_empty()
            || orig_sport.is_empty()
            || orig_dport.is_empty()
        {
            continue;
        }
        if let Some(cidr) = fakeip_cidr
            && crate::store::ip_in_cidr(orig_dst, cidr)
        {
            continue;
        }
        let src_is_ts = is_tailscale_ip(orig_src);
        let dst_is_ts = is_tailscale_ip(orig_dst);
        let any_ts = src_is_ts || dst_is_ts;
        // Locally originated traffic is SNATed, so the reply destination equals the
        // original source. Such flows belong to the router itself and stay hidden
        // unless the user opted in.
        let router_origin = !reply_dst.is_empty() && reply_dst == orig_src;
        if (!is_public_routable_ip(orig_dst) && !any_ts)
            || (is_public_routable_ip(orig_src) && !router_origin)
            || orig_src.starts_with("127.")
            || orig_src == "::1"
            || (router_origin && !show_router_connections)
        {
            continue;
        }
        let is_infra_mark = (mark_val & 0x7c00_0000) != 0
            || mark_val == 0x2022
            || (mark_val & 0x0008_0000) != 0
            || (mark_val & 0x00ff_0000) == 0x0030_0000;
        if is_infra_mark {
            continue;
        }
        let resolved_host = ip_host_map.get(orig_dst).cloned().unwrap_or_default();
        if !show_router_connections
            && (orig_dport == "53"
                || infra_ips.contains(&orig_dst.to_ascii_lowercase())
                || (!resolved_host.is_empty()
                    && infra_hosts
                        .contains(&resolved_host.trim_end_matches('.').to_ascii_lowercase())))
        {
            continue;
        }
        let tkey = format!("{proto}|{orig_src}|{orig_sport}|{orig_dst}|{orig_dport}");
        if !local_seen.insert(tkey) {
            continue;
        }
        let skey = format!("{proto}|{orig_src}|{orig_sport}|{orig_dport}");
        if seen_client_sockets.contains(&skey) {
            continue;
        }
        let route_tag = if any_ts {
            if dst_is_ts {
                "tailscale-out"
            } else {
                "tailscale-in"
            }
        } else if orig_dport == "53" {
            "dns-out"
        } else {
            "direct-out"
        };
        let rule_str = format!("conntrack => {route_tag}");
        let mut meta = serde_json::Map::new();
        meta.insert("network".into(), json!(proto));
        meta.insert(
            "type".into(),
            json!(if any_ts { "tailscale" } else { "conntrack" }),
        );
        if any_ts {
            meta.insert("inbound".into(), json!("tailscale-ep"));
        }
        meta.insert("sourceIP".into(), json!(orig_src));
        meta.insert("sourcePort".into(), json!(orig_sport));
        meta.insert("destinationIP".into(), json!(orig_dst));
        meta.insert("destinationPort".into(), json!(orig_dport));
        meta.insert("host".into(), json!(resolved_host));
        result.push(json!({
            "id": format!("ct:{proto}:{orig_src}:{orig_sport}:{orig_dst}:{orig_dport}"),
            "dataSource": "conntrack",
            "upload": orig_bytes,
            "download": reply_bytes,
            "chains": [route_tag],
            "rule": rule_str,
            "rulePayload": "",
            "metadata": Value::Object(meta)
        }));
        if result.len() >= max_entries {
            break;
        }
    }
    result
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn read_pure_rust_conntrack_connections_with_infra(
    ip_host_map: &std::collections::HashMap<String, String>,
    seen_tuples: &std::collections::HashSet<String>,
    seen_client_sockets: &std::collections::HashSet<String>,
    fakeip_cidr: Option<&str>,
    show_router_connections: bool,
    infra_ips: &std::collections::HashSet<String>,
    infra_hosts: &std::collections::HashSet<String>,
    max_entries: usize,
) -> Vec<Value> {
    let Ok(raw) = std::fs::read_to_string("/proc/net/nf_conntrack") else {
        return Vec::new();
    };
    parse_conntrack_connections_text_with_infra(
        &raw,
        ip_host_map,
        seen_tuples,
        seen_client_sockets,
        fakeip_cidr,
        show_router_connections,
        infra_ips,
        infra_hosts,
        max_entries,
    )
}

pub(crate) async fn read_filtered_conntrack_for_state(
    state: &Arc<AppState>,
    limit: usize,
) -> Vec<Value> {
    let mut ip_host_map: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    if let Ok(raw_hosts) = std::fs::read_to_string("/tmp/tachyon_dns_hosts.json")
        && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw_hosts)
    {
        for (ip, dom) in map {
            if let Some(d) = dom.as_str()
                && !ip.is_empty()
                && !d.is_empty()
            {
                ip_host_map.insert(ip, d.to_string());
            }
        }
    }
    let (fakeip_cidr_owned, show_router_connections, infra_ips, infra_hosts) = {
        let d = state.data.read().await;
        let (ips, hosts) = collect_infra_outbound_endpoints(&d);
        (
            d.settings.fakeip_inet4_range.clone(),
            d.settings.show_router_connections,
            ips,
            hosts,
        )
    };
    let fakeip_cidr = (!fakeip_cidr_owned.trim().is_empty()).then_some(fakeip_cidr_owned.trim());
    read_pure_rust_conntrack_connections_with_infra(
        &ip_host_map,
        &std::collections::HashSet::new(),
        &std::collections::HashSet::new(),
        fakeip_cidr,
        show_router_connections,
        &infra_ips,
        &infra_hosts,
        limit,
    )
}
