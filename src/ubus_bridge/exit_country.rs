use super::*;

pub(super) const EXIT_COUNTRY_CACHE_TTL_SECS: u64 = 120;
pub(super) const EXIT_COUNTRY_CACHE_MAX_ENTRIES: usize = 256;
pub(super) const EXIT_COUNTRY_DEFAULT_CACHE_KEY: &str = "__default__";

#[derive(Debug, Clone)]
pub(super) struct ExitCountryCache {
    pub(super) active_node: String,
    pub(super) country_code: String,
    pub(super) ip: String,
    pub(super) source: String,
    pub(super) checked_at: u64,
    pub(super) cached_at: std::time::Instant,
}

impl ExitCountryCache {
    pub(super) fn is_valid_for(&self, active_node: &str, refresh: bool, ttl: Duration) -> bool {
        !refresh
            && self.active_node == active_node
            && !self.country_code.is_empty()
            && self.cached_at.elapsed() < ttl
    }
}

pub(super) type ExitCountryCacheMap =
    std::collections::HashMap<String, (ExitCountryCache, u64, u64)>;

pub(super) static EXIT_COUNTRY_CACHE: OnceLock<tokio::sync::Mutex<ExitCountryCacheMap>> =
    OnceLock::new();

pub(super) fn exit_country_cache_slot() -> &'static tokio::sync::Mutex<ExitCountryCacheMap> {
    EXIT_COUNTRY_CACHE.get_or_init(|| tokio::sync::Mutex::new(std::collections::HashMap::new()))
}

pub(super) fn exit_country_cache_key(active_node: &str) -> String {
    let trimmed = active_node.trim();
    if trimmed.is_empty() {
        EXIT_COUNTRY_DEFAULT_CACHE_KEY.to_string()
    } else {
        trimmed.to_string()
    }
}

pub(super) fn exit_country_cache_get(
    cache: &ExitCountryCacheMap,
    active_node: &str,
    store_gen: u64,
    cred_epoch: u64,
    refresh: bool,
    ttl: Duration,
) -> Option<ExitCountryCache> {
    if refresh {
        return None;
    }
    let key = exit_country_cache_key(active_node);
    let (entry, cached_gen, cached_epoch) = cache.get(&key)?;
    if *cached_gen == store_gen
        && *cached_epoch == cred_epoch
        && entry.is_valid_for(active_node, refresh, ttl)
    {
        Some(entry.clone())
    } else {
        None
    }
}

pub(super) fn exit_country_cache_insert(
    cache: &mut ExitCountryCacheMap,
    entry: ExitCountryCache,
    store_gen: u64,
    cred_epoch: u64,
    ttl: Duration,
    max_entries: usize,
) {
    let key = exit_country_cache_key(&entry.active_node);
    cache.retain(|k, (cached, cached_gen, cached_epoch)| {
        k != &key
            && *cached_gen == store_gen
            && *cached_epoch == cred_epoch
            && cached.cached_at.elapsed() < ttl
    });
    while max_entries > 0 && cache.len() >= max_entries {
        let Some(oldest_key) = cache
            .iter()
            .min_by_key(|(_, (cached, _, _))| cached.cached_at)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        cache.remove(&oldest_key);
    }
    if max_entries > 0 {
        cache.insert(key, (entry, store_gen, cred_epoch));
    }
}

pub(super) fn normalize_iso_country_code(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_uppercase();
    if trimmed.len() == 2 && trimmed.bytes().all(|b| b.is_ascii_uppercase()) && trimmed != "XX" {
        Some(trimmed)
    } else {
        None
    }
}

pub(super) fn normalize_valid_ip(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return None;
    }
    trimmed
        .parse::<std::net::IpAddr>()
        .ok()
        .map(|ip| ip.to_string())
}

/// Parse Cloudflare `/cdn-cgi/trace` plain-text response into `(ip, country_code)`.
pub fn parse_cloudflare_trace(raw: &str) -> Option<(String, String)> {
    let mut ip: Option<String> = None;
    let mut loc: Option<String> = None;
    for line in raw.lines() {
        let Some((k, v)) = line.trim().split_once('=') else {
            continue;
        };
        match k.trim() {
            "ip" => ip = normalize_valid_ip(v),
            "loc" => loc = normalize_iso_country_code(v),
            _ => {}
        }
        if ip.is_some() && loc.is_some() {
            break;
        }
    }
    match (ip, loc) {
        (Some(ip), Some(loc)) => Some((ip, loc)),
        _ => None,
    }
}

/// Parse `https://ipwho.is/` JSON response into `(ip, country_code)`.
pub fn parse_ipwhois_json(raw: &str) -> Option<(String, String)> {
    let val: Value = serde_json::from_str(raw.trim()).ok()?;
    if val.get("success").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let ip = val
        .get("ip")
        .and_then(Value::as_str)
        .and_then(normalize_valid_ip)?;
    let country_code = val
        .get("country_code")
        .and_then(Value::as_str)
        .and_then(normalize_iso_country_code)?;
    Some((ip, country_code))
}

pub(super) fn parse_clash_exit_probe_json(val: &Value) -> Option<(String, String)> {
    for family_key in ["ipv4", "ipv6"] {
        let Some(obj) = val.get(family_key).and_then(Value::as_object) else {
            continue;
        };
        let ip = obj
            .get("address")
            .or_else(|| obj.get("ip"))
            .and_then(Value::as_str)
            .and_then(normalize_valid_ip);
        let cc = obj
            .get("country")
            .or_else(|| obj.get("country_code"))
            .or_else(|| obj.get("loc"))
            .and_then(Value::as_str)
            .and_then(normalize_iso_country_code);
        if let (Some(ip), Some(cc)) = (ip, cc) {
            return Some((ip, cc));
        }
    }
    None
}

pub(super) fn format_mixed_proxy_url_from_inbound(inb: &Value) -> Option<String> {
    let ty = inb.get("type").and_then(Value::as_str).unwrap_or("");
    if !matches!(ty, "mixed" | "http" | "socks") {
        return None;
    }
    let port = crate::yaml_codec::extract_inbound_port(inb)?;
    let scheme = if ty == "socks" { "socks5h" } else { "http" };
    if let Some(user) = inb
        .get("users")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
    {
        let u = user.get("username").and_then(Value::as_str).unwrap_or("");
        let p = user.get("password").and_then(Value::as_str).unwrap_or("");
        if !u.is_empty() {
            let eu = url_encode_component(u);
            let ep = url_encode_component(p);
            return Some(format!("{scheme}://{eu}:{ep}@127.0.0.1:{port}"));
        }
    }
    Some(format!("{scheme}://127.0.0.1:{port}"))
}

pub(super) fn resolve_section_mixed_proxy_url_from_raw(
    d: &crate::store::RouterStoreData,
    raw_cfg: Option<&str>,
    section_id: &str,
) -> Option<String> {
    if section_id.trim().is_empty() {
        return None;
    }
    let expected_tag = format!("mixed-sec-{}", section_id.trim());
    if let Some(raw) = raw_cfg
        && let Some(val) = crate::yaml_codec::parse_json_or_yaml(raw)
        && let Some(inbounds) = val
            .get("inbounds")
            .or_else(|| val.get("listeners"))
            .and_then(Value::as_array)
        && let Some(inb) = inbounds
            .iter()
            .find(|inb| crate::yaml_codec::extract_inbound_tag(inb) == expected_tag.as_str())
        && let Some(url) = format_mixed_proxy_url_from_inbound(inb)
    {
        return Some(url);
    }
    d.sections
        .iter()
        .find(|s| {
            s.enabled && s.id == section_id && s.mixed_proxy_enabled && s.mixed_proxy_port > 0
        })
        .map(|s| {
            if s.mixed_proxy_auth_enabled && !s.mixed_proxy_username.is_empty() {
                let eu = url_encode_component(&s.mixed_proxy_username);
                let ep = url_encode_component(&s.mixed_proxy_password);
                format!("http://{eu}:{ep}@127.0.0.1:{}", s.mixed_proxy_port)
            } else {
                format!("http://127.0.0.1:{}", s.mixed_proxy_port)
            }
        })
}

pub(super) fn resolve_section_mixed_proxy_url(
    d: &crate::store::RouterStoreData,
    section_id: &str,
) -> Option<String> {
    let raw = crate::core_mgr::CoreManager::candidate_runtime_core_config_paths(
        &d.settings.core_config_path,
    )
    .into_iter()
    .find_map(|p| std::fs::read_to_string(p).ok());
    resolve_section_mixed_proxy_url_from_raw(d, raw.as_deref(), section_id)
}

pub(super) fn is_exit_proxy_section(sec: &crate::store::RoutingSection) -> bool {
    if !sec.enabled {
        return false;
    }
    let action = sec.action.trim().to_ascii_lowercase();
    if matches!(
        action.as_str(),
        "bypass" | "block" | "direct" | "hosts" | "dns" | "desync" | "reject"
    ) {
        return false;
    }
    let conn_type = sec.connection_type.trim().to_ascii_lowercase();
    !matches!(
        conn_type.as_str(),
        "bypass"
            | "block"
            | "direct"
            | "hosts"
            | "dns"
            | "desync"
            | "zapret"
            | "zapret2"
            | "byedpi"
            | "reject"
    )
}

pub(super) fn resolve_primary_exit_section_id_with_proxies(
    d: &crate::store::RouterStoreData,
    proxies_map: Option<&Map<String, Value>>,
    requested_node: Option<&str>,
) -> String {
    if let Some(req) = requested_node.map(str::trim).filter(|s| !s.is_empty()) {
        let base = req
            .strip_prefix("sel-")
            .or_else(|| req.strip_suffix("-out"))
            .unwrap_or(req);
        if let Some(sec) = d.sections.iter().find(|s| {
            s.enabled && (s.id == base || s.id == req || req.starts_with(&format!("bal-{}-", s.id)))
        }) {
            return sec.id.clone();
        }
        if let Some(sec) = d
            .sections
            .iter()
            .find(|s| s.enabled && s.active_selected_tag.trim() == req)
        {
            return sec.id.clone();
        }
    }
    if let Some(map) = proxies_map
        && let Some(sec) = d.sections.iter().find(|s| {
            if !is_exit_proxy_section(s) {
                return false;
            }
            let group = resolve_clash_group_for_target(d, Some(map), &s.id);
            map.contains_key(&group)
        })
    {
        return sec.id.clone();
    }
    d.sections
        .iter()
        .find(|s| is_exit_proxy_section(s))
        .map(|s| s.id.clone())
        .unwrap_or_else(|| "Main".to_string())
}

pub(super) fn resolve_primary_exit_section_id(
    d: &crate::store::RouterStoreData,
    requested_node: Option<&str>,
) -> String {
    resolve_primary_exit_section_id_with_proxies(d, None, requested_node)
}

pub(super) fn resolve_local_proxy_url_from_core_config(
    d: &crate::store::RouterStoreData,
) -> Option<String> {
    // 1. Inspect core config (YAML or JSON) for local mixed/http/socks inbounds
    let raw_opt = crate::core_mgr::CoreManager::candidate_runtime_core_config_paths(
        &d.settings.core_config_path,
    )
    .into_iter()
    .find_map(|p| std::fs::read_to_string(p).ok());
    if let Some(raw) = raw_opt
        && let Some(val) = crate::yaml_codec::parse_json_or_yaml(&raw)
        && let Some(inbounds) = val
            .get("inbounds")
            .or_else(|| val.get("listeners"))
            .and_then(Value::as_array)
    {
        let mut preferred: Option<(&str, u16)> = None;
        let mut fallback: Option<(&str, u16)> = None;
        for inb in inbounds {
            let ty = inb.get("type").and_then(Value::as_str).unwrap_or("");
            if !matches!(ty, "mixed" | "http" | "socks") {
                continue;
            }
            let Some(port) = crate::yaml_codec::extract_inbound_port(inb) else {
                continue;
            };
            let tag = crate::yaml_codec::extract_inbound_tag(inb);
            if matches!(tag, "service-mixed-in" | "client-mixed-in" | "mixed-in") {
                preferred = Some((ty, port));
                break;
            }
            if fallback.is_none() {
                fallback = Some((ty, port));
            }
        }
        if let Some((ty, port)) = preferred.or(fallback) {
            let scheme = if ty == "socks" { "socks5h" } else { "http" };
            return Some(format!("{scheme}://127.0.0.1:{port}"));
        }
    }

    // 2. Fallback to any enabled section's configured mixed_proxy_port
    if let Some(port) = d
        .sections
        .iter()
        .find(|s| s.enabled && s.mixed_proxy_enabled && s.mixed_proxy_port > 0)
        .map(|s| s.mixed_proxy_port)
    {
        return Some(format!("http://127.0.0.1:{port}"));
    }

    None
}

pub(super) fn resolve_active_exit_node_tag_from_proxies(
    d: &crate::store::RouterStoreData,
    proxies_map: Option<&Map<String, Value>>,
    requested_node: Option<&str>,
) -> String {
    if let Some(node) = requested_node.map(str::trim).filter(|s| !s.is_empty()) {
        return node.to_string();
    }
    if let Some(map) = proxies_map {
        let primary_target = resolve_primary_exit_section_id_with_proxies(d, Some(map), None);
        let mut cur = resolve_clash_group_for_target(d, Some(map), &primary_target);
        if map.contains_key(&cur) {
            let mut visited = std::collections::HashSet::new();
            visited.insert(cur.clone());
            for _ in 0..8 {
                let Some(next) = map
                    .get(&cur)
                    .and_then(|v| v.get("now"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != cur)
                else {
                    break;
                };
                if !visited.insert(next.to_string()) {
                    break;
                }
                cur = next.to_string();
            }
            if !cur.is_empty() {
                return cur;
            }
        }
    }
    d.sections
        .iter()
        .find(|s| is_exit_proxy_section(s) && !s.active_selected_tag.trim().is_empty())
        .map(|s| s.active_selected_tag.trim().to_string())
        .unwrap_or_default()
}

pub(super) async fn resolve_active_exit_node_tag(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    requested_node: Option<&str>,
) -> String {
    if let Some(node) = requested_node.map(str::trim).filter(|s| !s.is_empty()) {
        return node.to_string();
    }
    let proxies_val = core.clash_request("GET", "/proxies", None).await.ok();
    let proxies_map = proxies_val
        .as_ref()
        .and_then(|v| v.get("proxies"))
        .and_then(Value::as_object);
    let d = state.data.read().await;
    resolve_active_exit_node_tag_from_proxies(&d, proxies_map, requested_node)
}

pub(super) async fn run_exit_country_curl_probe(
    url: &str,
    proxy_url: Option<&str>,
) -> Result<String, String> {
    let mut cmd = Command::new(crate::diagnostics::resolve_curl_bin().await);
    cmd.args(["--silent", "--show-error", "--max-time", "4"]);
    if let Some(proxy) = proxy_url.filter(|s| !s.trim().is_empty()) {
        cmd.args(["-x", proxy]);
    }
    cmd.arg(url).kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(6), cmd.output())
        .await
        .map_err(|_| format!("probe timed out for {url}"))?
        .map_err(|e| format!("failed to invoke curl: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            let code = out
                .status
                .code()
                .map_or_else(|| "signal".to_string(), |c| c.to_string());
            format!("curl exited with {code}")
        } else {
            stderr
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Determine actual outbound exit IP and ISO country code with RAM caching (TTL 120s).
pub async fn get_exit_country(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    refresh: bool,
    requested_node: Option<&str>,
) -> Value {
    let store_gen = state.store_generation();
    let cred_epoch = CoreManager::clash_cred_epoch();
    let requested_trimmed = requested_node.map(str::trim).filter(|s| !s.is_empty());
    let has_explicit_proxy_node =
        requested_trimmed.is_some_and(|n| !n.eq_ignore_ascii_case("direct"));
    let active_node = resolve_active_exit_node_tag(state, core, requested_trimmed).await;
    let ttl = Duration::from_secs(EXIT_COUNTRY_CACHE_TTL_SECS);

    {
        let guard = exit_country_cache_slot().lock().await;
        if let Some(entry) =
            exit_country_cache_get(&guard, &active_node, store_gen, cred_epoch, refresh, ttl)
        {
            return json!({
                "ok": true,
                "country_code": entry.country_code,
                "ip": entry.ip,
                "active_node": entry.active_node,
                "source": entry.source,
                "checked_at": entry.checked_at,
                "cached": true,
                "error": "",
            });
        }
    }

    let is_direct_exit = active_node.is_empty() || active_node.eq_ignore_ascii_case("direct");
    let mut last_err = String::new();
    let mut resolved: Option<(String, String, &'static str)> = None;

    if !is_direct_exit {
        let mut exit_candidates = vec![active_node.clone()];
        if let Some(req) = requested_trimmed
            && !exit_candidates.iter().any(|c| c == req)
        {
            exit_candidates.push(req.to_string());
        }
        for candidate in &exit_candidates {
            let probe = core.probe_node_exit_ip(candidate).await;
            if let Some((ip, cc)) = parse_clash_exit_probe_json(&probe) {
                resolved = Some((ip, cc, "clash-exit"));
                break;
            }
            if let Some(err) = probe.get("error").and_then(Value::as_str)
                && !err.trim().is_empty()
            {
                last_err = err.trim().to_string();
            } else if let Some(msg) = probe
                .get("ipv4")
                .and_then(|v| v.get("error"))
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                last_err = msg.trim().to_string();
            }
        }
    }

    if resolved.is_none() && !has_explicit_proxy_node {
        let proxy_url = {
            let d = state.data.read().await;
            if is_direct_exit {
                resolve_local_proxy_url_from_core_config(&d)
            } else {
                let target_section_id =
                    resolve_primary_exit_section_id(&d, Some(active_node.as_str()));
                resolve_section_mixed_proxy_url(&d, &target_section_id)
            }
        };

        if is_direct_exit || proxy_url.is_some() {
            match run_exit_country_curl_probe(
                "https://cloudflare.com/cdn-cgi/trace",
                proxy_url.as_deref(),
            )
            .await
            {
                Ok(raw) => {
                    if let Some((ip, cc)) = parse_cloudflare_trace(&raw) {
                        resolved = Some((ip, cc, "cloudflare"));
                    } else {
                        last_err = "cloudflare trace response missing ip/loc".to_string();
                    }
                }
                Err(e) => {
                    last_err = e;
                }
            }

            if resolved.is_none() {
                match run_exit_country_curl_probe("https://ipwho.is/", proxy_url.as_deref()).await {
                    Ok(raw) => {
                        if let Some((ip, cc)) = parse_ipwhois_json(&raw) {
                            resolved = Some((ip, cc, "ipwhois"));
                        } else if last_err.is_empty() {
                            last_err = "ipwhois response missing ip/country_code".to_string();
                        } else {
                            last_err =
                                format!("{last_err}; ipwhois response missing ip/country_code");
                        }
                    }
                    Err(e) => {
                        if last_err.is_empty() {
                            last_err = e;
                        } else {
                            last_err = format!("{last_err}; {e}");
                        }
                    }
                }
            }
        }
    }

    if resolved.is_none() && last_err.is_empty() {
        last_err = format!("Failed to probe exit route for '{active_node}'");
    }

    let now_unix = crate::store::unix_now_u64();
    if let Some((ip, country_code, source)) = resolved {
        let entry = ExitCountryCache {
            active_node: active_node.clone(),
            country_code: country_code.clone(),
            ip: ip.clone(),
            source: source.to_string(),
            checked_at: now_unix,
            cached_at: std::time::Instant::now(),
        };
        {
            let mut guard = exit_country_cache_slot().lock().await;
            exit_country_cache_insert(
                &mut guard,
                entry,
                store_gen,
                cred_epoch,
                ttl,
                EXIT_COUNTRY_CACHE_MAX_ENTRIES,
            );
        }
        json!({
            "ok": true,
            "country_code": country_code,
            "ip": ip,
            "active_node": active_node,
            "source": source,
            "checked_at": now_unix,
            "cached": false,
            "error": "",
        })
    } else {
        json!({
            "ok": false,
            "country_code": "",
            "ip": "",
            "active_node": active_node,
            "source": "",
            "checked_at": now_unix,
            "cached": false,
            "error": last_err,
        })
    }
}
