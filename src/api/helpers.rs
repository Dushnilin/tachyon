use super::*;

pub(crate) fn extract_quick_fix_id(val: &Value) -> String {
    fn parse_fix_value(v: &Value) -> Option<String> {
        match v {
            Value::String(s) => {
                let clean = s.trim();
                if clean.is_empty() {
                    None
                } else {
                    Some(clean.to_string())
                }
            }
            Value::Array(items) => {
                let joined: Vec<&str> = items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect();
                if joined.is_empty() {
                    None
                } else {
                    Some(joined.join(","))
                }
            }
            _ => None,
        }
    }

    for key in ["fix_id", "code", "codes"] {
        if let Some(v) = val.get(key)
            && let Some(parsed) = parse_fix_value(v)
        {
            return parsed;
        }
    }
    "heal_network_stack".to_string()
}

pub(super) fn extract_single_query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        if k == key {
            Some(percent_decode_query_val(v))
        } else {
            None
        }
    })
}

pub(super) fn validate_qos_profile(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "normal" => Ok("normal"),
        "gaming" => Ok("gaming"),
        "bulk" => Ok("bulk"),
        "boost" => Ok("boost"),
        other => Err(format!(
            "Unsupported QoS profile '{other}'. Expected normal, gaming, bulk, or boost."
        )),
    }
}

pub(super) fn parse_qos_duration_minutes(
    profile: &str,
    duration_minutes: i64,
) -> Result<i64, String> {
    if profile != "boost" {
        return Ok(0);
    }
    match duration_minutes {
        0 | 15 | 30 | 60 => Ok(duration_minutes),
        other => Err(format!(
            "Unsupported boost duration '{other}'. Expected 0 (permanent), 15, 30, or 60 minutes."
        )),
    }
}

pub(super) fn validate_recovery_save_path(raw: &str) -> Result<std::path::PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 512 || trimmed.contains('\0') {
        return Err("Invalid save_path: empty, too long, or contains null bytes".to_string());
    }
    let normalized = trimmed.replace('\\', "/");
    if normalized.ends_with('/') {
        return Err("Invalid save_path: must point to a file, not a directory".to_string());
    }
    if !(normalized.starts_with("/mnt/") || normalized.starts_with("/tmp/")) {
        return Err("Invalid save_path: must reside under /mnt/ or /tmp/".to_string());
    }
    let path = std::path::Path::new(&normalized);
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("Invalid save_path: parent directory traversal is forbidden".to_string());
    }
    if std::fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Err("Invalid save_path: symbolic links are not permitted".to_string());
    }
    if let Some(parent) = path.parent()
        && std::fs::symlink_metadata(parent)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
    {
        return Err("Invalid save_path: parent directory cannot be a symbolic link".to_string());
    }
    Ok(path.to_path_buf())
}

pub(super) fn is_sensitive_recovery_key(key: &str) -> bool {
    let lower = key.trim().to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "include_secrets" | "public_key" | "token_ttl" | "secret_mode" | "auth_required"
    ) {
        return false;
    }
    [
        "password",
        "passwd",
        "pass_hash",
        "pass_salt",
        "secret",
        "api_key",
        "apikey",
        "bot_token",
        "private_key",
        "privkey",
        "amnezia_premium_key",
        "psk",
        "uuid",
        "bearer_token",
        "agent_api_token",
        "server_subscription_token",
        "auth_key",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub(super) fn redact_recovery_json(val: &mut Value) {
    match val {
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                if is_sensitive_recovery_key(k) {
                    if !matches!(v, Value::Null)
                        && v.as_str().map(|s| !s.is_empty()).unwrap_or(true)
                    {
                        *v = Value::String("[REDACTED]".to_string());
                    }
                } else {
                    redact_recovery_json(v);
                }
            }
        }
        Value::Array(items) => {
            for item in items.iter_mut() {
                redact_recovery_json(item);
            }
        }
        _ => {}
    }
}

pub(super) fn redact_recovery_yaml(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for line in raw.lines() {
        let mut redacted = false;
        if let Some((lhs, rhs)) = line.split_once(':') {
            let clean_key = lhs.trim().trim_start_matches('-').trim();
            let rhs_trim = rhs.trim();
            if !clean_key.is_empty()
                && !rhs_trim.is_empty()
                && !matches!(rhs_trim, "|" | ">" | "{}" | "[]")
                && is_sensitive_recovery_key(clean_key)
            {
                out.push_str(lhs);
                out.push_str(": \"[REDACTED]\"\n");
                redacted = true;
            }
        }
        if !redacted {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

pub(super) fn redact_recovery_uci(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for line in raw.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("option ") {
            let mut parts = rest.split_whitespace();
            if let Some(key) = parts.next()
                && is_sensitive_recovery_key(key)
            {
                let indent_len = line.len() - trimmed.len();
                out.push_str(&line[..indent_len]);
                out.push_str("option ");
                out.push_str(key);
                out.push_str(" '[REDACTED]'\n");
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

pub(super) const ALL_RECOVERY_CATEGORIES: &[&str] = &[
    "sections",
    "conditions",
    "outbounds",
    "balancers",
    "settings",
    "servers",
    "clients",
    "telegram",
];

pub(super) fn normalize_recovery_categories(raw: Option<&[String]>) -> Vec<String> {
    let Some(items) = raw else {
        return ALL_RECOVERY_CATEGORIES
            .iter()
            .map(|s| (*s).to_string())
            .collect();
    };
    let mut out = Vec::new();
    for item in items {
        for part in item.split(',') {
            let key = part.trim().to_ascii_lowercase();
            if ALL_RECOVERY_CATEGORIES.contains(&key.as_str())
                && !out.iter().any(|existing| existing == &key)
            {
                out.push(key);
            }
        }
    }
    if out.is_empty() {
        return ALL_RECOVERY_CATEGORIES
            .iter()
            .map(|s| (*s).to_string())
            .collect();
    }
    out
}

fn recovery_category_store_keys(cat: &str) -> &'static [&'static str] {
    match cat {
        "sections" => &["sections"],
        "conditions" => &["conditions"],
        "outbounds" => &["outbound_sources", "outbound_groups"],
        "balancers" => &["balancers"],
        "settings" => &["settings"],
        "servers" => &["servers"],
        "clients" => &["profiles", "schedules", "guest_mode", "device_registry"],
        "telegram" => &["telegram"],
        _ => &[],
    }
}

fn compute_recovery_category_counts(
    store_map: &serde_json::Map<String, Value>,
    categories: &[String],
) -> serde_json::Map<String, Value> {
    let mut counts = serde_json::Map::new();
    for cat in categories {
        let count: usize = match cat.as_str() {
            "sections" => store_map
                .get("sections")
                .and_then(Value::as_array)
                .map_or(0, Vec::len),
            "conditions" => store_map
                .get("conditions")
                .and_then(Value::as_array)
                .map_or(0, Vec::len),
            "outbounds" => {
                store_map
                    .get("outbound_sources")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len)
                    + store_map
                        .get("outbound_groups")
                        .and_then(Value::as_array)
                        .map_or(0, Vec::len)
            }
            "balancers" => store_map
                .get("balancers")
                .and_then(Value::as_array)
                .map_or(0, Vec::len),
            "settings" => usize::from(
                store_map
                    .get("settings")
                    .and_then(Value::as_object)
                    .is_some_and(|m| !m.is_empty()),
            ),
            "servers" => store_map
                .get("servers")
                .and_then(Value::as_array)
                .map_or(0, Vec::len),
            "clients" => {
                store_map
                    .get("profiles")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len)
                    + store_map
                        .get("schedules")
                        .and_then(Value::as_array)
                        .map_or(0, Vec::len)
                    + store_map
                        .get("device_registry")
                        .and_then(Value::as_object)
                        .map_or(0, serde_json::Map::len)
            }
            "telegram" => usize::from(
                store_map
                    .get("telegram")
                    .and_then(Value::as_object)
                    .is_some_and(|m| !m.is_empty()),
            ),
            _ => 0,
        };
        counts.insert(cat.clone(), json!(count));
    }
    counts
}

pub(super) fn compute_recovery_manifest_hash(files: &[Value]) -> String {
    let mut material = String::from("schema_version=1\n");
    for f in files {
        let path = f.get("path").and_then(Value::as_str).unwrap_or("");
        let size = f.get("size_bytes").and_then(Value::as_u64).unwrap_or(0);
        let sha = f.get("sha256").and_then(Value::as_str).unwrap_or("");
        material.push_str(&format!("{path}:{size}:{sha}\n"));
    }
    crypto_gen::sha256_bytes_hex(material.as_bytes())
}

#[cfg(test)]
pub(super) fn build_recovery_bundle_payload(
    data: &crate::store::RouterStoreData,
    store_path: &std::path::Path,
    include_secrets: bool,
) -> Value {
    let all = normalize_recovery_categories(None);
    build_recovery_bundle_payload_with_categories(data, store_path, include_secrets, &all)
}

pub(super) fn build_recovery_bundle_payload_with_categories(
    data: &crate::store::RouterStoreData,
    store_path: &std::path::Path,
    include_secrets: bool,
    categories_raw: &[String],
) -> Value {
    let categories = normalize_recovery_categories(Some(categories_raw));
    let is_full_bundle = categories.len() == ALL_RECOVERY_CATEGORIES.len();

    let mut files: Vec<Value> = Vec::new();
    let mut push_file = |path: &str, content: String| {
        let sha256 = crypto_gen::sha256_bytes_hex(content.as_bytes());
        let size_bytes = content.len();
        files.push(json!({
            "path": path,
            "sha256": sha256,
            "size_bytes": size_bytes,
            "encoding": "utf8",
            "content": content,
        }));
    };

    let mut counts = serde_json::Map::new();
    if let Ok(Value::Object(full_store_map)) = crate::store::to_json_value_via_compact(data) {
        let mut selected_map = serde_json::Map::new();
        for cat in &categories {
            for key in recovery_category_store_keys(cat) {
                if let Some(v) = full_store_map.get(*key) {
                    selected_map.insert((*key).to_string(), v.clone());
                }
            }
        }
        counts = compute_recovery_category_counts(&selected_map, &categories);
        let mut selected_val = Value::Object(selected_map);
        if !include_secrets {
            redact_recovery_json(&mut selected_val);
        }
        let cfg_yaml = crate::yaml_codec::to_yaml_string(&selected_val);
        push_file("config.yaml", cfg_yaml);
    }

    if is_full_bundle {
        let raw_yaml = if crate::store::is_yaml_store_path(store_path)
            && let Ok(raw) = std::fs::read_to_string(store_path)
        {
            raw
        } else {
            let map = crate::store::build_unified_tachyon_yaml_map(data);
            crate::yaml_codec::to_yaml_string(&Value::Object(map))
        };
        let final_yaml = if include_secrets {
            raw_yaml
        } else {
            redact_recovery_yaml(&raw_yaml)
        };
        push_file("/etc/tachyon/tachyon.yaml", final_yaml);

        if let Ok(uci_raw) = std::fs::read_to_string("/etc/config/tachyon") {
            let final_uci = if include_secrets {
                uci_raw
            } else {
                redact_recovery_uci(&uci_raw)
            };
            push_file("/etc/config/tachyon", final_uci);
        }
    }

    let manifest_sha256 = compute_recovery_manifest_hash(&files);
    json!({
        "schema_version": 1,
        "format": "yaml",
        "created_at": crate::store::unix_now_secs(),
        "edition": crate::store::TACHYON_EDITION,
        "include_secrets": include_secrets,
        "categories": categories,
        "counts": Value::Object(counts),
        "files": files,
        "manifest_sha256": manifest_sha256,
    })
}

fn extract_recovery_store_map(bundle: &Value) -> Option<serde_json::Map<String, Value>> {
    let files = bundle.get("files").and_then(Value::as_array)?;
    let find_content = |target: &str| -> Option<&str> {
        files.iter().find_map(|f| {
            let path = f.get("path").and_then(Value::as_str)?;
            (path == target).then(|| f.get("content").and_then(Value::as_str))?
        })
    };

    if let Some(cfg_yaml) = find_content("config.yaml")
        && let Some(Value::Object(map)) = crate::yaml_codec::parse_json_or_yaml(cfg_yaml)
    {
        return Some(map);
    }
    if let Some(store_json) = find_content("store.json")
        && let Some(Value::Object(map)) = crate::yaml_codec::parse_json_or_yaml(store_json)
    {
        return Some(map);
    }
    if let Some(unified_yaml) = find_content("/etc/tachyon/tachyon.yaml")
        && let Some(Value::Object(root)) = crate::yaml_codec::parse_json_or_yaml(unified_yaml)
    {
        let mut out = serde_json::Map::new();
        if let Some(Value::Object(router_map)) = root.get("router") {
            for (k, v) in router_map {
                out.insert(k.clone(), v.clone());
            }
        }
        if let Some(v) = root.get("devices") {
            out.insert("device_registry".to_string(), v.clone());
        }
        if let Some(Value::Object(policies)) = root.get("policies") {
            for k in ["profiles", "schedules", "guest_mode"] {
                if let Some(v) = policies.get(k) {
                    out.insert(k.to_string(), v.clone());
                }
            }
        }
        if let Some(v) = root.get("telegram") {
            out.insert("telegram".to_string(), v.clone());
        }
        if !out.is_empty() {
            return Some(out);
        }
    }
    None
}

fn detect_recovery_categories_in_map(
    bundle: &Value,
    store_map: &serde_json::Map<String, Value>,
) -> Vec<String> {
    if let Some(declared) = bundle.get("categories").and_then(Value::as_array) {
        let mut out = Vec::new();
        for item in declared {
            if let Some(s) = item.as_str() {
                let key = s.trim().to_ascii_lowercase();
                if ALL_RECOVERY_CATEGORIES.contains(&key.as_str())
                    && recovery_category_store_keys(&key)
                        .iter()
                        .any(|k| store_map.contains_key(*k))
                    && !out.iter().any(|existing| existing == &key)
                {
                    out.push(key);
                }
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    let mut detected = Vec::new();
    for cat in ALL_RECOVERY_CATEGORIES {
        if recovery_category_store_keys(cat)
            .iter()
            .any(|k| store_map.contains_key(*k))
        {
            detected.push((*cat).to_string());
        }
    }
    detected
}

pub(super) fn parse_recovery_bundle_request(
    body: &[u8],
) -> Result<(Value, Option<Vec<String>>, bool), String> {
    let raw_text = std::str::from_utf8(body)
        .map_err(|_| "Request body is not valid UTF-8".to_string())?
        .trim();
    if raw_text.is_empty() {
        return Err("Empty recovery bundle payload".to_string());
    }
    let parsed = crate::yaml_codec::parse_json_or_yaml(raw_text)
        .ok_or_else(|| "Invalid YAML or JSON recovery bundle".to_string())?;

    let selected_cats: Option<Vec<String>> = parsed
        .get("categories")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        });
    let merge = parsed
        .get("mode")
        .and_then(Value::as_str)
        .is_some_and(|m| m.trim().eq_ignore_ascii_case("merge"))
        || parsed
            .get("merge")
            .and_then(Value::as_bool)
            .unwrap_or(false);

    if let Some(raw_str) = parsed
        .get("raw")
        .or_else(|| parsed.get("yaml"))
        .and_then(Value::as_str)
    {
        let inner = crate::yaml_codec::parse_json_or_yaml(raw_str)
            .ok_or_else(|| "Invalid YAML or JSON in bundle text".to_string())?;
        return Ok((inner, selected_cats, merge));
    }

    if let Some(path_str) = parsed
        .get("path")
        .or_else(|| parsed.get("save_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let validated = validate_recovery_save_path(path_str)?;
        let file_raw = std::fs::read_to_string(&validated)
            .map_err(|e| format!("Failed to read bundle '{}': {e}", validated.display()))?;
        let inner = crate::yaml_codec::parse_json_or_yaml(&file_raw)
            .ok_or_else(|| "File does not contain valid YAML or JSON bundle".to_string())?;
        return Ok((inner, selected_cats, merge));
    }

    if let Some(inner) = parsed.get("bundle") {
        return Ok((inner.clone(), selected_cats, merge));
    }

    Ok((parsed, selected_cats, merge))
}

pub(super) fn verify_recovery_bundle_payload(raw: &Value) -> Value {
    let bundle = raw.get("bundle").unwrap_or(raw);
    let mut errors: Vec<String> = Vec::new();
    let schema = bundle
        .get("schema_version")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if schema != 1 {
        errors.push(format!("Unsupported schema_version '{schema}'"));
    }
    let files = bundle
        .get("files")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if files.is_empty() {
        errors.push("Bundle contains no files".to_string());
    }
    for (idx, file) in files.iter().enumerate() {
        let path = file.get("path").and_then(Value::as_str).unwrap_or("");
        if path.is_empty() {
            errors.push(format!("File #{idx}: missing path"));
        }
        let Some(content) = file.get("content").and_then(Value::as_str) else {
            errors.push(format!("File '{path}': missing utf8 content"));
            continue;
        };
        let claimed_size = file.get("size_bytes").and_then(Value::as_u64);
        let actual_size = content.len() as u64;
        if claimed_size != Some(actual_size) {
            let claimed_str = claimed_size.map_or_else(|| "missing".to_string(), |v| v.to_string());
            errors.push(format!(
                "File '{path}': size mismatch (claimed {claimed_str}, actual {actual_size})"
            ));
        }
        let claimed_sha = file.get("sha256").and_then(Value::as_str).unwrap_or("");
        let actual_sha = crypto_gen::sha256_bytes_hex(content.as_bytes());
        if !claimed_sha.eq_ignore_ascii_case(&actual_sha) {
            errors.push(format!("File '{path}': sha256 mismatch"));
        }
    }
    let expected_manifest = compute_recovery_manifest_hash(&files);
    let claimed_manifest = bundle
        .get("manifest_sha256")
        .and_then(Value::as_str)
        .unwrap_or("");
    let manifest_valid =
        !claimed_manifest.is_empty() && claimed_manifest.eq_ignore_ascii_case(&expected_manifest);
    if !manifest_valid {
        errors.push("manifest_sha256 mismatch".to_string());
    }
    let valid = errors.is_empty();
    let (categories, counts) = if let Some(store_map) = extract_recovery_store_map(bundle) {
        let cats = detect_recovery_categories_in_map(bundle, &store_map);
        let cnts = compute_recovery_category_counts(&store_map, &cats);
        (cats, cnts)
    } else {
        (Vec::new(), serde_json::Map::new())
    };
    json!({
        "ok": true,
        "valid": valid,
        "checked_files": files.len(),
        "manifest_valid": manifest_valid,
        "format": bundle.get("format").and_then(Value::as_str).unwrap_or("json"),
        "created_at": bundle.get("created_at").and_then(Value::as_i64).unwrap_or(0),
        "edition": bundle.get("edition").and_then(Value::as_str).unwrap_or(""),
        "include_secrets": bundle.get("include_secrets").and_then(Value::as_bool).unwrap_or(false),
        "categories": categories,
        "counts": Value::Object(counts),
        "errors": errors,
    })
}

fn restore_redacted_secrets_in_value(incoming: &mut Value, current: &Value) {
    match (incoming, current) {
        (Value::Object(inc_map), Value::Object(cur_map)) => {
            for (k, v) in inc_map.iter_mut() {
                if let Some(cur_v) = cur_map.get(k) {
                    if v.as_str() == Some("[REDACTED]") {
                        *v = cur_v.clone();
                    } else {
                        restore_redacted_secrets_in_value(v, cur_v);
                    }
                } else if v.as_str() == Some("[REDACTED]") {
                    *v = Value::String(String::new());
                }
            }
        }
        (Value::Array(inc_arr), Value::Array(cur_arr)) => {
            for item in inc_arr.iter_mut() {
                if let Some(id) = item.get("id").and_then(Value::as_str)
                    && let Some(cur_match) = cur_arr
                        .iter()
                        .find(|c| c.get("id").and_then(Value::as_str) == Some(id))
                {
                    restore_redacted_secrets_in_value(item, cur_match);
                    continue;
                }
                clear_unresolved_redacted_placeholders(item);
            }
        }
        (inc, cur) if inc.as_str() == Some("[REDACTED]") => {
            *inc = cur.clone();
        }
        _ => {}
    }
}

fn clear_unresolved_redacted_placeholders(val: &mut Value) {
    match val {
        Value::Object(map) => {
            for v in map.values_mut() {
                if v.as_str() == Some("[REDACTED]") {
                    *v = Value::String(String::new());
                } else {
                    clear_unresolved_redacted_placeholders(v);
                }
            }
        }
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                clear_unresolved_redacted_placeholders(item);
            }
        }
        _ => {}
    }
}

fn merge_json_array_by_id(current: &Value, incoming: &Value) -> Value {
    let mut out = current.as_array().cloned().unwrap_or_default();
    if let Some(inc_arr) = incoming.as_array() {
        for item in inc_arr {
            if let Some(id) = item.get("id").and_then(Value::as_str)
                && !id.is_empty()
            {
                if let Some(slot) = out
                    .iter_mut()
                    .find(|existing| existing.get("id").and_then(Value::as_str) == Some(id))
                {
                    *slot = item.clone();
                } else {
                    out.push(item.clone());
                }
            } else {
                out.push(item.clone());
            }
        }
    }
    Value::Array(out)
}

pub(super) fn apply_recovery_bundle_restore(
    current: &crate::store::RouterStoreData,
    raw_bundle: &Value,
    requested_categories: Option<&[String]>,
    merge: bool,
) -> anyhow::Result<(
    crate::store::RouterStoreData,
    Vec<String>,
    serde_json::Map<String, Value>,
)> {
    let bundle = raw_bundle.get("bundle").unwrap_or(raw_bundle);
    let check = verify_recovery_bundle_payload(bundle);
    if check.get("valid").and_then(Value::as_bool) != Some(true) {
        let errs = check
            .get("errors")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("; ")
            })
            .unwrap_or_else(|| "Bundle verification failed".to_string());
        anyhow::bail!("Recovery bundle verification failed: {errs}");
    }
    let Some(incoming_map) = extract_recovery_store_map(bundle) else {
        anyhow::bail!("Recovery bundle does not contain restorable configuration");
    };
    let available = detect_recovery_categories_in_map(bundle, &incoming_map);
    if available.is_empty() {
        anyhow::bail!("Recovery bundle contains no recognized configuration categories");
    }

    let selected: Vec<String> = match requested_categories {
        Some(req) if !req.is_empty() => normalize_recovery_categories(Some(req))
            .into_iter()
            .filter(|c| available.iter().any(|a| a == c))
            .collect(),
        _ => available.clone(),
    };
    if selected.is_empty() {
        anyhow::bail!("None of the selected categories exist in this recovery bundle");
    }

    let Value::Object(mut merged_map) = crate::store::to_json_value_via_compact(current)
        .map_err(|e| anyhow::anyhow!("Failed to serialize current store: {e}"))?
    else {
        anyhow::bail!("Current store did not serialize as object");
    };

    for cat in &selected {
        for key in recovery_category_store_keys(cat) {
            let Some(mut inc_val) = incoming_map.get(*key).cloned() else {
                continue;
            };
            if let Some(cur_val) = merged_map.get(*key) {
                restore_redacted_secrets_in_value(&mut inc_val, cur_val);
            } else {
                clear_unresolved_redacted_placeholders(&mut inc_val);
            }
            if merge {
                match (merged_map.get(*key), &inc_val) {
                    (Some(cur_val), Value::Array(_)) => {
                        let merged = merge_json_array_by_id(cur_val, &inc_val);
                        merged_map.insert((*key).to_string(), merged);
                    }
                    (Some(Value::Object(cur_obj)), Value::Object(inc_obj))
                        if *key == "device_registry" =>
                    {
                        let mut combined = cur_obj.clone();
                        for (dk, dv) in inc_obj {
                            combined.insert(dk.clone(), dv.clone());
                        }
                        merged_map.insert((*key).to_string(), Value::Object(combined));
                    }
                    _ => {
                        merged_map.insert((*key).to_string(), inc_val);
                    }
                }
            } else {
                merged_map.insert((*key).to_string(), inc_val);
            }
        }
    }

    let restored_counts = compute_recovery_category_counts(&incoming_map, &selected);
    let restored: crate::store::RouterStoreData = serde_json::from_value(Value::Object(merged_map))
        .map_err(|e| anyhow::anyhow!("Invalid configuration data in recovery bundle: {e}"))?;
    Ok((restored, selected, restored_counts))
}

pub(super) fn matches_connection_filter(
    conn: &Value,
    client_ip: &str,
    host: &str,
    outbound: &str,
    section: &str,
) -> bool {
    let meta = conn.get("metadata").and_then(Value::as_object);
    if !client_ip.is_empty() {
        let src_ip = meta
            .and_then(|m| m.get("sourceIP").and_then(Value::as_str))
            .unwrap_or("");
        if !src_ip.eq_ignore_ascii_case(client_ip) {
            return false;
        }
    }
    if !host.is_empty() {
        let host_needle = host.to_ascii_lowercase();
        let meta_host = meta
            .and_then(|m| m.get("host").and_then(Value::as_str))
            .unwrap_or("")
            .to_ascii_lowercase();
        let sniff_host = meta
            .and_then(|m| m.get("sniffHost").and_then(Value::as_str))
            .unwrap_or("")
            .to_ascii_lowercase();
        let dst_ip = meta
            .and_then(|m| m.get("destinationIP").and_then(Value::as_str))
            .unwrap_or("")
            .to_ascii_lowercase();
        if !meta_host.contains(&host_needle)
            && !sniff_host.contains(&host_needle)
            && !dst_ip.contains(&host_needle)
        {
            return false;
        }
    }
    if !outbound.is_empty() {
        let out_needle = outbound.to_ascii_lowercase();
        let chains = conn.get("chains").and_then(Value::as_array);
        let matched_chain = chains.is_some_and(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .any(|c| c.to_ascii_lowercase().contains(&out_needle))
        });
        if !matched_chain {
            return false;
        }
    }
    if !section.is_empty() {
        let sec_needle = section.to_ascii_lowercase();
        let rule = conn
            .get("rule")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let rule_payload = conn
            .get("rulePayload")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let chains = conn.get("chains").and_then(Value::as_array);
        let in_chains = chains.is_some_and(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .any(|c| c.to_ascii_lowercase().contains(&sec_needle))
        });
        if !rule.contains(&sec_needle) && !rule_payload.contains(&sec_needle) && !in_chains {
            return false;
        }
    }
    true
}

pub(super) fn ip_or_mac_token_matches(
    token: &str,
    target_ip: &str,
    target_mac_opt: Option<&str>,
) -> bool {
    let clean = token.trim();
    if clean.is_empty() {
        return false;
    }
    if clean.eq_ignore_ascii_case(target_ip) {
        return true;
    }
    if let Some(mac) = target_mac_opt
        && !mac.is_empty()
        && clean.eq_ignore_ascii_case(mac)
    {
        return true;
    }
    if let (Ok(ip), Some(cidr)) = (
        target_ip.parse::<std::net::Ipv4Addr>(),
        crate::store::parse_ipv4_cidr(clean),
    ) {
        let ip_u32 = u32::from(ip);
        let (net, prefix_len) = cidr;
        let mask = if prefix_len == 0 {
            0
        } else if prefix_len >= 32 {
            u32::MAX
        } else {
            u32::MAX << (32 - prefix_len)
        };
        return (ip_u32 & mask) == (net & mask);
    }
    false
}

pub(super) fn build_device_trace_sections(
    data: &crate::store::RouterStoreData,
    target_ip: &str,
    device_meta: Option<&crate::store::DeviceMeta>,
) -> Vec<Value> {
    let target_mac = device_meta.map(|m| m.mac.trim()).filter(|s| !s.is_empty());
    let mut out = Vec::new();
    for sec in &data.sections {
        if !sec.enabled {
            continue;
        }
        let excluded_directly = sec
            .excluded_ips
            .iter()
            .any(|t| ip_or_mac_token_matches(t, target_ip, target_mac));
        if excluded_directly {
            continue;
        }
        let mut excluded_by_cond = false;
        let sec_eff = sec.effective_source_macs();
        let mut targeted = sec
            .source_ip_cidr
            .iter()
            .chain(sec.fully_routed_ips.iter())
            .chain(sec_eff.iter())
            .any(|t| ip_or_mac_token_matches(t, target_ip, target_mac));
        let mut has_client_restriction = !sec.source_ip_cidr.is_empty()
            || !sec.fully_routed_ips.is_empty()
            || !sec.source_policies.is_empty();

        for cond_id in &sec.condition_refs {
            if let Some(cond) = data.conditions.iter().find(|c| &c.id == cond_id) {
                if cond
                    .exclude_client_ips
                    .iter()
                    .any(|t| ip_or_mac_token_matches(t, target_ip, target_mac))
                {
                    excluded_by_cond = true;
                    break;
                }
                if !cond.client_ips.is_empty()
                    || !cond.source_macs.is_empty()
                    || !cond.source_policies.is_empty()
                {
                    has_client_restriction = true;
                }
                let cond_eff = cond.effective_source_macs();
                if cond
                    .client_ips
                    .iter()
                    .chain(cond_eff.iter())
                    .any(|t| ip_or_mac_token_matches(t, target_ip, target_mac))
                {
                    targeted = true;
                }
            }
        }
        if excluded_by_cond {
            continue;
        }
        if has_client_restriction && !targeted {
            continue;
        }
        let scope = if targeted { "targeted" } else { "global" };
        let label = if sec.label.trim().is_empty() {
            sec.id.as_str()
        } else {
            sec.label.as_str()
        };
        out.push(json!({
            "id": sec.id,
            "label": label,
            "action": sec.action,
            "connection_type": sec.connection_type,
            "scope": scope,
            "outbound_source_refs": sec.outbound_source_refs,
            "outbound_group_ref": sec.outbound_group_ref,
        }));
    }
    out
}

pub(super) fn resolve_device_trace_meta(
    existing: Option<&crate::store::DeviceMeta>,
    lan_dev: Option<&crate::sys_info::LanDevice>,
    target_ip: &str,
) -> Option<crate::store::DeviceMeta> {
    match (existing, lan_dev) {
        (Some(meta), dev_opt) => {
            let mut out = meta.clone();
            if out.ip.trim().is_empty() {
                out.ip = target_ip.to_string();
            }
            if let Some(dev) = dev_opt {
                if out.mac.trim().is_empty() && !dev.mac.trim().is_empty() {
                    out.mac = dev.mac.trim().to_string();
                }
                if out.custom_name.trim().is_empty() {
                    if !dev.custom_name.trim().is_empty() {
                        out.custom_name = dev.custom_name.trim().to_string();
                    } else if !dev.hostname.trim().is_empty() {
                        out.custom_name = dev.hostname.trim().to_string();
                    }
                }
            }
            Some(out)
        }
        (None, Some(dev)) => {
            let name = if !dev.custom_name.trim().is_empty() {
                dev.custom_name.trim().to_string()
            } else {
                dev.hostname.trim().to_string()
            };
            Some(crate::store::DeviceMeta {
                ip: target_ip.to_string(),
                mac: dev.mac.trim().to_string(),
                custom_name: name,
                qos_profile: "normal".to_string(),
                ..Default::default()
            })
        }
        (None, None) => None,
    }
}

pub(super) fn match_by_id_or_prefix<'a, T, F>(
    items: &'a [T],
    rest: &'a str,
    get_id: F,
) -> Option<(&'a T, &'a str)>
where
    F: Fn(&T) -> &str,
{
    let mut best: Option<(&'a T, usize, &'a str)> = None;
    for item in items {
        let id = get_id(item);
        if id.is_empty() {
            continue;
        }
        let tail_opt = if rest == id {
            Some("")
        } else {
            rest.strip_prefix(id).and_then(|s| s.strip_prefix('-'))
        };
        if let Some(tail) = tail_opt
            && best.is_none_or(|(_, len, _)| id.len() > len)
        {
            best = Some((item, id.len(), tail));
        }
    }
    best.map(|(item, _, tail)| (item, tail))
}

pub(super) fn resolve_outbound_label(data: &crate::store::RouterStoreData, tag: &str) -> String {
    let trimmed = tag.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "direct" | "direct-out" => return "Direct".to_string(),
        "block" | "reject" | "block-out" => return "Block".to_string(),
        "dns" | "dns-out" => return "DNS".to_string(),
        _ => {}
    }

    if let Some(rest) = trimmed.strip_prefix("sec-")
        && let Some((sec, _)) = match_by_id_or_prefix(&data.sections, rest, |s| s.id.as_str())
    {
        return if sec.label.trim().is_empty() {
            sec.id.clone()
        } else {
            sec.label.trim().to_string()
        };
    }

    if let Some(rest) = trimmed.strip_prefix("bal-") {
        if let Some((sec, bal_part)) =
            match_by_id_or_prefix(&data.sections, rest, |s| s.id.as_str())
        {
            let sec_label = if sec.label.trim().is_empty() {
                sec.id.as_str()
            } else {
                sec.label.trim()
            };
            if bal_part == "auto-failover" {
                return format!("{sec_label} (Auto)");
            }
            if let Some((bal, _)) =
                match_by_id_or_prefix(&data.balancers, bal_part, |b| b.id.as_str())
            {
                let bal_name = if bal.name.trim().is_empty() {
                    bal.id.as_str()
                } else {
                    bal.name.trim()
                };
                return format!("{sec_label} · {bal_name}");
            }
            return sec_label.to_string();
        }
        if let Some((bal, _)) = match_by_id_or_prefix(&data.balancers, rest, |b| b.id.as_str()) {
            return if bal.name.trim().is_empty() {
                bal.id.clone()
            } else {
                bal.name.trim().to_string()
            };
        }
    }

    if let Some(rest) = trimmed.strip_prefix("grp-")
        && let Some((grp, _)) =
            match_by_id_or_prefix(&data.outbound_groups, rest, |g| g.id.as_str())
    {
        return if grp.name.trim().is_empty() {
            grp.id.clone()
        } else {
            grp.name.trim().to_string()
        };
    }

    for pfx in [
        "srv-",
        "src-",
        "wg-",
        "awg-",
        "warp-",
        "wdtt-",
        "fptn-",
        "tailscale-",
        "mtproto-",
        "tor-",
        "iface-",
        "desync-",
    ] {
        if let Some(rest) = trimmed.strip_prefix(pfx)
            && let Some((src, _)) =
                match_by_id_or_prefix(&data.outbound_sources, rest, |s| s.id.as_str())
        {
            return if src.name.trim().is_empty() {
                src.id.clone()
            } else {
                src.name.trim().to_string()
            };
        }
    }

    if let Some(src) = data.outbound_sources.iter().find(|s| {
        s.id == trimmed
            || (!s.source_type.trim().is_empty()
                && trimmed == format!("{}-{}", s.source_type.trim(), s.id))
    }) {
        return if src.name.trim().is_empty() {
            src.id.clone()
        } else {
            src.name.trim().to_string()
        };
    }
    if let Some(grp) = data
        .outbound_groups
        .iter()
        .find(|g| g.id == trimmed || g.name == trimmed)
    {
        return if grp.name.trim().is_empty() {
            grp.id.clone()
        } else {
            grp.name.trim().to_string()
        };
    }

    trimmed.to_string()
}

pub(super) fn is_trace_inbound_chain_tag(tag: &str) -> bool {
    tag.starts_with("tproxy-")
        || tag.starts_with("tun-")
        || tag.starts_with("mixed-")
        || tag.starts_with("redirect-")
        || tag.starts_with("srv-")
        || tag.ends_with("-in")
}

pub(super) fn extract_trace_connection_labels(
    data: &crate::store::RouterStoreData,
    chains: &[String],
) -> (String, String, String) {
    let outbound = chains
        .last()
        .cloned()
        .unwrap_or_else(|| "DIRECT".to_string());
    if chains.len() > 1 {
        let route_tag = chains
            .iter()
            .find(|c| !is_trace_inbound_chain_tag(c))
            .cloned()
            .unwrap_or_else(|| outbound.clone());
        let outbound_label = resolve_outbound_label(data, &route_tag);
        let final_node = if route_tag != outbound {
            resolve_outbound_label(data, &outbound)
        } else {
            String::new()
        };
        (outbound, outbound_label, final_node)
    } else {
        let outbound_label = resolve_outbound_label(data, &outbound);
        (outbound, outbound_label, String::new())
    }
}

pub(super) fn effective_device_qos_fields(
    meta: &crate::store::DeviceMeta,
    now_unix: i64,
) -> (String, String, i64, u32, i64) {
    let raw_profile = if meta.qos_profile.trim().is_empty() {
        "normal".to_string()
    } else {
        meta.qos_profile.trim().to_ascii_lowercase()
    };
    let raw_base = meta.qos_base_profile.trim().to_ascii_lowercase();
    if raw_profile == "boost" {
        if meta.qos_boost_until == 0 {
            return ("boost".to_string(), raw_base, 0, 0, 0);
        }
        if meta.qos_boost_until > now_unix {
            return (
                "boost".to_string(),
                raw_base,
                meta.qos_boost_until,
                meta.qos_boost_duration_mins,
                meta.qos_boost_until - now_unix,
            );
        }
        let restored = if !raw_base.is_empty()
            && raw_base != "boost"
            && matches!(raw_base.as_str(), "normal" | "gaming" | "bulk")
        {
            raw_base
        } else {
            "normal".to_string()
        };
        return (restored, String::new(), 0, 0, 0);
    }
    (raw_profile, String::new(), 0, 0, 0)
}

pub(super) fn build_device_qos_info(
    device_meta: Option<&crate::store::DeviceMeta>,
    now_unix: i64,
    runtime: Value,
) -> Value {
    match device_meta {
        Some(meta) => {
            let (profile, base_profile, boost_until, boost_duration_mins, remaining_secs) =
                effective_device_qos_fields(meta, now_unix);
            json!({
                "profile": profile,
                "base_profile": base_profile,
                "boost_until": boost_until,
                "boost_duration_mins": boost_duration_mins,
                "remaining_secs": remaining_secs,
                "runtime": runtime,
            })
        }
        None => json!({
            "profile": "normal",
            "base_profile": "",
            "boost_until": 0,
            "boost_duration_mins": 0,
            "remaining_secs": 0,
            "runtime": runtime,
        }),
    }
}

pub(super) fn apply_device_qos_mutation(
    entry: &mut crate::store::DeviceMeta,
    ip: &str,
    profile: &str,
    duration_mins: i64,
    now_unix: i64,
) -> i64 {
    entry.ip = ip.to_string();
    if profile == "boost" {
        if !entry.qos_profile.eq_ignore_ascii_case("boost") {
            let prev = entry.qos_profile.trim().to_ascii_lowercase();
            entry.qos_base_profile = if matches!(prev.as_str(), "normal" | "gaming" | "bulk") {
                prev
            } else {
                "normal".to_string()
            };
        } else if entry.qos_base_profile.trim().is_empty() {
            entry.qos_base_profile = "normal".to_string();
        }
        entry.qos_profile = "boost".to_string();
        entry.qos_boost_duration_mins = duration_mins.max(0) as u32;
        entry.qos_boost_until = if duration_mins > 0 {
            now_unix.saturating_add(duration_mins * 60)
        } else {
            0
        };
        entry.qos_boost_until
    } else {
        entry.qos_profile = profile.to_string();
        entry.qos_base_profile.clear();
        entry.qos_boost_duration_mins = 0;
        entry.qos_boost_until = 0;
        0
    }
}

pub(super) fn derp_cache_status_json(
    cache: Option<&crate::net_stack::TailscaleDerpCache>,
) -> Value {
    match cache {
        Some(c) => json!({
            "present": true,
            "updated_at": c.updated_at,
            "ipv4_count": c.ipv4.len(),
            "ipv6_count": c.ipv6.len(),
            "stun_ports": c.stun_ports,
            "last_error": c.last_error,
        }),
        None => json!({
            "present": false,
            "updated_at": 0,
            "ipv4_count": 0,
            "ipv6_count": 0,
            "stun_ports": [],
            "last_error": "",
        }),
    }
}

pub(super) fn merge_lan_device_lists(
    base: &mut Vec<sys_info::LanDevice>,
    extra: &[sys_info::LanDevice],
) {
    for src in extra {
        let src_ip = src.ip.trim();
        let src_mac = src.mac.trim();
        if src_ip.is_empty() && src_mac.is_empty() {
            continue;
        }
        let pos = base.iter().position(|d| {
            (!src_ip.is_empty() && d.ip.eq_ignore_ascii_case(src_ip))
                || (!src_mac.is_empty() && !d.mac.is_empty() && d.mac.eq_ignore_ascii_case(src_mac))
        });
        if let Some(idx) = pos {
            let dst = &mut base[idx];
            if dst.ip.trim().is_empty() && !src_ip.is_empty() {
                dst.ip = src.ip.clone();
            }
            if dst.mac.trim().is_empty() && !src_mac.is_empty() {
                dst.mac = src.mac.clone();
            }
            if dst.hostname.trim().is_empty() && !src.hostname.trim().is_empty() {
                dst.hostname = src.hostname.clone();
            }
            if dst.custom_name.trim().is_empty() && !src.custom_name.trim().is_empty() {
                dst.custom_name = src.custom_name.clone();
            }
            if dst.vendor.trim().is_empty() && !src.vendor.trim().is_empty() {
                dst.vendor = src.vendor.clone();
            }
            if src.reachable {
                dst.reachable = true;
            }
            if dst.offline_rule && !src.offline_rule {
                dst.offline_rule = false;
            }
        } else {
            base.push(src.clone());
        }
    }
}

#[cfg(test)]
pub(super) fn build_network_interfaces_payload(store: &RouterStoreData) -> Value {
    build_network_interfaces_payload_with_devices(store, &[])
}

pub(super) fn build_network_interfaces_payload_with_devices(
    store: &RouterStoreData,
    live_lan: &[sys_info::LanDevice],
) -> Value {
    let mut host_hints = serde_json::Map::new();
    let mut devices_list = sys_info::discover_lan_devices();
    if !live_lan.is_empty() {
        merge_lan_device_lists(&mut devices_list, live_lan);
    }
    let raw_leases: Vec<Value> = devices_list
        .iter()
        .map(|c| {
            let mut obj = json!({
                "ipaddr": c.ip,
                "macaddr": c.mac,
                "hostname": c.hostname,
                "expires": 3600
            });
            if !c.vendor.trim().is_empty() {
                obj["vendor"] = json!(c.vendor);
            }
            obj
        })
        .collect();
    sys_info::merge_configured_offline_devices(&mut devices_list, store);
    for c in devices_list {
        let key = if c.mac.is_empty() {
            c.ip.clone()
        } else {
            c.mac.to_uppercase()
        };
        let name = if !c.custom_name.is_empty() {
            c.custom_name.clone()
        } else {
            c.hostname.clone()
        };
        let ipaddrs: Vec<String> = if c.ip.trim().is_empty() {
            Vec::new()
        } else {
            vec![c.ip]
        };
        let mut entry = serde_json::Map::new();
        entry.insert("name".to_string(), json!(name));
        entry.insert("ipaddrs".to_string(), json!(ipaddrs));
        entry.insert("ip6addrs".to_string(), json!([]));
        if !c.vendor.trim().is_empty() {
            entry.insert("vendor".to_string(), json!(c.vendor));
        }
        if c.offline_rule {
            entry.insert("offline".to_string(), json!(true));
        }
        host_hints.insert(key, Value::Object(entry));
    }

    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut interfaces: Vec<Value> = Vec::new();
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut devices = serde_json::Map::new();
    #[cfg(target_os = "linux")]
    if let Ok(rd) = std::fs::read_dir("/sys/class/net") {
        let mut netdevs: Vec<String> = rd
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(String::from))
            .collect();
        netdevs.sort();
        for ifname in netdevs {
            let mac = std::fs::read_to_string(format!("/sys/class/net/{ifname}/address"))
                .unwrap_or_default()
                .trim()
                .to_string();
            let oper = std::fs::read_to_string(format!("/sys/class/net/{ifname}/operstate"))
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            let up = oper == "up" || oper == "unknown";
            let mut v4_cidrs: Vec<String> = Vec::new();
            let mut v4_arr: Vec<Value> = Vec::new();
            if let Ok(out) = crate::net_stack::std_ip_command()
                .args(["-o", "-4", "addr", "show", "dev", &ifname])
                .output()
                && out.status.success()
            {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    if let Some(inet_pos) = line.find(" inet ")
                        && let Some(cidr) = line[inet_pos + 6..].split_whitespace().next()
                    {
                        v4_cidrs.push(cidr.to_string());
                        if let Some((ip, mask)) = cidr.split_once('/') {
                            v4_arr.push(json!({
                                "address": ip,
                                "mask": mask.parse::<u8>().unwrap_or(24)
                            }));
                        }
                    }
                }
            }
            let mut v6_arr: Vec<Value> = Vec::new();
            if let Ok(out) = crate::net_stack::std_ip_command()
                .args(["-o", "-6", "addr", "show", "dev", &ifname])
                .output()
                && out.status.success()
            {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    if let Some(inet_pos) = line.find(" inet6 ")
                        && let Some(cidr) = line[inet_pos + 7..].split_whitespace().next()
                        && let Some((ip, mask)) = cidr.split_once('/')
                    {
                        v6_arr.push(json!({
                            "address": ip,
                            "mask": mask.parse::<u8>().unwrap_or(64)
                        }));
                    }
                }
            }
            devices.insert(
                ifname.clone(),
                json!({
                    "name": ifname,
                    "up": up,
                    "mac": mac,
                    "ipaddrs": v4_cidrs,
                }),
            );
            if ifname != "lo" {
                let logic_name = if ifname == "br0" || ifname == "br-lan" {
                    "lan"
                } else {
                    ifname.as_str()
                };
                interfaces.push(json!({
                    "interface": logic_name,
                    "l3_device": ifname,
                    "device": ifname,
                    "up": up,
                    "proto": "static",
                    "ipv4-address": v4_arr,
                    "ipv6-address": v6_arr,
                }));
            }
        }
    }

    json!({
        "ok": true,
        "host_hints": Value::Object(host_hints),
        "dhcp_leases": {
            "dhcp_leases": raw_leases,
            "dhcp6_leases": []
        },
        "interfaces": interfaces,
        "devices": Value::Object(devices),
    })
}
