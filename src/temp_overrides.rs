//! Temporary section routing overrides with bounded TTL, tmpfs persistence,
//! kill-switch safety checks, monotonic epoch race guards, and deterministic
//! revert to prior manual selection or native priority/balancer policy.
//!
//! Purely optional over native selector APIs and compiled only in Full edition
//! (`#[cfg(feature = "monitoring-full")]`). Never dirties persistent flash
//! (`RouterStoreData` / `tachyon.json`) for temporary switches.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::store::{AppState, RouterStoreData, RoutingSection, runtime_state_dir, unix_now_secs};

pub const TEMP_OVERRIDES_FILENAME: &str = "temp_overrides.json";
pub const MIN_OVERRIDE_TTL_SECS: u64 = 60;
pub const MAX_OVERRIDE_TTL_SECS: u64 = 86_400;
pub const DEFAULT_OVERRIDE_TTL_SECS: u64 = 900;

#[derive(Default)]
struct OverridesCoordState {
    next_epoch: u64,
    section_epochs: HashMap<(PathBuf, String), u64>,
}

impl OverridesCoordState {
    fn key(dir: &Path, section_id: &str) -> (PathBuf, String) {
        (dir.to_path_buf(), section_id.trim().to_string())
    }

    fn bump_epoch(&mut self, dir: &Path, section_id: &str) -> u64 {
        self.next_epoch = self.next_epoch.wrapping_add(1).max(1);
        let k = Self::key(dir, section_id);
        self.section_epochs.insert(k, self.next_epoch);
        self.next_epoch
    }

    fn current_epoch(&self, dir: &Path, section_id: &str) -> u64 {
        self.section_epochs
            .get(&Self::key(dir, section_id))
            .copied()
            .unwrap_or(0)
    }
}

static OVERRIDES_FILE_LOCK: OnceLock<Mutex<OverridesCoordState>> = OnceLock::new();

fn with_overrides_coord_lock<T>(f: impl FnOnce(&mut OverridesCoordState) -> T) -> T {
    let mtx = OVERRIDES_FILE_LOCK.get_or_init(|| Mutex::new(OverridesCoordState::default()));
    let mut guard = mtx.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    f(&mut guard)
}

fn is_epoch_current(dir: &Path, section_id: &str, expected_epoch: u64) -> bool {
    with_overrides_coord_lock(|coord| coord.current_epoch(dir, section_id) == expected_epoch)
}

/// Strictly parse optional JSON `ttl_secs`: missing/null defaults to 900s,
/// while malformed/non-u64 values are rejected instead of silently defaulting.
pub fn parse_ttl_secs_json(val: Option<&Value>) -> Result<u64, String> {
    match val {
        None | Some(Value::Null) => Ok(DEFAULT_OVERRIDE_TTL_SECS),
        Some(v) => v
            .as_u64()
            .ok_or_else(|| "invalid ttl_secs: expected positive integer seconds".to_string()),
    }
}

/// Strictly parse optional CLI string `ttl_secs`: empty/missing defaults to 900s,
/// while non-integer arguments return an explicit error.
pub fn parse_ttl_secs_arg(arg: Option<&str>) -> Result<u64, String> {
    match arg.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(DEFAULT_OVERRIDE_TTL_SECS),
        Some(s) => s
            .parse::<u64>()
            .map_err(|_| "invalid ttl_secs: expected positive integer seconds".to_string()),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TempOverrideEntry {
    pub section_id: String,
    pub target_tag: String,
    /// Prior `active_selected_tag` before the override (`""` means native priority/balancer mode).
    pub revert_tag: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub ttl_secs: u64,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TempOverrideStore {
    pub version: u32,
    pub entries: Vec<TempOverrideEntry>,
}

impl Default for TempOverrideStore {
    fn default() -> Self {
        Self {
            version: 1,
            entries: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TempOverrideView {
    pub section_id: String,
    pub section_label: String,
    pub target_tag: String,
    pub revert_tag: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub remaining_secs: i64,
    pub ttl_secs: u64,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SweepAction {
    Reverted {
        section_id: String,
        expired_target: String,
        revert_tag: String,
        original_revert: String,
        reason: String,
    },
    PrunedStale {
        section_id: String,
        expired_target: String,
        reason: &'static str,
    },
}

pub fn temp_overrides_path_in(dir: &Path) -> PathBuf {
    dir.join(TEMP_OVERRIDES_FILENAME)
}

/// Resolve the runtime state directory for `temp_overrides.json` / tmpfs selectors.
/// In `#[cfg(not(test))]`, this is `runtime_state_dir()`; in `#[cfg(test)]`, each
/// `AppState` receives its own directory alongside its store path so parallel unit
/// tests calling `CoreManager` never cross-prune each other's temporary overrides.
pub fn temp_overrides_dir_for_state(state: &AppState) -> PathBuf {
    #[cfg(test)]
    {
        if let Some(parent) = state.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            let dir = parent.join("rt_overrides");
            let _ = std::fs::create_dir_all(&dir);
            return dir;
        }
    }
    #[cfg(not(test))]
    let _ = state;
    runtime_state_dir()
}

pub fn temp_overrides_path_for_state(state: &AppState) -> PathBuf {
    temp_overrides_path_in(&temp_overrides_dir_for_state(state))
}

pub fn load_from_path(path: &Path) -> TempOverrideStore {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return TempOverrideStore::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_to_path(path: &Path, reg: &TempOverrideStore) -> anyhow::Result<()> {
    if reg.entries.is_empty() {
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = crate::crypto_gen::write_json_if_changed(path, reg)?;
    Ok(())
}

fn is_overridable_proxy_section(sec: &RoutingSection) -> bool {
    let act = sec.action.trim().to_ascii_lowercase();
    let conn = sec.connection_type.trim().to_ascii_lowercase();
    !matches!(
        act.as_str(),
        "direct" | "bypass" | "block" | "reject" | "dns" | "hosts" | "desync" | "interface"
    ) && !matches!(
        conn.as_str(),
        "direct" | "bypass" | "block" | "reject" | "dns" | "hosts" | "desync"
    )
}

pub fn is_direct_target_forbidden(
    store: &RouterStoreData,
    sec: &RoutingSection,
    target_tag: &str,
) -> bool {
    let tag_lower = target_tag.trim().to_ascii_lowercase();
    if tag_lower != "direct" && !tag_lower.ends_with("-direct") {
        return false;
    }
    let global_veto =
        store.settings.tun_kill_switch && crate::net_stack::direct_fallback_veto(store).is_some();
    global_veto || crate::store::is_fail_closed_section(sec)
}

/// Validate a temporary override request against section existence, selector capability,
/// target membership, TTL bounds, and `tun_kill_switch` / fail-closed safety invariants.
/// Returns the canonical matched outbound tag inside the section selector.
pub fn validate_override_request_canonical(
    store: &RouterStoreData,
    section_id: &str,
    target_tag: &str,
    ttl_secs: u64,
) -> Result<String, String> {
    let sec_id = section_id.trim();
    if sec_id.is_empty() {
        return Err("section_id is required".to_string());
    }
    let Some(sec) = store.sections.iter().find(|s| s.id == sec_id) else {
        return Err(format!("section '{sec_id}' not found"));
    };
    if !sec.enabled {
        return Err(format!("section '{sec_id}' is disabled"));
    }
    let tag = target_tag.trim();
    if tag.is_empty() {
        return Err("target_tag is required".to_string());
    }
    if !(MIN_OVERRIDE_TTL_SECS..=MAX_OVERRIDE_TTL_SECS).contains(&ttl_secs) {
        return Err(format!(
            "ttl_secs must be between {MIN_OVERRIDE_TTL_SECS} and {MAX_OVERRIDE_TTL_SECS}"
        ));
    }
    if is_direct_target_forbidden(store, sec, tag) {
        return Err(
            "kill_switch_veto: temporary direct override is forbidden under TUN kill-switch or fail-closed section"
                .to_string(),
        );
    }
    if !is_overridable_proxy_section(sec) {
        return Err(format!(
            "section '{sec_id}' mode '{}' does not support temporary selector overrides",
            sec.action
        ));
    }
    let Some((members, _)) =
        crate::config_gen::resolve_section_selector_members_and_default(store, sec_id)
    else {
        return Err(format!(
            "section '{sec_id}' has no selectable outbound group"
        ));
    };
    crate::config_gen::find_matching_outbound_tag(&members, tag)
        .ok_or_else(|| format!("target_tag '{tag}' is not available in section '{sec_id}'"))
}

#[cfg(test)]
pub fn validate_override_request(
    store: &RouterStoreData,
    section_id: &str,
    target_tag: &str,
    ttl_secs: u64,
) -> Result<(), String> {
    validate_override_request_canonical(store, section_id, target_tag, ttl_secs).map(|_| ())
}

/// Insert or refresh a temporary override entry for `section_id`, preserving
/// the original `revert_tag` if an entry for the same section already existed.
pub fn upsert_entry(
    reg: &mut TempOverrideStore,
    section_id: &str,
    target_tag: &str,
    current_active_tag: &str,
    ttl_secs: u64,
    reason: &str,
    now: i64,
) -> TempOverrideEntry {
    let sec_id = section_id.trim().to_string();
    let tag = target_tag.trim().to_string();
    let reason_clean = reason.trim().chars().take(120).collect::<String>();
    let revert_tag = if let Some(existing) = reg.entries.iter().find(|e| e.section_id == sec_id) {
        existing.revert_tag.clone()
    } else {
        current_active_tag.trim().to_string()
    };
    reg.entries.retain(|e| e.section_id != sec_id);
    let expires_at = now.saturating_add(ttl_secs as i64);
    let entry = TempOverrideEntry {
        section_id: sec_id,
        target_tag: tag,
        revert_tag,
        created_at: now,
        expires_at,
        ttl_secs,
        reason: reason_clean,
    };
    reg.entries.push(entry.clone());
    entry
}

/// Remove any active temporary override entry for `section_id` without reverting
/// (used when the user explicitly selects a permanent node manually) and bump the
/// monotonic section epoch so any concurrent in-flight revert aborts safely.
pub fn cancel_override_for_section_in(dir: &Path, section_id: &str) -> Option<TempOverrideEntry> {
    let sec_id = section_id.trim();
    if sec_id.is_empty() {
        return None;
    }
    let path = temp_overrides_path_in(dir);
    with_overrides_coord_lock(|coord| {
        coord.bump_epoch(dir, sec_id);
        if !path.exists() {
            return None;
        }
        let mut reg = load_from_path(&path);
        let idx = reg.entries.iter().position(|e| e.section_id == sec_id)?;
        let removed = reg.entries.remove(idx);
        let _ = save_to_path(&path, &reg);
        Some(removed)
    })
}

pub fn cancel_override_for_state(state: &AppState, section_id: &str) -> Option<TempOverrideEntry> {
    cancel_override_for_section_in(&temp_overrides_dir_for_state(state), section_id)
}

fn sanitize_revert_tag(
    store: &RouterStoreData,
    sec: &RoutingSection,
    members: &[String],
    raw_revert: &str,
) -> String {
    let trimmed = raw_revert.trim();
    if trimmed.is_empty() || is_direct_target_forbidden(store, sec, trimmed) {
        return String::new();
    }
    crate::config_gen::find_matching_outbound_tag(members, trimmed).unwrap_or_default()
}

/// Remove and collect expired or stale-config override entries from `reg`.
pub fn collect_expired_and_stale(
    reg: &mut TempOverrideStore,
    store: &RouterStoreData,
    now: i64,
) -> Vec<SweepAction> {
    let mut actions = Vec::new();
    let mut retained = Vec::with_capacity(reg.entries.len());

    for mut entry in reg.entries.drain(..) {
        let Some(sec) = store.sections.iter().find(|s| s.id == entry.section_id) else {
            actions.push(SweepAction::PrunedStale {
                section_id: entry.section_id,
                expired_target: entry.target_tag,
                reason: "section_removed",
            });
            continue;
        };
        if !sec.enabled {
            actions.push(SweepAction::PrunedStale {
                section_id: entry.section_id,
                expired_target: entry.target_tag,
                reason: "section_disabled",
            });
            continue;
        }
        if !is_overridable_proxy_section(sec) {
            actions.push(SweepAction::PrunedStale {
                section_id: entry.section_id,
                expired_target: entry.target_tag,
                reason: "section_mode_changed",
            });
            continue;
        }
        let Some((members, _)) = crate::config_gen::resolve_section_selector_members_and_default(
            store,
            &entry.section_id,
        ) else {
            actions.push(SweepAction::PrunedStale {
                section_id: entry.section_id,
                expired_target: entry.target_tag,
                reason: "section_mode_changed",
            });
            continue;
        };

        let safe_revert = sanitize_revert_tag(store, sec, &members, &entry.revert_tag);
        let original_revert = entry.revert_tag.trim().to_string();

        if is_direct_target_forbidden(store, sec, &entry.target_tag) {
            actions.push(SweepAction::Reverted {
                section_id: entry.section_id,
                expired_target: entry.target_tag,
                revert_tag: safe_revert,
                original_revert,
                reason: "kill_switch_enforced".to_string(),
            });
            continue;
        }

        let Some(matched_target) =
            crate::config_gen::find_matching_outbound_tag(&members, &entry.target_tag)
        else {
            actions.push(SweepAction::Reverted {
                section_id: entry.section_id,
                expired_target: entry.target_tag,
                revert_tag: safe_revert,
                original_revert,
                reason: "target_node_removed".to_string(),
            });
            continue;
        };

        if now >= entry.expires_at {
            actions.push(SweepAction::Reverted {
                section_id: entry.section_id,
                expired_target: matched_target,
                revert_tag: safe_revert,
                original_revert,
                reason: "ttl_expired".to_string(),
            });
            continue;
        }

        entry.target_tag = matched_target;
        retained.push(entry);
    }

    reg.entries = retained;
    actions
}

/// Resolve the compiled native selector default tag for `section_id` when
/// `active_selected_tag` is empty (native priority / primary balancer / first node),
/// skipping any outbound forbidden under kill-switch or fail-closed policy.
pub fn resolve_native_fallback_tag(store: &RouterStoreData, section_id: &str) -> Option<String> {
    let sec = store
        .sections
        .iter()
        .find(|s| s.id == section_id && s.enabled)?;
    let (members, def) =
        crate::config_gen::resolve_section_selector_members_and_default(store, section_id)?;
    let is_allowed = |tag: &str| {
        let t = tag.trim();
        !t.is_empty() && !is_direct_target_forbidden(store, sec, t)
    };
    if is_allowed(&def) {
        return Some(def);
    }
    members.into_iter().find(|m| is_allowed(m))
}

pub fn update_selector_state_in(dir: &Path, section_id: &str, revert_tag: &str) {
    let sel_path = dir.join("selector_state.json");
    let mut map: HashMap<String, String> = std::fs::read_to_string(&sel_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let sel_key = format!("sel-{section_id}");
    if revert_tag.trim().is_empty() {
        map.remove(&sel_key);
        map.remove(section_id);
        map.remove(&format!("{section_id}-out"));
    } else {
        map.insert(sel_key, revert_tag.to_string());
        map.remove(section_id);
        map.remove(&format!("{section_id}-out"));
    }
    if map.is_empty() {
        if sel_path.exists() {
            let _ = std::fs::remove_file(&sel_path);
        }
    } else {
        let _ = crate::crypto_gen::write_json_if_changed(sel_path, &map);
    }
}

fn clean_selector_state_if_matches(dir: &Path, section_id: &str, stale_tag: &str) {
    let sel_path = dir.join("selector_state.json");
    let Ok(raw) = std::fs::read_to_string(&sel_path) else {
        return;
    };
    let Ok(mut map) = serde_json::from_str::<HashMap<String, String>>(&raw) else {
        return;
    };
    let sel_key = format!("sel-{section_id}");
    let mut dirty = false;
    for key in [sel_key.as_str(), section_id] {
        if map.get(key).is_some_and(|v| v == stale_tag) {
            map.remove(key);
            dirty = true;
        }
    }
    if dirty {
        if map.is_empty() {
            let _ = std::fs::remove_file(&sel_path);
        } else {
            let _ = crate::crypto_gen::write_json_if_changed(sel_path, &map);
        }
    }
}

/// Reconcile persisted temporary overrides against `store` and `selector_state.json`
/// before restoring selectors on daemon or core startup. Returns true if `store` was mutated.
pub fn reconcile_store_before_restore_in(
    dir: &Path,
    store: &mut RouterStoreData,
    now: i64,
) -> (bool, Vec<SweepAction>) {
    let path = temp_overrides_path_in(dir);
    with_overrides_coord_lock(|coord| {
        if !path.exists() {
            return (false, Vec::new());
        }
        let mut reg = load_from_path(&path);
        let before_entries = reg.entries.clone();
        let actions = collect_expired_and_stale(&mut reg, store, now);
        if actions.is_empty() && reg.entries == before_entries {
            return (false, actions);
        }
        let mut store_changed = false;
        for act in &actions {
            match act {
                SweepAction::Reverted {
                    section_id,
                    expired_target,
                    revert_tag,
                    original_revert,
                    ..
                } => {
                    coord.bump_epoch(dir, section_id);
                    if let Some(sec) = store.sections.iter_mut().find(|s| s.id == *section_id)
                        && (sec.active_selected_tag == *expired_target
                            || (!original_revert.is_empty()
                                && sec.active_selected_tag.trim() == original_revert.as_str())
                            || (!revert_tag.is_empty() && sec.active_selected_tag.is_empty()))
                        && sec.active_selected_tag != *revert_tag
                    {
                        sec.active_selected_tag = revert_tag.clone();
                        store_changed = true;
                    }
                    update_selector_state_in(dir, section_id, revert_tag);
                }
                SweepAction::PrunedStale {
                    section_id,
                    expired_target,
                    ..
                } => {
                    coord.bump_epoch(dir, section_id);
                    if let Some(sec) = store.sections.iter_mut().find(|s| s.id == *section_id)
                        && sec.active_selected_tag == *expired_target
                    {
                        sec.active_selected_tag.clear();
                        store_changed = true;
                    }
                    clean_selector_state_if_matches(dir, section_id, expired_target);
                }
            }
        }
        let _ = save_to_path(&path, &reg);
        (store_changed, actions)
    })
}

/// Return active (non-expired, valid) `(section_id, target_tag)` overrides for restoring
/// Clash selectors after core start/reload without writing temporary tags into flash store.
pub fn active_selector_overrides_in(
    dir: &Path,
    store: &RouterStoreData,
    now: i64,
) -> Vec<(String, String)> {
    let path = temp_overrides_path_in(dir);
    let reg = with_overrides_coord_lock(|_| {
        if !path.exists() {
            TempOverrideStore::default()
        } else {
            load_from_path(&path)
        }
    });
    if reg.entries.is_empty() {
        return Vec::new();
    }
    reg.entries
        .into_iter()
        .filter(|e| e.expires_at > now)
        .filter_map(|e| {
            let sec = store.sections.iter().find(|s| s.id == e.section_id)?;
            if !sec.enabled
                || !is_overridable_proxy_section(sec)
                || is_direct_target_forbidden(store, sec, &e.target_tag)
            {
                return None;
            }
            let (members, _) = crate::config_gen::resolve_section_selector_members_and_default(
                store,
                &e.section_id,
            )?;
            let matched = crate::config_gen::find_matching_outbound_tag(&members, &e.target_tag)?;
            Some((e.section_id, matched))
        })
        .collect()
}

/// Check whether `runtime_now` observed from Clash `GET /proxies` belongs to an active
/// temporary override on `section_id`. If `runtime_now` differs from `entry.target_tag`,
/// an external manual switch (e.g. via YACD) occurred, so cancel the override and return `false`
/// so `adopt_runtime_selector_state` can persist the manual selection.
/// Reconcile active temporary overrides against Clash `GET /proxies` runtime state:
/// returns `true` for sections whose Clash `now` still matches an active override,
/// or cancels any override where Clash `now` was switched externally (e.g. via YACD).
pub fn check_or_cancel_runtime_override_in(
    dir: &Path,
    section_id: &str,
    runtime_now: &str,
    now: i64,
) -> bool {
    let path = temp_overrides_path_in(dir);
    let sec_id = section_id.trim();
    with_overrides_coord_lock(|coord| {
        if !path.exists() {
            return false;
        }
        let mut reg = load_from_path(&path);
        let Some(pos) = reg
            .entries
            .iter()
            .position(|e| e.section_id == sec_id && e.expires_at > now)
        else {
            return false;
        };
        let target = reg.entries[pos].target_tag.as_str();
        let exact_or_canon = target == runtime_now
            || (!crate::config_gen::strip_dynamic_server_telemetry(target).is_empty()
                && crate::config_gen::strip_dynamic_server_telemetry(target).eq_ignore_ascii_case(
                    &crate::config_gen::strip_dynamic_server_telemetry(runtime_now),
                ));
        if exact_or_canon {
            return true;
        }
        coord.bump_epoch(dir, sec_id);
        reg.entries.remove(pos);
        let _ = save_to_path(&path, &reg);
        false
    })
}

/// Also check active overrides whose runtime `now` equals the flash baseline (e.g. user
/// manually switched back to baseline via YACD) so `adopt_runtime_selector_state` doesn't miss them.
pub fn cancel_overridden_sections_diverged_from_runtime_in(
    dir: &Path,
    proxies_resp: &Value,
    now: i64,
) -> Vec<String> {
    let path = temp_overrides_path_in(dir);
    let Some(proxies_obj) = proxies_resp.get("proxies").and_then(Value::as_object) else {
        return Vec::new();
    };
    let active_ids: Vec<String> = with_overrides_coord_lock(|_| {
        if !path.exists() {
            return Vec::new();
        }
        load_from_path(&path)
            .entries
            .into_iter()
            .filter(|e| e.expires_at > now)
            .map(|e| e.section_id)
            .collect()
    });
    let mut canceled = Vec::new();
    for sec_id in active_ids {
        let sel_name = format!("sel-{sec_id}");
        let runtime_now = proxies_obj
            .get(&sel_name)
            .or_else(|| proxies_obj.get(&sec_id))
            .and_then(|v| v.get("now"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(now_tag) = runtime_now
            && !check_or_cancel_runtime_override_in(dir, &sec_id, now_tag, now)
        {
            canceled.push(sec_id);
        }
    }
    canceled
}

pub fn list_views_in(dir: &Path, store: &RouterStoreData, now: i64) -> Vec<TempOverrideView> {
    let path = temp_overrides_path_in(dir);
    let reg = with_overrides_coord_lock(|_| {
        if !path.exists() {
            TempOverrideStore::default()
        } else {
            load_from_path(&path)
        }
    });
    if reg.entries.is_empty() {
        return Vec::new();
    }
    reg.entries
        .into_iter()
        .filter(|e| e.expires_at > now)
        .filter_map(|e| {
            let sec = store.sections.iter().find(|s| s.id == e.section_id)?;
            if !sec.enabled
                || !is_overridable_proxy_section(sec)
                || is_direct_target_forbidden(store, sec, &e.target_tag)
            {
                return None;
            }
            let (members, _) = crate::config_gen::resolve_section_selector_members_and_default(
                store,
                &e.section_id,
            )?;
            let matched_target =
                crate::config_gen::find_matching_outbound_tag(&members, &e.target_tag)?;
            let section_label = if sec.label.trim().is_empty() {
                sec.id.clone()
            } else {
                sec.label.clone()
            };
            Some(TempOverrideView {
                section_id: e.section_id,
                section_label,
                target_tag: matched_target,
                revert_tag: e.revert_tag,
                created_at: e.created_at,
                expires_at: e.expires_at,
                remaining_secs: (e.expires_at - now).max(0),
                ttl_secs: e.ttl_secs,
                reason: e.reason,
            })
        })
        .collect()
}

pub async fn list_active_overrides_in(dir: &Path, state: &AppState) -> Vec<TempOverrideView> {
    let path = temp_overrides_path_in(dir);
    let has_entries =
        with_overrides_coord_lock(|_| path.exists() && !load_from_path(&path).entries.is_empty());
    if !has_entries {
        return Vec::new();
    }
    let now = unix_now_secs();
    let store = state.data.read().await;
    list_views_in(dir, &store, now)
}

pub async fn list_active_overrides(state: &AppState) -> Vec<TempOverrideView> {
    let dir = temp_overrides_dir_for_state(state);
    list_active_overrides_in(&dir, state).await
}

/// Apply a temporary selector override on `section_id` for `ttl_secs` seconds without
/// modifying persistent `tachyon.json` flash storage.
pub async fn set_temp_override_in(
    core: &crate::core_mgr::CoreManager,
    dir: &Path,
    section_id: &str,
    target_tag: &str,
    ttl_secs: u64,
    reason: &str,
) -> anyhow::Result<TempOverrideView> {
    Box::pin(async move {
        let _op_guard = core.selector_op_lock.lock().await;
        let now = unix_now_secs();
        let path = temp_overrides_path_in(dir);

        let (entry, previous_entry, op_epoch, section_label) = {
            let store = core.state.data.read().await;
            let matched_target =
                validate_override_request_canonical(&store, section_id, target_tag, ttl_secs)
                    .map_err(anyhow::Error::msg)?;
            let sec_id = section_id.trim();
            let sec = store
                .sections
                .iter()
                .find(|s| s.id == sec_id)
                .ok_or_else(|| anyhow::anyhow!("section not found"))?;
            let label = if sec.label.trim().is_empty() {
                sec.id.clone()
            } else {
                sec.label.clone()
            };
            let current_active = sec.active_selected_tag.as_str();
            let (entry, previous_entry, op_epoch) = with_overrides_coord_lock(
                |coord| -> anyhow::Result<(TempOverrideEntry, Option<TempOverrideEntry>, u64)> {
                    let mut reg = load_from_path(&path);
                    let prior_for_sec =
                        reg.entries.iter().find(|e| e.section_id == sec_id).cloned();
                    // Check validity strictly for `sec_id` only; never silently discard other
                    // sections' expired/stale overrides without running revert sweeps for them.
                    let prior_still_active = prior_for_sec.as_ref().is_some_and(|e| {
                        let mut single = TempOverrideStore {
                            version: reg.version,
                            entries: vec![e.clone()],
                        };
                        collect_expired_and_stale(&mut single, &store, now).is_empty()
                            && single.entries.len() == 1
                    });
                    let previous_entry = if prior_still_active {
                        prior_for_sec.clone()
                    } else {
                        None
                    };
                    let baseline_active = if let Some(prev) = &previous_entry {
                        prev.revert_tag.as_str()
                    } else if let Some(stale_prev) = &prior_for_sec
                        && current_active.trim() == stale_prev.target_tag.trim()
                    {
                        stale_prev.revert_tag.as_str()
                    } else {
                        current_active
                    };
                    let entry = upsert_entry(
                        &mut reg,
                        sec_id,
                        &matched_target,
                        baseline_active,
                        ttl_secs,
                        reason,
                        now,
                    );
                    save_to_path(&path, &reg)?;
                    let op_epoch = coord.bump_epoch(dir, sec_id);
                    Ok((entry, previous_entry, op_epoch))
                },
            )?;
            (entry, previous_entry, op_epoch, label)
        };

        let core_running = { core.state.live.read().await.core_running };
        let push_res =
            Box::pin(core.push_clash_selector_tag(&entry.section_id, &entry.target_tag)).await;
        let push_failed = match push_res {
            Err(err) => Some(err),
            Ok(false) if core_running => Some(anyhow::anyhow!(
                "Failed to switch Clash selector 'sel-{}' to '{}'",
                entry.section_id,
                entry.target_tag
            )),
            Ok(_) => None,
        };

        if let Some(err) = push_failed {
            // Roll back only if no newer mutation superseded this epoch; preserve any valid prior active entry!
            with_overrides_coord_lock(|coord| {
                if coord.current_epoch(dir, &entry.section_id) != op_epoch {
                    return;
                }
                let mut cur_reg = load_from_path(&path);
                cur_reg.entries.retain(|e| e.section_id != entry.section_id);
                if let Some(prev) = previous_entry {
                    cur_reg.entries.push(prev);
                }
                coord.bump_epoch(dir, &entry.section_id);
                let _ = save_to_path(&path, &cur_reg);
            });
            return Err(err);
        }

        if !is_epoch_current(dir, &entry.section_id, op_epoch) {
            anyhow::bail!("temporary override was superseded by a concurrent selector update");
        }

        update_selector_state_in(dir, &entry.section_id, &entry.target_tag);
        crate::ubus_bridge::invalidate_clash_proxies_mem_cache();

        {
            let mut live = core.state.live.write().await;
            live.push_event(
                "info",
                "temp_override",
                &format!(
                    "Временное переключение секции '{}': {} на {}с (возврат -> {})",
                    section_label,
                    entry.target_tag,
                    entry.ttl_secs,
                    if entry.revert_tag.is_empty() {
                        "Авто (приоритет)"
                    } else {
                        entry.revert_tag.as_str()
                    }
                ),
            );
        }

        Ok(TempOverrideView {
            section_id: entry.section_id,
            section_label,
            target_tag: entry.target_tag,
            revert_tag: entry.revert_tag,
            created_at: entry.created_at,
            expires_at: entry.expires_at,
            remaining_secs: (entry.expires_at - now).max(0),
            ttl_secs: entry.ttl_secs,
            reason: entry.reason,
        })
    })
    .await
}

pub async fn set_temp_override(
    core: &crate::core_mgr::CoreManager,
    section_id: &str,
    target_tag: &str,
    ttl_secs: u64,
    reason: &str,
) -> anyhow::Result<TempOverrideView> {
    let dir = temp_overrides_dir_for_state(&core.state);
    set_temp_override_in(core, &dir, section_id, target_tag, ttl_secs, reason).await
}

#[allow(clippy::too_many_arguments)]
async fn apply_revert_action_locked_in(
    core: &crate::core_mgr::CoreManager,
    dir: &Path,
    section_id: &str,
    raw_revert_tag: &str,
    original_revert_tag: &str,
    event_reason: &str,
    expected_active: Option<&str>,
    expected_epoch: u64,
) -> anyhow::Result<Option<String>> {
    Box::pin(async move {
        if !is_epoch_current(dir, section_id, expected_epoch) {
            return Ok(None);
        }

        let (store_snap_opt, safe_revert, needs_store_clear): (
            Option<Box<RouterStoreData>>,
            String,
            bool,
        ) = {
            let store = core.state.data.read().await;
            let Some(sec) = store
                .sections
                .iter()
                .find(|s| s.id == section_id && s.enabled)
            else {
                return Ok(None);
            };
            let Some((members, _)) =
                crate::config_gen::resolve_section_selector_members_and_default(&store, section_id)
            else {
                return Ok(None);
            };
            let safe_revert = sanitize_revert_tag(&store, sec, &members, raw_revert_tag);

            let cur_active = sec.active_selected_tag.trim();
            let orig_trimmed = original_revert_tag.trim();
            let active_matches_override_or_baseline = cur_active.is_empty()
                || cur_active == safe_revert
                || (!orig_trimmed.is_empty() && cur_active == orig_trimmed)
                || expected_active.is_some_and(|exp| cur_active == exp.trim());
            if !active_matches_override_or_baseline {
                // A manual selection already updated RouterStoreData; never overwrite it!
                return Ok(None);
            }

            let needs_store_clear = cur_active != safe_revert;
            let snap = if safe_revert.is_empty() {
                Some(Box::new(store.clone()))
            } else {
                None
            };
            (snap, safe_revert, needs_store_clear)
        };

        let effective_clash_tag = if !safe_revert.is_empty() {
            safe_revert.clone()
        } else if let Some(store_snap) = store_snap_opt {
            let sec_owned = section_id.to_string();
            tokio::task::spawn_blocking(move || {
                resolve_native_fallback_tag(&store_snap, &sec_owned)
            })
            .await
            .ok()
            .flatten()
            .unwrap_or_default()
        } else {
            String::new()
        };

        if !is_epoch_current(dir, section_id, expected_epoch) {
            return Ok(None);
        }

        if needs_store_clear {
            let mut candidate = Box::new(core.state.data.read().await.clone());
            if let Some(sec) = candidate.sections.iter_mut().find(|s| s.id == section_id) {
                sec.active_selected_tag = safe_revert.clone();
                let _ = crate::transaction::commit_transaction(&core.state, *candidate).await;
            }
        }

        update_selector_state_in(dir, section_id, &safe_revert);
        if !effective_clash_tag.is_empty() {
            let _ = Box::pin(core.push_clash_selector_tag(section_id, &effective_clash_tag)).await;
        }
        crate::ubus_bridge::invalidate_clash_proxies_mem_cache();

        {
            let cur = core.state.data.read().await;
            crate::ubus_bridge::sync_from_store_to_json_and_cache(&cur);
        }

        let label = if effective_clash_tag.is_empty() {
            "auto".to_string()
        } else {
            effective_clash_tag
        };
        {
            let mut live = core.state.live.write().await;
            live.push_event(
                "info",
                "temp_override",
                &format!("Секция '{section_id}' возвращена на '{label}' ({event_reason})"),
            );
        }
        Ok(Some(label))
    })
    .await
}

/// Immediately revert and clear an active temporary override for `section_id`.
pub async fn clear_and_revert_temp_override_in(
    core: &crate::core_mgr::CoreManager,
    dir: &Path,
    section_id: &str,
) -> anyhow::Result<Option<String>> {
    Box::pin(async move {
        let _op_guard = core.selector_op_lock.lock().await;
        let sec_id = section_id.trim();
        let path = temp_overrides_path_in(dir);
        let popped = with_overrides_coord_lock(
            |coord| -> anyhow::Result<Option<(TempOverrideEntry, u64)>> {
                if !path.exists() {
                    return Ok(None);
                }
                let mut reg = load_from_path(&path);
                let Some(idx) = reg.entries.iter().position(|e| e.section_id == sec_id) else {
                    return Ok(None);
                };
                let removed = reg.entries.remove(idx);
                save_to_path(&path, &reg)?;
                let epoch = coord.bump_epoch(dir, sec_id);
                Ok(Some((removed, epoch)))
            },
        )?;
        let Some((removed, revert_epoch)) = popped else {
            return Ok(None);
        };

        apply_revert_action_locked_in(
            core,
            dir,
            sec_id,
            &removed.revert_tag,
            &removed.revert_tag,
            "manual_clear",
            Some(&removed.target_tag),
            revert_epoch,
        )
        .await
    })
    .await
}

pub async fn clear_and_revert_temp_override(
    core: &crate::core_mgr::CoreManager,
    section_id: &str,
) -> anyhow::Result<Option<String>> {
    let dir = temp_overrides_dir_for_state(&core.state);
    clear_and_revert_temp_override_in(core, &dir, section_id).await
}

/// Sweep expired/stale temporary overrides from watchdog tick or config apply and revert expired sections.
pub async fn process_watchdog_sweep_in(
    core: &crate::core_mgr::CoreManager,
    dir: &Path,
    now: i64,
) -> usize {
    Box::pin(async move {
        let path = temp_overrides_path_in(dir);
        let has_entries = with_overrides_coord_lock(|_| {
            if !path.exists() {
                return false;
            }
            let reg = load_from_path(&path);
            if reg.entries.is_empty() {
                let _ = std::fs::remove_file(&path);
                return false;
            }
            true
        });
        if !has_entries {
            return 0;
        }

        let _op_guard = core.selector_op_lock.lock().await;
        let actions_with_epochs: Vec<(SweepAction, u64)> = {
            let store = core.state.data.read().await;
            with_overrides_coord_lock(|coord| {
                if !path.exists() {
                    return Vec::new();
                }
                let mut reg = load_from_path(&path);
                if reg.entries.is_empty() {
                    let _ = std::fs::remove_file(&path);
                    return Vec::new();
                }
                let before_entries = reg.entries.clone();
                let actions = collect_expired_and_stale(&mut reg, &store, now);
                if actions.is_empty() && reg.entries == before_entries {
                    return Vec::new();
                }
                let _ = save_to_path(&path, &reg);
                actions
                    .into_iter()
                    .map(|act| {
                        let sid = match &act {
                            SweepAction::Reverted { section_id, .. }
                            | SweepAction::PrunedStale { section_id, .. } => section_id.as_str(),
                        };
                        let epoch = coord.bump_epoch(dir, sid);
                        (act, epoch)
                    })
                    .collect()
            })
        };

        if actions_with_epochs.is_empty() {
            return 0;
        }

        let mut reverted_count = 0usize;
        for (action, epoch) in actions_with_epochs {
            match action {
                SweepAction::Reverted {
                    section_id,
                    expired_target,
                    revert_tag,
                    original_revert,
                    reason,
                } => {
                    if let Ok(Some(_)) = apply_revert_action_locked_in(
                        core,
                        dir,
                        &section_id,
                        &revert_tag,
                        &original_revert,
                        &reason,
                        Some(&expired_target),
                        epoch,
                    )
                    .await
                    {
                        reverted_count += 1;
                    }
                }
                SweepAction::PrunedStale {
                    section_id,
                    expired_target,
                    reason,
                } => {
                    clean_selector_state_if_matches(dir, &section_id, &expired_target);
                    let mut live = core.state.live.write().await;
                    live.push_event(
                        "info",
                        "temp_override",
                        &format!(
                            "Удалено устаревшее временное правило для '{section_id}' ({reason})"
                        ),
                    );
                }
            }
        }
        reverted_count
    })
    .await
}

pub async fn process_watchdog_sweep(core: &crate::core_mgr::CoreManager, now: i64) -> usize {
    let dir = temp_overrides_dir_for_state(&core.state);
    process_watchdog_sweep_in(core, &dir, now).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{OutboundSource, RouterStoreData, RoutingSection};

    fn make_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_temp_override_test_{tag}_{}_{}",
            std::process::id(),
            unix_now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    fn make_store_with_section(
        sec_id: &str,
        active_tag: &str,
        kill_switch: bool,
    ) -> RouterStoreData {
        let mut d = RouterStoreData::default();
        d.settings.proxy_mode = "tun".to_string();
        d.settings.tun_kill_switch = kill_switch;
        d.outbound_sources = vec![OutboundSource {
            id: "src_test".to_string(),
            enabled: true,
            name: "TestNodes".to_string(),
            source_type: "proxy_links".to_string(),
            proxy_links: vec![
                "vless://11111111-2222-4333-8444-555555555555@198.51.100.10:443#Node-A".to_string(),
                "vless://11111111-2222-4333-8444-555555555555@198.51.100.11:443#Node-B".to_string(),
                "vless://11111111-2222-4333-8444-555555555555@198.51.100.12:443#Node-JP"
                    .to_string(),
                "vless://11111111-2222-4333-8444-555555555555@198.51.100.13:443#Node-US"
                    .to_string(),
                "vless://11111111-2222-4333-8444-555555555555@198.51.100.14:443#Node-FR"
                    .to_string(),
                "vless://11111111-2222-4333-8444-555555555555@198.51.100.15:443#Node-Base"
                    .to_string(),
            ],
            cached_nodes: [
                ("Node-A", "198.51.100.10"),
                ("Node-B", "198.51.100.11"),
                ("Node-JP", "198.51.100.12"),
                ("Node-US", "198.51.100.13"),
                ("Node-FR", "198.51.100.14"),
                ("Node-Base", "198.51.100.15"),
            ]
            .into_iter()
            .map(|(tag, ip)| crate::store::ParsedProxyNode {
                tag: tag.to_string(),
                protocol: "vless".to_string(),
                server: ip.to_string(),
                server_port: 443,
                raw_uri: format!("vless://11111111-2222-4333-8444-555555555555@{ip}:443#{tag}"),
                outbound_json: serde_json::json!({
                    "type": "vless",
                    "tag": tag,
                    "server": ip,
                    "server_port": 443,
                    "uuid": "11111111-2222-4333-8444-555555555555"
                }),
                ..Default::default()
            })
            .collect(),
            ..Default::default()
        }];
        d.sections = vec![RoutingSection {
            id: sec_id.to_string(),
            enabled: true,
            label: "Main".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            outbound_source_refs: vec!["src_test".to_string()],
            active_selected_tag: active_tag.to_string(),
            ..Default::default()
        }];
        d
    }

    #[test]
    fn test_temp_override_preserves_original_revert_tag_and_expires_to_native() {
        let store = make_store_with_section("main", "", false);
        let mut reg = TempOverrideStore::default();

        let e1 = upsert_entry(&mut reg, "main", "Node-JP", "", 300, "test", 1000);
        assert_eq!(e1.revert_tag, "");
        assert_eq!(e1.expires_at, 1300);

        // Chained temporary switch overwrites target while keeping original baseline "".
        let e2 = upsert_entry(&mut reg, "main", "Node-US", "Node-JP", 600, "test2", 1100);
        assert_eq!(e2.target_tag, "Node-US");
        assert_eq!(e2.revert_tag, "");
        assert_eq!(e2.expires_at, 1700);
        assert_eq!(reg.entries.len(), 1);

        let before = collect_expired_and_stale(&mut reg, &store, 1699);
        assert!(before.is_empty());
        assert_eq!(reg.entries.len(), 1);

        let after = collect_expired_and_stale(&mut reg, &store, 1700);
        assert_eq!(
            after,
            vec![SweepAction::Reverted {
                section_id: "main".to_string(),
                expired_target: "Node-US".to_string(),
                revert_tag: String::new(),
                original_revert: String::new(),
                reason: "ttl_expired".to_string(),
            }]
        );
        assert!(reg.entries.is_empty());
    }

    #[test]
    fn test_manual_switch_cancels_override_in_dir() {
        let dir = make_test_dir("manual_cancel");
        let path = temp_overrides_path_in(&dir);
        let mut reg = TempOverrideStore::default();
        upsert_entry(&mut reg, "main", "Node-B", "Node-A", 600, "manual", 2000);
        save_to_path(&path, &reg).expect("save override");
        assert!(path.exists());

        let canceled = cancel_override_for_section_in(&dir, "main").expect("canceled entry");
        assert_eq!(canceled.target_tag, "Node-B");
        assert!(
            !path.exists(),
            "empty override store removes tmpfs file cleanly"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_stale_section_removed_or_disabled_or_edited_pruned() {
        let mut store = make_store_with_section("main", "Node-A", false);
        let mut reg = TempOverrideStore::default();
        upsert_entry(&mut reg, "main", "Node-B", "Node-A", 900, "t", 5000);
        upsert_entry(&mut reg, "deleted_sec", "Node-C", "", 900, "t", 5000);

        store.sections[0].enabled = false;
        let actions = collect_expired_and_stale(&mut reg, &store, 5010);
        assert_eq!(
            actions,
            vec![
                SweepAction::PrunedStale {
                    section_id: "main".to_string(),
                    expired_target: "Node-B".to_string(),
                    reason: "section_disabled",
                },
                SweepAction::PrunedStale {
                    section_id: "deleted_sec".to_string(),
                    expired_target: "Node-C".to_string(),
                    reason: "section_removed",
                },
            ]
        );
        assert!(reg.entries.is_empty());

        // Section edited from proxy to block/direct mode must also be pruned cleanly.
        store.sections[0].enabled = true;
        store.sections[0].action = "block".to_string();
        upsert_entry(&mut reg, "main", "Node-B", "Node-A", 900, "t", 5020);
        let mode_actions = collect_expired_and_stale(&mut reg, &store, 5030);
        assert_eq!(
            mode_actions,
            vec![SweepAction::PrunedStale {
                section_id: "main".to_string(),
                expired_target: "Node-B".to_string(),
                reason: "section_mode_changed",
            }]
        );
        assert!(reg.entries.is_empty());
    }

    #[test]
    fn test_daemon_restart_reconciles_expired_override_before_restore() {
        let dir = make_test_dir("restart_reconcile");
        let mut store = make_store_with_section("main", "Node-B", false);
        update_selector_state_in(&dir, "main", "Node-B");

        let mut reg = TempOverrideStore::default();
        upsert_entry(&mut reg, "main", "Node-B", "Node-Base", 120, "tmp", 1000);
        save_to_path(&temp_overrides_path_in(&dir), &reg).expect("save reg");

        let (changed, actions) = reconcile_store_before_restore_in(&dir, &mut store, 1500);
        assert!(changed);
        assert_eq!(actions.len(), 1);
        assert_eq!(store.sections[0].active_selected_tag, "Node-Base");

        let sel_raw = std::fs::read_to_string(dir.join("selector_state.json")).unwrap();
        let sel_map: HashMap<String, String> = serde_json::from_str(&sel_raw).unwrap();
        assert_eq!(
            sel_map.get("sel-main").map(String::as_str),
            Some("Node-Base")
        );
        assert!(!temp_overrides_path_in(&dir).exists());

        // Active (non-expired) override survives restart without dirtying RouterStoreData.
        let mut fresh_store = make_store_with_section("main", "", false);
        let mut active_reg = TempOverrideStore::default();
        upsert_entry(&mut active_reg, "main", "Node-JP", "", 600, "tmp2", 1400);
        save_to_path(&temp_overrides_path_in(&dir), &active_reg).expect("save active reg");
        let (changed2, actions2) = reconcile_store_before_restore_in(&dir, &mut fresh_store, 1500);
        assert!(!changed2);
        assert!(actions2.is_empty());
        assert_eq!(fresh_store.sections[0].active_selected_tag, "");
        assert_eq!(
            active_selector_overrides_in(&dir, &fresh_store, 1500),
            vec![("main".to_string(), "Node-JP".to_string())]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_kill_switch_blocks_direct_temp_override_and_direct_revert() {
        let mut store = make_store_with_section("main", "Node-A", true);
        store.settings.emergency_direct_bypass = true;
        if let Some(sec) = store.sections.first_mut() {
            sec.action = "proxy".to_string();
            sec.fail_policy = "block".to_string();
        }
        let err = validate_override_request(&store, "main", "direct", 300).unwrap_err();
        assert!(err.contains("kill_switch_veto"), "unexpected error: {err}");

        let mut store_global = make_store_with_section("main", "Node-A", true);
        store_global.settings.emergency_direct_bypass = false;
        if let Some(sec) = store_global.sections.first_mut() {
            sec.action = "proxy".to_string();
            sec.fail_policy = "direct".to_string();
        }
        let err2 = validate_override_request(&store_global, "main", "direct", 300).unwrap_err();
        assert!(
            err2.contains("kill_switch_veto"),
            "unexpected error2: {err2}"
        );

        // Valid proxy node is permitted.
        assert!(validate_override_request(&store, "main", "Node-FR", 300).is_ok());

        // Non-existent / unknown node is rejected!
        assert!(validate_override_request(&store, "main", "Ghost-Node-99", 300).is_err());

        // Exact TTL boundaries: 60..=86400 accepted, 59 and 86401 rejected.
        assert!(validate_override_request(&store, "main", "Node-FR", 0).is_err());
        assert!(validate_override_request(&store, "main", "Node-FR", 59).is_err());
        assert!(validate_override_request(&store, "main", "Node-FR", 60).is_ok());
        assert!(validate_override_request(&store, "main", "Node-FR", 86_400).is_ok());
        assert!(validate_override_request(&store, "main", "Node-FR", 86_401).is_err());

        // Even if revert_tag captured "direct", kill-switch sanitizes revert back to safe native ("").
        let mut reg = TempOverrideStore::default();
        upsert_entry(&mut reg, "main", "Node-FR", "direct", 300, "test", 100);
        let actions = collect_expired_and_stale(&mut reg, &store, 500);
        assert_eq!(
            actions,
            vec![SweepAction::Reverted {
                section_id: "main".to_string(),
                expired_target: "Node-FR".to_string(),
                revert_tag: String::new(),
                original_revert: "direct".to_string(),
                reason: "ttl_expired".to_string(),
            }]
        );
    }

    #[test]
    fn test_kill_switch_enabled_mid_override_immediately_sweeps_direct_override() {
        let mut store = make_store_with_section("main", "Node-A", false);
        store.sections.push(RoutingSection {
            id: "sec_direct".to_string(),
            enabled: true,
            action: "direct".to_string(),
            connection_type: "direct".to_string(),
            ..Default::default()
        });
        store.sections[0]
            .section_refs
            .push("sec_direct".to_string());

        assert!(validate_override_request(&store, "main", "direct", 600).is_ok());
        let mut reg = TempOverrideStore::default();
        upsert_entry(&mut reg, "main", "direct", "Node-A", 600, "test", 100);

        // Before kill switch is turned on, active entry remains until TTL.
        assert!(collect_expired_and_stale(&mut reg, &store, 150).is_empty());

        // Turn on global kill switch while direct override still has 450s left.
        store.settings.tun_kill_switch = true;
        store.settings.emergency_direct_bypass = false;
        let actions = collect_expired_and_stale(&mut reg, &store, 160);
        assert_eq!(
            actions,
            vec![SweepAction::Reverted {
                section_id: "main".to_string(),
                expired_target: "direct".to_string(),
                revert_tag: "Node-A".to_string(),
                original_revert: "Node-A".to_string(),
                reason: "kill_switch_enforced".to_string(),
            }]
        );
        assert!(reg.entries.is_empty());
    }

    #[test]
    fn test_target_node_removed_and_subscription_refresh_handling() {
        let mut store = make_store_with_section("main", "Node-Base", false);
        let mut reg = TempOverrideStore::default();
        upsert_entry(&mut reg, "main", "Node-JP", "Node-Base", 900, "test", 1000);

        // 1. If subscription refresh drops Node-JP while keeping Node-Base -> immediate revert to Node-Base.
        store.outbound_sources[0]
            .proxy_links
            .retain(|l| !l.contains("#Node-JP"));
        store.outbound_sources[0]
            .cached_nodes
            .retain(|n| n.tag != "Node-JP");
        let actions = collect_expired_and_stale(&mut reg, &store, 1050);
        assert_eq!(
            actions,
            vec![SweepAction::Reverted {
                section_id: "main".to_string(),
                expired_target: "Node-JP".to_string(),
                revert_tag: "Node-Base".to_string(),
                original_revert: "Node-Base".to_string(),
                reason: "target_node_removed".to_string(),
            }]
        );
        assert!(reg.entries.is_empty());

        // 2. If Node-US stays, but Node-Base (revert_tag) is dropped by subscription refresh ->
        //    expires safely back to native ("") instead of dangling dead tag!
        upsert_entry(&mut reg, "main", "Node-US", "Node-Base", 900, "test", 2000);
        store.outbound_sources[0]
            .proxy_links
            .retain(|l| !l.contains("#Node-Base"));
        store.outbound_sources[0]
            .cached_nodes
            .retain(|n| n.tag != "Node-Base");
        let alive = collect_expired_and_stale(&mut reg, &store, 2100);
        assert!(alive.is_empty());
        let expired = collect_expired_and_stale(&mut reg, &store, 2900);
        assert_eq!(
            expired,
            vec![SweepAction::Reverted {
                section_id: "main".to_string(),
                expired_target: "Node-US".to_string(),
                revert_tag: String::new(),
                original_revert: "Node-Base".to_string(),
                reason: "ttl_expired".to_string(),
            }]
        );
    }

    #[test]
    fn test_strict_ttl_secs_parsers_reject_malformed_values() {
        assert_eq!(
            parse_ttl_secs_json(None).unwrap(),
            DEFAULT_OVERRIDE_TTL_SECS
        );
        assert_eq!(
            parse_ttl_secs_json(Some(&Value::Null)).unwrap(),
            DEFAULT_OVERRIDE_TTL_SECS
        );
        assert_eq!(
            parse_ttl_secs_json(Some(&serde_json::json!(300))).unwrap(),
            300
        );
        assert!(parse_ttl_secs_json(Some(&serde_json::json!(-5))).is_err());
        assert!(parse_ttl_secs_json(Some(&serde_json::json!(12.5))).is_err());
        assert!(parse_ttl_secs_json(Some(&serde_json::json!("bad"))).is_err());
        assert!(parse_ttl_secs_json(Some(&serde_json::json!(true))).is_err());
        assert!(parse_ttl_secs_json(Some(&serde_json::json!({}))).is_err());

        assert_eq!(parse_ttl_secs_arg(None).unwrap(), DEFAULT_OVERRIDE_TTL_SECS);
        assert_eq!(
            parse_ttl_secs_arg(Some("")).unwrap(),
            DEFAULT_OVERRIDE_TTL_SECS
        );
        assert_eq!(parse_ttl_secs_arg(Some("600")).unwrap(), 600);
        assert!(parse_ttl_secs_arg(Some("-1")).is_err());
        assert!(parse_ttl_secs_arg(Some("abc")).is_err());
        assert!(parse_ttl_secs_arg(Some("12.5")).is_err());
    }

    struct MockClashControl {
        now_tag: std::sync::Mutex<String>,
        all_tags: std::sync::Mutex<Vec<String>>,
        default_tag: std::sync::Mutex<String>,
        fail_put_tag: std::sync::Mutex<Option<String>>,
        put_log: std::sync::Mutex<Vec<String>>,
        put_delay_ms: std::sync::atomic::AtomicUsize,
    }

    async fn read_mock_http_request(
        sock: &mut tokio::net::TcpStream,
    ) -> Option<(String, String, String)> {
        use tokio::io::AsyncReadExt;
        let mut raw = Vec::with_capacity(1024);
        let mut tmp = [0u8; 1024];
        let hdr_end = loop {
            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
            let n = sock.read(&mut tmp).await.ok()?;
            if n == 0 {
                return None;
            }
            raw.extend_from_slice(&tmp[..n]);
            if raw.len() > 65536 {
                return None;
            }
        };
        let (method, path, content_len) = {
            let hdr_str = String::from_utf8_lossy(&raw[..hdr_end]);
            let first = hdr_str.lines().next().unwrap_or("");
            let mut parts = first.split_whitespace();
            let method = parts.next().unwrap_or("").to_string();
            let path = parts.next().unwrap_or("").to_string();
            let content_len = hdr_str
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.trim()
                        .eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            (method, path, content_len)
        };
        while raw.len() < hdr_end + content_len {
            let n = sock.read(&mut tmp).await.ok()?;
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&tmp[..n]);
        }
        let body = String::from_utf8_lossy(&raw[hdr_end..raw.len().min(hdr_end + content_len)])
            .into_owned();
        Some((method, path, body))
    }

    async fn spawn_mock_clash_for_section(
        sec_id: &str,
        initial_now: &str,
        all_tags: Vec<&str>,
    ) -> (
        u16,
        std::sync::Arc<MockClashControl>,
        tokio::task::JoinHandle<()>,
    ) {
        let ctrl = std::sync::Arc::new(MockClashControl {
            now_tag: std::sync::Mutex::new(initial_now.to_string()),
            all_tags: std::sync::Mutex::new(all_tags.iter().map(|s| (*s).to_string()).collect()),
            default_tag: std::sync::Mutex::new(
                all_tags.first().copied().unwrap_or("Node-A").to_string(),
            ),
            fail_put_tag: std::sync::Mutex::new(None),
            put_log: std::sync::Mutex::new(Vec::new()),
            put_delay_ms: std::sync::atomic::AtomicUsize::new(0),
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock clash");
        let port = listener.local_addr().unwrap().port();
        let ctrl_srv = std::sync::Arc::clone(&ctrl);
        let sel_name = format!("sel-{sec_id}");
        let handle = tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            while let Ok((mut sock, _)) = listener.accept().await {
                let ctrl = std::sync::Arc::clone(&ctrl_srv);
                let sel_name = sel_name.clone();
                tokio::spawn(async move {
                    let Some((method, path, raw_body)) = read_mock_http_request(&mut sock).await
                    else {
                        return;
                    };

                    if method == "GET" && path.starts_with("/proxies") {
                        let cur = ctrl.now_tag.lock().unwrap().clone();
                        let all = ctrl.all_tags.lock().unwrap().clone();
                        let def = ctrl.default_tag.lock().unwrap().clone();
                        let body = serde_json::json!({
                            "proxies": {
                                sel_name: {
                                    "type": "Selector",
                                    "now": cur,
                                    "all": all,
                                    "default": def
                                }
                            }
                        })
                        .to_string();
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                    } else if method == "PUT" && path.starts_with("/proxies/") {
                        let delay_ms = ctrl.put_delay_ms.load(std::sync::atomic::Ordering::SeqCst);
                        if delay_ms > 0 {
                            tokio::time::sleep(std::time::Duration::from_millis(delay_ms as u64))
                                .await;
                        }
                        if let Ok(v) = serde_json::from_str::<Value>(&raw_body)
                            && let Some(next_name) = v.get("name").and_then(Value::as_str)
                        {
                            let should_fail =
                                ctrl.fail_put_tag.lock().unwrap().as_deref() == Some(next_name);
                            if should_fail {
                                let err_body = "{\"message\":\"injected put failure\"}";
                                let resp = format!(
                                    "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    err_body.len(),
                                    err_body
                                );
                                let _ = sock.write_all(resp.as_bytes()).await;
                                return;
                            }
                            *ctrl.now_tag.lock().unwrap() = next_name.to_string();
                            ctrl.put_log.lock().unwrap().push(next_name.to_string());
                        }
                        let _ = sock
                            .write_all(
                                b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            )
                            .await;
                    } else {
                        let _ = sock
                            .write_all(
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            )
                            .await;
                    }
                });
            }
        });
        (port, ctrl, handle)
    }

    async fn build_async_test_core(
        dir: &Path,
        mut store: Box<RouterStoreData>,
        clash_port: u16,
    ) -> (
        std::sync::Arc<AppState>,
        std::sync::Arc<crate::core_mgr::CoreManager>,
    ) {
        let cfg_file = dir.join("core-cfg.json");
        std::fs::write(
            &cfg_file,
            serde_json::json!({
                "experimental": {
                    "clash_api": {
                        "external_controller": format!("127.0.0.1:{clash_port}"),
                        "secret": ""
                    }
                }
            })
            .to_string(),
        )
        .expect("write mock core cfg");
        let store_path = dir.join("tachyon.json");
        let state = AppState::load_or_create(&store_path).expect("load state");
        store.settings.clash_api_addr = format!("127.0.0.1:{clash_port}");
        store.settings.clash_api_secret.clear();
        store.settings.core_config_path = cfg_file.to_string_lossy().to_string();
        {
            let mut d = state.data.write().await;
            *d = *store;
            let _ = state.save_locked(&d);
        }
        state.live.write().await.core_running = true;
        crate::core_mgr::CoreManager::invalidate_clash_cred_cache();
        let core = crate::core_mgr::CoreManager::new(std::sync::Arc::clone(&state));
        (state, core)
    }

    #[tokio::test]
    async fn test_async_set_chain_rollback_and_expiry_to_native_without_flash_mutation() {
        Box::pin(async {
            let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
            let _clash_guard = crate::core_mgr::CoreManager::test_clash_cred_lock()
                .lock()
                .await;
            let dir = make_test_dir("async_chain_rollback");
            let sec_id = "ov_chain_main";
            let store = Box::new(make_store_with_section(sec_id, "", false));
            let (port, ctrl, srv) = spawn_mock_clash_for_section(
                sec_id,
                "Node-A",
                vec!["Node-A", "Node-B", "Node-JP", "Node-US", "Node-FR"],
            )
            .await;
            let (state, core) = build_async_test_core(&dir, store, port).await;

            // 1. Set temporary override from native auto ("") -> Node-JP: flash store remains "".
            let v1 = set_temp_override_in(&core, &dir, sec_id, "Node-JP", 300, "watch_stream")
                .await
                .expect("first temp override");
            assert_eq!(v1.target_tag, "Node-JP");
            assert_eq!(v1.revert_tag, "");
            assert_eq!(*ctrl.now_tag.lock().unwrap(), "Node-JP");
            let persisted_before: RouterStoreData =
                serde_json::from_str(&std::fs::read_to_string(dir.join("tachyon.json")).unwrap())
                    .unwrap();
            assert_eq!(persisted_before.sections[0].active_selected_tag, "");

            // 2. Chain a second override -> Node-US: original baseline ("") is preserved.
            let v2 = set_temp_override_in(&core, &dir, sec_id, "Node-US", 600, "switch_region")
                .await
                .expect("chained temp override");
            assert_eq!(v2.target_tag, "Node-US");
            assert_eq!(v2.revert_tag, "");
            assert_eq!(*ctrl.now_tag.lock().unwrap(), "Node-US");

            // 3. Failed third override (Clash PUT returns 500 for Node-FR) rolls back preserving Node-US!
            *ctrl.fail_put_tag.lock().unwrap() = Some("Node-FR".to_string());
            let err = set_temp_override_in(&core, &dir, sec_id, "Node-FR", 600, "should_fail")
                .await
                .expect_err("failed Clash PUT must fail and roll back");
            assert!(err.to_string().contains("500") || err.to_string().contains("injected"));
            *ctrl.fail_put_tag.lock().unwrap() = None;
            let active_after_fail = list_active_overrides_in(&dir, &state).await;
            assert_eq!(active_after_fail.len(), 1);
            assert_eq!(active_after_fail[0].target_tag, "Node-US");
            assert_eq!(active_after_fail[0].revert_tag, "");

            // 4. Sweep after expiry uses spawn_blocking native fallback ("Node-A") and cleans tmpfs.
            let reverted = process_watchdog_sweep_in(&core, &dir, v2.expires_at + 1).await;
            assert_eq!(reverted, 1);
            assert_eq!(*ctrl.now_tag.lock().unwrap(), "Node-A");
            assert!(!temp_overrides_path_in(&dir).exists());
            assert!(!dir.join("selector_state.json").exists());
            assert_eq!(state.data.read().await.sections[0].active_selected_tag, "");

            srv.abort();
            let _ = std::fs::remove_dir_all(&dir);
        })
        .await;
    }

    #[tokio::test]
    async fn test_async_manual_selection_cancels_override_and_blocks_stale_revert() {
        Box::pin(async {
            let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
            let _clash_guard = crate::core_mgr::CoreManager::test_clash_cred_lock()
                .lock()
                .await;
            let dir = make_test_dir("async_manual_race");
            let sec_id = "ov_manual_race";
            let store = Box::new(make_store_with_section(sec_id, "Node-Base", false));
            let (port, ctrl, srv) = spawn_mock_clash_for_section(
                sec_id,
                "Node-Base",
                vec!["Node-Base", "Node-B", "Node-FR", "Node-JP"],
            )
            .await;
            let (state, core) = build_async_test_core(&dir, store, port).await;

            let view = set_temp_override_in(&core, &dir, sec_id, "Node-B", 600, "test_race")
                .await
                .expect("set override");
            assert_eq!(*ctrl.now_tag.lock().unwrap(), "Node-B");

            // Capture a stale sweep epoch right before manual switch cancels and bumps epoch.
            let stale_epoch = with_overrides_coord_lock(|coord| coord.current_epoch(&dir, sec_id));

            // User performs manual switch to "Node-FR": updates store + Clash + cancels override.
            {
                let _op_guard = core.selector_op_lock.lock().await;
                let _ = cancel_override_for_section_in(&dir, sec_id);
                let mut candidate = Box::new(state.data.read().await.clone());
                candidate.sections[0].active_selected_tag = "Node-FR".to_string();
                crate::transaction::commit_transaction(&state, *candidate)
                    .await
                    .unwrap();
                let _ = core.push_clash_selector_tag(sec_id, "Node-FR").await;
            }
            assert_eq!(*ctrl.now_tag.lock().unwrap(), "Node-FR");

            // Now stale in-flight revert arrives expecting "Node-B" -> "Node-Base": MUST abort!
            let revert_res = apply_revert_action_locked_in(
                &core,
                &dir,
                sec_id,
                &view.revert_tag,
                &view.revert_tag,
                "ttl_expired",
                Some("Node-B"),
                stale_epoch,
            )
            .await
            .expect("stale revert returns Ok(None)");
            assert_eq!(revert_res, None);
            assert_eq!(*ctrl.now_tag.lock().unwrap(), "Node-FR");
            assert_eq!(
                state.data.read().await.sections[0].active_selected_tag,
                "Node-FR"
            );

            // Even if the user pinned back to "Node-Base" manually, stale revert epoch is still blocked!
            let current_epoch =
                with_overrides_coord_lock(|coord| coord.current_epoch(&dir, sec_id));
            let revert_even_with_epoch = apply_revert_action_locked_in(
                &core,
                &dir,
                sec_id,
                "Node-Base",
                "Node-Base",
                "ttl_expired",
                Some("Node-B"),
                current_epoch.saturating_add(999),
            )
            .await
            .unwrap();
            assert_eq!(revert_even_with_epoch, None);
            assert_eq!(*ctrl.now_tag.lock().unwrap(), "Node-FR");

            srv.abort();
            let _ = std::fs::remove_dir_all(&dir);
        })
        .await;
    }

    #[tokio::test]
    async fn test_async_kill_switch_sweep_and_target_removed_revert() {
        Box::pin(async {
            let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
            let _clash_guard = crate::core_mgr::CoreManager::test_clash_cred_lock()
                .lock()
                .await;
            let dir = make_test_dir("async_ks_subdrop");
            let sec_id = "ov_ks_main";
            let mut store = Box::new(make_store_with_section(sec_id, "Node-Base", false));
            store.sections.push(RoutingSection {
                id: "sec_direct".to_string(),
                enabled: true,
                action: "direct".to_string(),
                connection_type: "direct".to_string(),
                ..Default::default()
            });
            store.sections[0]
                .section_refs
                .push("sec_direct".to_string());

            let (port, ctrl, srv) = spawn_mock_clash_for_section(
                sec_id,
                "Node-Base",
                vec!["Node-Base", "Node-JP", "direct"],
            )
            .await;
            let (state, core) = build_async_test_core(&dir, store, port).await;

            let v_dir = set_temp_override_in(&core, &dir, sec_id, "direct", 600, "temp_bypass")
                .await
                .expect("direct temp override allowed without kill switch");
            assert_eq!(*ctrl.now_tag.lock().unwrap(), "direct");

            // Enable kill switch mid-override -> immediate sweep reverts to Node-Base before TTL!
            {
                let mut d = state.data.write().await;
                d.settings.tun_kill_switch = true;
                d.settings.emergency_direct_bypass = false;
            }
            let ks_reverted = process_watchdog_sweep_in(&core, &dir, v_dir.created_at + 10).await;
            assert_eq!(ks_reverted, 1);
            assert_eq!(*ctrl.now_tag.lock().unwrap(), "Node-Base");
            assert!(!temp_overrides_path_in(&dir).exists());

            // Subscription refresh drops active target Node-JP -> immediate revert to Node-Base.
            let v_jp = set_temp_override_in(&core, &dir, sec_id, "Node-JP", 600, "sub_node")
                .await
                .expect("set Node-JP");
            assert_eq!(*ctrl.now_tag.lock().unwrap(), "Node-JP");
            {
                let mut d = state.data.write().await;
                d.outbound_sources[0]
                    .proxy_links
                    .retain(|l| !l.contains("#Node-JP"));
                d.outbound_sources[0]
                    .cached_nodes
                    .retain(|n| n.tag != "Node-JP");
            }
            let drop_reverted = process_watchdog_sweep_in(&core, &dir, v_jp.created_at + 10).await;
            assert_eq!(drop_reverted, 1);
            assert_eq!(*ctrl.now_tag.lock().unwrap(), "Node-Base");
            assert!(!temp_overrides_path_in(&dir).exists());

            srv.abort();
            let _ = std::fs::remove_dir_all(&dir);
        })
        .await;
    }

    #[tokio::test]
    async fn test_async_concurrent_set_clear_sweep_never_deadlock() {
        Box::pin(async {
            let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
            let _clash_guard = crate::core_mgr::CoreManager::test_clash_cred_lock()
                .lock()
                .await;
            let dir = make_test_dir("async_concurrent_stress");
            let sec_id = "ov_conc";
            let store = Box::new(make_store_with_section(sec_id, "Node-Base", false));
            let (port, ctrl, srv) = spawn_mock_clash_for_section(
                sec_id,
                "Node-Base",
                vec!["Node-Base", "Node-JP", "Node-US", "Node-FR"],
            )
            .await;
            ctrl.put_delay_ms
                .store(10, std::sync::atomic::Ordering::SeqCst);
            let (state, core) = build_async_test_core(&dir, store, port).await;

            let res = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                let f1 = Box::pin(set_temp_override_in(
                    &core, &dir, sec_id, "Node-JP", 300, "r1",
                ));
                let f2 = Box::pin(set_temp_override_in(
                    &core, &dir, sec_id, "Node-US", 300, "r2",
                ));
                let f3 = Box::pin(clear_and_revert_temp_override_in(&core, &dir, sec_id));
                let f4 = Box::pin(process_watchdog_sweep_in(
                    &core,
                    &dir,
                    unix_now_secs() + 1000,
                ));
                let f5 = Box::pin(list_active_overrides_in(&dir, &state));
                let (r1, r2, r3, _r4, _r5) = tokio::join!(f1, f2, f3, f4, f5);
                assert!(r1.is_ok() && r2.is_ok());
                assert!(r3.is_ok());
            })
            .await;
            assert!(
                res.is_ok(),
                "concurrent temp override ops must not deadlock"
            );
            let _ = process_watchdog_sweep_in(&core, &dir, unix_now_secs() + 2000).await;
            assert_eq!(*ctrl.now_tag.lock().unwrap(), "Node-Base");
            assert!(!temp_overrides_path_in(&dir).exists());
            assert!(state.data.read().await.sections[0].active_selected_tag == "Node-Base");

            srv.abort();
            let _ = std::fs::remove_dir_all(&dir);
        })
        .await;
    }

    #[tokio::test]
    async fn test_b1_set_override_does_not_discard_other_section_expired_entries() {
        Box::pin(async {
            let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
            let _clash_guard = crate::core_mgr::CoreManager::test_clash_cred_lock()
                .lock()
                .await;
            let dir = make_test_dir("b1_multi_sec");
            let mut store = Box::new(make_store_with_section("main", "Node-Base", false));
            store.sections.push(RoutingSection {
                id: "sec_other".to_string(),
                enabled: true,
                label: "Other".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                outbound_source_refs: vec!["src_test".to_string()],
                active_selected_tag: "Node-A".to_string(),
                ..Default::default()
            });
            let (port, ctrl, srv) = spawn_mock_clash_for_section(
                "main",
                "Node-Base",
                vec!["Node-Base", "Node-JP", "Node-US"],
            )
            .await;
            let (_state, core) = build_async_test_core(&dir, store, port).await;

            // Seed an already-expired override on `sec_other` before setting `main`.
            let mut reg = TempOverrideStore::default();
            upsert_entry(&mut reg, "sec_other", "Node-JP", "Node-A", 60, "old", 100);
            save_to_path(&temp_overrides_path_in(&dir), &reg).expect("seed reg");

            let v = set_temp_override_in(&core, &dir, "main", "Node-US", 600, "b1")
                .await
                .expect("set main override");
            assert_eq!(v.target_tag, "Node-US");
            assert_eq!(*ctrl.now_tag.lock().unwrap(), "Node-US");

            // B1 invariant: `sec_other` MUST remain in temp_overrides.json for watchdog sweep!
            let after_set = load_from_path(&temp_overrides_path_in(&dir));
            assert_eq!(after_set.entries.len(), 2);
            assert!(
                after_set
                    .entries
                    .iter()
                    .any(|e| e.section_id == "sec_other")
            );

            // Watchdog sweep cleanly expires `sec_other` while keeping active `main`.
            let swept = process_watchdog_sweep_in(&core, &dir, unix_now_secs()).await;
            assert_eq!(swept, 1);
            let after_sweep = load_from_path(&temp_overrides_path_in(&dir));
            assert_eq!(after_sweep.entries.len(), 1);
            assert_eq!(after_sweep.entries[0].section_id, "main");

            srv.abort();
            let _ = std::fs::remove_dir_all(&dir);
        })
        .await;
    }

    #[tokio::test]
    async fn test_b4_revert_and_clear_with_sanitized_baseline_and_forbidden_direct_fallback() {
        Box::pin(async {
            let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
            let _clash_guard = crate::core_mgr::CoreManager::test_clash_cred_lock()
                .lock()
                .await;
            let dir = make_test_dir("b4_sanitized_baseline");
            let sec_id = "ov_b4";
            let mut store = Box::new(make_store_with_section(sec_id, "direct", false));
            store.sections.push(RoutingSection {
                id: "sec_direct".to_string(),
                enabled: true,
                action: "direct".to_string(),
                connection_type: "direct".to_string(),
                ..Default::default()
            });
            store.sections[0]
                .section_refs
                .push("sec_direct".to_string());

            let (port, ctrl, srv) = spawn_mock_clash_for_section(
                sec_id,
                "Node-A",
                vec!["Node-A", "Node-JP", "Node-Old", "direct"],
            )
            .await;
            let (state, core) = build_async_test_core(&dir, store, port).await;

            // Check resolve_native_fallback_tag never returns forbidden "direct" when kill switch enabled.
            {
                let mut d_check = state.data.read().await.clone();
                d_check.sections[0].outbound_source_refs.clear();
                d_check.sections[0].section_refs = vec!["sec_direct".to_string()];
                d_check.sections[0]
                    .outbound_source_refs
                    .push("src_test".to_string());
                d_check.settings.tun_kill_switch = true;
                d_check.settings.emergency_direct_bypass = false;
                let fb = resolve_native_fallback_tag(&d_check, sec_id).unwrap();
                assert_ne!(fb.to_ascii_lowercase(), "direct");
                assert_eq!(fb, "Node-A");
            }

            // Part A: flash baseline was "direct" -> set temp Node-JP -> turn on kill switch -> sweep!
            let v1 = set_temp_override_in(&core, &dir, sec_id, "Node-JP", 600, "b4_a")
                .await
                .expect("set Node-JP");
            assert_eq!(v1.revert_tag, "direct");
            {
                let mut d = state.data.write().await;
                d.settings.tun_kill_switch = true;
                d.settings.emergency_direct_bypass = false;
            }
            let swept = process_watchdog_sweep_in(&core, &dir, v1.expires_at + 1).await;
            assert_eq!(
                swept, 1,
                "B4: sanitized 'direct' baseline must still revert!"
            );
            assert_eq!(*ctrl.now_tag.lock().unwrap(), "Node-A");
            assert_eq!(state.data.read().await.sections[0].active_selected_tag, "");

            // Part B: flash baseline was a subscription node "Node-Old" later removed -> manual clear!
            {
                let mut d = state.data.write().await;
                d.settings.tun_kill_switch = false;
                d.outbound_sources[0].proxy_links.push(
                    "vless://11111111-2222-4333-8444-555555555555@198.51.100.16:443#Node-Old"
                        .to_string(),
                );
                d.sections[0].active_selected_tag = "Node-Old".to_string();
            }
            let v2 = set_temp_override_in(&core, &dir, sec_id, "Node-JP", 600, "b4_b")
                .await
                .expect("set Node-JP over Node-Old");
            assert_eq!(v2.revert_tag, "Node-Old");
            {
                let mut d = state.data.write().await;
                d.outbound_sources[0]
                    .proxy_links
                    .retain(|l| !l.contains("#Node-Old"));
            }
            let cleared = clear_and_revert_temp_override_in(&core, &dir, sec_id)
                .await
                .expect("clear succeeds");
            assert_eq!(cleared.as_deref(), Some("Node-A"));
            assert_eq!(*ctrl.now_tag.lock().unwrap(), "Node-A");
            assert_eq!(state.data.read().await.sections[0].active_selected_tag, "");

            srv.abort();
            let _ = std::fs::remove_dir_all(&dir);
        })
        .await;
    }

    #[test]
    fn test_runtime_proxy_check_preserves_matching_and_cancels_diverged() {
        let dir = make_test_dir("runtime_check");
        let mut reg = TempOverrideStore::default();
        upsert_entry(&mut reg, "main", "Node-JP", "Node-Base", 600, "t", 1000);
        upsert_entry(&mut reg, "sec2", "Node-US", "", 600, "t", 1000);
        save_to_path(&temp_overrides_path_in(&dir), &reg).unwrap();

        // Matching Clash runtime tag preserves override without canceling.
        assert!(check_or_cancel_runtime_override_in(
            &dir, "main", "Node-JP", 1100
        ));

        // External switch on sec2 (even back to baseline Node-A or Node-FR) cancels sec2 override.
        let proxies = serde_json::json!({
            "proxies": {
                "sel-main": { "type": "Selector", "now": "Node-JP" },
                "sel-sec2": { "type": "Selector", "now": "Node-FR" }
            }
        });
        let canceled = cancel_overridden_sections_diverged_from_runtime_in(&dir, &proxies, 1100);
        assert_eq!(canceled, vec!["sec2".to_string()]);
        let after = load_from_path(&temp_overrides_path_in(&dir));
        assert_eq!(after.entries.len(), 1);
        assert_eq!(after.entries[0].section_id, "main");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_temp_ov_yaml_zero_steady_flash_writes_and_cached_nodes_preserved() {
        Box::pin(async {
            let _test_uci_guard = crate::ubus_bridge::test_uci_snapshot_lock().lock().await;
            let _clash_guard = crate::core_mgr::CoreManager::test_clash_cred_lock()
                .lock()
                .await;
            let dir = make_test_dir("yaml_zero_flash");
            let sec_id = "ov_yaml_main";
            let mut store = Box::new(make_store_with_section(sec_id, "", false));
            store.outbound_sources[0].cached_nodes.clear();
            store.outbound_sources[0]
                .proxy_links
                .retain(|l| l.contains("#Node-JP"));
            store.outbound_sources[0]
                .cached_nodes
                .push(crate::store::ParsedProxyNode {
                    tag: "Node-Cached".to_string(),
                    protocol: "vless".to_string(),
                    server: "198.51.100.55".to_string(),
                    server_port: 443,
                    outbound_json: serde_json::json!({
                        "type": "vless",
                        "tag": "Node-Cached",
                        "server": "198.51.100.55",
                        "server_port": 443
                    }),
                    ..Default::default()
                });
            store.outbound_sources[0]
                .cached_nodes
                .push(crate::store::ParsedProxyNode {
                    tag: "Node-JP".to_string(),
                    protocol: "vless".to_string(),
                    server: "198.51.100.12".to_string(),
                    server_port: 443,
                    outbound_json: serde_json::json!({
                        "type": "vless",
                        "tag": "Node-JP",
                        "server": "198.51.100.12",
                        "server_port": 443
                    }),
                    ..Default::default()
                });
            let (port, ctrl, srv) = spawn_mock_clash_for_section(
                sec_id,
                "Node-A",
                vec!["Node-A", "Node-JP", "Node-Cached"],
            )
            .await;

            let cfg_file = dir.join("tachyon.yaml");
            let state = AppState::load_or_create(&cfg_file).expect("load tachyon.yaml state");
            store.settings.clash_api_addr = format!("127.0.0.1:{port}");
            store.settings.clash_api_secret.clear();
            {
                let mut d = state.data.write().await;
                *d = *store;
                let _ = state.save_locked(&d);
                let ir = crate::config_gen::compile_core_config(&d).expect("compile core cfg");
                crate::core_mgr::CoreManager::write_core_runtime_config_if_changed(&cfg_file, &ir)
                    .expect("sync DP api.listen into tachyon.yaml");
                state.refresh_disk_fingerprint();
            }
            state.live.write().await.core_running = true;
            crate::core_mgr::CoreManager::invalidate_clash_cred_cache();
            let core = crate::core_mgr::CoreManager::new(std::sync::Arc::clone(&state));

            let yaml_before = std::fs::read(&cfg_file).expect("read initial tachyon.yaml");
            let rt_dir = temp_overrides_dir_for_state(&state);
            let ov = set_temp_override_in(&core, &rt_dir, sec_id, "Node-JP", 300, "yaml_test")
                .await
                .expect("set temp override");
            assert_eq!(*ctrl.now_tag.lock().unwrap(), "Node-JP");
            assert!(temp_overrides_path_in(&rt_dir).exists());

            // Pre-expiry sweep and active listing must perform 0 writes to tachyon.yaml.
            assert_eq!(
                process_watchdog_sweep_in(&core, &rt_dir, ov.created_at + 10).await,
                0
            );
            assert_eq!(list_active_overrides(&state).await.len(), 1);
            assert_eq!(
                std::fs::read(&cfg_file).expect("read tachyon.yaml during active override"),
                yaml_before,
                "tachyon.yaml must have zero steady flash writes during active override"
            );

            // TTL expiry sweep reverts Clash back to native default with zero tachyon.yaml writes.
            assert_eq!(
                process_watchdog_sweep_in(&core, &rt_dir, ov.expires_at + 1).await,
                1
            );
            assert_eq!(*ctrl.now_tag.lock().unwrap(), "Node-Cached");
            assert!(!temp_overrides_path_in(&rt_dir).exists());
            assert_eq!(
                std::fs::read(&cfg_file).expect("read tachyon.yaml after TTL expiry"),
                yaml_before,
                "tachyon.yaml must remain untouched after temp override expiry"
            );
            assert!(
                state.data.read().await.outbound_sources[0]
                    .cached_nodes
                    .iter()
                    .any(|n| n.tag == "Node-Cached")
            );

            srv.abort();
            let _ = std::fs::remove_dir_all(&dir);
        })
        .await;
    }
}
