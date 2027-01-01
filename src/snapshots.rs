//! Native `tachyon-rs` configuration snapshots, profile import/export,
//! compact transfer codes (`tachyon://rs2/...`), factory reset, and streaming
//! binary version backup/rollback (`tachyon` & `tachyon-core`).
//!
//! 100% pure Rust, zero C/FFI crates, zero full-binary heap allocations,
//! and flash-wear safe via `crypto_gen::write_file_if_changed`.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as B64_STD, URL_SAFE_NO_PAD as B64_URL};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::crypto_gen;
use crate::store::{AppState, RouterStoreData, unix_now_secs};
use crate::transaction;

pub const PROFILE_FORMAT: &str = "tachyon-profile-v1";
pub const PROFILE_ENGINE: &str = "tachyon-rs";
pub const MAX_IMPORT_BYTES: usize = 4 * 1024 * 1024;
pub const DEFAULT_MAX_SNAPSHOTS: usize = 10;

static LAST_EXPORT_ASCII_JSON: OnceLock<Mutex<String>> = OnceLock::new();
static IMPORT_STAGING_BYTES: OnceLock<Mutex<Vec<u8>>> = OnceLock::new();

fn export_buffer() -> &'static Mutex<String> {
    LAST_EXPORT_ASCII_JSON.get_or_init(|| Mutex::new(String::new()))
}

fn import_buffer() -> &'static Mutex<Vec<u8>> {
    IMPORT_STAGING_BYTES.get_or_init(|| Mutex::new(Vec::new()))
}

/// Build a transient UCI-shaped JSON section map from `state.data` on demand
/// (never retained in a global shadow cache).
pub async fn transient_json_sections(state: &AppState) -> Map<String, Value> {
    let d = state.data.read().await;
    match crate::store::sync_store_to_json_sections(&d, None) {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotCounts {
    pub sections: usize,
    pub servers: usize,
    pub sources: usize,
    pub balancers: usize,
    pub conditions: usize,
    #[serde(default)]
    pub files: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotComponent {
    pub id: String,
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TachyonProfileV1 {
    pub format: String,
    #[serde(default = "default_engine")]
    pub engine: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default = "default_scope")]
    pub scope: String,
    #[serde(default)]
    pub template: bool,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub stamp: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub counts: SnapshotCounts,
    #[serde(default)]
    pub section_names: Vec<String>,
    #[serde(default)]
    pub components: Vec<SnapshotComponent>,
    #[serde(default)]
    pub store_data: Box<RouterStoreData>,
    #[serde(default)]
    pub config_sections: Map<String, Value>,
    #[serde(default)]
    pub certs: BTreeMap<String, String>,
}

fn default_engine() -> String {
    PROFILE_ENGINE.to_string()
}

fn default_version() -> String {
    crate::store::TACHYON_VERSION.to_string()
}

fn default_scope() -> String {
    "full".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BinaryBackupMeta {
    pub component: String,
    pub version: String,
    pub sha256: String,
    pub size: u64,
    pub backed_up_at: i64,
}

pub fn data_dir_for_state(state: &AppState) -> PathBuf {
    state
        .path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("/etc/tachyon"))
}

pub fn snapshots_dir(state: &AppState) -> PathBuf {
    data_dir_for_state(state).join("snapshots")
}

pub fn backups_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("backups")
}

fn certs_dir(state: &AppState) -> PathBuf {
    let local = data_dir_for_state(state).join("server-certs");
    if data_dir_for_state(state) != Path::new("/etc/tachyon") || !cfg!(target_os = "linux") {
        local
    } else {
        PathBuf::from("/etc/tachyon/server-certs")
    }
}

fn legacy_certs_dir(state: &AppState) -> PathBuf {
    let local = data_dir_for_state(state).join("certs");
    if local.exists() || !cfg!(target_os = "linux") {
        local
    } else {
        PathBuf::from("/etc/tachyon/certs")
    }
}

/// Convert Unix epoch seconds (UTC) into `YYYYMMDD-HHMMSS` using Howard Hinnant's civil calendar algorithm.
pub fn unix_secs_to_stamp(secs: i64) -> String {
    let t = secs.max(0);
    let days = t.div_euclid(86_400);
    let rem = t.rem_euclid(86_400);
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    format!("{year:04}{m:02}{d:02}-{hour:02}{minute:02}{second:02}")
}

fn sanitize_slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(48));
    for ch in raw.trim().chars() {
        if out.len() >= 48 {
            break;
        }
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else if ch.is_whitespace() || ch == '.' {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "snapshot".to_string()
    } else {
        trimmed.to_string()
    }
}

fn sanitize_snapshot_filename(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return None;
    }
    Some(trimmed.to_string())
}

fn compute_counts(
    store_data: &RouterStoreData,
    config_sections: &Map<String, Value>,
    certs_len: usize,
) -> (SnapshotCounts, Vec<String>) {
    let mut section_names: Vec<String> = store_data
        .sections
        .iter()
        .map(|s| {
            if s.label.trim().is_empty() {
                s.id.clone()
            } else {
                s.label.clone()
            }
        })
        .collect();

    let mut sec_cnt = store_data.sections.len();
    let mut srv_cnt = store_data.servers.len();
    let mut src_cnt = store_data.outbound_sources.len();
    let mut bal_cnt = store_data.balancers.len();
    let mut cond_cnt = store_data.conditions.len();

    if !config_sections.is_empty() {
        let mut cs_sec = 0usize;
        let mut cs_srv = 0usize;
        let mut cs_src = 0usize;
        let mut cs_bal = 0usize;
        let mut cs_cond = 0usize;
        let mut cs_names = Vec::new();
        for (k, v) in config_sections {
            let Some(obj) = v.as_object() else {
                continue;
            };
            match obj.get(".type").and_then(Value::as_str).unwrap_or("") {
                "section" => {
                    cs_sec += 1;
                    let label = obj
                        .get("name")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(k.as_str());
                    cs_names.push(label.to_string());
                }
                "server" => cs_srv += 1,
                "outbound_source" => cs_src += 1,
                "balancer" => cs_bal += 1,
                "condition" => cs_cond += 1,
                _ => {}
            }
        }
        sec_cnt = sec_cnt.max(cs_sec);
        srv_cnt = srv_cnt.max(cs_srv);
        src_cnt = src_cnt.max(cs_src);
        bal_cnt = bal_cnt.max(cs_bal);
        cond_cnt = cond_cnt.max(cs_cond);
        if section_names.is_empty() {
            section_names = cs_names;
        }
    }

    (
        SnapshotCounts {
            sections: sec_cnt,
            servers: srv_cnt,
            sources: src_cnt,
            balancers: bal_cnt,
            conditions: cond_cnt,
            files: certs_len,
        },
        section_names,
    )
}

fn read_certs_from_dir(dir: &Path, map: &mut BTreeMap<String, String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !matches!(ext, "crt" | "key" | "pem") {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if map.contains_key(fname) {
            continue;
        }
        if let Ok(meta) = entry.metadata()
            && meta.len() <= 65_536
            && let Ok(content) = std::fs::read_to_string(&path)
        {
            map.insert(fname.to_string(), content);
        }
    }
}

fn collect_certs(state: &AppState) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    read_certs_from_dir(&certs_dir(state), &mut map);
    let legacy = legacy_certs_dir(state);
    if legacy != certs_dir(state) {
        read_certs_from_dir(&legacy, &mut map);
    }
    map
}

pub(crate) fn restore_certs(state: &AppState, certs: &BTreeMap<String, String>) -> usize {
    if certs.is_empty() {
        return 0;
    }
    let dir = certs_dir(state);
    let _ = std::fs::create_dir_all(&dir);
    let mut written = 0usize;
    for (fname, content) in certs {
        let Some(safe_name) = sanitize_snapshot_filename(fname) else {
            continue;
        };
        if !safe_name.ends_with(".crt")
            && !safe_name.ends_with(".key")
            && !safe_name.ends_with(".pem")
        {
            continue;
        }
        let dest = dir.join(&safe_name);
        if crypto_gen::write_file_if_changed(&dest, content.as_bytes()).is_ok() {
            written += 1;
        }
    }
    written
}

fn filter_routes_only_sections(sections: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for (k, v) in sections {
        let stype = v
            .as_object()
            .and_then(|o| o.get(".type"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if matches!(
            stype,
            "section" | "outbound_source" | "outbound_group" | "balancer" | "condition" | "server"
        ) {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

fn filter_routes_only_store(store: &RouterStoreData) -> RouterStoreData {
    RouterStoreData {
        sections: store.sections.clone(),
        outbound_sources: store.outbound_sources.clone(),
        outbound_groups: store.outbound_groups.clone(),
        balancers: store.balancers.clone(),
        conditions: store.conditions.clone(),
        servers: store.servers.clone(),
        ..RouterStoreData::default()
    }
}

fn collect_active_components(state: &AppState, store: &RouterStoreData) -> Vec<SnapshotComponent> {
    let mut comps = vec![SnapshotComponent {
        id: "tachyon".to_string(),
        name: "Tachyon".to_string(),
        version: crate::store::TACHYON_VERSION.to_string(),
    }];

    let core_ver =
        std::fs::read_to_string(crate::store::runtime_state_dir().join("tachyon-core-version"))
            .ok()
            .or_else(|| std::fs::read_to_string("/etc/tachyon/tachyon-core-version").ok())
            .map(|s| s.trim().trim_start_matches(['v', 'V']).to_string())
            .filter(|s| !s.is_empty() && s != "unknown" && s != "not installed")
            .or_else(|| {
                state
                    .live
                    .try_read()
                    .ok()
                    .map(|l| {
                        l.core_version
                            .trim()
                            .trim_start_matches(['v', 'V'])
                            .to_string()
                    })
                    .filter(|s| !s.is_empty() && s != "unknown" && s != "not installed")
            })
            .unwrap_or_else(|| crate::store::TACHYON_VERSION.to_string());

    comps.push(SnapshotComponent {
        id: "tachyon-core".to_string(),
        name: "Tachyon Core".to_string(),
        version: core_ver,
    });

    let fptn_enabled = store
        .sections
        .iter()
        .any(|s| s.enabled && s.connection_type == "fptn")
        || store
            .outbound_sources
            .iter()
            .any(|s| s.enabled && s.source_type == "fptn");
    if fptn_enabled {
        let fptn_ver = std::fs::read_to_string("/etc/tachyon/fptn-version")
            .ok()
            .map(|s| s.trim().trim_start_matches(['v', 'V']).to_string())
            .filter(|s| !s.is_empty() && s != "unknown" && s != "not installed")
            .unwrap_or_else(|| "active".to_string());
        comps.push(SnapshotComponent {
            id: "fptn".to_string(),
            name: "FPTN".to_string(),
            version: fptn_ver,
        });
    }

    let ts_enabled = crate::net_stack::is_tailscale_enabled(store);
    if ts_enabled {
        let ts_ver = std::fs::read_to_string("/etc/tachyon/tailscale-version")
            .ok()
            .map(|s| s.trim().trim_start_matches(['v', 'V']).to_string())
            .filter(|s| !s.is_empty() && s != "unknown" && s != "not installed")
            .unwrap_or_else(|| "active".to_string());
        comps.push(SnapshotComponent {
            id: "tailscale".to_string(),
            name: "Tailscale".to_string(),
            version: ts_ver,
        });
    }

    comps
}

fn is_template_kept_source_type(source_type: &str) -> bool {
    matches!(
        source_type,
        "desync" | "zapret2" | "zapret" | "byedpi" | "interface"
    )
}

fn is_template_secret_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    matches!(
        k.as_str(),
        "sub_sources"
            | "subscription_urls"
            | "subscription_nodes"
            | "proxy_strings"
            | "proxy_string"
            | "selected_node"
            | "selected_node_tag"
            | "active_selected_tag"
            | "outbound_tag"
            | "wg_config"
            | "awg_config"
            | "masque_config"
            | "masque_configs"
            | "amnezia_configs"
            | "amnezia_conf_text"
            | "amnezia_premium_key"
            | "amnezia_premium_public_key"
            | "amnezia_wg_privkey"
            | "amnezia_xray_uuid"
            | "amnezia_device_uuid"
            | "proxy_links"
            | "outbound_jsons"
            | "custom_json"
            | "certs"
            | "bot_token"
            | "tg_bot_token"
            | "admin_ids"
            | "session_secret"
            | "clash_api_secret"
            | "agent_api_token"
            | "yacd_secret_key"
            | "github_token"
            | "server_subscription_token"
            | "ai_doctor_api_key"
            | "mixed_proxy_username"
            | "mixed_proxy_password"
            | "tailscale_auth_key"
            | "fptn_access_token"
            | "warp_access_token"
            | "warp_private_key"
            | "warp_peer_public_key"
            | "warp_device_id"
            | "wg_private_key"
            | "wg_peer_public_key"
            | "wg_preshared_key"
            | "awg_header_protection_key"
            | "masque_private_key"
            | "masque_public_key"
            | "masque_uri"
            | "reality_private_key"
            | "reality_public_key"
            | "reality_short_id"
            | "server_uuid"
            | "client_uuid"
            | "tewfai_uuid"
            | "tewfai_password"
            | "hysteria2_obfs_password"
            | "mtproto_secret"
            | "openconnect_cookie"
            | "openvpn_ca"
            | "openvpn_cert"
            | "openvpn_key"
            | "openvpn_tls_auth"
            | "openvpn_tls_crypt"
            | "openvpn_config"
            | "tls_certificate_path"
            | "tls_key_path"
            | "csqtt_password"
            | "csqtt_hashes"
            | "csqtt_turn_username"
            | "csqtt_turn_password"
            | "csqtt_vk_cookie"
            | "csqtt_device_id"
            | "csqtt_uri"
            | "csqtt_wg_private_key"
            | "csqtt_wg_peer_public_key"
            | "olcrtc_room_id"
            | "olcrtc_crypto_key"
            | "olcrtc_subscription_links"
            | "warp_flow_uri"
            | "warp_flow_subscription_links"
            | "warp_flow_device_id"
            | "password"
            | "server_password"
            | "private_key"
            | "preshared_key"
            | "psk"
            | "uuid"
            | "token"
            | "access_token"
            | "auth_key"
            | "api_key"
            | "api_token"
            | "secret"
    )
}

fn sanitize_json_secrets_in_place(val: &mut Value) {
    match val {
        Value::Object(map) => {
            let keys: Vec<String> = map.keys().cloned().collect();
            for k in keys {
                if is_template_secret_key(&k) {
                    map.remove(&k);
                } else if let Some(child) = map.get_mut(&k) {
                    sanitize_json_secrets_in_place(child);
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                sanitize_json_secrets_in_place(item);
            }
        }
        _ => {}
    }
}

fn sanitize_store_as_template(store: &mut RouterStoreData) {
    store
        .outbound_sources
        .retain(|s| is_template_kept_source_type(&s.source_type));
    for src in &mut store.outbound_sources {
        src.subscription_urls.clear();
        src.merged_subscription_ids.clear();
        src.proxy_links.clear();
        src.outbound_jsons.clear();
        src.custom_json.clear();
        src.password.clear();
        src.psk.clear();
        src.uuid.clear();
        src.username.clear();
        src.tailscale_auth_key.clear();
    }

    let kept_source_ids: std::collections::HashSet<String> = store
        .outbound_sources
        .iter()
        .map(|s| s.id.clone())
        .collect();

    for sec in &mut store.sections {
        sec.active_selected_tag.clear();
        if sec.connection_type == "proxy" || sec.connection_type.is_empty() {
            sec.outbound_source_refs.clear();
            sec.outbound_group_ref.clear();
            sec.outbound_group_refs.clear();
        } else {
            sec.outbound_source_refs
                .retain(|id| kept_source_ids.contains(id));
        }
        sec.mixed_proxy_username.clear();
        sec.mixed_proxy_password.clear();
        sec.tailscale_auth_key.clear();
        sec.warp_flow_uri.clear();
        sec.warp_flow_subscription_links.clear();
        sec.warp_flow_device_id.clear();
        sec.olcrtc_room_id.clear();
        sec.olcrtc_crypto_key.clear();
        sec.olcrtc_subscription_links.clear();
        sec.fptn_access_token.clear();
        sec.csqtt_password.clear();
        sec.csqtt_hashes.clear();
        sec.csqtt_turn_username.clear();
        sec.csqtt_turn_password.clear();
        sec.csqtt_vk_cookie.clear();
        sec.csqtt_device_id.clear();
        sec.csqtt_uri.clear();
        sec.csqtt_wg_private_key.clear();
        sec.csqtt_wg_peer_public_key.clear();
    }

    store.settings.session_secret.clear();
    store.settings.clash_api_secret.clear();
    store.settings.agent_api_token.clear();
    store.settings.yacd_secret_key.clear();
    store.settings.github_token.clear();
    store.settings.server_subscription_token.clear();
    store.settings.ai_doctor_api_key.clear();

    #[cfg(feature = "server-inbounds")]
    for srv in &mut store.servers {
        srv.server_uuid.clear();
        srv.server_username.clear();
        srv.password.clear();
        srv.tls_certificate_path.clear();
        srv.tls_key_path.clear();
        srv.reality_private_key.clear();
        srv.reality_public_key.clear();
        srv.reality_short_id.clear();
        srv.tewfai_uuid.clear();
        srv.tewfai_password.clear();
        srv.hysteria2_obfs_password.clear();
        srv.openconnect_cookie.clear();
        srv.mtproto_secret.clear();
        srv.mtproto_adtag.clear();
    }
    #[cfg(not(feature = "server-inbounds"))]
    for srv in &mut store.servers {
        sanitize_json_secrets_in_place(srv);
    }

    #[cfg(feature = "tg-bot")]
    {
        store.telegram.bot_token.clear();
        store.telegram.admin_ids.clear();
    }
    #[cfg(not(feature = "tg-bot"))]
    {
        sanitize_json_secrets_in_place(&mut store.telegram);
    }
}

fn sanitize_sections_as_template(
    sections: &mut Map<String, Value>,
    kept_source_ids: &std::collections::HashSet<String>,
) {
    let remove_keys: Vec<String> = sections
        .iter()
        .filter_map(|(k, v)| {
            let obj = v.as_object()?;
            let stype = obj.get(".type").and_then(Value::as_str).unwrap_or("");
            if matches!(stype, "sub_source" | "subscription") {
                return Some(k.clone());
            }
            if stype == "outbound_source" {
                let src_type = obj.get("source_type").and_then(Value::as_str).unwrap_or("");
                if !is_template_kept_source_type(src_type) {
                    return Some(k.clone());
                }
            }
            None
        })
        .collect();
    for k in remove_keys {
        sections.remove(&k);
    }
    for v in sections.values_mut() {
        if let Some(obj) = v.as_object_mut() {
            let stype = obj
                .get(".type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if stype == "section" {
                let ctype = obj
                    .get("connection_type")
                    .and_then(Value::as_str)
                    .unwrap_or("proxy");
                if ctype == "proxy" || ctype.is_empty() {
                    obj.remove("outbound_source_refs");
                    obj.remove("source_refs");
                    obj.remove("outbound_group_ref");
                    obj.remove("outbound_group_refs");
                } else {
                    for field in ["outbound_source_refs", "source_refs"] {
                        if let Some(Value::Array(arr)) = obj.get_mut(field) {
                            arr.retain(|item| {
                                item.as_str().is_some_and(|id| kept_source_ids.contains(id))
                            });
                        }
                    }
                }
            }
        }
        sanitize_json_secrets_in_place(v);
    }
}

pub fn sanitize_profile_as_template(prof: &mut TachyonProfileV1) {
    prof.template = true;
    prof.scope = "template".to_string();
    prof.certs.clear();
    sanitize_store_as_template(&mut prof.store_data);
    let kept_source_ids: std::collections::HashSet<String> = prof
        .store_data
        .outbound_sources
        .iter()
        .map(|s| s.id.clone())
        .collect();
    sanitize_sections_as_template(&mut prof.config_sections, &kept_source_ids);
    let (counts, section_names) =
        compute_counts(&prof.store_data, &prof.config_sections, prof.certs.len());
    prof.counts = counts;
    prof.section_names = section_names;
}

pub fn collect_sections_needing_proxy(
    store: &RouterStoreData,
    sections: &Map<String, Value>,
) -> Vec<String> {
    let valid_source_ids: std::collections::HashSet<&str> = store
        .outbound_sources
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    let mut needing = Vec::new();
    if !store.sections.is_empty() {
        for sec in &store.sections {
            if sec.connection_type != "proxy" {
                continue;
            }
            let has_selected = !sec.active_selected_tag.trim().is_empty();
            let has_source = sec
                .outbound_source_refs
                .iter()
                .any(|id| valid_source_ids.contains(id.as_str()));
            let has_group =
                !sec.outbound_group_ref.trim().is_empty() || !sec.outbound_group_refs.is_empty();
            let has_balancer = !sec.balancer_refs.is_empty();
            if !(has_selected || has_source || has_group || has_balancer) {
                let name = if !sec.label.trim().is_empty() {
                    sec.label.clone()
                } else {
                    sec.id.clone()
                };
                needing.push(name);
            }
        }
        return needing;
    }

    for (key, val) in sections {
        let Some(obj) = val.as_object() else {
            continue;
        };
        if obj.get(".type").and_then(Value::as_str) != Some("section") {
            continue;
        }
        if obj.get("connection_type").and_then(Value::as_str) != Some("proxy") {
            continue;
        }
        let has_selected = [
            "selected_node",
            "selected_node_tag",
            "active_selected_tag",
            "outbound_tag",
        ]
        .iter()
        .any(|k| {
            obj.get(*k)
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty())
        });
        let has_source = ["outbound_source_refs", "source_refs"].iter().any(|k| {
            obj.get(*k).and_then(Value::as_array).is_some_and(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .any(|id| valid_source_ids.contains(id))
            })
        });
        let has_group = obj
            .get("outbound_group_ref")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
            || obj
                .get("outbound_group_refs")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty());
        let has_balancer = obj
            .get("balancer_refs")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty());
        if !(has_selected || has_source || has_group || has_balancer) {
            let label = obj
                .get("label")
                .or_else(|| obj.get("name"))
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(key);
            needing.push(label.to_string());
        }
    }
    needing
}

pub async fn build_active_profile(
    state: &AppState,
    config_sections: &Map<String, Value>,
    name: &str,
    scope: &str,
) -> TachyonProfileV1 {
    let now = unix_now_secs();
    let stamp = unix_secs_to_stamp(now);
    let full_store = state.data.read().await.clone();
    let components = collect_active_components(state, &full_store);
    let is_template = scope == "template";
    let (store_data, sec_map, certs) = if scope == "routes" {
        (
            filter_routes_only_store(&full_store),
            filter_routes_only_sections(config_sections),
            BTreeMap::new(),
        )
    } else if is_template {
        (full_store, config_sections.clone(), BTreeMap::new())
    } else {
        (full_store, config_sections.clone(), collect_certs(state))
    };
    let (counts, section_names) = compute_counts(&store_data, &sec_map, certs.len());
    let mut prof = TachyonProfileV1 {
        format: PROFILE_FORMAT.to_string(),
        engine: PROFILE_ENGINE.to_string(),
        version: crate::store::TACHYON_VERSION.to_string(),
        scope: scope.to_string(),
        template: is_template,
        name: if name.trim().is_empty() {
            crypto_gen::generate_hex(4)
        } else {
            name.trim().to_string()
        },
        stamp,
        created_at: now,
        counts,
        section_names,
        components,
        store_data: Box::new(store_data),
        config_sections: sec_map,
        certs,
    };
    if is_template {
        sanitize_profile_as_template(&mut prof);
    }
    prof
}

fn resolve_snapshot_path(dir: &Path, file_arg: &str) -> Option<PathBuf> {
    let clean = sanitize_snapshot_filename(file_arg)?;
    let direct = dir.join(&clean);
    if direct.is_file() {
        return Some(direct);
    }
    let with_profile_ext = dir.join(format!("{clean}.tachyon-profile.json"));
    if with_profile_ext.is_file() {
        return Some(with_profile_ext);
    }
    let with_json_ext = dir.join(format!("{clean}.json"));
    if with_json_ext.is_file() {
        return Some(with_json_ext);
    }
    None
}

fn parse_profile_value(
    val: Value,
    fallback_name: &str,
    fallback_ts: i64,
) -> anyhow::Result<TachyonProfileV1> {
    let unwrapped = if let Some(inner) = val.get("profile").filter(|v| v.is_object()) {
        inner.clone()
    } else {
        val
    };

    let Some(obj) = unwrapped.as_object() else {
        anyhow::bail!("Snapshot payload must be a JSON object");
    };

    if obj.get("format").and_then(Value::as_str) == Some(PROFILE_FORMAT) {
        if obj.contains_key("store_data") || obj.contains_key("config_sections") {
            let mut prof: TachyonProfileV1 = serde_json::from_value(unwrapped)?;
            if prof.scope == "template" {
                prof.template = true;
            } else if prof.template {
                prof.scope = "template".to_string();
            }
            if prof.created_at <= 0 {
                prof.created_at = fallback_ts;
            }
            if prof.stamp.is_empty() {
                prof.stamp = unix_secs_to_stamp(prof.created_at);
            }
            if prof.name.trim().is_empty() {
                prof.name = fallback_name.to_string();
            }
            if prof.store_data.sections.is_empty() && !prof.config_sections.is_empty() {
                prof.store_data
                    .import_from_json_sections(&prof.config_sections);
            }
            let (counts, names) =
                compute_counts(&prof.store_data, &prof.config_sections, prof.certs.len());
            prof.counts = counts;
            if prof.section_names.is_empty() {
                prof.section_names = names;
            }
            return Ok(prof);
        }
        if let Some(cfg_text) = obj.get("config_text").and_then(Value::as_str) {
            let sections = crate::store::parse_uci_text_to_json_sections(cfg_text);
            let mut store_data = RouterStoreData::default();
            store_data.import_from_json_sections(&sections);
            let created_at = obj
                .get("created_at")
                .and_then(Value::as_i64)
                .unwrap_or(fallback_ts);
            let stamp = obj
                .get("stamp")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| unix_secs_to_stamp(created_at));
            let name = obj
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(fallback_name)
                .to_string();
            let (counts, section_names) = compute_counts(&store_data, &sections, 0);
            return Ok(TachyonProfileV1 {
                format: PROFILE_FORMAT.to_string(),
                engine: PROFILE_ENGINE.to_string(),
                version: crate::store::TACHYON_VERSION.to_string(),
                scope: "full".to_string(),
                template: false,
                name,
                stamp,
                created_at,
                counts,
                section_names,
                components: Vec::new(),
                store_data: Box::new(store_data),
                config_sections: sections,
                certs: BTreeMap::new(),
            });
        }
    }

    // Legacy raw `config_sections` map or `{"sections": {...}}` export
    let sections_map = obj
        .get("sections")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_else(|| obj.clone());
    let has_uci_entries = sections_map
        .values()
        .any(|v| v.as_object().and_then(|o| o.get(".type")).is_some());
    if has_uci_entries {
        let mut store_data = RouterStoreData::default();
        store_data.import_from_json_sections(&sections_map);
        let (counts, section_names) = compute_counts(&store_data, &sections_map, 0);
        return Ok(TachyonProfileV1 {
            format: PROFILE_FORMAT.to_string(),
            engine: PROFILE_ENGINE.to_string(),
            version: crate::store::TACHYON_VERSION.to_string(),
            scope: "full".to_string(),
            template: false,
            name: fallback_name.to_string(),
            stamp: unix_secs_to_stamp(fallback_ts),
            created_at: fallback_ts,
            counts,
            section_names,
            components: Vec::new(),
            store_data: Box::new(store_data),
            config_sections: sections_map,
            certs: BTreeMap::new(),
        });
    }

    // Raw `RouterStoreData` JSON
    if obj.contains_key("settings") && obj.contains_key("outbound_sources") {
        let store_data: RouterStoreData = serde_json::from_value(unwrapped)?;
        let (counts, section_names) = compute_counts(&store_data, &Map::new(), 0);
        return Ok(TachyonProfileV1 {
            format: PROFILE_FORMAT.to_string(),
            engine: PROFILE_ENGINE.to_string(),
            version: crate::store::TACHYON_VERSION.to_string(),
            scope: "full".to_string(),
            template: false,
            name: fallback_name.to_string(),
            stamp: unix_secs_to_stamp(fallback_ts),
            created_at: fallback_ts,
            counts,
            section_names,
            components: Vec::new(),
            store_data: Box::new(store_data),
            config_sections: Map::new(),
            certs: BTreeMap::new(),
        });
    }

    anyhow::bail!("Unrecognized snapshot profile format")
}

fn load_snapshot_profile_from_disk(path: &Path) -> anyhow::Result<TachyonProfileV1> {
    let raw = std::fs::read_to_string(path)?;
    let meta_ts = std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or_else(unix_now_secs);
    let stem = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("snapshot")
        .trim_end_matches(".tachyon-profile.json")
        .trim_end_matches(".json");
    let val: Value = serde_json::from_str(&raw)?;
    parse_profile_value(val, stem, meta_ts)
}

fn prune_excess_snapshots(dir: &Path, max_keep: usize) {
    let keep = max_keep.max(1);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut items: Vec<(i64, String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let Some(fname) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !fname.ends_with(".json") {
            continue;
        }
        let mtime = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let created = load_snapshot_profile_from_disk(&p)
            .map(|prof| prof.created_at)
            .unwrap_or(mtime);
        items.push((created, fname.to_string(), p));
    }
    items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    for (_, _, old_path) in items.into_iter().skip(keep) {
        let _ = std::fs::remove_file(old_path);
    }
}

pub async fn snapshot_save(
    state: &AppState,
    config_sections: &Map<String, Value>,
    raw_name: &str,
) -> Value {
    let dir = snapshots_dir(state);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return json!({
            "success": false,
            "message": format!("Не удалось создать каталог снапшотов: {e}")
        });
    }

    let max_keep = {
        let d = state.data.read().await;
        if d.settings.snapshot_max_count > 0 {
            d.settings.snapshot_max_count as usize
        } else {
            DEFAULT_MAX_SNAPSHOTS
        }
    };

    let display_name = if raw_name.trim().is_empty() {
        crypto_gen::generate_hex(4)
    } else {
        raw_name.trim().to_string()
    };
    let prof = build_active_profile(state, config_sections, &display_name, "full").await;
    let slug = sanitize_slug(&display_name);
    let mut filename = format!("{}_{}.tachyon-profile.json", prof.stamp, slug);
    if dir.join(&filename).exists() {
        filename = format!(
            "{}_{}_{}.tachyon-profile.json",
            prof.stamp,
            slug,
            unix_now_secs() % 1000
        );
    }
    let path = dir.join(&filename);
    let raw = match crate::store::to_json_string_pretty_via_compact(&prof) {
        Ok(s) => s,
        Err(e) => {
            return json!({
                "success": false,
                "message": format!("Ошибка сериализации снапшота: {e}")
            });
        }
    };
    if let Err(e) = crypto_gen::write_file_if_changed(&path, raw.as_bytes()) {
        return json!({
            "success": false,
            "message": format!("Ошибка записи снапшота: {e}")
        });
    }

    prune_excess_snapshots(&dir, max_keep);

    json!({
        "success": true,
        "file": filename,
        "id": filename,
        "name": prof.name,
        "stamp": prof.stamp,
        "size": raw.len(),
        "created_at": prof.created_at,
        "timestamp": prof.created_at,
        "counts": prof.counts,
        "components": prof.components
    })
}

pub fn snapshot_list(state: &AppState) -> Value {
    let dir = snapshots_dir(state);
    let mut rows: Vec<(i64, String, Value)> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !fname.ends_with(".json") {
                continue;
            }
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if let Ok(prof) = load_snapshot_profile_from_disk(&path) {
                let comps = if prof.components.is_empty() {
                    vec![SnapshotComponent {
                        id: "tachyon".to_string(),
                        name: "Tachyon".to_string(),
                        version: prof.version.clone(),
                    }]
                } else {
                    prof.components.clone()
                };
                rows.push((
                    prof.created_at,
                    fname.to_string(),
                    json!({
                        "file": fname,
                        "id": fname,
                        "name": prof.name,
                        "stamp": prof.stamp,
                        "size": size,
                        "created_at": prof.created_at,
                        "timestamp": prof.created_at,
                        "engine": prof.engine,
                        "version": prof.version,
                        "counts": prof.counts,
                        "components": comps
                    }),
                ));
            }
        }
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    let snapshots: Vec<Value> = rows.into_iter().map(|(_, _, v)| v).collect();
    json!({
        "success": true,
        "snapshots": snapshots
    })
}

pub fn snapshot_delete(state: &AppState, file_arg: &str) -> Value {
    let dir = snapshots_dir(state);
    let Some(path) = resolve_snapshot_path(&dir, file_arg) else {
        return json!({
            "success": false,
            "message": "Снапшот не найден"
        });
    };
    match std::fs::remove_file(&path) {
        Ok(()) => json!({
            "success": true,
            "file": file_arg
        }),
        Err(e) => json!({
            "success": false,
            "message": format!("Не удалось удалить снапшот: {e}")
        }),
    }
}

fn is_secret_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    matches!(
        k.as_str(),
        "password"
            | "admin_pass_hash"
            | "admin_pass_salt"
            | "ai_doctor_api_key"
            | "private_key"
            | "wg_private_key"
            | "preshared_key"
            | "wg_preshared_key"
            | "awg_preshared_key"
            | "awg_header_protection_key"
            | "header_protection_key"
            | "csqtt_vk_cookie"
            | "openconnect_cookie"
            | "mtproto_secret"
            | "reality_short_id"
            | "reality_private_key"
            | "bot_token"
            | "ai_api_key"
            | "clash_api_secret"
            | "agent_api_token"
            | "uuid"
            | "secret"
            | "auth_str"
            | "obfs_password"
            | "ssh_private_key"
            | "tailscale_auth_key"
    ) || k.ends_with("_secret")
        || k.ends_with("_token")
        || k.ends_with("_password")
        || k.ends_with("_private_key")
        || k.ends_with("_api_key")
        || k.ends_with("_preshared_key")
}

fn mask_secrets_value(val: &Value) -> Value {
    match val {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                if k == "certs" {
                    if let Some(cm) = v.as_object() {
                        let mut masked_certs = Map::new();
                        for ck in cm.keys() {
                            masked_certs.insert(ck.clone(), Value::String("***".to_string()));
                        }
                        out.insert(k.clone(), Value::Object(masked_certs));
                    }
                    continue;
                }
                if is_secret_key(k) {
                    if let Some(s) = v.as_str() {
                        if s.is_empty() {
                            out.insert(k.clone(), Value::String(String::new()));
                        } else {
                            out.insert(k.clone(), Value::String("***".to_string()));
                        }
                    } else {
                        out.insert(k.clone(), Value::String("***".to_string()));
                    }
                } else {
                    out.insert(k.clone(), mask_secrets_value(v));
                }
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(mask_secrets_value).collect()),
        other => other.clone(),
    }
}

fn build_line_diff(old_text: &str, new_text: &str) -> (usize, usize, String) {
    let old_lines: Vec<&str> = old_text.lines().collect();
    let new_lines: Vec<&str> = new_text.lines().collect();
    if old_lines == new_lines {
        return (0, 0, String::new());
    }

    // Bounded Myers/LCS window when <= 800 lines per side; linear fallback for huge configs.
    let n = old_lines.len();
    let m = new_lines.len();
    let mut ops: Vec<(char, &str)> = Vec::new();

    if n.saturating_mul(m) <= 640_000 {
        let stride = m + 1;
        let mut dp = vec![0u16; (n + 1) * stride];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                dp[i * stride + j] = if old_lines[i] == new_lines[j] {
                    dp[(i + 1) * stride + j + 1].saturating_add(1)
                } else {
                    dp[(i + 1) * stride + j].max(dp[i * stride + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0usize, 0usize);
        while i < n && j < m {
            if old_lines[i] == new_lines[j] {
                ops.push((' ', old_lines[i]));
                i += 1;
                j += 1;
            } else if dp[(i + 1) * stride + j] >= dp[i * stride + j + 1] {
                ops.push(('-', old_lines[i]));
                i += 1;
            } else {
                ops.push(('+', new_lines[j]));
                j += 1;
            }
        }
        while i < n {
            ops.push(('-', old_lines[i]));
            i += 1;
        }
        while j < m {
            ops.push(('+', new_lines[j]));
            j += 1;
        }
    } else {
        let max_len = n.max(m);
        for idx in 0..max_len {
            match (old_lines.get(idx), new_lines.get(idx)) {
                (Some(a), Some(b)) if a == b => ops.push((' ', a)),
                (Some(a), Some(b)) => {
                    ops.push(('-', a));
                    ops.push(('+', b));
                }
                (Some(a), None) => ops.push(('-', a)),
                (None, Some(b)) => ops.push(('+', b)),
                (None, None) => {}
            }
        }
    }

    let mut added = 0usize;
    let mut removed = 0usize;
    let changed_idx: Vec<bool> = ops
        .iter()
        .map(|(tag, _)| {
            if *tag == '+' {
                added += 1;
                true
            } else if *tag == '-' {
                removed += 1;
                true
            } else {
                false
            }
        })
        .collect();

    let mut out = String::from("--- snapshot\n+++ active\n");
    let context = 2usize;
    let mut last_printed: Option<usize> = None;
    for (idx, (tag, line)) in ops.iter().enumerate() {
        let near_change = (idx.saturating_sub(context)..=(idx + context).min(ops.len() - 1))
            .any(|k| changed_idx[k]);
        if !near_change {
            continue;
        }
        if let Some(prev) = last_printed
            && idx > prev + 1
        {
            out.push_str("@@ ... @@\n");
        }
        out.push(*tag);
        out.push(' ');
        out.push_str(line);
        out.push('\n');
        last_printed = Some(idx);
        if out.len() > 64_000 {
            out.push_str("... (diff truncated)\n");
            break;
        }
    }
    (added, removed, out)
}

pub async fn snapshot_diff(
    state: &AppState,
    current_sections: &Map<String, Value>,
    file_arg: &str,
) -> Value {
    let dir = snapshots_dir(state);
    let Some(path) = resolve_snapshot_path(&dir, file_arg) else {
        return json!({
            "success": false,
            "message": "Снапшот не найден"
        });
    };
    let snap_prof = match load_snapshot_profile_from_disk(&path) {
        Ok(p) => p,
        Err(e) => {
            return json!({
                "success": false,
                "message": format!("Не удалось прочитать снапшот: {e}")
            });
        }
    };
    let active_prof = build_active_profile(state, current_sections, "active", "full").await;

    let snap_cmp = mask_secrets_value(&json!({
        "store_data": crate::store::to_json_value_via_compact(&*snap_prof.store_data).unwrap_or(Value::Null),
        "config_sections": snap_prof.config_sections,
    }));
    let active_cmp = mask_secrets_value(&json!({
        "store_data": crate::store::to_json_value_via_compact(&*active_prof.store_data).unwrap_or(Value::Null),
        "config_sections": active_prof.config_sections,
    }));

    let snap_str = serde_json::to_string_pretty(&snap_cmp).unwrap_or_default();
    let active_str = serde_json::to_string_pretty(&active_cmp).unwrap_or_default();
    let (added_count, removed_count, diff) = build_line_diff(&snap_str, &active_str);
    let has_changes = added_count > 0 || removed_count > 0;

    json!({
        "success": true,
        "file": file_arg,
        "name": snap_prof.name,
        "has_changes": has_changes,
        "added_count": added_count,
        "removed_count": removed_count,
        "diff": diff
    })
}

pub async fn snapshot_restore(
    state: &std::sync::Arc<AppState>,
    file_arg: &str,
) -> anyhow::Result<(TachyonProfileV1, Map<String, Value>)> {
    let dir = snapshots_dir(state);
    let path = resolve_snapshot_path(&dir, file_arg)
        .ok_or_else(|| anyhow::anyhow!("Снапшот '{file_arg}' не найден"))?;
    let mut prof = load_snapshot_profile_from_disk(&path)?;
    if prof.store_data.sections.is_empty() && !prof.config_sections.is_empty() {
        prof.store_data
            .import_from_json_sections(&prof.config_sections);
    }
    let preserve_subs = prof.template || prof.scope == "template";
    let (next_store, next_sections) = if preserve_subs {
        let current_store = state.data.read().await.clone();
        let (store, secs, _) = apply_profile_to_state_data_with_options(
            &current_store,
            &Map::new(),
            &prof,
            "replace",
            true,
        );
        (store, secs)
    } else {
        ((*prof.store_data).clone(), prof.config_sections.clone())
    };
    if !prof.certs.is_empty() {
        restore_certs(state, &prof.certs);
    }
    transaction::commit_transaction_with_source(state, next_store, "snapshot").await?;
    let committed = state.data.read().await.clone();
    let existing_val = Value::Object(next_sections.clone());
    let sections = match crate::store::sync_store_to_json_sections(&committed, Some(&existing_val))
    {
        Value::Object(map) => map,
        _ => next_sections,
    };
    Ok((prof, sections))
}

/// Escape non-ASCII chars as `\uXXXX` so UTF-8 byte offsets and JS UTF-16 `.length` match 1:1
/// during `read-chunk:<offset>:<step>` streaming in `settings.ts`.
fn to_ascii_safe_json(val: &Value) -> String {
    let raw = serde_json::to_string_pretty(val).unwrap_or_else(|_| "{}".to_string());
    if raw.is_ascii() {
        return raw;
    }
    let mut out = String::with_capacity(raw.len() + 64);
    for ch in raw.chars() {
        if ch.is_ascii() {
            out.push(ch);
        } else {
            let mut utf16 = [0u16; 2];
            for unit in ch.encode_utf16(&mut utf16) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

fn cache_export_json(ascii_json: &str) {
    if cfg!(target_os = "linux") {
        let ui_dir = crate::store::runtime_state_dir().join("ui-state");
        let _ = std::fs::create_dir_all(&ui_dir);
        let _ = crypto_gen::write_file_if_changed(
            ui_dir.join("snapshot-export.yaml"),
            ascii_json.as_bytes(),
        );
        let _ = crypto_gen::write_file_if_changed(
            Path::new("/tmp/tachyon-snapshot-export.yaml"),
            ascii_json.as_bytes(),
        );
        let _ = crypto_gen::write_file_if_changed(
            ui_dir.join("snapshot-export.json"),
            ascii_json.as_bytes(),
        );
        let _ = crypto_gen::write_file_if_changed(
            Path::new("/tmp/tachyon-snapshot-export.json"),
            ascii_json.as_bytes(),
        );
    } else if let Ok(mut guard) = export_buffer().lock() {
        guard.clear();
        guard.shrink_to(0);
        *guard = ascii_json.to_string();
        guard.shrink_to_fit();
    }
}

pub fn encode_transfer_code(prof: &TachyonProfileV1) -> anyhow::Result<String> {
    let scope = if prof.template || prof.scope == "template" {
        "template"
    } else if prof.scope == "full" {
        "full"
    } else {
        "routes"
    };
    let compact_bytes = serde_json::to_vec(prof)?;
    let mut hasher = Sha256::new();
    hasher.update(&compact_bytes);
    let full_hex = crypto_gen::bytes_to_hex(&hasher.finalize());
    let short_hash = &full_hex[..8];
    let encoded = B64_URL.encode(&compact_bytes);
    Ok(format!("tachyon://rs2/{scope}/{short_hash}/{encoded}"))
}

pub fn decode_transfer_payload(raw_input: &str) -> anyhow::Result<TachyonProfileV1> {
    let mut text = raw_input.trim().to_string();
    if !text.starts_with("tachyon://")
        && let Some(val) = crate::yaml_codec::parse_json_or_yaml(&text)
        && val.is_object()
    {
        if let Some(code_str) = val
            .get("code")
            .or_else(|| val.get("transfer_code"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            text = code_str.trim().to_string();
        } else {
            return parse_profile_value(val, "transfer", unix_now_secs());
        }
    }

    if let Some(rest) = text.strip_prefix("tachyon://rs2/") {
        let mut parts = rest.splitn(3, '/');
        let scope = parts
            .next()
            .filter(|s| *s == "routes" || *s == "full" || *s == "template")
            .ok_or_else(|| anyhow::anyhow!("Некорректный тип кода переноса"))?;
        let expected_hash = parts
            .next()
            .filter(|h| h.len() == 8)
            .ok_or_else(|| anyhow::anyhow!("Отсутствует контрольная сумма кода"))?;
        let b64_payload = parts
            .next()
            .filter(|b| !b.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Пустое тело кода переноса"))?;
        let bytes = B64_URL
            .decode(b64_payload.trim())
            .or_else(|_| B64_STD.decode(b64_payload.trim()))
            .map_err(|_| anyhow::anyhow!("Повреждённые данные Base64 в коде переноса"))?;
        if bytes.len() > MAX_IMPORT_BYTES {
            anyhow::bail!("Превышен допустимый размер кода переноса (4 МБ)");
        }
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        let actual_hex = crypto_gen::bytes_to_hex(&hasher.finalize());
        if !actual_hex[..8].eq_ignore_ascii_case(expected_hash) {
            anyhow::bail!("Контрольная сумма SHA-256 кода переноса не совпадает");
        }
        let val: Value = serde_json::from_slice(&bytes)?;
        let mut prof = parse_profile_value(val, "transfer", unix_now_secs())?;
        prof.scope = scope.to_string();
        if scope == "template" {
            prof.template = true;
        }
        return Ok(prof);
    }

    if let Some(rest) = text.strip_prefix("tachyon://cfg1/") {
        let payload_part = rest.rsplit('/').next().unwrap_or(rest).trim();
        if let Ok(bytes) = B64_URL
            .decode(payload_part)
            .or_else(|_| B64_STD.decode(payload_part))
        {
            if let Ok(val) = serde_json::from_slice::<Value>(&bytes) {
                return parse_profile_value(val, "transfer-cfg1", unix_now_secs());
            }
            // Also support gzip-compressed payload in legacy `tachyon://cfg1/` links via `gzip -dc`
            if let Ok(mut child) = std::process::Command::new("gzip")
                .arg("-dc")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                if let Some(mut sin) = child.stdin.take() {
                    use std::io::Write;
                    let _ = sin.write_all(&bytes);
                }
                if let Ok(out) = child.wait_with_output()
                    && out.status.success()
                    && out.stdout.len() <= MAX_IMPORT_BYTES
                    && let Ok(val) = serde_json::from_slice::<Value>(&out.stdout)
                {
                    return parse_profile_value(val, "transfer-cfg1", unix_now_secs());
                }
            }
        }
        anyhow::bail!(
            "Устаревший формат кода tachyon://cfg1; сгенерируйте новый код tachyon://rs2"
        );
    }

    anyhow::bail!("Неверный формат кода переноса (ожидается tachyon://rs2/...)")
}

#[inline(never)]
fn snapshot_export_boxed_inner<'a>(
    state: &'a AppState,
    current_sections: &'a Map<String, Value>,
    arg: Option<&'a str>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + 'a>> {
    Box::pin(snapshot_export_inner(state, current_sections, arg))
}

pub async fn snapshot_export(
    state: &AppState,
    current_sections: &Map<String, Value>,
    arg: Option<&str>,
) -> Value {
    snapshot_export_boxed_inner(state, current_sections, arg).await
}

async fn snapshot_export_inner(
    state: &AppState,
    current_sections: &Map<String, Value>,
    arg: Option<&str>,
) -> Value {
    let raw_arg = arg.unwrap_or("").trim();

    if let Some(rest) = raw_arg.strip_prefix("read-chunk:") {
        let mut parts = rest.split(':');
        let offset = parts
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        let step = parts
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(32_768)
            .clamp(512, 65_536);

        if let Ok(mut guard) = export_buffer().lock()
            && !guard.is_empty()
        {
            if offset >= guard.len() {
                guard.clear();
                guard.shrink_to(0);
                return json!({
                    "success": true,
                    "chunk": "",
                    "eof": true
                });
            }
            let mut end = (offset + step).min(guard.len());
            while end < guard.len() && !guard.is_char_boundary(end) {
                end += 1;
            }
            let piece = guard[offset..end].to_string();
            let eof = end >= guard.len();
            if eof {
                guard.clear();
                guard.shrink_to(0);
            }
            return json!({
                "success": true,
                "chunk": piece,
                "eof": eof
            });
        }

        let buf = std::fs::read_to_string("/tmp/tachyon-snapshot-export.json").unwrap_or_default();
        if offset >= buf.len() {
            return json!({
                "success": true,
                "chunk": "",
                "eof": true
            });
        }
        let mut end = (offset + step).min(buf.len());
        while end < buf.len() && !buf.is_char_boundary(end) {
            end += 1;
        }
        let piece = &buf[offset..end];
        let eof = end >= buf.len();
        return json!({
            "success": true,
            "chunk": piece,
            "eof": eof
        });
    }

    let effective_arg = if raw_arg.starts_with('{') {
        if let Ok(v) = serde_json::from_str::<Value>(raw_arg) {
            let is_tmpl = v.get("template").and_then(Value::as_bool).unwrap_or(false)
                || v.get("scope").and_then(Value::as_str) == Some("template");
            if let Some(t) = v
                .get("target")
                .or_else(|| v.get("mode"))
                .or_else(|| v.get("file"))
                .and_then(Value::as_str)
            {
                if is_tmpl && t == "code" {
                    "code:template".to_string()
                } else if is_tmpl && !t.starts_with("code:") && t != "template" {
                    format!("template:{t}")
                } else {
                    t.to_string()
                }
            } else if is_tmpl {
                "template".to_string()
            } else {
                String::new()
            }
        } else {
            raw_arg.to_string()
        }
    } else {
        raw_arg.to_string()
    };
    let raw_arg = effective_arg.trim();

    if let Some(scope) = raw_arg.strip_prefix("code:") {
        let clean_scope = match scope.trim() {
            "full" => "full",
            "template" => "template",
            _ => "routes",
        };
        let prof = build_active_profile(state, current_sections, "transfer", clean_scope).await;
        match encode_transfer_code(&prof) {
            Ok(code) => {
                let fallback_doc = json!({
                    "format": PROFILE_FORMAT,
                    "scope": clean_scope,
                    "template": prof.template,
                    "code": code,
                    "transfer_code": code,
                    "counts": prof.counts,
                    "section_names": prof.section_names,
                });
                cache_export_json(&to_ascii_safe_json(&fallback_doc));
                if code.len() > 48_000 {
                    return json!({
                        "success": true,
                        "chunked_export": true,
                        "scope": clean_scope,
                        "template": prof.template,
                        "counts": prof.counts,
                        "section_names": prof.section_names
                    });
                }
                return json!({
                    "success": true,
                    "scope": clean_scope,
                    "template": prof.template,
                    "code": code,
                    "counts": prof.counts,
                    "section_names": prof.section_names
                });
            }
            Err(e) => {
                return json!({
                    "success": false,
                    "message": format!("Не удалось сформировать код переноса: {e}")
                });
            }
        }
    }

    let prof =
        if raw_arg == "template" || raw_arg == "scope:template" || raw_arg == "current:template" {
            build_active_profile(state, current_sections, "template", "template").await
        } else if let Some(file_target) = raw_arg.strip_prefix("template:") {
            if file_target.trim().is_empty() || file_target.trim() == "current" {
                build_active_profile(state, current_sections, "template", "template").await
            } else {
                let dir = snapshots_dir(state);
                match resolve_snapshot_path(&dir, file_target.trim())
                    .ok_or_else(|| anyhow::anyhow!("Снапшот не найден"))
                    .and_then(|p| load_snapshot_profile_from_disk(&p))
                {
                    Ok(mut p) => {
                        sanitize_profile_as_template(&mut p);
                        p
                    }
                    Err(e) => {
                        return json!({
                            "success": false,
                            "message": format!("{e}")
                        });
                    }
                }
            }
        } else if raw_arg.is_empty() || raw_arg == "current" {
            build_active_profile(state, current_sections, "export", "full").await
        } else {
            let dir = snapshots_dir(state);
            match resolve_snapshot_path(&dir, raw_arg)
                .ok_or_else(|| anyhow::anyhow!("Снапшот не найден"))
                .and_then(|p| load_snapshot_profile_from_disk(&p))
            {
                Ok(p) => p,
                Err(e) => {
                    return json!({
                        "success": false,
                        "message": format!("{e}")
                    });
                }
            }
        };

    let prof_val = crate::store::to_json_value_via_compact(&prof).unwrap_or_else(|_| json!({}));
    let ascii_json = to_ascii_safe_json(&prof_val);
    cache_export_json(&ascii_json);

    if ascii_json.len() > 48_000 {
        json!({
            "success": true,
            "chunked_export": true,
            "path": "/tmp/tachyon-snapshot-export.json"
        })
    } else {
        json!({
            "success": true,
            "profile": prof_val,
            "path": "/tmp/tachyon-snapshot-export.json"
        })
    }
}

fn is_allowed_snapshot_import_path(path: &Path) -> bool {
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return false;
    }
    let rt_dir = crate::store::runtime_state_dir();
    let allowed = path == Path::new("/tmp/tachyon-snapshot-import.yaml")
        || path == Path::new("/tmp/tachyon-snapshot-import.json")
        || path.starts_with("/tmp/tachyon-snapshots")
        || path.starts_with("/var/run/tachyon")
        || path.starts_with(&rt_dir)
        || path.starts_with("/etc/tachyon/snapshots");
    #[cfg(test)]
    {
        if allowed {
            return true;
        }
        let tmp_dir = std::env::temp_dir();
        path.starts_with(&tmp_dir)
            && path
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.starts_with("tachyon"))
    }
    #[cfg(not(test))]
    {
        allowed
    }
}

fn looks_like_import_file_path(trimmed: &str) -> bool {
    if trimmed.is_empty()
        || trimmed.len() > 512
        || trimmed.starts_with('{')
        || trimmed.starts_with('[')
        || trimmed.contains('\n')
        || trimmed.contains('\r')
    {
        return false;
    }
    trimmed.starts_with('/')
        || trimmed.starts_with("./")
        || trimmed.starts_with("../")
        || trimmed.contains('\\')
        || (!trimmed.contains("://")
            && (trimmed.ends_with(".json")
                || trimmed.ends_with(".yaml")
                || trimmed.ends_with(".yml")
                || trimmed.ends_with(".tar.gz")
                || trimmed.ends_with(".tgz")))
}

fn read_import_tar_gz_json(path: &Path) -> anyhow::Result<String> {
    let list_out = std::process::Command::new("tar")
        .arg("-tzf")
        .arg(path)
        .output()
        .map_err(|e| anyhow::anyhow!("Не удалось запустить tar для чтения архива: {e}"))?;
    anyhow::ensure!(
        list_out.status.success(),
        "Повреждённый .tar.gz архив снапшота"
    );
    let listing = String::from_utf8_lossy(&list_out.stdout);
    let target_entry = listing
        .lines()
        .map(str::trim)
        .find(|entry| {
            !entry.is_empty()
                && !entry.contains("..")
                && !entry.starts_with('/')
                && entry.ends_with(".json")
        })
        .ok_or_else(|| anyhow::anyhow!("В архиве .tar.gz не найден JSON-файл снапшота"))?;

    let extract_out = std::process::Command::new("tar")
        .arg("-xzOf")
        .arg(path)
        .arg(target_entry)
        .output()
        .map_err(|e| anyhow::anyhow!("Не удалось извлечь JSON из архива: {e}"))?;
    anyhow::ensure!(
        extract_out.status.success(),
        "Ошибка извлечения JSON из архива .tar.gz"
    );
    if extract_out.stdout.len() > MAX_IMPORT_BYTES {
        anyhow::bail!("Распакованный снапшот превышает максимальный размер 4 МБ");
    }
    Ok(String::from_utf8(extract_out.stdout)?)
}

fn read_import_target_text(target: &str) -> anyhow::Result<String> {
    let trimmed = target.trim();
    if trimmed.is_empty()
        || trimmed == "/tmp/tachyon-snapshot-import.yaml"
        || trimmed == "/tmp/tachyon-snapshot-import.json"
    {
        let primary = if trimmed == "/tmp/tachyon-snapshot-import.json" {
            "/tmp/tachyon-snapshot-import.json"
        } else {
            "/tmp/tachyon-snapshot-import.yaml"
        };
        let fallback = if primary == "/tmp/tachyon-snapshot-import.yaml" {
            "/tmp/tachyon-snapshot-import.json"
        } else {
            "/tmp/tachyon-snapshot-import.yaml"
        };
        if cfg!(target_os = "linux") {
            for cand in [primary, fallback] {
                if let Ok(meta) = std::fs::metadata(cand)
                    && meta.len() > 0
                {
                    if meta.len() as usize > MAX_IMPORT_BYTES {
                        anyhow::bail!("Превышен лимит импорта (4 МБ)");
                    }
                    return Ok(std::fs::read_to_string(cand)?);
                }
            }
        }
        if let Ok(mut guard) = import_buffer().lock()
            && !guard.is_empty()
        {
            let bytes = std::mem::take(&mut *guard);
            guard.shrink_to(0);
            return Ok(String::from_utf8(bytes)?);
        }
        let content =
            std::fs::read_to_string(primary).or_else(|_| std::fs::read_to_string(fallback))?;
        if content.len() > MAX_IMPORT_BYTES {
            anyhow::bail!("Превышен лимит импорта (4 МБ)");
        }
        return Ok(content);
    }
    if looks_like_import_file_path(trimmed) {
        let p = Path::new(trimmed);
        if !is_allowed_snapshot_import_path(p) {
            anyhow::bail!("Недопустимый путь для импорта снапшота");
        }
        if !p.is_file() {
            anyhow::bail!("Файл снапшота не найден");
        }
        let meta = std::fs::metadata(p)?;
        if meta.len() as usize > MAX_IMPORT_BYTES {
            anyhow::bail!("Файл превышает максимальный размер 4 МБ");
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
            return read_import_tar_gz_json(p);
        }
        return Ok(std::fs::read_to_string(p)?);
    }
    Ok(trimmed.to_string())
}

fn merge_vec_by_id<T, F>(dest: &mut Vec<T>, incoming: Vec<T>, id_fn: F)
where
    F: Fn(&T) -> &str,
{
    for item in incoming {
        let id = id_fn(&item);
        if let Some(existing) = dest.iter_mut().find(|x| id_fn(x) == id) {
            *existing = item;
        } else {
            dest.push(item);
        }
    }
}

fn preserve_store_user_state(
    next_store: &mut RouterStoreData,
    current_store: &RouterStoreData,
    is_template: bool,
) {
    let mut merged_sources = current_store.outbound_sources.clone();
    for inc in &next_store.outbound_sources {
        if !merged_sources.iter().any(|s| s.id == inc.id) {
            merged_sources.push(inc.clone());
        }
    }
    next_store.outbound_sources = merged_sources;

    let valid_source_ids: std::collections::HashSet<&str> = next_store
        .outbound_sources
        .iter()
        .map(|s| s.id.as_str())
        .collect();

    if is_template || next_store.servers.is_empty() {
        next_store.servers = current_store.servers.clone();
    }

    #[cfg(feature = "tg-bot")]
    if next_store.telegram.bot_token.trim().is_empty()
        && !current_store.telegram.bot_token.trim().is_empty()
    {
        next_store.telegram = current_store.telegram.clone();
    }
    #[cfg(not(feature = "tg-bot"))]
    if next_store
        .telegram
        .get("bot_token")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .is_empty()
        && !current_store
            .telegram
            .get("bot_token")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .is_empty()
    {
        next_store.telegram = current_store.telegram.clone();
    }

    for (dst, src) in [
        (
            &mut next_store.settings.session_secret,
            &current_store.settings.session_secret,
        ),
        (
            &mut next_store.settings.clash_api_secret,
            &current_store.settings.clash_api_secret,
        ),
        (
            &mut next_store.settings.agent_api_token,
            &current_store.settings.agent_api_token,
        ),
        (
            &mut next_store.settings.yacd_secret_key,
            &current_store.settings.yacd_secret_key,
        ),
        (
            &mut next_store.settings.github_token,
            &current_store.settings.github_token,
        ),
        (
            &mut next_store.settings.server_subscription_token,
            &current_store.settings.server_subscription_token,
        ),
        (
            &mut next_store.settings.ai_doctor_api_key,
            &current_store.settings.ai_doctor_api_key,
        ),
    ] {
        if dst.trim().is_empty() && !src.trim().is_empty() {
            *dst = src.clone();
        }
    }

    for sec in &mut next_store.sections {
        if let Some(existing) = current_store.sections.iter().find(|s| s.id == sec.id) {
            if sec.active_selected_tag.trim().is_empty()
                && !existing.active_selected_tag.trim().is_empty()
            {
                sec.active_selected_tag = existing.active_selected_tag.clone();
            }
            if sec.outbound_source_refs.is_empty() {
                sec.outbound_source_refs = existing
                    .outbound_source_refs
                    .iter()
                    .filter(|id| valid_source_ids.contains(id.as_str()))
                    .cloned()
                    .collect();
            }
            if sec.outbound_group_ref.trim().is_empty()
                && !existing.outbound_group_ref.trim().is_empty()
            {
                sec.outbound_group_ref = existing.outbound_group_ref.clone();
            }
            if sec.outbound_group_refs.is_empty() && !existing.outbound_group_refs.is_empty() {
                sec.outbound_group_refs = existing.outbound_group_refs.clone();
            }
            if sec.balancer_refs.is_empty() && !existing.balancer_refs.is_empty() {
                sec.balancer_refs = existing.balancer_refs.clone();
            }
            if sec.mixed_proxy_username.trim().is_empty() {
                sec.mixed_proxy_username = existing.mixed_proxy_username.clone();
            }
            if sec.mixed_proxy_password.trim().is_empty() {
                sec.mixed_proxy_password = existing.mixed_proxy_password.clone();
            }
            if sec.tailscale_auth_key.trim().is_empty() {
                sec.tailscale_auth_key = existing.tailscale_auth_key.clone();
            }
        }
    }
}

fn preserve_sections_user_state(
    next_sections: &mut Map<String, Value>,
    current_sections: &Map<String, Value>,
) {
    for (k, v) in current_sections {
        let stype = v
            .as_object()
            .and_then(|o| o.get(".type"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if matches!(
            stype,
            "sub_source" | "subscription" | "outbound_source" | "server" | "telegram"
        ) && !next_sections.contains_key(k)
        {
            next_sections.insert(k.clone(), v.clone());
        }
    }

    for (k, v) in next_sections.iter_mut() {
        let Some(cur_obj) = current_sections.get(k).and_then(Value::as_object) else {
            continue;
        };
        let Some(next_obj) = v.as_object_mut() else {
            continue;
        };
        let stype = next_obj.get(".type").and_then(Value::as_str).unwrap_or("");
        if stype == "section" {
            for key in [
                "selected_node",
                "selected_node_tag",
                "active_selected_tag",
                "outbound_tag",
                "outbound_group_ref",
            ] {
                let missing = next_obj
                    .get(key)
                    .and_then(Value::as_str)
                    .is_none_or(|s| s.trim().is_empty());
                if missing
                    && let Some(cur_val) = cur_obj
                        .get(key)
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                {
                    next_obj.insert(key.to_string(), Value::String(cur_val.to_string()));
                }
            }
            for key in [
                "outbound_source_refs",
                "source_refs",
                "outbound_group_refs",
                "balancer_refs",
            ] {
                let missing = next_obj
                    .get(key)
                    .and_then(Value::as_array)
                    .is_none_or(Vec::is_empty);
                if missing
                    && let Some(cur_arr) = cur_obj
                        .get(key)
                        .and_then(Value::as_array)
                        .filter(|a| !a.is_empty())
                {
                    next_obj.insert(key.to_string(), Value::Array(cur_arr.clone()));
                }
            }
        } else if k == "settings" || stype == "settings" {
            for (ck, cv) in cur_obj {
                if is_template_secret_key(ck) && !next_obj.contains_key(ck) {
                    next_obj.insert(ck.clone(), cv.clone());
                }
            }
        }
    }
}

fn apply_profile_to_state_data_with_options(
    current_store: &RouterStoreData,
    current_sections: &Map<String, Value>,
    incoming: &TachyonProfileV1,
    mode: &str,
    preserve_subscriptions: bool,
) -> (RouterStoreData, Map<String, Value>, Vec<String>) {
    let is_merge = mode == "merge";
    let is_template = incoming.template || incoming.scope == "template";
    let is_full = incoming.scope == "full" || is_template;

    let (mut next_store, mut next_sections) = if !is_merge && is_full {
        let mut next_store = (*incoming.store_data).clone();
        if next_store.sections.is_empty() && !incoming.config_sections.is_empty() {
            next_store.import_from_json_sections(&incoming.config_sections);
        }
        let existing_opt = if incoming.config_sections.is_empty() {
            None
        } else {
            Some(Value::Object(incoming.config_sections.clone()))
        };
        let next_sections =
            match crate::store::sync_store_to_json_sections(&next_store, existing_opt.as_ref()) {
                Value::Object(map) => map,
                _ => incoming.config_sections.clone(),
            };
        (next_store, next_sections)
    } else if !is_merge {
        // Replace routes only, keep global settings / parental / telegram
        let mut next_store = current_store.clone();
        next_store.sections = incoming.store_data.sections.clone();
        next_store.outbound_sources = incoming.store_data.outbound_sources.clone();
        next_store.outbound_groups = incoming.store_data.outbound_groups.clone();
        next_store.balancers = incoming.store_data.balancers.clone();
        next_store.conditions = incoming.store_data.conditions.clone();
        next_store.servers = incoming.store_data.servers.clone();

        let mut next_sections = Map::new();
        for (k, v) in current_sections {
            let stype = v
                .as_object()
                .and_then(|o| o.get(".type"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if !matches!(
                stype,
                "section"
                    | "outbound_source"
                    | "outbound_group"
                    | "balancer"
                    | "condition"
                    | "server"
            ) {
                next_sections.insert(k.clone(), v.clone());
            }
        }
        for (k, v) in &incoming.config_sections {
            next_sections.insert(k.clone(), v.clone());
        }
        (next_store, next_sections)
    } else {
        // Merge mode
        let mut next_store = if is_full {
            let mut base = (*incoming.store_data).clone();
            base.sections = current_store.sections.clone();
            base.outbound_sources = current_store.outbound_sources.clone();
            base.outbound_groups = current_store.outbound_groups.clone();
            base.balancers = current_store.balancers.clone();
            base.conditions = current_store.conditions.clone();
            base.servers = current_store.servers.clone();
            base
        } else {
            current_store.clone()
        };

        merge_vec_by_id(
            &mut next_store.sections,
            incoming.store_data.sections.clone(),
            |s| &s.id,
        );
        merge_vec_by_id(
            &mut next_store.outbound_sources,
            incoming.store_data.outbound_sources.clone(),
            |s| &s.id,
        );
        merge_vec_by_id(
            &mut next_store.outbound_groups,
            incoming.store_data.outbound_groups.clone(),
            |g| &g.id,
        );
        merge_vec_by_id(
            &mut next_store.balancers,
            incoming.store_data.balancers.clone(),
            |b| &b.id,
        );
        merge_vec_by_id(
            &mut next_store.conditions,
            incoming.store_data.conditions.clone(),
            |c| &c.id,
        );
        #[cfg(feature = "server-inbounds")]
        merge_vec_by_id(
            &mut next_store.servers,
            incoming.store_data.servers.clone(),
            |s| &s.id,
        );
        #[cfg(not(feature = "server-inbounds"))]
        merge_vec_by_id(
            &mut next_store.servers,
            incoming.store_data.servers.clone(),
            |s| s.get("id").and_then(Value::as_str).unwrap_or(""),
        );

        let mut next_sections = current_sections.clone();
        for (k, v) in &incoming.config_sections {
            if !is_full && k == "settings" {
                continue;
            }
            next_sections.insert(k.clone(), v.clone());
        }
        (next_store, next_sections)
    };

    if preserve_subscriptions {
        preserve_store_user_state(&mut next_store, current_store, is_template);
        preserve_sections_user_state(&mut next_sections, current_sections);
    }

    let sections_needing_proxy = collect_sections_needing_proxy(&next_store, &next_sections);
    (next_store, next_sections, sections_needing_proxy)
}

pub enum ImportOutcome {
    ResponseOnly(Value),
    AppliedState { response: Value },
}

async fn offload_import_blocking<T, F>(f: F) -> anyhow::Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> anyhow::Result<T> + Send + 'static,
{
    match tokio::time::timeout(
        std::time::Duration::from_secs(15),
        tokio::task::spawn_blocking(f),
    )
    .await
    {
        Ok(Ok(res)) => res,
        Ok(Err(join_err)) => Err(anyhow::anyhow!(
            "Фоновая задача импорта прервана: {join_err}"
        )),
        Err(_) => Err(anyhow::anyhow!(
            "Превышен таймаут распаковки/чтения архива снапшота (15s)"
        )),
    }
}

fn parse_preserve_prefix(input: &str) -> (Option<bool>, &str) {
    if let Some(rest) = input.strip_prefix("preserve:") {
        (Some(true), rest)
    } else if let Some(rest) = input.strip_prefix("no-preserve:") {
        (Some(false), rest)
    } else {
        (None, input)
    }
}

#[inline(never)]
fn snapshot_import_with_options_boxed_inner<'a>(
    state: &'a std::sync::Arc<AppState>,
    current_sections: &'a Map<String, Value>,
    arg: Option<&'a str>,
    preserve_subscriptions: Option<bool>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ImportOutcome> + Send + 'a>> {
    Box::pin(snapshot_import_with_options_inner(
        state,
        current_sections,
        arg,
        preserve_subscriptions,
    ))
}

#[allow(dead_code)]
pub async fn snapshot_import(
    state: &std::sync::Arc<AppState>,
    current_sections: &Map<String, Value>,
    arg: Option<&str>,
) -> ImportOutcome {
    snapshot_import_with_options_boxed_inner(state, current_sections, arg, None).await
}

pub async fn snapshot_import_with_options(
    state: &std::sync::Arc<AppState>,
    current_sections: &Map<String, Value>,
    arg: Option<&str>,
    preserve_subscriptions: Option<bool>,
) -> ImportOutcome {
    snapshot_import_with_options_boxed_inner(state, current_sections, arg, preserve_subscriptions)
        .await
}

fn append_import_chunk_to_file(path: &Path, decoded: &[u8]) -> anyhow::Result<usize> {
    let cur_len = match std::fs::metadata(path) {
        Ok(m) => usize::try_from(m.len()).unwrap_or(MAX_IMPORT_BYTES.saturating_add(1)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
        Err(e) => return Err(e.into()),
    };
    let next_len = cur_len.saturating_add(decoded.len());
    anyhow::ensure!(
        next_len <= MAX_IMPORT_BYTES,
        "Превышен максимальный размер импортируемого профиля (4 МБ)"
    );
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    file.write_all(decoded)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(next_len)
}

async fn snapshot_import_with_options_inner(
    state: &std::sync::Arc<AppState>,
    current_sections: &Map<String, Value>,
    arg: Option<&str>,
    preserve_subscriptions: Option<bool>,
) -> ImportOutcome {
    let raw_arg = arg.unwrap_or("/tmp/tachyon-snapshot-import.yaml").trim();

    if raw_arg == "chunk-init" {
        if let Ok(mut guard) = import_buffer().lock() {
            guard.clear();
            guard.shrink_to_fit();
        }
        if cfg!(target_os = "linux") {
            let _ = crypto_gen::write_bytes_with_mode_if_changed(
                Path::new("/tmp/tachyon-snapshot-import.yaml"),
                b"",
                0o600,
            );
            let _ = std::fs::remove_file("/tmp/tachyon-snapshot-import.json");
        }
        return ImportOutcome::ResponseOnly(json!({ "success": true }));
    }

    if let Some(b64_chunk) = raw_arg.strip_prefix("chunk-append:") {
        let decoded = match B64_STD
            .decode(b64_chunk.trim())
            .or_else(|_| B64_URL.decode(b64_chunk.trim()))
        {
            Ok(b) => b,
            Err(e) => {
                return ImportOutcome::ResponseOnly(json!({
                    "success": false,
                    "message": format!("Некорректный Base64-фрагмент: {e}")
                }));
            }
        };
        if cfg!(target_os = "linux") {
            return match append_import_chunk_to_file(
                Path::new("/tmp/tachyon-snapshot-import.yaml"),
                &decoded,
            ) {
                Ok(total_len) => ImportOutcome::ResponseOnly(json!({
                    "success": true,
                    "bytes": total_len
                })),
                Err(e) => ImportOutcome::ResponseOnly(json!({
                    "success": false,
                    "message": format!("{e}")
                })),
            };
        }
        let mut total_len = 0usize;
        if let Ok(mut guard) = import_buffer().lock() {
            if guard.len().saturating_add(decoded.len()) > MAX_IMPORT_BYTES {
                return ImportOutcome::ResponseOnly(json!({
                    "success": false,
                    "message": "Превышен максимальный размер импортируемого профиля (4 МБ)"
                }));
            }
            guard.extend_from_slice(&decoded);
            total_len = guard.len();
        }
        return ImportOutcome::ResponseOnly(json!({
            "success": true,
            "bytes": total_len
        }));
    }

    if let Some(target) = raw_arg.strip_prefix("code-inspect:") {
        let target_owned = target.to_string();
        let res = offload_import_blocking(move || {
            let txt = read_import_target_text(&target_owned)?;
            decode_transfer_payload(&txt)
        })
        .await;
        return match res {
            Ok(prof) => ImportOutcome::ResponseOnly(json!({
                "success": true,
                "scope": prof.scope,
                "template": prof.template,
                "engine": prof.engine,
                "version": prof.version,
                "counts": prof.counts,
                "section_names": prof.section_names
            })),
            Err(e) => ImportOutcome::ResponseOnly(json!({
                "success": false,
                "message": format!("{e}")
            })),
        };
    }

    if let Some(rest) = raw_arg.strip_prefix("code-apply:") {
        let (mode, after_mode) = if let Some(t) = rest.strip_prefix("merge:") {
            ("merge", t)
        } else if let Some(t) = rest.strip_prefix("replace:") {
            ("replace", t)
        } else {
            ("replace", rest)
        };
        let (prefix_preserve, target) = parse_preserve_prefix(after_mode);
        let target_owned = target.to_string();
        let prof = match offload_import_blocking(move || {
            let txt = read_import_target_text(&target_owned)?;
            decode_transfer_payload(&txt)
        })
        .await
        {
            Ok(p) => p,
            Err(e) => {
                return ImportOutcome::ResponseOnly(json!({
                    "success": false,
                    "message": format!("{e}")
                }));
            }
        };

        // Save automatic pre-transfer snapshot first
        let _ = snapshot_save(state, current_sections, "pre-transfer").await;

        let effective_preserve = preserve_subscriptions
            .or(prefix_preserve)
            .unwrap_or(prof.template || prof.scope == "template");

        let current_store = state.data.read().await.clone();
        let (next_store, _next_sections, sections_needing_proxy) =
            apply_profile_to_state_data_with_options(
                &current_store,
                current_sections,
                &prof,
                mode,
                effective_preserve,
            );
        if !prof.certs.is_empty() {
            restore_certs(state, &prof.certs);
        }

        if let Ok(mut guard) = import_buffer().lock() {
            guard.clear();
            guard.shrink_to_fit();
        }

        if let Err(e) =
            transaction::commit_transaction_with_source(state, next_store, "import").await
        {
            return ImportOutcome::ResponseOnly(json!({
                "success": false,
                "message": format!("Не удалось применить конфигурацию: {e}")
            }));
        }

        return ImportOutcome::AppliedState {
            response: json!({
                "success": true,
                "mode": mode,
                "scope": prof.scope,
                "template": prof.template,
                "preserve_subscriptions": effective_preserve,
                "sections_needing_proxy": sections_needing_proxy,
                "counts": prof.counts
            }),
        };
    }

    // Profile JSON import into the snapshots list (used by "Import Profile" button in settings.ts)
    let (prefix_preserve, clean_arg) = parse_preserve_prefix(raw_arg);
    let raw_arg_owned = if clean_arg.is_empty() {
        "/tmp/tachyon-snapshot-import.yaml".to_string()
    } else {
        clean_arg.to_string()
    };
    let raw_text =
        match offload_import_blocking(move || read_import_target_text(&raw_arg_owned)).await {
            Ok(t) => t,
            Err(e) => {
                return ImportOutcome::ResponseOnly(json!({
                    "success": false,
                    "message": format!("Не удалось прочитать профиль: {e}")
                }));
            }
        };
    if let Ok(mut guard) = import_buffer().lock() {
        guard.clear();
        guard.shrink_to(0);
    }

    let parsed_val: Value = match crate::yaml_codec::parse_json_or_yaml(&raw_text) {
        Some(v) => v,
        None => {
            return ImportOutcome::ResponseOnly(json!({
                "success": false,
                "message": "Некорректный JSON/YAML профиля".to_string()
            }));
        }
    };

    let json_preserve = parsed_val
        .get("preserve_subscriptions")
        .and_then(Value::as_bool);

    let mut prof = match parse_profile_value(parsed_val, "imported", unix_now_secs()) {
        Ok(p) => p,
        Err(e) => {
            return ImportOutcome::ResponseOnly(json!({
                "success": false,
                "message": format!("{e}")
            }));
        }
    };

    let effective_preserve = preserve_subscriptions
        .or(prefix_preserve)
        .or(json_preserve)
        .unwrap_or(prof.template || prof.scope == "template");

    let sections_needing_proxy = if effective_preserve {
        let current_store = Box::new(state.data.read().await.clone());
        let (merged_store, merged_sections, needing) = apply_profile_to_state_data_with_options(
            &current_store,
            current_sections,
            &prof,
            "replace",
            true,
        );
        *prof.store_data = merged_store;
        prof.config_sections = merged_sections;
        if prof.certs.is_empty() {
            prof.certs = collect_certs(state);
        }
        let (counts, section_names) =
            compute_counts(&prof.store_data, &prof.config_sections, prof.certs.len());
        prof.counts = counts;
        prof.section_names = section_names;
        needing
    } else {
        collect_sections_needing_proxy(&prof.store_data, &prof.config_sections)
    };

    let dir = snapshots_dir(state);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return ImportOutcome::ResponseOnly(json!({
            "success": false,
            "message": format!("Ошибка создания каталога снапшотов: {e}")
        }));
    }
    let now = unix_now_secs();
    if prof.created_at <= 0 {
        prof.created_at = now;
    }
    if prof.stamp.is_empty() {
        prof.stamp = unix_secs_to_stamp(prof.created_at);
    }
    let slug = sanitize_slug(&prof.name);
    let mut filename = format!("{}_{}.tachyon-profile.json", prof.stamp, slug);
    if dir.join(&filename).exists() {
        filename = format!(
            "{}_{}_{}.tachyon-profile.json",
            prof.stamp,
            slug,
            now % 1000
        );
    }
    let serialized = match crate::store::to_json_string_pretty_via_compact(&prof) {
        Ok(s) => s,
        Err(e) => {
            return ImportOutcome::ResponseOnly(json!({
                "success": false,
                "message": format!("{e}")
            }));
        }
    };
    if let Err(e) = crypto_gen::write_file_if_changed(dir.join(&filename), serialized.as_bytes()) {
        return ImportOutcome::ResponseOnly(json!({
            "success": false,
            "message": format!("Ошибка сохранения импортированного профиля: {e}")
        }));
    }
    let max_keep = {
        let d = state.data.read().await;
        if d.settings.snapshot_max_count > 0 {
            d.settings.snapshot_max_count as usize
        } else {
            DEFAULT_MAX_SNAPSHOTS
        }
    };
    prune_excess_snapshots(&dir, max_keep);

    ImportOutcome::ResponseOnly(json!({
        "success": true,
        "file": filename,
        "name": prof.name,
        "stamp": prof.stamp,
        "size": serialized.len(),
        "template": prof.template,
        "preserve_subscriptions": effective_preserve,
        "sections_needing_proxy": sections_needing_proxy,
        "counts": prof.counts
    }))
}

pub async fn reset_settings_to_defaults(
    state: &std::sync::Arc<AppState>,
    current_sections: &Map<String, Value>,
) -> anyhow::Result<(Value, Map<String, Value>)> {
    let backup = snapshot_save(state, current_sections, "pre-reset").await;
    let backup_file = backup
        .get("file")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let default_store = RouterStoreData::factory_defaults();
    transaction::commit_transaction_with_source(state, default_store.clone(), "reset").await?;

    let default_sections = match crate::store::sync_store_to_json_sections(&default_store, None) {
        Value::Object(map) => map,
        _ => Map::new(),
    };

    let resp = json!({
        "success": true,
        "backup_file": backup_file,
        "message": "Настройки сброшены к заводским значениям"
    });
    Ok((resp, default_sections))
}

// ---------------------------------------------------------------------------
// Streaming Binary Self-Version Backup & Rollback (`tachyon` & `tachyon-core`)
// ---------------------------------------------------------------------------

pub fn normalize_backup_component(component: &str) -> Option<&'static str> {
    match component.trim() {
        "tachyon" => Some("tachyon"),
        "tachyon-core" | "sing_box" | "sing-box" | "sing-box-lx" | "sing-box-extended" => {
            Some("tachyon-core")
        }
        _ => None,
    }
}

pub fn resolve_tachyon_daemon_bin_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe()
        && exe.is_file()
    {
        return exe;
    }
    let default_bin = crate::platform::paths().bin_dir.join("tachyon");
    if default_bin.is_file() {
        return default_bin;
    }
    PathBuf::from("/tmp/tachyon-rs/tachyon")
}

fn sha256_file_streaming(path: &Path) -> anyhow::Result<(String, u64)> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65_536];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    Ok((crypto_gen::bytes_to_hex(&hasher.finalize()), total))
}

fn stream_copy_executable(src: &Path, dst: &Path) -> anyhow::Result<()> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = dst.with_extension(format!("tmp.{}", std::process::id()));
    let res = (|| -> anyhow::Result<()> {
        {
            let mut reader = std::fs::File::open(src)?;
            let mut writer = std::fs::File::create(&tmp)?;
            let mut buf = [0u8; 65_536];
            loop {
                let n = reader.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                writer.write_all(&buf[..n])?;
            }
            writer.sync_all()?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
        }
        if std::fs::rename(&tmp, dst).is_err() {
            std::fs::copy(&tmp, dst)?;
            let _ = std::fs::remove_file(&tmp);
        }
        Ok(())
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

pub fn cleanup_stale_backup_temps(data_dir: &Path, component: &str) -> u64 {
    let Some(norm) = normalize_backup_component(component) else {
        return 0;
    };
    let comp_dir = backups_dir(data_dir).join(norm);
    let Ok(entries) = std::fs::read_dir(&comp_dir) else {
        return 0;
    };
    let mut freed = 0u64;
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with("binary.tmp.") {
            let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if std::fs::remove_file(entry.path()).is_ok() {
                freed = freed.saturating_add(sz);
            }
        }
    }
    freed
}

pub fn remove_binary_backup(data_dir: &Path, component: &str) -> u64 {
    let Some(norm) = normalize_backup_component(component) else {
        return 0;
    };
    let comp_dir = backups_dir(data_dir).join(norm);
    let mut freed = cleanup_stale_backup_temps(data_dir, norm);
    for fname in ["binary", "meta.json"] {
        let p = comp_dir.join(fname);
        if p.is_file() {
            let sz = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            if std::fs::remove_file(&p).is_ok() {
                freed = freed.saturating_add(sz);
            }
        }
    }
    if norm == "tachyon" {
        let ui_dir = comp_dir.join("ui_assets");
        if ui_dir.is_dir() {
            let mut stack = vec![ui_dir.clone()];
            while let Some(cur) = stack.pop() {
                if let Ok(rd) = std::fs::read_dir(&cur) {
                    for entry in rd.flatten() {
                        let p = entry.path();
                        if p.is_dir() {
                            stack.push(p);
                        } else if p.is_file() {
                            freed = freed.saturating_add(
                                std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0),
                            );
                        }
                    }
                }
            }
            let _ = std::fs::remove_dir_all(&ui_dir);
        }
    }
    freed
}

pub fn read_backup_meta(data_dir: &Path, component: &str) -> Option<BinaryBackupMeta> {
    let norm = normalize_backup_component(component)?;
    let comp_dir = backups_dir(data_dir).join(norm);
    let bin_path = comp_dir.join("binary");
    let meta_path = comp_dir.join("meta.json");
    if !bin_path.is_file() || !meta_path.is_file() {
        return None;
    }
    let raw = std::fs::read_to_string(&meta_path).ok()?;
    let meta: BinaryBackupMeta = serde_json::from_str(&raw).ok()?;
    if meta.version.trim().is_empty() {
        return None;
    }
    Some(meta)
}

pub fn backup_binary(
    data_dir: &Path,
    component: &str,
    src_bin_path: &Path,
    version: &str,
) -> anyhow::Result<BinaryBackupMeta> {
    let norm = normalize_backup_component(component).ok_or_else(|| {
        anyhow::anyhow!("Компонент '{component}' не поддерживает резервное копирование бинарника")
    })?;
    if !src_bin_path.is_file() {
        anyhow::bail!("Бинарный файл '{}' не найден", src_bin_path.display());
    }
    let (sha256, size) = sha256_file_streaming(src_bin_path)?;
    let comp_dir = backups_dir(data_dir).join(norm);
    std::fs::create_dir_all(&comp_dir)?;
    cleanup_stale_backup_temps(data_dir, norm);
    let dst_bin = comp_dir.join("binary");
    let meta_path = comp_dir.join("meta.json");

    let existing_matches = read_backup_meta(data_dir, norm)
        .is_some_and(|m| m.sha256 == sha256 && m.size == size && dst_bin.is_file());

    if !existing_matches {
        if dst_bin.is_file()
            && let Some(avail) = crate::updater::query_available_space_bytes(&comp_dir)
            && avail < size.saturating_add(2 * 1024 * 1024)
        {
            let _ = std::fs::remove_file(&dst_bin);
        }
        stream_copy_executable(src_bin_path, &dst_bin)?;
    }

    let meta = BinaryBackupMeta {
        component: norm.to_string(),
        version: if version.trim().is_empty() {
            "unknown".to_string()
        } else {
            version.trim().to_string()
        },
        sha256,
        size,
        backed_up_at: unix_now_secs(),
    };
    crypto_gen::write_json_if_changed(
        &meta_path,
        &crate::store::to_json_value_via_compact(&meta)?,
    )?;
    Ok(meta)
}

pub fn rollback_binary(
    data_dir: &Path,
    component: &str,
    target_bin_path: &Path,
) -> anyhow::Result<BinaryBackupMeta> {
    let norm = normalize_backup_component(component)
        .ok_or_else(|| anyhow::anyhow!("Компонент '{component}' не поддерживает откат версии"))?;
    let meta = read_backup_meta(data_dir, norm)
        .ok_or_else(|| anyhow::anyhow!("Резервная копия для '{norm}' не найдена"))?;
    let src_bin = backups_dir(data_dir).join(norm).join("binary");
    let (actual_sha, actual_size) = sha256_file_streaming(&src_bin)?;
    if actual_sha != meta.sha256 || actual_size != meta.size {
        anyhow::bail!("Контрольная сумма резервной копии '{norm}' повреждена");
    }
    stream_copy_executable(&src_bin, target_bin_path)?;
    Ok(meta)
}

pub fn tachyon_ui_asset_roots_for_platform() -> Vec<(&'static str, PathBuf)> {
    if crate::platform::is_entware() {
        vec![("www", crate::platform::paths().share_dir.join("www"))]
    } else {
        vec![
            ("ui", PathBuf::from("/usr/share/tachyon/ui")),
            (
                "luci_view",
                PathBuf::from("/www/luci-static/resources/view/tachyon"),
            ),
        ]
    }
}

fn copy_dir_recursive_if_changed(src_dir: &Path, dst_dir: &Path) -> anyhow::Result<usize> {
    let mut count = 0usize;
    let mut copied_rels = std::collections::HashSet::new();
    std::fs::create_dir_all(dst_dir)?;
    let mut stack = vec![src_dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(p);
                continue;
            }
            if !ft.is_file() {
                continue;
            }
            let Ok(rel) = p.strip_prefix(src_dir) else {
                continue;
            };
            let target = dst_dir.join(rel);
            let bytes = std::fs::read(&p)?;
            crypto_gen::write_bytes_with_mode_if_changed(&target, &bytes, 0o644)?;
            copied_rels.insert(rel.to_path_buf());
            count += 1;
        }
    }
    // Remove stale files only after all current files have been copied.
    let mut prune_stack = vec![dst_dir.to_path_buf()];
    let mut dirs_to_check = Vec::new();
    while let Some(cur) = prune_stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_dir() {
                dirs_to_check.push(p.clone());
                prune_stack.push(p);
            } else if let Ok(rel) = p.strip_prefix(dst_dir)
                && !copied_rels.contains(rel)
            {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    dirs_to_check.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    for d in dirs_to_check {
        let _ = std::fs::remove_dir(&d);
    }
    Ok(count)
}

pub fn backup_tachyon_ui_assets(
    data_dir: &Path,
    roots: &[(&str, PathBuf)],
) -> anyhow::Result<PathBuf> {
    let base = backups_dir(data_dir).join("tachyon").join("ui_assets");
    std::fs::create_dir_all(&base)?;
    let mut map_lines = Vec::with_capacity(roots.len());

    for (slot, src_dir) in roots {
        let slot_dir = base.join(slot);
        let existed = src_dir.is_dir();
        if existed {
            copy_dir_recursive_if_changed(src_dir, &slot_dir)?;
            map_lines.push(format!("{slot}|{}|1", src_dir.display()));
        } else {
            if slot_dir.exists() {
                let _ = std::fs::remove_dir_all(&slot_dir);
            }
            map_lines.push(format!("{slot}|{}|0", src_dir.display()));
        }
    }

    let map_path = base.join("restore_map.txt");
    let content = format!("{}\n", map_lines.join("\n"));
    crypto_gen::write_file_if_changed(&map_path, content.as_bytes())?;
    Ok(map_path)
}

pub fn restore_tachyon_ui_assets(data_dir: &Path) -> anyhow::Result<usize> {
    let base = backups_dir(data_dir).join("tachyon").join("ui_assets");
    let map_path = base.join("restore_map.txt");
    if !map_path.is_file() {
        return Ok(0);
    }
    let text = std::fs::read_to_string(&map_path)?;
    let mut restored = 0usize;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.splitn(3, '|');
        let Some(slot) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(dst_str) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let existed = parts.next().map(str::trim) == Some("1");
        if slot.contains('/') || slot.contains('\\') || slot.contains("..") {
            continue;
        }
        let dst_dir = PathBuf::from(dst_str);
        if existed {
            let slot_dir = base.join(slot);
            if !slot_dir.is_dir() {
                continue;
            }
            if dst_dir.exists() {
                let _ = std::fs::remove_dir_all(&dst_dir);
            }
            restored += copy_dir_recursive_if_changed(&slot_dir, &dst_dir)?;
        } else if dst_dir.exists() {
            let _ = std::fs::remove_dir_all(&dst_dir);
        }
    }
    Ok(restored)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TransferTicketSub {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub interval_min: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TransferTicketDns {
    #[serde(default)]
    pub upstream: String,
    #[serde(default)]
    pub fakeip: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TransferTicketRouterLan {
    #[serde(default)]
    pub ip: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub ssid: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ClientTransferTicket {
    pub v: u8,
    pub source: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub subscriptions: Vec<TransferTicketSub>,
    #[serde(default)]
    pub nodes: Vec<String>,
    #[serde(default)]
    pub trs_lists: Vec<String>,
    #[serde(default)]
    pub custom_domains: Vec<String>,
    #[serde(default)]
    pub bypass_domains: Vec<String>,
    #[serde(default)]
    pub dns: TransferTicketDns,
    #[serde(default)]
    pub router_lan: TransferTicketRouterLan,
}

fn parse_sub_interval_mins(raw: &str) -> u64 {
    let s = raw.trim().to_ascii_lowercase();
    if let Some(h) = s.strip_suffix('h') {
        return h.trim().parse::<u64>().unwrap_or(6).saturating_mul(60);
    }
    if let Some(m) = s.strip_suffix('m') {
        return m.trim().parse::<u64>().unwrap_or(360);
    }
    360
}

pub fn encode_client_transfer_ticket(ticket: &ClientTransferTicket) -> anyhow::Result<String> {
    let bytes = serde_json::to_vec(ticket)?;
    Ok(format!("tachyon://ticket/{}", B64_URL.encode(bytes)))
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn decode_client_transfer_ticket(raw: &str) -> anyhow::Result<ClientTransferTicket> {
    decode_client_transfer_ticket_with_meta(raw).map(|(ticket, _)| ticket)
}

fn decode_client_transfer_ticket_with_meta(
    raw: &str,
) -> anyhow::Result<(ClientTransferTicket, bool)> {
    let trimmed = raw.trim();
    let payload_bytes = if let Some(b64) = trimmed.strip_prefix("tachyon://ticket/") {
        let token = b64.split(['#', '?']).next().unwrap_or(b64).trim();
        B64_URL
            .decode(token)
            .or_else(|_| B64_STD.decode(token))
            .map_err(|_| anyhow::anyhow!("Некорректный Base64 в билете переноса"))?
    } else if trimmed.starts_with('{') {
        trimmed.as_bytes().to_vec()
    } else {
        anyhow::bail!("Ожидается код формата tachyon://ticket/...");
    };
    if payload_bytes.len() > MAX_IMPORT_BYTES {
        anyhow::bail!("Превышен допустимый размер билета переноса");
    }
    let raw_val: Value = serde_json::from_slice(&payload_bytes)?;
    let has_explicit_fakeip = raw_val
        .get("dns")
        .and_then(Value::as_object)
        .is_some_and(|d| d.contains_key("fakeip"));
    let ticket: ClientTransferTicket = serde_json::from_value(raw_val)?;
    if ticket.v != 1 {
        anyhow::bail!("Неподдерживаемая версия билета переноса: {}", ticket.v);
    }
    Ok((ticket, has_explicit_fakeip))
}

pub async fn build_client_transfer_ticket(state: &AppState) -> Value {
    let d = state.data.read().await.clone();
    let mut subscriptions = Vec::new();
    let mut nodes = Vec::new();

    for src in &d.outbound_sources {
        if !src.enabled {
            continue;
        }
        if src.source_type == "subscription" {
            let interval_min = parse_sub_interval_mins(&src.subscription_update_interval);
            for raw_url in &src.subscription_urls {
                let url = raw_url.split(" | ").next().unwrap_or(raw_url).trim();
                if url.starts_with("http://") || url.starts_with("https://") {
                    subscriptions.push(TransferTicketSub {
                        name: src.name.clone(),
                        url: url.to_string(),
                        interval_min,
                    });
                }
            }
        }
        for link in &src.proxy_links {
            let trimmed = link.trim();
            if !trimmed.is_empty() {
                nodes.push(trimmed.to_string());
            }
        }
    }

    let mut trs_lists: Vec<String> = Vec::new();
    let mut custom_domains: Vec<String> = Vec::new();
    let mut bypass_domains: Vec<String> = Vec::new();

    let mut bypass_cond_ids: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for sec in &d.sections {
        let is_bypass = sec.action == "bypass" || sec.action == "direct";
        for list_id in &sec.community_lists {
            let clean = list_id
                .trim()
                .trim_end_matches(".trs")
                .trim_end_matches(".srs");
            let name = clean.rsplit('/').next().unwrap_or(clean).trim().to_string();
            if !name.is_empty() && !trs_lists.contains(&name) {
                trs_lists.push(name);
            }
        }
        for dom in sec.domains.iter().chain(sec.user_domains.iter()) {
            let clean = dom.trim().to_string();
            if clean.is_empty() {
                continue;
            }
            if is_bypass {
                if !bypass_domains.contains(&clean) {
                    bypass_domains.push(clean);
                }
            } else if !custom_domains.contains(&clean) {
                custom_domains.push(clean);
            }
        }
        if is_bypass {
            for cid in &sec.condition_refs {
                bypass_cond_ids.insert(cid.as_str());
            }
        }
    }

    for cond in &d.conditions {
        if !cond.enabled {
            continue;
        }
        let is_bypass = bypass_cond_ids.contains(cond.id.as_str());
        for list_id in cond
            .remote_domain_lists
            .iter()
            .chain(cond.community_lists.iter())
        {
            let clean = list_id
                .trim()
                .trim_end_matches(".trs")
                .trim_end_matches(".srs");
            let name = clean.rsplit('/').next().unwrap_or(clean).trim().to_string();
            if !name.is_empty() && !trs_lists.contains(&name) {
                trs_lists.push(name);
            }
        }
        for dom in cond.domains.iter().chain(cond.user_domains.iter()) {
            let clean = dom.trim().to_string();
            if clean.is_empty() {
                continue;
            }
            if is_bypass {
                if !bypass_domains.contains(&clean) {
                    bypass_domains.push(clean);
                }
            } else if !custom_domains.contains(&clean) {
                custom_domains.push(clean);
            }
        }
    }

    let (lan_ip, _) = crate::sys_info::detect_router_ips();
    let custom_router_name = d.effective_custom_router_name();
    let tg_router_name = d.preserved_telegram_router_name();
    let router_name = if !custom_router_name.is_empty() {
        custom_router_name
    } else if !tg_router_name.is_empty() {
        tg_router_name
    } else if !d.settings.server_subscription_title.trim().is_empty() {
        d.settings.server_subscription_title.trim().to_string()
    } else {
        "Tachyon Router".to_string()
    };

    let ticket = ClientTransferTicket {
        v: 1,
        source: "router".to_string(),
        name: router_name,
        subscriptions,
        nodes,
        trs_lists,
        custom_domains,
        bypass_domains,
        dns: TransferTicketDns {
            upstream: d.settings.dns_servers.first().cloned().unwrap_or_default(),
            fakeip: d.settings.fakeip_enabled,
        },
        router_lan: TransferTicketRouterLan {
            ip: lan_ip,
            port: d.settings.listen_port,
            ssid: String::new(),
        },
    };

    match encode_client_transfer_ticket(&ticket) {
        Ok(uri) => json!({
            "success": true,
            "ticket": uri,
            "payload": ticket,
            "counts": {
                "subscriptions": ticket.subscriptions.len(),
                "nodes": ticket.nodes.len(),
                "trs_lists": ticket.trs_lists.len(),
                "custom_domains": ticket.custom_domains.len(),
                "bypass_domains": ticket.bypass_domains.len(),
            }
        }),
        Err(e) => json!({
            "success": false,
            "error": e.to_string(),
        }),
    }
}

pub async fn import_client_transfer_ticket(
    state: &std::sync::Arc<AppState>,
    _current_sections: &Map<String, Value>,
    raw_ticket: &str,
) -> ImportOutcome {
    let (ticket, has_explicit_fakeip) = match decode_client_transfer_ticket_with_meta(raw_ticket) {
        Ok(pair) => pair,
        Err(e) => {
            return ImportOutcome::ResponseOnly(json!({
                "success": false,
                "error": e.to_string(),
            }));
        }
    };

    let mut next_store = state.data.read().await.clone();
    let mut added_subs = 0usize;
    let mut added_nodes = 0usize;
    let mut added_trs_lists = 0usize;
    let mut added_custom_domains = 0usize;
    let mut added_bypass_domains = 0usize;
    let mut added_source_ids: Vec<String> = Vec::new();

    for (i, sub) in ticket.subscriptions.iter().enumerate() {
        let url = sub.url.trim();
        if url.is_empty() {
            continue;
        }
        let exists = next_store.outbound_sources.iter().any(|s| {
            s.subscription_urls
                .iter()
                .any(|u| u.split(" | ").next().unwrap_or(u).trim() == url)
        });
        if !exists {
            let id = format!(
                "ticket_sub_{}_{}",
                unix_now_secs(),
                i + next_store.outbound_sources.len()
            );
            let interval = if sub.interval_min >= 60 {
                format!("{}h", (sub.interval_min / 60).max(1))
            } else {
                format!("{}m", sub.interval_min.max(15))
            };
            let name = if sub.name.trim().is_empty() {
                format!("Ticket Sub {}", i + 1)
            } else {
                sub.name.trim().to_string()
            };
            next_store
                .outbound_sources
                .push(crate::store::OutboundSource {
                    id: id.clone(),
                    enabled: true,
                    name,
                    source_type: "subscription".to_string(),
                    subscription_urls: vec![url.to_string()],
                    subscription_update_enabled: true,
                    subscription_update_interval: interval,
                    auto_user_agent: true,
                    auto_hwid: true,
                    ..Default::default()
                });
            added_source_ids.push(id);
            added_subs += 1;
        }
    }

    if !ticket.nodes.is_empty() {
        let links_src_id = "ticket_imported_links".to_string();
        if let Some(existing) = next_store
            .outbound_sources
            .iter_mut()
            .find(|s| s.id == links_src_id)
        {
            for link in &ticket.nodes {
                let clean = link.trim();
                if !clean.is_empty() && !existing.proxy_links.iter().any(|p| p.trim() == clean) {
                    existing.proxy_links.push(clean.to_string());
                    added_nodes += 1;
                }
            }
        } else {
            let clean_links: Vec<String> = ticket
                .nodes
                .iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            added_nodes = clean_links.len();
            if !clean_links.is_empty() {
                next_store
                    .outbound_sources
                    .push(crate::store::OutboundSource {
                        id: links_src_id.clone(),
                        enabled: true,
                        name: "Импорт из билета".to_string(),
                        source_type: "proxy_links".to_string(),
                        proxy_links: clean_links,
                        ..Default::default()
                    });
                added_source_ids.push(links_src_id);
            }
        }
    }

    let clean_trs_lists: Vec<String> = ticket
        .trs_lists
        .iter()
        .filter_map(|raw| {
            let clean = raw.trim().trim_end_matches(".trs").trim_end_matches(".srs");
            let name = clean.rsplit('/').next().unwrap_or(clean).trim();
            if name.is_empty() {
                None
            } else {
                Some(name.to_string())
            }
        })
        .collect();
    let clean_custom_domains: Vec<String> = ticket
        .custom_domains
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let clean_bypass_domains: Vec<String> = ticket
        .bypass_domains
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    if !clean_trs_lists.is_empty() || !clean_custom_domains.is_empty() {
        let proxy_idx = if let Some(idx) = next_store.sections.iter().position(|s| {
            s.action != "bypass"
                && s.action != "direct"
                && s.action != "block"
                && (s.connection_type == "proxy" || s.action == "proxy" || s.id == "Main")
        }) {
            idx
        } else {
            next_store.sections.push(crate::store::RoutingSection {
                id: "ticket_proxy".to_string(),
                enabled: true,
                label: "Импорт из билета".to_string(),
                connection_type: "proxy".to_string(),
                action: "proxy".to_string(),
                outbound_source_refs: added_source_ids.clone(),
                ..Default::default()
            });
            next_store.sections.len() - 1
        };

        let proxy_sec = &mut next_store.sections[proxy_idx];
        if proxy_sec.outbound_source_refs.is_empty() {
            for sid in &added_source_ids {
                if !proxy_sec.outbound_source_refs.contains(sid) {
                    proxy_sec.outbound_source_refs.push(sid.clone());
                }
            }
        }
        for list_name in clean_trs_lists {
            if !proxy_sec
                .community_lists
                .iter()
                .any(|existing| existing.trim().eq_ignore_ascii_case(&list_name))
            {
                proxy_sec.community_lists.push(list_name);
                added_trs_lists += 1;
            }
        }
        for dom in clean_custom_domains {
            let already = proxy_sec
                .domains
                .iter()
                .chain(proxy_sec.user_domains.iter())
                .any(|existing| existing.trim().eq_ignore_ascii_case(&dom));
            if !already {
                proxy_sec.user_domains.push(dom);
                added_custom_domains += 1;
            }
        }
    }

    if !clean_bypass_domains.is_empty() {
        let bypass_idx = if let Some(idx) = next_store.sections.iter().position(|s| {
            s.action == "bypass" || s.action == "direct" || s.connection_type == "direct"
        }) {
            idx
        } else {
            next_store.sections.push(crate::store::RoutingSection {
                id: "ticket_bypass".to_string(),
                enabled: true,
                label: "Напрямую (билет переноса)".to_string(),
                connection_type: "direct".to_string(),
                action: "bypass".to_string(),
                ..Default::default()
            });
            next_store.sections.len() - 1
        };

        let bypass_sec = &mut next_store.sections[bypass_idx];
        for dom in clean_bypass_domains {
            let already = bypass_sec
                .domains
                .iter()
                .chain(bypass_sec.user_domains.iter())
                .any(|existing| existing.trim().eq_ignore_ascii_case(&dom));
            if !already {
                bypass_sec.user_domains.push(dom);
                added_bypass_domains += 1;
            }
        }
    }

    if !ticket.dns.upstream.trim().is_empty() {
        let up = ticket.dns.upstream.trim().to_string();
        if !next_store.settings.dns_servers.contains(&up) {
            next_store.settings.dns_servers.insert(0, up);
        }
    }
    if ticket.dns.fakeip || has_explicit_fakeip {
        next_store.settings.fakeip_enabled = ticket.dns.fakeip;
    }

    if let Err(e) =
        transaction::commit_transaction_with_source(state, next_store, "ticket_import").await
    {
        return ImportOutcome::ResponseOnly(json!({
            "success": false,
            "error": e.to_string(),
        }));
    }

    let committed = state.data.read().await;
    ImportOutcome::AppliedState {
        response: json!({
            "success": true,
            "added_subscriptions": added_subs,
            "added_nodes": added_nodes,
            "added_trs_lists": added_trs_lists,
            "added_custom_domains": added_custom_domains,
            "added_bypass_domains": added_bypass_domains,
            "fakeip_enabled": committed.settings.fakeip_enabled,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_test_state(dir: &Path) -> std::sync::Arc<AppState> {
        let _ = std::fs::create_dir_all(dir);
        let store_path = dir.join("tachyon.json");
        AppState::load_or_create(&store_path).expect("load test AppState")
    }

    #[tokio::test]
    async fn test_snapshot_lifecycle_retention_diff_and_restore() {
        let tmp = std::env::temp_dir().join(format!("tachyon_snap_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let state = make_test_state(&tmp);

        {
            let mut d = state.data.write().await;
            d.settings.snapshot_max_count = 3;
            d.settings.dns_type = "doh".to_string();
            d.settings.clash_api_secret = "top-secret-token".to_string();
        }

        let mut sections = Map::new();
        sections.insert(
            "Main".to_string(),
            json!({ ".type": "section", ".name": "Main", "name": "Основной контур" }),
        );

        for idx in 1..=5 {
            let saved = snapshot_save(&state, &sections, &format!("snap-{idx}")).await;
            assert_eq!(saved.get("success").and_then(Value::as_bool), Some(true));
            let stamp = saved.get("stamp").and_then(Value::as_str).unwrap_or("");
            assert_eq!(stamp.len(), 15, "stamp must match YYYYMMDD-HHMMSS");
            let comps = saved
                .get("components")
                .and_then(Value::as_array)
                .expect("components array");
            assert!(
                comps
                    .iter()
                    .any(|c| c.get("id").and_then(Value::as_str) == Some("tachyon")),
                "components must include tachyon"
            );
        }

        // Empty name auto-generates an 8-char lowercase hex ID
        let auto_saved = snapshot_save(&state, &sections, "").await;
        assert_eq!(
            auto_saved.get("success").and_then(Value::as_bool),
            Some(true)
        );
        let auto_name = auto_saved.get("name").and_then(Value::as_str).unwrap_or("");
        assert_eq!(auto_name.len(), 8);
        assert!(
            auto_name
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );

        // Pruned to snapshot_max_count = 3
        let listed = snapshot_list(&state);
        let arr = listed
            .get("snapshots")
            .and_then(Value::as_array)
            .expect("snapshots array");
        assert_eq!(arr.len(), 3);
        let newest_file = arr[0]
            .get("file")
            .and_then(Value::as_str)
            .expect("file field")
            .to_string();

        // Mutate active state and verify masked diff
        {
            let mut d = state.data.write().await;
            d.settings.dns_type = "dot".to_string();
            d.settings.clash_api_secret = "rotated-secret-value".to_string();
        }
        let diff_res = snapshot_diff(&state, &sections, &newest_file).await;
        assert_eq!(
            diff_res.get("has_changes").and_then(Value::as_bool),
            Some(true)
        );
        let diff_txt = diff_res.get("diff").and_then(Value::as_str).unwrap_or("");
        assert!(diff_txt.contains("dot"));
        assert!(!diff_txt.contains("top-secret-token"));
        assert!(!diff_txt.contains("rotated-secret-value"));

        // Restore and verify dns_type rolled back
        let (_prof, _restored_sec) = snapshot_restore(&state, &newest_file)
            .await
            .expect("restore ok");
        assert_eq!(state.data.read().await.settings.dns_type, "doh");

        // Delete
        let del = snapshot_delete(&state, &newest_file);
        assert_eq!(del.get("success").and_then(Value::as_bool), Some(true));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn test_transfer_code_inspect_apply_merge_and_chunked_export() {
        let tmp = std::env::temp_dir().join(format!("tachyon_xfer_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let state = make_test_state(&tmp);

        let mut sections = Map::new();
        sections.insert(
            "Gaming".to_string(),
            json!({ ".type": "section", ".name": "Gaming", "name": "Игровой профиль" }),
        );
        {
            let mut d = state.data.write().await;
            d.sections.push(crate::store::RoutingSection {
                id: "Gaming".to_string(),
                enabled: true,
                label: "Игровой профиль".to_string(),
                action: "proxy".to_string(),
                ..Default::default()
            });
        }

        let exp = snapshot_export(&state, &sections, Some("code:routes")).await;
        assert_eq!(exp.get("success").and_then(Value::as_bool), Some(true));
        let code = exp
            .get("code")
            .and_then(Value::as_str)
            .expect("transfer code");
        assert!(code.starts_with("tachyon://rs2/routes/"));

        // Inspect transfer code
        let inspect =
            match snapshot_import(&state, &Map::new(), Some(&format!("code-inspect:{code}"))).await
            {
                ImportOutcome::ResponseOnly(v) => v,
                ImportOutcome::AppliedState { response, .. } => response,
            };
        assert_eq!(inspect.get("success").and_then(Value::as_bool), Some(true));
        assert_eq!(inspect.get("scope").and_then(Value::as_str), Some("routes"));

        // Merge into existing sections
        {
            let mut d = state.data.write().await;
            d.sections = vec![crate::store::RoutingSection {
                id: "Existing".to_string(),
                enabled: true,
                label: "Текущий".to_string(),
                action: "proxy".to_string(),
                ..Default::default()
            }];
        }
        let mut target_sections = Map::new();
        target_sections.insert(
            "Existing".to_string(),
            json!({ ".type": "section", ".name": "Existing", "name": "Текущий" }),
        );
        match snapshot_import(
            &state,
            &target_sections,
            Some(&format!("code-apply:merge:{code}")),
        )
        .await
        {
            ImportOutcome::AppliedState { response } => {
                assert_eq!(response.get("success").and_then(Value::as_bool), Some(true));
                let cur = state.data.read().await;
                assert!(cur.sections.iter().any(|s| s.id == "Existing"));
                assert!(cur.sections.iter().any(|s| s.id == "Gaming"));
            }
            ImportOutcome::ResponseOnly(v) => panic!("expected AppliedState, got {v}"),
        }

        // Chunked export reader preserves UTF-8 / Cyrillic names cleanly
        let _ = snapshot_export(&state, &sections, Some("current")).await;
        let mut assembled = String::new();
        let mut offset = 0usize;
        loop {
            let chunk_res =
                snapshot_export(&state, &sections, Some(&format!("read-chunk:{offset}:512"))).await;
            let piece = chunk_res.get("chunk").and_then(Value::as_str).unwrap_or("");
            assembled.push_str(piece);
            offset += piece.encode_utf16().count();
            if chunk_res
                .get("eof")
                .and_then(Value::as_bool)
                .unwrap_or(true)
                || piece.is_empty()
            {
                break;
            }
        }
        let parsed: Value = serde_json::from_str(&assembled).expect("valid chunked JSON");
        assert_eq!(
            parsed.get("format").and_then(Value::as_str),
            Some(PROFILE_FORMAT)
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_binary_backup_and_rollback_streaming() {
        let tmp = std::env::temp_dir().join(format!("tachyon_binbak_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("mkdir");

        let bin_path = tmp.join("tachyon-bin");
        std::fs::write(&bin_path, b"ELF-tachyon-v2.0.0-binary-image").expect("write v1");

        let meta = backup_binary(&tmp, "tachyon", &bin_path, "2.0.0").expect("backup");
        assert_eq!(meta.version, "2.0.0");
        assert_eq!(
            read_backup_meta(&tmp, "tachyon").unwrap().sha256,
            meta.sha256
        );

        // Simulate upgrade to broken v2.0.1 and rollback to v2.0.0
        std::fs::write(&bin_path, b"ELF-tachyon-v2.0.1-broken").expect("write v2");
        let rolled = rollback_binary(&tmp, "tachyon", &bin_path).expect("rollback");
        assert_eq!(rolled.version, "2.0.0");
        assert_eq!(
            std::fs::read(&bin_path).expect("read rolled"),
            b"ELF-tachyon-v2.0.0-binary-image"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_tachyon_ui_assets_backup_and_rollback_204_to_205() {
        let tmp = std::env::temp_dir().join(format!("tachyon_uibak_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let data_dir = tmp.join("data");
        let ui_dir = tmp.join("usr_share_tachyon_ui");
        let luci_dir = tmp.join("www_luci_view_tachyon");
        std::fs::create_dir_all(&data_dir).expect("mkdir data");
        std::fs::create_dir_all(&luci_dir).expect("mkdir luci");
        std::fs::write(luci_dir.join("tachyon.js"), b"v204-tachyon-js").expect("write tachyon.js");
        std::fs::write(luci_dir.join("main.js"), b"v204-main-js").expect("write main.js");

        let roots = vec![("ui", ui_dir.clone()), ("luci_view", luci_dir.clone())];
        let map_path = backup_tachyon_ui_assets(&data_dir, &roots).expect("backup ui assets");
        assert!(map_path.is_file());

        // Simulate 2.0.5 APK removing legacy LuCI files and installing standalone UI
        std::fs::remove_dir_all(&luci_dir).expect("remove legacy luci");
        std::fs::create_dir_all(&ui_dir).expect("mkdir standalone ui");
        std::fs::write(ui_dir.join("index.html"), b"v205-index").expect("write index");

        let restored = restore_tachyon_ui_assets(&data_dir).expect("restore ui assets");
        assert_eq!(restored, 2);
        assert_eq!(
            std::fs::read(luci_dir.join("tachyon.js")).expect("read tachyon.js"),
            b"v204-tachyon-js"
        );
        assert_eq!(
            std::fs::read(luci_dir.join("main.js")).expect("read main.js"),
            b"v204-main-js"
        );
        assert!(
            !ui_dir.exists(),
            "directory that did not exist before upgrade must be removed on rollback"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_reset_settings_to_defaults_uses_factory_defaults_not_legacy_uci() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        let tmp = std::env::temp_dir().join(format!("tachyon_reset_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("mkdir");
        let store_path = tmp.join("tachyon.json");

        let mut custom = RouterStoreData::factory_defaults();
        custom.settings.dns_type = "dot".to_string();
        custom.settings.listen_port = 18080;
        let state = AppState::load_or_create(&store_path).expect("state");
        {
            let mut w = state.data.blocking_write();
            *w = custom;
        }
        rt.block_on(async {
            state.save().await.expect("save custom");
            let cur_secs =
                match crate::store::sync_store_to_json_sections(&*state.data.read().await, None) {
                    Value::Object(m) => m,
                    _ => Map::new(),
                };
            let (resp, _default_secs) = reset_settings_to_defaults(&state, &cur_secs)
                .await
                .expect("reset");
            assert_eq!(resp.get("success").and_then(Value::as_bool), Some(true));
            let after = state.data.read().await;
            let expected = RouterStoreData::factory_defaults();
            assert_eq!(after.settings.dns_type, expected.settings.dns_type);
            assert_eq!(after.settings.listen_port, expected.settings.listen_port);
            assert_eq!(after.sections.len(), expected.sections.len());
        });

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_read_import_target_text_allowlist_and_secret_keys() {
        assert!(is_secret_key("admin_pass_hash"));
        assert!(is_secret_key("admin_pass_salt"));
        assert!(is_secret_key("ai_doctor_api_key"));
        assert!(is_secret_key("awg_preshared_key"));
        assert!(is_secret_key("csqtt_vk_cookie"));
        assert!(is_secret_key("awg_header_protection_key"));
        assert!(!is_secret_key("dns_type"));

        assert!(read_import_target_text("/etc/passwd").is_err());
        assert!(read_import_target_text("/tmp/../etc/shadow").is_err());
        assert!(read_import_target_text("../../etc/passwd.json").is_err());
        assert!(is_allowed_snapshot_import_path(Path::new(
            "/etc/tachyon/snapshots/backup.json"
        )));
        assert!(!is_allowed_snapshot_import_path(Path::new("/etc/passwd")));
        assert!(!is_allowed_snapshot_import_path(Path::new(
            "/etc/tachyon/snapshots/../tachyon.json"
        )));
    }

    #[tokio::test]
    async fn test_client_transfer_ticket_roundtrip_and_import() {
        let tmp = std::env::temp_dir().join(format!("tachyon_ticket_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let state = make_test_state(&tmp);
        {
            let mut w = state.data.write().await;
            w.outbound_sources.push(crate::store::OutboundSource {
                id: "sub_src".to_string(),
                enabled: true,
                name: "Test Sub".to_string(),
                source_type: "subscription".to_string(),
                subscription_urls: vec!["https://example.invalid/sub".to_string()],
                proxy_links: vec![
                    "vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443#Node1".to_string(),
                ],
                ..Default::default()
            });
            w.settings.dns_servers = vec!["https://1.1.1.1/dns-query".to_string()];
            w.settings.fakeip_enabled = true;
        }
        let exported = build_client_transfer_ticket(&state).await;
        assert_eq!(exported.get("success").and_then(Value::as_bool), Some(true));
        let ticket_uri = exported["ticket"].as_str().unwrap();
        assert!(ticket_uri.starts_with("tachyon://ticket/"));

        let decoded = decode_client_transfer_ticket(ticket_uri).unwrap();
        assert_eq!(decoded.v, 1);
        assert_eq!(decoded.source, "router");
        assert_eq!(decoded.subscriptions.len(), 1);
        assert_eq!(decoded.nodes.len(), 1);

        let tmp2 = std::env::temp_dir().join(format!("tachyon_ticket_dst_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp2);
        let dst_state = make_test_state(&tmp2);
        {
            let mut w = dst_state.data.write().await;
            w.sections.clear();
            w.outbound_sources.clear();
        }
        let outcome =
            import_client_transfer_ticket(&dst_state, &serde_json::Map::new(), ticket_uri).await;
        match outcome {
            ImportOutcome::AppliedState { response, .. } => {
                assert_eq!(response["success"], true);
                assert_eq!(response["added_subscriptions"], 1);
                assert_eq!(response["added_nodes"], 1);
            }
            ImportOutcome::ResponseOnly(v) => {
                panic!("expected AppliedState, got ResponseOnly: {v}")
            }
        }
        let _ = std::fs::remove_dir_all(&tmp);
        let _ = std::fs::remove_dir_all(&tmp2);
    }

    #[tokio::test]
    async fn test_client_transfer_ticket_imports_trs_lists_domains_and_fakeip() {
        let tmp =
            std::env::temp_dir().join(format!("tachyon_ticket_parity_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let state = make_test_state(&tmp);
        {
            let mut w = state.data.write().await;
            w.sections.clear();
            w.outbound_sources.clear();
            w.settings.fakeip_enabled = false;
        }

        let ticket = ClientTransferTicket {
            v: 1,
            source: "desktop".to_string(),
            name: "Desktop".to_string(),
            subscriptions: vec![TransferTicketSub {
                name: "Main Sub".to_string(),
                url: "https://example.invalid/sub".to_string(),
                interval_min: 180,
            }],
            nodes: vec![
                "vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443#Node1".to_string(),
            ],
            trs_lists: vec!["youtube.trs".to_string(), "discord".to_string()],
            custom_domains: vec!["api.example.com".to_string()],
            bypass_domains: vec!["lan.local".to_string()],
            dns: TransferTicketDns {
                upstream: "https://1.1.1.1/dns-query".to_string(),
                fakeip: true,
            },
            router_lan: TransferTicketRouterLan::default(),
        };
        let uri = encode_client_transfer_ticket(&ticket).unwrap();
        let outcome = import_client_transfer_ticket(&state, &Map::new(), &uri).await;
        match outcome {
            ImportOutcome::AppliedState { response, .. } => {
                assert_eq!(response["success"], true);
                assert_eq!(response["added_subscriptions"], 1);
                assert_eq!(response["added_nodes"], 1);
                assert_eq!(response["added_trs_lists"], 2);
                assert_eq!(response["added_custom_domains"], 1);
                assert_eq!(response["added_bypass_domains"], 1);
                assert_eq!(response["fakeip_enabled"], true);
            }
            ImportOutcome::ResponseOnly(v) => panic!("unexpected ResponseOnly: {v}"),
        }

        let r = state.data.read().await;
        assert!(r.settings.fakeip_enabled);
        assert_eq!(
            r.settings.dns_servers.first().map(String::as_str),
            Some("https://1.1.1.1/dns-query")
        );
        let proxy_sec = r
            .sections
            .iter()
            .find(|s| s.connection_type == "proxy")
            .expect("proxy section");
        assert_eq!(proxy_sec.community_lists, vec!["youtube", "discord"]);
        assert_eq!(proxy_sec.user_domains, vec!["api.example.com"]);
        let bypass_sec = r
            .sections
            .iter()
            .find(|s| s.action == "bypass")
            .expect("bypass section");
        assert_eq!(bypass_sec.user_domains, vec!["lan.local"]);
        drop(r);

        // Legacy minimal v1 ticket without dns/trs_lists/domains preserves fakeip_enabled = true
        let legacy_uri = format!(
            "tachyon://ticket/{}",
            B64_URL.encode(
                br#"{"v":1,"source":"mobile","subscriptions":[{"name":"Legacy","url":"https://legacy.invalid/sub"}]}"#
            )
        );
        let legacy_res = import_client_transfer_ticket(&state, &Map::new(), &legacy_uri).await;
        assert!(matches!(legacy_res, ImportOutcome::AppliedState { .. }));
        assert!(state.data.read().await.settings.fakeip_enabled);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn test_template_export_strips_secrets_and_preserves_structure() {
        let tmp = std::env::temp_dir().join(format!("tachyon_tmpl_exp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let state = make_test_state(&tmp);
        {
            let mut w = state.data.write().await;
            w.sections.clear();
            w.outbound_sources.clear();
            w.settings.clash_api_secret = "secret-clash-token".to_string();
            w.settings.github_token = "ghp_secret_123".to_string();
            w.settings.dns_servers = vec!["https://1.1.1.1/dns-query".to_string()];

            w.outbound_sources.push(crate::store::OutboundSource {
                id: "sub_main".to_string(),
                enabled: true,
                name: "Main Sub".to_string(),
                source_type: "subscription".to_string(),
                subscription_urls: vec!["https://secret.example/sub?token=abc".to_string()],
                proxy_links: vec![
                    "vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443#N1".to_string(),
                ],
                ..Default::default()
            });
            w.outbound_sources.push(crate::store::OutboundSource {
                id: "awg_src".to_string(),
                enabled: true,
                name: "AWG".to_string(),
                source_type: "awg".to_string(),
                wg_private_key: "priv-key-secret".to_string(),
                wg_preshared_key: "psk-secret".to_string(),
                ..Default::default()
            });
            w.outbound_sources.push(crate::store::OutboundSource {
                id: "desync_src".to_string(),
                enabled: true,
                name: "Desync GT2".to_string(),
                source_type: "desync".to_string(),
                desync_preset: "gt2".to_string(),
                desync_mode: "multi_disorder".to_string(),
                ..Default::default()
            });

            w.sections.push(crate::store::RoutingSection {
                id: "sec_proxy".to_string(),
                enabled: true,
                label: "Streaming".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["sub_main".to_string()],
                active_selected_tag: "N1".to_string(),
                domains: vec!["example.org".to_string()],
                ports: vec!["443".to_string()],
                anycast_ip_overrides: vec!["1.1.1.1".to_string()],
                ..Default::default()
            });
            w.sections.push(crate::store::RoutingSection {
                id: "sec_desync".to_string(),
                enabled: true,
                label: "Desync".to_string(),
                connection_type: "desync".to_string(),
                outbound_source_refs: vec!["desync_src".to_string()],
                desync_preset: "gt3".to_string(),
                desync_mode: "multi_disorder".to_string(),
                ..Default::default()
            });
        }

        let mut cfg_secs = Map::new();
        cfg_secs.insert(
            "sub_main".to_string(),
            json!({
                ".type": "sub_source",
                ".name": "sub_main",
                "subscription_urls": ["https://secret.example/sub"]
            }),
        );
        cfg_secs.insert(
            "sec_proxy".to_string(),
            json!({
                ".type": "section",
                ".name": "sec_proxy",
                "label": "Streaming",
                "connection_type": "proxy",
                "selected_node": "N1",
                "outbound_tag": "N1",
                "proxy_string": "vless://secret@1.2.3.4:443",
                "wg_config": "[Interface]\nPrivateKey=abc",
                "awg_config": "[Interface]\nJc=4",
                "masque_config": "{\"private_key\":\"xyz\"}",
                "anycast_ip_overrides": ["1.1.1.1"]
            }),
        );

        let exp = snapshot_export(&state, &cfg_secs, Some("template")).await;
        assert_eq!(exp.get("success").and_then(Value::as_bool), Some(true));
        let prof = exp.get("profile").expect("profile");
        assert_eq!(prof.get("template").and_then(Value::as_bool), Some(true));
        assert_eq!(prof.get("scope").and_then(Value::as_str), Some("template"));
        assert_eq!(
            prof["store_data"]["settings"]["clash_api_secret"].as_str(),
            Some("")
        );
        assert_eq!(
            prof["store_data"]["settings"]["github_token"].as_str(),
            Some("")
        );
        assert_eq!(
            prof["store_data"]["settings"]["dns_servers"][0].as_str(),
            Some("https://1.1.1.1/dns-query")
        );

        let sources = prof["store_data"]["outbound_sources"]
            .as_array()
            .expect("outbound_sources");
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0]["id"].as_str(), Some("desync_src"));

        let secs = prof["store_data"]["sections"].as_array().expect("sections");
        assert_eq!(secs.len(), 2);
        assert_eq!(secs[0]["id"].as_str(), Some("sec_proxy"));
        assert_eq!(secs[0]["active_selected_tag"].as_str(), Some(""));
        assert_eq!(
            secs[0]["outbound_source_refs"].as_array().map(Vec::len),
            Some(0)
        );
        assert_eq!(secs[0]["anycast_ip_overrides"][0].as_str(), Some("1.1.1.1"));
        assert_eq!(secs[1]["desync_preset"].as_str(), Some("gt3"));
        assert_eq!(secs[1]["desync_mode"].as_str(), Some("multi_disorder"));

        assert!(prof["config_sections"].get("sub_main").is_none());
        let sec_json = &prof["config_sections"]["sec_proxy"];
        assert!(sec_json.get("selected_node").is_none());
        assert!(sec_json.get("outbound_tag").is_none());
        assert!(sec_json.get("proxy_string").is_none());
        assert!(sec_json.get("wg_config").is_none());
        assert!(sec_json.get("awg_config").is_none());
        assert!(sec_json.get("masque_config").is_none());
        assert_eq!(
            sec_json["anycast_ip_overrides"][0].as_str(),
            Some("1.1.1.1")
        );

        // Also test transfer code export in template mode
        let code_exp = snapshot_export(&state, &cfg_secs, Some("code:template")).await;
        assert_eq!(code_exp.get("success").and_then(Value::as_bool), Some(true));
        assert_eq!(
            code_exp.get("template").and_then(Value::as_bool),
            Some(true)
        );
        let code = code_exp["code"].as_str().expect("template transfer code");
        assert!(code.starts_with("tachyon://rs2/template/"));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn test_template_import_preserves_subscriptions_and_reports_needing_proxy() {
        let tmp_src =
            std::env::temp_dir().join(format!("tachyon_tmpl_imp_src_{}", std::process::id()));
        let tmp_dst =
            std::env::temp_dir().join(format!("tachyon_tmpl_imp_dst_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_src);
        let _ = std::fs::remove_dir_all(&tmp_dst);

        let src_state = make_test_state(&tmp_src);
        {
            let mut w = src_state.data.write().await;
            w.sections.clear();
            w.outbound_sources.clear();
            w.sections.push(crate::store::RoutingSection {
                id: "sec_existing".to_string(),
                enabled: true,
                label: "Existing Proxy".to_string(),
                connection_type: "proxy".to_string(),
                domains: vec!["updated.example".to_string()],
                ..Default::default()
            });
            w.sections.push(crate::store::RoutingSection {
                id: "sec_new_proxy".to_string(),
                enabled: true,
                label: "New Proxy Section".to_string(),
                connection_type: "proxy".to_string(),
                domains: vec!["new.example".to_string()],
                ..Default::default()
            });
            w.sections.push(crate::store::RoutingSection {
                id: "sec_direct".to_string(),
                enabled: true,
                label: "Direct".to_string(),
                connection_type: "direct".to_string(),
                ..Default::default()
            });
        }
        let code_exp = snapshot_export(&src_state, &Map::new(), Some("code:template")).await;
        let code = code_exp["code"].as_str().expect("code").to_string();

        let dst_state = make_test_state(&tmp_dst);
        {
            let mut w = dst_state.data.write().await;
            w.sections.clear();
            w.outbound_sources.clear();
            w.settings.clash_api_secret = "user-clash-secret".to_string();
            w.outbound_sources.push(crate::store::OutboundSource {
                id: "user_sub".to_string(),
                enabled: true,
                name: "User Sub".to_string(),
                source_type: "subscription".to_string(),
                subscription_urls: vec!["https://user.example/sub".to_string()],
                ..Default::default()
            });
            w.sections.push(crate::store::RoutingSection {
                id: "sec_existing".to_string(),
                enabled: true,
                label: "Existing Proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["user_sub".to_string()],
                active_selected_tag: "UserNode1".to_string(),
                ..Default::default()
            });
        }

        let outcome = snapshot_import(
            &dst_state,
            &Map::new(),
            Some(&format!("code-apply:replace:{code}")),
        )
        .await;
        match outcome {
            ImportOutcome::AppliedState { response, .. } => {
                assert_eq!(response["success"], true);
                assert_eq!(response["template"], true);
                assert_eq!(response["preserve_subscriptions"], true);
                let needing = response["sections_needing_proxy"]
                    .as_array()
                    .expect("sections_needing_proxy");
                assert_eq!(needing.len(), 1);
                assert_eq!(needing[0].as_str(), Some("New Proxy Section"));
            }
            ImportOutcome::ResponseOnly(v) => panic!("expected AppliedState, got {v}"),
        }

        let r = dst_state.data.read().await;
        assert_eq!(r.settings.clash_api_secret, "user-clash-secret");
        assert_eq!(r.outbound_sources.len(), 1);
        assert_eq!(r.outbound_sources[0].id, "user_sub");
        let s_existing = r
            .sections
            .iter()
            .find(|s| s.id == "sec_existing")
            .expect("sec_existing");
        assert_eq!(s_existing.active_selected_tag, "UserNode1");
        assert_eq!(
            s_existing.outbound_source_refs,
            vec!["user_sub".to_string()]
        );
        assert_eq!(s_existing.domains, vec!["updated.example".to_string()]);

        let _ = std::fs::remove_dir_all(&tmp_src);
        let _ = std::fs::remove_dir_all(&tmp_dst);
    }

    #[test]
    fn test_append_import_chunk_to_file_across_process_resets() {
        let dir = std::env::temp_dir().join(format!("tachyon_chunk_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let path = dir.join("tachyon-snapshot-import.json");
        let _ = crypto_gen::write_bytes_with_mode_if_changed(&path, b"", 0o600);

        let part1 = br#"{"format":"tachyon-profile-v1","#;
        let part2 = br#""name":"MultiChunk","#;
        let part3 = br#""version":1}"#;

        assert_eq!(
            append_import_chunk_to_file(&path, part1).unwrap(),
            part1.len()
        );
        if let Ok(mut guard) = import_buffer().lock() {
            guard.clear();
        }
        assert_eq!(
            append_import_chunk_to_file(&path, part2).unwrap(),
            part1.len() + part2.len()
        );
        if let Ok(mut guard) = import_buffer().lock() {
            guard.clear();
        }
        assert_eq!(
            append_import_chunk_to_file(&path, part3).unwrap(),
            part1.len() + part2.len() + part3.len()
        );

        let full = std::fs::read_to_string(&path).expect("read merged chunks");
        let parsed: Value = serde_json::from_str(&full).expect("valid merged json");
        assert_eq!(parsed["name"], "MultiChunk");
        assert_eq!(parsed["version"], 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleanup_stale_backup_temps_removes_only_tmp_files() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_bk_cleanup_{}_{}",
            std::process::id(),
            unix_now_secs()
        ));
        let comp_dir = backups_dir(&dir).join("tachyon-core");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&comp_dir).expect("mkdir");

        std::fs::write(comp_dir.join("binary"), b"valid-bin").expect("write bin");
        std::fs::write(comp_dir.join("meta.json"), b"{}").expect("write meta");
        std::fs::write(comp_dir.join("binary.tmp.1234"), b"stale1").expect("write tmp1");
        std::fs::write(comp_dir.join("binary.tmp.9999"), b"stale2").expect("write tmp2");

        let freed = cleanup_stale_backup_temps(&dir, "tachyon-core");
        assert_eq!(freed, 12);
        assert!(comp_dir.join("binary").is_file());
        assert!(comp_dir.join("meta.json").is_file());
        assert!(!comp_dir.join("binary.tmp.1234").exists());
        assert!(!comp_dir.join("binary.tmp.9999").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_snapshot_import_raw_v204_json_with_backslashes_and_unicode_escapes() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_snap_v204_json_{}_{}",
            std::process::id(),
            unix_now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let state = std::sync::Arc::new(
            AppState::load_or_create(dir.join("tachyon.yaml")).expect("load test state"),
        );
        let cur_secs = Map::new();

        let mut src = RouterStoreData::default();
        src.settings.dns_type = "doh".to_string();
        src.settings.dns_servers = vec!["https://dns.google/dns-query".to_string()];
        let raw_v204 = format!(
            r#"{{"format":"tachyon-profile-v1","engine":"tachyon-rs","version":"2.0.4","scope":"full","name":"\u041f\u0440\u0438\u0432\u0435\u0442 \"v2.0.4\"\nbackup","legacy_field":"ignored","store_data":{}}}"#,
            serde_json::to_string(&src).expect("serialize store")
        );
        assert!(raw_v204.contains('\\'));
        assert!(!looks_like_import_file_path(&raw_v204));

        let outcome =
            snapshot_import_with_options(&state, &cur_secs, Some(&raw_v204), Some(false)).await;
        let ImportOutcome::ResponseOnly(resp) = outcome else {
            panic!("expected ResponseOnly outcome");
        };
        assert_eq!(resp["success"], Value::Bool(true), "resp={resp}");
        let file = resp["file"].as_str().expect("file field").to_string();

        let listed = snapshot_list(&state);
        assert!(
            listed["snapshots"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["file"].as_str() == Some(file.as_str())),
            "imported v2.0.4 snapshot must appear in snapshot_list: {listed}"
        );

        let (restored_prof, _) = snapshot_restore(&state, &file)
            .await
            .expect("restore imported v2.0.4 snapshot");
        assert!(restored_prof.name.contains("Привет"));
        assert_eq!(state.data.read().await.settings.dns_type, "doh");
        assert_eq!(
            state.data.read().await.settings.dns_servers,
            vec!["https://dns.google/dns-query".to_string()]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_snapshot_import_raw_yaml_profile() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_snap_yaml_{}_{}",
            std::process::id(),
            unix_now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let state = std::sync::Arc::new(
            AppState::load_or_create(dir.join("tachyon.yaml")).expect("load test state"),
        );
        let cur_secs = Map::new();

        let mut src = RouterStoreData::default();
        src.settings.dns_type = "dot".to_string();
        src.settings.dns_servers = vec!["tls://dns.quad9.net".to_string()];
        let prof_val = json!({
            "format": "tachyon-profile-v1",
            "engine": "tachyon-rs",
            "version": "2.0.5",
            "scope": "full",
            "name": "yaml-profile",
            "store_data": src,
        });
        let raw_yaml = crate::yaml_codec::to_yaml_string(&prof_val);
        assert!(!looks_like_import_file_path(&raw_yaml));

        let outcome =
            snapshot_import_with_options(&state, &cur_secs, Some(&raw_yaml), Some(false)).await;
        let ImportOutcome::ResponseOnly(resp) = outcome else {
            panic!("expected ResponseOnly outcome");
        };
        assert_eq!(resp["success"], Value::Bool(true), "resp={resp}");
        let file = resp["file"].as_str().expect("file field").to_string();

        let listed = snapshot_list(&state);
        assert!(
            listed["snapshots"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["file"].as_str() == Some(file.as_str())),
            "imported YAML snapshot must appear in snapshot_list: {listed}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
