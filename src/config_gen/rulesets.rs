use super::*;

pub(crate) fn find_local_initial_ruleset_path(
    rulesets_dir: &str,
    rs_tag: &str,
    base_url: &str,
) -> Option<String> {
    if !rulesets_dir.trim().is_empty() {
        let dir_str = rulesets_dir.trim();
        let mut roots: Vec<std::path::PathBuf> = vec![std::path::PathBuf::from(dir_str)];
        let rt_rulesets = crate::store::runtime_state_dir().join("rulesets");
        if !roots.contains(&rt_rulesets) {
            roots.push(rt_rulesets);
        }
        #[cfg(target_os = "linux")]
        {
            for extra in ["/tmp/tachyon-core/rulesets", "/etc/tachyon/rulesets"] {
                let ep = std::path::PathBuf::from(extra);
                if !roots.contains(&ep) {
                    roots.push(ep);
                }
            }
        }
        let mut candidates: Vec<String> = Vec::new();
        let mut push_cand = |c: String| {
            if !c.is_empty() && !candidates.contains(&c) {
                candidates.push(c);
            }
        };
        if rs_tag.starts_with("custom-")
            && let Some(ext) = ruleset_url_ext(base_url)
        {
            push_cand(format!("{rs_tag}.{ext}"));
        }
        if let Some(file_name) = base_url
            .split(['?', '#'])
            .next()
            .and_then(|u| u.rsplit('/').next())
            .map(str::trim)
            .filter(|n| !n.is_empty() && !n.contains(".."))
        {
            push_cand(file_name.to_string());
            if !file_name.starts_with("community-") {
                push_cand(format!("community-{file_name}"));
            }
        }
        if let Some(rest) = rs_tag.strip_prefix("trs-")
            && !rest.is_empty()
        {
            push_cand(format!("{rest}.trs"));
            if !rest.starts_with("community-") {
                push_cand(format!("community-{rest}.trs"));
            }
        } else if let Some(code) = rs_tag.strip_prefix("geoip-")
            && !code.is_empty()
        {
            push_cand(format!("geoip-{code}.srs"));
            push_cand(format!("community-geoip_{code}.trs"));
            push_cand(format!("geoip_{code}.trs"));
        } else if let Some(code) = rs_tag.strip_prefix("geosite-")
            && !code.is_empty()
        {
            push_cand(format!("geosite-{code}.srs"));
            push_cand(format!("community-geosite_{code}.trs"));
            push_cand(format!("geosite_{code}.trs"));
        }
        for root in roots {
            for name in &candidates {
                let p = root.join(name);
                if !p.is_file() {
                    continue;
                }
                let valid = if name.ends_with(".trs") {
                    crate::core_mgr::CoreManager::file_has_valid_trs_magic(&p)
                } else if name.ends_with(".srs") {
                    std::fs::read(&p).is_ok_and(|b| b.len() >= 4 && b.starts_with(b"SRS"))
                } else {
                    std::fs::metadata(&p).is_ok_and(|m| m.len() > 0)
                };
                if valid {
                    return Some(p.to_string_lossy().replace('\\', "/"));
                }
            }
        }
    }
    None
}

pub(super) fn is_trs_ruleset_ref(reference: &str) -> bool {
    let before_q = reference
        .split(['?', '#'])
        .next()
        .unwrap_or(reference)
        .trim()
        .to_ascii_lowercase();
    before_q.ends_with(".trs") || before_q.ends_with(".tsr")
}

pub(crate) fn parse_inline_ruleset_spec(raw: &str, enable_ipv6: bool) -> Option<Vec<Value>> {
    let body = raw
        .trim()
        .strip_prefix("inline:")
        .or_else(|| raw.trim().strip_prefix("INLINE:"))?
        .trim();
    if body.is_empty() {
        return None;
    }
    if body.starts_with('{') || body.starts_with('[') {
        let parsed: Value = serde_json::from_str(body).ok()?;
        let arr = match parsed {
            Value::Array(items) => items,
            obj @ Value::Object(_) => vec![obj],
            _ => return None,
        };
        let valid: Vec<Value> = arr.into_iter().filter(|v| v.is_object()).collect();
        return if valid.is_empty() { None } else { Some(valid) };
    }
    let mut exact = Vec::new();
    let mut suffix = Vec::new();
    let mut keyword = Vec::new();
    let mut regex = Vec::new();
    let mut cidrs = Vec::new();
    for tok in body
        .split([',', ';', '\n', '\r'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(cidr) = parse_valid_cidr_token(tok) {
            if enable_ipv6 || !cidr.contains(':') {
                push_unique_str(&mut cidrs, &cidr);
            }
            continue;
        }
        let lower = tok.to_ascii_lowercase();
        if lower.starts_with("full:") {
            push_unique_str(&mut exact, &normalize_domain_ascii(&tok[5..]));
        } else if lower.starts_with("domain:") {
            push_unique_str(&mut suffix, &normalize_domain_ascii(&tok[7..]));
        } else if lower.starts_with("domain_suffix:") {
            push_unique_str(&mut suffix, &normalize_domain_ascii(&tok[14..]));
        } else if lower.starts_with("keyword:") {
            push_unique_str(&mut keyword, &tok[8..].to_ascii_lowercase());
        } else if lower.starts_with("domain_keyword:") {
            push_unique_str(&mut keyword, &tok[15..].to_ascii_lowercase());
        } else if lower.starts_with("regex:") {
            push_unique_str(&mut regex, &tok[6..]);
        } else if lower.starts_with("domain_regex:") {
            push_unique_str(&mut regex, &tok[13..]);
        } else {
            push_unique_str(&mut suffix, &normalize_domain_ascii(tok));
        }
    }
    let mut out = Vec::new();
    if !exact.is_empty() || !suffix.is_empty() || !keyword.is_empty() || !regex.is_empty() {
        let mut m = Map::new();
        if !exact.is_empty() {
            m.set_val("domain", json!(exact));
        }
        if !suffix.is_empty() {
            m.set_val("domain_suffix", json!(suffix));
        }
        if !keyword.is_empty() {
            m.set_val("domain_keyword", json!(keyword));
        }
        if !regex.is_empty() {
            m.set_val("domain_regex", json!(regex));
        }
        out.push(Value::Object(m));
    }
    if !cidrs.is_empty() {
        out.push(json!({ "ip_cidr": cidrs }));
    }
    if out.is_empty() { None } else { Some(out) }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn register_remote_ruleset(
    rs_tags: &mut Vec<String>,
    rs_tag: String,
    base_url: String,
    update_interval: &str,
    rulesets_dir: &str,
    github_mirror: &str,
    rule_sets: &mut Vec<Value>,
    seen_rule_sets: &mut HashMap<String, bool>,
) {
    if !rs_tags.contains(&rs_tag) {
        rs_tags.push(rs_tag.clone());
    }
    if !seen_rule_sets.contains_key(&rs_tag) {
        seen_rule_sets.insert(rs_tag.clone(), true);
        let initial_path = find_local_initial_ruleset_path(rulesets_dir, &rs_tag, &base_url);
        let remote_url = crate::updater::apply_github_mirror(github_mirror, &base_url);
        let mut obj = json!({
            "tag": rs_tag,
            "type": "remote",
            "format": "binary",
            "url": remote_url,
            "http_client": DIRECT_DOWNLOAD_HTTP_CLIENT_TAG,
            "update_interval": update_interval
        });
        if let Some(m) = obj.as_object_mut() {
            if is_trs_ruleset_ref(&base_url) {
                m.set_bool("mmap", true);
                m.set_bool("delta_update", true);
            }
            if let Some(ip) = initial_path {
                m.set_val("initial_path", json!(ip));
            }
        }
        rule_sets.push(obj);
    }
}

pub(super) fn ensure_community_subnet_ruleset(
    rs_tags: &mut Vec<String>,
    service: &str,
    rulesets_dir: &str,
    rule_sets: &mut Vec<Value>,
    seen_rule_sets: &mut HashMap<String, bool>,
    enable_ipv6: bool,
) {
    let service_lc = service.trim().to_ascii_lowercase();
    if service_lc.is_empty() || !community_service_has_subnet_list(&service_lc) {
        return;
    }
    let canonical = canonical_community_subnet_service(&service_lc).to_ascii_lowercase();
    let sub_tag = format!("builtin-{canonical}-subnets-ruleset");
    if seen_rule_sets.contains_key(&sub_tag) {
        if !rs_tags.contains(&sub_tag) {
            rs_tags.push(sub_tag);
        }
        return;
    }

    let mut search_dirs: Vec<String> = Vec::new();
    let plat_paths = crate::platform::paths();
    let plat_rulesets = plat_paths.rulesets_dir.to_string_lossy().replace('\\', "/");
    let plat_share_rulesets = plat_paths
        .share_dir
        .join("rulesets")
        .to_string_lossy()
        .replace('\\', "/");
    let rt_rulesets = crate::store::runtime_state_dir()
        .join("rulesets")
        .to_string_lossy()
        .replace('\\', "/");
    for d in [
        rulesets_dir.trim(),
        rt_rulesets.as_str(),
        plat_rulesets.as_str(),
        plat_share_rulesets.as_str(),
        "/tmp/tachyon-core/rulesets",
        "/etc/tachyon/rulesets",
        "/usr/share/tachyon/rulesets",
    ] {
        if !d.is_empty() && !search_dirs.iter().any(|x| x == d) {
            search_dirs.push(d.to_string());
        }
    }

    let mut names = vec![service_lc.as_str()];
    if canonical != service_lc {
        names.push(canonical.as_str());
    }

    let mut content: Option<String> = None;
    'outer: for dir in &search_dirs {
        for name in &names {
            let path = std::path::Path::new(dir).join(format!("community-subnets-{name}.lst"));
            if let Ok(raw) = std::fs::read_to_string(&path)
                && !raw.trim().is_empty()
            {
                content = Some(raw);
                break 'outer;
            }
        }
    }
    let Some(raw) = content else {
        return;
    };

    let mut cidrs: Vec<String> = parse_valid_cidr_list(&raw);
    if !enable_ipv6 {
        cidrs.retain(|c| !c.contains(':'));
    }
    if cidrs.is_empty() {
        return;
    }

    let out_dir = if !rulesets_dir.trim().is_empty() && !rulesets_dir.trim().starts_with("/etc/") {
        rulesets_dir.trim()
    } else {
        "/tmp/tachyon-core/rulesets"
    };
    let json_path =
        std::path::Path::new(out_dir).join(format!("community-subnets-{canonical}-ruleset.json"));
    let doc = json!({
        "version": 3,
        "rules": [ { "ip_cidr": cidrs } ]
    });
    if let Ok(payload) = serde_json::to_vec(&doc)
        && crate::crypto_gen::write_file_if_changed(&json_path, &payload).is_ok()
    {
        let json_path_str = json_path.to_string_lossy().into_owned();
        seen_rule_sets.insert(sub_tag.clone(), true);
        rule_sets.push(json!({
            "tag": sub_tag,
            "type": "local",
            "format": "source",
            "path": json_path_str
        }));
        if !rs_tags.contains(&sub_tag) {
            rs_tags.push(sub_tag);
        }
    }
}

pub(crate) fn custom_ruleset_tag(prefix: &str, reference: &str) -> String {
    let before_q = reference.split(['?', '#']).next().unwrap_or(reference);
    let raw_name = before_q.rsplit(['/', '\\']).next().unwrap_or(before_q);
    let raw_stem = match raw_name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => raw_name,
    };
    let mut stem: String = raw_stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    stem = stem.trim_matches('-').to_string();
    if stem.len() > 24 {
        stem.truncate(24);
        stem = stem.trim_matches('-').to_string();
    }
    if stem.is_empty() {
        stem = "list".to_string();
    }
    let hex = crate::crypto_gen::sha256_bytes_hex(reference.as_bytes());
    let hash12 = &hex[..12];
    format!("custom-{prefix}-{stem}-{hash12}")
}

pub fn infer_ruleset_format(reference: &str) -> Option<&'static str> {
    let before_q = reference
        .split(['?', '#'])
        .next()
        .unwrap_or(reference)
        .trim();
    let last_seg = before_q.rsplit(['/', '\\']).next().unwrap_or(before_q);
    let (_, ext) = last_seg.rsplit_once('.')?;
    match ext.to_ascii_lowercase().as_str() {
        "json" => Some("source"),
        "trs" | "tsr" | "srs" => Some("binary"),
        "txt" | "lst" => Some("plain"),
        "adblock" | "hosts" => Some("adblock"),
        _ => None,
    }
}

pub(super) fn compile_plain_local_ruleset(
    src_path: &str,
    tag: &str,
    rulesets_dir: &str,
    enable_ipv6: bool,
) -> Option<String> {
    let raw = std::fs::read_to_string(src_path).ok()?;
    compile_plain_ruleset_text(&raw, tag, rulesets_dir, enable_ipv6)
}

pub(super) fn ruleset_json_out_dir(rulesets_dir: &str) -> &str {
    if !rulesets_dir.trim().is_empty() && !rulesets_dir.trim().starts_with("/etc/") {
        rulesets_dir.trim()
    } else {
        "/tmp/tachyon-core/rulesets"
    }
}

pub(super) fn effective_ruleset_update_interval(
    list_update_enabled: bool,
    raw_interval: &str,
) -> Option<String> {
    if !list_update_enabled {
        return None;
    }
    let norm = raw_interval.trim().to_ascii_lowercase();
    if matches!(norm.as_str(), "0" | "off" | "never" | "disabled") {
        return None;
    }
    if norm.len() >= 2
        && let Some(unit) = norm.chars().last()
        && matches!(unit, 'm' | 'h' | 'd')
        && let Ok(n) = norm[..norm.len() - 1].parse::<u32>()
        && n > 0
    {
        return Some(format!("{n}{unit}"));
    }
    Some("6h".to_string())
}

pub(crate) fn ruleset_url_ext(reference: &str) -> Option<String> {
    let before_q = reference
        .split(['?', '#'])
        .next()
        .unwrap_or(reference)
        .trim();
    let last_seg = before_q.rsplit(['/', '\\']).next().unwrap_or(before_q);
    let (_, ext) = last_seg.rsplit_once('.')?;
    let clean = ext.trim().to_ascii_lowercase();
    (!clean.is_empty()).then_some(clean)
}

pub fn remote_ruleset_cache_path(rulesets_dir: &str, url: &str) -> Option<std::path::PathBuf> {
    let ext = ruleset_url_ext(url)?;
    let tag = custom_ruleset_tag("remote", url);
    Some(std::path::Path::new(ruleset_json_out_dir(rulesets_dir)).join(format!("{tag}.{ext}")))
}

pub fn remote_ruleset_tmp_path(url: &str) -> Option<std::path::PathBuf> {
    let ext = ruleset_url_ext(url)?;
    let tag = custom_ruleset_tag("remote", url);
    Some(std::path::Path::new("/tmp/tachyon-core/rulesets").join(format!("{tag}.{ext}")))
}

pub fn find_remote_ruleset_cached_file(
    rulesets_dir: &str,
    url: &str,
) -> Option<std::path::PathBuf> {
    if let Some(tmp) = remote_ruleset_tmp_path(url)
        && tmp.is_file()
    {
        return Some(tmp);
    }
    if let Some(persist) = remote_ruleset_cache_path(rulesets_dir, url)
        && persist.is_file()
    {
        return Some(persist);
    }
    if !rulesets_dir.trim().is_empty()
        && let Some(ext) = ruleset_url_ext(url)
    {
        let alt = std::path::Path::new(rulesets_dir.trim())
            .join(format!("{}.{ext}", custom_ruleset_tag("remote", url)));
        if alt.is_file() {
            return Some(alt);
        }
    }
    None
}

pub fn remote_plain_ruleset_cache_path(rulesets_dir: &str, url: &str) -> std::path::PathBuf {
    let tag = custom_ruleset_tag("remote", url);
    std::path::Path::new(ruleset_json_out_dir(rulesets_dir)).join(format!("{tag}.lst"))
}

pub fn remote_plain_ruleset_tmp_path(url: &str) -> std::path::PathBuf {
    let tag = custom_ruleset_tag("remote", url);
    std::path::Path::new("/tmp/tachyon-core/rulesets").join(format!("{tag}.lst"))
}

pub fn find_remote_plain_cached_file(rulesets_dir: &str, url: &str) -> Option<std::path::PathBuf> {
    let tmp = remote_plain_ruleset_tmp_path(url);
    if tmp.is_file() {
        return Some(tmp);
    }
    let persist = remote_plain_ruleset_cache_path(rulesets_dir, url);
    if persist.is_file() {
        return Some(persist);
    }
    if !rulesets_dir.trim().is_empty() {
        let alt = std::path::Path::new(rulesets_dir.trim())
            .join(format!("{}.lst", custom_ruleset_tag("remote", url)));
        if alt.is_file() {
            return Some(alt);
        }
    }
    let tag = custom_ruleset_tag("remote", url);
    if let Some(existing) = find_local_initial_ruleset_path(rulesets_dir, &tag, url) {
        let p = std::path::PathBuf::from(existing);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub(super) fn write_empty_source_ruleset_placeholder(
    tag: &str,
    rulesets_dir: &str,
) -> Option<String> {
    let json_path =
        std::path::Path::new(ruleset_json_out_dir(rulesets_dir)).join(format!("{tag}.json"));
    let doc = json!({
        "version": 3,
        "rules": []
    });
    let payload = serde_json::to_vec(&doc).ok()?;
    crate::crypto_gen::write_file_if_changed(&json_path, &payload).ok()?;
    Some(json_path.to_string_lossy().into_owned())
}

/// Dedupe via a hash set so large plain lists stay linear-time; first occurrence order is kept.
fn push_unique_str_with_seen(
    vec: &mut Vec<String>,
    seen: &mut std::collections::HashSet<String>,
    s: &str,
) {
    let clean = s.trim();
    if clean.is_empty() || seen.contains(clean) {
        return;
    }
    let owned = clean.to_string();
    seen.insert(owned.clone());
    vec.push(owned);
}
pub fn compile_plain_ruleset_text(
    raw: &str,
    tag: &str,
    rulesets_dir: &str,
    enable_ipv6: bool,
) -> Option<String> {
    let mut ip_cidrs: Vec<String> = Vec::new();
    let mut seen_cidrs: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut exact_domains: Vec<String> = Vec::new();
    let mut seen_exact_domains: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    let mut suffix_domains: Vec<String> = Vec::new();
    let mut seen_suffix_domains: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    let mut keyword_domains: Vec<String> = Vec::new();
    let mut seen_keyword_domains: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    let mut regex_domains: Vec<String> = Vec::new();
    let mut seen_regex_domains: std::collections::HashSet<String> =
        std::collections::HashSet::new();

    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with(';')
            || trimmed.starts_with("//")
        {
            continue;
        }
        let line = trimmed.split('#').next().unwrap_or(trimmed).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(cidr) = parse_valid_cidr_token(line) {
            if enable_ipv6 || !cidr.contains(':') {
                push_unique_str_with_seen(&mut ip_cidrs, &mut seen_cidrs, &cidr);
            }
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("full:") {
            push_unique_str_with_seen(&mut exact_domains, &mut seen_exact_domains, rest);
        } else if let Some(rest) = lower.strip_prefix("domain:") {
            push_unique_str_with_seen(&mut suffix_domains, &mut seen_suffix_domains, rest);
        } else if let Some(rest) = lower.strip_prefix("domain_suffix:") {
            push_unique_str_with_seen(&mut suffix_domains, &mut seen_suffix_domains, rest);
        } else if let Some(rest) = lower.strip_prefix("keyword:") {
            push_unique_str_with_seen(&mut keyword_domains, &mut seen_keyword_domains, rest);
        } else if let Some(rest) = lower.strip_prefix("domain_keyword:") {
            push_unique_str_with_seen(&mut keyword_domains, &mut seen_keyword_domains, rest);
        } else if lower.starts_with("regex:") {
            push_unique_str_with_seen(&mut regex_domains, &mut seen_regex_domains, &line[6..]);
        } else if lower.starts_with("domain_regex:") {
            push_unique_str_with_seen(&mut regex_domains, &mut seen_regex_domains, &line[13..]);
        } else {
            push_unique_str_with_seen(&mut suffix_domains, &mut seen_suffix_domains, &lower);
        }
    }

    drop((
        seen_cidrs,
        seen_exact_domains,
        seen_suffix_domains,
        seen_keyword_domains,
        seen_regex_domains,
    ));

    let mut rule_map = Map::new();
    if !exact_domains.is_empty() {
        rule_map.set_val("domain", json!(exact_domains));
    }
    if !suffix_domains.is_empty() {
        rule_map.set_val("domain_suffix", json!(suffix_domains));
    }
    if !keyword_domains.is_empty() {
        rule_map.set_val("domain_keyword", json!(keyword_domains));
    }
    if !regex_domains.is_empty() {
        rule_map.set_val("domain_regex", json!(regex_domains));
    }
    if !ip_cidrs.is_empty() {
        rule_map.set_val("ip_cidr", json!(ip_cidrs));
    }
    let rules_arr = if rule_map.is_empty() {
        Vec::new()
    } else {
        vec![Value::Object(rule_map)]
    };

    let out_dir = ruleset_json_out_dir(rulesets_dir);
    let json_path = std::path::Path::new(out_dir).join(format!("{tag}.json"));
    let doc = json!({
        "version": 3,
        "rules": rules_arr
    });
    let payload = serde_json::to_vec(&doc).ok()?;
    crate::crypto_gen::write_file_if_changed(&json_path, &payload).ok()?;
    Some(json_path.to_string_lossy().into_owned())
}

pub fn plain_ruleset_text_has_entries(raw: &str) -> bool {
    raw.lines().any(|raw_line| {
        let trimmed = raw_line.trim();
        !trimmed.is_empty()
            && !trimmed.starts_with('#')
            && !trimmed.starts_with(';')
            && !trimmed.starts_with("//")
            && !trimmed.split('#').next().unwrap_or("").trim().is_empty()
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn register_ruleset_reference(
    raw_ref: &str,
    with_subnets: bool,
    rs_tags: &mut Vec<String>,
    has_telegram: &mut bool,
    has_discord: &mut bool,
    rulesets_dir: &str,
    github_mirror: &str,
    rule_sets: &mut Vec<Value>,
    seen_rule_sets: &mut HashMap<String, bool>,
    enable_ipv6: bool,
) -> bool {
    let clean = raw_ref.trim();
    if clean.is_empty() {
        return true;
    }
    if is_community_list_token(clean) {
        let clean_lc = clean.to_ascii_lowercase();
        let list_key = clean_lc.strip_prefix("trs-").unwrap_or(&clean_lc);
        let canonical = resolve_tachyon_list_canonical_name(list_key, is_low_ram_device());
        if canonical == "telegram" {
            *has_telegram = true;
        }
        if canonical == "discord" {
            *has_discord = true;
        }
        register_remote_ruleset(
            rs_tags,
            format!("trs-{clean_lc}"),
            format!(
                "https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon/{canonical}.trs"
            ),
            "6h",
            rulesets_dir,
            github_mirror,
            rule_sets,
            seen_rule_sets,
        );
        if with_subnets
            && canonical != "telegram"
            && canonical != "discord"
            && community_service_has_subnet_list(&canonical)
        {
            ensure_community_subnet_ruleset(
                rs_tags,
                &canonical,
                rulesets_dir,
                rule_sets,
                seen_rule_sets,
                enable_ipv6,
            );
        }
        return true;
    }

    if let Some(rules) = parse_inline_ruleset_spec(clean, enable_ipv6) {
        let tag = custom_ruleset_tag("inline", clean);
        if !rs_tags.contains(&tag) {
            rs_tags.push(tag.clone());
        }
        if !seen_rule_sets.contains_key(&tag) {
            seen_rule_sets.insert(tag.clone(), true);
            rule_sets.push(json!({
                "tag": tag,
                "type": "inline",
                "format": "source",
                "rules": rules
            }));
        }
        return true;
    }

    if is_local_ruleset_path(clean) {
        let tag = custom_ruleset_tag("local", clean);
        if !rs_tags.contains(&tag) {
            rs_tags.push(tag.clone());
        }
        if !seen_rule_sets.contains_key(&tag) {
            seen_rule_sets.insert(tag.clone(), true);
            match infer_ruleset_format(clean) {
                Some("source") => {
                    rule_sets.push(json!({
                        "tag": tag,
                        "type": "local",
                        "format": "source",
                        "path": clean
                    }));
                }
                Some("binary") => {
                    let mut obj = json!({
                        "tag": tag,
                        "type": "local",
                        "format": "binary",
                        "path": clean
                    });
                    if is_trs_ruleset_ref(clean)
                        && let Some(m) = obj.as_object_mut()
                    {
                        m.set_bool("mmap", true);
                    }
                    rule_sets.push(obj);
                }
                Some("adblock") => {
                    rule_sets.push(json!({
                        "tag": tag,
                        "type": "local",
                        "format": "adblock",
                        "path": clean
                    }));
                }
                Some("plain") => {
                    let compiled_path =
                        compile_plain_local_ruleset(clean, &tag, rulesets_dir, enable_ipv6)
                            .unwrap_or_else(|| clean.to_string());
                    rule_sets.push(json!({
                        "tag": tag,
                        "type": "local",
                        "format": "source",
                        "path": compiled_path
                    }));
                }
                _ => {
                    rule_sets.push(json!({
                        "tag": tag,
                        "type": "local",
                        "path": clean
                    }));
                }
            }
        }
        return true;
    }

    if is_remote_ruleset_url(clean) {
        let tag = custom_ruleset_tag("remote", clean);
        if !rs_tags.contains(&tag) {
            rs_tags.push(tag.clone());
        }
        if !seen_rule_sets.contains_key(&tag) {
            seen_rule_sets.insert(tag.clone(), true);
            if infer_ruleset_format(clean) == Some("plain") {
                let compiled_path = find_remote_plain_cached_file(rulesets_dir, clean)
                    .and_then(|cached| {
                        compile_plain_local_ruleset(
                            &cached.to_string_lossy(),
                            &tag,
                            rulesets_dir,
                            enable_ipv6,
                        )
                    })
                    .or_else(|| write_empty_source_ruleset_placeholder(&tag, rulesets_dir));
                if let Some(path) = compiled_path {
                    rule_sets.push(json!({
                        "tag": tag,
                        "type": "local",
                        "format": "source",
                        "path": path
                    }));
                }
            } else {
                let fmt = match infer_ruleset_format(clean) {
                    Some("source") => "source",
                    Some("adblock") => "adblock",
                    _ => "binary",
                };
                let initial_path = find_local_initial_ruleset_path(rulesets_dir, &tag, clean);
                let remote_url = crate::updater::apply_github_mirror(github_mirror, clean);
                let mut obj = json!({
                    "tag": tag,
                    "type": "remote",
                    "format": fmt,
                    "url": remote_url,
                    "http_client": DIRECT_DOWNLOAD_HTTP_CLIENT_TAG,
                    "update_interval": "6h"
                });
                if let Some(m) = obj.as_object_mut() {
                    if is_trs_ruleset_ref(clean) {
                        m.set_bool("mmap", true);
                        m.set_bool("delta_update", true);
                    }
                    if let Some(ip) = initial_path {
                        m.set_val("initial_path", json!(ip));
                    }
                }
                rule_sets.push(obj);
            }
        }
        return true;
    }

    false
}
