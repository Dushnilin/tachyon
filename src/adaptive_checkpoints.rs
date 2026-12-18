//! Opt-in versioned external-storage checkpoints for Adaptive desync profiles.
//!
//! Keeps the live working `cache.db` strictly in RAM (`/tmp` or `/var/run`),
//! queries `tachyon-core` for capability and consistent single-revision exports,
//! verifies SHA-256 integrity, and atomically maintains at most two valid
//! generations on a verified mounted external storage device.

use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::core_mgr::CoreManager;
use crate::platform::{StorageKind, detect_storage_info_from_mounts};
use crate::store::RouterStoreData;

pub(crate) const CHECKPOINT_ENV_VAR: &str = "TACHYON_ADAPTIVE_CHECKPOINT_PATHS";
pub(crate) const CHECKPOINT_MAX_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const CHECKPOINT_MIN_INTERVAL_SECS: u64 = 300;
pub(crate) const CHECKPOINT_DEFAULT_INTERVAL_SECS: u64 = 1800;
pub(crate) const CHECKPOINT_KEEP_GENERATIONS: usize = 2;
const CHECKPOINT_MIN_FREE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct CheckpointGenerationInfo {
    pub file_name: String,
    pub revision: u64,
    pub schema_version: u32,
    pub entry_count: usize,
    pub exported_at: u64,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct AdaptiveCheckpointRuntimeState {
    pub last_saved_revision: u64,
    pub last_saved_at: u64,
    pub last_check_at: u64,
    pub last_error: Option<String>,
    pub core_supported: Option<bool>,
    pub unavailable_reason: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct CheckpointEnvelopeHeader<'a> {
    schema_version: u32,
    revision: u64,
    #[serde(default)]
    exported_at: u64,
    entry_count: usize,
    payload_len: u64,
    sha256: String,
    #[serde(borrow)]
    payload: &'a serde_json::value::RawValue,
}

fn runtime_state() -> &'static Mutex<AdaptiveCheckpointRuntimeState> {
    static STATE: OnceLock<Mutex<AdaptiveCheckpointRuntimeState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(AdaptiveCheckpointRuntimeState::default()))
}

pub(crate) fn effective_interval_secs(raw: u64) -> u64 {
    if raw == 0 {
        CHECKPOINT_DEFAULT_INTERVAL_SECS
    } else {
        raw.clamp(CHECKPOINT_MIN_INTERVAL_SECS, 86_400)
    }
}

fn compute_envelope_sha256_hex(
    schema_version: u32,
    revision: u64,
    payload_len: u64,
    payload_bytes: &[u8],
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"tachyon-adaptive-checkpoint\0");
    hasher.update(schema_version.to_be_bytes());
    hasher.update(revision.to_be_bytes());
    hasher.update(payload_len.to_be_bytes());
    hasher.update(payload_bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn constant_time_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn find_mount_options_for_path(path: &Path, mounts_raw: &str) -> Option<(String, String, String)> {
    let target = path.to_string_lossy();
    let mut best: Option<(usize, String, String, String)> = None;
    for line in mounts_raw.lines() {
        let mut parts = line.split_whitespace();
        let Some(_dev) = parts.next() else { continue };
        let Some(mp) = parts.next() else { continue };
        let Some(fs_type) = parts.next() else {
            continue;
        };
        let opts = parts.next().unwrap_or("");
        let matches = if mp == "/" {
            target.starts_with('/')
        } else {
            target == mp || target.starts_with(&format!("{mp}/"))
        };
        if matches && best.as_ref().is_none_or(|b| mp.len() > b.0) {
            best = Some((
                mp.len(),
                mp.to_string(),
                fs_type.to_string(),
                opts.to_string(),
            ));
        }
    }
    best.map(|(_, mp, fs, opts)| (mp, fs, opts))
}

fn mount_opts_is_readonly(opts: &str) -> bool {
    opts.split(',').any(|tok| tok.trim() == "ro")
}

/// Validate that `raw_dir` points to a real mounted writable external storage volume
/// (never internal flash, overlay, tmpfs, or system paths).
pub(crate) fn validate_external_checkpoint_dir_with_mounts(
    raw_dir: &str,
    mounts_raw: &str,
    enforce_mount_check: bool,
) -> Result<PathBuf, String> {
    let trimmed = raw_dir.trim();
    if trimmed.is_empty() {
        return Err("Каталог внешнего накопителя не задан".to_string());
    }
    let path = Path::new(trimmed);
    if !trimmed.starts_with('/') && !path.is_absolute() {
        return Err("Путь для снимков должен быть абсолютным".to_string());
    }
    for comp in path.components() {
        if matches!(comp, Component::ParentDir) {
            return Err("Путь не должен содержать сегменты '..'".to_string());
        }
    }
    let normalized = trimmed.trim_end_matches('/');
    if normalized.is_empty() {
        return Err("Использовать корневой каталог '/' запрещено".to_string());
    }
    for forbidden in [
        "/etc", "/overlay", "/tmp", "/var", "/proc", "/sys", "/dev", "/rom", "/root", "/usr",
        "/bin", "/sbin", "/lib",
    ] {
        if normalized == forbidden || normalized.starts_with(&format!("{forbidden}/")) {
            // Allow Keenetic /tmp/mnt/... only when backed by a real USB external mount below.
            if forbidden == "/tmp" && normalized.starts_with("/tmp/mnt/") {
                continue;
            }
            return Err(format!(
                "Каталог '{normalized}' расположен во внутренней памяти или системном разделе"
            ));
        }
    }

    if !enforce_mount_check {
        return Ok(path.to_path_buf());
    }

    if mounts_raw.trim().is_empty() {
        return Err("Не удалось прочитать таблицу монтирования /proc/mounts".to_string());
    }
    let info = detect_storage_info_from_mounts(path, mounts_raw);
    let fs_lower = info.fs_type.to_ascii_lowercase();
    if matches!(
        fs_lower.as_str(),
        "" | "tmpfs" | "ramfs" | "overlay" | "jffs2" | "ubifs" | "squashfs" | "rootfs"
    ) {
        return Err(format!(
            "Файловая система '{}' не подходит для хранения снимков (внутренняя память или tmpfs)",
            if info.fs_type.is_empty() {
                "unknown"
            } else {
                &info.fs_type
            }
        ));
    }
    if info.kind != StorageKind::UsbExternal
        || info.mount_point.is_empty()
        || info.mount_point == "/"
    {
        return Err(
            "Выбранный каталог не находится на подключённом внешнем накопителе".to_string(),
        );
    }
    if let Some((_mp, _fs, opts)) = find_mount_options_for_path(path, mounts_raw)
        && mount_opts_is_readonly(&opts)
    {
        return Err("Внешний накопитель смонтирован только для чтения (ro)".to_string());
    }

    // Protect against symlink escapes pointing from external media back onto internal flash.
    let mount_root = Path::new(&info.mount_point);
    let mut ancestor = path;
    while !ancestor.exists() {
        if ancestor == mount_root {
            break;
        }
        let Some(parent) = ancestor.parent() else {
            break;
        };
        ancestor = parent;
    }
    if ancestor.starts_with(mount_root)
        && ancestor.exists()
        && let Ok(canon) = fs::canonicalize(ancestor)
    {
        let canon_info = detect_storage_info_from_mounts(&canon, mounts_raw);
        if canon_info.kind != StorageKind::UsbExternal || canon_info.mount_point != info.mount_point
        {
            return Err(
                "Целевой каталог через символическую ссылку выходит за пределы внешнего накопителя"
                    .to_string(),
            );
        }
    }

    Ok(path.to_path_buf())
}

pub(crate) fn validate_external_checkpoint_dir(raw_dir: &str) -> Result<PathBuf, String> {
    #[cfg(target_os = "linux")]
    {
        let mounts = fs::read_to_string("/proc/mounts").unwrap_or_default();
        validate_external_checkpoint_dir_with_mounts(raw_dir, &mounts, true)
    }
    #[cfg(not(target_os = "linux"))]
    {
        validate_external_checkpoint_dir_with_mounts(raw_dir, "", false)
    }
}

fn check_free_space_for_write(dir: &Path, payload_len: usize) -> Result<(), String> {
    let required = CHECKPOINT_MIN_FREE_BYTES.max((payload_len as u64).saturating_mul(3));
    #[cfg(target_os = "linux")]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let mut probe = dir;
        while !probe.exists() {
            let Some(p) = probe.parent() else {
                break;
            };
            probe = p;
        }
        let Ok(cpath) = CString::new(probe.as_os_str().as_bytes()) else {
            return Err("Некорректный путь накопителя".to_string());
        };
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::statvfs(cpath.as_ptr(), &raw mut stat) };
        if rc != 0 {
            return Err("Накопитель недоступен при проверке свободного места".to_string());
        }
        #[allow(clippy::unnecessary_cast)]
        let avail = (stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64);
        if avail < required {
            return Err(format!(
                "Недостаточно места на внешнем накопителе (доступно {} КБ, нужно минимум {} КБ)",
                avail / 1024,
                required / 1024
            ));
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (dir, required);
    }
    Ok(())
}

/// Verify checkpoint bytes locally (size, schema version, payload_len, SHA-256).
pub(crate) fn verify_checkpoint_envelope_bytes(
    raw: &[u8],
    readable_versions: &[u32],
) -> Result<CheckpointGenerationInfo, String> {
    if raw.is_empty() {
        return Err("Пустой снимок профилей".to_string());
    }
    if raw.len() > CHECKPOINT_MAX_BYTES {
        return Err("Размер снимка превышает допустимый предел".to_string());
    }
    let env: CheckpointEnvelopeHeader<'_> = serde_json::from_slice(raw)
        .map_err(|_| "Повреждённая JSON-структура снимка".to_string())?;
    if !readable_versions.is_empty() && !readable_versions.contains(&env.schema_version) {
        return Err(format!(
            "Несовместимая версия формата снимка: {}",
            env.schema_version
        ));
    }
    // Core signs the original JSON bytes, including the order of object fields.
    let payload_bytes = env.payload.get().as_bytes();
    if payload_bytes.len() as u64 != env.payload_len {
        return Err("Несовпадение длины секции payload снимка".to_string());
    }
    let expected = compute_envelope_sha256_hex(
        env.schema_version,
        env.revision,
        env.payload_len,
        payload_bytes,
    );
    let got = env.sha256.trim().to_ascii_lowercase();
    if !constant_time_eq_bytes(got.as_bytes(), expected.as_bytes()) {
        return Err("Несовпадение контрольной суммы SHA-256 снимка".to_string());
    }
    Ok(CheckpointGenerationInfo {
        file_name: String::new(),
        revision: env.revision,
        schema_version: env.schema_version,
        entry_count: env.entry_count,
        exported_at: env.exported_at,
        size_bytes: raw.len() as u64,
    })
}

fn ensure_private_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir)
        .map_err(|e| format!("Не удалось создать каталог снимков на накопителе: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

fn sync_parent_dir(dir: &Path) {
    #[cfg(unix)]
    {
        if let Ok(d) = fs::File::open(dir) {
            let _ = d.sync_all();
        }
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
}

fn write_private_temp_file(tmp_path: &Path, raw: &[u8]) -> Result<(), String> {
    #[cfg(unix)]
    let mut file = {
        use std::os::unix::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(tmp_path)
            .map_err(|e| format!("Не удалось создать временный файл снимка: {e}"))?
    };
    #[cfg(not(unix))]
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp_path)
        .map_err(|e| format!("Не удалось создать временный файл снимка: {e}"))?;

    file.write_all(raw)
        .map_err(|e| format!("Ошибка записи временного файла снимка: {e}"))?;
    file.sync_all()
        .map_err(|e| format!("Ошибка синхронизации временного файла снимка: {e}"))?;
    Ok(())
}

/// Monotonic ordering tuple `(kind, primary_seq_or_rev, ts, rev)` parsed from a checkpoint filename.
type GenOrderKey = (u8, u64, u64, u64);

/// Parse ordering tuple `(kind, primary_seq_or_rev, ts, rev)` from a checkpoint filename.
///
/// Sequenced files (`gen_s<seq>_r<rev>_<ts>.json`, `kind = 1`) always sort newer than legacy
/// revision-ordered files (`gen_<rev>_<ts>.json`, `kind = 0`) so a Core cache rollback that
/// lowers `revision` can never be shadowed or pruned by an older snapshot on external storage.
fn parse_gen_filename_order(name: &str) -> Option<GenOrderKey> {
    let stem = name.strip_prefix("gen_")?.strip_suffix(".json")?;
    if let Some(rest) = stem.strip_prefix('s') {
        let (seq_str, rest) = rest.split_once("_r")?;
        let (rev_str, ts_str) = rest.split_once('_')?;
        let seq = seq_str.parse::<u64>().ok()?;
        let rev = rev_str.parse::<u64>().ok()?;
        let ts = ts_str.parse::<u64>().ok()?;
        return Some((1, seq, ts, rev));
    }
    let (rev_str, ts_str) = stem.split_once('_')?;
    let rev = rev_str.parse::<u64>().ok()?;
    let ts = ts_str.parse::<u64>().ok()?;
    Some((0, rev, ts, rev))
}

fn next_generation_seq(dir: &Path) -> u64 {
    let Ok(rd) = fs::read_dir(dir) else {
        return 1;
    };
    let mut max_seq = 0u64;
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some((1, seq, _, _)) = parse_gen_filename_order(&name)
            && seq > max_seq
        {
            max_seq = seq;
        }
    }
    max_seq.saturating_add(1)
}

/// List stored generation files in `dir`, newest first, returning only verified valid files.
pub(crate) fn list_valid_generations(
    dir: &Path,
    readable_versions: &[u32],
) -> Vec<(PathBuf, CheckpointGenerationInfo)> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut candidates: Vec<(GenOrderKey, PathBuf, String)> = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(order) = parse_gen_filename_order(&name) {
            candidates.push((order, entry.path(), name));
        }
    }
    candidates.sort_by_key(|a| std::cmp::Reverse(a.0));

    let mut valid = Vec::new();
    for (_order, path, name) in candidates {
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.len() as usize > CHECKPOINT_MAX_BYTES {
            continue;
        }
        let Ok(raw) = fs::read(&path) else {
            continue;
        };
        if let Ok(mut info) = verify_checkpoint_envelope_bytes(&raw, readable_versions) {
            info.file_name = name;
            valid.push((path, info));
        }
    }
    valid
}

/// Ordered candidate generation file paths (newest first, max 2) for Core cold-start restore.
/// Includes unparsed `gen_*.json` files in newest-first order (skipping `.tmp-*`), so Core itself
/// can attempt the newest generation and fall back to the previous generation if current is corrupt.
pub(crate) fn ordered_restore_candidate_paths(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut items: Vec<(GenOrderKey, PathBuf)> = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(order) = parse_gen_filename_order(&name) {
            items.push((order, entry.path()));
        }
    }
    items.sort_by_key(|a| std::cmp::Reverse(a.0));
    items
        .into_iter()
        .take(CHECKPOINT_KEEP_GENERATIONS)
        .map(|(_, p)| p)
        .collect()
}

/// Build the `TACHYON_ADAPTIVE_CHECKPOINT_PATHS` env value for `tachyon-core` startup when enabled
/// and external storage is mounted. Returns `None` if disabled, unmounted, or no snapshots exist.
pub(crate) fn build_core_restore_env_value(store: &RouterStoreData) -> Option<String> {
    if !store.settings.adaptive_checkpoint_enabled {
        return None;
    }
    let dir = validate_external_checkpoint_dir(&store.settings.adaptive_checkpoint_dir).ok()?;
    let paths = ordered_restore_candidate_paths(&dir);
    if paths.is_empty() {
        return None;
    }
    let sep = if cfg!(windows) { ";" } else { ":" };
    let joined = paths
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(sep);
    (!joined.is_empty()).then_some(joined)
}

/// Atomically publish a verified checkpoint snapshot into `dir`, fsync the file and directory,
/// and prune older generations ONLY AFTER the new generation is synced and verified, keeping
/// strictly the 2 newest valid generations (`current` and `prev`).
pub(crate) fn publish_checkpoint_generation_in_dir(
    dir: &Path,
    raw: &[u8],
    readable_versions: &[u32],
    now_unix: u64,
) -> Result<CheckpointGenerationInfo, String> {
    let mut info = verify_checkpoint_envelope_bytes(raw, readable_versions)?;
    ensure_private_dir(dir)?;
    check_free_space_for_write(dir, raw.len())?;

    let pid = std::process::id();
    let seq = next_generation_seq(dir);
    let tmp_name = format!(".tmp-{pid}-{seq}-{now_unix}-{}.json", info.revision);
    let tmp_path = dir.join(&tmp_name);
    let _ = fs::remove_file(&tmp_path);

    if let Err(err) = write_private_temp_file(&tmp_path, raw) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    // Re-read and verify temporary file from disk before atomic rename.
    let reread = match fs::read(&tmp_path) {
        Ok(b) => b,
        Err(e) => {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("Ошибка повторного чтения временного файла: {e}"));
        }
    };
    if let Err(err) = verify_checkpoint_envelope_bytes(&reread, readable_versions) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    let final_name = format!("gen_s{seq:020}_r{:020}_{now_unix:012}.json", info.revision);
    let final_path = dir.join(&final_name);
    if let Err(e) = fs::rename(&tmp_path, &final_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Ошибка атомарной публикации поколения снимка: {e}"));
    }
    sync_parent_dir(dir);

    // Prune stale `.tmp-*` artifacts and keep strictly the 2 newest valid generations.
    if let Ok(rd) = fs::read_dir(dir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(".tmp-") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    let valid_gens = list_valid_generations(dir, readable_versions);
    if valid_gens.len() > CHECKPOINT_KEEP_GENERATIONS {
        for (old_path, _) in valid_gens.iter().skip(CHECKPOINT_KEEP_GENERATIONS) {
            let _ = fs::remove_file(old_path);
        }
        sync_parent_dir(dir);
    }

    info.file_name = final_name;
    Ok(info)
}

/// Periodic or manual sync of Adaptive profiles from `tachyon-core` onto verified external storage.
pub(crate) async fn sync_adaptive_checkpoint(core: &CoreManager, force: bool) -> Value {
    let now = crate::store::unix_now_secs().max(0) as u64;
    let (enabled, raw_dir, interval_secs) = {
        let d = core.state.data.read().await;
        (
            d.settings.adaptive_checkpoint_enabled,
            d.settings.adaptive_checkpoint_dir.clone(),
            effective_interval_secs(d.settings.adaptive_checkpoint_interval_secs),
        )
    };

    if !enabled && !force {
        return json!({"ok": true, "skipped": true, "reason": "disabled"});
    }

    if !force
        && let Ok(st) = runtime_state().lock()
        && st.last_saved_at > 0
        && now.saturating_sub(st.last_saved_at) < interval_secs
    {
        return json!({"ok": true, "skipped": true, "reason": "interval_not_elapsed"});
    }

    // 1. Query Core checkpoint capability first (never copy live cache.db files).
    let status_res = core
        .clash_request("GET", "/tachyon/desync/checkpoint/status", None)
        .await;
    let status_val = match status_res {
        Ok(v) if v.get("supported").and_then(Value::as_bool) == Some(true) => v,
        _ => {
            let reason = "Текущая версия tachyon-core не поддерживает версионированный экспорт профилей Adaptive. Копирование живой базы cache.db не выполняется.".to_string();
            if let Ok(mut st) = runtime_state().lock() {
                st.last_check_at = now;
                st.core_supported = Some(false);
                st.unavailable_reason = Some(reason.clone());
            }
            return json!({
                "ok": false,
                "supported": false,
                "error": reason,
            });
        }
    };

    let core_revision = status_val
        .get("revision")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let entry_count = status_val
        .get("entry_count")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let readable_versions: Vec<u32> = status_val
        .get("readable_versions")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_u64().and_then(|n| u32::try_from(n).ok()))
                .collect()
        })
        .unwrap_or_else(|| vec![1]);

    if let Ok(mut st) = runtime_state().lock() {
        st.last_check_at = now;
        st.core_supported = Some(true);
        st.unavailable_reason = None;
    }

    if entry_count == 0 {
        return json!({
            "ok": true,
            "skipped": true,
            "reason": "no_profiles_to_save",
            "revision": core_revision,
        });
    }

    // 2. Validate external mount before every write.
    let dir = match validate_external_checkpoint_dir(&raw_dir) {
        Ok(d) => d,
        Err(reason) => {
            if let Ok(mut st) = runtime_state().lock() {
                st.last_error = Some(reason.clone());
            }
            return json!({
                "ok": false,
                "skipped": true,
                "error": reason,
            });
        }
    };

    // Skip duplicate writes when revision has not changed since the newest valid generation.
    let existing_latest_rev = list_valid_generations(&dir, &readable_versions)
        .first()
        .map(|(_, info)| info.revision)
        .unwrap_or(0);
    let last_mem_rev = runtime_state()
        .lock()
        .map(|st| st.last_saved_revision)
        .unwrap_or(0);
    let known_rev = existing_latest_rev.max(last_mem_rev);
    if !force && core_revision > 0 && core_revision == known_rev {
        return json!({
            "ok": true,
            "skipped": true,
            "reason": "revision_unchanged",
            "revision": core_revision,
        });
    }

    // 3. Export consistent single-revision snapshot from Core.
    let raw_export = match core
        .clash_request_raw("GET", "/tachyon/desync/checkpoint/export", None)
        .await
    {
        Ok(v) => v,
        Err(err) => {
            let reason = format!("Ошибка экспорта снимка из tachyon-core: {err}");
            if let Ok(mut st) = runtime_state().lock() {
                st.last_error = Some(reason.clone());
            }
            return json!({"ok": false, "error": reason});
        }
    };

    // 4. Verify & atomically publish generation, retaining 2 latest valid copies.
    match publish_checkpoint_generation_in_dir(&dir, raw_export.as_bytes(), &readable_versions, now)
    {
        Ok(gen_info) => {
            if let Ok(mut st) = runtime_state().lock() {
                st.last_saved_revision = gen_info.revision;
                st.last_saved_at = now;
                st.last_error = None;
            }
            json!({
                "ok": true,
                "saved": true,
                "generation": gen_info,
            })
        }
        Err(reason) => {
            if let Ok(mut st) = runtime_state().lock() {
                st.last_error = Some(reason.clone());
            }
            json!({
                "ok": false,
                "saved": false,
                "error": reason,
            })
        }
    }
}

/// Inspect settings, Core capability/revision, external mount status, and stored generations.
pub(crate) async fn get_adaptive_checkpoint_status(core: &CoreManager) -> Value {
    let (enabled, raw_dir, interval_secs, cache_path) = {
        let d = core.state.data.read().await;
        (
            d.settings.adaptive_checkpoint_enabled,
            d.settings.adaptive_checkpoint_dir.clone(),
            effective_interval_secs(d.settings.adaptive_checkpoint_interval_secs),
            d.settings.cache_path.clone(),
        )
    };

    let core_status_res = core
        .clash_request("GET", "/tachyon/desync/checkpoint/status", None)
        .await;
    let (core_supported, core_status_json, readable_versions, unavailable_reason) =
        match core_status_res {
            Ok(v) if v.get("supported").and_then(Value::as_bool) == Some(true) => {
                let versions: Vec<u32> = v
                    .get("readable_versions")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_u64().and_then(|n| u32::try_from(n).ok()))
                            .collect()
                    })
                    .unwrap_or_else(|| vec![1]);
                (true, v, versions, None)
            }
            _ => (
                false,
                json!({"supported": false}),
                vec![1],
                Some(
                    "Текущая версия tachyon-core не поддерживает версионированный экспорт профилей Adaptive. Копирование живой базы cache.db отключено.".to_string(),
                ),
            ),
        };

    let (mount_valid, mount_error, generations) = if raw_dir.trim().is_empty() {
        (
            false,
            Some("Каталог внешнего накопителя не задан".to_string()),
            Vec::new(),
        )
    } else {
        match validate_external_checkpoint_dir(&raw_dir) {
            Ok(dir) => {
                let gens: Vec<CheckpointGenerationInfo> =
                    list_valid_generations(&dir, &readable_versions)
                        .into_iter()
                        .map(|(_, info)| info)
                        .collect();
                (true, None, gens)
            }
            Err(e) => (false, Some(e), Vec::new()),
        }
    };

    let rt = runtime_state()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();

    json!({
        "ok": true,
        "enabled": enabled,
        "dir": raw_dir,
        "interval_secs": interval_secs,
        "working_cache_path": crate::store::sanitize_cache_path(&cache_path),
        "core_supported": core_supported,
        "unavailable_reason": unavailable_reason,
        "core": core_status_json,
        "mount_valid": mount_valid,
        "mount_error": mount_error,
        "generations": generations,
        "runtime": rt,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_core_payload_order_and_rejects_same_length_tampering() {
        // The Core serializer emits struct fields in declaration order.
        let payload = r#"{"domains":[{"key":"example.org","tier":"l1","mode":1}],"subnets":[],"udp_recipes":[],"route_dnas":[]}"#;
        let len = payload.len() as u64;
        let hash = compute_envelope_sha256_hex(1, 7, len, payload.as_bytes());
        let raw = format!(
            r#"{{"schema_version":1,"revision":7,"entry_count":1,"payload_len":{len},"sha256":"{hash}","payload":{payload}}}"#
        );
        verify_checkpoint_envelope_bytes(raw.as_bytes(), &[1]).unwrap();
        let changed = raw.replace("example.org", "example.net");
        assert_eq!(raw.len(), changed.len());
        assert!(verify_checkpoint_envelope_bytes(changed.as_bytes(), &[1]).is_err());
    }

    fn sample_envelope_bytes(rev: u64, schema_version: u32, host: &str) -> Vec<u8> {
        let payload = json!({
            "domains": [{
                "key": host,
                "tier": "l1",
                "mode": 1,
                "recipe_id": 2,
                "backup_recipe_id": null,
                "verified_32k": true,
                "banned_mask": 0,
                "saved_unix_sec": 1750000000u64,
                "ttl_secs": 86400u64
            }],
            "subnets": [],
            "udp_recipes": [],
            "route_dnas": [],
            "isp_profile_b64": null
        });
        let payload_bytes = serde_json::to_vec(&payload).unwrap();
        let payload_len = payload_bytes.len() as u64;
        let sha256 = compute_envelope_sha256_hex(schema_version, rev, payload_len, &payload_bytes);
        serde_json::to_vec(&json!({
            "schema_version": schema_version,
            "revision": rev,
            "exported_at": 1750000010u64,
            "entry_count": 1,
            "payload_len": payload_len,
            "sha256": sha256,
            "payload": payload,
        }))
        .unwrap()
    }

    #[test]
    fn external_mount_guard_blocks_internal_flash_and_allows_usb() {
        let mounts = "\
/dev/root /rom squashfs ro,relatime 0 0
overlayfs:/overlay / overlay rw,noatime,lowerdir=/,upperdir=/overlay/upper,workdir=/overlay/work 0 0
tmpfs /tmp tmpfs rw,nosuid,nodev,noatime 0 0
/dev/sda1 /mnt/usb ext4 rw,noatime 0 0
/dev/sdb1 /mnt/usb_ro ext4 ro,noatime 0 0
";
        assert!(
            validate_external_checkpoint_dir_with_mounts("/etc/tachyon/adaptive", mounts, true)
                .is_err()
        );
        assert!(
            validate_external_checkpoint_dir_with_mounts("/overlay/adaptive", mounts, true)
                .is_err()
        );
        assert!(
            validate_external_checkpoint_dir_with_mounts("/tmp/adaptive", mounts, true).is_err()
        );
        assert!(
            validate_external_checkpoint_dir_with_mounts("/mnt/usb_ro/adaptive", mounts, true)
                .is_err()
        );
        assert!(
            validate_external_checkpoint_dir_with_mounts("/mnt/usb/../etc/adaptive", mounts, true)
                .is_err()
        );
        assert!(
            validate_external_checkpoint_dir_with_mounts("/mnt/usb/tachyon-adaptive", mounts, true)
                .is_ok()
        );
    }

    #[test]
    fn two_generation_atomic_rotation_and_tamper_rejection() {
        let dir =
            std::env::temp_dir().join(format!("tachyon-adaptive-gen-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        let g1 = sample_envelope_bytes(1, 1, "one.example");
        let g2 = sample_envelope_bytes(2, 1, "two.example");
        let g3 = sample_envelope_bytes(3, 1, "three.example");

        let i1 = publish_checkpoint_generation_in_dir(&dir, &g1, &[1], 1_750_000_001).unwrap();
        assert_eq!(i1.revision, 1);
        let i2 = publish_checkpoint_generation_in_dir(&dir, &g2, &[1], 1_750_000_002).unwrap();
        assert_eq!(i2.revision, 2);
        let i3 = publish_checkpoint_generation_in_dir(&dir, &g3, &[1], 1_750_000_003).unwrap();
        assert_eq!(i3.revision, 3);

        // Strictly 2 newest valid generations remain (rev 3 and rev 2; rev 1 pruned).
        let valid = list_valid_generations(&dir, &[1]);
        assert_eq!(valid.len(), 2);
        assert_eq!(valid[0].1.revision, 3);
        assert_eq!(valid[1].1.revision, 2);

        // Leftover partial temp file from power loss is ignored by restore ordering.
        fs::write(dir.join(".tmp-999-1750000004-4.json"), b"partial").unwrap();
        let ordered = ordered_restore_candidate_paths(&dir);
        assert_eq!(ordered.len(), 2);
        assert!(
            ordered[0]
                .file_name()
                .unwrap()
                .to_string_lossy()
                .contains("00000000000000000003")
        );
        assert!(
            ordered[1]
                .file_name()
                .unwrap()
                .to_string_lossy()
                .contains("00000000000000000002")
        );

        // Corrupt / unsupported snapshot is rejected without touching existing valid generations.
        let mut tampered: Value = serde_json::from_slice(&g3).unwrap();
        tampered["sha256"] = json!("0".repeat(64));
        assert!(
            publish_checkpoint_generation_in_dir(
                &dir,
                &serde_json::to_vec(&tampered).unwrap(),
                &[1],
                1_750_000_005
            )
            .is_err()
        );
        let bad_ver = sample_envelope_bytes(4, 99, "four.example");
        assert!(publish_checkpoint_generation_in_dir(&dir, &bad_ver, &[1], 1_750_000_006).is_err());

        let still_valid = list_valid_generations(&dir, &[1]);
        assert_eq!(still_valid.len(), 2);
        assert_eq!(still_valid[0].1.revision, 3);
        assert_eq!(still_valid[1].1.revision, 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn lower_revision_after_rollback_is_newest_and_survives_pruning() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon-adaptive-rollback-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Seed two legacy USB snapshots with high Core revisions (5986 and 6064).
        let legacy_5986 = sample_envelope_bytes(5986, 1, "legacy1.example");
        let legacy_6064 = sample_envelope_bytes(6064, 1, "legacy2.example");
        fs::write(
            dir.join("gen_00000000000000005986_000000000100.json"),
            &legacy_5986,
        )
        .unwrap();
        fs::write(
            dir.join("gen_00000000000000006064_000000000200.json"),
            &legacy_6064,
        )
        .unwrap();

        // After rollback Core exports a lower revision (20). It must become newest and survive pruning.
        let post_rollback = sample_envelope_bytes(20, 1, "fresh.example");
        let saved = publish_checkpoint_generation_in_dir(&dir, &post_rollback, &[1], 300).unwrap();
        assert!(dir.join(&saved.file_name).is_file());

        let valid = list_valid_generations(&dir, &[1]);
        assert_eq!(valid.len(), 2);
        assert_eq!(valid[0].1.revision, 20);
        assert_eq!(valid[0].1.file_name, saved.file_name);
        assert_eq!(valid[1].1.revision, 6064);

        let restore = ordered_restore_candidate_paths(&dir);
        assert_eq!(restore.len(), 2);
        assert_eq!(restore[0], dir.join(&saved.file_name));

        // Next lower-revision snapshot (15) must stay ahead of 20 and prune legacy 6064.
        let next_lower = sample_envelope_bytes(15, 1, "newer-lower.example");
        let saved2 = publish_checkpoint_generation_in_dir(&dir, &next_lower, &[1], 400).unwrap();
        assert!(dir.join(&saved2.file_name).is_file());

        let valid2 = list_valid_generations(&dir, &[1]);
        assert_eq!(valid2.len(), 2);
        assert_eq!(valid2[0].1.revision, 15);
        assert_eq!(valid2[1].1.revision, 20);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn same_second_writes_clock_rollback_and_corrupt_newest_fallback() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon-adaptive-clock-corrupt-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);

        // Two saves in the exact same Unix second must preserve strict publication order.
        let g1 = sample_envelope_bytes(50, 1, "first.example");
        let g2 = sample_envelope_bytes(50, 1, "second.example");
        let i1 = publish_checkpoint_generation_in_dir(&dir, &g1, &[1], 1_750_000_100).unwrap();
        let i2 = publish_checkpoint_generation_in_dir(&dir, &g2, &[1], 1_750_000_100).unwrap();
        assert_ne!(i1.file_name, i2.file_name);
        assert!(dir.join(&i2.file_name).is_file());

        // Clock rollback (timestamp goes backwards from 1_750_000_100 to 500) + lower revision.
        let g3 = sample_envelope_bytes(3, 1, "clock-back.example");
        let i3 = publish_checkpoint_generation_in_dir(&dir, &g3, &[1], 500).unwrap();
        assert!(dir.join(&i3.file_name).is_file());

        let valid = list_valid_generations(&dir, &[1]);
        assert_eq!(valid.len(), 2);
        assert_eq!(valid[0].1.file_name, i3.file_name);
        assert_eq!(valid[0].1.revision, 3);
        assert_eq!(valid[1].1.file_name, i2.file_name);
        assert_eq!(valid[1].1.revision, 50);

        // Corrupt newest generation on disk: restore order still supplies [newest, prev],
        // while `list_valid_generations` falls back to previous valid generation `i2`.
        fs::write(dir.join(&i3.file_name), b"{corrupt").unwrap();
        let restore = ordered_restore_candidate_paths(&dir);
        assert_eq!(restore.len(), 2);
        assert_eq!(restore[0], dir.join(&i3.file_name));
        assert_eq!(restore[1], dir.join(&i2.file_name));

        let valid_after_corrupt = list_valid_generations(&dir, &[1]);
        assert_eq!(valid_after_corrupt.len(), 1);
        assert_eq!(valid_after_corrupt[0].1.file_name, i2.file_name);

        // Next valid publish gets seq 4 and stays ahead of the corrupt file and prev valid.
        let g4 = sample_envelope_bytes(4, 1, "recovered.example");
        let i4 = publish_checkpoint_generation_in_dir(&dir, &g4, &[1], 400).unwrap();
        assert!(dir.join(&i4.file_name).is_file());
        let valid_final = list_valid_generations(&dir, &[1]);
        assert_eq!(valid_final.len(), 2);
        assert_eq!(valid_final[0].1.file_name, i4.file_name);
        assert_eq!(valid_final[1].1.file_name, i2.file_name);

        let _ = fs::remove_dir_all(&dir);
    }
}
