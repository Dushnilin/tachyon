use super::schema::*;
use super::telemetry::*;
use super::*;

pub fn unix_now_u64() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiskFingerprint {
    pub mtime_ns: u64,
    pub len: u64,
    pub ino: u64,
}

pub fn file_disk_fingerprint(path: &Path) -> Option<DiskFingerprint> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
        .unwrap_or(0);
    let len = meta.len();
    #[cfg(unix)]
    let ino = {
        use std::os::unix::fs::MetadataExt;
        meta.ino()
    };
    #[cfg(not(unix))]
    let ino = 0u64;
    Some(DiskFingerprint { mtime_ns, len, ino })
}

pub fn file_mtime_ns(path: &Path) -> u64 {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

pub(super) fn file_sha256_hex(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(crypto_gen::sha256_bytes_hex(&bytes))
}

pub(super) fn is_json_value_empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(m) => m.is_empty(),
        _ => false,
    }
}

pub(crate) const SETTINGS_ALIAS_PAIRS: &[(&str, &[&str])] = &[
    ("accent_theme", &["theme_accent"]),
    ("smart_queue", &["sqm_enabled"]),
    ("isolate_p2p", &["torrent_isolation"]),
    ("game_console_optimizer", &["console_gaming_mode"]),
    ("torrserver_direct_enabled", &["torrserver_direct"]),
    ("snapshot_enabled", &["snapshot_enable"]),
    ("snapshot_max_count", &["snapshot_max"]),
];
pub(crate) const SECTION_ALIAS_PAIRS: &[(&str, &[&str])] = &[
    ("label", &["name"]),
    ("connection_type", &["action_mode"]),
    ("outbound_source_refs", &["source_refs"]),
    ("exclude_domains", &["excluded_domains"]),
    ("fully_routed_ips", &["client_ips"]),
    ("routed_dns_servers", &["routed_dns_server"]),
    ("dns_upstream_mode", &["dns_query_mode"]),
    ("active_selected_tag", &["selected_node_tag"]),
    ("tailscale_use_exit_node", &["tailscale_exit_node"]),
];
pub(crate) const CONDITION_ALIAS_PAIRS: &[(&str, &[&str])] = &[
    ("name", &["label"]),
    ("condition_type", &["operator"]),
    ("children", &["members", "condition_refs"]),
    ("exclude_domains", &["excluded_domains"]),
    ("user_subnets", &["ip_cidrs"]),
];
pub(crate) const SOURCE_ALIAS_PAIRS: &[(&str, &[&str])] = &[
    ("name", &["display_name", "label"]),
    ("tailscale_use_exit_node", &["tailscale_exit_node"]),
    ("wg_reserved", &["awg_reserved"]),
];
pub(crate) const BALANCER_ALIAS_PAIRS: &[(&str, &[&str])] = &[
    ("name", &["label"]),
    ("testing_url", &["probe_url"]),
    ("check_interval", &["interval_secs"]),
    ("tolerance", &["tolerance_ms"]),
    ("sticky_hash", &["sticky_hash_field"]),
];
pub(crate) const GROUP_ALIAS_PAIRS: &[(&str, &[&str])] = &[("name", &["display_name", "label"])];
pub(crate) const SERVER_ALIAS_PAIRS: &[(&str, &[&str])] = &[
    ("label", &["name"]),
    ("country", &["server_country"]),
    ("listen_port_range", &["port_range"]),
    ("public_port", &["external_port"]),
    ("behind_reverse_proxy", &["reverse_proxy"]),
    ("server_uuid", &["client_uuid"]),
    ("password", &["server_password"]),
    ("method", &["ss_method", "shadowsocks_method"]),
    ("tls_server_name", &["tls_domain"]),
    ("reality_handshake_server", &["reality_sni"]),
    ("mtproto_adtag", &["adtag"]),
    ("tailscale_use_exit_node", &["tailscale_exit_node"]),
];
pub(crate) const PROFILE_ALIAS_PAIRS: &[(&str, &[&str])] = &[
    ("label", &["name"]),
    ("device_ips", &["device_macs", "device_ip"]),
    ("blocked_domains", &["custom_blocked_domains"]),
    ("schedule_ref", &["schedule_window"]),
];
pub(crate) const SCHEDULE_ALIAS_PAIRS: &[(&str, &[&str])] = &[
    ("label", &["name"]),
    ("profile_refs", &["profile"]),
    ("device_ips", &["device_ip"]),
    ("target", &["target_id"]),
];
pub(crate) const TELEGRAM_ALIAS_PAIRS: &[(&str, &[&str])] = &[
    ("admin_ids", &["allowed_chat_ids", "admin_id"]),
    ("poll_interval", &["polling_interval"]),
    (
        "notify_crash",
        &["notify_on_core_restart", "notify_core_crash"],
    ),
    (
        "notify_server_switch",
        &["notify_on_wan_drop", "notify_wan_failover"],
    ),
];

pub(crate) fn dedup_object_alias_keys(
    obj: &mut serde_json::Map<String, Value>,
    pairs: &[(&str, &[&str])],
) -> usize {
    let mut fixed = 0usize;
    for &(canonical, aliases) in pairs {
        let has_canonical = obj.contains_key(canonical);
        let present_aliases: Vec<&str> = aliases
            .iter()
            .copied()
            .filter(|a| obj.contains_key(*a))
            .collect();
        let total_present = usize::from(has_canonical) + present_aliases.len();
        if total_present <= 1 {
            continue;
        }
        let mut chosen = if has_canonical {
            obj.get(canonical).cloned()
        } else {
            None
        };
        for alias in present_aliases {
            if let Some(alias_val) = obj.remove(alias) {
                fixed += 1;
                if chosen.is_none()
                    || (chosen.as_ref().is_some_and(is_json_value_empty)
                        && !is_json_value_empty(&alias_val))
                {
                    chosen = Some(alias_val);
                }
            }
        }
        if let Some(val) = chosen {
            obj.insert(canonical.to_string(), val);
        }
    }
    fixed
}

pub(crate) fn from_json_slice_deduped<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    pairs: &[(&str, &[&str])],
) -> Result<T, serde_json::Error> {
    let mut val: Value = serde_json::from_slice(bytes)?;
    if let Some(obj) = val.as_object_mut() {
        dedup_object_alias_keys(obj, pairs);
    }
    serde_json::from_value(val)
}

/// Remove conflicting alias keys when both canonical and aliased field names are present
/// in the same JSON object (e.g. `label` + `name`), preventing strict `serde` duplicate-field failures.
pub fn sanitize_duplicate_alias_keys(val: &mut Value) -> usize {
    let Some(root) = val.as_object_mut() else {
        return 0;
    };
    let mut fixed = 0usize;

    if let Some(obj) = root.get_mut("settings").and_then(Value::as_object_mut) {
        fixed += dedup_object_alias_keys(obj, SETTINGS_ALIAS_PAIRS);
    }
    if let Some(obj) = root.get_mut("telegram").and_then(Value::as_object_mut) {
        fixed += dedup_object_alias_keys(obj, TELEGRAM_ALIAS_PAIRS);
    }

    type ArrayAliasSpec<'a> = (&'a str, &'a [(&'a str, &'a [&'a str])]);
    let array_specs: &[ArrayAliasSpec<'_>] = &[
        ("sections", SECTION_ALIAS_PAIRS),
        ("conditions", CONDITION_ALIAS_PAIRS),
        ("outbound_sources", SOURCE_ALIAS_PAIRS),
        ("balancers", BALANCER_ALIAS_PAIRS),
        ("outbound_groups", GROUP_ALIAS_PAIRS),
        ("servers", SERVER_ALIAS_PAIRS),
        ("profiles", PROFILE_ALIAS_PAIRS),
        ("schedules", SCHEDULE_ALIAS_PAIRS),
    ];
    for &(arr_key, pairs) in array_specs {
        if let Some(arr) = root.get_mut(arr_key).and_then(Value::as_array_mut) {
            for item in arr.iter_mut() {
                if let Some(obj) = item.as_object_mut() {
                    fixed += dedup_object_alias_keys(obj, pairs);
                }
            }
        }
    }

    fixed
}

/// Map a raw `disable_quic` spelling onto the stored pair (`disable_quic` flag plus
/// `disable_quic_mode`). The UI/UCI representation is the `off` / `tunneled` / `all`
/// enum written under the `disable_quic` key, while the store keeps a boolean flag
/// and a separate mode field. `None` marks a spelling neither the UI enum nor the
/// legacy flag form produces.
pub(crate) fn disable_quic_pair_from_raw(raw: &str) -> Option<(bool, Option<&'static str>)> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "off" | "0" | "false" | "no" => Some((false, Some("off"))),
        "tunneled" | "proxied" => Some((true, Some("tunneled"))),
        "all" => Some((true, Some("all"))),
        "1" | "true" | "on" | "yes" => Some((true, None)),
        _ => None,
    }
}

/// Resolve the effective `disable_quic_mode` for a flag-only `disable_quic` spelling:
/// mirror the UCI import precedence where a flag with an empty/`off` mode means `all`.
pub(crate) fn disable_quic_effective_mode(cur_mode: &str) -> String {
    let cur = cur_mode.trim().to_ascii_lowercase();
    if matches!(cur.as_str(), "" | "off") {
        "all".to_string()
    } else {
        cur
    }
}

/// Normalize a UI/UCI `disable_quic` enum string (`off` / `tunneled` / `all`) stored
/// under the boolean `settings.disable_quic` field into the flag + mode pair, so a
/// value the UI legitimately produces never fails store parsing (and never triggers
/// a known_good rollback). Returns true when the JSON value changed.
pub(super) fn normalize_disable_quic_json(val: &mut Value) -> bool {
    let Some(settings) = val.get_mut("settings").and_then(Value::as_object_mut) else {
        return false;
    };
    let Some(Value::String(raw)) = settings.get("disable_quic") else {
        return false;
    };
    let raw = raw.clone();
    let (flag, mode) = disable_quic_pair_from_raw(&raw).unwrap_or((true, None));
    let eff_mode = match mode {
        Some(m) => m.to_string(),
        None => {
            let cur = settings
                .get("disable_quic_mode")
                .and_then(Value::as_str)
                .unwrap_or_default();
            disable_quic_effective_mode(cur)
        }
    };
    settings.insert("disable_quic".to_string(), Value::Bool(flag));
    settings.insert("disable_quic_mode".to_string(), Value::String(eff_mode));
    true
}

pub fn is_yaml_store_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("yaml") || ext.eq_ignore_ascii_case("yml"))
}

pub fn store_has_user_entities(data: &RouterStoreData) -> bool {
    !data.sections.is_empty()
        || !data.conditions.is_empty()
        || !data.outbound_sources.is_empty()
        || !data.balancers.is_empty()
        || !data.outbound_groups.is_empty()
        || !data.servers.is_empty()
        || !data.profiles.is_empty()
        || !data.schedules.is_empty()
}

pub(super) fn raw_store_lacks_control_plane(raw: &str) -> bool {
    let trimmed = raw.trim_start_matches('\u{FEFF}').trim_start();
    if trimmed.is_empty() || trimmed.starts_with('{') {
        return false;
    }
    crate::yaml_codec::parse_yaml(raw)
        .ok()
        .and_then(|v| v.as_object().cloned())
        .is_some_and(|m| !m.contains_key("router") && !m.contains_key("settings"))
}

pub(super) fn sub_cache_path_for(store_path: &Path) -> PathBuf {
    #[cfg(test)]
    {
        let stem = store_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("tachyon");
        store_path.with_file_name(format!(".{stem}.sub_cache.json"))
    }
    #[cfg(not(test))]
    {
        let _ = store_path;
        runtime_state_dir().join("sub_cache.json")
    }
}

pub(super) fn hydrate_sub_cache_from_tmpfs(store_path: &Path, data: &mut RouterStoreData) {
    let cache_path = sub_cache_path_for(store_path);
    let Ok(raw) = std::fs::read_to_string(&cache_path) else {
        return;
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) else {
        return;
    };
    for src in &mut data.outbound_sources {
        if src.cached_nodes.is_empty()
            && let Some(nodes_val) = map.get(&src.id)
            && let Ok(nodes) = serde_json::from_value::<Vec<ParsedProxyNode>>(nodes_val.clone())
        {
            src.cached_nodes = nodes;
        }
    }
}

pub(super) fn build_control_plane_yaml_map(
    data: &RouterStoreData,
) -> serde_json::Map<String, Value> {
    let mut full_map = crate::store::to_json_value_via_compact(data)
        .ok()
        .and_then(|v| match v {
            Value::Object(m) => Some(m),
            _ => None,
        })
        .unwrap_or_default();
    let mut map = serde_json::Map::new();
    let mut router_obj = serde_json::Map::new();
    for key in [
        "settings",
        "sections",
        "conditions",
        "outbound_sources",
        "balancers",
        "outbound_groups",
        "servers",
        "applied_migrations",
    ] {
        if let Some(v) = full_map.remove(key) {
            router_obj.insert(key.to_string(), v);
        }
    }
    map.insert("router".to_string(), Value::Object(router_obj));
    map.insert(
        "devices".to_string(),
        full_map
            .remove("device_registry")
            .unwrap_or_else(|| json!({})),
    );
    let mut policies = serde_json::Map::new();
    for key in ["profiles", "schedules", "guest_mode"] {
        if let Some(v) = full_map.remove(key) {
            policies.insert(key.to_string(), v);
        }
    }
    map.insert("policies".to_string(), Value::Object(policies));
    map.insert(
        "telegram".to_string(),
        full_map.remove("telegram").unwrap_or_else(|| json!({})),
    );
    map
}

pub fn build_unified_tachyon_yaml_map(data: &RouterStoreData) -> serde_json::Map<String, Value> {
    let mut doc = match crate::config_gen::compile_core_config_v1_yaml_with_wan6(
        data,
        detect_wan6_runtime_available(),
    ) {
        Ok(Value::Object(m)) => m,
        _ => {
            let mut fallback = serde_json::Map::new();
            fallback.insert(
                "schema".to_string(),
                Value::String(crate::yaml_codec::SCHEMA_V1_ID.to_string()),
            );
            fallback
        }
    };

    for (k, v) in build_control_plane_yaml_map(data) {
        doc.insert(k, v);
    }
    doc
}

pub(super) fn extract_router_store_value_from_v1(val: Value) -> Option<Value> {
    let obj = val.as_object()?;
    let router_obj = obj.get("router")?.as_object()?;
    let mut flat = router_obj.clone();
    if let Some(devices) = obj.get("devices") {
        flat.entry("device_registry".to_string())
            .or_insert_with(|| devices.clone());
    }
    if let Some(policies) = obj.get("policies").and_then(Value::as_object) {
        for key in ["profiles", "schedules", "guest_mode"] {
            if let Some(v) = policies.get(key) {
                flat.entry(key.to_string()).or_insert_with(|| v.clone());
            }
        }
    }
    if let Some(tg) = obj.get("telegram") {
        flat.entry("telegram".to_string())
            .or_insert_with(|| tg.clone());
    }
    Some(Value::Object(flat))
}

pub(super) fn parse_store_value_tolerant(
    mut val: Value,
) -> anyhow::Result<(RouterStoreData, usize)> {
    if val
        .as_object()
        .is_some_and(|m| m.contains_key("router") && m.get("settings").is_none())
        && let Some(extracted) = extract_router_store_value_from_v1(val.clone())
    {
        val = extracted;
    } else if val.as_object().is_some_and(|m| {
        !m.contains_key("settings")
            && (m.get("schema").and_then(Value::as_str) == Some(crate::yaml_codec::SCHEMA_V1_ID)
                || m.contains_key("upstreams")
                || m.contains_key("listeners"))
    }) {
        // Minimal hand-authored `tachyon/v1` YAML without explicit `router:` control plane
        let base = RouterStoreData::empty_base();
        return Ok((base, 1));
    }

    let mut fixed = sanitize_duplicate_alias_keys(&mut val);
    fixed += usize::from(normalize_disable_quic_json(&mut val));
    let parsed = serde_json::from_value::<RouterStoreData>(val)?;
    Ok((parsed, fixed))
}

/// Parse `RouterStoreData` strictly first (JSON or `tachyon/v1` YAML); if that fails
/// due to duplicate keys or canonical+alias collisions, normalize via `serde_json::Value` and retry.
/// Returns `(parsed_store, normalized_count)` where `normalized_count > 0` indicates
/// duplicate/alias keys were cleaned up without losing user data.
pub fn parse_store_from_str_tolerant(raw: &str) -> anyhow::Result<(RouterStoreData, usize)> {
    let trimmed = raw.trim_start_matches('\u{FEFF}').trim_start();
    if trimmed.starts_with('{') {
        let mut val = crate::store::parse_value_from_str(trimmed)?;
        let mut fixed = sanitize_duplicate_alias_keys(&mut val);
        fixed += usize::from(normalize_disable_quic_json(&mut val));
        let parsed = serde_json::from_value::<RouterStoreData>(val)?;
        Ok((parsed, fixed))
    } else {
        let yaml_val = crate::yaml_codec::parse_yaml(raw)
            .map_err(|e| anyhow::anyhow!("YAML syntax error: {e}"))?;
        parse_store_value_tolerant(yaml_val)
    }
}

pub(super) fn save_rejected_store_backup(path: &Path, corrupt_bytes: &[u8]) -> Option<PathBuf> {
    if corrupt_bytes.is_empty() {
        return None;
    }
    let base_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("tachyon.json");
    let corrupt_name = format!("{base_name}.corrupt");
    let corrupt_backup = path.with_file_name(&corrupt_name);
    let _ = crate::crypto_gen::write_file_if_changed(&corrupt_backup, corrupt_bytes);

    let ts = unix_now_u64();
    let rejected_prefix = format!("{base_name}.rejected.");
    let rejected_name = format!("{rejected_prefix}{ts}");
    let rejected_path = path.with_file_name(&rejected_name);
    let _ = crate::crypto_gen::write_file_if_changed(&rejected_path, corrupt_bytes);

    if let Some(parent) = path.parent()
        && let Ok(entries) = std::fs::read_dir(parent)
    {
        let mut rejected_files: Vec<(String, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let fname = e.file_name().to_string_lossy().to_string();
                fname
                    .starts_with(&rejected_prefix)
                    .then(|| (fname, e.path()))
            })
            .collect();
        rejected_files.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, old_path) in rejected_files.into_iter().skip(3) {
            let _ = std::fs::remove_file(old_path);
        }
    }
    Some(rejected_path)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct PersistedWebSessionEntry {
    pub(super) exp: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(super) user: String,
}

pub(super) fn web_sessions_path_in(dir: &Path) -> PathBuf {
    dir.join("web-sessions.json")
}

pub(crate) fn load_web_sessions_in(
    dir: &Path,
    now: i64,
) -> (HashMap<String, i64>, HashMap<String, String>) {
    let mut sessions = HashMap::new();
    let mut users = HashMap::new();
    let Ok(raw) = std::fs::read_to_string(web_sessions_path_in(dir)) else {
        return (sessions, users);
    };
    let Ok(parsed) =
        crate::store::from_json_str_via_value::<HashMap<String, PersistedWebSessionEntry>>(&raw)
    else {
        return (sessions, users);
    };
    for (token, entry) in parsed {
        if token.is_empty() || entry.exp <= now {
            continue;
        }
        sessions.insert(token.clone(), entry.exp);
        if !entry.user.is_empty() {
            users.insert(token, entry.user);
        }
    }
    (sessions, users)
}

pub(crate) fn persist_web_sessions_in(
    dir: &Path,
    sessions: &HashMap<String, i64>,
    users: &HashMap<String, String>,
    now: i64,
) {
    let path = web_sessions_path_in(dir);
    let mut active: HashMap<&str, PersistedWebSessionEntry> = HashMap::new();
    for (token, &exp) in sessions {
        if token.is_empty() || exp <= now {
            continue;
        }
        active.insert(
            token.as_str(),
            PersistedWebSessionEntry {
                exp,
                user: users.get(token).cloned().unwrap_or_default(),
            },
        );
    }
    if active.is_empty() {
        let _ = std::fs::remove_file(&path);
        return;
    }
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let Ok(bytes) = serde_json::to_vec(&active) else {
        return;
    };
    let tmp_path = dir.join(format!("web-sessions.json.tmp.{}", std::process::id()));
    if std::fs::write(&tmp_path, &bytes).is_err() {
        let _ = std::fs::remove_file(&tmp_path);
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o600));
    }
    if std::fs::rename(&tmp_path, &path).is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }
}

pub struct AppState {
    pub path: PathBuf,
    pub lkg_path: PathBuf,
    pub data: RwLock<RouterStoreData>,
    pub live: RwLock<LiveTelemetry>,
    /// Session token -> expiry unix timestamp (bounded to `MAX_SESSIONS`).
    pub sessions: RwLock<HashMap<String, i64>>,
    /// Session token -> authenticated username (for `/api/auth/status`).
    pub session_users: RwLock<HashMap<String, String>>,
    /// Random per-daemon runtime token for local CLI IPC forwarding (`X-Tachyon-Local-Token`).
    pub local_ipc_token: String,
    pub dirty: AtomicBool,
    pub last_telemetry_access_ts: PortableAtomicU64,
    pub last_disk_mtime_ns: PortableAtomicU64,
    pub last_disk_fingerprint: std::sync::RwLock<Option<DiskFingerprint>>,
    pub last_disk_sha256: std::sync::RwLock<String>,
    pub store_generation: PortableAtomicU64,
    #[cfg(test)]
    pub ui_dir_override: std::sync::RwLock<Option<PathBuf>>,
}

impl AppState {
    pub fn store_generation(&self) -> u64 {
        self.store_generation.load(Ordering::Acquire)
    }

    pub fn bump_generation(&self) -> u64 {
        self.store_generation.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn touch_telemetry_access(&self) {
        self.last_telemetry_access_ts
            .store(unix_now_u64(), Ordering::Release);
    }

    pub fn is_telemetry_active(&self, now_secs: u64, window_secs: u64) -> bool {
        let last = self.last_telemetry_access_ts.load(Ordering::Acquire);
        last != 0 && now_secs.saturating_sub(last) <= window_secs
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Acquire)
    }

    pub async fn persist_sessions(&self) {
        let (sessions, users) = {
            // Canonical lock order (`sessions` -> `session_users`).
            let s = self.sessions.read().await.clone();
            let u = self.session_users.read().await.clone();
            (s, u)
        };
        #[cfg(not(test))]
        persist_web_sessions_in(&runtime_state_dir(), &sessions, &users, unix_now_secs());
        #[cfg(test)]
        let _ = (sessions, users);
    }

    pub fn refresh_disk_fingerprint(&self) {
        let fp = file_disk_fingerprint(&self.path);
        self.last_disk_mtime_ns
            .store(fp.map_or(0, |f| f.mtime_ns), Ordering::Release);
        if let Ok(mut guard) = self.last_disk_fingerprint.write() {
            *guard = fp;
        }
        if let Some(sha) = file_sha256_hex(&self.path)
            && let Ok(mut guard) = self.last_disk_sha256.write()
        {
            *guard = sha;
        }
    }

    pub fn is_disk_fingerprint_unchanged(&self) -> bool {
        let Some(cur_fp) = file_disk_fingerprint(&self.path) else {
            return false;
        };
        self.last_disk_fingerprint
            .read()
            .ok()
            .and_then(|g| *g)
            .is_some_and(|prev_fp| prev_fp == cur_fp)
    }

    pub fn is_disk_modified_externally(&self) -> bool {
        if !self.path.exists() {
            return false;
        }
        let Some(cur_sha) = file_sha256_hex(&self.path) else {
            return false;
        };
        let prev_sha = self
            .last_disk_sha256
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();
        if prev_sha.is_empty() {
            let cur_mtime = file_mtime_ns(&self.path);
            let prev_mtime = self.last_disk_mtime_ns.load(Ordering::Acquire);
            return prev_mtime != 0 && cur_mtime != prev_mtime;
        }
        cur_sha != prev_sha
    }
}

pub(super) fn try_load_store_raw_and_parsed(
    path: &Path,
) -> anyhow::Result<(String, RouterStoreData, usize)> {
    let raw = std::fs::read_to_string(path)?;
    let (parsed, normalized) = parse_store_from_str_tolerant(&raw)?;
    if normalized > 0 {
        eprintln!(
            "[tachyon] normalized {normalized} duplicate/alias key(s) in {} without losing store changes",
            path.display()
        );
    }
    Ok((raw, parsed, normalized))
}

pub(super) fn recover_or_load_existing_store(
    path: &Path,
    lkg_path: &Path,
) -> anyhow::Result<(String, RouterStoreData, bool, Option<String>)> {
    match try_load_store_raw_and_parsed(path) {
        Ok((raw, parsed, normalized)) => {
            if raw_store_lacks_control_plane(&raw)
                && !store_has_user_entities(&parsed)
                && lkg_path.exists()
                && let Ok((lkg_raw, lkg_parsed, _)) = try_load_store_raw_and_parsed(lkg_path)
                && store_has_user_entities(&lkg_parsed)
            {
                let rejected_path = save_rejected_store_backup(path, raw.as_bytes());
                let saved_hint = rejected_path
                    .as_ref()
                    .map(|p| format!("; отвергнутый файл сохранён в {}", p.display()))
                    .unwrap_or_default();
                let warn_msg = format!(
                    "Хранилище {} утратило секцию router; выполнен откат на {}{saved_hint}",
                    path.display(),
                    lkg_path.display()
                );
                eprintln!("[tachyon] {warn_msg}");
                return Ok((lkg_raw, lkg_parsed, true, Some(warn_msg)));
            }
            Ok((raw, parsed, normalized > 0, None))
        }
        Err(primary_err) => {
            let rejected_path = std::fs::read(path)
                .ok()
                .and_then(|bytes| save_rejected_store_backup(path, &bytes));
            if lkg_path.exists()
                && let Ok((lkg_raw, lkg_parsed, _)) = try_load_store_raw_and_parsed(lkg_path)
            {
                let saved_hint = rejected_path
                    .as_ref()
                    .map(|p| format!("; отвергнутый файл сохранён в {}", p.display()))
                    .unwrap_or_default();
                let warn_msg = format!(
                    "Хранилище {} недоступно или повреждено ({primary_err:#}); выполнен откат на {}{saved_hint}",
                    path.display(),
                    lkg_path.display()
                );
                eprintln!("[tachyon] {warn_msg}");
                return Ok((lkg_raw, lkg_parsed, true, Some(warn_msg)));
            }
            Err(primary_err)
        }
    }
}

pub(crate) fn normalize_loaded_store_data(
    parsed: &mut RouterStoreData,
    raw: &str,
    path: &Path,
) -> bool {
    let raw_val = serde_json::from_str::<serde_json::Value>(raw).ok();
    let raw_has_ipv6_mode = raw_val
        .as_ref()
        .and_then(|v| v.pointer("/settings/ipv6_mode"))
        .and_then(|v| v.as_str())
        .is_some();
    let raw_enable_ipv6 = raw_val
        .as_ref()
        .and_then(|v| v.pointer("/settings/enable_ipv6"))
        .and_then(|v| v.as_bool());
    let mut migrated = false;

    if !raw_has_ipv6_mode && let Some(en) = raw_enable_ipv6 {
        parsed.settings.ipv6_mode = if en {
            "dual_stack".to_string()
        } else {
            "off".to_string()
        };
        migrated = true;
    }
    let norm_ui = normalize_ui_mode(&parsed.settings.ui_mode);
    if norm_ui != parsed.settings.ui_mode {
        parsed.settings.ui_mode = norm_ui;
        migrated = true;
    }
    let norm_auth_mode = normalize_panel_auth_mode(&parsed.settings.panel_auth_mode);
    if norm_auth_mode != parsed.settings.panel_auth_mode {
        parsed.settings.panel_auth_mode = norm_auth_mode;
        migrated = true;
    }
    if ensure_entware_default_panel_auth(&mut parsed.settings) {
        migrated = true;
    }
    let norm_v6 = normalize_ipv6_mode(&parsed.settings.ipv6_mode);
    if norm_v6 != parsed.settings.ipv6_mode {
        parsed.settings.ipv6_mode = norm_v6;
        migrated = true;
    }
    let norm_safe_mins =
        normalize_safe_update_confirm_mins(parsed.settings.safe_update_confirm_mins);
    if norm_safe_mins != parsed.settings.safe_update_confirm_mins {
        parsed.settings.safe_update_confirm_mins = norm_safe_mins;
        migrated = true;
    }
    if parsed.settings.ipv6_mode == "dual_stack" && !parsed.settings.enable_ipv6 {
        parsed.settings.enable_ipv6 = true;
        migrated = true;
    } else if parsed.settings.ipv6_mode == "off" && parsed.settings.enable_ipv6 {
        parsed.settings.enable_ipv6 = false;
        migrated = true;
    }
    let norm_dns = normalize_dns_strategy(&parsed.settings.dns_strategy);
    if norm_dns != parsed.settings.dns_strategy {
        parsed.settings.dns_strategy = norm_dns;
        migrated = true;
    }
    let norm_tcp = normalize_tcp_profile(&parsed.settings.tcp_profile);
    if norm_tcp != parsed.settings.tcp_profile {
        parsed.settings.tcp_profile = norm_tcp;
        migrated = true;
    }
    let safe_cache = sanitize_cache_path(&parsed.settings.cache_path);
    if safe_cache != parsed.settings.cache_path {
        parsed.settings.cache_path = safe_cache;
        migrated = true;
    }
    let norm_log = normalize_core_log_level(&parsed.settings.log_level);
    if norm_log != parsed.settings.log_level {
        parsed.settings.log_level = norm_log.to_string();
        migrated = true;
    }

    // If store still matches the unedited initial template (e.g. a package hook
    // initialized `tachyon.json` before legacy backup/config was restored) and has not
    // yet recorded `legacy_uci_imported_v1`, perform a one-shot UCI import.
    let already_imported = parsed
        .applied_migrations
        .iter()
        .any(|m| m == LEGACY_UCI_IMPORTED_MIGRATION);
    if !already_imported
        && parsed.is_seeded_default_store()
        && (Path::new("/etc/config/tachyon").exists() || Path::new(LEGACY_UCI_BACKUP_PATH).exists())
    {
        let count = parsed.import_legacy_router_files();
        if count > 0 {
            migrated = true;
        }
    }
    if parsed.apply_relax_probe_intervals_v1() {
        migrated = true;
    }
    if parsed.apply_fail_closed_auto_defaults() {
        migrated = true;
    }
    if parsed.apply_selective_tproxy_default_v1() {
        migrated = true;
    }
    if parsed.apply_disable_luci_launcher_auto_open_v1() {
        migrated = true;
    }
    if parsed.apply_ai_lists_1_8() {
        migrated = true;
    }
    if parsed.apply_strip_redundant_composite_parent_domains_v1() {
        migrated = true;
    }
    let sections_json = path.parent().map(|p| p.join("config_sections.json"));
    if parsed.apply_separate_condition_domains_v1(sections_json.as_deref()) {
        migrated = true;
    }
    if parsed.apply_section_condition_operator_default_or_v1_with_json(sections_json.as_deref()) {
        migrated = true;
    }
    if parsed.settings.subscription_engine != "core" {
        parsed.settings.subscription_engine = "core".to_string();
        migrated = true;
    }
    for src in &mut parsed.outbound_sources {
        if src.source_type == "tewfai" && !src.username.is_empty() {
            if src.uuid.is_empty() {
                src.uuid = std::mem::take(&mut src.username);
            } else {
                src.username.clear();
            }
            migrated = true;
        }
        if src.subscription_engine != "core" {
            src.subscription_engine = "core".to_string();
            migrated = true;
        }
        let dec_title = decode_sub_header_value(&src.sub_title);
        if dec_title != src.sub_title {
            src.sub_title = dec_title;
            migrated = true;
        }
        let dec_announce = decode_sub_header_value(&src.sub_announce);
        if dec_announce != src.sub_announce {
            src.sub_announce = dec_announce;
            migrated = true;
        }
    }
    // Strip stale legacy DPI option fields from non-desync sections so they never
    // trigger false section errors or phantom badges in UI.
    for sec in &mut parsed.sections {
        if !matches!(
            sec.connection_type.as_str(),
            "desync" | "zapret" | "zapret2"
        ) && !matches!(sec.action.as_str(), "desync" | "zapret" | "zapret2")
        {
            if !sec.nfqws2_opt.is_empty() {
                sec.nfqws2_opt.clear();
                migrated = true;
            }
            if !sec.nfqws_opt.is_empty() {
                sec.nfqws_opt.clear();
                migrated = true;
            }
            if !sec.byedpi_cmd_opts.is_empty() {
                sec.byedpi_cmd_opts.clear();
                migrated = true;
            }
        }
    }
    migrated
}

pub(crate) fn write_store_json_if_changed(
    path: &Path,
    data: &RouterStoreData,
) -> anyhow::Result<bool> {
    let raw_bytes: Vec<u8> = if is_yaml_store_path(path) {
        let is_known_good = path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| n.contains("known_good"));
        let yaml_text = match std::fs::read_to_string(path) {
            Ok(existing)
                if !is_known_good
                    && !existing.trim().is_empty()
                    && crate::yaml_codec::parse_yaml(&existing)
                        .ok()
                        .and_then(|v| v.as_object().cloned())
                        .is_some_and(|m| {
                            m.contains_key("listeners")
                                || m.contains_key("upstreams")
                                || m.contains_key("routing")
                        }) =>
            {
                let cp_map = build_control_plane_yaml_map(data);
                crate::yaml_codec::patch_yaml_sections(&existing, &cp_map, &[]).unwrap_or_else(
                    |_| {
                        crate::yaml_codec::to_yaml_string(&Value::Object(
                            build_unified_tachyon_yaml_map(data),
                        ))
                    },
                )
            }
            Ok(existing) if !existing.trim().is_empty() => {
                let doc_map = build_unified_tachyon_yaml_map(data);
                crate::yaml_codec::patch_yaml_document(&existing, &doc_map, true)
                    .unwrap_or_else(|_| crate::yaml_codec::to_yaml_string(&Value::Object(doc_map)))
            }
            _ => {
                let doc_map = build_unified_tachyon_yaml_map(data);
                crate::yaml_codec::to_yaml_string(&Value::Object(doc_map))
            }
        };
        yaml_text.into_bytes()
    } else {
        crate::store::to_json_vec_pretty_via_compact(data)?
    };

    if crate::platform::is_entware() {
        let written = crate::platform::write_file_if_changed_durable(path, &raw_bytes)?;
        #[cfg(unix)]
        if written {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(written)
    } else {
        let written = crypto_gen::write_bytes_with_mode_if_changed(path, &raw_bytes, 0o600)?;
        #[cfg(unix)]
        if written {
            crate::platform::sync_parent_dir(path);
        }
        Ok(written)
    }
}

impl AppState {
    #[inline(never)]
    fn load_or_create_migrate_legacy(
        path: &Path,
        lkg_path: &Path,
        legacy_json_path: &Path,
        legacy_lkg_path: &Path,
    ) -> anyhow::Result<(Box<RouterStoreData>, Option<String>)> {
        let legacy_raw = std::fs::read_to_string(legacy_json_path)?;
        if let Some(parent) = path.parent() {
            let backup_dir = parent.join("backup-pre-yaml");
            let backup_path = backup_dir.join("tachyon.json");
            let _ = crypto_gen::write_file_if_changed(&backup_path, legacy_raw.as_bytes());
            if legacy_lkg_path.is_file()
                && let Ok(lkg_raw) = std::fs::read(legacy_lkg_path)
            {
                let _ = crypto_gen::write_file_if_changed(
                    backup_dir.join("tachyon.known_good.json"),
                    &lkg_raw,
                );
            }
            if path.is_file()
                && let Ok(prev_yaml) = std::fs::read(path)
            {
                let _ = crypto_gen::write_file_if_changed(
                    backup_dir.join("tachyon.yaml.prev"),
                    &prev_yaml,
                );
                let _ = std::fs::remove_file(path);
            }
        }
        let (mut parsed, _) = parse_store_from_str_tolerant(&legacy_raw)?;
        let _ = normalize_loaded_store_data(&mut parsed, &legacy_raw, path);
        let written_yaml = write_store_json_if_changed(path, &parsed).unwrap_or(false);
        let _ = write_store_json_if_changed(lkg_path, &parsed);
        if path.is_file() && (written_yaml || std::fs::metadata(path).is_ok_and(|m| m.len() > 0)) {
            let _ = std::fs::remove_file(legacy_json_path);
            if legacy_lkg_path.is_file() {
                let _ = std::fs::remove_file(legacy_lkg_path);
            }
        }
        let recovery_warning = Some(format!(
            "Автомиграция {} -> {} (резервная копия сохранена в backup-pre-yaml/tachyon.json)",
            legacy_json_path.display(),
            path.display()
        ));
        Ok((Box::new(parsed), recovery_warning))
    }

    #[inline(never)]
    fn load_or_create_existing(
        path: &Path,
        lkg_path: &Path,
        yaml_mode: bool,
    ) -> anyhow::Result<(Box<RouterStoreData>, Option<String>)> {
        let (raw, mut parsed, needs_rewrite, warn_opt) =
            recover_or_load_existing_store(path, lkg_path)?;
        if yaml_mode {
            hydrate_sub_cache_from_tmpfs(path, &mut parsed);
        }
        let migrated = normalize_loaded_store_data(&mut parsed, &raw, path) || needs_rewrite;
        if migrated {
            let _ = write_store_json_if_changed(path, &parsed);
        }
        Ok((Box::new(parsed), warn_opt))
    }

    #[inline(never)]
    fn load_or_create_legacy_lkg(
        path: &Path,
        lkg_path: &Path,
        legacy_lkg_path: &Path,
    ) -> anyhow::Result<(Box<RouterStoreData>, Option<String>)> {
        let (raw, mut parsed, _, warn_opt) = recover_or_load_existing_store(path, legacy_lkg_path)?;
        hydrate_sub_cache_from_tmpfs(path, &mut parsed);
        let _ = normalize_loaded_store_data(&mut parsed, &raw, path);
        let _ = write_store_json_if_changed(path, &parsed);
        let _ = write_store_json_if_changed(lkg_path, &parsed);
        Ok((Box::new(parsed), warn_opt))
    }

    #[inline(never)]
    fn load_or_create_default(path: &Path) -> Box<RouterStoreData> {
        let default_data = Box::new(RouterStoreData::default());
        let _ = write_store_json_if_changed(path, &default_data);
        default_data
    }

    #[inline(never)]
    fn build_initial_app_state(
        path: PathBuf,
        lkg_path: PathBuf,
        data: Box<RouterStoreData>,
        recovery_warning: Option<String>,
    ) -> Arc<Self> {
        let disk_fp = file_disk_fingerprint(&path);
        let disk_mtime = disk_fp.map_or(0, |f| f.mtime_ns);
        let disk_sha = file_sha256_hex(&path).unwrap_or_default();

        let runtime_ver_path = runtime_state_dir().join("tachyon-core-version");
        let persistent_ver_path = crate::platform::paths()
            .data_dir
            .join("tachyon-core-version");
        let core_ver = std::fs::read_to_string(&runtime_ver_path)
            .or_else(|_| std::fs::read_to_string(&persistent_ver_path))
            .or_else(|_| std::fs::read_to_string("/etc/tachyon/tachyon-core-version"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "0.3.7".to_string());

        let mut live = LiveTelemetry {
            core_version: core_ver,
            lan_devices: crate::sys_info::discover_lan_devices(),
            last_store_recovery_warning: recovery_warning.clone(),
            ..Default::default()
        };
        if let Some(ref warn_msg) = recovery_warning {
            live.push_event("warn", "store", warn_msg);
        }
        live.push_event("info", "store", "Configuration store initialized");

        #[cfg(not(test))]
        let (loaded_sessions, loaded_users) =
            load_web_sessions_in(&runtime_state_dir(), unix_now_secs());
        #[cfg(test)]
        let (loaded_sessions, loaded_users) = (HashMap::new(), HashMap::new());

        Arc::new(Self {
            path,
            lkg_path,
            data: RwLock::new(*data),
            live: RwLock::new(live),
            sessions: RwLock::new(loaded_sessions),
            session_users: RwLock::new(loaded_users),
            local_ipc_token: crypto_gen::generate_alnum(32),
            dirty: AtomicBool::new(false),
            last_telemetry_access_ts: PortableAtomicU64::new(0),
            last_disk_mtime_ns: PortableAtomicU64::new(disk_mtime),
            last_disk_fingerprint: std::sync::RwLock::new(disk_fp),
            last_disk_sha256: std::sync::RwLock::new(disk_sha),
            store_generation: PortableAtomicU64::new(1),
            #[cfg(test)]
            ui_dir_override: std::sync::RwLock::new(None),
        })
    }

    pub fn load_or_create(path: impl AsRef<Path>) -> anyhow::Result<Arc<Self>> {
        Self::load_or_create_impl(path.as_ref())
    }

    #[inline(never)]
    fn load_or_create_impl(path_ref: &Path) -> anyhow::Result<Arc<Self>> {
        let path = path_ref.to_path_buf();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let yaml_mode = is_yaml_store_path(&path);
        let lkg_path = if yaml_mode {
            path.with_file_name("tachyon.known_good.yaml")
        } else {
            path.with_file_name("tachyon.known_good.json")
        };
        let legacy_lkg_path = path.with_file_name("tachyon.known_good.json");
        let legacy_json_path = path.with_file_name("tachyon.json");

        // Live legacy `tachyon.json` always takes precedence over stale `tachyon.known_good.json`
        // (and over an older `tachyon.yaml`, e.g. after a temporary rollback to JSON)
        // when auto-migrating to unified `tachyon.yaml`.
        let should_migrate_legacy = yaml_mode
            && legacy_json_path.try_exists()?
            && (!path.try_exists()? || file_mtime_ns(&legacy_json_path) > file_mtime_ns(&path));
        let (mut data, recovery_warning) = if should_migrate_legacy {
            Self::load_or_create_migrate_legacy(
                &path,
                &lkg_path,
                &legacy_json_path,
                &legacy_lkg_path,
            )?
        } else if path.try_exists()? || lkg_path.try_exists()? {
            Self::load_or_create_existing(&path, &lkg_path, yaml_mode)?
        } else if yaml_mode && legacy_lkg_path.try_exists()? {
            Self::load_or_create_legacy_lkg(&path, &lkg_path, &legacy_lkg_path)?
        } else {
            (Self::load_or_create_default(&path), None)
        };
        if yaml_mode {
            hydrate_sub_cache_from_tmpfs(&path, &mut data);
        }
        crate::keenetic_policy::apply_cached(&mut data, &path);

        Ok(Self::build_initial_app_state(
            path,
            lkg_path,
            data,
            recovery_warning,
        ))
    }

    /// Re-read and validate store JSON from disk (e.g. after an external edit via SSH/script).
    /// Preserves rejected file on error without silently rolling back to `known_good`.
    pub async fn reload_from_disk(&self) -> anyhow::Result<bool> {
        if self.is_disk_fingerprint_unchanged() {
            return Ok(false);
        }
        // Read and publish under the same lock used by in-process store writers.
        let mut current = self.data.write().await;
        if self.is_disk_fingerprint_unchanged() {
            return Ok(false);
        }
        let raw = std::fs::read_to_string(&self.path)?;
        if raw_store_lacks_control_plane(&raw) && store_has_user_entities(&current) {
            let _ = save_rejected_store_backup(&self.path, raw.as_bytes());
            anyhow::bail!(
                "Refusing to reload {}: missing router control plane while active store has entities",
                self.path.display()
            );
        }
        let (mut parsed, normalized) = match parse_store_from_str_tolerant(&raw) {
            Ok(res) => res,
            Err(e) => {
                let _ = save_rejected_store_backup(&self.path, raw.as_bytes());
                anyhow::bail!("Failed to parse {}: {e:#}", self.path.display());
            }
        };
        let migrated = normalize_loaded_store_data(&mut parsed, &raw, &self.path) || normalized > 0;
        if is_yaml_store_path(&self.path) {
            hydrate_sub_cache_from_tmpfs(&self.path, &mut parsed);
            for src in &mut parsed.outbound_sources {
                if src.cached_nodes.is_empty()
                    && let Some(prev_src) = current.outbound_sources.iter().find(|prev| {
                        prev.id == src.id
                            && prev.subscription_urls == src.subscription_urls
                            && prev.proxy_links == src.proxy_links
                            && !prev.cached_nodes.is_empty()
                    })
                {
                    src.cached_nodes = prev_src.cached_nodes.clone();
                }
            }
        }
        if migrated {
            let _ = write_store_json_if_changed(&self.path, &parsed);
        }
        *current = parsed;
        crate::keenetic_policy::apply_cached(&mut current, &self.path);
        self.dirty.store(false, Ordering::Release);
        self.bump_generation();
        self.refresh_disk_fingerprint();
        drop(current);
        self.live.write().await.push_event(
            "info",
            "store",
            &format!("Reloaded store configuration from {}", self.path.display()),
        );
        Ok(true)
    }

    /// Save current configuration to disk only if bytes changed (NAND flash wear protection).
    pub async fn save(&self) -> anyhow::Result<bool> {
        let d = self.data.read().await;
        self.save_locked(&d)
    }

    /// Persist the store while the caller holds its data lock.
    pub(crate) fn save_locked(&self, data: &RouterStoreData) -> anyhow::Result<bool> {
        let written = write_store_json_if_changed(&self.path, data)?;
        self.dirty.store(false, Ordering::Release);
        if written {
            self.bump_generation();
        }
        self.refresh_disk_fingerprint();
        Ok(written)
    }
}
